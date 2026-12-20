# Plan 614 — publish truthful SSU2 capabilities in dual-transport records

**Status:** passed. Closure: `plans/closure/network-participation/614-status.md`. **Predecessor:** Plan 613 (stock-compatible three-party peer test), closed blocked at `blocked-integration-not-established`; its closure is historical and is not rewritten, and Plan 618 is its corrective successor whose passed closure satisfied this plan's prerequisite. **Successor:** none; Plan 617 and Plan 619 are independent and are not gated on this plan.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-18.
**Depends on:** Plan 618's passed closure (ADR 0053 plus the live stock-confirmed gate and classed `R` install) satisfies this plan's Plan 613 corrective prerequisite; Plan 613's historical closure remains blocked and untouched, and no `B` publication is authorized before Plan 618's passed closure. Plan 526's passed closure is the authority for the `C` introducer role, its live-only publication and its stale-letter refusal; it is not reopened. Plan 495 remains the peer-eligibility model. Plan 604's classed install and ADR 0050 `R` gate, Plan 612's checked send, Plan 589's six-fact gate, Plan 591's retry and Plan 597's shutdown admission are unchanged.
**Forward amendment 2026-12-20:** Plan 618 closed passed with ADR 0053, a fresh stock-confirmed peer test and a classed `reachable=true` public install. Its closure satisfies the corrective prerequisite that Plan 613 was not able to close. All prerequisite references below to Plan 613 closing passed are therefore satisfied by Plan 618's passed closure (recorded in `plans/closure/network-participation/618-status.md`); Plan 613's blocked closure is not edited and no live run is opened for this plan.
**Forward amendment 2026-12-20 (closure):** Implemented and closed passed as `passed-publish-truthful-ssu2-capabilities-in-dual-transport-records`; record `plans/closure/network-participation/614-status.md`. The runtime seam reads the existing `peer_test` runtime configuration only together with a usable bound socket for the queried family and a running, non-shutdown runtime; the daemon never reads configuration for a capability letter. "Rebuilt from current state rather than grandfathered" is realized by per-cycle recomposition in the owner/daemon composition plus the install gate's typed refusal of a stale `B`/`C` record; the gate does not rewrite a refused record. Local qualification accepts the stock alphabet in any unique order, absent `caps` on the direct form, family-optional `B`/`C`/`BC`, and family digits covering the host when present, while keeping the three forms exclusive.

**Posture:** Public I2P capability truthfulness only. One process at a time on the existing public-trial identity; no second router, reference router or fixture as evidence. No new task, timer, socket, dependency, configuration key, crypto primitive or `unsafe` code. No `caps=f`, no support-surface advertisement and no `router.version` change.

## 1. Objective

Make the SSU2 address capabilities the router publishes in its dual-transport records match only capabilities it actually holds, using the stock `B`/`C`/`4`/`6` alphabet:

1. **`B` only when the stock-compatible peer test is live and eligible.** Plan 613 is the prerequisite that makes the stock peer test real. Before Plan 613 closes passed, every path must withhold `B`; after closure, `B` may appear only while the runtime-authored peer-test capability is live and eligible. A compile-time constant, configuration opt-in, remote peer claim or old unconditional `B` is never evidence.
2. **`C` remains Plan 526's live introducer role.** Plan 614 preserves Plan 526's runtime-owned rule: `C` rides the direct form only while the introducer role is live, and a stale `C` is refused rather than silently published. Combining truthful `B` with `C` must not weaken that control.
3. **Accept the stock address alphabet without inventing a canonical order.** The remote parser `Ssu2Capabilities::parse` already accepts known `4`, `6`, `B` and `C` in any unique order, ignores unknown bytes, refuses duplicate known letters and treats an absent `caps` option as empty. Local publication qualifiers must accept the stock shapes Java I2P 2.13.0 and i2pd 2.61.0 emit — Java direct `4`/`6`/`B`/`BC`, Java introducer-including `B4`/`B6`, i2pd published `B`/`C`/`BC` or absent, i2pd unpublished `4`/`6` — with the host/port endpoint's IP family authoritative and a family digit optional when the host defines family. Keep the local direct, role-bearing and introducer-only forms exclusive without imposing family-first order; do not reject stock `BC`, `B4`/`B6` or family-optional `B`/`C`/`BC`. Duplicate known letters and unknown letters are refused only as explicit local strictness, while `f`, `R` and class letters are never SSU2 address caps; the `R` reachability letter stays classed-record-only under ADR 0050.
4. **Keep the Plan 495 peer-eligibility predicate truthful.** Its SSU2 testing-cap predicate and self-tests must handle the stock `B`/`C`/`BC`/`B4`/`B6` combinations and any unique order without changing the version floor, the `C` handling or a peer-selection verdict.

