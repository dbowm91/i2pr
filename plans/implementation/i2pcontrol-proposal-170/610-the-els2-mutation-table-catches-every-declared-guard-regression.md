# Plan 610 — the ELS2 mutation table catches every declared guard regression

**Status:** passed — `passed-els2-mutation-table-catches-every-declared-guard-regression`. **Closure:** `plans/closure/i2pcontrol-proposal-170/610-status.md`.
**Subsystem:** i2pcontrol-proposal-170. **Classification:** invariant corrective (guard-checker coverage).
**Registered:** 2026-12-17.
**Depends on:** Plan 609 implementation (the one-line replenishment anchor is restored, so the checker baseline passes and the mutation table can distinguish a real miss from a pre-existing baseline failure). Plan 393's closure records the earlier 22-detected/0-missed mutation-table result. Plan 388's closure records the guard's earlier 16-detected/0-missed result. No production behavior or live-lane dependency.
**Posture:** Checker-coverage strengthening only. No production source, test, manifest, dependency, socket, listener, protocol, configuration, or advertisement change. No live ELS2 claim.

## 1. Objective

`python3 scripts/check-els2-live-lane-evidence.py --mutation-table` exits 0 with every declared mutation detected and both negative controls unflagged after Plan 609 restores the guard baseline. The checker's five insufficient required-property rules are strengthened without deleting or relaxing any mutation, control, required anchor, or runtime check.

## 2. Why ready

While verifying Plan 609 on 2026-12-17, the guard itself passed and its `--self-test` passed, but `--mutation-table` exited 1:

```text
38 mutation(s) detected, 5 missed, 2 control(s) ok, 0 control(s) broken
```

The five misses are real checker coverage gaps, masked until Plan 609 removed the always-failing baseline:

1. **Inbound server SYN observation** — the mutation replaces `pub server_syns_observed_total: u64,` with `pub server_syns_seen_total: u64,`, but the required needle is the bare identifier `server_syns_observed_total`, which still appears in local variables and the snapshot initializer.
2. **Authenticated inbound Garlic attribution** — the mutation replaces `pub service_garlic_authenticated: u64,` with `pub service_garlic_valid: u64,`, but the bare required identifier still appears in delta and assignment uses.
3. **Sender-LeaseSet2 freshness rejection attribution** — the mutation replaces `pub service_sender_ls2_freshness_rejected: u64,` with `pub service_sender_ls2_fresh_rejected: u64,`, but the bare required identifier still appears in delta and assignment uses.
4. **LeaseSet2 protocol-crypto classification** — the mutation changes the match arm from `RouterGarlicRejection::LeaseSet2CryptoProtocol` to `RouterGarlicRejection::LeaseSet2Crypto`, but the checker has no required production property for the qualified match-arm result; the enum declaration's unqualified variant survives.
5. **Publication coordinator-intent cancellation** — the mutation changes the first `.cancel_ls2_publication(request_id)` call to `.retry_ls2_publication(request_id)`, but the checker requires only `>= 3` calls and six of the seven failure-path calls remain.

The healthy baseline was verified with `bash scripts/check-els2-live-lane-evidence.sh` (exit 0), `python3 scripts/check-els2-live-lane-evidence.py --self-test` (exit 0), and Plan 609's rustfmt-stable layout. The guard's mutation entries and controls are left exactly as they are; only the required-property checks become stricter.

## 3. Current implementation evidence

- `scripts/check-els2-live-lane-evidence.py` — `REQUIRED_IN_PRODUCTION` contains bare identifiers for `server_syns_observed_total`, `service_garlic_authenticated`, and `service_sender_ls2_freshness_rejected`, has no `RouterGarlicRejection::LeaseSet2CryptoProtocol` rule, and checks `product.count(".cancel_ls2_publication(request_id)") < 3` (lines around 352, 382, 392, 420, and 607).
- `crates/i2pr-daemon/src/service_tunnels.rs:6029` — `pub server_syns_observed_total: u64,` plus local/assignment uses.
- `crates/i2pr-daemon/src/service_product.rs:1866`, `:1875` — the two attribution field declarations; further uses at `:1938-1940`, `:1965-1967`, `:6181-6184`, `:6246`, plus seven `.cancel_ls2_publication(request_id)` failure-path calls.
- `crates/i2pr-daemon/src/sam/streams.rs:1989` — `RouterGarlicRejection::LeaseSet2CryptoProtocol`; `:411-414` — the unqualified enum variant.
- `scripts/check-els2-live-lane-evidence.py` mutation table — 43 declared mutations and 2 negative controls; the five missed labels above.
- Plan 609 layout commit — `service_product.rs` now contains the exact single-line checker anchor, making the guard baseline green.

## 4. Invariants

1. **The guard is only strengthened.** No mutation label, mutation anchor, control, required needle's location, or guard run is removed or relaxed; no `ignore`, bypass, `|| true`, or skip is added.
2. **Mutation coverage is not made easier.** Each declared mutation is detected because the checker requires the real declaration, qualified match-arm result, or all current failure-path cancels — not because the mutation was removed, reworded, made broader, or replaced.
3. **The rest of the checker stays as it is.** Driver, runner, unit-row, contract, extractor, loopback, unsafe, and encrypted-consumer checks are unchanged and still pass.
4. **Plan 609's anchor stays intact.** The single-line `destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)` and its required property stay unchanged; `cargo fmt --all --check` stays clean.
5. **No production or test semantics change.** Only `scripts/check-els2-live-lane-evidence.py` changes; no Rust, manifest, configuration, support-inventory, wire, or runtime change.
6. **No live ELS2 claim.** The static checker, its self-test, and its mutation table do not promote Plans 381/388/389 or unblock Plans 389–393.

## 5. Scope

