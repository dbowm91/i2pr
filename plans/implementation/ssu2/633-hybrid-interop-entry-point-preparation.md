# Plan 633 — Hybrid interoperability entry-point preparation

**Status:** in progress; no external qualification claimed.
**Subsystem:** SSU2 with client-owned LeaseSet integration.
**Classification:** corrective infrastructure.
**Baseline:** `d72dbeac06974981b958319f0db6d4e3aad9b40d`.
**Dependencies:** existing local product from Plans 605–607; their independent interoperability gates remain open.

## Invariants

No public-network run, production deployment, advertisement, support-tier or default change. Retain the existing Plan 161 classical result. Preserve the one-static-secret inbound capability and reject mismatched advertised encryption keys without state mutation. Neither a configured peer variant nor an unauthenticated packet proves a negotiated handshake.

## Corrective scope

- Permit the already-produced type 6/type 4 same-static-key LeaseSet2 at the client ownership boundary; validate each ordered I2CP public/private pair before installing it.
- Pass signed peer RouterAddress PQ and MTU hints through the controlled router-only bootstrap. Select local MTU overhead using the actual address family. The default local MTU remains 1280. A separate loopback-only construction seam permits up to 1500 for controlled v4 qualification; data-phase payload remains bounded by 1280 with family-correct overhead.
- Track the authenticated SSU2 wire version on the exact live link. Require a session and correlated small/fragmented I2NP DeliveryStatus exchanges in the independent initiator qualification lane.
- Refresh the existing manifest/lock digest guards to the reviewed exact baseline, with no change to dependencies or the non-advertising posture.

## Controlled qualification handoff

After local tests, the operator can run the ignored SSU2 lane on an **isolated IPv4 loopback** stock fixture, whose executable version/commit and configuration have been independently pinned by the existing interop harness. For each implementation (i2pd 2.61.0, Java I2P 2.13.0) independently select a signed RouterInfo address and MTU allowing the expected variant; provide a fresh evidence directory:

```sh
I2PR_SSU2_HYBRID_INTEROP=i2pd \
I2PR_SSU2_HYBRID_VARIANT=v4 \
I2PD_ROUTER_INFO=/path/to/isolated-peer/router.info \
I2PD_SSU2_ENDPOINT=127.0.0.1:17654 \
I2PR_SSU2_BIND=127.0.0.1:17655 \
EVIDENCE_DIR=/path/to/fresh-evidence \
cargo test --locked -p i2pr-runtime --test ssu2_independent \
  ssu2_hybrid_pinned_interop -- --ignored --exact --nocapture
```

Repeat with `v3` (peer MTU forcing ML-KEM-512) and `classical` (opt-in off), and separately with `java`. An environment label is not peer binary provenance; retain the existing harness's pin verification, process exit status, capture and exact evidence. The test itself verifies signed RouterInfo, endpoint, exact authenticated live link version and both exchanges; it refuses nonloopback input. This is only initiator evidence, not responder, IPv6, stock-version provenance, NTCP2 or ECIES evidence.

## Local verification

Rust 1.89 Linux: `i2pr-client --test plan166_trajectory` (14 passed including signed dual-key install and valid-signature mismatch refusal); `i2pr-transport-ssu2 --test handshake` (28 passed); `i2pr-runtime --test ssu2_local` (21 passed including both authenticated ends of v4/v3/classical real UDP matrix and nonloopback bind/dial refusal). Plan uniqueness and registry drift guards pass with zero advertised surfaces. The external stock lane is deliberately ignored by default; compiling the gate is not executing it.

## Production MTU boundary (not yet enabled)

The local-loopback override is a qualification seam, not a production PMTU policy. Adding an operator setting now would make it possible to select larger handshakes without a complete wire-length contract.

- `i2pr-transport-ssu2/src/state_machine.rs`: the initiator checks the v4 MTU eligibility threshold, but the responder's `on_session_request` only checks `accept_hybrid`; require family-correct local MTU admission before expensive hybrid processing. Check actual sealed SessionRequest and SessionCreated UDP length against the applicable IP MTU minus IPv4/IPv6 and UDP overhead, including padding. Initiator must use the minimum of declared local and signed peer MTU; exercise exact threshold and below-threshold fixtures. Never stage a packet that exceeds the measured/declared bound.
- `i2pr-runtime/src/ssu2_runtime.rs`: `stage_class_locked` currently applies the IPv4 maximum to IPv6. Enforce the actual family maximum. `apply_initiator_actions` currently ignores a failed staging result while collecting confirmed fragments and observing Established; a new MTU refusal must be handled before session promotion, not by silently dropping a packet. Preserve conservative 1000-byte SessionConfirmed fragmentation and 1280-byte family-correct data-phase/path-validation bounds while larger handshake-specific MTU is qualified.
- Only then add an explicit bounded operator-owned `1280..=1500` MTU setting with default 1280. Wire it through validated daemon configuration to the runtime, and reconcile signed initial RouterInfo and gated publication options with the explicit family-specific policy. Do not create a reachability class nor publish an unqualified route. If route MTU cannot be established or the encoded packet does not fit, fail closed or select a permitted lower handshake before commitment; do not silently claim hybrid success on an incomplete session.

Acceptance: deterministic encoded-length positives at and above the v4 floor and refusal below it for both families, real loopback UDP negotiated v4/v3/classical and mismatch/refusal cases, explicit no-oversize send proof, no promotion upon refused handshake packet, and existing classical/data/fragmentation regressions. Separately exercise the daemon's real config/RI entry point and verify default and reachability/advertisement guards. Only pinned independent and operator-controlled live qualification can establish actual external interoperability.

## Remaining gates

The daemon still uses its conservative 1280 MTU; making production v4 possible needs an explicitly configured, independently qualified local path MTU policy. Both stock peers with independently verified provenance, both directions, all required variants, address-family cases, real ECIES/LeaseSet shape traffic and NTCP2 hybrid/classical matrix remain required by Plans 605–607. Any unexecuted lane is unqualified. Live-network work is expressly separate from this plan.
