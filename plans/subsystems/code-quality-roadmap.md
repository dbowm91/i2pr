# Code Quality Roadmap

Status: closed

Long-term references:

- `AGENTS.md` (routine floor, boundaries, handoff rules)
- `CONTRIBUTING.md` (conventions)
- `GUARDRAILS.md` (security and architecture constraints that no polish pass may weaken)
- `specs/CONFORMANCE.md` (what counts as evidence)

Related ADRs:

- None. This program changes no architecture decision, wire contract, or capability claim.

## 1. Purpose and ownership boundary

Keep the tree reviewable and keep agent-facing artifacts truthful. The program owns comment
hygiene, duplicated test scaffolding, oversized modules, guard-script correctness, and the
accuracy/leanness of `AGENTS.md`, `README.md`, `docs/architecture/` counts, and
`.opencode/skills/`. It does not own protocol behaviour, capability claims, or planning
mechanics.

Baseline: `docs/architecture/audit/2026-12-07-code-quality-audit.md`.

## 2. Work classification

All milestones are **polish** and **infrastructure**: no capability is added, no support
claim moves, no test is deleted without a 1:1 coverage mapping.

## 3. Non-goals

- No wire, protocol, config-default, listener, or advertisement change.
- No guard rule relaxed to make a refactor pass; a changed guard must assert at least as much
  and carry an inverted probe.
- No plan or ADR renumbering; no rewrite of closure records or accepted ADR text.
- No rewrite of protocol-constant comment tables, where the comments carry the payload.
- No new dependency unless a plan justifies purpose, licence, and transitive impact.

## 4. Current state

Plans 562–569 are closed. The program is complete. `ssu2_pump.rs` (1,054 lines)
is the recorded exception to the module guide: the supervision `select!` stays
one ownership seam. `filter` and `theme` newtypes stay deferred. The opening
measurements are in the audit named above. The live account is
`plans/closure/code-quality/567-status.md` and `plans/registry.md`.

## 5. Target architecture

- Source comments state constraints and invariants; history stays in `plans/closure/`.
  Durable citations are limited to ADR numbers, Proposals, RFCs, and spec paths.
- Shared test scaffolding lives once: deterministic fixtures in a test-support module
  included by path, or in `i2pr-testkit` when the fixture needs no client or service-tunnel
  type; test-local source scanners in the same module.
- No production module exceeds a reviewable size without a documented reason; option
  parsing is table-driven; identifiers are typed at the boundary.
- Guard scripts fail closed on missing files, empty globs, and unlisted manifests, and
  declare the shell they require.
- `AGENTS.md`, `README.md`, and the skills describe the tree as it is, with counts derived by
  `scripts/check-tooling-inventory.py` rather than hand-maintained.

## 6. Dependency graph

```text
Wave 1  562 (comments) --> 563 (guards)
Wave 2  566 (tests)   567 (daemon)   568 (libraries)   [disjoint files, parallelizable]
Wave 3  564 (docs) --> 565 (skills)                   [after counts settle]
```

Hard edges: 562 WP1 migrates the comment-coupled guards before the sweep — the plan expected
six, the tree had two — so 563 starts from checks that do not depend on prose. 564 and 565 run last so their counts and script names are final. 566 begins with its
own pin census and runs after 563 so guard/test text coupling is settled. 567 applies 562's
policy to the files it splits.

## 7. Milestones

