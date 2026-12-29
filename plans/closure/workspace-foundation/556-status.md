# Plan 556 closure — the production posture is decided and the snapshot is re-baselined

**Status: closed (decision + documentation corrective; no production capability).**
Closure token:
`passed-production-posture-decided-snapshot-re-baselined-and-registry-drift-guard-landed`

- Plan: `plans/implementation/workspace-foundation/556-the-production-posture-must-be-decided-and-the-snapshot-re-baselined.md`
- Commits: (uncommitted; the parent commits)
- Decision: `docs/adr/0042-production-posture.md` (accepted; ADR 0036–0041 are all taken, so 0042 is the next free number)
- Input: `plans/diagnostics/2026-12-05-production-readiness-gap-review.md`

## What the plan decided

The ADR answers the four questions §7 WP2 poses, and it implements none of the answers.

1. **"Production ready" means a default install is a truthful network participant** — P1 bootstrap
   without hand-seeded records, P2 a publication that reaches a floodfill and is fetchable, P3 a
   role that holds two observation TTLs, P4 a LOCAL OBEP consumer, P5 a settled transport posture,
   P6 release engineering, P7 every claim backed by an existing closure, P8 no default flipped to
   make the gate pass. The claim is **not made**: P1, P2, P4 and P6 are unmet, P3 is half met, P5
   is met by Plan 553's SSU2-only decision, P7 is partially met by this plan, and P8 binds.
2. **Defaults move in a recorded order, each as its own successor plan**: D1 `[ssu2] enabled` plus
   `[reseed] enabled` atomically (with anchors), D2 `[netdb] exploration_enabled`, D3
   `ssu2.peer_test`, D4 role switches and address publication, D5 `[ntcp2] enabled` —
   which does **not** flip because Plan 553 chose the out-of-scope arm — and D6 client listeners,
   which never flip under this posture. Nothing is implemented here.
3. **A non-loopback client surface is a deliberate non-goal, not a debt row.** `sam-roadmap.md:50` is
   reaffirmed; SAM/I2CP/I2PControl/service tunnels/console stay loopback-only and default-off.
   There is no authentication layer on those surfaces, so opening one is a posture change with its
   own threat model — not a bug fix, and not authorized by this ADR.
4. **The advertisement ladder** A0 declared → A1 implemented → A2 qualified locally → A3 advertised.
   A3 requires all six of: a closure naming the exact surface id; that closure in the surface's
   `evidence` list with every path resolving; the ADR 0026 evidence class for the surface kind;
   a wire-visible subset with a typed refusal for the rest; a named and implemented withdrawal
   condition; and no implied default flip. ADR 0027 §9–10 and ADR 0030
   (`0030-loopback-floodfill-...`) remain the specific gates and are not lowered.

## WP1 — claim census

Every claim below asserted a current-state fact that a closure record had superseded. Historical
tokens that accurately label a closed record (for example `plan_281_status = passed-...-type5-deferred`)
are **not** stale and were left alone.

| Stale claim | Where it lived | What governs it today |
| --- | --- | --- |
| "Daemon floodfill role lifecycle and qualification remain unimplemented" | `overview.md` §6 M12 row | `plans/closure/network-participation/547-status.md` (SSU2-only reachability owner, re-dated install) and `550-status.md` (production three-party peer test); the role controller and `evaluate_normal_eligibility` are live at `crates/i2pr-daemon/src/floodfill.rs:1040`. Qualification stays unclaimed because 546/548/549 are open |
| NOTE: "`support.toml` rows `m12_type11_red25519`, `m12_transit_tunnels`, `m12_floodfill_status` still describe Plan 280/281 and are superseded" | `overview.md` §6 M12 row | Removed: the notes are corrected in this plan, so the warning would itself become false |
| NOTE: "`plans/registry.md` still reports Plans 322 and 334 as blocked" | `overview.md` §6 Proposal 170 row | The registry prose says both passed (`plans/closure/i2pcontrol-proposal-170/322-status.md`, `334-status.md`); no registry table row still says blocked. Note removed |
| "ADR 0026 / ADR 0030 define linkability domains and router unlinkability" | `overview.md` §6 anonymity row | ADR 0026 is the interoperability-progression decision. Linkability is ADR 0029 plus `0030-destination-linkability-domains-service-lifecycle-and-i2pd-streaming.md`; both are now cited by full filename |
| "Plan 553's decision (registered, no closure record): interoperate, or record SSU2-only" | `overview.md` §6 NTCP2 row | `plans/closure/ntcp2-transport/553-status.md` — `decided-ssu2-only-production-posture` (parallel Plan 553; uncommitted when this record was written) |
| "the LOCAL OBEP consumer does not exist" with no owner | `overview.md` §6 M11 row | Still true, now owned by registered Plan 554 (`plans/implementation/transit-tunnels/554-...`); cited |
| "Authority reconciled through the passed Plan 283 corrective (2026-10-02) … Plan 278 ready" | `specs/support.toml` header | Plan 278 stopped (`plans/closure/floodfill/278-status.md`); 283 passed but is not current authority. Header now points at the per-surface records and ADR 0042 |
| "Daemon role lifecycle, qualification, and all floodfill advertisement remain unimplemented/unclaimed" | `m11_transit_tunnels` | 547/550 closed the lifecycle half; qualification and advertisement remain absent. Text rewritten |
| "Plans277-282 stopped … Plan283 passed; Plan278 stopped; Plans302-303 passed … Plans 279 and 306 stopped …" as the endpoint | `m12_floodfill_status` | Stopped tokens retained as history but marked superseded forward: 283 passed, 285 retained, 302/303 passed, 306 stopped at the bandwidth-tier boundary with ADR 0030's controlled-`R` decision; 546/548/549 registered |
| "the outstanding gap is live cross-router ELS2 evidence, owned by Plan 374/375 and converged by Plan 377" | `m12_type11_red25519` | All three closures are blocked (`374-status.md`, `375-status.md`, `377-status.md`); their tokens are now named, so the gap reads as open rather than pending |
| Same sentence in the LeaseSet2 family surface | `common.leaseset2-family` notes | Same three blocked closures; corrected |
| "Type 5 remains deferred. … no replication transport, persistence, daemon role lifecycle …" | `netdb.floodfill-store-and-lookup-services` notes | Type 5 is implemented and served (`plans/closure/i2pcontrol-proposal-170/332-status.md`, `350-status.md`); the role lifecycle exists (`547-status.md`, `550-status.md`). Corrected |

