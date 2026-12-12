# 562 — Source comments must state constraints, not history

Status: registered

## Objective

Remove planning provenance from source comments and prevent it from re-accumulating, without
changing behaviour and without weakening any guard that currently greps comment text.

## Why ready

No hard dependency, no interface change, no wire change. The baseline is measured, the six
comment-coupled guards are identified, and the new checker follows existing guard conventions
(`--self-test`, fail-closed exit codes). 563 consumes the result but does not block it.

## Current implementation evidence

- 7,515 comment lines in 593 of 705 Rust files match `Plan N`, `WPn`, `plans/closure|implementation`,
  or `§` (census in `docs/architecture/audit/2026-12-07-code-quality-audit.md`).
- Worst files: `crates/i2pr-daemon/tests/java_tunnel_external.rs` (802 hits; the file opens with
  a 60-line Plan 199/200 ledger), `tests/m11_transit_i2pd_external.rs` (358),
  `src/service_tunnels.rs` (352), `src/service_product.rs` (266), `src/lib.rs` (223).
- Examples: `service_tunnels.rs:4032` ("Plan 212 §8 —"), `service_tunnels.rs:4034`
  ("Plan 351 added a reference kind"), `service_product.rs:9` ("Plan 209 §5 forbids"),
  `ssu2_runtime.rs:19` plus ~80 inline tags.
- `scripts/check-m6-mixed-router-acceptance-evidence.sh:1133` requires a comment string that
  contains "Plan 222 §15 I3"; deleting it first would fail the guard.
- Other guards couple to plan text in code or attributes, not comments:
  `check-m11-transit-qualification-evidence.sh:370`, `check-m11-transit-boundaries.sh:1231,1286`,
  `check-service-tunnel-acceptance-evidence.sh:398,511,589,699,1199-1200,1301`,
  `tests/integration/m11-transit/run-i2pd.sh:332`. Those strings must not be swept.
- 89 comment lines are commented-out code; 6 `TODO/FIXME/XXX/HACK` markers exist
  (`i2pr-transport-ssu2/src/session.rs` ×4).

## Invariants that must not regress

- No change to any non-comment byte: no identifier, string literal, attribute, or code path.
- Every guard that changes asserts at least as much as before and carries an inverted probe.
- Pinned bytes stay identical (`tests/fixtures/**`, `Cargo.toml`, `Cargo.lock`, Plan-507/536/537
  guard files).
- Durable citations remain allowed: `ADR NNNN`, `Proposal N`, `RFC N`, `specs/<path>`.
- An invariant that exists only in a comment is rewritten into the new comment, never dropped.

## Scope

In: comment and doc-comment text under `crates/**/*.rs`, `tools/**/*.rs`, `fuzz/**/*.rs`;
module docstrings and comments in `scripts/check-*.py` and `scripts/check-*.sh`; one guard
migration; one new checker; `CONTRIBUTING.md` policy section.

Out: `docs/`, `plans/`, `specs/` history; protocol-constant tables where comments are the
payload (`i2pr-transport-ssu2/src/constants.rs`, `i2pr-transport-ntcp2/src/constants.rs`);
any behavioural cleanup found while sweeping (those go to 567 or 568).

## Required production changes

None. Comment-only changes, one script change, one new script, one new policy paragraph.

## Work packages

1. **Migrate the comment-coupled guard.** Rewrite
   `check-m6-mixed-router-acceptance-evidence.sh:1133` to require the frozen-45s invariant
   phrase itself, not its Plan 222 provenance. Add an inverted probe: with the phrase removed,
   the guard must fail; with it present, pass. Record both runs.
2. **Inventory and allowlist code-coupled strings.** Confirm the remaining plan strings at the
   sites listed above are attributes/identifiers, not comments. Add a path+line-hash allowlist
   entry for any that the checker would otherwise match, with a one-line justification each.
3. **Sweep provenance (categories A, D, E).** Delete "Plan N added/forbids" prefixes, work-package
   sequencing notes, and `plans/closure/...` pointers. Test headers shrink to what the test
   proves: pin, scope, fail-closed rule. Network/test plans are not runtime facts.
