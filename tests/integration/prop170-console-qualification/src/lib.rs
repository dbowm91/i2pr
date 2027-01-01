//! Test-only bounded control-client lifecycle and loopback wire qualification.
#![forbid(unsafe_code)]
#![cfg(test)]

mod donor;
mod wire;

use i2pr_i2pcontrol_client::{
    Client, ClientError, Next, ReadIntent, ReadReply, RouterField, WireRequest,
};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};
use zeroize::Zeroizing;

const COUNT: usize = 6;
const FRESH: Duration = Duration::from_secs(5);
const STALE: Duration = Duration::from_secs(20);
const BACKOFF: Duration = Duration::from_secs(1);
const DEADLINE: Duration = Duration::from_secs(2);
const DRAIN: Duration = Duration::from_millis(250);
const MAX_TEXT: usize = 128;
const MAX_EXCHANGES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Version,
    Uptime,
    Status,
    NetworkStatus,
    KnownPeers,
    ActivePeers,
}
impl Field {
    const fn index(self) -> usize {
        match self {
            Self::Version => 0,
            Self::Uptime => 1,
            Self::Status => 2,
            Self::NetworkStatus => 3,
            Self::KnownPeers => 4,
            Self::ActivePeers => 5,
        }
    }
    const fn selector(self) -> RouterField {
        match self {
            Self::Version => RouterField::Version,
            Self::Uptime => RouterField::Uptime,
            Self::Status => RouterField::Status,
            Self::NetworkStatus => RouterField::NetworkStatus,
            Self::KnownPeers => RouterField::KnownPeers,
            Self::ActivePeers => RouterField::ActivePeers,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Integer(i64),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    Pending,
    Unknown,
    Unavailable,
    Unsupported,
    Failed,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    Fresh(Value),
    Stale { value: Value, refresh: Disposition },
    Status(Disposition),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ticket {
    field: Field,
    generation: u64,
    deadline: Instant,
}

struct Cached {
    value: Value,
    fresh_until: Instant,
    stale_until: Instant,
}
#[derive(Clone, Copy)]
enum State {
    Idle,
    Queued(Ticket),
    Active(Ticket),
    Backoff { until: Instant, kind: Disposition },
}
struct Slot {
    previous: Option<Cached>,
    state: State,
}
impl Slot {
    fn new() -> Self {
        Self {
            previous: None,
            state: State::Idle,
        }
    }
    fn stale_or(&self, now: Instant, refresh: Disposition) -> View {
        match &self.previous {
            Some(old)
                if now < old.stale_until
                    && !matches!(refresh, Disposition::Unknown | Disposition::Unsupported) =>
            {
                View::Stale {
                    value: old.value.clone(),
                    refresh,
                }
            }
            _ => View::Status(refresh),
        }
    }
    fn failure(&mut self, now: Instant, kind: Disposition) {
        if matches!(kind, Disposition::Unknown | Disposition::Unsupported) {
            self.previous = None;
        }
        self.state = State::Backoff {
            until: now + BACKOFF,
            kind,
        };
    }
}
struct Shared {
    slots: [Slot; COUNT],
    queue: VecDeque<Ticket>,
    next_generation: u64,
    running: bool,
    clock: Option<Instant>,
}
impl Shared {
    fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| Slot::new()),
            queue: VecDeque::with_capacity(COUNT),
            next_generation: 0,
            running: true,
            clock: None,
        }
    }
    fn sample(&mut self) -> Option<Instant> {
        let now = Instant::now();
        if !self.running || self.clock.is_some_and(|last| now < last) {
            self.fence();
            return None;
        }
        self.clock = Some(now);
        Some(now)
    }
    fn fence(&mut self) {
        self.running = false;
        self.queue.clear();
        self.slots = std::array::from_fn(|_| Slot::new());
    }
}
struct Core {
    state: Mutex<Shared>,
    wake: Notify,
    stop: Notify,
}
impl Core {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        // No user callbacks, waits, I/O, or await while the state lock is held.
        self.state.lock().expect("private cache state")
    }
    fn fence(&self) {
        self.lock().fence();
        self.stop.notify_one();
        self.wake.notify_one();
    }
}