Plan 614 only publishes truthful SSU2 capability bits in records the runtime already owns. It does not implement the peer test (Plan 613), direct exploratory lookups (Plan 615), bounded transit delivery (Plan 616) or the public indexer-page trial (Plan 617).

## 2. Why ready

This plan is registered but **not ready for implementation** until Plan 613 closes passed. That blocker is a factual dependency, not an unresolved design: publishing `B` before the stock-compatible peer test is confirmed would advertise an unproven capability. Once Plan 613's accepted ADR and closure exist, the remaining work is bounded by the current tree and pinned references:

1. **The stock shapes are known.** Pinned Java 2.13.0 `UDPTransport.java:3034–3051` builds direct caps `4`/`6` (not testing) or `B`/`BC` (testing), and `B4`/`B6` when introducers are required and no direct endpoint is included; `UDPAddress.java:41–43` defines `B`/`C`. Pinned i2pd 2.61.0 `RouterInfo.cpp:1350–1373` publishes `B`/`C`/`BC` or omits caps when published and family `4`/`6` when unpublished, `:561–584` parses `4`/`6`/`B`/`C` in any order while ignoring unknown characters, and `:468–475` strips `B` below the peer-test version floor. Java's `B4`/`B6` address carries introducers with no host/port; i2pd's published `B`/`C`/`BC` omits the family digit and i2pr must not require one. No reference pin changes and no new ADR is required beyond Plan 613's decision.
2. **The model already exists.** `crates/i2pr-transport-ssu2/src/address.rs:497–546` carries `Ssu2Capabilities` with `IPV4`, `IPV6`, `PEER_TEST` and `RELAY` bits and accessors; `:1406–1435` already accepts known flags in any order, ignores unknown bytes, rejects duplicate known flags and `address.rs:873` treats an absent `caps` as empty. The runtime already knows `introducer_service_enabled` from Plan 526. What is missing is truthful composition and local qualification that does not mistake its own family-first publication order for a stock requirement, not a new primitive.
3. **The current gap is concrete.** `crates/i2pr-netdb/src/floodfill_role.rs:234–291` qualifies only exact `4`/`6` caps, so it rejects stock `B`/`BC` (no family digit) and `B4`/`B6` (introducer-including); `:314` qualifies a role address only as exact `4C`/`6C`, so it rejects stock `BC`/`C` and any non-canonical order; `:383`'s introducer-only rule accepts only family letters and rejects Java's `B4`/`B6`. `crates/i2pr-daemon/src/router_i2np.rs:3319–3357` hardcodes the published dual-transport SSU2 caps to the family letter, while `:3589–3605` sets `B` unconditionally in the operator-bind base and appends `C` when the role is configured. Plan 526's story must remain the only `C` authority.
4. **Plan 495 already models the testing predicate.** `scripts/plan495-peer-eligibility.py:430–515` skips `C` addresses for reachability and requires `B` plus the `0.9.62` peer-test floor; its self-tests use `46`/`46C` fixtures. The predicate and self-tests can be updated to cover stock `B`/`C`/`BC`/`B4`/`B6` and family-optional/any-order forms without moving the selection verdict.
5. **No new machinery is needed.** The work is in the existing transport cap model, NetDB qualification rules, daemon composition/install gate, and the existing Plan 495 script. It needs no socket, task, timer, dependency, configuration key, crypto primitive, live window or second process.

The only open prerequisites are Plan 613's closure and the already-authoritative Plan 526 role state. Until Plan 613 closes, the plan stays blocked and no `B` path is enabled.

