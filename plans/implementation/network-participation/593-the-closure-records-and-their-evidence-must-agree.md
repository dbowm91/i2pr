# Plan 593 — the closure records and their evidence must agree

**Status:** passed. Closure: `plans/closure/network-participation/593-status.md`. Corrective successor to Plans 589, 590, and 591; it also corrects one stale sentence in Plan 588's record.
**Subsystem:** network-participation. **Classification:** infrastructure.
**Registered:** 2026-12-12. The 2026-12-12 audit of `197f59e4` found the gaps this plan closes.
**Depends on:** Plan 589 passed, Plan 590 passed, Plan 591 passed. Plan 587 is ready and Plan 592 is ready; this plan does not run either window. No production behavior is a dependency.
**Posture:** Public I2P for one two-process replay only. The replay is Plan 589's shape: one data directory, one `router.identity`, exploration on in an uncommitted overlay, transit and the indexer off. Nothing is advertised.

## 1. Objective

The closed records for 588–591 and the evidence they cite match the tree and the commands that produced them:

1. The 589 integration evidence proves the plan's reload invariant: the second process's cache-load count is at least the first process's count at clean shutdown, and its post-load count is at least its cache-load count.
2. `new_floodfills` is exactly the number of distinct stored floodfill prefixes. The publication target is recorded separately and is not counted.
3. The two-process driver is committed, so the run can be reproduced from the tree.
4. The 590 and 591 unblock audits, 588's sentence about 587, and the "one run" summaries state the facts the closing commit established.

No status token changes. A pass stands only on executed evidence.

## 2. Why ready

`197f59e4` closes 589–591 and marks 587 and 592 ready. The audit of that commit found:

- `plans/closure/network-participation/590-status.md` says "Plan 589 (not passed). Plan 592 stays registered." The same commit closes 589 and marks 592 ready.
- `591-status.md` says "Plan 587 stays blocked on Plan 589." The same commit marks 587 ready.
- `588-status.md` says "Plan 587 stays registered until the operator names a remote destination." Plan 587 was reframed at `e0cbe5ab` (2026-12-09) to the subscriptions Java I2P 2.13.0 ships. The registry says the library hardcodes neither destination, and no operator-named destination is part of the run.
- The 589 evidence carries `post_load_first=185` and `post_load_second=285`, but Plan 589 §4.2 compares the second start's post-load count with the first process's count at shutdown. The file records neither the shutdown count nor the second start's cache-load count. The closure matrix says "greater than the first," which is a weaker comparison than the invariant.
- The same file has 60 `floodfill_prefix` lines and `new_floodfills=59`. The extra `29eb2e52` is the publication target. The closure records that as a low finding, but the checker accepts any `new_floodfills >= 3` with any three prefixes, so the count and the list are not tied together.
- The closure names `run-integration-589.sh`. That file is not tracked and is gone from `/tmp`; only `/tmp/i2pr-integration-589.toml` remains.

The daemon already logs `cache_loaded_count` (`crates/i2pr-daemon/src/bootstrap.rs:819`) and `post_load_cache_count` (`bootstrap.rs:783`). The first process's shutdown count is the missing field. This plan adds it to the existing graceful-shutdown line as an observability field, with no behavior change.

## 3. Current implementation evidence

- The checker is `scripts/check-public-join-integration-evidence.sh`; it requires `tier=ntcp2-integration`, `starts=2`, one 8-character `router_prefix`, `cache_reloaded=1`, `new_floodfills` at least 3, `baseline_excluded=1`, an installed exploratory tunnel, posture bits off, and at least three distinct `floodfill_prefix` lines. It does not compare the count with the list and does not require a shutdown count.
- The evidence file is `docs/operations/public-trial/ntcp2-integration-2026-12-11.txt`. It is the only integration file. It carries `post_load_first=185`, `post_load_second=285`, 59 new floodfills, and 60 prefix lines.
- The first process's count at shutdown is not logged today. The graceful-shutdown path logs `transport_sessions` (`crates/i2pr-daemon/src/lib.rs:4598`) and the final `router shutdown cleanly` line, not a NetDB count.
- `Bootstrap::remote_record_count()` already reads `self.store.stats().record_count` (`bootstrap.rs:981`), and `Bootstrap::snapshot()` exposes the same count. The shutdown path can read one of those; it needs no new accessor.
- The driver was an untracked `run-integration-589.sh`. No lane script under `tests/integration/` reproduces it.