#[derive(Clone)]
pub struct Cache(Arc<Core>);
impl Cache {
    /// Nonblocking typed UI read/admission. The clock is sampled under the lock.
    pub fn lookup(&self, field: Field) -> View {
        let Ok(mut shared) = self.0.state.try_lock() else {
            return View::Status(Disposition::Unavailable);
        };
        let Some(now) = shared.sample() else {
            drop(shared);
            self.0.stop.notify_one();
            return View::Status(Disposition::Unavailable);
        };
        let index = field.index();
        let slot = &mut shared.slots[index];
        if slot
            .previous
            .as_ref()
            .is_some_and(|old| now >= old.stale_until)
        {
            slot.previous = None;
        }
        if let Some(old) = &slot.previous
            && now < old.fresh_until
        {
            return View::Fresh(old.value.clone());
        }
        match slot.state {
            State::Queued(t) | State::Active(t) => {
                return slot.stale_or(
                    now,
                    if now < t.deadline {
                        Disposition::Pending
                    } else {
                        Disposition::Unavailable
                    },
                );
            }
            State::Backoff { until, kind } if now < until => return slot.stale_or(now, kind),
            _ => {}
        }
        if shared.queue.len() >= COUNT {
            return View::Status(Disposition::Unavailable);
        }
        let Some(generation) = shared.next_generation.checked_add(1) else {
            shared.fence();
            drop(shared);
            self.0.stop.notify_one();
            return View::Status(Disposition::Unavailable);
        };
        shared.next_generation = generation;
        let ticket = Ticket {
            field,
            generation,
            deadline: now + DEADLINE,
        };
        shared.slots[index].state = State::Queued(ticket);
        shared.queue.push_back(ticket);
        let view = shared.slots[index].stale_or(now, Disposition::Pending);
        drop(shared);
        self.0.wake.notify_one();
        view
    }
}

// Neither wire bytes, responses, credentials, nor the transport itself are in Cache.
#[derive(Clone, Copy)]
struct TransportError;
type Exchange<'a> =
    Pin<Box<dyn Future<Output = Result<Zeroizing<Vec<u8>>, TransportError>> + Send + 'a>>;
trait Transport: Send + 'static {
    fn exchange<'a>(&'a mut self, request: &'a WireRequest) -> Exchange<'a>;
}
enum Outcome {
    Value(Value),
    Failure(Disposition),
    Cancelled,
}
fn classify(error: ClientError) -> Disposition {
    match error {
        ClientError::UnsupportedMethod | ClientError::UnsupportedApi => Disposition::Unsupported,
        ClientError::Unavailable => Disposition::Unavailable,
        _ => Disposition::Failed,
    }
}
fn project(field: Field, reply: ReadReply) -> Outcome {
    let mut result = reply.into_result();
    let Some(raw) = result.remove(field.selector().key()) else {
        return Outcome::Failure(Disposition::Unknown);
    };
    let val = match field {
        Field::Version | Field::Status => raw
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= MAX_TEXT && !s.chars().any(char::is_control))
            .map(|s| Value::Text(s.to_owned())),
        _ => raw.as_i64().filter(|v| *v >= 0).map(Value::Integer),
    };
    val.map_or(Outcome::Failure(Disposition::Unknown), Outcome::Value)
}
async fn transact<T: Transport>(client: &mut Client, transport: &mut T, field: Field) -> Outcome {
    let mut request = match client.begin(ReadIntent::RouterInfo(field.selector())) {
        Ok(wire) => wire,
        Err(error) => return Outcome::Failure(classify(error)),
    };
    for _ in 0..MAX_EXCHANGES {
        let body = match transport.exchange(&request).await {
            Ok(body) => body,
            Err(_) => return Outcome::Failure(Disposition::Failed),
        };
        match client.complete(&body) {
            Ok(Next::Send(wire)) => request = wire,
            Ok(Next::Returned(reply)) => return project(field, reply),
            Err(error) => return Outcome::Failure(classify(error)),
        }
    }
    Outcome::Failure(Disposition::Failed)
}