## 3. Current implementation evidence

- `crates/i2pr-netdb/src/floodfill_role.rs:234–291` — `parse_ssu2_fields` validates host, port, `mtu`, version `v`, `caps`, `s` and `i`; `is_qualified_ssu2_address` currently requires the caps string to be exactly `4` or `6`, so stock `B`/`BC` direct addresses and `4B`/`6B` i2pr composites are rejected as unqualified.
- `crates/i2pr-netdb/src/floodfill_role.rs:314` — `is_qualified_ssu2_relay_role_address` currently requires exactly `4C` or `6C`. It refuses stock `BC`/`C` and `4BC`/`6BC`; it must accept the C-bearing stock shapes while staying exclusive from the direct and introducer-only rules.
- `crates/i2pr-netdb/src/floodfill_role.rs:383` — the introducer-only rule forbids a host and port and accepts only a family caps string; it refuses Java's stock introducer-including `B4`/`B6` shape. Plan 526's guarantee that the introducer-only form carries no `C` remains; accepting stock `B4`/`B6` does not grant the relay role.
- `crates/i2pr-transport-ssu2/src/address.rs:497–546` — `Ssu2Capabilities` already has `PEER_TEST` (`B`) and `RELAY` (`C`) accessors. `parse_capabilities` at `:1406–1435` accepts known flags in any order, rejects duplicate known flags and uses `_ => continue` for unknown bytes; that stock tolerance is correct for remote parsing. Local qualification may refuse unknown letters as explicit strictness but must not reject stock known-letter shapes or impose family-first order.
- `crates/i2pr-daemon/src/router_i2np.rs:3319–3357` — `qualified_public_dual_ssu2_address` emits only the host-family letter in `caps` and then calls `is_qualified_ssu2_address`. Truthful `B` and Plan 526 `C` never reach this published dual-transport address.
- `crates/i2pr-daemon/src/router_i2np.rs:3589–3605` — `operator_bind_ssu2_option_entries` starts `caps` with `B` unconditionally and appends `C` when `introducer_service` is configured. This is the unconditional `B` the plan must replace with runtime-authored eligibility; it is not evidence that the peer test works.
- `scripts/plan495-peer-eligibility.py:430–515` — the reachability predicate skips any SSU2 address carrying `C`; `_i2pd_peer_test_cap` requires `B` and the peer-test version floor. Its self-test fixtures at `:1330–1443` use only `46`/`46C` caps, so stock `B` combinations are not covered.
- Plan 526's closure (`plans/closure/network-participation/526-status.md`) records `C` as live-role-only, direct-form-only, stale-role-refused and introducer-only-free; it explicitly leaves the `B` advertisement out of scope. Plan 613's registered plan owns the stock-compatible peer-test prerequisite. Neither historical closure is edited.

## 4. Invariants

