# Plan 618 — correct the integration gate and fresh peer-test precedence

**Status:** passed. Closure: `plans/closure/network-participation/618-status.md`. **Predecessor:** Plan 613 (stock-compatible three-party peer test), closed blocked at `blocked-integration-not-established`; closure `plans/closure/network-participation/613-status.md` is authoritative and is not rewritten. **Successor to Plan 613:** this corrective plan; its passed closure satisfies Plan 614's corrective prerequisite for truthful `B` publication.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-20.
**Depends on:** ADR 0053 (accepted with this plan) for the reachability precedence fix. Plan 589's integration invariants, Plan 591's dropped-tunnel retry, Plan 597's shutdown admission, Plan 604's classed install and ADR 0050's public `R` gate remain in force. Plan 612's checked out-of-session send and Plan 615's direct exploratory lookup remain in force. Plan 613's closure is historical and is not edited.
**Posture:** Public I2P. One process at a time on the unchanged public-trial data directory and identity `2ec1012d`, with the unchanged committed `docs/operations/public-trial/i2pr.toml`. No second router, reference router, hosted fixture, new Task/timer/socket/dependency/configuration key, or advertisement. Evidence is sanitized to counts, typed outcomes, booleans, timestamps and 8-character prefixes; no full hash, URL, host body, seed, address or key is committed. Run artifacts stay outside git.

## 1. Objective

Correct the two source-level defects exposed by Plan 613's live gate and obtain a passing public-network integration gate with a fresh stock-confirmed peer test and the ADR 0050 `R` transition:

1. **The six-fact gate reads the last post-load baseline, not the pre-reseed one.** `run-transit-window.sh` and its checker must use the baseline captured after the cache reload and the single bounded reseed reload, so a two-pass bootstrap is measured from its post-reseed `post_load_cache_count` and post-reseed event window. The cache floor of 500, three exploratory tunnel installs, sixty exploratory lookups, first post-baseline routing-table tick floor of 40 with growth of at least five, and 1800-second budget stay unchanged. The gate must be run on a store that actually holds at least 500 reloaded records; lowering the cache floor is not part of this plan.
2. **The remote-peer NTCP2 fact counts authenticated remote links in either direction.** The old sixth fact counted only inbound link promotions. Public remote peers authenticated 108 outbound NTCP2 links in Plan 613 and 37 in Plan 617 while selecting zero inbound dials; requiring inbound dial demand before the router can earn `R` is circular under ADR 0050, which expects `R` before stock peers create a profile. Replace the sixth fact with at least five authenticated remote NTCP2 link promotions in either direction (field `gate_ntcp2_links`), while preserving the transit window's separate requirement for an actual post-gate inbound unsolicited build/forward. This does not count loopback qualification links: the live trial's NTCP2 links are the public dial/auth loop's authenticated promotions against the reseeded public peer set, and the evidence checker still requires `peer_scope=public`.
3. **A fresh stock-compatible peer-test confirmation supersedes an older contradiction.** Implement ADR 0053 in `crates/i2pr-transport/src/reachability.rs`, with deterministic tests covering older confirmation superseding an older mismatch, older firewalled verdict and older relay signal; newer contradiction winning; same-timestamp contradiction winning conservatively; neutral outcomes not moving the cutoff; and all existing corroboration/contradiction/expiry tests.
4. **Gate driver and checker agree, and Plan 618's public gate acceptance is explicit.** Update `tests/integration/network-participation/run-transit-window.sh`, `scripts/check-public-join-transit-ntcp2-evidence.sh`, their self-tests, and the public-trial documentation. Add an explicit gate-only driver/checker shape if needed so Plan 618 can stop cleanly after a held gate and the peer-test/`R` observation without claiming a transit-forward pass; Plan 595's separate transit window remains reproducible under its own mode. Run one bounded public gate on identity `2ec1012d` and the unchanged committed trial file, using only an uncommitted overlay outside git. Pass only with all six facts, a stock `direct_reachability_confirmed` outcome, `confirmed_external_installed`, a classed install with `reachable=true` (the ADR 0050 `R` transition), clean shutdown, unchanged identity, and ports free. Otherwise close blocked naming the first missing fact and its source-attributed owner.

## 2. Why ready

Plan 613's closure records the exact live evidence and the code paths that produced it:

1. **Baseline defect.** `plans/closure/network-participation/613-status.md` records two bootstrap baselines (`post_load_cache_count=0` before the bounded reseed and `post_load_cache_count=77` after the reseed reload at 18:06:38Z), while `store_gate_state` in `run-transit-window.sh` locks the first baseline with `if (!seen && ... baseline_message)`. The docs and Plan 595's wording already say the baseline is after the cache reload and reseed; the driver must match.
2. **Circular sixth fact.** The same closure records 108 authenticated outbound NTCP2 link promotions and zero inbound promotions. Plans 595/602/603/604/611/612/613 collectively show inbound promotions are not under this router's control, while the authenticated remote outbound links prove real public NTCP2 interoperability. ADR 0050's `R` gate is reachability-based and does not require an inbound build first; Plan 614's truthful `B` publication is also gated on this plan. Counting authenticated promotions in either direction removes the circular prerequisite without weakening the count threshold or the remote-peer proof.
3. **Reachability defect.** Plan 613's log shows `address_mismatch` at 18:07:45Z, then `direct_reachability_confirmed` and `confirmed_external_installed` at 18:27:42Z, followed by a reachability recomputation still `Unreachable` with supporting classes `local-configured-bind,validated-path,peer-test-result` (three classes including class 3). `reachability.rs::recompute` checks `contradicting_classes()` over all retained signals before supporting classes and has no observation-time supersession. ADR 0053 supplies the forward rule and test matrix.
4. **Warm-store path to the unchanged cache floor.** The public-trial data directory is at 453 records after Plan 617 and can be grown by the existing public exploration path with an uncommitted overlay until the next process reloads at least 500 records under the existing 24-hour freshness rule. The gate therefore keeps `STORE_MIN_CACHE=500`; a warming process outside the counted gate is not evidence and is stopped cleanly. The next gate process then logs its single post-load baseline at 500 or above, with exploration growth and routing-table growth measured after it.
5. **No new production machinery.** The only production change is the reachability precedence rule in the runtime-neutral transport tracker. The gate driver/checker/docs changes are executable verification and operator tooling. No wire, protocol version, capability, advertisement, socket, task, timer, dependency, configuration key or `unsafe` code changes.

## 3. Current implementation evidence

- `tests/integration/network-participation/run-transit-window.sh`: constants at :85-89 (`STORE_MIN_CACHE=500`, `STORE_MIN_TUNNELS=3`, `STORE_MIN_LOOKUPS=60`, `STORE_MIN_INBOUND=5`, `STORE_TABLE_FLOOR=40`, `STORE_TABLE_GROWTH=5`); `store_gate_state` at :411-535 locks the first baseline and matches only inbound NTCP2 promotions; `print_store_gate` emits `gate_inbound`; self-tests at :1275-1412 pin the old fixture.
- `scripts/check-public-join-transit-ntcp2-evidence.sh`: `check_store_gate` at :73-106 requires `gate_inbound` at least 5 and the same unchanged cache/table/budget floors; self-tests at :395-496.
- `crates/i2pr-transport/src/reachability.rs`: `contradicting_classes` at :721-733 and `recompute` at :735-777; tests at :806-1340.
- `docs/operations/public-trial/README.md`: six-fact description at :98-139 and warm-store note.
- `docs/architecture/tooling.md:200`: checker inventory row still names `gate_inbound`.
- `plans/closure/network-participation/613-status.md`: authoritative blocked record of the live run; not edited.

## 4. Invariants

1. **Identity and posture.** Same `router.identity` prefix `2ec1012d`, file mtime unchanged; one process; no second router; committed trial file unchanged; both `publish_bound_address` false; `ssu2.advertise` false; floodfill off; SAM/I2CP/console/service tunnels off; `caps=f` absent; `router.version` stays `0.9.62`; zero `specs/support.toml` advertised entries.
2. **Gate floors and budget.** Cache at least 500; exploratory tunnel installs at least 3; exploratory DatabaseLookups at least 60; routing table first post-baseline tick at least 40 and maximum at least first+5; six facts inside 1800 seconds; identity loaded before baseline and file stable; ten lookup-free minutes is `exploration-idle`. Authentication remote NTCP2 link promotions (inbound or outbound) at least 5. No threshold is lowered and no budget is extended.
3. **Baseline correctness.** The measured baseline is the last `netdb baseline captured after cache reload and reseed` line before the single `bootstrap pipeline completed` line, with counts/times after that baseline; earlier pre-reseed lines cannot be counted as gate progress. Self-tests include a two-pass bootstrap fixture proving the later baseline is used.
4. **Reachability conservatism.** ADR 0053 rules: only `PeerTestResult::Confirmed` sets the latest-family cutoff; strictly older contradictions are inactive; equal/newer contradictions remain active; active firewalled verdicts select `Firewalled`; corroboration floor two, `Reachable` requires >2 classes (three) including class 3; observation TTL unchanged; no other family supersedes.
5. **Evidence integrity.** The live pass requires all six facts, a stock `direct_reachability_confirmed` outcome, `confirmed_external_installed`, a classed install with `reachable=true`, clean shutdown, unchanged identity and free ports. The gate-only summary does not claim a transit build or forwarded cell; the transit window's own separate acceptance remains unchanged. Evidence contains no URL, full hash, host body, seed, address or key.
6. **Scope discipline.** No changes to Plan 589's integration-growth invariants, Plan 591 retry, Plan 597 shutdown admission, ADR 0050 `R` gate, the protocol codecs, the peer-test result table, or historical closures. No new production task/timer/socket/dependency/config key/unsafe.

