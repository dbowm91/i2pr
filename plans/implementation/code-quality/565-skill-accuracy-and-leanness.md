# 565 — Skills must not misdirect

Status: registered

## Objective

Remove false and stale claims from the agent skills, delete mirrored plan state, and collapse
the three historical skills into one short archaeology note.

## Why ready

Every claim is verified against the tree. No code dependency. Runs after 563/564 so script
paths and tooling counts are final.

## Current implementation evidence

| Skill | Claim | Reality |
| --- | --- | --- |
| `i2pr-planning/SKILL.md:198-199` | no ADR uniqueness checker; two `0030-*` records | `check-adr-number-uniqueness.py` exists (Plan 361); range 0000–0044; three tolerated pairs 0030/0032/0033 |
| `i2pr-architecture/SKILL.md:49,148,185-186,322` | ADRs 0000–0034; colliding-number table with two pairs | 0000–0044, three pairs |
| `i2pr-architecture/SKILL.md:294,320` | `check-m12-floodfill-boundaries.sh` exits 1 / is broken | Plan 364 fixed it; in the floor and CI; `--self-test` passes |
| `i2pr-architecture/SKILL.md:264,311` | 22 allowlist keys for 22 members | 30 crates under `crates/`; derive via `cargo metadata` |
| `i2pr-architecture/SKILL.md:46` | "21 crates: 20 production + testkit" | 30 crates + `tools/i2pr-interop` |
| `i2pr-architecture/SKILL.md:215-218` | `active_plan = plan284`, `next_executable_plan = 249-…` | registry says none; forbidden mirror |
| `i2pr-local-dev/SKILL.md:48-105` | 58-line plan ledger (`active_plan=plan284`, `plan342 passed`, …) | contradicts the registry; the file's own header says re-derive, which agents do not |
| `i2pr-local-dev/SKILL.md:309-311,464` | no `i2pr-api` section; grouped `use` evades | Plan 362 closed both |

Historical skills: `i2pr-ntcp2-interop` (572 + 297 reference lines), `i2pr-multipass-recovery`
(357 + 164), `i2pr-rootless-sandbox` (138) describe one closed lane — 1,528 lines total. Their file and script
references still exist and are correctly labelled non-current, so the content is archaeology,
not repair work.

## Invariants that must not regress

- The no-mirror rule from `i2pr-planning` applies to every skill: no `active_plan`, plan-state
  tables, or "currently ready" values.
- Durable constraints stay: reference pins, evidence rules, and the read-only classification of
  the historical lane.
- Deleting a skill must not leave a dangling reference in `AGENTS.md` or another skill.
- `i2pr-architecture` keeps its navigation function (ADR/plan/deep-dive lookup), and
  `i2pr-local-dev` keeps the product/transport rules.

## Scope

In: `.opencode/skills/**` (including `agents/openai.yaml`), the skills paragraph in
`AGENTS.md`, and one new claim checker.

Out: `plans/`, `docs/adr/`, and the closure records the skills cite.

## Required production changes

None. Skill markdown, one `AGENTS.md` paragraph, one checker script.

## Work packages

1. **Fix `i2pr-planning`.** Replace the ADR-gap paragraph with the checker path,
   `tests/planning/test_adr_number_uniqueness.py`, and the collision-ledger pointer. Delete the
   dated "known gap" framing.
2. **Trim `i2pr-architecture` to ~285 lines.** Update the ADR range and all three pairs; delete
   the "0000–0034" table and the colliding-number narrative; delete the m12 "broken" row; delete
   the `active_plan`/`next_executable_plan` tokens; replace member counts with the
   `cargo metadata --no-deps` command; mark the Plan 362/364 gaps closed.
3. **Trim `i2pr-local-dev` to ~380 lines.** Delete the orientation ledger and the "do not
   reintroduce" token list; keep the authority order, the registry pointer, and the product
   rules. Delete the stale "no `i2pr-api` section"/grouped-`use` warning.
4. **Collapse the historical lane.** Create `i2pr-historical-lanes/SKILL.md` (≤60 lines): the
   closed plans, why it is read-only, the hard prohibition (no root, namespaces, containers, VM,
   or NTCP2 activation), the surviving script paths under `scripts/interop/`, and pointers to the
   closure records. Move only what still helps an archaeologist; delete the rest. Remove the
   three old skill directories and update `AGENTS.md`.
   - Decision point: if the operator prefers to keep them, trim each to ≤120 lines instead; the
     saving drops from ~1,400 to ~1,000 lines.
5. **Complete the metadata.** Add `agents/openai.yaml` for `i2pr-planning` so all skills carry
   one, and update the display names for the collapsed skill.
6. **Add `scripts/check-skill-claims.py`.** Rules: every backticked repo path in a skill must
   exist; `active_plan` and `next_executable_plan` are refused; frontmatter must carry `name` and
   `description`. `--self-test` with accept/missing-path/state-mirror fixtures. Register it in
   `tooling.md` and the floor.

## Failure, cancellation, restart, contention

Each skill is independent. If the collapse proves contentious, land WPs 1–3 and 5 first and
leave WP4 for an explicit operator decision; the checker in WP6 still prevents new mirrors.

## Compatibility and migration

Skill names are referenced by `AGENTS.md` and possibly by user habits. The collapse updates
`AGENTS.md` in the same commit and leaves a one-line pointer in the new skill so an agent that
remembers the old name still finds the lane.

## Required tests

- `python3 scripts/check-skill-claims.py --self-test`
- `python3 scripts/check-skill-claims.py`
- `python3 scripts/check-tooling-inventory.py`
- A reference sweep for each deleted skill name.

## Exact verification commands

```text
python3 scripts/check-skill-claims.py --self-test
python3 scripts/check-skill-claims.py
python3 scripts/check-tooling-inventory.py
grep -rn 'i2pr-ntcp2-interop\|i2pr-multipass-recovery\|i2pr-rootless-sandbox' AGENTS.md .opencode docs plans | grep -v plans/closure
python3 scripts/check-plan-registry-drift.py
```

## Documentation updates

The skills themselves; the `AGENTS.md` skills paragraph; `docs/architecture/tooling.md` for the
new checker; this plan's closure record.

## Acceptance criteria

1. No skill states a false ADR range, a missing checker, or a broken guard.
2. `grep -rn 'active_plan\|next_executable_plan' .opencode/skills` returns nothing.
3. Every backticked path in every skill exists.
4. Total skill lines ≤1,200 (from 2,675); historical lane ≤60 lines plus references.
5. No dangling reference to a deleted skill.

## Stop conditions

If deleting a historical skill would lose a constraint not recorded in a closure record, copy
that constraint into the archaeology note first. If the operator has not chosen between collapse
and trim, stop after WP3 and WP5.

## Closure evidence required

Before/after line counts; the claim table with verification commands; the path checker and
self-test output; the reference sweep; the commit range.

## Handoff notes

Delete state, not guidance. A skill should tell an agent where the authority is and what is
forbidden; it should never cache the authority's current value.