1. **Truthful `B`.** No i2pr-published SSU2 address carries `B` before Plan 613 closes passed. After closure, `B` appears only while the runtime-authored peer-test capability is live and eligible. Removing eligibility, disabling the capability, failing its stock-compatible test path or regressing Plan 613 withdraws `B` on the next install and refuses a stale `B` record. `B` is never derived from a configuration key, a remote peer's claim, a compile-time assumption or the old unconditional base builder.
2. **Plan 526's `C` is preserved.** `C` is published only while the introducer role is live, on the direct form only, and a stale `C` is refused by the install gate rather than silently omitted or published. `C` remains a runtime-authored role claim, not a consequence of `B` or configuration.
3. **Stock alphabet and exclusive local forms.** Remote parsing uses the stock-permissive `Ssu2Capabilities::parse`: known `4`/`6`/`B`/`C` flags in any unique order are accepted, unknown bytes are ignored, duplicate known flags are refused and an absent `caps` option is empty. Local i2pr publication may keep its own family-first order — direct `4`/`6` plus truthful `B` (`4`, `6`, `4B`, `6B`), role-bearing `4`/`6` plus truthful `B`/`C` (`4C`, `6C`, `4BC`, `6BC`) — but that order is not a stock requirement: the local qualifiers also accept stock direct `B`/`BC`/`C` without a family digit (the host/port defines the family), stock role `BC`, and Java's introducer-including `B4`/`B6`. The introducer-only local form forbids host/port, requires a family letter and accepts optional `B`, never `C`. Duplicate known letters, unknown letters (local strictness), `f`, `R`, class letters, a family/host mismatch or an empty caps string are typed refusals; `BC`, `4CB`, `46C` and `46` are not blanket refusals, and no family-first canonical grammar is required. `R` remains ADR 0050's classed-only reachability letter, never an SSU2 address cap.
4. **Dual-transport and class records are unchanged.** The class letter, the `class_letter=N reachable=false` install, Plan 604's `confirmed_external_installed` / `R` gate, Plan 597's shutdown refusal and Plan 612's checked out-of-session send keep their exact semantics. Plan 614 adds truthful SSU2 capability bits only; it does not add `R` to an SSU2 address, add `B`/`C` to an NTCP2 address, or change any reachability proof.
5. **Plan 495 stays conservative.** Its SSU2 peer-test predicate accepts stock `B` combinations and keeps the `0.9.62` version floor; an address with `C` still does not become a reachability target, and an address without `B` is not testing-eligible. The predicate never upgrades a peer-selection verdict or bypasses a version/eligibility refusal.
6. **No widened machinery or advertisement.** No new task, timer, socket, dependency, configuration key, crypto primitive or `unsafe` code. `specs/support.toml` keeps zero advertised entries, `caps=f` stays refused, `router.version` stays `0.9.62`, and nothing is advertised beyond the runtime-authored stock SSU2 address caps. No record is seeded and no live run is required for this plan.

## 5. Scope

### 5.1 In scope

- NetDB SSU2 capability qualification for stock direct `4`/`6`/`B`/`BC`/`C`, introducer-including `B4`/`B6` and family-optional forms, with exclusive local direct, role-bearing and introducer-only rules and no family-first grammar.
- Runtime/daemon composition of the published SSU2 caps from the live, eligible peer-test capability (after Plan 613 closure) and Plan 526's live introducer role.
- The install-gate refusal of stale `B` or `C` and typed counters for the new refusal reasons.
- Replacement of the unconditional `B` in `operator_bind_ssu2_option_entries` with runtime-authored eligibility.
- The Plan 495 predicate and self-tests for stock `B`/`C` combinations.
- Deterministic unit, boundary, install and regression tests; documentation of the truthful capability rule.

### 5.2 Out of scope

- Implementing the ADR, stock message shape, order, endpoint authority or helper selection of Plan 613; that plan remains the gate.
- Changing Plan 526's introducer role, its live-role owner, its selection/dial path, its `C` qualification or its stale-role refusal, except to preserve them under the combined `B`/`C` alphabet.
- Plan 604's classed install and `R` gate, Plan 612's checked send, Plan 589's six-fact gate, Plan 591's retry, Plan 597's shutdown admission and Plan 495's peer selection thresholds.
- Direct exploratory DatabaseLookup and peer rotation (Plan 615), bounded on-demand transit delivery and terminal telemetry (Plan 616), or the public indexer-page trial (Plan 617).
- `caps=f`, `router.version`, support-surface claims, a second router, a seeded store, a new configuration key, network topology, clearnet fetch, ElGamal/classic LeaseSet Streaming or Streaming wire changes.

### 5.3 Explicitly refused

- Publishing `B` before Plan 613 closes passed, without a live eligible peer-test capability, or because the base builder previously set it unconditionally.
- Publishing `C` while the introducer role is not live, or letting `B` make an unearned `C` qualify.
- Accepting duplicate known letters, `f`, `R`, class letters or a family/host mismatch in local qualification; or treating stock `BC`, `B4`/`B6`, `C` or any unique known-letter order as invalid because it is not family-first. Unknown letters are refused only as local strictness; remote stock parsing ignores them.
- Adding `B` or `C` to NTCP2, moving `R` into address caps, or weakening the local direct/role/introducer-only separation to make a test pass. Do not add `C` to the introducer-only form; accepting stock `B4`/`B6` there does not grant a role.
- Treating Plan 526's closed role, Plan 613's blocked state, a deterministic fixture, a remote peer's `B` or a historical record as live eligibility; lowering a parser, version or eligibility floor; rewriting a historical closure.