## 5. Scope

### 5.1 In scope

- `crates/i2pr-transport/src/reachability.rs` precedence per ADR 0053 plus tests.
- `tests/integration/network-participation/run-transit-window.sh` last-baseline parsing, either-direction authenticated NTCP2 link fact, renamed field, gate-only summary support if added, and self-tests.
- `scripts/check-public-join-transit-ntcp2-evidence.sh` field/threshold alignment and self-tests.
- Public-trial/tooling/transport docs and plan/registry/roadmap updates; new ADR 0053.
- One bounded public gate run on unchanged trial config/identity, sanitized evidence and closure record.

### 5.2 Out of scope

- Plan 614's `B` capability publication (unblocked only after this plan passes).
- Plan 617/619 trial-destination build path and indexer fetch.
- Transit admission/forwarding changes (Plan 597/616), protocol wire changes, peer-test codec/order/result-table changes, new dependencies or configuration keys.

### 5.3 Explicitly refused

- Lowering the cache/table/tunnel/lookup/link thresholds, extending the 1800-second budget, or counting loopback fixtures as public links.
- Presenting a blocked transit driver exit as a Plan 618 pass or claiming a forwarded cell that did not occur.
- Editing historical closures or rewriting Plan 613's record.
- Reusing the first pre-reseed baseline or counting resettled pre-baseline events.

## 6. Required production changes

Only the runtime-neutral `ReachabilityTracker` precedence change in `crates/i2pr-transport/src/reachability.rs`. Driver/checker/docs are verification/operator changes. No wire, cap, advertisement, task, socket, dependency, config key, or `unsafe` change.

## 7. Work packages

1. **WP1 — ADR 0053 and reachability tests/fix.** Accept ADR 0053; implement latest-family confirmation-time supersession; add focused tests; run `cargo test --locked -p i2pr-transport --lib reachability` and runtime peer-test/reachability tests.
2. **WP2 — gate driver correction.** Parse the last post-load baseline before bootstrap completion; rename/count either-direction authenticated remote NTCP2 link promotions with `gate_ntcp2_links`; preserve all other thresholds; update self-tests including two-pass baseline and outbound links; add a clean gate-only mode if needed for this plan's acceptance while preserving default/transit behavior.
3. **WP3 — evidence checker correction.** Update `check-store-gate` field/threshold naming and self-tests (cache 500, tunnels 3, lookups 60, ntcp2_links 5, table first 40/max+5, seconds<=1800; reject each). If a gate-only evidence shape is added, its self-tests must reject missing/false gate or peer-test/reachable facts.
4. **WP4 — documentation.** Update `docs/operations/public-trial/README.md`, `docs/architecture/tooling.md`, and relevant transport/daemon architecture notes to match the corrected baseline/fact and ADR 0053.
5. **WP5 — warm public store and one bounded public gate run.** Warm the unchanged public-trial store until the next process reloads at least 500 records, stop cleanly, verify identity mtime/prefix and ports; then run the bounded gate window on the unchanged committed trial config with uncommitted overlay outside git. Capture sanitized evidence; pass only with the six facts, stock-confirmed peer test, `confirmed_external_installed`, classed `reachable=true` install and clean shutdown. Close passed or record the first missing fact and source owner.
6. **WP6 — verification and closure.** Run focused tests, driver/checker self-tests, routine floor as applicable; update plan/closure/registry/roadmap; run unblock audit for Plan 614; make focused commits.

## 8. Failure, cancellation, restart and contention semantics

