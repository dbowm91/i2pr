//! Host-only bounded read of an already selected immutable object descriptor.
//!
//! This primitive has no locator, storage grant, decoder, encryption or guest
//! dispatch. A future trusted owner must resolve a typed current record and
//! enforce aggregate admission before transferring its private descriptor.

use std::fs::File;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use i2pr_app_proto::{AppId, AppInstanceId, PublisherId};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const MAX_OBJECT_BYTES: u32 = 25 * 1024 * 1024;
pub const MAX_READ_CHUNK: usize = 2048;
pub const MAX_READ_LIFETIME: Duration = Duration::from_secs(30);

/// Non-serializable host bookkeeping, not proof of authorization. The trusted
/// caller supplies the exact *current* binding on each operation, including
/// the record identity resolved by its own closed typed catalog.
#[derive(Clone, PartialEq, Eq)]
pub struct ReadBinding {
    publisher: PublisherId,
    app: AppId,
    instance: AppInstanceId,
    policy_generation: u64,
    owner_epoch: u64,
    record_id: [u8; 32],
    revision: u32,
}

impl ReadBinding {
    pub fn new(
        publisher: PublisherId,
        app: AppId,
        instance: AppInstanceId,
        policy_generation: u64,
        owner_epoch: u64,
        record_id: [u8; 32],
        revision: u32,
    ) -> Result<Self, ReadError> {
        let fingerprint = publisher.as_str();
        if fingerprint.len() != 64
            || !fingerprint
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || policy_generation == 0
            || owner_epoch == 0
            || revision == 0
        {
            return Err(ReadError::Invalid);
        }
        Ok(Self {
            publisher,
            app,
            instance,
            policy_generation,
            owner_epoch,
            record_id,
            revision,
        })
    }
}

/// Expected encoded bytes from the trusted catalog; no guest-selected digest.
#[derive(Clone, Copy)]
pub struct ObjectExpectation {
    pub length: u32,
    pub digest: [u8; 32],
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ReadError {
    #[error("invalid durable read parameters")]
    Invalid,
    #[error("durable read owner or record fence changed")]
    Fenced,
    #[error("durable read expired")]
    Deadline,
    #[error("durable read canceled")]
    Canceled,
    #[error("durable object verification failed")]
    Corrupt,
    #[error("durable read is closed")]
    Closed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    dev: u64,
    ino: u64,
    uid: u32,
    size: u64,
    mtime: i64,
    mtime_ns: i64,
    ctime: i64,
    ctime_ns: i64,
}

fn stamp(file: &File) -> Result<Stamp, ReadError> {
    let meta = file.metadata().map_err(|_| ReadError::Corrupt)?;
    if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o7777 != 0o600 {
        return Err(ReadError::Corrupt);
    }
    Ok(Stamp {
        dev: meta.dev(),
        ino: meta.ino(),
        uid: meta.uid(),
        size: meta.len(),
        mtime: meta.mtime(),
        mtime_ns: meta.mtime_nsec(),
        ctime: meta.ctime(),
        ctime_ns: meta.ctime_nsec(),
    })
}

fn checkpoint(deadline: Instant, cancel: &AtomicBool) -> Result<(), ReadError> {
    if cancel.load(Ordering::Acquire) {
        return Err(ReadError::Canceled);
    }
    if Instant::now() >= deadline {
        return Err(ReadError::Deadline);
    }
    Ok(())
}

/// Bounded chunk. Bytes remain provisional until the lease verifies EOF.
pub struct ReadChunk {
    pub offset: u32,
    pub bytes: Vec<u8>,
    pub eof: bool,
}

/// One blocking, private read lease over one already-open regular file.
/// No path is ever accepted or reopened. An enclosing host owner is responsible
/// for checking catalog revision, fencing live sessions, and closing leases
/// before replacing or collecting the backing object.
pub struct VerifiedReadLease {
    binding: ReadBinding,
    file: Option<File>,
    expected: ObjectExpectation,
    identity: Stamp,
    deadline: Instant,
    offset: u32,
    delivered: Sha256,
}

impl VerifiedReadLease {
    /// The caller transfers an exclusively owned descriptor already opened
    /// read-only in its host-owned storage. It must not pass arbitrary guest
    /// files or rely on this method for path containment or authorization.
    ///
    /// Verification hashes at most 25 MiB once, in 2 KiB chunks. Absolute
    /// deadline and cancellation checkpoints are cooperative, not a hard
    /// timeout for a blocked filesystem syscall.
    pub fn open(
        binding: ReadBinding,
        file: File,
        expected: ObjectExpectation,
        lifetime: Duration,
        cancel: &AtomicBool,
    ) -> Result<Self, ReadError> {
        if !(1..=MAX_OBJECT_BYTES).contains(&expected.length)
            || lifetime.is_zero()
            || lifetime > MAX_READ_LIFETIME
        {
            return Err(ReadError::Invalid);
        }
        let deadline = Instant::now()
            .checked_add(lifetime)
            .ok_or(ReadError::Invalid)?;
        checkpoint(deadline, cancel)?;
        let identity = stamp(&file)?;
        if identity.size != u64::from(expected.length) {
            return Err(ReadError::Corrupt);
        }
        let mut verified = Sha256::new();
        let mut buffer = [0u8; MAX_READ_CHUNK];
        let mut offset = 0u32;
        while offset < expected.length {
            checkpoint(deadline, cancel)?;
            let count = (expected.length - offset).min(MAX_READ_CHUNK as u32) as usize;
            file.read_exact_at(&mut buffer[..count], u64::from(offset))
                .map_err(|_| ReadError::Corrupt)?;
            verified.update(&buffer[..count]);
            offset += count as u32;
        }
        checkpoint(deadline, cancel)?;
        if <[u8; 32]>::from(verified.finalize()) != expected.digest || stamp(&file)? != identity {
            return Err(ReadError::Corrupt);
        }
        checkpoint(deadline, cancel)?;
        Ok(Self {
            binding,
            file: Some(file),
            expected,
            identity,
            deadline,
            offset: 0,
            delivered: Sha256::new(),
        })
    }

