# `i2pr-app-sdk` — application-side managed-app SDK

`i2pr-app-sdk` is a public Rust client for the managed-app protocol. It depends
only on `i2pr-app-proto`; the optional `tokio-adapter` feature provides a
generic framed session over caller-owned async readers and writers. The default
feature set does not own a runtime.

`Session` sends the application greeting and correlated `hello`, records the
host-origin effective capability set, and exposes bounded logical stream and
local-service publish operations. It never opens a socket, creates a grant,
chooses a service destination, starts a process, or handles signing keys.
Frames are length-checked against the protocol ceiling. Outgoing writes await
the caller's writer, so the SDK adds no hidden unbounded queue.

The API and protocol are experimental. Crate versions are semver-managed
independently from the router binary; wire compatibility follows the protocol
major/minor fields and normative managed-app reference.

With `tokio-adapter`, the single mutable session owner can dispatch
`AppEvent` values in wire order via `next_event`. Correlated operations consume
their own response and preserve interleaved events in a bounded queue.
Lifecycle state is applied once upon wire receipt; already received data may
precede its terminal event in the queue. Legacy kind-filtering reads remain
available, but cannot preserve order across different calls.

Partial inbound frames and one pending outbound frame are session-owned
across cancellation. Cancelling a correlated host mutation closes the API
to further operations, because its outcome is ambiguous. No hidden replay,
host task, new capability, direct socket or new dependency is introduced.

The runtime-neutral datagram module shares the private manager's bounded
IDG1/IDR1 record codec and incremental reply framing. It does not by itself authorize any operation. The v1.2 candidate adds
an explicit signed request and offline grant, checked independently by
appd and the daemon gateway. v1.0/v1.1 clients do not receive datagram
authority; existing SAM service stays byte-oriented. The distinct private
manager control profile is selected only for a negotiated and granted v1.2
session, avoiding implicit upgrades.

The catalog seals the verified manifest's supported host-protocol range into
immutable launch authority. Appd verifies the greeting matches hello, then
checks the declared version against both host and signed range. The SDK
retains v1.1 default and offers explicit v1.0 selection for older manifests;
there is no automatic downgrade. v1.2 is explicit.