- One router process at a time on the public-trial data directory; ports TCP/UDP 17654 must be free before each start and after shutdown. A port-busy or second-process condition is a stop, not a reason to alter the trial config.
- Gate failure at 1800 seconds is `integration-not-established` and a blocked close naming the first missing fact. An idle exploration at 600 seconds stops as `exploration-idle`. A replaced identity is a stop. A failed/warming process is ended with SIGTERM, drained up to the existing allowance, and its records never count as the gate run.
- If public evidence cannot satisfy the unchanged floors or peer-test/R transition after this bounded run, close blocked rather than moving thresholds or replaying unchanged inputs.
- Cancellation/shutdown remains Plan 597's rule; the driver's drain deadline is preserved.

## 9. Compatibility and migration

No wire or config compatibility change. Existing transit evidence files (if any) with the old field are not rewritten; this plan's checker update is forward and self-tested. The committed trial config stays byte-identical.

## 10. Required tests

- `cargo test --locked -p i2pr-transport --lib reachability` — new ADR 0053 precedence tests plus existing floors/expiry tests.
- Focused runtime/daemon peer-test/reachability tests: `cargo test --locked -p i2pr-runtime --lib peer_test`, `cargo test --locked -p i2pr-daemon --lib reachability_peer_test_join`, `cargo test --locked -p i2pr-daemon --lib ssu2_three_party_peer_test`, `cargo test --locked -p i2pr-daemon --lib ssu2_peer_test_verdict` (exact names as present).
- `bash tests/integration/network-participation/run-transit-window.sh --self-test`
- `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test`
- `bash scripts/check-config-secret-hygiene.sh`, `python3 scripts/check-doc-paths.py`, `python3 scripts/check-plan-registry-drift.py`, uniqueness/comment checks.
- Routine floor commands per `AGENTS.md` for the touched crates/workspace before handoff.

## 11. Verification commands

```text
cargo test --locked -p i2pr-transport --lib reachability
cargo test --locked -p i2pr-runtime --lib peer_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib reachability_peer_test_join -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib ssu2_three_party_peer_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib ssu2_peer_test_verdict -- --test-threads=1
bash tests/integration/network-participation/run-transit-window.sh --self-test
bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test
```

The live run is the public-trial binary built from this tree, an uncommitted overlay under the public-trial data directory, and the gate driver on the unchanged committed trial file. The warming run uses exploration only and is not evidence.

## 12. Documentation

Update public-trial README six-fact description/baseline/warm-store instructions; tooling inventory checker row; transport architecture reachability precedence text; registry/roadmap rows and closure record. No inventory advertisement.

## 13. Acceptance criteria

WP1-4 tests and self-tests pass. Public gate evidence records `tier=ntcp2-integration`, `integration_gate_kind=store-independent`, `gate_facts=6`, `gate_identity=stable`, `gate_cache>=500`, `gate_tunnels>=3`, `gate_lookups>=60`, `gate_ntcp2_links>=5`, `gate_table_first>=40`, `gate_table_max>=gate_table_first+5`, `gate_seconds<=1800`, stock `direct_reachability_confirmed`, `confirmed_external_installed`, classed install `reachable=true` (fresh `R`), `peer_scope=public`, `shutdown=1`, unchanged identity `2ec1012d`, and `local_caps_f=0`; no loopback evidence is substituted. If any fact is missing, close blocked naming the first missing fact and source-attributed owner.

## 14. Stop conditions

- Lowering a threshold, extending the budget, using an unchanged replay, counting loopback links as public, editing a historical closure, publishing `caps=f`, changing `router.version`, advertising support, replacing the identity, running a second router, or leaving the process orphaned.

## 15. Closure evidence required

Closure record under `plans/closure/network-participation/618-status.md` with requirement-to-evidence matrix, exact commands/results, sanitized public log counts/fields (no raw log or full hash), identity mtime/prefix, clean shutdown and port release, candidate diff/causal delta, risks/limitations, registry/roadmap updates, and Plan 614 unblock audit.

## 16. Handoff notes

Reachability owner: `crates/i2pr-transport/src/reachability.rs`; runtime peer-test mapping: `crates/i2pr-runtime/src/ssu2_runtime.rs`; public R mint/install: `crates/i2pr-daemon/src/router_info_publication_task.rs` and `router_i2np.rs`; gate owner: `tests/integration/network-participation/run-transit-window.sh`; checker: `scripts/check-public-join-transit-ntcp2-evidence.sh`. Plan 614 remains blocked until this closure passes; Plan 619 is independent.
