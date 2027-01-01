# Plan 673 — production PeerTest carrier DateTime

State: active; native qualification pending. Baseline: merged main
`866094d5d2f5a2018acd2e48a230b1b9d794e41c`.

## Scope and invariant

The [SSU2 specification](https://www.i2p.net/en/docs/specs/ssu2/#datetime)
requires nearest-second DateTime samples. The Peer Test Process uses
out-of-session carriers for messages 5–7; the outer DateTime is independent
of the signed PeerTest block. The peer-test signature preimage includes the
body timestamp. A forwarded Msg 5 can carry a previous signed Msg 3 timestamp;
it must not be rewritten. The production codec previously copied that
timestamp into the carrier; Msg 6/7 also copied floor-second driver time.

The transport exposes an additive explicit outer-timestamp constructor;
both existing public codec constructors retain their original body-time
semantics for deterministic callers (including the controlled Plan 665 lane).
The existing production send entry samples the established nearest-second
wall helper once and passes it to the explicit constructor. Share the same
codec, staging and routing owner; retain bound-family, nonce, shutdown,
opt-in, packet-number, address selection, MTU, message tracing, token and
capacity defenses. No driver changes, copied signature edits, freshness,
replay, expiry, role or transport policy changes, new tasks, timers, network
scope, dependencies or defaults. Actual wire commitment is at the existing
bounded staging point, not a new retransmission mechanism. A separate
receive-path observation remains: parsed outer DateTime is currently not
forwarded into freshness handling; the specification's Replay Prevention
section calls for validating the carrier timestamp. A later narrow receive
gate must preserve signed-body freshness and existing floor-clock skew
policy. Periodic established timestamps are also out of scope.

## Evidence and termination

Require unchanged legacy codec tests and a new codec fixture comparing
legacy body-time carrier to an explicit independently sampled carrier;
real production staging and UDP flush to loopback only, with delayed signed
Msg 5 (verified under the original Msg 3 preimage), sub-half/half samples,
Msgs 6/7, exact peer-test body equality, nonce-derived connection IDs,
destination Address, token, packet size, and existing accounting.
Existing public production staging test also brackets actual rounded wall
sample. The existing wire-time guard counts production callsites only and
asserts the explicit carrier seam; all predecessor gates remain active.
No public or reference peer traffic, time correction, live interoperability
or release. Stop on native failure and correct within this plan; no passed
closure until exact ordinary native CI, targeted fixtures, dependency and
planning gates execute successfully.

Verification: `cargo test --locked -p i2pr-transport-ssu2 --all-targets`,
`cargo test --locked -p i2pr-runtime --all-targets -- --test-threads=1`,
and the routine pinned Rust/quality/architecture/planning floor in AGENTS.md.

Initial native source guard R17 found the old single-function locator no
longer followed the public timestamp wrapper. The successor guard verifies
exact delegation to the single timestamp-aware sender, its bound-family
refusal before marked staging, and retains all existing failed-send and
message-ID assertions. Separate inverse mutations cover delegation bypass,
unbound-family bypass and unmarked staging, each starting from a passing
R17 source. No production or predecessor assertion change.
