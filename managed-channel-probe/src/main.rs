#![forbid(unsafe_code)]

use i2pr_app_proto::{AppId, AppService, Capability, HostToAppMessage};
use i2pr_app_sdk::{AppEvent, Error, OperationError, Session, StopDisposition, StopReason};
use nix::errno::Errno;
use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, poll};
use std::cell::Cell;
use std::future::Future;
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

type ProbeError = Box<dyn std::error::Error>;

#[derive(Clone, Copy)]
enum Direction {
    Read,
    Write,
}

#[derive(Default)]
struct State {
    pending: Cell<Option<Direction>>,
    read_limit: Cell<Option<usize>>,
    write_limit: Cell<Option<usize>>,
    read_bytes: Cell<usize>,
    write_bytes: Cell<usize>,
    waits: Cell<usize>,
}

impl State {
    fn pause(&self) -> bool {
        self.read_limit.get() == Some(0) || self.write_limit.get() == Some(0)
    }
    fn account(limit: &Cell<Option<usize>>, total: &Cell<usize>, n: usize) {
        if let Some(left) = limit.get() {
            limit.set(Some(left - n));
        }
        total.set(total.get() + n);
    }
    fn pending(&self, direction: Direction) {
        self.pending.set(Some(direction));
    }
}

struct Reader {
    fd: io::Stdin,
    state: Rc<State>,
}
struct Writer {
    fd: io::Stdout,
    state: Rc<State>,
}

impl AsyncRead for Reader {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if buffer.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        let allowed = this
            .state
            .read_limit
            .get()
            .unwrap_or(buffer.remaining())
            .min(buffer.remaining());
        if allowed == 0 {
            this.state.pending(Direction::Read);
            return Poll::Pending;
        }
        let output = buffer.initialize_unfilled_to(allowed);
        match nix::unistd::read(&this.fd, output) {
            Ok(n) => {
                buffer.advance(n);
                State::account(&this.state.read_limit, &this.state.read_bytes, n);
                Poll::Ready(Ok(()))
            }
            Err(Errno::EAGAIN | Errno::EINTR) => {
                this.state.pending(Direction::Read);
                Poll::Pending
            }
            Err(e) => Poll::Ready(Err(io::Error::from_raw_os_error(e as i32))),
        }
    }
}