## 6. Required production changes

1. **One stock-aware local capability qualifier in NetDB.** Replace the exact-match direct and role tests with local rules that accept the stock shapes without inventing a family-first grammar: direct accepts host/port with optional family (must match host when present), optional `B` and no `C` (`4`, `6`, `4B`, `6B`, `B`); role-bearing accepts host/port with `C`, optional `B` and optional family in any unique order (`C`, `BC`, `4C`, `6C`, `4BC`, `6BC`); introducer-only forbids host/port, requires a family letter and accepts optional `B` (including Java `B4`/`B6`), never `C`. `Ssu2Capabilities::parse` stays stock-permissive (any order, unknown ignored, duplicate known refused). Local qualification rejects duplicate known letters, `f`, `R`, class letters, family/host mismatch and (as explicit local strictness) unknown bytes; it must not reject `BC` or require family-first order. `is_qualified_ssu2_address`, `is_qualified_ssu2_relay_role_address` and `is_qualified_ssu2_introducer_address` keep their public meanings and existing `4`/`6`/`4C`/`6C` records stay qualified.
2. **Runtime-authored capability state.** The runtime composes the truthful `B` bit from Plan 613's live, eligible stock-compatible peer-test capability and the `C` bit from Plan 526's live introducer role. Expose one bounded composition seam to the daemon and install gate; do not add a configuration key. Before Plan 613 closure, the seam reports `B` unavailable.
3. **Truthful dual-transport builder.** Update `qualified_public_dual_ssu2_address` in `crates/i2pr-daemon/src/router_i2np.rs` to build i2pr's caps string from its host-family letter with `B` only when the runtime seam says eligible and `C` only when Plan 526's role is live, then re-run the NetDB qualifier. i2pr's own order is one valid stock alphabet order, not a requirement on peers. Replace the unconditional `B` in `operator_bind_ssu2_option_entries` with the same seam so a base record cannot manufacture it.
4. **Install gate and typed refusals.** Extend the existing Plan 526 live-role install gate so a published record carrying `B` without live eligibility or `C` without a live role is refused with typed, counted reasons before the record can reach the wire. A record with no `B`/`C` is rebuilt from the current state rather than grandfathered. Preserve Plan 604's class install, `R` transition and Plan 597's shutdown rule.
5. **Plan 495 and documentation.** Update `scripts/plan495-peer-eligibility.py` and its self-tests for the stock `4`/`6`/`B`/`C` combinations and invalid strings while keeping the version floor and peer-selection outcome. Update the architecture documentation for the truthful capability rule and this plan's closure evidence.

## 7. Ordered work packages

1. **WP0 — verify corrective Plan 618 closure.** Confirm Plan 618 closed passed with ADR 0053 and the live stock peer-test and classed `R` evidence; link it. Plan 613's historical closure remains blocked and is not rewritten. If Plan 618 were still blocked or failed, stop: no `B` code and no live claim.
2. **WP1 — stock-aware local qualifier.** Update the three local qualifiers for stock direct/role/introducer shapes without family-first order, keep `Ssu2Capabilities::parse` permissive, preserve exclusive local forms and add typed refusal tests for every valid and invalid shape.
3. **WP2 — runtime composition and daemon builder.** Wire the live eligible `B` and Plan 526's live `C` into `qualified_public_dual_ssu2_address` and `operator_bind_ssu2_option_entries`; remove the unconditional `B` and prove i2pr's `4B`/`6B`/`4C`/`6C`/`4BC`/`6BC` composition while stock `B`/`BC`/`C`/`B4`/`B6` shapes are also accepted.
4. **WP3 — install gate and counters.** Refuse stale `B`/`C`, preserve Plan 526 stale-role refusal, Plan 604's classed install/`R` gate and Plan 597's shutdown admission; add sanitized reason counts.
5. **WP4 — Plan 495 and deterministic verification.** Update the Plan 495 predicate/self-tests for stock `B`/`C`/`BC`/`B4`/`B6` and family-optional/any-order inputs, add regression, boundary and invalid-input tests, and run the exact commands in `11`. No live window is opened for this plan.
6. **WP5 — closure records.** Write the closure record with the Plan 613 and Plan 526 links, deterministic outputs and sanitized counts; update the registry and roadmap. Do not rewrite Plan 526, Plan 604, Plan 612, Plan 613 or any historical closure.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** Plan 613 remaining blocked or failing withholds `B` and leaves this plan blocked with no production change. A malformed, duplicate-known, `f`, `R`, class-letter or family/host-mismatched local caps string is a typed refusal before qualification or publication; stock `BC`/`B4`/`B6` and family-optional `B`/`C`/`BC` are valid inputs, not failures. Unknown letters are refused only as local strictness; remote stock parsing ignores them. A missing runtime `B`/`C` state omits only the unearned letter and never invents one; if a stale record still carries it, the install gate refuses the record and increments its typed reason. A failed install does not publish a cached or previous record. A failed `C` check preserves Plan 526's existing refusal path.

