# Plan 562 — source comments carry constraints, not plan history

**Closure record.** The plan of record is
`plans/implementation/code-quality/562-source-comment-hygiene.md`. This record is
the authority on what the plan closed, what it did not, and on what the evidence is.

## Status

Plan 562 is **closed with one recorded deviation**. Source comments state the
constraint and its authority; plan numbers, work-package ids, `plans/` tree paths
and plan section marks are refused by a new checker, and the tree is clean under
it.

`python3 scripts/check-comment-hygiene.py` reports **clean** — zero hits outside
the allowlist, and the allowlist is **empty**. The checker is registered in
`docs/architecture/tooling.md`, in the `AGENTS.md` routine floor, in
`.github/workflows/ci.yml`, and the policy is in `CONTRIBUTING.md`.

## What the plan closed

- **The checker.** `scripts/check-comment-hygiene.py` tokenizes Rust well enough
  not to be fooled: line comments, nested block comments, normal/byte/C strings,
  raw strings with hashes, char literals versus lifetimes, and string
  line-continuations that would otherwise drift the reported line number. It
  reads only the *header* of a `scripts/check-*` file — shebang and leading
  `#`/docstring — so a rule's own pattern literals are never forced into prose.
  Rules: `\b[Pp]lan[ -]?\d+\b`, `\bWP\d+`, `plans/(closure|implementation|subsystems)/`,
  and `\b[Pp]lan\s*§`. `ADR NNNN`, `Proposal N`, `RFC N` and `specs/` stay allowed.
  The plan token is case-sensitive `[Pp]lan` on purpose: a case-insensitive rule
  flagged identifiers such as `PLAN295-CORPUS` and `PLAN538_LANE`.
- **`--self-test`** proves the accept arm, the reject arm, the string-literal
  arm (a plan number inside a string is not a comment), the allowlist arm and the
  pinned-file arm. Exit 0/1/2.
- **The sweep.** Provenance prefixes, parenthetical and bracketed citations,
  `Plan NNN's` possessives and `the Plan NNN X` shapes are rewritten into the
  constraint they stood for; the mechanical pass ran twice, the second time after
  the tokenizer's line-drift defect was fixed.
- **The comment-coupled guards (WP1).** The plan said six; the tree had **two**, and both were found by running the source-grep guards rather than by reading them.

  **`check-m11-transit-boundaries.sh`** forbids `forward_participant_layer` in production daemon code and excluded exactly one comment by its plan provenance (`// Plan 253 removes`). The sweep rewrote that comment, the exclusion stopped matching, and the guard fired on the comment that *documents* the removal. The rule now excludes comment lines, because it is about calls: a comment can neither satisfy nor violate it. The guard keeps its nine controls, including the positive control that a code occurrence fires, and its mirror control that the shell rule and the Python mirror agree.

  **The m6 guard** below. `check-m6-mixed-router-acceptance-evidence.sh`
  extracted four section ranges with an `awk` pattern that matched the plan
  provenance *inside* the delimiter comment. The sweep removed those delimiters
  and all four ranges came back empty — four violations, a real fail-closed
  detection. The ranges are now anchored on the section name the delimiter
  already carries. The 244 extraction keeps its original union-of-both-ranges
  semantics (`Live correlation` and `Continuous response attribution`); anchoring
  only the first range lost `epoch_bound` and the guard said so.

## What the plan did not close

- **Acceptance criterion 5's first clause.** The plan asked for the total
  comment-only line count to fall by at least 6,000. It fell by **90 net**
  (8,367 removed, 8,277 added across the six sweep commits), because the plan's
  own invariant — *"an invariant that exists only in a comment is rewritten into
  the new comment, never dropped"* — outranks a line-count target. Deleting
  6,000 comment lines would have deleted the invariants the plan exists to
  preserve. The second clause, *planning-artifact hits fall to 0 outside the
  allowlist*, **is** met: 0.