## Requirement-to-evidence matrix

### §4 invariants

| Invariant | Where it is enforced |
| --- | --- |
| 1. No advertisement is added | `specs/support.toml` before and after: 142 `[[surface]]` blocks, 133 explicit `advertised = false`, 9 unmarked, **0** `advertised = true`; `grep -c` counts unchanged (137 false-line matches / 0 true). No surface added or removed. The guard's rule 3 is the mechanical form of the invariant |
| 2. No production default changes | No `crates/*/src/` file was touched; the plan's file list below contains no Rust source. The ADR's D1–D6 are recorded as unregistered successors |
| 3. Closed records are not rewritten | `git status` shows no modification under `plans/closure/` other than this new record and Plan 553's (parallel owner) |
| 4. The decision is an ADR | `docs/adr/0042-production-posture.md`; no existing ADR file modified (`git status`) |
| 5. The snapshot claims only what a closure supports | §6 rewritten with a `Closure authority` column: 12 rows, 62 closure citations, **0 missing** (verified by script) |

### §13 acceptance criteria

| Criterion | Evidence |
| --- | --- |
| 1. ADR exists, accepted, answers (a)–(d) | `docs/adr/0042-production-posture.md`: §1 P1–P8, §2 D1–D6, §3 non-goal, §4 A0–A3 with six conditions |
| 2. Every §6 row cites an existing closure | 12/12 rows carry closure citations; 62 distinct paths, all present on disk |
| 3. No `support.toml` note cites a superseded token; booleans unchanged | Six note/status blocks corrected (WP1); counts identical before/after; `scripts/check-m12-floodfill-boundaries.sh` green, which pins `m12_caps_f_advertised = false` and `common.leaseset2-family advertised = false` |
| 4. Drift guard in the floor and negative-tested | `scripts/check-plan-registry-drift.py` with `--self-test` (7 synthetic cases: clean, registered-with-closure, active-with-closure, closed-with-missing-closure, advertised-without-evidence, advertised-with-evidence, evidence-missing) and `tests/planning/test_plan_registry_drift.py` (13 tests). Floor/CI lines are the parent's edit |
| 5. Plan 549's row is consistent with reality | Not closure-written and not row-corrected — see WP4 below; the guard now makes the inconsistency loud in either direction |

## WP4 — the Plan 549 drift

State found: `plans/registry.md` row 549 says `registered`; the
`plans/subsystems/network-participation-roadmap.md` §7 row says `registered`; and
`plans/closure/network-participation/549-status.md` **does not exist**. The plan's own
mechanism (a bounded re-validation of the validated path) is registered, and the diagnostic
recorded that the sustained-role criterion is not met. Neither the closure record nor the registry
row is this plan's to write: 549 is its own plan and the registry is the parent's edit.

Rules 3 and 4 cover the claim set: an advertised surface must cite a closure that exists, and
any surface whose evidence path does not resolve is a failure.

What the guard now enforces: `registered`/`active` **and** a matching
`plans/closure/<subsystem>/<NNN>-status.md` is a failure (rule 1); a `closed` row whose own
closure path does not exist is a failure (rule 2). Both directions are negative-tested.

## Focused verification