**Cancellation.** Cancellation stops an in-flight recomposition or install before publication, releases its pending entry and prevents a post-cancel cap line from counting. Shutdown stops new installs under Plan 597; no accept-after-stop path and no post-shutdown record is added. A cancelled request never leaves a half-built `B` or `C` record.

**Restart.** Capability eligibility is not durable evidence. On restart the runtime recomputes whether `B` is live/eligible and whether `C`'s role is live; an unchanged on-disk RouterInfo carrying an old `B`/`C` is refused or rebuilt, never trusted. The committed trial file and identity are unchanged. Plan 613's closure remains the prerequisite for the `B` computation; no previous process run is treated as a fresh capability.

**Contention.** One runtime owner composes the caps and one install gate publishes the record. No lock is held across a network operation, no second composer writes capabilities, and one process owns the public-trial identity. Composition is bounded and allocation-free beyond the existing address; a concurrent install observes either the old fully qualified record or the new fully qualified record, never a partial caps string.

## 9. Compatibility and migration

Existing `4`/`6`/`4C`/`6C` records remain valid and their meaning is unchanged. Stock direct/role records carrying `B`/`C`/`BC`/`B4`/`B6` and i2pr composites `4B`/`6B`/`4BC`/`6BC` are accepted under the matching local rule; no family-first order is required and `BC` is not refused. Remote parsing already accepts any unique order and ignores unknown bytes. On rollout, records that were previously emitted with an unconditional `B` are not grandfathered: they are rebuilt without `B` until Plan 613 closes and the runtime capability is live and eligible. `C` records are already live-role-gated by Plan 526 and stale records stay refused. No RouterInfo, LeaseSet2, Streaming, SAM, I2CP or transit wire shape changes; no configuration schema changes; the committed trial file stays unchanged. `R` remains a classed-record field under ADR 0050 and never moves into SSU2 address caps. Historical closures are not edited and no support claim is raised.

## 10. Required tests

- **Alphabet qualification:** accept direct `4`/`6`/`4B`/`6B` plus stock family-optional `B`, role `4C`/`6C`/`4BC`/`6BC`/`BC`/`C`, and introducer-only `4`/`6`/`46`/`B4`/`B6`; accept any unique known-letter order where the form allows it. Reject duplicates, `f`, `R`, class letters, family/host mismatch and (as local strictness) unknown letters; do not reject `BC` or require family-first order. Remote `Ssu2Capabilities::parse` tests prove any order and unknown tolerance.
- **Truthful composition:** before Plan 613 closure, no `B` is emitted; after closure with a live eligible peer test, `B` is emitted; with the capability disabled, failed or regressed, `B` is withheld and a stale `B` record is refused; with Plan 526's role live, `C` is emitted and with the role absent, stale `C` is refused. Cover i2pr `4B`/`6B`, `4C`/`6C` and `4BC`/`6BC` plus stock `B`/`BC`/`C`/`B4`/`B6` compatibility and prove the unconditional base builder no longer emits `B`.
- **Class and reachability preservation:** Plan 526's direct-form, live-role and stale-role tests remain green; Plan 604's classed install, `class_letter=N reachable=false` and `confirmed_external_installed`/`R` gate keep their outcomes; `R` never appears in SSU2 caps; Plan 612's checked send, Plan 589's six-fact gate and Plan 597's shutdown admission remain green.
- **Plan 495:** self-tests cover stock `B`/`C`/`BC`/`B4`/`B6` and i2pr `4B`/`6B`/`4BC`/`6BC` in any unique order, `C`-bearing addresses skipped for reachability, `B`-less and below-floor addresses unsatisfied, and malformed/duplicate caps refused; the selection verdict and `0.9.62` floor are unchanged.
- **Regression and static:** existing introducer, publication, three-party peer-test, classed-install, reachability and transit tests; `cargo fmt --all --check`; scoped clippy with `-D warnings`; `bash scripts/check-ssu2-vectors.sh`; `bash scripts/check-m12-floodfill-boundaries.sh`; `bash scripts/check-runtime-boundaries.sh`; `bash scripts/check-dependency-direction.sh`.

