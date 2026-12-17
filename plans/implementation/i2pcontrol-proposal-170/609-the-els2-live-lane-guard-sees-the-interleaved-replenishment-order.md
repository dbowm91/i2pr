# Plan 609 — the ELS2 live-lane guard sees the interleaved replenishment order

**Status:** passed — `passed-els2-live-lane-guard-sees-interleaved-replenishment-order`. **Closure:** `plans/closure/i2pcontrol-proposal-170/609-status.md`.
**Subsystem:** i2pcontrol-proposal-170. **Classification:** invariant corrective.
**Registered:** 2026-12-17.
**Depends on:** Plan 381 passed (`plans/closure/i2pcontrol-proposal-170/381-status.md`) — the live ELS2 external driver lane and its evidence checker. Plan 388 (`plans/closure/i2pcontrol-proposal-170/388-status.md`) — the interleaving fix in `destination_replenishment_order` and the bounded regression. Plan 389 (`plans/closure/i2pcontrol-proposal-170/389-status.md`) and Plan 390 (`plans/closure/i2pcontrol-proposal-170/390-status.md`) — the downstream blocked transitions are not dependencies of this static guard repair. Plan 393's closure records the checker's `--mutation-table` green before the call was reformatted.
**Posture:** Static guard and source layout only. No live i2pd lane, socket, protocol, configuration, or advertisement change. No behavior change.

## 1. Objective

`bash scripts/check-els2-live-lane-evidence.sh` (through `scripts/check-els2-live-lane-evidence.py`) exits 0 again with no change to either checker script: `crates/i2pr-daemon/src/service_product.rs` contains the exact single-line anchor `destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)` required by the checker, while `cargo fmt --all --check` stays clean and the Plan 388 interleaving behavior and its tests are unchanged. The checker's `--self-test` and `--mutation-table` stay green, and the existing `destination_replenishment_tests` still pass.

## 2. Why ready

The failure was measured on 2026-12-17 while verifying commit 1087424e:

`FAIL: Plan 381: crates/i2pr-daemon/src/service_product.rs (Plan 388: interleave inbound and outbound submissions so an outbound concurrency window cannot starve the inbound leases needed for LS2) must contain 'destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)'`

`check-els2-live-lane-evidence: 1 failure(s)`

The checker requires the literal at `scripts/check-els2-live-lane-evidence.py:218`. The production call at `crates/i2pr-daemon/src/service_product.rs:5522` was reformatted by commit `54529be1` (2026-12-08, `git blame` lines 5515-5526) into a multi-line call:

```text
for direction in destination_replenishment_order(
    plan.inbound_deficit,
    plan.outbound_deficit,
    plan.submit_limit,
) {
```

The same wrap exists on base `197f59e4` and PR #59, so this is a pre-existing source-layout drift, not a reconciliation regression. The guard was green when Plan 388's closure recorded `scripts/check-els2-live-lane-evidence.py --mutation-table` at 16 detected / 0 missed / 2 controls (2026-10-09), before that reformat. Because `cargo fmt --all --check` currently passes with the multi-line call, a simple single-line `for direction in destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit) {` would be re-wrapped by rustfmt. The verified safe shape is a scoped block that binds the planned values to locals with those exact names and assigns `let order = { ... destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit) };`, then loops `for direction in order {`. A `rustfmt --edition 2024 --check` run on that shape passed. No behavior, ADR, or dependency decision is unresolved.

## 3. Current implementation evidence

- `scripts/check-els2-live-lane-evidence.py:218` requires `destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)`; `:824` swaps the first two arguments for the negative mutation.
- `crates/i2pr-daemon/src/service_product.rs:5522` currently wraps the call with `plan.inbound_deficit`, `plan.outbound_deficit`, `plan.submit_limit`.
- `crates/i2pr-daemon/src/service_product.rs:2213` defines `destination_replenishment_order`; `:2239` holds `destination_replenishment_tests` for capacity 1, exact capacity, unequal deficits, and max+1 requested work.
- `git blame -L 5515,5532 crates/i2pr-daemon/src/service_product.rs` attributes the wrap to `54529be1` (2026-12-08); base `197f59e4` and PR #59 carry the same wrap.
- `bash scripts/check-els2-live-lane-evidence.sh` exits 1 with the single failure above.
- `cargo fmt --all --check` exits 0 with the wrapped call.
- `plans/closure/i2pcontrol-proposal-170/388-status.md` records the pre-reformat checker mutation table (16 detected, 0 missed, 2 controls).