    pub fn close(&mut self) {
        self.file.take();
    }

    pub fn is_closed(&self) -> bool {
        self.file.is_none()
    }

    /// Closes an idle expired or canceled lease; the host worker must call
    /// this during idle turns. No background thread is created here.
    pub fn reap(&mut self, cancel: &AtomicBool) -> Result<(), ReadError> {
        if self.is_closed() {
            return Err(ReadError::Closed);
        }
        let result = checkpoint(self.deadline, cancel);
        if result.is_err() {
            self.close();
        }
        result
    }

    /// The current binding is trusted host bookkeeping, never guest wire
    /// input. A changed binding or any refused read retires this lease;
    /// callers must reopen from offset zero instead of replaying a chunk.
    pub fn read(
        &mut self,
        current: &ReadBinding,
        offset: u32,
        max_bytes: usize,
        cancel: &AtomicBool,
    ) -> Result<ReadChunk, ReadError> {
        let result = self.read_inner(current, offset, max_bytes, cancel);
        if !matches!(&result, Ok(chunk) if !chunk.eof) {
            self.close();
        }
        result
    }

    fn read_inner(
        &mut self,
        current: &ReadBinding,
        offset: u32,
        max_bytes: usize,
        cancel: &AtomicBool,
    ) -> Result<ReadChunk, ReadError> {
        let file = self.file.as_ref().ok_or(ReadError::Closed)?;
        if current != &self.binding {
            return Err(ReadError::Fenced);
        }
        if offset != self.offset || !(1..=MAX_READ_CHUNK).contains(&max_bytes) {
            return Err(ReadError::Invalid);
        }
        checkpoint(self.deadline, cancel)?;
        if stamp(file)? != self.identity {
            return Err(ReadError::Corrupt);
        }
        let count = (self.expected.length - offset).min(max_bytes as u32) as usize;
        let mut bytes = vec![0u8; count];
        file.read_exact_at(&mut bytes, u64::from(offset))
            .map_err(|_| ReadError::Corrupt)?;
        checkpoint(self.deadline, cancel)?;
        if stamp(file)? != self.identity {
            return Err(ReadError::Corrupt);
        }
        self.delivered.update(&bytes);
        self.offset += count as u32;
        let eof = self.offset == self.expected.length;
        if eof && <[u8; 32]>::from(self.delivered.clone().finalize()) != self.expected.digest {
            return Err(ReadError::Corrupt);
        }
        checkpoint(self.deadline, cancel)?;
        Ok(ReadChunk { offset, bytes, eof })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    fn binding(
        publisher: char,
        generation: u64,
        epoch: u64,
        instance: u128,
        revision: u32,
    ) -> ReadBinding {
        ReadBinding::new(
            PublisherId::parse(publisher.to_string().repeat(64)).unwrap(),
            AppId::parse("mail").unwrap(),
            AppInstanceId::new(instance).unwrap(),
            generation,
            epoch,
            [7; 32],
            revision,
        )
        .unwrap()
    }

    fn expected() -> (Vec<u8>, ObjectExpectation) {
        // Independent hashlib.sha256(bytes(i % 251 for i in range(4097))).
        let data = (0..4097).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        let hex = "a16560d668b843fb3be99ace41dbd18471f342bd3255a1d21204b35e43f74436";
        let digest =
            std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap());
        (
            data,
            ObjectExpectation {
                length: 4097,
                digest,
            },
        )
    }

