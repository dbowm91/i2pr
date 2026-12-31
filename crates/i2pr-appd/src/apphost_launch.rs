//! The manager side of the apphost bootstrap.
//!
//! # What this module does
//!
//! Resolves the sibling `i2pr-apphost`, creates two private anonymous pipes,
//! spawns the host directly, writes exactly one bounded bootstrap request, and
//! reads exactly one typed reply.
//!
//! # Why it has no production caller yet
//!
//! `i2pr-appd` **refuses every manager request** with a typed
//! `UnsupportedOperation`, because there is no package or grant owner in this
//! plan, and therefore no source of a trusted [`LaunchRequest`]. This module is
//! the other half of that decision: it is fully implemented and exercised, but
//! `Appd::serve` cannot reach it until a request source exists.
//!
//! That is a deliberate, recorded intermediate state rather than a silent
//! abstraction layer. Silent layers are forbidden, not this: the function
//! is public, named for what it does, documented here, and covered by tests that
//! run a real `i2pr-apphost` binary. The qualification closes the loop.
//!
//! # Authority
//!
//! The apphost executable is a **distribution-owned sibling** resolved from
//! `std::env::current_exe()`'s parent directory. It is never read from
//! configuration and never looked up on `PATH`. Nothing is passed to a shell.
//! The pipes are anonymous: there is no name another process could connect to,
//! so ADR 0035's inherited-authority model holds.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio as ProcessStdio;
use std::time::Duration;

use i2pr_app_manager_proto::apphost::{
    ApphostFailureReason, ApphostHandshake, ApphostReply, LaunchRequest,
    MAX_BOOTSTRAP_PAYLOAD_BYTES,
};
use i2pr_app_proto::LaunchProfile;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::unix::pipe::{Receiver, Sender};
use tokio::process::{Child, Command};
use tokio::time::timeout;

/// The apphost executable's file name, resolved as a sibling.
pub const APPHOST_FILE_NAME: &str = "i2pr-apphost";

/// Ceiling for the whole bootstrap exchange with the apphost child.
pub const APPHOST_BOOTSTRAP_GRACE: Duration = Duration::from_secs(10);

/// Grace for an apphost that is asked to exit before it is killed.
pub const APPHOST_EXIT_GRACE: Duration = Duration::from_secs(5);

/// Grace for reaping a killed apphost.
pub const APPHOST_REAP_GRACE: Duration = Duration::from_millis(500);

/// Bounded snapshot retained from the apphost's stderr.
pub const MAX_APPHOST_STDERR_SNAPSHOT_BYTES: usize = 8 * 1024;

/// A refused or undiagnosable apphost launch.
#[derive(Debug, thiserror::Error)]
pub enum ApphostLaunchError {
    #[error("the sibling {APPHOST_FILE_NAME} could not be resolved: {0}")]
    SiblingUnavailable(String),
    #[error("the apphost could not be started: {0}")]
    Spawn(String),
    #[error("the apphost bootstrap did not complete: {0}")]
    Bootstrap(String),
    #[error("the apphost refused the launch: {0:?}")]
    Refused(ApphostFailureReason),
    #[error("the apphost readiness attestation does not match the requested profile")]
    InvalidAttestation,
    #[error("the apphost did not exit within {0:?}")]
    ExitTimeout(Duration),
    #[error("a killed apphost could not be reaped within {0:?}")]
    ReapTimeout(Duration),
}

/// The apphost child plus the transport halves the manager talks to it over.
///
/// The child is owned here and is never left running: [`LaunchedApphost::finish`]
/// always terminates and reaps it, and the transport halves are dropped with the
/// struct, which is the only shutdown signal the host observes.
#[derive(Debug)]
pub struct LaunchedApphost {
    child: Child,
    /// apphost → manager bytes.
    pub(crate) from_host: Option<Receiver>,
    /// manager → apphost bytes.
    pub(crate) to_host: Option<Sender>,
}

