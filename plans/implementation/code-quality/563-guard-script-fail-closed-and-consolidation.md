# 563 — Guard scripts must fail closed and stop duplicating their prologue

Status: registered

## Objective

Make the checker suite fail closed on the defects the audit proved, and consolidate the
duplicated prologue without relaxing any rule.

## Why ready

All defects are reproduced with exact lines; every fix has a positive control available.
No hard dependency. 562 runs first only because it migrates one comment-coupled guard.

## Current implementation evidence

- **Dead Tokio rule.** `scripts/check-runtime-boundaries.sh:32` matches
  `^(tokio|tokio-util)[[:space:]]*=`; every manifest uses `tokio.workspace = true`, so the rule
  has never fired. The Python pass repeats the mistake at `:802` and `:913` re-asserts the dead
  literal. The message still claims confinement to `i2pr-runtime` and `i2pr-testkit`.
- **`tools/` never scanned.** `check-runtime-boundaries.sh:29` iterates `crates/*/Cargo.toml`
  only; `tools/i2pr-interop/Cargo.toml:24` holds Tokio.
- **Undeclared bash 4.** No script checks `BASH_VERSINFO`; constructs at
  `check-fixture-manifest.sh:7`, `check-ntcp2-vectors.sh:9`, `check-ssu2-vectors.sh:9`,
  `check-i2cp-vectors.sh:9`, `check-streaming-tunnel-evidence.sh:66`,
  `check-java-source-lock-gating.sh:39`, `check-m11-per-epoch-composition.sh:942` (missing from
  `AGENTS.md`), and `check-service-tunnel-acceptance-evidence.sh:1683`.
- **Vacuous pass.** `check-console-boundaries.sh:801,808,825,834,844` and
  `check-portable-service-tunnel-consumer.sh:70` swallow glob/find errors without `nullglob`.
- **Self-literal anchors.** `check-runtime-boundaries.sh:908-925` asserts that anchor strings
  exist in its own text, including the dead regex; it cannot detect a rule that no longer matches.
- **Duplication.** 58 sites re-derive the repo root; 43 use `set -euo pipefail`; 24 redefine a
  `fail()` collector; eight embed Python via `<<'PY'`; four vector scripts repeat the same
  associative-array dedup.
- **Self-test coverage.** 19 of 67 checkers have a mutation-grade `--self-test`; all
  `*-acceptance-evidence.sh` lanes lack one.

## Invariants that must not regress

- No rule literal, regex, allowlist entry, threshold, or count floor is removed or relaxed.
- Every changed rule gets a positive control (must pass) and an inverted probe (must fail) that
  are executed, not asserted to exist.
- Coverage never decreases between commits; renamed scripts keep a shim until CI points at the
  new path.
- Pinned reference data (i2pd `2.61.0`/`635b013a`, Java `2.13.0`/`9134f808`, go-i2cp
  `b529ee1c`) and fixture bytes are untouched.
- The console principal allow-set, outproxy dual-file list, and dependency-direction expected map
  are not edited by this plan.

## Scope

In: the 67 `scripts/check-*` files and a new `scripts/lib/`; `docs/architecture/tooling.md`
inventory; the `AGENTS.md` floor and trap list; `ci.yml` invocations only if a script is renamed.

Out: production code, tests, fixtures, and the contents of any rule's policy decision. The
daemon's direct Tokio dependency is recorded, not removed here.

## Required production changes

Script-only. No Rust, test, fixture, or workflow semantics change.

## Work packages

1. **Make the Tokio rule live.** Match `tokio.workspace = true`, `tokio = ...`, and
   `tokio = { ... }`; enumerate manifests from `cargo metadata --no-deps` so `tools/` is
   included and a renamed crate cannot evade. Replace the two-value allowlist with an explicit
   per-manifest table and a one-line rationale for each current holder
   (`runtime`, `testkit`, `daemon`, `appd`, `apphost`, `app-fixture`, `interop`). Record in the
   closure that this is activation of a dead rule, not relaxation; any new holder still fails.
   Positive control: a synthetic manifest with dotted Tokio in an unlisted crate must fail.
2. **Declare the shell.** Add a three-line `BASH_VERSINFO` guard to the eight scripts that need
   bash 4+, exiting 2 with a message naming the construct. Amend `AGENTS.md` to eight and add
   `check-m11-per-epoch-composition.sh`. Do not rewrite the scripts for bash 3.2.
3. **Fail closed on empty input.** Add `shopt -s nullglob` and an explicit non-empty file-list
   assertion to the console and portable-consumer scanners, copying the pattern at
   `check-service-tunnel-boundaries.sh:222-228`. Inverted probe: point the scanner at an empty
   directory and require exit 1 with a named reason.