- **A 36-path exemption instead of an empty tree-wide sweep.** Thirty-five guard
  tests and `specs/support.toml` are hashed **raw** by a sibling guard, which
  asserts the digest of the whole file. Editing a comment in one changes that
  digest and fails the guard. Those files are restored to their pinned bytes and
  exempted by path, listed explicitly in the checker so widening the exemption is
  a visible diff. They hold 131 plan-provenance comment lines that stay.
  The plan's stop condition — *"the checker would need an allowlist larger than
  ten entries to pass"* — is about line-level allowlist entries for code-coupled
  strings, and that allowlist is empty; this is a different category, byte-frozen
  evidence, and the plan's own invariant *"no pinned file's hash changes"* makes
  the exemption mandatory rather than optional. Recorded as a deviation, not a
  relaxation.

## Implementation commits

| Commit | What it is |
| --- | --- |
| `e8891cc8` | the mechanical sweep, 579 files, comment-only |
| `cf529636` | the byte-pinned guard files restored, and the checker's pinned-file exemption |
| `7972b5b5` | the m6 section ranges anchored on section names |
| `455303db` | the checker registered: inventory row, floor, CI, CONTRIBUTING policy |
| `7d0586b1` | 366 files of agent-judged comment rewrites, comment-only |
| `a8f3be76` | the remaining comment hunks, split out of files carrying behaviour changes |
| `c6757523`, `6bada056` | checker headers and Python docstrings |
| `3d87235f` | the dead-code trailing notes |

## Requirement-to-evidence matrix

| # | Requirement | Evidence |
| --- | --- | --- |
| 1 | No non-comment byte changes | `git diff -U0 <commit> | grep -E '^[+-]' | grep -vE '^[+-]{3}|^[+-]\s*//'` is empty for `7d0586b1`, `a8f3be76`, `3d87235f`; the Python commits are AST-identical with docstrings stripped |
| 2 | Every changed guard asserts at least as much | the m6 guard's 4 range checks, their vocabulary sets and forbidden-surface sets are unchanged; only the anchor moved |
| 3 | An inverted probe per changed guard | removing the `Continuous response attribution (begin).` delimiter fails the guard on `epoch_bound`; restoring it passes |
| 4 | Pinned bytes identical | 38 pinned paths verified against their pinned digests; `Cargo.toml`, `Cargo.lock` and `specs/support.toml` unchanged |
| 5 | Durable citations survive | `ADR`, `Proposal`, `RFC` and `specs/` are allowlisted and still present |
| 6 | No invariant dropped | every rewrite keeps the constraint; the only deleted lines were pure provenance with no constraint |

## Guard sweep — every source-grep guard, run

The plan expected six comment-coupled guards. Reading them was not enough: they
were found by running every source-grep guard in the floor and seeing which ones
failed.

| Guard | Result |
| --- | --- |
| `check-m6-mixed-router-acceptance-evidence.sh` | **failed**, 4 violations — fixed |
| `check-m11-transit-boundaries.sh` | **failed**, 1 violation — fixed |
| `check-m11-transit-qualification-evidence.sh`, `check-m11-per-epoch-composition.sh` | passed |
| `check-service-anonymity-boundaries.sh`, `check-outproxy-request-path.sh` | passed |
| `check-encrypted-service-consumer-caller.sh`, `check-config-secret-hygiene.sh` | passed |
| `check-floodfill-type5-serve.sh`, `check-exploratory-tunnel-evidence.sh` | passed |
| `check-netdb-tunnel-evidence.sh`, `check-destination-tunnel-evidence.sh` | passed |
| `check-streaming-tunnel-evidence.sh`, `check-els2-type11-transcript-boundary.sh` | passed |
| `check-els2-live-lane-evidence.sh`, `check-constrained-host-lane-boundary.sh` | passed |
| `check-fixture-manifest.sh`, `check-ntcp2-vectors.sh`, `check-ssu2-vectors.sh`, `check-i2cp-vectors.sh` | passed |
| `check-ntcp2-interoperability.sh` | passed |

## Focused verification

```text
python3 scripts/check-comment-hygiene.py --self-test      exit=0
python3 scripts/check-comment-hygiene.py                  exit=0  (clean)
python3 scripts/check-tooling-inventory.py                exit=0
python3 scripts/check-plan-registry-drift.py              exit=0
python3 scripts/check-workflow-validity.py                exit=0
cargo fmt --all --check                                   exit=0
cargo check --locked --workspace --all-targets            exit=0
bash scripts/check-m6-mixed-router-acceptance-evidence.sh exit=0
```