| Plan | State | Outcome | Implementation | Closure |
| --- | --- | --- | --- | --- |
| 562 | closed | Source comments carry constraints, not plan history; a checker prevents re-accumulation | [562](../implementation/code-quality/562-source-comment-hygiene.md) | [562-status.md](../closure/code-quality/562-status.md) |
| 563 | closed | Guard scripts fail closed: Tokio rule live, `tools/` scanned, bash 4 declared, empty globs refused; the vector-checker merge is deferred with its reason | [563](../implementation/code-quality/563-guard-script-fail-closed-and-consolidation.md) | [563-status.md](../closure/code-quality/563-status.md) |
| 564 | closed | Top-level docs and published counts match the tree; `AGENTS.md` loses narrative without losing constraints | [564](../implementation/code-quality/564-agent-docs-accuracy-and-leanness.md) | [564-status.md](../closure/code-quality/564-status.md) |
| 565 | closed | Skills stop misdirecting; plan-state mirrors removed; historical lane collapsed | [565](../implementation/code-quality/565-skill-accuracy-and-leanness.md) | [565-status.md](../closure/code-quality/565-status.md) |
| 566 | closed | Pasted test scanners and fixture literals consolidated; coverage unchanged | [566](../implementation/code-quality/566-test-harness-consolidation.md) | [566-status.md](../closure/code-quality/566-status.md) |
| 567 | closed | Daemon god-functions split along ownership seams; the SSU2 pump stays one module because its `select!` is one ownership seam | [567](../implementation/code-quality/567-daemon-decomposition.md) | [567-status.md](../closure/code-quality/567-status.md) |
| 568 | closed | Category-B production panics are zero; the census records A 79, and the remaining idiom work stays in the closure | [568](../implementation/code-quality/568-library-idiom-and-panic-hygiene.md) | [568-status.md](../closure/code-quality/568-status.md) |
| 569 | closed | Post-audit corrections: fail-closed enumeration, roadmap state, outproxy claims, partial-work records | [569](../implementation/code-quality/569-post-audit-accuracy-and-fail-closed-follow-up.md) | [569-status.md](../closure/code-quality/569-status.md) |

## 8. Cross-cutting requirements

- Every plan runs the routine floor from `AGENTS.md`, or names the exact subset it ran and
  why the rest is untouched.
- Pinned bytes (`tests/fixtures/**`, `Cargo.toml`, `Cargo.lock`, Plan-507/536/537 guard
  files) are never edited by a polish plan without an explicit, recorded reason.
- New checkers are registered in `docs/architecture/tooling.md` and the `AGENTS.md` floor in
  the same commit; `check-tooling-inventory.py` must stay green.
- No plan edits another plan's files in the same working tree without sequencing, because
  the diffs are mechanical and conflict-prone.

## 9. Verification strategy

- Per-plan focused commands are listed in each plan; the shared gate is the routine floor.
- Comment, skill, and docs plans add deterministic checks rather than relying on review.

## 10. Risks and decision points

- **Text-coupled guards.** Six guard/test files pin plan text; one pins a comment. 562 migrates it to invariant
  text with inverted probes; deleting the comment first would break the guard.
- **Byte pins.** 566 must census the pinned set before extracting scanners; a pinned file is
  excluded rather than re-hashed without justification.
- **Tokio allowlist.** 563 makes a dead rule live. The approved manifest set grows to the
  eight holders the tree has — the plan expected seven, and `i2pr-app-sdk`'s optional adapter
  is the eighth; that is activation, not relaxation, and is recorded as such.
- **Historical skills.** 565 defaults to collapsing three skills into one archaeology note;
  the operator may instead choose to keep them trimmed to ≤120 lines each.
- **Diff size.** 562 and 566 touch hundreds of files. They land as single-purpose commits
  and are not mixed with behaviour changes.

## 11. Completion definition

All seven milestone plans closed (562–568), with: zero non-allowlisted planning artifacts in
Rust comments and guard-script headers; `--self-test` green for every changed guard; the four named daemon god-functions split and
no function added by this program over 400 lines, except the recorded SSU2 supervision pump (`run_ssu2_central_pump` stays one `select!` ownership seam; `plans/closure/code-quality/567-status.md`); the skill set at or below 1,200 lines
with no plan-state mirrors; `check-tooling-inventory.py` and the routine floor green.

## 12. Milestone status summary

Registered 8; active 0; closed 8 (562–569); open 0. The code-quality program is complete. `ssu2_pump.rs` remains above the 800-line module guide as the recorded ownership exception.