### 5.1 In scope

- Tighten the required production property for `server_syns_observed_total` to the `pub server_syns_observed_total: u64,` declaration.
- Tighten the required production properties for `service_garlic_authenticated` and `service_sender_ls2_freshness_rejected` to their `pub ...: u64,` declarations.
- Add a required production property for the qualified `RouterGarlicRejection::LeaseSet2CryptoProtocol` match-arm result.
- Raise the cancellation required-call threshold from 3 to the seven current failure-path calls, so losing any one path fails the guard; keep additions allowed.
- Verify the guard, self-test, mutation table (43 detected, 0 missed, 2 controls), encrypted-service consumer guard, rustfmt, and diff check; write the closure record.

### 5.2 Out of scope

- Any production source, test, dependency, manifest, configuration, or behavior change.
- Deleting, weakening, or rewriting mutation entries or negative controls.
- Changing the replenishment anchor or its required property.
- Promoting any ELS2 capability, support row, or live-lane result.
- A live i2pd run or network test.

### 5.3 Explicitly refused

- Editing mutation entries so a missed mutation becomes easier to detect.
- Removing the cancellation mutation or accepting fewer than all current failure-path cancels.
- Weakening the guard to declare the mutation table green.
- Changing production fields to make bare identifier needles unique.
- Treating a checker-only coverage repair as a live ELS2 claim.

## 6. Required production changes

None. One script changes: `scripts/check-els2-live-lane-evidence.py`.

## 7. Work packages

1. **WP1 — localize.** Confirm the guard and self-test pass on the Plan 609 baseline, reproduce the five misses, and trace each to the five insufficient required-property rules.
2. **WP2 — strengthen.** Edit the five rules in `scripts/check-els2-live-lane-evidence.py`: exact `pub ...: u64,` declarations for the three fields, a qualified `RouterGarlicRejection::LeaseSet2CryptoProtocol` property, and a required cancellation count of 7.
3. **WP3 — verify.** Run the guard, self-test, mutation table, encrypted-service consumer guard, `cargo fmt --all --check`, `git diff --check`, and confirm the Plan 609 anchor still matches on one line.
4. **WP4 — close.** Write the 610 closure record, update the 610 rows in `plans/registry.md` and `plans/subsystems/i2pcontrol-proposal-170-roadmap.md` to passed, and record exact totals.

## 8. Failure, cancellation, restart and contention semantics

Static checker-only change. No task, socket, timer, runtime, or persisted state. A failed or interrupted edit leaves only the checker diff visible in `git status`; no cancellation or contention path exists.

## 9. Compatibility and migration

No wire, config, API, protocol, or persistence change. No migration. The checker still accepts the current tree, the Plan 609 anchor, and all existing negative controls.

## 10. Required tests

- `bash scripts/check-els2-live-lane-evidence.sh` exits 0.
- `python3 scripts/check-els2-live-lane-evidence.py --self-test` exits 0.
- `python3 scripts/check-els2-live-lane-evidence.py --mutation-table` exits 0 with 43 detected, 0 missed, 2 controls ok, 0 controls broken.
- `bash scripts/check-encrypted-service-consumer-caller.sh` exits 0.
- `cargo fmt --all --check` exits 0.
- `git diff --check` exits 0.
- `git grep -nF 'destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)' crates/i2pr-daemon/src/service_product.rs` finds the single-line anchor.

## 11. Verification commands

```text
bash scripts/check-els2-live-lane-evidence.sh
python3 scripts/check-els2-live-lane-evidence.py --self-test
python3 scripts/check-els2-live-lane-evidence.py --mutation-table
bash scripts/check-encrypted-service-consumer-caller.sh
cargo fmt --all --check
git diff --check
git grep -nF 'destination_replenishment_order(inbound_deficit, outbound_deficit, submit_limit)' crates/i2pr-daemon/src/service_product.rs
```

## 12. Documentation

Closure record: the 610 status record in `plans/closure/i2pcontrol-proposal-170/` (written at closure). Update the 610 rows in `plans/registry.md` and `plans/subsystems/i2pcontrol-proposal-170-roadmap.md`. No architecture or support-inventory change; `specs/CONFORMANCE.md` and `specs/support.toml` stay unchanged.

## 13. Acceptance criteria

1. `bash scripts/check-els2-live-lane-evidence.sh` and `--self-test` exit 0.
2. `--mutation-table` exits 0 with every declared mutation detected and both controls unflagged.
3. The checker diff only strengthens the five required-property rules; no mutation or control is weakened.
4. No production source, test, manifest, configuration, capability, or advertisement change is claimed.
5. Plan 609's anchor and format stay intact.
6. Plans 389–393 remain blocked; no live ELS2 pass is claimed.

## 14. Stop conditions

- Strengthening the required properties breaks the guard baseline, self-test, or a negative control.
- The only way to detect a mutation is to weaken, delete, or broaden that mutation.
- A production or test change becomes necessary to satisfy a checker rule.
- Plan 609's anchor would need a broken or multi-line form.
- Any live ELS2 claim or blocked-plan promotion is implied.

## 15. Closure evidence required

- The reproduction of 38 detected / 5 missed / 2 controls and the five traced causes.
- The exact checker diff (required-property strengthening only).
- The exact outcomes of the guard, self-test, mutation table (43/0/2/0), consumer guard, rustfmt, and diff check.
- Confirmation no mutation, control, production source, test, or anchor changed.
- Roadmap and registry rows updated to passed after closure.

## 16. Handoff notes

This repair restores the mutation table's ability to detect all currently declared guard regressions. It does not change the protocol, live lane, Plans 389–393, or any support claim. Plan 609's layout repair remains separate; Plan 610 only strengthens the checker that had been unable to detect five of its own declared mutations.
