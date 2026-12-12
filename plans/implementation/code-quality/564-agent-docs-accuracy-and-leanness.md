# 564 — Agent documentation must match the tree

Status: registered

## Objective

Correct every false or stale claim in the top-level agent documentation, make published counts
derived rather than hand-written, and remove narrative that costs context without carrying a
constraint.

## Why ready

Each defect is reproduced against the tree; the counts already have a derivation guard
(`scripts/check-tooling-inventory.py`); no code or interface dependency. Runs after 562/563 so
tooling counts are final.

## Current implementation evidence

| Document | Claim | Reality |
| --- | --- | --- |
| `README.md:239` | "21 crates: 20 production plus `i2pr-testkit`" | 31 members: 30 under `crates/` + `tools/i2pr-interop` |
| `README.md:241` | `i2pr-runtime` is the only Tokio owner | `i2pr-daemon`, `appd`, `apphost`, `app-fixture`, `interop` also depend on Tokio |
| `CONTRIBUTING.md:160` | "license is intentionally not selected yet" | MIT, `LICENSE` present |
| `AGENTS.md:106` | "decisions 0000–0035" | 0000–0044 |
| `AGENTS.md:231` | "seven checkers need bash 4+" | eight; `check-m11-per-epoch-composition.sh:942` missing |
| `AGENTS.md:241-244` | failure "~1667", surfaces "1954" | heredoc is at `1683`; file is 1,978 lines |
| `AGENTS.md:106` | a deep-dive for every workspace member | `tools/i2pr-interop` has none |
| `docs/architecture/i2pr-daemon.md:3-4` | two `**Size:**` lines | 77 files/134,855 vs 79/135,808 |
| `docs/architecture/i2pr-runtime.md:52` | Tokio only in runtime + testkit | stale; same dead-rule story as `AGENTS.md:41` |
| `docs/architecture/tooling.md:32` | 29 members / 28 crates | 31 / 30 |

`AGENTS.md:41` (the dead Tokio rule) is accurate and stays, shortened. The Plans 356/361/366
"Known checker gaps" closures were re-verified as accurate.

## Invariants that must not regress

- Every hard constraint stays stated: workspace boundaries, dependency direction, loopback
  defaults, secret hygiene, the four separate permissions, the no-advertisement rule, the
  external-lane fail-closed rules, and the commit rules.
- No new count is hand-written where the inventory guard can derive it.
- No accepted ADR or closure record is edited.
- `AGENTS.md` remains the entry point an agent reads first; trimming must not bury the floor.

## Scope

In: `AGENTS.md`, `README.md`, `CONTRIBUTING.md`, `docs/architecture/overview.md`,
`dependency-graph.md`, `tooling.md`, the `**Size:**` header of `i2pr-daemon.md` and the Tokio
paragraph of `i2pr-runtime.md`, and one new path checker.

Out: `GUARDRAILS.md` (no false claims found), other deep-dive bodies, `specs/`, `plans/`.

## Required production changes

None. Documentation plus one checker script.

## Work packages

1. **Fix the falsehoods.** Apply the corrections above. For `README.md` counts, state
   "30 crates under `crates/` plus `tools/i2pr-interop` (31 members)" and point at
   `check-tooling-inventory.py` as the derivation.
2. **Fix Tokio ownership language.** Say that `i2pr-runtime` is the sole runtime owner for the
   router's own services, while `i2pr-appd` and `i2pr-apphost` own separate process runtimes,
   `i2pr-daemon` is the composition root, and `i2pr-app-fixture`/`i2pr-interop` are evidence
   tooling. Do not claim a confinement the manifests do not have.
3. **Deep-dive coverage decision.** Exclude `tools/i2pr-interop` explicitly in `AGENTS.md` and
   document the tool in `tooling.md`; do not create a crate deep-dive for a non-production tool.
4. **Regenerate the daemon `**Size:**` line** from the tree (one line, no duplicate) and fix the
   runtime Tokio paragraph to cite `AGENTS.md:41`'s open finding.
5. **Diet `AGENTS.md`.** Collapse the Plans 360/371 startup narratives to a status pointer plus
   the invariant; turn the bash-3.2 trap list into a table; compress the checker-gap history to
   the closed/open tokens. Target ≤330 lines with every hard constraint retained.
6. **Add `scripts/check-doc-paths.py`.** Extract backticked paths starting `scripts/`,
   `crates/`, `tools/`, or `.opencode/` from `AGENTS.md`, `README.md`, `CONTRIBUTING.md`, and
   `docs/architecture/*.md`; fail on any that does not exist. Skip globs, placeholders containing
   `<`, `NNN`, or `*`. `--self-test` with one existing and one missing fixture. Register it in
   `tooling.md` and the floor.

## Failure, cancellation, restart, contention

Doc edits are independent per file. The path checker must run after the corrections, not before,
or it will fail on the known-bad references it is meant to catch.

## Compatibility and migration

No code, config, or wire change. `AGENTS.md` line numbers referenced by other docs must be
searched and updated (`grep -rn 'AGENTS.md:' docs plans`).

## Required tests

- `python3 scripts/check-doc-paths.py --self-test`
- `python3 scripts/check-doc-paths.py`
- `python3 scripts/check-tooling-inventory.py`
- `python3 scripts/check-workflow-validity.py`
- `python3 scripts/check-plan-registry-drift.py`
- A read-through check that all twelve hard constraints are still present (scripted list in the
  closure record).

## Exact verification commands

```text
python3 scripts/check-doc-paths.py --self-test
python3 scripts/check-doc-paths.py
python3 scripts/check-tooling-inventory.py
python3 scripts/check-plan-registry-drift.py
python3 scripts/check-workflow-validity.py
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-adr-number-uniqueness.py
```

Plus `cargo fmt --all --check` (one Rust-free plan, but the floor is cheap) and the docs-relevant
floor lines. No cargo test is required by the change; run the full floor before closure because
the checker joins it.

## Documentation updates

This is the documentation update. The closure record lists each before/after claim and the
command that settles it.

## Acceptance criteria

1. All nine falsehoods corrected and re-verified with the command that settles each.
2. `check-doc-paths.py` green, with its self-test proving the missing-path arm.
3. `check-tooling-inventory.py` green with 31/30 members and the new checker counted.
4. `AGENTS.md` ≤330 lines; a twelve-item constraint checklist in the closure proves nothing
   hard was lost.
5. No referenced script path in the edited docs is missing.

## Stop conditions

If trimming `AGENTS.md` would require dropping a hard constraint to reach the line target, stop
at the higher line count and record why. Correctness beats the budget.

## Closure evidence required

The claim-by-claim table with verification commands; the path-checker self-test; inventory
output; the constraint checklist; the final line counts; the commit range.

## Handoff notes

Fix claims before trimming, so a lost sentence is never the only record of a fact. When a count
can be derived, replace it with a pointer to the guard rather than a number.