4. **Rewrite rationale (categories B, C).** Keep the invariant and the measured reason; cite one
   durable authority per module (`ADR 0032`, `Proposal 170`, `specs/CONFORMANCE.md`). Delete
   plan-section numbers.
5. **Add `scripts/check-comment-hygiene.py`.** Rules: in comment-only lines of `.rs` and in
   `scripts/check-*` headers, fail on `\bPlan[ -]?\d+`, `\bWP\d+`, `plans/(closure|implementation|subsystems)/`,
   `\bplan\s*§`, and `§\s*\d+` on any line that also names a plan. Allow `ADR \d{4}`,
   `Proposal \d+`, `RFC \d+`, `specs/`; a section mark that points at a spec rather than a plan
   stays. Exempt fixtures and the
   allowlist. Implement `--self-test` with accept and reject fixtures; exit 0/1/2 like the other
   guards.
6. **Register the checker.** Add its inventory row in `docs/architecture/tooling.md`, add it to
   the `AGENTS.md` floor, and confirm `check-tooling-inventory.py` derives the new counts.
7. **Policy.** Add a `CONTRIBUTING.md` subsection: comments state the constraint and its
   authority; history belongs in `plans/closure/`; plan numbers, WP ids, plan paths, and plan
   section marks (a `§` on a line that names a plan) are refused by the checker.

## Failure, cancellation, restart, contention

The sweep is text-only and idempotent; a partially swept tree still compiles. If a guard
migration cannot be made equivalent, stop that file, leave the comment, allowlist it by
path+line-hash, and register a successor rather than deleting the text.

## Compatibility and migration

No API, config, or wire migration. Tooling counts change by one checker; the inventory guard
and `tooling.md` are updated in the same commit.

## Required tests

- `python3 scripts/check-comment-hygiene.py --self-test`
- `python3 scripts/check-comment-hygiene.py`
- `bash scripts/check-m6-mixed-router-acceptance-evidence.sh` plus the recorded inverted probe
- The guards named in WP2, unchanged, to prove their strings still match
- `cargo fmt --all --check` (a comment edit must not disturb formatting)

## Exact verification commands

```text
cargo fmt --all --check
cargo check --locked --workspace --all-targets
python3 scripts/check-comment-hygiene.py --self-test
python3 scripts/check-comment-hygiene.py
python3 scripts/check-tooling-inventory.py
bash scripts/check-m6-mixed-router-acceptance-evidence.sh
bash scripts/check-m11-transit-qualification-evidence.sh
bash scripts/check-m11-transit-boundaries.sh
bash scripts/check-service-tunnel-acceptance-evidence.sh
python3 scripts/check-plan-registry-drift.py
```

Plus the routine floor from `AGENTS.md`; the sweep touches every crate, so no subset is
defensible for the final commit.

## Documentation updates

`CONTRIBUTING.md` policy; `docs/architecture/tooling.md` inventory row; `AGENTS.md` floor
line; this plan's closure record with the before/after counts.

## Acceptance criteria

1. `check-comment-hygiene.py` reports zero hits outside the allowlist, and its self-test proves
   both accept and reject arms.
2. `git diff` for the sweep commits contains only comment lines and the identified allowlist
   entries; a reviewer can verify with `git diff -U0 | grep -E '^[+-]' | grep -vE '^[+-]{3}|^[+-]\s*//'`
   returning nothing.
3. Every named guard still passes, and the m6 probe fails when its invariant phrase is removed.
4. No pinned file's hash changes.
5. Total comment-only lines fall by at least 6,000; planning-artifact hits fall from 7,515 to 0
   outside the allowlist.

## Stop conditions

Stop and register a successor if: a guard cannot be migrated without weakening; a comment
contains an invariant with no other record and cannot be rewritten safely; or the checker
would need an allowlist larger than ten entries to pass.

## Closure evidence required

Before/after census commands and outputs; the checker self-test output; the m6 inverted-probe
transcript; the guard runs; the pinned-hash check; a list of allowlisted lines with reasons;
the commit range.

## Handoff notes

Do WP1 before any deletion in the same file. Sweep crate by crate, starting with
`i2pr-daemon` (5,119 hits) but leaving the four modules owned by 567 for last so their splits
move already-clean comments. Do not touch `plans/`, `docs/`, or closure records: their plan
numbers are the historical record.