## 11. Verification commands

```text
cargo fmt --all --check
cargo test --locked -p i2pr-transport-ssu2 --all-targets
cargo test --locked -p i2pr-netdb --all-targets
cargo test --locked -p i2pr-runtime --lib ssu2_runtime -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib router_i2np -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_introducer_advertisement -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_introducer_advertisement_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_introducer_publication -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --test reachability_peer_test_join -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_peer_test_verdict -- --test-threads=1
python3 scripts/plan495-peer-eligibility.py --self-test
bash scripts/check-ssu2-vectors.sh
bash scripts/check-m12-floodfill-boundaries.sh
bash scripts/check-runtime-boundaries.sh
bash scripts/check-dependency-direction.sh
cargo clippy --locked -p i2pr-transport-ssu2 -p i2pr-netdb -p i2pr-runtime -p i2pr-daemon --all-targets --all-features -- -D warnings
```

Plan 618's passed closure and ADR 0053 plus Plan 613's accepted ADR 0051 are the `B` evidence; this plan opens no new live window. Run every deterministic command after Plan 618 closes and before the closure record is written. No command edits the committed trial file, seeds a store or starts a second process.

## 12. Documentation

- Record the truthful SSU2 capability rule in the architecture documentation for `i2pr-netdb`, `i2pr-daemon` and the peer-eligibility model; do not mirror plan status in architecture prose. Link Plan 526's closure as the `C` authority and Plan 613's closure as the `B` prerequisite.
- Update `specs/CONFORMANCE.md` only for the tested stock capability subset after the closure evidence exists; keep `specs/support.toml` advertised entries at zero and never raise an advertisement claim.
- On closure, update this plan's status, `plans/registry.md` and `plans/subsystems/network-participation-roadmap.md`, and write `plans/closure/network-participation/614-status.md`. Do not edit Plan 526, Plan 604, Plan 612, Plan 613 or any historical closure.

## 13. Acceptance criteria

- Plan 613 is closed passed with an accepted ADR, and no `B` is produced before that point. Plan 526's live introducer role, direct-only `C` and stale-role refusal remain unchanged and green.
- NetDB accepts stock `4`/`6`/`B`/`C`/`BC`/`B4`/`B6` and family-optional shapes under the exclusive local direct/role/introducer-only rules in any unique known-letter order; remote `Ssu2Capabilities::parse` remains permissive and unknown letters are refused only as local strictness. `R` remains classed-only under ADR 0050 and no `f` or class letter enters SSU2 caps.
- The published dual-transport SSU2 address carries `B` only when Plan 613's stock-compatible peer-test capability is live and eligible, and `C` only while Plan 526's role is live; with both live it publishes i2pr's family letter with truthful B/C (e.g., `4BC`/`6BC` in i2pr's own order), and a stale record is refused rather than published. Stock peers may publish `B`/`BC`/`C`/`B4`/`B6` without a family digit and must not be rejected for that.
- `operator_bind_ssu2_option_entries` no longer emits `B` unconditionally; class install, `R`, Plan 612's checked send, Plan 589's gate, Plan 591's retry and Plan 597's shutdown admission are unchanged.
- The Plan 495 predicate and self-tests cover the stock combinations without changing the `0.9.62` version floor or the peer-selection verdict. All deterministic `10` suites and static checks pass, and no new live gate is claimed.
- No new task, timer, socket, dependency, configuration key, crypto primitive or `unsafe` code; `router.version` stays `0.9.62`, `caps=f` stays refused, support-surface advertisement stays zero and no historical closure is edited.