## 4. Invariants

1. **No status promotion or demotion by prose.** 589, 590, and 591 stay `passed`; 588 stays `blocked-no-unsolicited-build`; 587 and 592 stay `ready`. Corrections are forward pointers, not rewrites.
2. **The old evidence is historical.** `docs/operations/public-trial/ntcp2-integration-2026-12-11.txt` is not edited. The new file is the current authority for the reload proof, and the 589 closure points at it from a correction block.
3. **The reload proof is the on-disk cache, not the reseed.** `first_shutdown_records` is the first process's count at clean shutdown. `second_cache_loaded_records` is the second process's cache-load count before reseed. The pass is `second_cache_loaded_records >= first_shutdown_records` and `post_load_second >= second_cache_loaded_records`.
4. **The growth count is exact.** `new_floodfills` equals the number of distinct `floodfill_prefix` lines, and every line comes from the `new floodfill RouterInfo stored after post-load baseline` log line. A `publication_target=` line is separate and is not counted.
5. **The driver is in the tree.** The run is reproducible from a committed script, the committed trial file, and an uncommitted `/tmp` overlay.
6. **The early stops still govern.** Plan 589 §4's `not-integrating`, `exploration-not-growing`, and `exploration-slow` stop the replay. The process is not left up.
7. **Nothing is advertised.** No `caps=f`. `router.version` stays `0.9.62`. The committed trial file is unchanged. Transit and the indexer stay off. No second router is started.
8. **A failed replay does not become a pass.** If the comparison fails, 589's record gets the named gap and this plan closes `retained-`; it does not claim `passed`.

## 5. Scope

### 5.1 In scope

- One log field, `netdb_records_at_shutdown`, on the existing graceful-shutdown path. It reads the count the router already holds and changes no behavior.
- A committed two-process driver plus a synthetic-log self-test.
- A new sanitized integration evidence file.
- Checker requirements and rejection cases for the new fields, the count/list equality, and the publication target.
- Correction blocks in 588–591 and the "one run" wording in the registry and roadmap.
- One replay of the two-process window on the Plan 589 data directory.

### 5.2 Out of scope

- Plan 587's indexer page and Plan 592's transit hour. Both stay ready.
- Re-running 588's 30-minute transit window.
- Any change to the committed trial file, the transport, the NetDB, or the tunnel.
- Rewriting the old evidence file or any status token.
- Counting the publication target or a reseed as exploration growth.

### 5.3 Explicitly refused

- Editing `ntcp2-integration-2026-12-11.txt` in place.
- Comparing the second post-load count with the first post-load count and calling it the shutdown comparator.
- Setting `cache_reloaded=1` without the count comparison.
- Marking 589 `passed` on a failed or missing replay.
- Starting a second router to make the replay show growth.

## 6. Required production changes