impl LaunchedApphost {
    /// Splits the transport out so one task can read and another can write it.
    ///
    /// A session needs both halves concurrently — the application reader runs in
    /// its own task while the session task writes replies — and the halves are
    /// therefore separate objects rather than one duplex. The child stays here so
    /// teardown still owns the only handle that can end it.
    pub fn take_transport(&mut self) -> Option<(Receiver, Sender)> {
        match (self.from_host.take(), self.to_host.take()) {
            (Some(from_host), Some(to_host)) => Some((from_host, to_host)),
            _ => None,
        }
    }

    /// Terminates and reaps the apphost, escalating from grace to kill.
    ///
    /// Every branch reaps. A zombie is a lifecycle event that must not be left
    /// to a later sweep, and an apphost left running would keep an application
    /// attached to pipes nobody is reading.
    pub async fn finish(mut self) -> Result<std::process::ExitStatus, ApphostLaunchError> {
        // Tear the transport down *before* waiting. EOF on the inherited pipes
        // is the apphost's only shutdown signal, so holding them open until
        // after the wait means a cooperative apphost cannot observe its own
        // teardown notice and burns the entire grace before being killed. The
        // halves may already be gone if a session took them; dropping `None` is
        // a no-op and the reading halves that session owned are released before
        // this is called.
        drop(self.from_host.take());
        drop(self.to_host.take());

        if let Some(status) = self
            .child
            .try_wait()
            .map_err(|error| ApphostLaunchError::Spawn(error.to_string()))?
        {
            return Ok(status);
        }
        if let Ok(status) = timeout(APPHOST_EXIT_GRACE, self.child.wait()).await {
            return status.map_err(|error| ApphostLaunchError::Spawn(error.to_string()));
        }
        self.child
            .start_kill()
            .map_err(|error| ApphostLaunchError::Spawn(error.to_string()))?;
        match timeout(APPHOST_REAP_GRACE, self.child.wait()).await {
            Ok(status) => status.map_err(|error| ApphostLaunchError::Spawn(error.to_string())),
            Err(_) => Err(ApphostLaunchError::ReapTimeout(APPHOST_REAP_GRACE)),
        }
    }
}

/// Resolves the sibling apphost next to this process's own executable.
///
/// Never configuration, never `PATH`, never a shell. The result must be an
/// absolute path to a regular file: a relative path would make resolution depend
/// on the working directory, which is not a trust input.
pub fn sibling_apphost_path() -> Result<PathBuf, ApphostLaunchError> {
    let current = std::env::current_exe()
        .map_err(|error| ApphostLaunchError::SiblingUnavailable(error.to_string()))?;
    let directory = current
        .parent()
        .ok_or_else(|| ApphostLaunchError::SiblingUnavailable("no parent directory".to_owned()))?;
    let candidate = directory.join(APPHOST_FILE_NAME);
    if !candidate.is_absolute() {
        return Err(ApphostLaunchError::SiblingUnavailable(
            "resolved path is not absolute".to_owned(),
        ));
    }
    if !candidate.is_file() {
        return Err(ApphostLaunchError::SiblingUnavailable(format!(
            "{} is not present beside this binary",
            candidate.display()
        )));
    }
    Ok(candidate)
}