## 14. Stop conditions

- Plan 613 is still blocked or fails, its ADR rejects the stock compatibility rule, or an implementation needs `B` before that closure; or a `B` path requires a new configuration flag, unconditional builder or remote-peer claim.
- Plan 526's `C` would be published without a live role, a stale `C` would be silently omitted instead of refused, or the direct/role/introducer-only rules would be collapsed to accept an unearned letter.
- A duplicate known, `f`, `R`, class or family/host-mismatched caps string would be accepted in local qualification, `R` would move into SSU2 caps, or a parser/version/eligibility floor would be lowered to make a test pass; or stock `BC`/`B4`/`B6`/family-optional shapes or any unique known-letter order would be refused by an invented family-first rule.
- Plan 604's classed install/`R` gate, Plan 612's checked send, Plan 589's six-fact gate, Plan 591's retry or Plan 597's shutdown admission would be weakened, or Plan 614 would absorb Plans 615–617.
- A new task, timer, socket, dependency, configuration key or crypto primitive is required; support-surface advertisement rises; `router.version` changes; a second router or live window is introduced; or a historical closure, ADR or pinned reference would be rewritten.

## 15. Closure evidence required

- `plans/closure/network-participation/614-status.md` with links to Plan 613's accepted ADR and passed closure, Plan 526's closure, the requirement-to-evidence matrix, exact commands and results, local-versus-CI truth, invariant/security/migration review, and deterministic test outcomes.
- Sanitized composition and refusal lines only: counts, typed reasons, booleans, event times and 8-character prefixes where applicable. Cover i2pr `4B`/`6B`/`4C`/`6C`/`4BC`/`6BC`, stock `B`/`C`/`BC`/`B4`/`B6`/family-optional/any-order parsing, invalid local refusals, the `B`-before-613 negative control, the stale-`B`/stale-`C` refusals, and the Plan 526/604/612 preservation results. No raw hashes, host addresses, payloads or keys.
- State that no new live window was opened for Plan 614: Plan 613's closure supplies the live `B` eligibility and Plan 526's closure supplies the `C` authority. Record the unchanged identity and committed trial file, the zero support-surface advertisement, unchanged `router.version` and the updated registry and roadmap.
- No closure file is created by registration; write it only after the closed plan and its deterministic verification finish. Do not edit historical closure records.

## 16. Handoff notes

- Start only after Plan 618 closes passed (satisfying Plan 613's corrective prerequisite). Do not implement the unsigned peer-test messages, helper selection or stock order here; that is Plan 613's accepted ADR and code.
- The primary risk is turning `B` back into an unconditional claim or letting `C` survive role loss to make a capability string look complete. Keep the runtime seam as the only source and the install gate as the only publication point.
- Preserve the three exclusive local rules without a family-first stock grammar: direct host/port accepts optional family plus optional `B` and no `C`; role-bearing accepts `C` plus optional `B` and optional family; introducer-only forbids host/port, requires a family letter and accepts optional `B`, never `C`. Accept stock family-optional `B`/`C`/`BC` and Java `B4`/`B6`; do not reject `BC` or require a family digit when the host defines it. Remote `Ssu2Capabilities::parse` stays stock-permissive.
- Keep `R` in classed records under ADR 0050 and Plan 604's gate; never put `R`, `f` or a class letter in SSU2 address caps. Preserve Plan 612's checked send and Plan 597's shutdown admission.
- Do not absorb Plans 615–617: Plan 615 owns direct exploratory lookups, Plan 616 owns bounded transit delivery/terminal telemetry, and Plan 617 owns the public indexer-page trial. Plan 614 is deterministic capability truthfulness after Plan 613 closure; no live command is added.