One observability field: the graceful-shutdown line carries `netdb_records_at_shutdown` from `Bootstrap::remote_record_count()` (or the snapshot's `record_count`). No new accessor, no new task, no new timer, no wire change, no configuration key, and no dependency.

The rest is evidence tooling and records: the committed driver, the checker, the new evidence file, and the forward correction blocks.

## 7. Work packages

1. **WP1 — the shutdown field.** Add `netdb_records_at_shutdown` to the graceful-shutdown log and record the first process's final count. The run is still one process per start, SIGTERM, clean shutdown.
2. **WP2 — the driver.** Commit a driver under `tests/integration/network-participation/` that runs two processes on one data directory with the trial file plus a `/tmp` overlay. It emits exactly the sanitized key=value fields, selects only `new floodfill RouterInfo stored` lines for prefixes, records the publication target separately, and has a self-test over a synthetic log. No raw log enters the tree.
3. **WP3 — the checker.** Require `first_shutdown_records`, `second_cache_loaded_records`, the two comparisons, and `new_floodfills` equal to the distinct prefix count. Reject a mismatch, a missing comparator, and a publication target in a prefix row. Add one self-test case per rejection.
4. **WP4 — one replay.** Two starts on the Plan 589 data directory, exploration on in the uncommitted overlay. Record the identity prefix, the shutdown count, both cache-load/post-load counts, the growth count, and the stored prefixes. Stop on the 589 §4 conditions.
5. **WP5 — the records.** Append a dated correction block to 588, 589, 590, and 591 pointing at this plan and stating the corrected facts. Do not change a status token. Correct the registry and roadmap "one run" wording to distinguish the passing run from the two stopped windows.
6. **WP6 — closure.** Write `plans/closure/network-participation/593-status.md` with the requirement-to-evidence matrix, the commands and results, the correction log, and the unblock audit. Update the registry and roadmap rows.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** `netdb-not-reloaded` when `second_cache_loaded_records < first_shutdown_records`. `growth-not-attributable` when `new_floodfills` differs from the distinct prefix count. `driver-not-reproducible` when the committed driver cannot emit the field set from a clean `/tmp` overlay. `identity-replaced` when the router prefix differs between starts. The 589 §4 stops keep their names. A failed replay is a blocked close of that kind, not a licence to edit the record.

**Cancellation.** SIGTERM is the normal end of each start. A store after the signal does not count.

**Restart.** Two starts, one data directory, one identity file. The second start is the reload proof.

**Contention.** The driver runs the two starts sequentially. No second router and no parallel window run.

## 9. Compatibility and migration

No wire change. No configuration change. The new log field is additive. The committed trial file is unchanged; the replay uses an uncommitted overlay. The old evidence file remains readable and is not expected to satisfy the tightened checker.

## 10. Required tests

- The checker rejects a missing `first_shutdown_records`, a second cache-load count below the first shutdown count, a `new_floodfills` that differs from the prefix count, and a `publication_target` counted as a prefix.
- The checker accepts the new pass fixture.
- The driver's synthetic-log self-test emits the expected fields and excludes the publication target.
- The shutdown field is populated on a clean shutdown (the existing accessor test plus the live field).

## 11. Verification commands

```text
bash scripts/check-public-join-integration-evidence.sh --self-test
bash scripts/check-public-join-integration-evidence.sh docs/operations/public-trial/ntcp2-integration-2026-12-<dd>.txt
python3 scripts/check-plan-registry-drift.py
python3 scripts/check-doc-paths.py
python3 scripts/check-comment-hygiene.py
python3 scripts/check-global-plan-number-uniqueness.py
```

The live command is the committed driver against the trial file and an uncommitted overlay. The data directory is the one Plan 589 passed.

## 12. Documentation

The trial README states the new fields and that the old file is historical. The tooling inventory gains a row if the driver lands under `scripts/`; a lane under `tests/integration/` follows the existing lane convention. No inventory advertisement.

## 13. Acceptance criteria

`tier=ntcp2-integration`, `starts=2`, one 8-character `router_prefix`, `first_shutdown_records` present, `second_cache_loaded_records >= first_shutdown_records`, `post_load_second >= second_cache_loaded_records`, `new_floodfills` at least 3 and equal to the distinct `floodfill_prefix` count, `baseline_excluded=1`, `exploratory_tunnel=1`, `exploration_default=0`, `floodfill_enabled=0`, `local_caps_f=0`, `published_lan_host=0`, `second_router=0`, `shutdown=1`, and a `publication_target` that is not a prefix row. The driver is tracked. The checker's new self-test passes. The four correction blocks are present and no status token changed.

## 14. Stop conditions

- A production behavior change is needed beyond the one log field.
- The old evidence file is edited in place.
- The replay cannot run and the plan tries to close `passed`.
- A status token is changed without executed evidence.
- A second router is started, `caps=f` is set, or the committed trial file is changed.

## 15. Closure evidence required

`plans/closure/network-participation/593-status.md` names the new evidence path, the commands and their results, the requirement-to-evidence matrix, the four correction blocks, and the unblock audit. It states whether 587 and 592 remain ready and why. If the replay was not run, the record names the missing fact and the plan closes `retained-`.

## 16. Handoff notes

The shutdown owner is `crates/i2pr-daemon/src/lib.rs` (the graceful-shutdown path) over `crates/i2pr-daemon/src/bootstrap.rs`. The checker is `scripts/check-public-join-integration-evidence.sh`. The evidence directory is `docs/operations/public-trial/`. The records are under `plans/closure/network-participation/`. Do not run 587 or 592 in this plan. Do not start a second router.