| Command | Result |
| --- | --- |
| `python3 scripts/check-plan-registry-drift.py` (before this record was written) | **exit 1**, one violation: `rule 1: plan 553` — the registry row says `registered` while `plans/closure/ntcp2-transport/553-status.md` exists (parallel Plan 553; the parent owns the row) |
| same command, after this record | exit 1, two violations: 553 (as above) and 556 (this row still `registered` until the parent moves it) |
| `python3 scripts/check-plan-registry-drift.py --self-test` | `self-test ok`, exit 0 |
| `python3 tests/planning/test_plan_registry_drift.py -v` | 13 tests, **OK**, exit 0 |
| `python3 -m unittest discover -s tests/planning -p 'test_*.py'` | 64 tests, **2 failures**, both in `test_tooling_inventory`: rules 2 and 3 (see Findings). The 13 new tests pass inside discovery |
| `python3 scripts/check-tooling-inventory.py` | **exit 1**: `tooling.md` publishes **65** `check-*` files on disk while there are **67** at the top level of `scripts/` (**70** including `scripts/interop/`); rule 3 names `scripts/check-packaging-boundary.py` (Plan 555's, pre-existing here) and `scripts/check-plan-registry-drift.py` as having no inventory row. Both are the parent's edits |
| `python3 scripts/check-global-plan-number-uniqueness.py` | `Global plan-number ownership check passed.`, exit 0 |
| `python3 scripts/check-adr-number-uniqueness.py` | `ADR-number ownership check passed.`, exit 0 |
| `bash scripts/check-m12-floodfill-boundaries.sh` | exit 0, `M12 floodfill boundaries passed` (the `advertised = false` pins survive the note rewrite) |
| `python3 -c 'tomllib.load(...)'` on `specs/support.toml` | parses; 142 surfaces / 0 advertised / 133 not advertised / 9 unmarked, identical to before |

Not run: the Rust floor. This plan changes no Rust source, no manifest and no workflow, so
`cargo fmt/check/test/clippy/doc` cannot be affected; the parent runs the full floor on the
integrated commit.

## Files

| File | Purpose |
| --- | --- |
| `docs/adr/0042-production-posture.md` | new; the four decisions |
| `docs/architecture/overview.md` | §6 table re-baselined with a closure column; stale NOTEs removed; non-goal added to the deferred list |
| `specs/support.toml` | six note/status blocks corrected; no boolean and no surface changed |
| `scripts/check-plan-registry-drift.py` | new guard: rules 1–3 with `--self-test` |
| `tests/planning/test_plan_registry_drift.py` | new; 12 unittest cases, synthetic trees only |
| `plans/closure/workspace-foundation/556-status.md` | this record |

## Findings

1. **The "137 surfaces" premise is a grep artefact.** `grep -c 'advertised = false'` returns 137,
   but the file structurally holds **142** `[[surface]]` blocks, **133** explicit
   `advertised = false`, **9** surfaces with no `advertised` key, and **0** with
   `advertised = true`. Three of the 137 matches are the literal string inside other prose, and one
   is `m12_caps_f_advertised = false`. All four figures are byte-identical before and after this plan.
   ADR 0042 states the structural figures rather than the grep count.
2. **A pre-existing inventory drift, plus this plan's row.** `check-tooling-inventory.py` fails
   because `tooling.md` is two rows and two files stale, and because
   `scripts/check-packaging-boundary.py` (Plan 555's parallel work) and this plan's new guard
   have no inventory row. Both fixes are outside this plan's file ownership; the parent owns them.
3. **Real registry drift found by rule 1 on its first run.** Plan 553's row says `registered` while
   `plans/closure/ntcp2-transport/553-status.md` exists (`decided-ssu2-only-production-posture`).
   That is the parent's parallel plan; the row is not corrected here. The guard reporting it on day one is
   the intended behaviour, not a false positive.
4. **Rule 2 is clean on the tree.** 377 plan rows parsed (241 closed, 72 blocked, 30 stopped, 20 retained,
   7 open, 7 superseded); no closed row names a missing closure of its own number.
5. **Every support evidence path resolves.** Rule 4 walks all 1 205 `evidence` entries in
   `specs/support.toml`: every one exists. The single entry that a naive existence test would flag is
   `crates/i2pr-storage/src/lib.rs (cache_seam)`, which carries an annotation; the rule strips a
   trailing parenthesised annotation before resolving, and it will catch the first genuinely missing
   path.
6. **The §6 advisory notes had rotted in both directions.** One warned that `support.toml` was stale
   (true, and now fixed, so the warning was removed); another warned the registry reported 322/334 blocked
   (false — the registry prose says passed). Both were prose about prose, which is exactly the drift
   ADR 0042 P7 forbids.

## Unblock audit

No plan was unblocked. Plan 553's closure makes ADR 0042 P5 met but unblocks nothing; Plans 546, 548,
549, 554 and 555 remain `registered` with no closure records, and the parent owns the registry and
roadmap rows. Plan 548 and Plan 549 are still the owners of publication and durability respectively.

## What is still not claimed

The router is **not** production-ready. No default changed; no `advertised` flag changed; no surface was
added; no public-network, anonymity, privacy, stock-peer or hostile-load claim is made. Plan 549 still has
no closure record. Plans 546, 548, 554 and 555 are still open. The guard is not yet in the routine floor or
`ci.yml` — the parent adds those lines, and until then the guard is a script that must be run by hand.