4. **Execute the anchors.** Replace self-literal checks with executed positive controls for each
   anchor literal, reusing the grouped-`use` fixture style at `check-runtime-boundaries.sh:593-635`.
5. **Consolidate the prologue.** Add `scripts/lib/guard-prologue.sh` (repo root, `set -euo
   pipefail`, bash version, `nullglob`, `fail()`, non-empty-file assert) and `scripts/lib/guard.py`
   (repo root, fail collector, fail-closed scan). Adopt in ten scripts first, one commit each;
   the library must exit 2 if it cannot be sourced.
6. **Merge the vector checkers.** One `scripts/check-vectors.sh` driven by four lane manifests,
   preserving each lane's messages and fixture sets; keep the four old names as shims until CI
   and the floor point at the new path.
7. **Add mutation self-tests to four lanes** that lack one: `check-runtime-boundaries.sh`,
   `check-dependency-direction.sh`, `check-console-browser-security.sh`,
   `check-outproxy-request-path.sh`. Fix the tautological §28.13 self-test in
   `check-service-tunnel-acceptance-evidence.sh:1678-1690` to assert both accept and reject arms
   without `|| true`.
8. **Update the inventory.** Recompute `tooling.md` rows and the floor/CI counts in the same
   commit as each script rename; `check-tooling-inventory.py` is the acceptance gate.

## Failure, cancellation, restart, contention

Script changes are independent per file; a partial adoption of the prologue is valid because
each script keeps its own prologue until migrated. If a merged vector checker cannot reproduce
a lane's exact failure messages, keep that lane separate and record why.

## Compatibility and migration

Script names are preserved by shims; CI and the floor move in the same commit as the rename.
No environment variable, exit-code contract, or evidence file format changes.

## Required tests

- Each changed script's `--self-test` (new or existing), with its inverted probe recorded.
- `bash -n` on every changed script.
- The four vector lanes against their fixtures.
- `python3 scripts/check-tooling-inventory.py`, `python3 scripts/check-workflow-validity.py`.

## Exact verification commands

```text
bash -n scripts/check-runtime-boundaries.sh
bash scripts/check-runtime-boundaries.sh
bash scripts/check-runtime-boundaries.sh --self-test
bash scripts/check-dependency-direction.sh
bash scripts/check-dependency-direction.sh --self-test
bash scripts/check-console-boundaries.sh
bash scripts/check-console-browser-security.sh
bash scripts/check-portable-service-tunnel-consumer.sh
bash scripts/check-service-tunnel-boundaries.sh
bash scripts/check-fixture-manifest.sh
bash scripts/check-ntcp2-vectors.sh
bash scripts/check-ssu2-vectors.sh
bash scripts/check-i2cp-vectors.sh
python3 scripts/check-tooling-inventory.py
python3 scripts/check-workflow-validity.py
python3 -m unittest discover -s tests/planning -p 'test_*.py'
```

Plus the routine floor from `AGENTS.md`. If the host runs bash 3.2, the changed scripts must
now exit 2 with the declaration message rather than a parse error; record that as the expected
local result and run the full set under bash 5 or CI.

## Documentation updates

`docs/architecture/tooling.md` inventory and method tables; `AGENTS.md` trap list and floor;
this plan's closure record with the activation rationale for the Tokio allowlist.

## Acceptance criteria

1. A synthetic unlisted manifest with `tokio.workspace = true` fails the runtime guard; every
   approved holder passes.
2. `tools/i2pr-interop/Cargo.toml` is scanned; a Tokio leak planted there fails.
3. The eight bash-4 scripts exit 2 with a named message under bash 3.2, and the floor list names
   eight.
4. An empty scanner target exits non-zero with a reason instead of passing.
5. `check-runtime-boundaries.sh --self-test` proves each anchor matches something.
6. `check-tooling-inventory.py` is green with recomputed counts.
7. No rule, allowlist, or threshold was removed; the closure enumerates every changed rule and
   its probe.

## Stop conditions

Stop if making a rule live would fail the tree for a reason that needs a policy decision
(for example, a manifest whose Tokio use is unjustified). Record the decision, do not delete
the rule, and register the follow-up.

## Closure evidence required

The dead-rule proof before the fix and the live-rule proof after; the allowed-manifest table;
the bash-version transcripts; empty-directory probes; vector lane runs; inventory output; the
commit range.

## Handoff notes

Do WP1 first: it is the highest-risk hole and the rest of the consolidation is mechanical.
Keep each rule's policy text next to the rule. Never rewrite a checker to make a refactor pass;
change the refactor instead.