impl AsyncWrite for Writer {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if bytes.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let allowed = this
            .state
            .write_limit
            .get()
            .unwrap_or(bytes.len())
            .min(bytes.len());
        if allowed == 0 {
            this.state.pending(Direction::Write);
            return Poll::Pending;
        }
        match nix::unistd::write(&this.fd, &bytes[..allowed]) {
            Ok(n) => {
                State::account(&this.state.write_limit, &this.state.write_bytes, n);
                Poll::Ready(Ok(n))
            }
            Err(Errno::EAGAIN | Errno::EINTR) => {
                this.state.pending(Direction::Write);
                Poll::Pending
            }
            Err(e) => Poll::Ready(Err(io::Error::from_raw_os_error(e as i32))),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fn nonblocking(fd: impl AsFd) -> Result<(), ProbeError> {
    let old = OFlag::from_bits_retain(fcntl(&fd, FcntlArg::F_GETFL)?);
    fcntl(&fd, FcntlArg::F_SETFL(old | OFlag::O_NONBLOCK))?;
    let current = OFlag::from_bits_retain(fcntl(&fd, FcntlArg::F_GETFL)?);
    if !current.contains(OFlag::O_NONBLOCK) {
        return Err("inherited descriptor is not nonblocking".into());
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Stop {
    Deadline,
    Paused,
}
fn drive<T>(
    state: &State,
    limit: Duration,
    future: impl Future<Output = T>,
) -> Result<Result<T, Stop>, ProbeError> {
    let mut future = std::pin::pin!(future);
    let deadline = Instant::now() + limit;
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if Instant::now() >= deadline {
            return Ok(Err(Stop::Deadline));
        }
        state.pending.set(None);
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(value) => return Ok(Ok(value)),
            Poll::Pending if state.pause() => match future.as_mut().poll(&mut cx) {
                Poll::Ready(value) => return Ok(Ok(value)),
                Poll::Pending => return Ok(Err(Stop::Paused)),
            },
            Poll::Pending => {}
        }
        let direction = state.pending.get().ok_or("missing readiness direction")?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        let millis = u16::try_from(remaining.as_millis().clamp(1, 20))?;
        let (fd, flags) = match direction {
            Direction::Read => (stdin.as_fd(), PollFlags::POLLIN),
            Direction::Write => (stdout.as_fd(), PollFlags::POLLOUT),
        };
        let mut fds = [PollFd::new(fd, flags)];
        state.waits.set(state.waits.get() + 1);
        match poll(&mut fds, millis) {
            Ok(_) | Err(Errno::EINTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
}

fn stop_on_pause(state: &State) -> impl Future<Output = StopReason> + '_ {
    std::future::poll_fn(|_| {
        if state.pause() {
            Poll::Ready(StopReason::Cancelled)
        } else {
            Poll::Pending
        }
    })
}

fn stop_at(deadline: Instant) -> impl Future<Output = StopReason> {
    std::future::poll_fn(move |_| {
        if Instant::now() >= deadline {
            Poll::Ready(StopReason::Deadline)
        } else {
            Poll::Pending
        }
    })
}

fn bounded<T>(
    state: &State,
    future: impl Future<Output = Result<T, Error>>,
) -> Result<T, ProbeError> {
    match drive(state, Duration::from_secs(5), future)? {
        Ok(result) => Ok(result?),
        Err(_) => Err("bounded operation did not finish".into()),
    }
}

fn note(path: &Path, step: &str, detail: serde_json::Value) -> io::Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(f, "{}", serde_json::json!({"step":step,"detail":detail}))
}

type App = Session<Reader, Writer>;

fn response(state: &State, session: &mut App, stream: u32, prefix: &str) -> Result<(), ProbeError> {
    let mut line = Vec::new();
    for _ in 0..128 {
        match bounded(state, session.next_event())? {
            AppEvent::Data(frame) if frame.stream_id == stream => {
                if line.len().saturating_add(frame.payload.len()) > 4096 {
                    return Err("reply bound".into());
                }
                line.extend_from_slice(&frame.payload);
                if line.ends_with(b"\n") {
                    let decoded = std::str::from_utf8(&line)?;
                    if !decoded.starts_with(prefix) || decoded.trim_end().contains(['\r', '\n']) {
                        return Err("unexpected SAM response".into());
                    }
                    return Ok(());
                }
            }
            AppEvent::Control(HostToAppMessage::Health { .. }) => {}
            _ => return Err("unexpected application event".into()),
        }
    }
    Err("reply event ceiling".into())
}

fn exercise(app: AppId, instance: u128, transcript: &Path) -> Result<(), ProbeError> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    nonblocking(&stdin)?;
    nonblocking(&stdout)?;
    let state = Rc::new(State::default());
    let mut session = bounded(
        &state,
        Session::connect(
            Reader {
                fd: stdin,
                state: Rc::clone(&state),
            },
            Writer {
                fd: stdout,
                state: Rc::clone(&state),
            },
            app,
            instance.to_string(),
        ),
    )?;
    if session.capabilities().collect::<Vec<_>>() != [Capability::Sam] {
        return Err("unexpected capabilities".into());
    }
    note(transcript, "capabilities", serde_json::json!(["Sam"]))?;
    let stream = bounded(&state, session.open(AppService::Sam))?;
    let start = Instant::now();
    let before = state.waits.get();
    let mut expired = false;
    for _ in 0..4 {
        match drive(
            &state,
            Duration::from_secs(5),
            session.next_event_until(stop_at(Instant::now() + Duration::from_millis(60))),
        )? {
            Ok(Err(OperationError::Stopped {
                reason: StopReason::Deadline,
                disposition: StopDisposition::Resumable,
            })) => {
                expired = true;
                break;
            }
            Ok(Ok(AppEvent::Control(HostToAppMessage::Health { .. }))) => {}
            _ => return Err("unexpected idle event".into()),
        }
    }
    if !expired || state.waits.get() == before || start.elapsed() < Duration::from_millis(40) {
        return Err("idle readiness deadline not observed".into());
    }
    note(transcript, "deadline", serde_json::json!(true))?;

    let hello = b"HELLO VERSION MIN=3.3 MAX=3.3\n";
    let before = state.write_bytes.get();
    state.write_limit.set(Some(3));
    if !matches!(
        drive(
            &state,
            Duration::from_secs(5),
            session.send_until(stream, hello, stop_on_pause(&state)),
        )?,
        Ok(Err(OperationError::Stopped {
            reason: StopReason::Cancelled,
            disposition: StopDisposition::SendPending,
        }))
    ) || state.write_bytes.get() - before != 3
    {
        return Err("partial write cancellation not observed".into());
    }
    state.write_limit.set(None);
    note(transcript, "partial-write", serde_json::json!(3))?;

    let before = state.read_bytes.get();
    state.read_limit.set(Some(3));
    if !matches!(
        drive(
            &state,
            Duration::from_secs(5),
            session.next_event_until(stop_on_pause(&state)),
        )?,
        Ok(Err(OperationError::Stopped {
            reason: StopReason::Cancelled,
            disposition: StopDisposition::Resumable,
        }))
    ) || state.read_bytes.get() - before != 3
    {
        return Err("partial read cancellation not observed".into());
    }
    state.read_limit.set(None);
    response(
        &state,
        &mut session,
        stream,
        "HELLO REPLY RESULT=OK VERSION=3.3",
    )?;
    note(transcript, "partial-read", serde_json::json!(3))?;

    bounded(
        &state,
        session.send(
            stream,
            b"SESSION CREATE STYLE=STREAM ID=deadline-fixture DESTINATION=TRANSIENT\n",
        ),
    )?;
    response(&state, &mut session, stream, "SESSION STATUS RESULT=OK")?;
    note(
        transcript,
        "resumed",
        serde_json::json!({"ordered":true,"single-reply":true}),
    )?;
    bounded(&state, session.close_stream(stream))?;
    if !matches!(
        drive(
            &state,
            Duration::from_secs(5),
            session.send(stream, b"denied")
        )?,
        Ok(Err(Error::Closed))
    ) {
        return Err("closed stream remained usable".into());
    }
    note(transcript, "closed", serde_json::json!(true))?;

    let before = state.write_bytes.get();
    state.write_limit.set(Some(3));
    if !matches!(
        drive(
            &state,
            Duration::from_secs(5),
            session.open_until(AppService::Sam, stop_on_pause(&state)),
        )?,
        Ok(Err(OperationError::Stopped {
            reason: StopReason::Cancelled,
            disposition: StopDisposition::Terminal,
        }))
    ) || state.write_bytes.get() - before != 3
    {
        return Err("partial correlated mutation not observed".into());
    }
    state.write_limit.set(None);
    let before = state.write_bytes.get();
    if !matches!(
        drive(
            &state,
            Duration::from_secs(5),
            session.open(AppService::Sam)
        )?,
        Ok(Err(Error::Closed))
    ) || state.write_bytes.get() != before
    {
        return Err("ambiguous mutation was replayed".into());
    }
    note(transcript, "mutation-terminal", serde_json::json!(true))?;
    drop(session);
    Ok(())
}

fn run() -> Result<(), ProbeError> {
    let mut app = None;
    let mut instance = None;
    for arg in std::env::args().skip(1) {
        if let Some(v) = arg.strip_prefix("--i2pr-app-id=") {
            if app.replace(AppId::parse(v.to_owned())?).is_some() {
                return Err("duplicate app".into());
            }
        } else if let Some(v) = arg.strip_prefix("--i2pr-app-instance=") {
            if instance.replace(v.parse::<u128>()?).is_some() {
                return Err("duplicate instance".into());
            }
        } else {
            return Err("unknown argument".into());
        }
    }
    let app = app.ok_or("missing app")?;
    if app.as_str() != "catalog.channel.samdeadline" {
        return Err("unexpected app".into());
    }
    let instance = instance.filter(|id| *id != 0).ok_or("missing instance")?;
    let data =
        PathBuf::from(std::env::var_os("I2PR_APP_DATA_DIR").ok_or("missing app data directory")?);
    let transcript = data.join(format!("transcript-{}-{instance}.jsonl", app.as_str()));
    note(
        &transcript,
        "start",
        serde_json::json!({"instance":instance.to_string()}),
    )?;
    let result = exercise(app, instance, &transcript);
    if result.is_ok() {
        note(&transcript, "complete", serde_json::json!({}))?;
    } else if let Err(error) = &result {
        note(
            &transcript,
            "fixture-error",
            serde_json::json!(error.to_string()),
        )?;
    }
    result
}
fn main() -> std::process::ExitCode {
    if run().is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("inherited deadline fixture failed");
        std::process::ExitCode::FAILURE
    }
}