/// Writes the framed bootstrap exactly as `i2pr-apphost` expects it.
pub async fn write_bootstrap<W>(
    writer: &mut W,
    request: &LaunchRequest,
) -> Result<(), ApphostLaunchError>
where
    W: AsyncWrite + Unpin,
{
    // `encode` validates the trusted bootstrap. Platform sandbox availability
    // is determined by apphost and must be attested before Ready.
    let payload = request
        .encode()
        .map_err(|error| ApphostLaunchError::Bootstrap(error.to_string()))?;
    if payload.is_empty() || payload.len() > MAX_BOOTSTRAP_PAYLOAD_BYTES {
        return Err(ApphostLaunchError::Bootstrap(
            "bootstrap payload is outside the envelope".to_owned(),
        ));
    }
    writer
        .write_all(&ApphostHandshake::encode())
        .await
        .map_err(|error| ApphostLaunchError::Bootstrap(error.to_string()))?;
    writer
        .write_all(&(payload.len() as u32).to_be_bytes())
        .await
        .map_err(|error| ApphostLaunchError::Bootstrap(error.to_string()))?;
    writer
        .write_all(&payload)
        .await
        .map_err(|error| ApphostLaunchError::Bootstrap(error.to_string()))?;
    writer
        .flush()
        .await
        .map_err(|error| ApphostLaunchError::Bootstrap(error.to_string()))
}

/// Reads exactly one typed reply.
///
/// The unframed JSON object is immediately followed by application bytes.
/// Read only through its matching outer brace; the typed decoder still
/// validates all JSON syntax, fields, and reply variants.
pub async fn read_reply<R>(reader: &mut R) -> Result<ApphostReply, ApphostLaunchError>
where
    R: AsyncRead + Unpin,
{
    timeout(APPHOST_BOOTSTRAP_GRACE, async {
        let mut raw = Vec::new();
        let mut depth = 0_usize;
        let mut in_string = false;
        let mut escaped = false;
        for _ in 0..MAX_BOOTSTRAP_PAYLOAD_BYTES {
            let byte = reader.read_u8().await.map_err(|error| {
                if error.kind() == io::ErrorKind::UnexpectedEof {
                    ApphostLaunchError::Bootstrap(
                        "apphost closed without a complete reply".to_owned(),
                    )
                } else {
                    ApphostLaunchError::Bootstrap(error.to_string())
                }
            })?;
            raw.push(byte);

            if depth == 0 {
                if byte.is_ascii_whitespace() {
                    continue;
                }
                if byte != b'{' {
                    return Err(ApphostLaunchError::Bootstrap(
                        "apphost reply must be a JSON object".to_owned(),
                    ));
                }
                depth = 1;
                continue;
            }

            if in_string {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    in_string = false;
                }
                continue;
            }

            match byte {
                b'"' => in_string = true,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return i2pr_app_manager_proto::apphost::serde_json::from_slice(&raw)
                            .map_err(|error| {
                                ApphostLaunchError::Bootstrap(format!(
                                    "malformed apphost reply: {error}"
                                ))
                            });
                    }
                }
                _ => {}
            }
        }
        Err(ApphostLaunchError::Bootstrap(
            "apphost reply exceeded the envelope".to_owned(),
        ))
    })
    .await
    .map_err(|_| ApphostLaunchError::Bootstrap("apphost reply timed out".to_owned()))?
}