## 4. Invariants

1. **The guard is not weakened.** `scripts/check-els2-live-lane-evidence.sh` and `scripts/check-els2-live-lane-evidence.py` stay byte-identical; the required needle, its location, and the mutation table stay unchanged.
2. **The scheduler behavior is unchanged.** `destination_replenishment_order` returns the same interleaved order for the same deficits and limit; the submission loop uses the same values and order; no request, admission, retry, or cancellation semantics change.
3. **The outer names stay for logs.** The outer `inbound_deficit`, `outbound_deficit`, and `submit_limit` values used by the tracing fields and the `destination_replenishment_notice_due` branch keep their existing meaning; the block-local names shadow only the plan values for the call.
4. **Rustfmt stays clean.** `cargo fmt --all --check` exits 0 under the pinned 1.95.0 toolchain and the call remains on one line.
5. **No new dependency, config key, socket, task, timer, listener, protocol, or advertisement change.** `router.version`, `specs/support.toml`, and published records are unchanged.
6. **No live external lane is claimed.** This is a static evidence-integrity guard repair; it does not rerun or promote the pinned i2pd lane.

## 5. Scope

### 5.1 In scope

- Layout-only change in `crates/i2pr-daemon/src/service_product.rs` around the call so the exact checker anchor is a single line and rustfmt keeps it.
- `cargo fmt --all --check`, focused `destination_replenishment_tests`, checker `--self-test` and `--mutation-table`, the encrypted-service consumer guard, and the closure record.

### 5.2 Out of scope

- Any change to the checker scripts or their needle/mutation table.
- Any change to `destination_replenishment_order`, `destination_replenishment_plan`, submission policy, or scheduling behavior.
- Plans 389–393's blocked product transitions (role registry capacity, inbound owner installation, bridge projection, publication retry rollback, and the following transitions).
- A live i2pd 2.61.0 ELS2 lane or a capability/status promotion.
- Any dependency, configuration, security, or support inventory change.

### 5.3 Explicitly refused

- Weakening the checker by removing the anchor or accepting a wrapped call.
- Deleting a test or changing `destination_replenishment_tests` expectations.
- Changing runtime behavior to make the text match.
- Promoting Plan 381/388/389 or claiming a live ELS2 pass from a static guard.

## 6. Required production changes

No behavior change. One layout change in `crates/i2pr-daemon/src/service_product.rs`: compute the order inside a scoped block whose local names are `inbound_deficit`, `outbound_deficit`, and `submit_limit`:

```ignore
let order = {
    let inbound_deficit = plan.inbound_deficit;
    let outbound_deficit = plan.outbound_deficit;
    let submit_limit = plan.submit_limit;
    destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)
};
for direction in order {
    ...
}
```

The checker needle stays intact on one line and `cargo fmt --all --check` stays clean.

## 7. Work packages

1. **WP1 — confirm the drift.** Reproduce the guard failure, confirm the checker's required needle and mutation table, confirm `git blame` attributes the wrap to `54529be1`, and confirm the line length forces rustfmt's wrap.
2. **WP2 — layout fix.** Introduce the scoped block binding and `let order = { ... };` in `service_product.rs` without changing the call's values or the loop body.
3. **WP3 — verify.** Run `cargo fmt --all --check`, the focused `destination_replenishment_tests`, `bash scripts/check-els2-live-lane-evidence.sh`, `python3 scripts/check-els2-live-lane-evidence.py --self-test`, `python3 scripts/check-els2-live-lane-evidence.py --mutation-table`, `bash scripts/check-encrypted-service-consumer-caller.sh`, and `git diff --check`. Confirm `git grep -nF 'destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)' crates/i2pr-daemon/src/service_product.rs` hits the single line.
4. **WP4 — close.** Write the closure record, update the 609 rows in `plans/registry.md` and `plans/subsystems/i2pcontrol-proposal-170-roadmap.md` from registered to passed, and record all exact outcomes.

