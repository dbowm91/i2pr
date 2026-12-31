# Plan 665 — nearest-second transport timestamps

State: active; controlled/native CI pending. No live-network claim.

## Scope

The [NTCP2 specification](https://www.i2p.net/en/docs/specs/ntcp2/) and
[SSU2 specification](https://www.i2p.net/en/docs/specs/ssu2/) specify nearest-second
clock samples for wire synchronization. Truncating wall time biases the sample.
The runtime now rounds NTCP2 handshake timestamp actions (also the local
comparison sample), with the deterministic fixed clock unchanged. Replay-cache
time remains floor seconds and existing skew thresholds and retention remain unchanged.

SSU2 initial and cached/fallback initiator timestamp, Retry follow-up, token
request reply, stateless Retry, pending/new responder timestamp generation
use a nearest-second sample; the existing bounded u32 conversion remains.
The separate floor now_secs still governs token, replay and freshness checks.
In the controlled peer test, messages 5–7 carry the signed body timestamp in
the outer DateTime block: those samples round while preserving equality and
the sign/verify path. Messages 1–4 and other explicitly supplied signed
timestamps are untouched. No expiry, RI/LS freshness, replay or monotonic
deadline semantics change.

## Qualification

Deterministic sub-half, half, carry and saturation tests and source-boundary
checks accompany existing NTCP2/SSU2 local handshake and peer-test tests.
No global clock policy or wall-time adjustment is introduced.

Remaining: the production HolePunch outer DateTime uses an externally supplied
integral timestamp through pump, drain and relay-target driver. A separate
additive fractional wall-sample path is needed without changing the existing
deterministic API or signed-token expiry behavior. No established periodic
DateTime sender was found; periodic data-phase support is not part of this
correction.
