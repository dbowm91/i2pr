# i2pr-app-sdk

Application-side Rust SDK for the experimental managed native app protocol.
The default feature set is runtime-neutral and exposes the canonical protocol
types. The optional `tokio-adapter` feature provides a generic session over
caller-owned `AsyncRead` and `AsyncWrite` channels.

The SDK never opens sockets, chooses grants, starts processes, or provides
direct host networking. Applications request only protocol capabilities
declared by their signed package and separately granted by the administrator.
The protocol is experimental; compatibility is governed by the protocol major
and minor values in `i2pr-app-proto`.

## Dispatching more than one stream

Keep one session owner and call `Session::next_event().await` after opening
or publishing the required services. Match `AppEvent::Data(frame)` using
`frame.stream_id`, and `AppEvent::Control(message)` for health, incoming
local-service streams, stream close and reset. Handle a stream's data before
its later terminal event; received bytes already queued before close remain
available through this API.

The SDK retains up to 128 queued control events and 128 queued data events
while waiting for correlated replies. Exhaustion, malformed input, unknown
data streams or a broken channel are terminal; drop the session and its
caller-owned channels. One owner must dispatch events promptly and bound its
own per-stream queues. The SDK does not create a background task or manage
deadlines. Separate legacy `receive` and `recv_control` methods intentionally
filter by kind and are not appropriate where wire-order dispatch matters.

A cancelled read retains partial frame bytes; the next read resumes.
Cancelling a send can leave a partially written or flushed frame; the next
operation completes that frame once if it was staged. Do not retry the
cancelled send, because transmission may already have begun. If an open,
publish, unpublish or close operation is cancelled after it starts, the
session refuses further operations; drop it rather than retry an ambiguous
host mutation. This is not a guarantee of host-side rollback.

### Typed interruption

The optional `tokio-adapter` also exposes `next_event_until`,
`send_until`, `open_until`, `close_stream_until`, and local-service
publish/unpublish variants. Supply a caller-owned future resolving to
`StopReason::Deadline` or `StopReason::Cancelled`. The stop future is
polled first and must arrange wakeups; these APIs do not create timers,
threads or readiness drivers. For example, with an existing async timer
driver, pass an async block that waits for the deadline and returns
`StopReason::Deadline`.

Match `OperationError::Stopped { reason, disposition }`:
`NotStarted` means the requested operation did not start (previously
staged output may remain); `Resumable` retains partial reads and output;
`SendPending` means the new send was staged and must **not** be retried;
`Terminal` requires dropping the session, since a host mutation may have
begun. Ordinary protocol/I/O errors remain `OperationError::Session`.
The stop is cooperative at poll boundaries, not an interrupt of blocking
I/O or a guarantee of host receipt/rollback. Dropping the wrapper future
without observing its outcome follows the same legacy cancellation rules
above. Keep one session owner.

All channel operations depend on the caller's async I/O implementation.
A blocking pipe adapter can be driven sequentially without a runtime or
worker thread, but a blocking poll cannot be interrupted by cancellation.

### Typed private datagram records

The runtime-neutral `datagram` module exposes the bounded IDG1/IDR1 record
codec and an incremental `DatagramReplyDecoder`. The v1.2 candidate uses this
contract on an explicitly granted
`SamDatagram` logical service. The signed manifest must request both
`Sam` and `SamDatagram`, the administrator must explicitly authorize
both, and the session must select minor 2 with `connect_with_minor`.
This is not a host UDP API. The authorized SAM control stream accepts
private datagram child I2P ports without HOST/PORT/HEADER. Encode one
request record at a time and dispatch its reply bytes through the
incremental decoder; do not retry ambiguous operations.

### Protocol versions

`Session::connect` selects v1.1. If the signed package declares v1.0 only,
select minor zero with `Session::connect_with_minor`. The greeting and hello
use the same version; the host checks it against the signed range. Unknown
minor values are refused before bytes are sent. v1.2 selection is explicit
and only the negotiated, separately granted
capability allows the datagram service.