    fn fixture(dir: &tempfile::TempDir, bytes: &[u8]) -> File {
        let path = dir.path().join("opaque");
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        file.write_all(bytes).unwrap();
        file.sync_all().unwrap();
        drop(file);
        File::open(path).unwrap()
    }

    #[test]
    fn actual_descriptor_sequential_chunks_and_eof_close() {
        let dir = tempfile::tempdir().unwrap();
        let (data, expected) = expected();
        let cancel = AtomicBool::new(false);
        let current = binding('a', 7, 2, 1, 3);
        let mut lease = VerifiedReadLease::open(
            current.clone(),
            fixture(&dir, &data),
            expected,
            MAX_READ_LIFETIME,
            &cancel,
        )
        .unwrap();
        let mut received = Vec::new();
        for count in [2048, 2048, 1] {
            let chunk = lease
                .read(&current, received.len() as u32, MAX_READ_CHUNK, &cancel)
                .unwrap();
            assert_eq!(chunk.offset, received.len() as u32);
            assert_eq!(chunk.bytes.len(), count);
            received.extend_from_slice(&chunk.bytes);
            assert_eq!(chunk.eof, received.len() == data.len());
        }
        assert_eq!(received, data);
        assert!(lease.is_closed());
        assert!(matches!(
            lease.read(&current, 4097, 1, &cancel),
            Err(ReadError::Closed)
        ));
    }

    #[test]
    fn current_binding_cancel_deadline_and_sequence_fence_close() {
        let dir = tempfile::tempdir().unwrap();
        let (data, expected) = expected();
        let original = fixture(&dir, &data);
        drop(original);
        let path = dir.path().join("opaque");
        let cancel = AtomicBool::new(false);
        let current = binding('a', 7, 2, 1, 3);
        let open = || {
            VerifiedReadLease::open(
                current.clone(),
                File::open(&path).unwrap(),
                expected,
                MAX_READ_LIFETIME,
                &cancel,
            )
            .unwrap()
        };
        for wrong in [
            binding('b', 7, 2, 1, 3),
            binding('a', 8, 2, 1, 3),
            binding('a', 7, 3, 1, 3),
            binding('a', 7, 2, 2, 3),
            binding('a', 7, 2, 1, 4),
        ] {
            let mut lease = open();
            assert!(matches!(
                lease.read(&wrong, 0, 1, &cancel),
                Err(ReadError::Fenced)
            ));
            assert!(lease.is_closed());
        }
        let mut lease = open();
        assert!(matches!(
            lease.read(&current, 1, 1, &cancel),
            Err(ReadError::Invalid)
        ));
        assert!(lease.is_closed());
        let mut lease = open();
        cancel.store(true, Ordering::Release);
        assert_eq!(lease.reap(&cancel), Err(ReadError::Canceled));
        assert!(lease.is_closed());
        assert!(matches!(
            VerifiedReadLease::open(
                current.clone(),
                File::open(&path).unwrap(),
                expected,
                MAX_READ_LIFETIME,
                &cancel
            ),
            Err(ReadError::Canceled)
        ));
        cancel.store(false, Ordering::Release);
        let mut lease = open();
        // Deterministic expired boundary; the actual read/reap uses Instant.
        lease.deadline = Instant::now();
        assert_eq!(lease.reap(&cancel), Err(ReadError::Deadline));
        assert!(lease.is_closed());
    }

    #[test]
    fn wrong_object_and_modified_fd_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        let (data, expected) = expected();
        let file = fixture(&dir, &data);
        let path = dir.path().join("opaque");
        let cancel = AtomicBool::new(false);
        let current = binding('a', 7, 2, 1, 3);
        let wrong = ObjectExpectation {
            digest: [0; 32],
            ..expected
        };
        assert!(matches!(
            VerifiedReadLease::open(current.clone(), file, wrong, MAX_READ_LIFETIME, &cancel),
            Err(ReadError::Corrupt)
        ));
        let mut lease = VerifiedReadLease::open(
            current.clone(),
            File::open(&path).unwrap(),
            expected,
            MAX_READ_LIFETIME,
            &cancel,
        )
        .unwrap();
        let first = lease.read(&current, 0, MAX_READ_CHUNK, &cancel).unwrap();
        assert!(!first.eof);
        let mut changed = OpenOptions::new().append(true).open(&path).unwrap();
        changed.write_all(b"synthetic").unwrap();
        changed.sync_all().unwrap();
        assert!(matches!(
            lease.read(&current, 2048, MAX_READ_CHUNK, &cancel),
            Err(ReadError::Corrupt)
        ));
        assert!(lease.is_closed());
    }
}