fn next(core: &Core) -> Option<Ticket> {
    let mut shared = core.lock();
    let now = shared.sample()?;
    while let Some(ticket) = shared.queue.pop_front() {
        let slot = &mut shared.slots[ticket.field.index()];
        if !matches!(slot.state, State::Queued(t) if t == ticket) {
            continue;
        }
        if now >= ticket.deadline {
            slot.failure(now, Disposition::Unavailable);
            continue;
        }
        slot.state = State::Active(ticket);
        return Some(ticket);
    }
    None
}
fn settle(core: &Core, ticket: Ticket, outcome: Outcome) -> bool {
    let mut shared = core.lock();
    let Some(now) = shared.sample() else {
        return false;
    };
    let slot = &mut shared.slots[ticket.field.index()];
    if !matches!(slot.state, State::Active(t) if t == ticket) {
        return false;
    }
    if now >= ticket.deadline {
        slot.failure(now, Disposition::Unavailable);
        return false;
    }
    match outcome {
        Outcome::Value(value) => {
            slot.previous = Some(Cached {
                value,
                fresh_until: now + FRESH,
                stale_until: now + STALE,
            });
            slot.state = State::Idle;
            true
        }
        Outcome::Failure(kind) => {
            slot.failure(now, kind);
            true
        }
        Outcome::Cancelled => false,
    }
}
struct FenceOnDrop(Arc<Core>);
impl Drop for FenceOnDrop {
    fn drop(&mut self) {
        self.0.fence();
    }
}
async fn run<T: Transport>(core: Arc<Core>, mut client: Client, mut transport: T) {
    let _guard = FenceOnDrop(core.clone());
    loop {
        if let Some(ticket) = next(&core) {
            let mut timed_out = false;
            let result = tokio::select! {
                biased;
                _ = core.stop.notified() => Outcome::Cancelled,
                _ = sleep_until(ticket.deadline) => { timed_out = true; Outcome::Failure(Disposition::Unavailable) },
                result = transact(&mut client, &mut transport, ticket.field) => result,
            };
            if matches!(result, Outcome::Cancelled) {
                client.abort();
                break;
            }
            // Even a response delivered simultaneously with the absolute deadline
            // cannot commit. Abort clears both pending state and token.
            let failed = matches!(result, Outcome::Failure(Disposition::Failed));
            if !settle(&core, ticket, result) || timed_out || failed {
                client.abort();
            }
        } else {
            if !core.lock().running {
                break;
            }
            tokio::select! {
                biased;
                _ = core.stop.notified() => break,
                _ = core.wake.notified() => {},
            }
        }
    }
    client.abort();
}

pub struct Owner {
    core: Arc<Core>,
    join: Option<JoinHandle<()>>,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Shutdown {
    Joined,
    Aborted,
    Failed,
}
impl Owner {
    fn spawn<T: Transport>(client: Client, transport: T) -> (Cache, Self) {
        let core = Arc::new(Core {
            state: Mutex::new(Shared::new()),
            wake: Notify::new(),
            stop: Notify::new(),
        });
        let join = tokio::spawn(run(core.clone(), client, transport));
        (
            Cache(core.clone()),
            Self {
                core,
                join: Some(join),
            },
        )
    }
    /// Fence before waiting; retain actual task ownership on every path.
    pub async fn shutdown(mut self) -> Shutdown {
        self.core.fence();
        // Keep the handle in self until completion; cancellation of this future
        // drops self and aborts the real task, never detaches an active worker.
        let join = self.join.as_mut().expect("owned task");
        let result = match tokio::time::timeout(DRAIN, &mut *join).await {
            Ok(Ok(())) => Shutdown::Joined,
            Ok(Err(_)) => Shutdown::Failed,
            Err(_) => {
                join.abort();
                let _ = join.await;
                Shutdown::Aborted
            }
        };
        self.join.take();
        result
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.core.fence();
        if let Some(join) = &self.join {
            join.abort();
        }
    }
}

mod tests {
    use super::*;
    use i2pr_i2pcontrol_client::EndpointIntent;
    use serde_json::{Value as Json, json};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll, Waker};
    use tokio::sync::{mpsc, oneshot};
    use tokio::task::yield_now;
    use tokio::time::{advance, timeout};