## 8. Failure, cancellation, restart and contention semantics

Static source-layout change only. No task, socket, timer, or runtime state. No cancellation or contention path.

## 9. Compatibility and migration

No wire, config, API, protocol, or persistence format change. No migration. The existing regression tests and the guard anchor are the compatibility checks.

## 10. Required tests

- `cargo fmt --all --check` exits 0.
- `cargo test --locked -p i2pr-daemon --lib destination_replenishment_tests -- --test-threads=1` exits 0.
- `bash scripts/check-els2-live-lane-evidence.sh` exits 0.
- `python3 scripts/check-els2-live-lane-evidence.py --self-test` exits 0.
- `python3 scripts/check-els2-live-lane-evidence.py --mutation-table` exits 0 (all mutations detected).
- `bash scripts/check-encrypted-service-consumer-caller.sh` exits 0.
- `git grep -nF 'destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)' crates/i2pr-daemon/src/service_product.rs` finds the anchor on one line.
- `git diff --check` exits 0.

## 11. Verification commands

```text
cargo fmt --all --check
cargo test --locked -p i2pr-daemon --lib destination_replenishment_tests -- --test-threads=1
bash scripts/check-els2-live-lane-evidence.sh
python3 scripts/check-els2-live-lane-evidence.py --self-test
python3 scripts/check-els2-live-lane-evidence.py --mutation-table
bash scripts/check-encrypted-service-consumer-caller.sh
git grep -nF 'destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)' crates/i2pr-daemon/src/service_product.rs
git diff --check
```

## 12. Documentation

Closure record: the 609 status record in `plans/closure/i2pcontrol-proposal-170/` (written at closure). Update the 609 rows in `plans/registry.md` and `plans/subsystems/i2pcontrol-proposal-170-roadmap.md`. No architecture deep-dive change because no behavior changes; `specs/CONFORMANCE.md` and `specs/support.toml` stay unchanged.

## 13. Acceptance criteria

1. `bash scripts/check-els2-live-lane-evidence.sh` exits 0 with no failure and no checker change.
2. The exact needle appears on one line in `service_product.rs`.
3. `cargo fmt --all --check` exits 0.
4. Focused `destination_replenishment_tests` pass.
5. Checker `--self-test` and `--mutation-table` pass; the consumer-path guard passes.
6. No behavior, configuration, capability, or advertisement change is claimed.

## 14. Stop conditions

- The layout cannot be made rustfmt-stable without changing the checker or the need.
- The checker requires a script change or a weakened anchor.
- The focused test or consumer-path guard fails.
- A behavior change or live lane is needed to make the guard pass.
- Any Plan 389–393 blocked state is silently changed.

## 15. Closure evidence required

- The exact guard failure and the `git blame` attribution to `54529be1`.
- The layout diff in `service_product.rs` (no logic change).
- The exact outcomes of `cargo fmt --all --check`, `destination_replenishment_tests`, the guard, `--self-test`, `--mutation-table`, the consumer-path guard, the anchor grep, and `git diff --check`.
- Confirmation the checker scripts are unchanged and Plans 381/388/389/390 statuses are unchanged.
- Roadmap and registry rows updated to `passed` after closure.

## 16. Handoff notes

This plan does not unblock Plan 389, 390, 391, 392, or 393 and makes no live ELS2 claim. Plan 381 stays passed for its scoped i2pd consumer direction; Plan 388's closure remains authoritative for the blocked transition and its recorded mutation-table evidence. The next ELS2 live lane remains with the blocked downstream plans.