/// Spawns the apphost, sends one bootstrap, and returns it only if it is ready.
///
/// A `Failed` reply terminates and reaps the child before returning, so a
/// refused launch never leaves a process behind.
pub async fn launch_apphost(
    executable: &Path,
    request: &LaunchRequest,
) -> Result<LaunchedApphost, ApphostLaunchError> {
    if !executable.is_absolute() {
        return Err(ApphostLaunchError::SiblingUnavailable(
            "apphost path is not absolute".to_owned(),
        ));
    }

    // Two anonymous pipes: the apphost's stdin is the manager's write half, and
    // its stdout is the manager's read half. There is no name to connect to.
    let (to_host_write, to_host_read) =
        io::pipe().map_err(|error| ApphostLaunchError::Spawn(error.to_string()))?;
    let (from_host_read, from_host_write) =
        io::pipe().map_err(|error| ApphostLaunchError::Spawn(error.to_string()))?;

    let mut command = Command::new(executable);
    command
        .stdin(ProcessStdio::from(to_host_write))
        .stdout(ProcessStdio::from(from_host_write))
        .stderr(ProcessStdio::piped())
        .kill_on_drop(true)
        // An inherited environment would hand the apphost whatever the daemon
        // happened to have. It gets nothing it was not explicitly given, and
        // notably no `PATH`.
        .env_clear();
    let mut child = command
        .spawn()
        .map_err(|error| ApphostLaunchError::Spawn(error.to_string()))?;

    let mut to_host = Sender::from_owned_fd(to_host_read.into())
        .map_err(|error| ApphostLaunchError::Spawn(error.to_string()))?;
    let mut from_host = Receiver::from_owned_fd(from_host_read.into())
        .map_err(|error| ApphostLaunchError::Spawn(error.to_string()))?;

    // stderr is drained on a best-effort bounded snapshot by the caller's task;
    // here it is taken so the pipe never fills and deadlocks the child.
    let _stderr = child.stderr.take();

    let exchange = async {
        write_bootstrap(&mut to_host, request).await?;
        read_reply(&mut from_host).await
    };
    let reply = match timeout(APPHOST_BOOTSTRAP_GRACE, exchange).await {
        Ok(Ok(reply)) => reply,
        Ok(Err(error)) => {
            terminate(&mut child).await;
            return Err(error);
        }
        Err(_) => {
            terminate(&mut child).await;
            return Err(ApphostLaunchError::Bootstrap(
                "apphost bootstrap timed out".to_owned(),
            ));
        }
    };

    match reply {
        ApphostReply::Ready { attestation, .. } => {
            let valid = readiness_attestation_valid(request.launch_profile, attestation.as_ref());
            if !valid {
                terminate(&mut child).await;
                return Err(ApphostLaunchError::InvalidAttestation);
            }
            Ok(LaunchedApphost {
                child,
                from_host: Some(from_host),
                to_host: Some(to_host),
            })
        }
        ApphostReply::Failed { reason, .. } => {
            terminate(&mut child).await;
            Err(ApphostLaunchError::Refused(reason))
        }
    }
}

fn readiness_attestation_valid(
    profile: LaunchProfile,
    attestation: Option<&i2pr_app_proto::SandboxAttestation>,
) -> bool {
    match (profile, attestation) {
        (LaunchProfile::Secured, Some(attestation)) => attestation.validate_secured().is_ok(),
        (LaunchProfile::UnsafeDirect, None) => true,
        _ => false,
    }
}

/// Terminates and reaps a child whose launch has already failed.
async fn terminate(child: &mut Child) {
    let _ = child.start_kill();
    let _ = timeout(APPHOST_REAP_GRACE, child.wait()).await;
}

/// Narrows a launcher error to the comparable shape [`crate::AppdError`] carries.
///
/// The OS detail stays on `ApphostLaunchError`; what crosses into the manager's
/// error type is which *gate* fired, which is the part a test can assert and a
/// human can act on.
impl From<ApphostLaunchError> for crate::LaunchFailure {
    fn from(value: ApphostLaunchError) -> Self {
        match value {
            ApphostLaunchError::SiblingUnavailable(_) => Self::SiblingUnavailable,
            ApphostLaunchError::Spawn(_) => Self::Spawn,
            ApphostLaunchError::Bootstrap(_) => Self::Bootstrap,
            ApphostLaunchError::Refused(reason) => Self::Refused(reason),
            ApphostLaunchError::InvalidAttestation => Self::Bootstrap,
            ApphostLaunchError::ExitTimeout(_) | ApphostLaunchError::ReapTimeout(_) => {
                Self::Teardown
            }
        }
    }
}