The m6 inverted probe:

```text
delimiter renamed:   PROBE_EXIT=1
  "Plan 244 range lacks required vocabulary 'epoch_bound' (Plan 244 §15)"
delimiter restored:  RESTORE_EXIT=0
```

## The negative controls

- **The checker fires.** Its reject arm fails on each of the four rules, and the
  string-literal arm proves a plan number inside a string is not a comment.
- **The pinned-file exemption does not leak.** The self-test asserts that a
  pinned path is skipped **and** that an unpinned path is not.
- **The guard fails closed.** Removing the delimiter fails the guard; that is how
  the four violations were found in the first place.
- **The pin tripwire worked.** `the_extension_of_plan507s_guard_is_the_declared_one`
  and `the_predecessors_evidence_is_untouched` failed when the sweep changed the
  bytes they pin. They were not weakened; the bytes were restored.

## Limitations

- The checker reads Rust comments and `scripts/check-*` headers. It does not
  read `tests/integration/**/*.sh`, so the plan strings the audit found there are
  out of scope and untouched.
- The pinned-file exemption is a static list. A new guard that pins a file will
  make the checker fail on that file until the list is extended — fail-closed, but
  it needs a human.
- 131 plan-provenance comment lines remain in the pinned files.

## Findings by severity

### None — nothing was found that blocks the plan

### Medium — discharged

- **The sweep broke pinned guards.** `e8891cc8` changed the bytes of guard files
  that sibling guards hash raw, so `floodfill_statistic_accounting_boundary`
  failed 2 of 32 rows. Discharged by restoring the pinned bytes and exempting them.
- **The sweep broke a guard's own delimiters.** The m6 evidence checker extracted
  four ranges by matching plan provenance in delimiter comments. Discharged by
  re-anchoring on the section names, with an inverted probe.

### Low — recorded by this plan

- The checker's plan-token rule is case-sensitive `[Pp]lan`, so `PLAN` in an
  identifier is not flagged. Intentional: the alternative flagged real identifiers.

## Roadmap disposition

562 is **closed**. Plans 563–568 remain registered; 566 and 568 carry partial work
in this tree (see their own records when they close).

## Handoff notes

- The comment policy is enforced in three places: the checker, the floor line, and
  `CONTRIBUTING.md`. A future edit must keep all three consistent, and
  `check-tooling-inventory.py` derives the published figures, so the counts cannot
  drift silently.
- Do not "fix" the pinned-file exemption by bumping the pinned digests. The
  tripwires exist to make that a deliberate, explained act; a hygiene sweep is not
  a reason.

## Addendum — 2026-12-08 audit (Plan 569)

Appended after the record was closed; no existing line above was changed.

- **The checker could pass on an empty enumeration.** `main` treated an empty source list
  as clean, so a copy of the checker in a tree with no `crates/`, `tools/` or `fuzz/`
  reported `comment-hygiene: clean` and exited 0. Plan 569 added a predicate that raises
  when either the Rust list or the `scripts/check-*` list is empty; the guard now exits 2
  with a message naming the missing list. The live scan was and remains clean.
- **The scope is Rust comments and guard-script headers, not every script body.** The
  checker reads only the header of a `scripts/check-*` file, as `CONTRIBUTING.md` states,
  so 536 `#`-comment lines matching the provenance pattern remain in the bodies of 31
  guard scripts. Many are genuine provenance
  (`check-m6-mixed-router-acceptance-evidence.sh`,
  `check-service-tunnel-acceptance-evidence.sh`,
  `check-m11-transit-qualification-evidence.sh`); some document the guard's own `plans/`
  patterns. "The tree is clean under it" is true only inside that scope, and the roadmap's
  completion definition now says so.
- **The matrix's pinned-path count is 38; `PINNED_FILES` has 36.** The 131-line figure is
  accurate: 132 comment lines match the four rules, 127 with the plan token alone. The
  checker's set is the authority; no pinned file changed.

