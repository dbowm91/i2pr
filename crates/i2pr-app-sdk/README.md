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

All channel operations depend on the caller's async I/O implementation.
A blocking pipe adapter can be driven sequentially without a runtime or
worker thread, but a blocking poll cannot be interrupted by cancellation.

### Typed private datagram records

The runtime-neutral `datagram` module exposes the bounded IDG1/IDR1 record
codec and an incremental `DatagramReplyDecoder`. This prepares a common
contract for a future explicitly granted managed datagram service; the
current application protocol does **not** negotiate or open that service.
It is not a host UDP API. No guest grant, direct networking, or connection
to the private manager is implied by access to the codec.

### Protocol versions

`Session::connect` selects v1.1. If the signed package declares v1.0 only,
select minor zero with `Session::connect_with_minor`. The greeting and hello
use the same version; the host checks it against the signed range. Unknown
minor values are refused before bytes are sent. There is no v1.2 guest
service or capability in this release.