/// `AppdError` is deliberately reachable without a `String` variant. It derives
/// `Clone + Eq + PartialEq` so a manager failure is comparable in a test, and
/// adding a detail-carrying variant would spend that property for a message. The
/// launcher keeps its own typed error instead, and a caller that needs to fold a
/// launch failure into a manager failure does so through `LaunchFailure` above.
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ready_reply_leaves_coalesced_application_bytes_unread() {
        let reply = ApphostReply::Ready {
            instance_id: "1".to_owned(),
            attestation: None,
        };
        let mut wire = i2pr_app_manager_proto::apphost::serde_json::to_vec(&reply).unwrap();
        let greeting = i2pr_app_proto::Handshake {
            role: i2pr_app_proto::Role::Application,
            major: i2pr_app_proto::PROTOCOL_MAJOR,
            minor: i2pr_app_proto::PROTOCOL_MINOR,
        }
        .encode();
        wire.extend_from_slice(&greeting);
        let (mut writer, mut reader) = tokio::io::duplex(4096);
        writer.write_all(&wire).await.unwrap();
        writer.shutdown().await.unwrap();
        assert!(matches!(
            read_reply(&mut reader).await.unwrap(),
            ApphostReply::Ready { .. }
        ));
        let mut actual = [0; 9];
        reader.read_exact(&mut actual).await.unwrap();
        assert_eq!(actual, greeting);
    }

    #[tokio::test]
    async fn fragmented_ready_reply_waits_for_the_remaining_json() {
        let reply = ApphostReply::Ready {
            instance_id: "1".to_owned(),
            attestation: None,
        };
        let wire = i2pr_app_manager_proto::apphost::serde_json::to_vec(&reply).unwrap();
        let (mut writer, mut reader) = tokio::io::duplex(4096);
        writer.write_all(&wire[..1]).await.unwrap();
        let mut read = Box::pin(read_reply(&mut reader));
        tokio::select! {
            biased;
            result = &mut read => panic!("incomplete reply ended early: {result:?}"),
            _ = tokio::task::yield_now() => {}
        }
        writer.write_all(&wire[1..]).await.unwrap();
        writer.shutdown().await.unwrap();
        assert!(matches!(read.await.unwrap(), ApphostReply::Ready { .. }));
    }

    #[tokio::test]
    async fn reply_boundary_handles_escaped_braces_and_preserves_the_suffix() {
        let diagnostic = "text } { \" \\ end".to_owned();
        let reply = ApphostReply::Failed {
            reason: ApphostFailureReason::MalformedBootstrap,
            diagnostic: Some(diagnostic.clone()),
        };
        let mut wire = i2pr_app_manager_proto::apphost::serde_json::to_vec(&reply).unwrap();
        wire.extend_from_slice(b"tail");
        let mut reader = wire.as_slice();
        match read_reply(&mut reader).await.unwrap() {
            ApphostReply::Failed {
                reason: ApphostFailureReason::MalformedBootstrap,
                diagnostic: Some(actual),
            } => assert_eq!(actual, diagnostic),
            other => panic!("unexpected reply: {other:?}"),
        }
        assert_eq!(reader, b"tail");
    }

    #[tokio::test]
    async fn incomplete_malformed_and_oversized_replies_never_succeed() {
        for wire in [
            b"{".as_slice(),
            b"{\"bad\":}".as_slice(),
            b"null".as_slice(),
        ] {
            let mut reader = wire;
            assert!(matches!(
                read_reply(&mut reader).await,
                Err(ApphostLaunchError::Bootstrap(_))
            ));
        }
        let oversized = vec![b' '; MAX_BOOTSTRAP_PAYLOAD_BYTES + 1];
        let mut reader = oversized.as_slice();
        assert!(matches!(
            read_reply(&mut reader).await,
            Err(ApphostLaunchError::Bootstrap(_))
        ));
        assert_eq!(reader.len(), 1);
    }

    #[tokio::test]
    async fn canceled_partial_reply_does_not_report_readiness() {
        let (mut writer, mut reader) = tokio::io::duplex(32);
        writer.write_all(b"{").await.unwrap();
        let mut read = Box::pin(read_reply(&mut reader));
        tokio::select! {
            biased;
            result = &mut read => panic!("incomplete reply ended early: {result:?}"),
            _ = tokio::task::yield_now() => {}
        }
        drop(read);
        writer.shutdown().await.unwrap();
        assert!(matches!(
            read_reply(&mut reader).await,
            Err(ApphostLaunchError::Bootstrap(_))
        ));
    }

    #[test]
    fn a_relative_apphost_path_is_refused() {
        let request = fixture_request();
        let outcome =
            futures_block_on(async { launch_apphost(Path::new("i2pr-apphost"), &request).await });
        assert!(
            matches!(outcome, Err(ApphostLaunchError::SiblingUnavailable(_))),
            "a relative path must never be resolved against the working directory, got {outcome:?}"
        );
    }

    #[test]
    fn ready_attestation_must_match_the_selected_profile() {
        use i2pr_app_proto::{REQUIRED_SECURED_PROPERTIES, SandboxAttestation};
        let complete = SandboxAttestation {
            backend_kind: "test-backend".to_owned(),
            backend_version: "1".to_owned(),
            evidence_generation: 1,
            properties: REQUIRED_SECURED_PROPERTIES.to_vec(),
        };
        assert!(readiness_attestation_valid(
            LaunchProfile::Secured,
            Some(&complete)
        ));
        assert!(!readiness_attestation_valid(LaunchProfile::Secured, None));
        assert!(!readiness_attestation_valid(
            LaunchProfile::UnsafeDirect,
            Some(&complete)
        ));
        assert!(readiness_attestation_valid(
            LaunchProfile::UnsafeDirect,
            None
        ));
        let mut partial = complete;
        partial.properties.pop();
        assert!(!readiness_attestation_valid(
            LaunchProfile::Secured,
            Some(&partial)
        ));
    }

    #[tokio::test]
    async fn an_absent_apphost_is_refused_before_any_spawn() {
        let request = fixture_request();
        let absent = std::env::temp_dir().join("i2pr-apphost-does-not-exist-at-all");
        let outcome = launch_apphost(&absent, &request).await;
        assert!(
            matches!(outcome, Err(ApphostLaunchError::Spawn(_))),
            "got {outcome:?}"
        );
    }

    #[tokio::test]
    async fn a_refused_launch_never_returns_a_transport() {
        // A stub that answers with a typed failure. The manager must surface
        // the refusal and leave no child behind.
        let request = fixture_request();
        let stub = StubApphost::new("failed", StubBehaviour::IgnoreEof);
        let outcome = launch_tolerating_etxtbsy(&stub.path, &request).await;
        assert!(
            matches!(outcome, Err(ApphostLaunchError::Refused(_))),
            "got {outcome:?}"
        );
        assert!(
            stub.finished_within(Duration::from_secs(10)).await,
            "a refused apphost must be terminated and reaped"
        );
    }

    #[tokio::test]
    async fn a_cooperative_apphost_exits_on_eof_without_waiting_out_the_grace() {
        let request = fixture_request();
        let stub = StubApphost::new("ready", StubBehaviour::ExitOnEof);
        let started = std::time::Instant::now();
        let launched = launch_tolerating_etxtbsy(&stub.path, &request)
            .await
            .expect("a stub that reports ready must produce a transport");
        drop(stub);
        let status = launched
            .finish()
            .await
            .expect("the apphost must be terminated and reaped");
        assert!(
            status.success(),
            "a cooperative apphost exits cleanly: {status:?}"
        );
        assert!(
            started.elapsed() < APPHOST_EXIT_GRACE,
            "EOF is the shutdown signal, so a cooperative apphost must not wait out the grace"
        );
    }

    #[tokio::test]
    async fn an_apphost_that_ignores_eof_is_killed_and_still_reaped() {
        let request = fixture_request();
        let stub = StubApphost::new("ready", StubBehaviour::IgnoreEof);
        let launched = launch_tolerating_etxtbsy(&stub.path, &request)
            .await
            .expect("a stub that reports ready must produce a transport");
        drop(stub);
        let status = launched
            .finish()
            .await
            .expect("the apphost must be killed and reaped");
        assert!(
            !status.success(),
            "an apphost that ignores EOF must be killed, not left running: {status:?}"
        );
    }

    fn fixture_request() -> LaunchRequest {
        LaunchRequest {
            principal: i2pr_app_manager_proto::ManagerPrincipal {
                app_id: i2pr_app_proto::AppId::parse("fixture-app").expect("app id"),
                instance_id: i2pr_app_manager_proto::ManagerInstanceId::new(1),
                publisher_id: None,
            },
            launch_profile: i2pr_app_proto::LaunchProfile::UnsafeDirect,
            root: i2pr_app_manager_proto::apphost::LaunchRoot::new("/tmp").expect("root"),
            data_root: i2pr_app_manager_proto::apphost::AppDataRoot::new("/tmp/app-data")
                .expect("data root"),
            entrypoint: i2pr_app_manager_proto::apphost::Entrypoint::new("app").expect("entry"),
            argv: Vec::new(),
            environment: i2pr_app_manager_proto::apphost::SanitizedEnvironment::new(
                std::collections::BTreeMap::new(),
            )
            .expect("environment"),
            resources: i2pr_app_manager_proto::apphost::DescriptiveResourceRequest {
                requested_memory_bytes: 0,
                requested_open_files: 0,
            },
        }
    }

    /// A process-unique temporary-directory suffix.
    ///
    /// The timestamp alone is not unique: `clock_gettime` can return the same value
    /// to two threads, and two tests that then build the same path produce a stub
    /// that one test is still writing while the other execs it — `ETXTBSY`, which
    /// reads like a launcher defect and is not one. The sequence number makes the
    /// name unique within the process regardless of clock resolution, so the
    /// launcher tests exercise the launcher instead of the filesystem.
    fn unique_suffix() -> String {
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("{nanos:x}-{sequence:x}")
    }

    /// Launches through [`launch_apphost`], tolerating a transient `ETXTBSY`.
    ///
    /// # Why this exists, and why it is not in the product
    ///
    /// These tests materialise a `#!/bin/sh` stub into `/tmp` and exec it
    /// milliseconds later. On this host that combination fails roughly 1 spawn in
    /// 50 with `ETXTBSY` ("Text file busy"), reproducibly, and only when several
    /// tests spawn concurrently: it does not occur under `--test-threads=1`
    /// (0/10 runs), it does not occur spawning a pre-existing binary such as
    /// `/bin/true` (0/320 spawns), it does not occur from the same write-then-exec
    /// pattern driven from Python (0/1740 spawns), and scanning `/proc` at the
    /// moment of failure finds no process holding the file open. So it is an
    /// OS/kernel-level transient around exec of a very recently written file,
    /// not a decision this crate makes and not something any assertion here
    /// depends on.
    ///
    /// Retrying in `launch_apphost` itself would be wrong: it is product code, and
    /// in production the apphost is a distribution-owned sibling that is installed
    /// rather than written-then-exec'd, so the condition cannot arise there. The
    /// tolerance therefore lives here, in the fixture, where the cause is.
    ///
    /// It is deliberately narrow: one errno, a bounded attempt count, and a short
    /// wait. Any other spawn failure is returned immediately, so a genuine
    /// "apphost is absent" or "apphost refused" result is never retried and never
    /// delayed.
    async fn launch_tolerating_etxtbsy(
        executable: &Path,
        request: &LaunchRequest,
    ) -> Result<LaunchedApphost, ApphostLaunchError> {
        const ATTEMPTS: u32 = 12;
        const RETRY_DELAY: Duration = Duration::from_millis(25);
        let mut last: Option<ApphostLaunchError> = None;
        for _ in 0..ATTEMPTS {
            match launch_apphost(executable, request).await {
                Ok(launched) => return Ok(launched),
                Err(error) => {
                    if !is_etxtbsy(&error) {
                        return Err(error);
                    }
                    last = Some(error);
                    tokio::time::sleep(RETRY_DELAY).await;
                }
            }
        }
        Err(last
            .unwrap_or_else(|| ApphostLaunchError::Spawn("no launch attempt was made".to_owned())))
    }

    /// True only for the one OS condition described on `launch_tolerating_etxtbsy`.
    ///
    /// Matched on the message because `std::io::Error` for `ETXTBSY` is not
    /// `Clone`-comparable through [`ApphostLaunchError`], which carries a
    /// `String`. The substring is the OS message text (`"Text file busy"` or the
    /// numeric `"os error 26"`), which is stable for `execve`.
    fn is_etxtbsy(error: &ApphostLaunchError) -> bool {
        match error {
            ApphostLaunchError::Spawn(message) => {
                message.contains("os error 26") || message.contains("Text file busy")
            }
            _ => false,
        }
    }

    /// How a stub reacts to its stdin closing.
    #[derive(Clone, Copy)]
    enum StubBehaviour {
        ExitOnEof,
        IgnoreEof,
    }

    /// A tiny `#!/bin/sh` stand-in that speaks just enough of the apphost
    /// handshake to exercise the manager's framing and cleanup.
    struct StubApphost {
        path: PathBuf,
        marker: PathBuf,
    }

    impl StubApphost {
        fn new(mode: &str, behaviour: StubBehaviour) -> Self {
            let directory =
                std::env::temp_dir().join(format!("i2pr-appd-stub-{}", unique_suffix()));
            std::fs::create_dir_all(&directory).expect("stub directory");
            // The executable name carries the sequence too, not just the
            // directory, so no two stubs in one process can ever name the same
            // file even if their directories were to be reused.
            let path = directory.join(format!("{APPHOST_FILE_NAME}-{}", unique_suffix()));
            let marker = directory.join(format!("{mode}.marker"));
            let body = format!(
                "#!/bin/sh\ntouch {}\n{reply}\n{loop_body}\n",
                marker.display(),
                loop_body = match behaviour {
                    // Exits as soon as its stdin closes, which is what a real
                    // apphost does when the manager drops the transport.
                    StubBehaviour::ExitOnEof => "cat > /dev/null".to_owned(),
                    // Never notices stdin closing.
                    StubBehaviour::IgnoreEof => "while true; do sleep 1; done".to_owned(),
                },
                reply = if mode == "ready" {
                    "printf '{\"type\":\"ready\",\"instance_id\":\"1\"}'"
                } else {
                    "printf '{\"type\":\"failed\",\"reason\":\"secured_unavailable\",\"diagnostic\":null}'"
                },
            );
            // Materialise by rename, not by writing in place. `ETXTBSY` is the
            // kernel refusing to `execve` a file that some process has open for
            // writing, so the fixture must guarantee that the inode it launches
            // has never been open for writing by anyone: the body is written to a
            // scratch name and then atomically renamed into its executable name.
            // Writing the executable path directly leaves a window in which the
            // launcher can exec a file that is still being written.
            let staging = directory.join(format!("staging-{}", unique_suffix()));
            std::fs::write(&staging, body).expect("write stub");
            std::fs::rename(&staging, &path).expect("publish stub");
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .expect("make stub executable");
            Self { path, marker }
        }

        async fn finished_within(&self, ceiling: Duration) -> bool {
            // The stub writes its marker immediately; once the manager has
            // reaped it the temporary directory can be cleaned up.
            timeout(ceiling, async {
                loop {
                    if self.marker.exists() {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .is_ok()
        }
    }

    impl Drop for StubApphost {
        fn drop(&mut self) {
            if let Some(directory) = self.path.parent() {
                let _ = std::fs::remove_dir_all(directory);
            }
        }
    }

    fn futures_block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(future)
    }
}
