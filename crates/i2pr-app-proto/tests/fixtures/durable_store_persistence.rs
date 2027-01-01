use super::*;
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const SNAPSHOT_MAX: usize = 2 * 1024 * 1024;
const QUEUE: usize = 4;
const STATE: &str = "snapshot";
const NEXT: &str = "pending";
const LOCK: &str = "owner.lock";

#[derive(Debug, PartialEq, Eq)]
enum WorkerError {
    Store(StoreError),
    InvalidSnapshot,
    Disk,
    Busy,
    Closed,
    Canceled,
    Unknown,
}

impl From<StoreError> for WorkerError {
    fn from(value: StoreError) -> Self {
        Self::Store(value)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedRecord {
    slot: u32,
    revision: u32,
    bytes: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedScope {
    publisher: PublisherId,
    app: AppId,
    instance: AppInstanceId,
    policy_generation: u64,
    owner_epoch: u64,
    profile: ReferenceProfile,
    records: Vec<SavedRecord>,
    history: Vec<(u32, OperationState)>,
    pending: Option<u32>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u8,
    scopes: Vec<SavedScope>,
}

impl Snapshot {
    fn from_model(model: &HostModel) -> Self {
        Self {
            version: 1,
            scopes: model
                .scopes
                .iter()
                .map(|(scope, ns)| SavedScope {
                    publisher: scope.publisher.clone(),
                    app: scope.app.clone(),
                    instance: ns.instance.clone(),
                    policy_generation: ns.policy_generation,
                    owner_epoch: ns.owner_epoch,
                    profile: ns.profile,
                    records: ns
                        .records
                        .iter()
                        .map(|(slot, r)| SavedRecord {
                            slot: *slot,
                            revision: r.revision,
                            bytes: r.bytes.clone(),
                        })
                        .collect(),
                    history: ns.history.iter().map(|(id, state)| (*id, *state)).collect(),
                    pending: ns.pending.as_ref().map(|p| p.operation),
                })
                .collect(),
        }
    }

    fn encode(&self) -> Result<Vec<u8>, WorkerError> {
        let bytes = serde_json::to_vec(self).map_err(|_| WorkerError::InvalidSnapshot)?;
        if bytes.len() > SNAPSHOT_MAX {
            return Err(WorkerError::InvalidSnapshot);
        }
        Ok(bytes)
    }

    fn restore(bytes: &[u8]) -> Result<HostModel, WorkerError> {
        if bytes.is_empty() || bytes.len() > SNAPSHOT_MAX {
            return Err(WorkerError::InvalidSnapshot);
        }
        let saved: Self =
            serde_json::from_slice(bytes).map_err(|_| WorkerError::InvalidSnapshot)?;
        if saved.version != 1 || saved.scopes.len() > MAX_SCOPES || saved.encode()? != bytes {
            return Err(WorkerError::InvalidSnapshot);
        }
        let mut model = HostModel::default();
        let mut total = 0;
        let mut previous = None;
        for saved in saved.scopes {
            if saved.publisher.as_str().len() != 64
                || !saved
                    .publisher
                    .as_str()
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                || saved.policy_generation == 0
                || saved.owner_epoch == 0
                || saved.records.len() > MAX_RECORDS as usize
                || saved.history.len() + usize::from(saved.pending.is_some()) > MAX_OPERATIONS
            {
                return Err(WorkerError::InvalidSnapshot);
            }
            let scope = Scope {
                publisher: saved.publisher,
                app: saved.app,
            };
            if previous.as_ref().is_some_and(|p| p >= &scope) {
                return Err(WorkerError::InvalidSnapshot);
            }
            previous = Some(scope.clone());
            let mut records = BTreeMap::new();
            let mut last = 0;
            let mut scope_bytes = 0;
            for r in saved.records {
                if r.slot <= last
                    || r.slot > MAX_RECORDS
                    || r.revision == 0
                    || r.bytes.is_empty()
                    || r.bytes.len() > MAX_RECORD_BYTES
                {
                    return Err(WorkerError::InvalidSnapshot);
                }
                last = r.slot;
                scope_bytes += r.bytes.len();
                records.insert(
                    r.slot,
                    Record {
                        revision: r.revision,
                        bytes: r.bytes,
                    },
                );
            }
            total += scope_bytes;
            if scope_bytes > MAX_SCOPE_BYTES || total > MAX_TOTAL_BYTES {
                return Err(WorkerError::InvalidSnapshot);
            }
            let mut history = BTreeMap::new();
            last = 0;
            for (id, state) in saved.history {
                if id <= last
                    || !matches!(
                        state,
                        OperationState::RolledBack | OperationState::Committed { revision: 1.. }
                    )
                {
                    return Err(WorkerError::InvalidSnapshot);
                }
                last = id;
                history.insert(id, state);
            }
            if let Some(id) = saved.pending
                && (id == 0 || history.insert(id, OperationState::RolledBack).is_some())
            {
                return Err(WorkerError::InvalidSnapshot);
            }
            model.scopes.insert(
                scope,
                Namespace {
                    instance: saved.instance,
                    policy_generation: saved.policy_generation,
                    owner_epoch: saved.owner_epoch,
                    profile: saved.profile,
                    active: false,
                    last_clock: 0,
                    records,
                    pending: None,
                    history,
                },
            );
        }
        Ok(model)
    }
}

// Only synthetic test directory owners construct this backend.
struct Disk {
    path: PathBuf,
    dir: File,
    lock: File,
    uid: u32,
}

fn same(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

impl Disk {
    fn open(path: &Path, initialize: bool) -> Result<Self, WorkerError> {
        if initialize {
            DirBuilder::new()
                .mode(0o700)
                .create(path)
                .map_err(|_| WorkerError::Disk)?;
        }
        let meta = fs::symlink_metadata(path).map_err(|_| WorkerError::Disk)?;
        if !meta.is_dir() || meta.mode() & 0o7777 != 0o700 {
            return Err(WorkerError::Disk);
        }
        let path = path.to_path_buf();
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY | libc::O_NONBLOCK)
            .open(&path)
            .map_err(|_| WorkerError::Disk)?;
        if !same(&meta, &dir.metadata().map_err(|_| WorkerError::Disk)?) {
            return Err(WorkerError::Disk);
        }
        let lock = if initialize {
            OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(path.join(LOCK))
        } else {
            let named = fs::symlink_metadata(path.join(LOCK)).map_err(|_| WorkerError::Disk)?;
            if !named.is_file()
                || named.mode() & 0o7777 != 0o600
                || named.uid() != meta.uid()
                || named.nlink() != 1
            {
                return Err(WorkerError::Disk);
            }
            OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(path.join(LOCK))
        }
        .map_err(|_| WorkerError::Disk)?;
        let owner = Self {
            path,
            dir,
            lock,
            uid: meta.uid(),
        };
        owner.check()?;
        match owner.lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(WorkerError::Busy),
            Err(TryLockError::Error(_)) => return Err(WorkerError::Disk),
        }
        if initialize {
            owner.lock.sync_all().map_err(|_| WorkerError::Disk)?;
        }
        if !owner.absent(NEXT)? {
            return Err(WorkerError::Unknown);
        }
        Ok(owner)
    }

    fn check_file(&self, name: &str, file: &File) -> Result<(), WorkerError> {
        let named = fs::symlink_metadata(self.path.join(name)).map_err(|_| WorkerError::Disk)?;
        let actual = file.metadata().map_err(|_| WorkerError::Disk)?;
        if !named.is_file()
            || named.mode() & 0o7777 != 0o600
            || named.uid() != self.uid
            || named.nlink() != 1
            || !same(&named, &actual)
        {
            return Err(WorkerError::Disk);
        }
        Ok(())
    }

    fn check(&self) -> Result<(), WorkerError> {
        let named = fs::symlink_metadata(&self.path).map_err(|_| WorkerError::Disk)?;
        if !named.is_dir()
            || named.mode() & 0o7777 != 0o700
            || named.uid() != self.uid
            || !same(&named, &self.dir.metadata().map_err(|_| WorkerError::Disk)?)
        {
            return Err(WorkerError::Disk);
        }
        self.check_file(LOCK, &self.lock)
    }

    fn absent(&self, name: &str) -> Result<bool, WorkerError> {
        match fs::symlink_metadata(self.path.join(name)) {
            Ok(_) => Ok(false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
            Err(_) => Err(WorkerError::Disk),
        }
    }

    fn existing_state(&self) -> Result<File, WorkerError> {
        let named = fs::symlink_metadata(self.path.join(STATE)).map_err(|_| WorkerError::Disk)?;
        if !named.is_file()
            || named.mode() & 0o7777 != 0o600
            || named.uid() != self.uid
            || named.nlink() != 1
            || named.len() > SNAPSHOT_MAX as u64
        {
            return Err(WorkerError::Disk);
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.path.join(STATE))
            .map_err(|_| WorkerError::Disk)?;
        self.check_file(STATE, &file)?;
        Ok(file)
    }

    fn load(&self) -> Result<HostModel, WorkerError> {
        self.check()?;
        let file = self.existing_state()?;
        let mut bytes = Vec::new();
        file.take((SNAPSHOT_MAX + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| WorkerError::Disk)?;
        Snapshot::restore(&bytes)
    }

    fn save(
        &self,
        model: &HostModel,
        initial: bool,
        interrupt_after_rename: bool,
    ) -> Result<(), WorkerError> {
        self.check()?;
        if !self.absent(NEXT)? {
            return Err(WorkerError::Unknown);
        }
        if initial {
            if !self.absent(STATE)? {
                return Err(WorkerError::Disk);
            }
        } else {
            self.existing_state()?;
        }
        let bytes = Snapshot::from_model(model).encode()?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.path.join(NEXT))
            .map_err(|_| WorkerError::Disk)?;
        self.check_file(NEXT, &file)?;
        file.write_all(&bytes).map_err(|_| WorkerError::Disk)?;
        file.sync_all().map_err(|_| WorkerError::Disk)?;
        drop(file);
        self.check()?;
        fs::rename(self.path.join(NEXT), self.path.join(STATE))
            .map_err(|_| WorkerError::Unknown)?;
        if interrupt_after_rename {
            return Err(WorkerError::Unknown);
        }
        self.dir.sync_all().map_err(|_| WorkerError::Unknown)?;
        if initial {
            File::open(self.path.parent().ok_or(WorkerError::Disk)?)
                .and_then(|f| f.sync_all())
                .map_err(|_| WorkerError::Unknown)?;
        }
        Ok(())
    }
}

enum Work {
    Activate(CandidateGrant),
    Apply(CandidateGrant, Request),
    Revoke(CandidateGrant),
    Hold(mpsc::SyncSender<()>, mpsc::Receiver<()>),
    CommitAndInterrupt(CandidateGrant, Request),
}

type Completion = Result<Option<Reply>, WorkerError>;
struct Job {
    work: Work,
    state: Arc<AtomicU8>,
    reply: mpsc::SyncSender<Completion>,
}

struct Ticket {
    state: Arc<AtomicU8>,
    reply: mpsc::Receiver<Completion>,
}
impl Ticket {
    fn cancel(&self) -> bool {
        self.state
            .compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
    fn wait(self) -> Completion {
        self.reply
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or(Err(WorkerError::Unknown))
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        let _ = self.cancel();
    }
}

struct Worker {
    sender: mpsc::SyncSender<Job>,
    owner: thread::JoinHandle<()>,
    stopping: Arc<AtomicBool>,
}
impl Worker {
    fn start(path: &Path, initial: bool) -> Result<Self, WorkerError> {
        let disk = Disk::open(path, initial)?;
        let mut model = if initial {
            HostModel::default()
        } else {
            disk.load()?
        };
        disk.save(&model, initial, false)?;
        let (sender, receiver) = mpsc::sync_channel::<Job>(QUEUE);
        let stopping = Arc::new(AtomicBool::new(false));
        let flag = stopping.clone();
        let owner = thread::spawn(move || {
            let started = Instant::now();
            let mut sealed = false;
            while let Ok(job) = receiver.recv() {
                if flag.load(Ordering::Acquire)
                    || job
                        .state
                        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
                        .is_err()
                {
                    let _ = job.reply.try_send(Err(WorkerError::Canceled));
                    continue;
                }
                let result = if sealed {
                    Err(WorkerError::Closed)
                } else {
                    let interrupted = matches!(job.work, Work::CommitAndInterrupt(_, _));
                    let result = match job.work {
                        Work::Activate(grant) => model.activate(&grant).map(|_| None),
                        Work::Revoke(grant) => model.revoke(&grant).map(|_| None),
                        Work::Apply(grant, request) | Work::CommitAndInterrupt(grant, request) => {
                            let now =
                                u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                            model.apply(&grant, &request, now).map(Some)
                        }
                        Work::Hold(ready, release) => {
                            let _ = ready.try_send(());
                            let _ = release.recv_timeout(Duration::from_secs(5));
                            Ok(None)
                        }
                    };
                    // Persist the model's result, including expiry/rollback on an error.
                    if disk.save(&model, false, interrupted).is_err() {
                        sealed = true;
                        Err(WorkerError::Unknown)
                    } else {
                        result.map_err(Into::into)
                    }
                };
                job.state.store(3, Ordering::Release);
                let _ = job.reply.try_send(result);
            }
        });
        Ok(Self {
            sender,
            owner,
            stopping,
        })
    }

    fn submit(&self, work: Work) -> Result<Ticket, WorkerError> {
        if let Work::Apply(_, ref request) | Work::CommitAndInterrupt(_, ref request) = work {
            request.validate()?;
        }
        let state = Arc::new(AtomicU8::new(0));
        let (reply, rx) = mpsc::sync_channel(1);
        self.sender
            .try_send(Job {
                work,
                state: state.clone(),
                reply,
            })
            .map_err(|e| match e {
                mpsc::TrySendError::Full(_) => WorkerError::Busy,
                mpsc::TrySendError::Disconnected(_) => WorkerError::Closed,
            })?;
        Ok(Ticket { state, reply: rx })
    }

    fn stop(self) {
        self.stopping.store(true, Ordering::Release);
        drop(self.sender);
        self.owner.join().unwrap();
    }
}

fn request(grant: &CandidateGrant, command: Command) -> Work {
    Work::Apply(
        grant.clone(),
        Request {
            version: CANDIDATE_VERSION,
            request_id: RequestId::new(1).unwrap(),
            command,
        },
    )
}
fn run(worker: &Worker, work: Work) -> Completion {
    worker.submit(work)?.wait()
}

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let name = format!(
            "i2pr-durable-fixture-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> PathBuf {
        self.0.join("state")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stage(worker: &Worker, grant: &CandidateGrant, op: u32, revision: u32, bytes: &[u8]) {
    assert_eq!(
        run(
            worker,
            request(grant, begin(op, 1, revision, bytes.len() as u32, 30_000))
        ),
        Ok(Some(Reply::Outcome(OperationState::Staged)))
    );
    assert_eq!(
        run(
            worker,
            request(
                grant,
                Command::Append {
                    operation: op,
                    offset: 0,
                    bytes: bytes.to_vec()
                }
            )
        ),
        Ok(Some(Reply::Outcome(OperationState::Staged)))
    );
}

#[test]
fn restart_preserves_scope_cas_receipts_and_rolls_back_stage() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let a = grant('a', "irc", 1, ReferenceProfile::Irc);
    let b = grant('b', "irc", 1, ReferenceProfile::Irc);
    let worker = Worker::start(&path, true).unwrap();
    assert!(matches!(
        Worker::start(&path, false),
        Err(WorkerError::Busy)
    ));
    run(&worker, Work::Activate(a.clone())).unwrap();
    run(&worker, Work::Activate(b.clone())).unwrap();
    stage(&worker, &a, 1, 0, b"synthetic-a");
    assert_eq!(
        run(&worker, request(&a, Command::Commit { operation: 1 })),
        Ok(Some(Reply::Outcome(OperationState::Committed {
            revision: 1
        })))
    );
    stage(&worker, &b, 1, 0, b"synthetic-b");
    run(&worker, request(&b, Command::Commit { operation: 1 })).unwrap();
    stage(&worker, &a, 2, 1, b"discard");
    worker.stop();
    let worker = Worker::start(&path, false).unwrap();
    assert_eq!(
        run(&worker, Work::Activate(a.clone())),
        Err(StoreError::Fenced.into())
    );
    let a2 = grant('a', "irc", 2, ReferenceProfile::Irc);
    let b2 = grant('b', "irc", 2, ReferenceProfile::Irc);
    run(&worker, Work::Activate(a2.clone())).unwrap();
    run(&worker, Work::Activate(b2.clone())).unwrap();
    assert_eq!(
        run(&worker, request(&a2, Command::Status { operation: 2 })),
        Ok(Some(Reply::Outcome(OperationState::RolledBack)))
    );
    assert_eq!(
        run(&worker, request(&a2, Command::Status { operation: 1 })),
        Ok(Some(Reply::Outcome(OperationState::Committed {
            revision: 1
        })))
    );
    for (scope, expected) in [(&a2, b"synthetic-a"), (&b2, b"synthetic-b")] {
        assert_eq!(
            run(
                &worker,
                request(
                    scope,
                    Command::Read {
                        slot: 1,
                        offset: 0,
                        max_bytes: 64
                    }
                )
            ),
            Ok(Some(Reply::Data {
                revision: 1,
                offset: 0,
                bytes: expected.to_vec(),
                eof: true
            }))
        );
    }
    assert_eq!(
        run(&worker, request(&a2, begin(3, 1, 0, 3, 100))),
        Err(StoreError::Conflict.into())
    );
    run(&worker, Work::Revoke(a2.clone())).unwrap();
    assert_eq!(
        run(&worker, request(&a2, Command::Status { operation: 1 })),
        Err(StoreError::Fenced.into())
    );
    worker.stop();
}

#[test]
fn bounded_queue_cancel_and_lost_commit_receipt() {
    let fixture = Fixture::new();
    let worker = Worker::start(&fixture.path(), true).unwrap();
    let a = grant('a', "irc", 1, ReferenceProfile::Irc);
    run(&worker, Work::Activate(a.clone())).unwrap();
    stage(&worker, &a, 7, 0, b"synthetic");
    let (ready, entered) = mpsc::sync_channel(1);
    let (release, released) = mpsc::sync_channel(1);
    let held = worker.submit(Work::Hold(ready, released)).unwrap();
    entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let canceled = worker
        .submit(request(&a, Command::Abort { operation: 7 }))
        .unwrap();
    assert!(canceled.cancel());
    let committed = worker
        .submit(request(&a, Command::Commit { operation: 7 }))
        .unwrap();
    let third = worker
        .submit(request(&a, Command::Status { operation: 7 }))
        .unwrap();
    let fourth = worker
        .submit(request(&a, Command::Status { operation: 7 }))
        .unwrap();
    assert!(matches!(
        worker.submit(request(&a, Command::Status { operation: 7 })),
        Err(WorkerError::Busy)
    ));
    release.send(()).unwrap();
    held.wait().unwrap();
    assert_eq!(canceled.wait(), Err(WorkerError::Canceled));
    // Keep the ticket alive until the later status proves it executed, then lose the result.
    assert_eq!(
        third.wait(),
        Ok(Some(Reply::Outcome(OperationState::Committed {
            revision: 1
        })))
    );
    drop(committed);
    assert_eq!(lost_mutation_reply(), OperationState::Unknown);
    assert_eq!(
        fourth.wait(),
        Ok(Some(Reply::Outcome(OperationState::Committed {
            revision: 1
        })))
    );
    worker.stop();
}

#[test]
fn interrupted_snapshot_seals_and_never_reinitializes() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let worker = Worker::start(&path, true).unwrap();
    let a = grant('a', "irc", 1, ReferenceProfile::Irc);
    run(&worker, Work::Activate(a.clone())).unwrap();
    stage(&worker, &a, 1, 0, b"fixture");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path.join(NEXT))
        .unwrap();
    assert_eq!(
        run(&worker, request(&a, Command::Commit { operation: 1 })),
        Err(WorkerError::Unknown)
    );
    assert_eq!(
        run(&worker, request(&a, Command::Status { operation: 1 })),
        Err(WorkerError::Closed)
    );
    worker.stop();
    assert!(matches!(
        Worker::start(&path, false),
        Err(WorkerError::Unknown)
    ));
    assert!(matches!(Worker::start(&path, true), Err(WorkerError::Disk)));
}

#[test]
fn post_rename_receipt_loss_is_unknown_and_restart_reconciles() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let worker = Worker::start(&path, true).unwrap();
    let a = grant('a', "irc", 1, ReferenceProfile::Irc);
    run(&worker, Work::Activate(a.clone())).unwrap();
    stage(&worker, &a, 1, 0, b"synthetic");
    let Work::Apply(grant1, request1) = request(&a, Command::Commit { operation: 1 }) else {
        unreachable!()
    };
    assert_eq!(
        run(&worker, Work::CommitAndInterrupt(grant1, request1)),
        Err(WorkerError::Unknown)
    );
    assert_eq!(
        run(&worker, request(&a, Command::Status { operation: 1 })),
        Err(WorkerError::Closed)
    );
    worker.stop();
    let worker = Worker::start(&path, false).unwrap();
    let next = grant('a', "irc", 2, ReferenceProfile::Irc);
    run(&worker, Work::Activate(next.clone())).unwrap();
    assert_eq!(
        run(&worker, request(&next, Command::Status { operation: 1 })),
        Ok(Some(Reply::Outcome(OperationState::Committed {
            revision: 1
        })))
    );
    assert_eq!(
        run(&worker, request(&next, Command::Commit { operation: 1 })),
        Err(StoreError::Conflict.into())
    );
    worker.stop();
}

#[test]
fn unsafe_and_corrupt_snapshots_are_refused() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    let path = fixture.path();
    let worker = Worker::start(&path, true).unwrap();
    worker.stop();
    fs::rename(path.join(STATE), path.join("original")).unwrap();
    symlink(path.join("original"), path.join(STATE)).unwrap();
    assert!(matches!(
        Worker::start(&path, false),
        Err(WorkerError::Disk)
    ));
    fs::remove_file(path.join(STATE)).unwrap();
    fs::rename(path.join("original"), path.join(STATE)).unwrap();
    let alias = path.join("hardlink");
    fs::hard_link(path.join(STATE), &alias).unwrap();
    assert!(matches!(
        Worker::start(&path, false),
        Err(WorkerError::Disk)
    ));
    fs::remove_file(alias).unwrap();
    fs::rename(path.join(LOCK), path.join("original-lock")).unwrap();
    symlink(path.join("original-lock"), path.join(LOCK)).unwrap();
    assert!(matches!(
        Worker::start(&path, false),
        Err(WorkerError::Disk)
    ));
    fs::remove_file(path.join(LOCK)).unwrap();
    fs::rename(path.join("original-lock"), path.join(LOCK)).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path.join(STATE), fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(
        Worker::start(&path, false),
        Err(WorkerError::Disk)
    ));
    fs::set_permissions(path.join(STATE), fs::Permissions::from_mode(0o600)).unwrap();
    let file = OpenOptions::new()
        .write(true)
        .open(path.join(STATE))
        .unwrap();
    file.set_len((SNAPSHOT_MAX + 1) as u64).unwrap();
    assert!(matches!(
        Worker::start(&path, false),
        Err(WorkerError::Disk)
    ));
    fs::write(path.join(STATE), b"{").unwrap();
    assert!(matches!(
        Worker::start(&path, false),
        Err(WorkerError::InvalidSnapshot)
    ));
}
