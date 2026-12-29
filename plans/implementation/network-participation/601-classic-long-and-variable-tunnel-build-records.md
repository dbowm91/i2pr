# Plan 601 — classic long and variable tunnel-build records

**Status:** registered. Awaits the pinned-source audit of the 528-byte build
record cryptography; no capability claim exists yet.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-14.
**Depends on:** Plans 107/108/115/188 passed (bounded build framing, short
build substrate and reply interop); Plan 592 observed only
`ShortTunnelBuild` on the public line. The exact-pinned i2pd 2.61.0 and
Java I2P 2.13.0 sources are the research authority. No production change is
authorized before the pinned-source audit.
**Posture:** Runtime-neutral codec and transit-owner routing; no public
claim without deterministic vectors and live evidence.

## 1. Objective

Remove the opaque treatment of classic long and variable tunnel-build records
(I2NP types 21–24: `TunnelBuild`, `TunnelBuildReply`,
`VariableTunnelBuild`, `VariableTunnelBuildReply`) at the record-handling
boundary: decode and validate the bounded 528-byte record layout, carry the
router's participation rules (creator correlation, participation refusal,
admission/rollback, bounded reply format) at parity with
`ShortTunnelBuild`, and prove the behavior with deterministic protocol
vectors and one bounded live observation if a public peer sends one. If the
pinned-source audit shows a required classic-record primitive is absent or
out of scope, the plan closes by recording the exact typed refusal/count and
registers the crypto successor rather than inventing one.

## 2. Why ready

