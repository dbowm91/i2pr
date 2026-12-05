# 556 — the production posture must be decided and the snapshot re-baselined

**Status: closed** (2026-12-05; decision + documentation corrective, no production change).
**Subsystem:** workspace-foundation (project-level). Closure:
`plans/closure/workspace-foundation/556-status.md`
(`passed-production-posture-decided-snapshot-re-baselined-and-registry-drift-guard-landed`).
**Classification:** decision + documentation corrective.

Long-term references: `GUARDRAILS.md`, `specs/CONFORMANCE.md`, `specs/support.toml`,
`docs/architecture/overview.md`, `plans/README.md`. Related ADRs: a new ADR is the primary
deliverable; existing ADRs 0026/0030 are cited, never rewritten.

Depends on: `plans/diagnostics/2026-12-05-production-readiness-gap-review.md` as input.
Successor implementation plans 551–555 are registered beside it; this plan decides the
posture they implement against.

## 1. Objective

An **ADR** decides what "production ready" means for this router — which defaults change,
whether a non-loopback client surface is in scope, and what evidence flips an advertisement
— and the **capability snapshot is re-baselined** so it states the tree's current debt
instead of superseded tokens.

## 2. Why ready

Nothing here needs a code decision first: the defaults are known, the non-goals are written
down, and the drift is enumerated. The decision is the blocker, and it is the kind of
decision this repository records in an ADR rather than in prose.

## 3. Current implementation evidence

- Every listener and both transports default to `false`: `ssu2` (`config.rs:1425`),
  `ntcp2` (`:1086`), `reseed` (`:1195`), `exploration` (`:1174`), `console` (`:1223`),
  `sam` (`:1278`), `i2cp` (`:1328`), `i2pcontrol` (`:1386`), `service_tunnels` (`:1554`).
- SAM's own roadmap states the boundary: "No non-loopback SAM exposure; ordinary SAM stays
  disabled by default" (`plans/subsystems/sam-roadmap.md:50`).
- The capability snapshot warns in-line that its M12 floodfill and `support.toml` rows
  "still describe the Plan 280/281 stopped/deferred state" and are superseded
  (`docs/architecture/overview.md` §6), and it still calls the floodfill role lifecycle
  unimplemented although Plans 546–550 changed that.
- Registry at the review commit: 59 closed, 3 registered (546, 548, 549), 16 blocked;
  137 support surfaces, 0 `advertised = true`.
- Plan 549 is `registered` with **no closure record**, although its mechanism measured as
  working and its sustained-role criterion as not met
  (`plans/diagnostics/2026-11-14-path-to-live-network.md`, C3).

## 4. Invariants that must not regress

1. **No advertisement is added by this plan.** The advertised count stays zero; a flip needs
   its own evidence and its own plan.
2. **No production default changes here.** A decision to change one produces a successor
   plan; this plan only records the decision.
3. **Closed records are not rewritten.** Corrections are forward-attributed.
4. **The decision is an ADR**, not a prose preference; superseded ADRs are superseded, never
   edited.
5. **The snapshot may only claim what a closure record supports.**

## 5. Scope

**In:** the ADR (posture definition, default policy, remote-client-surface decision,
advertisement ladder, successor-plan map); re-baselining `docs/architecture/overview.md` §6
and the `specs/support.toml` notes that cite superseded tokens; resolving the Plan 549
registry drift; a guard against registered-with-closure drift.

**Out:** implementing any default flip; changing an `advertised` flag; public-network
claims; rewriting any closure record; stock-peer qualification.

## 6. Required production changes

| Change | Owner | Note |
| --- | --- | --- |
| ADR: production posture | `docs/adr/` | New file; no existing ADR edited |
| §6 capability snapshot re-baselined | architecture docs | Every row cites a current closure |
| `support.toml` superseded notes corrected | specs | Metadata booleans unchanged |
| Registry/roadmap drift for 549 | plans | Closure record owed, or row corrected |
| Drift guard | scripts + floor | Registered row + closure file ⇒ fail |

## 7. Work packages (ordered)

1. **WP1 — claim census.** Enumerate every §6 row and every support surface whose note cites
   a superseded or stopped token; map each to the closure that currently governs it.
2. **WP2 — ADR.** Decide: (a) what "production ready" means for this router, (b) which
   defaults change and in what order, (c) whether a non-loopback client surface is in scope
   (the SAM roadmap currently says no; changing that is a posture change, not a bug fix),
   (d) the advertisement ladder — the evidence required to flip any `advertised` flag.
3. **WP3 — re-baseline.** Rewrite §6 rows and `support.toml` notes against WP1's mapping;
   keep every metadata boolean and the advertised count unchanged.
4. **WP4 — drift resolution.** For Plan 549: either the closure record is written (by its
   own plan) and the rows move, or the rows state why it remains registered. For any other
   registered row with a closure file, correct it in the same pass.
5. **WP5 — guard.** A checker that fails when a registry row says `registered`/`active`
   while a matching `plans/closure/<subsystem>/<NNN>-status.md` exists, plus the existing
   advertised-count assertion. Negative-test it on a synthetic row.

## 8. Failure, cancellation, restart, contention

Documentation and an offline checker; no runtime path. The checker must be deterministic and
must not depend on network access.

## 9. Compatibility and migration

No code change, no wire change, no manifest change. `router.version` stays `0.9.62`. The
ADR may supersede a prior *decision* (forward-attributed); no prior ADR text is rewritten.

## 10. Required tests

- Guard: registered-row-with-closure fails; a corrected tree passes; negative control.
- Inventory: every evidence path in `support.toml` exists (reuse or add to the existing
  tooling-inventory check rather than a second checker).
- Documentation: `docs/architecture/overview.md` §6 rows cite only closures that exist.

## 11. Exact verification commands

```text
python3 scripts/check-tooling-inventory.py
python3 scripts/check-global-plan-number-uniqueness.py
python3 -m unittest discover -s tests/planning -p 'test_*.py'
bash scripts/check-workflow-validity.sh
cargo fmt --all --check
```

## 12. Documentation updates

`docs/adr/<new>-production-posture.md`, `docs/architecture/overview.md` §6,
`specs/support.toml` notes, `plans/registry.md`, and the workspace-foundation roadmap §7 row.

## 13. Acceptance criteria

1. The ADR exists, is accepted, and answers (a)–(d) explicitly.
2. Every §6 row cites a closure record that exists and governs today's tree.
3. No `support.toml` note cites a superseded token; metadata booleans and the advertised
   count are unchanged.
4. The drift guard is in the floor and negative-tested.
5. Plan 549's row is consistent with reality (closure written, or the reason stated).

## 14. Stop conditions

Stop if the posture decision requires a public-network presence to make; record it as an
environment-blocked decision rather than assuming an answer. Do not flip a default to make
the snapshot look current.

## 15. Closure evidence required

The ADR, the claim census, the diff of §6 and `support.toml` notes, the guard's negative
control, and the registry/roadmap state for 549.

## 16. Handoff notes

This plan produces decisions and a truthful snapshot; it produces no capability. Any default
flip it decides becomes a successor plan with its own evidence. If the decision is "no
non-loopback client surface", say so plainly — a deliberate non-goal is not a debt row.
