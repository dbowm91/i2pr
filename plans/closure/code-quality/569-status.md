# Plan 569 — post-audit accuracy and fail-closed follow-up

**Closure record.** The plan of record is
`plans/implementation/code-quality/569-post-audit-accuracy-and-fail-closed-follow-up.md`.
This record is the authority on what the plan closed, what it did not, and on what the
evidence is.

## Status

Plan 569 is **closed**. All six work packages landed. The comment-hygiene checker exits 2
when it cannot enumerate the tree; the roadmap reports one state in §4, §7 and §12; the
four outproxy request-path passages state the registry's position; 566 and 568 carry dated
progress sections; and the 562 and 564 records carry appended corrections with no existing
line changed.

## What the plan closed

- **WP1 — the checker fails closed on an empty enumeration.** `rust_files()` and
  `check_script_files()` now feed a predicate that raises when either list is empty;
  `main` already maps a raised error to exit 2. The self-test carries an empty-Rust arm,
  an empty-script arm and a populated pass.
- **WP2 — the roadmap state.** §4 names the eight plans and their real states; §7 marks
  566 and 568 partial and carries the 569 row; §10 records eight Tokio holders rather than
  five; §6 records that 562 found two comment-coupled guards, not the six the plan
  expected; §11 limits the comment claim to Rust comments and guard-script headers; §12
  reports the closed and open counts; and the 563 row names its deferred vector-checker
  merge.
- **WP3 — the outproxy claims.** The plan expected three passages. Correcting them
  surfaced a fourth, the reachability paragraph. All four now state the registry's
  position: the option surface and all four request paths are wired, `open_client_route`
  has HTTP and SOCKS5 callers, the evidence is loopback-only, Plan 342 is a scoped pass,
  and Plan 327 remains blocked on live-failover and restart evidence. No capability claim
  moved.
- **WP4 — the partial records.** 566 and 568 each carry a dated Progress section naming
  the commits, what landed, what remains, and the amended 566 WP1 reason. The registry
  rows say partial.
- **WP5 — the closed-record corrections.** 562 and 564 gained appended addenda only
  (+23/−0 and +20/−0). The registry's 564 row no longer says `AGENTS.md` is unfixed.
- **WP6 — closure.** This record, the registry and the roadmap.

## Implementation commits

| Commit | What it is |
| --- | --- |
| `ea0be250` | Plan 569 registered, the roadmap state corrected, and the 566/568 registry rows marked partial |
| `ef121f0e` | the empty-enumeration predicate, its self-test arms and the exit-2 docstring |
| `311ff2f2` | the four outproxy passages corrected |
| `1c6a2c14` | the 566 and 568 progress sections |
| `b32fd737` | the 562 and 564 addenda and the registry row correction |

## Requirement-to-evidence matrix

| # | Requirement | Evidence |
| --- | --- | --- |
| 1 | An empty enumeration exits 2, naming the missing list | the predicate in `scripts/check-comment-hygiene.py`; a copy in an empty tree reports `cannot run: no Rust sources under crates/, tools/ or fuzz/; the scan would pass vacuously` and exits 2; the self-test's two empty arms and its populated pass |
| 2 | §4, §7 and §12 report one state, and §10 matches the tree | `ea0be250`; three consistent lines; eight holders |
| 3 | The outproxy passages state the registry's position and add no capability claim | `311ff2f2`; `plans/registry.md:357`; `check-outproxy-request-path.sh` green |
| 4 | 566 and 568 carry dated progress and the amended WP1 reason | `1c6a2c14`; the registry rows from `ea0be250` |
| 5 | 562 and 564 carry appended corrections, no existing line changed | `b32fd737`; `git show --numstat` is +23/−0 and +20/−0 |
| 6 | Every listed checker exits 0 | the Verification block below |

## The before and after, run

```text
before (copy in an empty tree):  comment-hygiene: clean                    exit 0
after  (same copy):              comment-hygiene: cannot run: no Rust sources under
                                 crates/, tools/ or fuzz/; the scan would pass
                                 vacuously                                 exit 2
live tree, after:                comment-hygiene: clean                     exit 0
```

## The negative controls

- The self-test's empty-Rust arm, empty-script arm and populated pass.
- The append-only property of the two addenda: `git show --numstat` reports +23/−0 and
  +20/−0.
- The roadmap's three state lines agree on five closed and three open.
- `check-outproxy-request-path.sh` is still green after the doc edits.

## Verification

```text
python3 scripts/check-comment-hygiene.py --self-test   exit=0
python3 scripts/check-comment-hygiene.py               exit=0 (clean)
empty-tree copy                                        exit=2
python3 scripts/check-doc-paths.py                     exit=0
python3 scripts/check-skill-claims.py                  exit=0
python3 scripts/check-tooling-inventory.py             exit=0
python3 scripts/check-plan-registry-drift.py           exit=0 (390 rows)
python3 scripts/check-global-plan-number-uniqueness.py exit=0
python3 scripts/check-adr-number-uniqueness.py         exit=0
cargo fmt --all --check                                exit=0
bash scripts/check-outproxy-request-path.sh            exit=0
```

## Limitations

- The checker's scope is unchanged: Rust comments and `scripts/check-*` headers. The 536
  body-comment lines the audit counted remain; the scope is now stated in the roadmap and
  the 562 addendum instead of being implied tree-wide.
- 566 and 568 remain open. Their progress sections record; they do not close.
- The outproxy capability position is unchanged: loopback evidence only, no advertisement,
  Plan 327 blocked on live-failover and restart evidence.
- No Rust changed, so the full workspace suite was not re-run for this plan. The audit
  that preceded it ran `cargo check --locked --workspace --all-targets` (exit 0), the
  daemon lib suite (1021 passed, 3 ignored) and the netdb `--all-targets` suite (439
  passed).

## Findings by severity

### None — nothing blocks the plan

### Low — recorded by this plan

- The plan named three outproxy passages; a fourth was found while correcting. Corrected,
  and the count corrected here.
- The 564 record's "recorded, not fixed" sentence was itself wrong about `AGENTS.md`; the
  addendum says so rather than deleting the sentence.

## Roadmap disposition

569 is **closed**. The unblock audit found no hard dependency changed: 566 and 568 remain
registered for their remaining work packages and 567 remains not started. No plan is
unblocked by this pass and none is blocked by it.

## Handoff notes

- Do not add a minimum-file-count threshold to the checker. The predicate is
  enumerability, so a renamed directory fails closed without brittle numbers.
- Do not rewrite 562 or 564. The addenda and the registry row are the correction.
- 566 WP1 is amended in its own plan: `i2pr-testkit` gains no helper, and the reason is the
  testkit dependency allowlist, not a preference.
