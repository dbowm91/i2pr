# Plan 672 — Relay HolePunch wire DateTime

Status: **in-progress-relay-wire-clock-separation**.

Classification: narrow transport conformance.

## Baseline and ownership

Plan 665 rounds nearest seconds for the transport-owned handshake and
controlled out-of-session peer-test DateTime outputs. The production target
relay pump independently owns a wall-millisecond observation; it previously
floored that observation and passed the same integral timestamp into both
relay freshness/accounting and the outbound HolePunch DateTime field.

The [SSU2 DateTime specification](https://www.i2p.net/en/docs/specs/ssu2/#datetime)
requires nearest-second rounding. The HolePunch has both a DateTime block and
the signed RelayResponse. The existing parser checks the two timestamps
independently; this change rounds only DateTime. The signed RelayResponse
timestamp/preimage and token issuance use the original floor seconds, and
transport replay/freshness/expiry checks retain their original inputs.

## Scope

- Derive a typed target observation from the existing single production
  relay wall-millisecond sample. No new timer, clock source, remote query,
  clock adjustment, or process infrastructure.
- Only round the outgoing HolePunch DateTime; carry at 500 ms and saturate
  at the existing u32 wire ceiling. Accounting and signed response continue
  to use floor seconds; old public driver/drain accept explicit integral
  values unchanged.
- Use one actual target owner and one actual bounded drain through explicit
  wrappers. Leave runtime codec, queue, destination profile, authentication
  and token ownership untouched.
- Plan 532's real behavioral lane remains byte-identical. Its source guard
  originally anchored the old public method names to direct implementation
  bodies. Update its exact assertions to follow both the preserved legacy
  wrappers and single real typed owner, assert production does not revert to
  the integral path, and reject a mutation using wire time for token
  accounting. Plan 536's successor guard retains all predecessor behavior,
  lock and bounded-drain assertions and pins the updated source guard hash.
  No relaxed check or skipped predecessor test.
- The established data-phase DateTime producer is still absent. Periodic
  sending is recommended by the specification, but cadence, padding,
  admission, ACK/transport ownership and privacy require a separate plan.
  No claim that this change implements it.
- No public I2P peers, live qualification or clock-health publication gate.

## Qualification

Deterministic 499/500 ms, carry/saturation and legacy explicit-input tests.
A controlled loopback receiver decodes physically staged authenticated
HolePunch datagrams for below/at half-second and old explicit inputs, checks
the actual DateTime, signed RelayResponse timestamp and signature, token
presence and correlation. Existing source/lock/replay/establishment and
behavioral tests still run. All exact native gates required before any
review-ready claim.
