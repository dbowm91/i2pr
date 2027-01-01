# Plan 676: standalone control client offline foundation

Status: active; infrastructure/invariant only. Independent of the router
console and daemon; base f995bf1e. The canonical API 1 contract and Proposal
170 read-only vocabulary are stable interfaces.

## Scope and stop boundary

Add an unpublished, runtime-neutral library with fixed literal endpoint
intent (explicit CA HTTPS or independently opted-in literal loopback HTTP),
bounded API 1 authentication and read-only request/reply state machine.
No actual transport, certificate handling, pinning, worker/cache, console
wiring, mutation, service activation, live network/stock donor qualification,
or advertised support. No Python subprocess dependency.

One in-flight request, checked monotonic IDs, strict duplicate-free JSON,
bounds and no peer error text. Clear credentials on drop and token on abort;
only explicit invalid/expired token yields one reauthentication/read replay.
The future transport owns an operation-wide deadline; no clock in this crate.

## Evidence and handoff

Synthetic endpoint negatives, wire/auth shape, canonical read mapping,
wrong IDs, duplicate keys, bounds, explicit token retry and abort, secret
reflection, and ambiguity rejection. Run
`cargo test --locked -p i2pr-i2pcontrol-client --all-targets`, the routine
floor in AGENTS, and existing runtime/dependency/console guards. Record
actual results, do not relabel the offline unit tests as an interop pass.
Keep open until test evidence is reviewed; future transport requires exact
preparse 16 KiB head cap and 1 MiB body cap, explicit CA validation/no
fallback, reject unsupported pin intent, no transport retry, and separate
bounded async owner/projection qualification. See the client deep dive.