The proto layer already frames all four types as bounded
`DeferredBuildRecords` with `VARIABLE_BUILD_RECORD_SIZE = 528`
(`crates/i2pr-proto/src/i2np/mod.rs`, `tunnel.rs`, `message.rs`), and the
exact-pinned i2pd 2.61.0 sources are available as the research authority
(Plan 285's table lists types 21–24). Plan 592's live window saw only
`ShortTunnelBuild` on NTCP2 and SSU2, so no classic-record traffic has ever
been observed by i2pr. The review of 2026-12-14 found no plan-of-record for
long/variable build coverage; this plan is the registered owner.

The structural framing is in place; the decision is bounded by the audit:
identify the exact classic build crypto/record semantics from the pinned
reference, implement what is required for parity where the tree has the
approved primitives, and pin the refusal/count where it does not. No new
crypto primitive is invented under this plan; if one is needed, that is a
separate ADR/successor.

## 3. Current implementation evidence

- `crates/i2pr-proto/src/i2np/tunnel.rs:57` — `DeferredBuildRecords` holds
  opaque encrypted record bytes; `I2npBody` maps types 21/22/23/24 to it
  (`message.rs:25–31`).
- `crates/i2pr-proto/src/i2np/message.rs:117–123` and `:556–575` —
  fixed 8×528 for type 21/22, variable count×528 for 23/24, and 218-byte
  short records for type 25.
- `crates/i2pr-daemon/src/transit_owner.rs` and
  `crates/i2pr-daemon/src/router_i2np.rs` — transit handling currently
  recognizes `RouterI2npKind::ShortTunnelBuild` for
  `TunnelBuildReserved`; types 21–24 fall through as opaque/unsupported.
- `plans/closure/exploratory-tunnels/108-status.md` and
  `plans/implementation/mixed-router-interop/188-m6-short-build-reply-interop-corrective.md`
  — the short-build substrate and the recorded sender-shaping question
  (`classic/variable builds`).
- `specs/support.toml` — `i2np.tunnel-framing`, `i2np.garlic-data-framing`,
  `i2np.initial-bodies`, and `tunnel.live-build` remain deferred; this plan
  does not change their support status beyond the measured record result.

## 4. Invariants

1. **Bounded and strict.** All record counts, sizes, offsets, and buffers are
   checked with bounded arithmetic; malformed/oversize records are rejected
   with typed errors and never panic or allocate unboundedly.
2. **No crypto invention.** Only approved, tested primitives already in the
   dependency graph are used; if the pinned-source audit identifies a missing
   primitive, the plan stops at a documented successor boundary instead of
   adding local crypto.
3. **Participation parity.** Any admitted classic/variable build passes the
   same creator-correlation, participation/refusal, admission ceiling,
   rollback, and sanitized logging rules as `ShortTunnelBuild`; a disabled or
   refused posture cannot be bypassed through the classic record types.
4. **No advertisement.** `router.version` stays `0.9.62`; no new capability,
   default, or support advertisement is added; `caps=f` stays refused.
5. **Reference-faithful, not patched.** The pinned i2pd/Java sources are
   read-only research; no reference patch or vendor copy.
6. **No opaque re-labeling.** A record type is either handled with a typed
   path and tests or explicitly refused/counted with a typed reason; opaque
   `DeferredBuildRecords` must not remain the silent production answer for a
   type the router claims to process.

## 5. Scope

### 5.1 In scope

- Pinned-source audit of types 21–24 record layout, encryption/decryption
  stages, next-hop/reply semantics, and what a router actually receives and
  sends.
- A typed record/body model as needed in `i2pr-proto` (bounds, parsing,
  encoding) with exact consumption.
- Transit/inbound routing: dispatch classic/variable builds through the same
  bounded admission/refusal/rollback path as short builds where the audited
  crypto is available; otherwise a typed, counted refusal with no opaque
  acceptance.
- Deterministic vectors/fixtures derived from the pinned specification and
  negative controls; optional bounded live observation if a public peer sends
  one; evidence/checker and roadmap/support wording only for what was proved.

### 5.2 Out of scope

- Inventing or adding a new cryptographic primitive without a separate
  approved plan/ADR; PQ/v3/v4 builds; long-record support for roles the
  pinned audit shows do not use them.
- Claiming general two-family or public transit capability, advertisement,
  or floodfill `caps=f`.
- Changing `router.version`, support `advertised` flags, or historical
  closure records.

### 5.3 Explicitly refused

- Treating opaque bytes as accepted records or silently dropping them.
- Weakening a record validation, authentication, or admission limit.
- Patching/vendoring a reference router or using raw reference logs as
  evidence.
- Editing Plan 592's closure or relabeling a short-build result as a classic
  result.

## 6. Required production changes

Determined by WP1's pinned-source audit: either (a) typed parsing/routing for
the classic/variable record types using approved primitives, or (b) a typed
refusal/count path replacing the opaque fallthrough, with the audit's reason.
No production change is pre-authorized beyond the bounded codec work needed to
make the type distinction explicit and total.

## 7. Work packages

1. **WP1 — pinned-source audit.** Document the exact types 21–24 record
   layout, crypto, direction, and required router actions from the pinned
   sources; record whether i2pr has the approved primitives and what the
   bounded implementation/refusal decision is.
2. **WP2 — typed codec.** Add/replace the bounded typed record model and
   exact-consumption tests for types 21–24, including count/size extremes.
3. **WP3 — routing and parity.** Wire the inbound/transit path to the same
   creator-correlation/participation/admission/rollback machinery as
   `ShortTunnelBuild` where implemented; otherwise log/count the typed
   refusal without accepting. Add deterministic end-to-end tests.
4. **WP4 — evidence and docs.** Sanitized evidence/checker self-test for the
   deterministic path and any bounded live observation; update the roadmap
   and support-inventory wording only for the proved result.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** An unsupported or malformed classic/variable record is a typed
refusal, never a panic or silent drop. If the audit finds a missing primitive,
the plan stops at that boundary and registers the successor.

**Cancellation.** Live observation has a bounded deadline and clean shutdown;
shutdown admission policy follows Plan 597's owner and is not duplicated here.

**Restart.** No persistent state is added; deterministic fixtures are
reproducible.

**Contention.** One inbound dispatch owner remains; no new task/socket/timer.

## 9. Compatibility and migration

Existing `ShortTunnelBuild` paths and all wire constants stay unchanged.
`DeferredBuildRecords` may remain for genuinely deferred legacy/obsolete
payloads, but production handling of types 21–24 becomes typed and explicit.
No config schema change; no advertisement.

## 10. Required tests

- Bounded codec tests for types 21–24 at count/size extremes and malformed
  inputs (0 count, > max records, truncated, oversize, wrong record size).
- Deterministic dispatch tests: creator bypass, participation refusal,
  accepted/rolled-back registration, and reply format parity for the types
  the audit authorizes; typed refusal/count for any type not implemented.
- Evidence checker self-test if a live observation is recorded.
- Existing short-build/transit tests remain green.

## 11. Verification commands

```text
cargo test --locked -p i2pr-proto --all-targets
cargo test --locked -p i2pr-daemon --lib transit_owner -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib transit_composition -- --test-threads=1
cargo test --locked -p i2pr-tunnel --all-targets
bash scripts/check-m11-transit-boundaries.sh
bash scripts/check-m11-per-epoch-composition.sh
```

## 12. Documentation

Write the pinned-source audit as a doc/section under `docs/architecture/` or
the plan's evidence; update `specs/support.toml` only for a proved tested
subset and never raise `advertised` above evidence. Update the roadmap
milestone row at closure.

## 13. Acceptance criteria

Either (a) types 21–24 have a bounded typed codec and production routing at
parity with `ShortTunnelBuild`, proven by deterministic vectors/tests and,
if observed live, sanitized evidence with no opaque acceptance; or (b) the
pinned-source audit concludes the classic types require a missing primitive
or are not sent by deployed peers, the production path replaces opacity with
a typed counted refusal, and a successor plan/ADR is registered for any
missing primitive. No advertisement and no wire regression.

## 14. Stop conditions

- A new cryptographic primitive or reference-router patch is required.
- A record count/size or admission bound must be weakened to accept a frame.
- The audit cannot be grounded in the pinned source or deterministic vectors.
- A historical closure record would be edited to fit the result.

## 15. Closure evidence required

The pinned-source audit record (commit/line references, sanitized), deterministic
test outputs, any sanitized live observation and checker self-test, and a
closure naming which types are handled and which are typed-refused with
counters.

## 16. Handoff notes

Start from the pinned-source audit, not from a guess at the 528-byte crypto.
The proto framing already exists; the gap is semantics and routing parity.
Do not touch `router.version`, advertisement, or the deferred support flags
without measured evidence. Plan 597 owns shutdown admission; Plan 596 owns
the classed dual record.