    const PASSWORD: &str = "fixture-password";
    const TOKEN: &str = "fixture-token";
    const FIELDS: [Field; COUNT] = [
        Field::Version,
        Field::Uptime,
        Field::Status,
        Field::NetworkStatus,
        Field::KnownPeers,
        Field::ActivePeers,
    ];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Method {
        Authenticate,
        Read(Field),
    }
    enum Answer {
        Auth,
        Number(i64),
        Text(&'static str),
        Missing,
        Error(i64),
        WrongId,
        Reflected,
        LongText,
        Oversized,
        Unavailable,
        TransportFail,
        Panic,
    }
    struct Call {
        id: u64,
        method: Method,
        answer: oneshot::Sender<Answer>,
    }
    impl Call {
        fn reply(self, answer: Answer) {
            assert!(self.answer.send(answer).is_ok());
        }
    }
    #[derive(Default)]
    struct Stats {
        current: AtomicUsize,
        peak: AtomicUsize,
        started: AtomicUsize,
    }
    struct Flight(Arc<Stats>);
    impl Flight {
        fn new(stats: Arc<Stats>) -> Self {
            let current = stats.current.fetch_add(1, Ordering::SeqCst) + 1;
            stats.peak.fetch_max(current, Ordering::SeqCst);
            stats.started.fetch_add(1, Ordering::SeqCst);
            Self(stats)
        }
    }
    impl Drop for Flight {
        fn drop(&mut self) {
            self.0.current.fetch_sub(1, Ordering::SeqCst);
        }
    }
    struct Fixture {
        calls: mpsc::Sender<Call>,
        stats: Arc<Stats>,
    }
    impl Transport for Fixture {
        fn exchange<'a>(&'a mut self, request: &'a WireRequest) -> Exchange<'a> {
            Box::pin(async move {
                let _flight = Flight::new(self.stats.clone());
                // The fixture's transport validates exact real client wire only here.
                let wire: Json = serde_json::from_slice(request.bytes()).expect("fixture decode");
                let id = request.id();
                assert_eq!(wire["id"], id);
                assert_eq!(wire["jsonrpc"], "2.0");
                let method = match wire["method"].as_str().expect("method") {
                    "Authenticate" => {
                        assert_eq!(wire["params"]["API"], 1);
                        assert_eq!(wire["params"]["Password"], PASSWORD);
                        Method::Authenticate
                    }
                    "RouterInfo" => {
                        assert_eq!(wire["params"]["Token"], TOKEN);
                        let field = FIELDS
                            .into_iter()
                            .find(|f| {
                                wire["params"]
                                    .as_object()
                                    .unwrap()
                                    .contains_key(f.selector().key())
                            })
                            .expect("selector");
                        assert_eq!(wire["params"].as_object().unwrap().len(), 2);
                        assert_eq!(wire["params"][field.selector().key()], Json::Null);
                        Method::Read(field)
                    }
                    _ => panic!("unexpected fixture method"),
                };
                drop(wire);
                let (tx, rx) = oneshot::channel();
                self.calls
                    .send(Call {
                        id,
                        method,
                        answer: tx,
                    })
                    .await
                    .map_err(|_| TransportError)?;
                let answer = rx.await.map_err(|_| TransportError)?;
                let result = match answer {
                    Answer::Auth => {
                        assert_eq!(method, Method::Authenticate);
                        json!({"jsonrpc":"2.0","id":id,"result":{"API":1,"Token":TOKEN}})
                    }
                    Answer::Missing => json!({"jsonrpc":"2.0","id":id,"result":{}}),
                    Answer::Error(code) => {
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":"fixture"}})
                    }
                    Answer::WrongId => json!({"jsonrpc":"2.0","id":id+100,"result":{}}),
                    Answer::Unavailable => {
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"RouterInfo selector source is unavailable"}})
                    }
                    Answer::Oversized => return Ok(Zeroizing::new(vec![b' '; 1_048_577])),
                    Answer::TransportFail => return Err(TransportError),
                    Answer::Panic => panic!("fixture transport panic"),
                    other => {
                        let Method::Read(field) = method else {
                            panic!("read expected")
                        };
                        let value = match other {
                            Answer::Number(n) => json!(n),
                            Answer::Text(s) => json!(s),
                            Answer::Reflected => json!(TOKEN),
                            Answer::LongText => json!("x".repeat(MAX_TEXT + 1)),
                            _ => unreachable!(),
                        };
                        json!({"jsonrpc":"2.0","id":id,"result":{field.selector().key():value}})
                    }
                };
                Ok(Zeroizing::new(serde_json::to_vec(&result).unwrap()))
            })
        }
    }
    fn pair() -> (Cache, Owner, mpsc::Receiver<Call>, Arc<Stats>) {
        let client = Client::new(
            EndpointIntent::http_loopback("127.0.0.1", 7650, "/").unwrap(),
            Zeroizing::new(PASSWORD.to_owned()),
        )
        .unwrap();
        let (tx, rx) = mpsc::channel(1);
        let stats = Arc::new(Stats::default());
        let (cache, owner) = Owner::spawn(
            client,
            Fixture {
                calls: tx,
                stats: stats.clone(),
            },
        );
        (cache, owner, rx, stats)
    }
    async fn call(rx: &mut mpsc::Receiver<Call>, method: Method) -> Call {
        let item = timeout(Duration::from_millis(20), rx.recv())
            .await
            .expect("worker wake")
            .expect("call");
        assert_eq!(item.method, method);
        item
    }
    async fn auth(rx: &mut mpsc::Receiver<Call>, field: Field) -> Call {
        let a = call(rx, Method::Authenticate).await;
        let id = a.id;
        a.reply(Answer::Auth);
        let b = call(rx, Method::Read(field)).await;
        assert!(b.id > id);
        b
    }
    async fn eventually(cache: &Cache, field: Field, wanted: View) {
        for _ in 0..100 {
            if cache.lookup(field) == wanted {
                return;
            }
            yield_now().await;
        }
        assert_eq!(cache.lookup(field), wanted);
    }
    fn status(x: Disposition) -> View {
        View::Status(x)
    }
    fn fresh(n: i64) -> View {
        View::Fresh(Value::Integer(n))
    }
    fn stale(value: Value, refresh: Disposition) -> View {
        View::Stale { value, refresh }
    }

    #[tokio::test(start_paused = true)]
    async fn real_async_admission_wakeup_coalesces_and_bounds_all_fields() {
        let (cache, owner, mut rx, stats) = pair();
        // Admission can precede the worker's first poll; no missed notification.
        for _ in 0..1000 {
            assert_eq!(cache.lookup(Field::Version), status(Disposition::Pending));
        }
        for field in FIELDS[1..].iter().copied() {
            assert_eq!(cache.lookup(field), status(Disposition::Pending));
        }
        {
            let state = cache.0.lock();
            assert_eq!(state.queue.len(), COUNT);
            assert_eq!(
                cache.lookup(Field::Version),
                status(Disposition::Unavailable)
            );
        }
        auth(&mut rx, Field::Version)
            .await
            .reply(Answer::Text("1.2"));
        for (i, field) in FIELDS[1..].iter().copied().enumerate() {
            let item = call(&mut rx, Method::Read(field)).await;
            if field == Field::Status {
                item.reply(Answer::Text("ready"));
            } else {
                item.reply(Answer::Number(i as i64 + 1));
            }
        }
        eventually(
            &cache,
            Field::Version,
            View::Fresh(Value::Text("1.2".into())),
        )
        .await;
        eventually(&cache, Field::ActivePeers, fresh(5)).await;
        assert_eq!(stats.started.load(Ordering::SeqCst), COUNT + 1);
        assert_eq!(stats.peak.load(Ordering::SeqCst), 1);
        assert_eq!(cache.0.lock().queue.len(), 0);
        // Second wake after worker idle: expired fresh value re-admitted once.
        advance(FRESH).await;
        assert_eq!(
            cache.lookup(Field::Version),
            stale(Value::Text("1.2".into()), Disposition::Pending)
        );
        call(&mut rx, Method::Read(Field::Version))
            .await
            .reply(Answer::Text("1.3"));
        eventually(
            &cache,
            Field::Version,
            View::Fresh(Value::Text("1.3".into())),
        )
        .await;
        assert_eq!(owner.shutdown().await, Shutdown::Joined);
        assert_eq!(stats.current.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn absolute_deadline_spans_auth_read_and_reauth_and_fences_old_reply() {
        let (cache, owner, mut rx, stats) = pair();
        assert_eq!(cache.lookup(Field::Uptime), status(Disposition::Pending));
        let a = call(&mut rx, Method::Authenticate).await;
        advance(Duration::from_millis(1000)).await;
        a.reply(Answer::Auth);
        let r = call(&mut rx, Method::Read(Field::Uptime)).await;
        advance(Duration::from_millis(500)).await;
        r.reply(Answer::Error(-32003));
        let old = call(&mut rx, Method::Authenticate).await;
        let id = old.id;
        advance(Duration::from_millis(500)).await;
        eventually(&cache, Field::Uptime, status(Disposition::Unavailable)).await;
        for _ in 0..10 {
            yield_now().await;
        }
        assert!(old.answer.send(Answer::Auth).is_err());
        assert_eq!(stats.current.load(Ordering::SeqCst), 0);
        assert_eq!(stats.started.load(Ordering::SeqCst), 3);
        advance(BACKOFF).await;
        assert_eq!(cache.lookup(Field::Uptime), status(Disposition::Pending));
        let new = call(&mut rx, Method::Authenticate).await;
        assert!(new.id > id);
        new.reply(Answer::Auth);
        call(&mut rx, Method::Read(Field::Uptime))
            .await
            .reply(Answer::Number(8));
        eventually(&cache, Field::Uptime, fresh(8)).await;
        assert_eq!(owner.shutdown().await, Shutdown::Joined);
    }

    #[tokio::test(start_paused = true)]
    async fn explicit_token_rejection_allows_one_bounded_reauth_not_a_third_attempt() {
        for recovered in [true, false] {
            let (cache, owner, mut rx, stats) = pair();
            cache.lookup(Field::Uptime);
            let read = auth(&mut rx, Field::Uptime).await;
            let old_id = read.id;
            read.reply(Answer::Error(-32003));
            let replay = auth(&mut rx, Field::Uptime).await;
            assert!(replay.id > old_id);
            if recovered {
                replay.reply(Answer::Number(11));
                eventually(&cache, Field::Uptime, fresh(11)).await;
            } else {
                replay.reply(Answer::Error(-32003));
                eventually(&cache, Field::Uptime, status(Disposition::Failed)).await;
            }
            assert_eq!(stats.started.load(Ordering::SeqCst), MAX_EXCHANGES);
            assert_eq!(stats.peak.load(Ordering::SeqCst), 1);
            assert_eq!(owner.shutdown().await, Shutdown::Joined);
            assert!(rx.recv().await.is_none());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn queued_deadlines_do_not_generate_late_transport_work() {
        let (cache, owner, mut rx, stats) = pair();
        for field in FIELDS {
            assert_eq!(cache.lookup(field), status(Disposition::Pending));
        }
        let first = call(&mut rx, Method::Authenticate).await;
        advance(DEADLINE).await;
        for _ in 0..30 {
            yield_now().await;
        }
        for field in FIELDS {
            assert_eq!(cache.lookup(field), status(Disposition::Unavailable));
        }
        assert!(first.answer.send(Answer::Auth).is_err());
        assert_eq!(stats.started.load(Ordering::SeqCst), 1);
        assert_eq!(cache.0.lock().queue.len(), 0);
        assert_eq!(owner.shutdown().await, Shutdown::Joined);
    }

    #[tokio::test(start_paused = true)]
    async fn stale_failure_unknown_and_unsupported_are_distinct_and_bounded() {
        let (cache, owner, mut rx, _) = pair();
        cache.lookup(Field::Version);
        auth(&mut rx, Field::Version)
            .await
            .reply(Answer::Text("1.0"));
        eventually(
            &cache,
            Field::Version,
            View::Fresh(Value::Text("1.0".into())),
        )
        .await;
        advance(FRESH).await;
        assert_eq!(
            cache.lookup(Field::Version),
            stale(Value::Text("1.0".into()), Disposition::Pending)
        );
        call(&mut rx, Method::Read(Field::Version))
            .await
            .reply(Answer::TransportFail);
        eventually(
            &cache,
            Field::Version,
            stale(Value::Text("1.0".into()), Disposition::Failed),
        )
        .await;
        advance(BACKOFF).await;
        cache.lookup(Field::Version);
        auth(&mut rx, Field::Version).await.reply(Answer::Missing);
        eventually(&cache, Field::Version, status(Disposition::Unknown)).await;
        advance(BACKOFF).await;
        cache.lookup(Field::Version);
        call(&mut rx, Method::Read(Field::Version))
            .await
            .reply(Answer::Error(-32601));
        eventually(&cache, Field::Version, status(Disposition::Unsupported)).await;
        cache.lookup(Field::Uptime);
        auth(&mut rx, Field::Uptime).await.reply(Answer::Number(-7));
        eventually(&cache, Field::Uptime, status(Disposition::Unknown)).await;
        cache.lookup(Field::KnownPeers);
        call(&mut rx, Method::Read(Field::KnownPeers))
            .await
            .reply(Answer::Number(0));
        eventually(&cache, Field::KnownPeers, fresh(0)).await;
        advance(STALE).await;
        assert_eq!(
            cache.lookup(Field::KnownPeers),
            status(Disposition::Pending)
        );
        call(&mut rx, Method::Read(Field::KnownPeers))
            .await
            .reply(Answer::Number(4));
        eventually(&cache, Field::KnownPeers, fresh(4)).await;
        assert_eq!(owner.shutdown().await, Shutdown::Joined);
    }

    #[tokio::test(start_paused = true)]
    async fn wrong_id_and_secret_reflection_never_project_raw_values() {
        let (cache, owner, mut rx, _) = pair();
        cache.lookup(Field::Version);
        auth(&mut rx, Field::Version).await.reply(Answer::Reflected);
        eventually(&cache, Field::Version, status(Disposition::Failed)).await;
        cache.lookup(Field::Status);
        auth(&mut rx, Field::Status).await.reply(Answer::WrongId);
        eventually(&cache, Field::Status, status(Disposition::Failed)).await;
        advance(BACKOFF).await;
        cache.lookup(Field::Version);
        auth(&mut rx, Field::Version)
            .await
            .reply(Answer::Text("bad\ncontrol"));
        eventually(&cache, Field::Version, status(Disposition::Unknown)).await;
        assert_eq!(owner.shutdown().await, Shutdown::Joined);
    }

    #[tokio::test(start_paused = true)]
    async fn bounded_projection_and_typed_remote_failure_are_not_guesses() {
        let (cache, owner, mut rx, _) = pair();
        cache.lookup(Field::Version);
        auth(&mut rx, Field::Version).await.reply(Answer::LongText);
        eventually(&cache, Field::Version, status(Disposition::Unknown)).await;
        cache.lookup(Field::Status);
        call(&mut rx, Method::Read(Field::Status))
            .await
            .reply(Answer::Oversized);
        eventually(&cache, Field::Status, status(Disposition::Failed)).await;
        cache.lookup(Field::Uptime);
        auth(&mut rx, Field::Uptime)
            .await
            .reply(Answer::Unavailable);
        eventually(&cache, Field::Uptime, status(Disposition::Unavailable)).await;
        cache.lookup(Field::ActivePeers);
        auth(&mut rx, Field::ActivePeers)
            .await
            .reply(Answer::Error(-32602));
        eventually(&cache, Field::ActivePeers, status(Disposition::Failed)).await;
        assert_eq!(owner.shutdown().await, Shutdown::Joined);
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_cancels_active_and_queued_work_before_join_and_fences_handles() {
        let (cache, owner, mut rx, stats) = pair();
        cache.lookup(Field::Version);
        let active = call(&mut rx, Method::Authenticate).await;
        cache.lookup(Field::Uptime);
        let clone = cache.clone();
        assert_eq!(owner.shutdown().await, Shutdown::Joined);
        assert!(active.answer.send(Answer::Auth).is_err());
        assert_eq!(stats.current.load(Ordering::SeqCst), 0);
        assert_eq!(stats.started.load(Ordering::SeqCst), 1);
        for field in FIELDS {
            assert_eq!(clone.lookup(field), status(Disposition::Unavailable));
        }
        assert_eq!(cache.0.lock().queue.len(), 0);
        assert!(rx.recv().await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_or_cancelling_owner_fences_and_aborts_the_real_task() {
        for cancelling_shutdown in [false, true] {
            let (cache, owner, mut rx, stats) = pair();
            cache.lookup(Field::Version);
            let active = call(&mut rx, Method::Authenticate).await;
            if cancelling_shutdown {
                let mut future = Box::pin(owner.shutdown());
                let mut cx = Context::from_waker(Waker::noop());
                assert!(matches!(future.as_mut().poll(&mut cx), Poll::Pending));
                drop(future);
            } else {
                drop(owner);
            }
            assert_eq!(
                cache.lookup(Field::Version),
                status(Disposition::Unavailable)
            );
            for _ in 0..20 {
                yield_now().await;
            }
            assert!(active.answer.send(Answer::Auth).is_err());
            assert_eq!(stats.current.load(Ordering::SeqCst), 0);
            assert!(rx.recv().await.is_none());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn clock_sample_under_lock_fences_on_regression_and_drops_transport() {
        let (cache, owner, mut rx, stats) = pair();
        cache.lookup(Field::Version);
        let active = call(&mut rx, Method::Authenticate).await;
        // Synthetic backwards observation; no public timestamp input.
        cache.0.lock().clock = Some(Instant::now() + Duration::from_secs(1));
        assert_eq!(
            cache.lookup(Field::Status),
            status(Disposition::Unavailable)
        );
        assert_eq!(owner.shutdown().await, Shutdown::Joined);
        assert!(active.answer.send(Answer::Auth).is_err());
        assert_eq!(stats.current.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn concurrent_ui_threads_coalesce_without_waiting_on_active_transport() {
        let (cache, owner, mut rx, stats) = pair();
        assert_eq!(cache.lookup(Field::Version), status(Disposition::Pending));
        let first = call(&mut rx, Method::Authenticate).await;
        let handles = cache.clone();
        tokio::task::spawn_blocking(move || {
            std::thread::scope(|scope| {
                let barrier = Arc::new(std::sync::Barrier::new(8));
                for _ in 0..8 {
                    let cache = handles.clone();
                    let barrier = barrier.clone();
                    scope.spawn(move || {
                        barrier.wait();
                        for _ in 0..250 {
                            let view = cache.lookup(Field::Version);
                            assert!(matches!(
                                view,
                                View::Status(Disposition::Pending | Disposition::Unavailable)
                            ));
                        }
                    });
                }
            });
        })
        .await
        .unwrap();
        assert_eq!(stats.started.load(Ordering::SeqCst), 1);
        assert_eq!(cache.0.lock().queue.len(), 0);
        first.reply(Answer::Auth);
        call(&mut rx, Method::Read(Field::Version))
            .await
            .reply(Answer::Text("concurrent"));
        eventually(
            &cache,
            Field::Version,
            View::Fresh(Value::Text("concurrent".into())),
        )
        .await;
        assert_eq!(stats.started.load(Ordering::SeqCst), 2);
        assert_eq!(owner.shutdown().await, Shutdown::Joined);
    }

    #[tokio::test(start_paused = true)]
    async fn independent_owner_shutdown_never_fences_new_owner() {
        let (old_cache, old_owner, mut old_rx, old_stats) = pair();
        old_cache.lookup(Field::Uptime);
        let old_call = call(&mut old_rx, Method::Authenticate).await;
        let (new_cache, new_owner, mut new_rx, new_stats) = pair();
        new_cache.lookup(Field::Uptime);
        let new_call = auth(&mut new_rx, Field::Uptime).await;
        assert_eq!(old_owner.shutdown().await, Shutdown::Joined);
        assert!(old_call.answer.send(Answer::Auth).is_err());
        assert_eq!(
            old_cache.lookup(Field::Uptime),
            status(Disposition::Unavailable)
        );
        new_call.reply(Answer::Number(9));
        eventually(&new_cache, Field::Uptime, fresh(9)).await;
        assert_eq!(new_owner.shutdown().await, Shutdown::Joined);
        assert_eq!(old_stats.current.load(Ordering::SeqCst), 0);
        assert_eq!(new_stats.current.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn worker_panic_fences_and_releases_transport() {
        let (cache, owner, mut rx, stats) = pair();
        cache.lookup(Field::Version);
        call(&mut rx, Method::Authenticate)
            .await
            .reply(Answer::Panic);
        for _ in 0..20 {
            yield_now().await;
        }
        assert_eq!(
            cache.lookup(Field::Version),
            status(Disposition::Unavailable)
        );
        assert_eq!(stats.current.load(Ordering::SeqCst), 0);
        assert_eq!(owner.shutdown().await, Shutdown::Failed);
    }
}
