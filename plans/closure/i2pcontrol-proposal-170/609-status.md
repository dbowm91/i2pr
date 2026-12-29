# Plan 609 closure — the ELS2 live-lane guard sees the interleaved replenishment order

**Status: passed (static layout repair; no production behavior, checker, test, or advertisement change).**
Closure token: `passed-els2-live-lane-guard-sees-interleaved-replenishment-order`.

- Plan: `plans/implementation/i2pcontrol-proposal-170/609-the-els2-live-lane-guard-sees-the-interleaved-replenishment-order.md`
- Implementation commit: `238cfc61`
- Registration commit: `b9dd624c`
- Follow-up coverage corrective: Plan 610 passed (`plans/closure/i2pcontrol-proposal-170/610-status.md`), which strengthened five checker rules after the mutation table exposed five pre-existing misses.

## Result

The production call to `destination_replenishment_order` was wrapped across
five lines after commit `54529be1`, while the guard required the exact
one-line anchor. The repair computes the order in a scoped block whose local
names are `inbound_deficit`, `outbound_deficit`, and `submit_limit`,
assigns `let order = { ... destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit) };`,
and iterates `for direction in order {`.

The plan values, argument order, and returned interleaved order are unchanged.
The outer `inbound_deficit`, `outbound_deficit`, and `submit_limit` names
used by the tracing fields and the notice-due branch keep their meaning; the
block-local names shadow only the plan values used for the call. No behavior,
wire, config, task, timer, listener, protocol, or advertisement change was
made.

## Evidence

- Pre-fix guard failure: `FAIL: Plan 381: crates/i2pr-daemon/src/service_product.rs ... must contain 'destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)'`, exit 1.
- `git blame -L 5515,5532 crates/i2pr-daemon/src/service_product.rs` attributed the wrap to `54529be1` (2026-12-08); base `197f59e4` and PR #59 carried the same wrap.
- The implementation diff is `crates/i2pr-daemon/src/service_product.rs` only (7 insertions, 5 deletions); no checker script changed in this plan.
- Anchor after the repair: `crates/i2pr-daemon/src/service_product.rs:5526` contains the exact single-line call.
- `destination_replenishment_tests` passed: `service_product::destination_replenishment_tests::replenishment_interleaves_directions_within_the_bounded_window ... ok` (1 passed).
- `cargo fmt --all --check` exited 0 with the scoped-block shape.
- `bash scripts/check-els2-live-lane-evidence.sh` exited 0: `check-els2-live-lane-evidence: ok (driver + 5 unit rows + runner surface)`.
- `python3 scripts/check-els2-live-lane-evidence.py --self-test` exited 0.
- `bash scripts/check-encrypted-service-consumer-caller.sh` exited 0.
- `git diff --check` exited 0.

## Checker mutation-table caveat

The first mutation-table run after the layout repair exited 1 with
`38 mutation(s) detected, 5 missed, 2 control(s) ok, 0 control(s) broken`.
The five misses were pre-existing checker required-property weaknesses
(bare identifiers surviving in uses, a missing qualified LeaseSet2
protocol-crypto rule, and a cancellation threshold of 3 while seven failure
paths existed), masked before the layout repair because the failing baseline
made every mutation appear detected. Plan 609 did not change either checker.
Plan 610 strengthened the five rules without touching mutation entries,
anchors, controls, or behavior; its closure records
`43 mutation(s) detected, 0 missed, 2 control(s) ok, 0 control(s) broken`.
After Plan 610, the Plan 609 guard and mutation-table checks are both green.

## Invariants held

1. The mutation table and required anchor were not weakened. Plan 609 changed
   no checker script; Plan 610 separately strengthened five rules while
   preserving the anchor, its location, every mutation entry, and both
   negative controls.
2. Scheduler behavior is unchanged: the same deficits and limit produce the
   same interleaved order; submission, admission, retry, and cancellation
   semantics are untouched.
3. The outer diagnostic names keep their existing meaning; block-local names
   shadow only the plan values for the call.
4. `cargo fmt --all --check` exits 0 under the pinned toolchain and the anchor
   remains on one line.
5. No new dependency, config key, socket, task, timer, listener, protocol, or
   advertisement change; `router.version` and `specs/support.toml` are unchanged.
6. No live i2pd lane or live ELS2 claim; Plans 389–393 remain blocked and
   Plan 381/388 statuses are unchanged.

## Handoff

This repairs the static evidence guard only. It does not unblock Plan 389, 390,
391, 392, or 393 and makes no live ELS2 claim. The next ELS2 live lane remains
with the blocked downstream plans; the private key material and live evidence
surface are unchanged.
