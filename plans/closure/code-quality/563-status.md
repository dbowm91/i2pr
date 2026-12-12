# Plan 563 — guard scripts fail closed, and one Tokio rule that could not

**Closure record.** The plan of record is
`plans/implementation/code-quality/563-guard-script-fail-closed-and-consolidation.md`.
This record is the authority on what the plan closed, what it did not, and on what
the evidence is.

## Status

Plan 563 is **closed with one deferred work package**. The Tokio manifest rule had
no reachable failure path and now has one; three glob-driven rules refuse to pass
on an empty input; eight scripts declare the bash version they need; and the shared
prologue lives in `scripts/lib/`.

`bash scripts/check-runtime-boundaries.sh` reports
`Tokio manifest rule: ok (8 approved holders, table matches the tree)`. Before this
plan it could not report anything, because it could not match.

## What the plan closed

- **WP1–WP2, the Tokio manifest rule.** The rule keyed on
  `^(tokio|tokio-util)[[:space:]]*=`, a spelling this workspace never writes — every
  member uses `tokio.workspace = true` — so it matched no manifest and no crate
  could ever be caught. It now enumerates members from `cargo metadata --no-deps`,
  which also covers `tools/i2pr-interop` and a renamed crate that the old
  `crates/*` glob could not see; detects the workspace form, the plain form, the
  inline-table form and an aliased `tokio-app`; and compares the holder set for
  **equality** against a per-manifest table with a recorded rationale, so an
  unlisted holder fails *and* a stale entry fails.
- **The plan said seven holders; the tree has eight.** `i2pr-app-sdk` holds Tokio
  through its optional caller-owned `tokio-adapter`. It is in the table with that
  rationale. This is the rule being **activated**, not relaxed.
- **The `i2pr-app-proto`/`i2pr-app-manager-proto` rule** moved from the same dead
  TOML spelling to the same metadata enumeration.
- **WP3, fail-closed globs.** The console `axum::serve` bypass scan, the console
  asset rules and the portable-consumer fixture scan each passed vacuously when
  their glob matched nothing. Each now fails with a message naming what it could
  not find.
- **WP5, the bash version.** Eight scripts need bash 4 (`declare -A`, `mapfile`, a
  heredoc inside a command substitution) and died with an opaque parse error
  hundreds of lines in on macOS's 3.2.57. They now declare the requirement up front
  and exit 2 naming the construct. The shared prologue lives in
  `scripts/lib/guard-prologue.sh`, and the Python helpers in `scripts/lib/guard.py`.
- **WP7–WP8, anchors and self-tests.** The self-literal anchor list is replaced by
  **executed** anchors: each rule pattern must match a forbidden construct, and only
  failure messages are checked as text. `--self-test` runs the control set plus nine
  Tokio table arms (dotted, plain, inline-table, dev-dependency, aliased,
  feature-name, comment, approved set, stale entry).

## What the plan did not close

- **WP6, merging the four vector checkers — deferred, with the plan's own reason.**
  No rule logic is shared between those lanes; the only common code is the
  `declare -A` prologue, which WP5's library now owns. A merged dispatcher would add
  a 71st `check-*` entry point and a shim indirection while deleting no check, and it
  would move four entry points named by `ci.yml`, the `AGENTS.md` floor,
  `tooling.md` and the fixture-evidence guards. The plan permits keeping a lane
  separate when a merge cannot preserve its exact failure messages; the stronger
  reason here is that a merge would remove no rule at all, so the change would be a
  cosmetic wrapper on a surface other work was editing concurrently.

## Implementation commits

| Commit | What it is |
| --- | --- |
| `0902514f` | the guard fixes, the shared prologue, and the new self-tests |
| `694623ee` | the `tooling.md` row describing the activation |

## The negative controls

Each was run against a mutated input and observed to fire.

| Probe | Observed |
| --- | --- |
| a manifest carrying `tokio.workspace = true` outside the table | the rule reports the unlisted holder |
| the table keeping an entry that no longer holds Tokio | the rule reports the stale entry |
| `tools/` text read at all | `8 approved holders, table matches the tree` |
| console bypass glob matches nothing | `no file matched, so the rule would pass vacuously` |
| console asset directory empty | `console asset directory is missing or empty` |
| portable-consumer fixture with no `tests/*.rs` | `has no test sources; the reference scan would pass vacuously` |
| bash guard with `< 4` relaxed to `< 99` | rc=2, `requires bash 4 or newer for \`mapfile\`` |
| dependency-direction: member dropped from the map | `drop-member rejected` |
| dependency-direction: allowlist narrowed | `narrow-member rejected` |
| browser-security: CSP gains `'unsafe-inline'` | `inline-script CSP rejected` |

## Verification

```text
bash scripts/check-runtime-boundaries.sh             exit=0  (8 approved holders)
bash scripts/check-runtime-boundaries.sh --self-test exit=0
bash scripts/check-console-boundaries.sh             exit=0
bash scripts/check-console-boundaries.sh --self-test exit=0
bash scripts/check-console-browser-security.sh       exit=0
bash scripts/check-dependency-direction.sh           exit=0
bash scripts/check-service-tunnel-boundaries.sh      exit=0
bash scripts/check-outproxy-request-path.sh          exit=0  (39 mutations detected)
bash scripts/check-m11-transit-boundaries.sh         exit=0
bash scripts/check-service-anonymity-boundaries.sh   exit=0
bash scripts/check-constrained-host-lane-boundary.sh exit=0
bash scripts/check-els2-type11-transcript-boundary.sh exit=0
bash scripts/check-streaming-tunnel-evidence.sh      exit=0
bash scripts/check-m11-per-epoch-composition.sh      exit=0
python3 scripts/check-comment-hygiene.py             exit=0
python3 scripts/check-tooling-inventory.py           exit=0
python3 scripts/check-workflow-validity.py           exit=0
python3 scripts/check-plan-registry-drift.py         exit=0
cargo fmt --all --check                              exit=0
```

`bash -n` parses all nineteen changed scripts plus the prologue.

## Limitations

- `check-service-tunnel-acceptance-evidence.sh` and
  `check-portable-service-tunnel-consumer.sh` were syntax-checked and their new
  logic exercised through extracted probes, but not run end to end: both need
  external fixtures or two pinned network revisions.
- `check-runtime-boundaries.sh` now requires `cargo metadata --locked` (0.03 s) for
  the manifest rules and fails closed when it cannot enumerate.
- The equality direction means removing a holder's Tokio dependency requires
  deleting its table row in the same change. That is intended.

## Roadmap disposition

563 is **closed**. Plans 564–568 remain registered.

## Handoff notes

- The Tokio table is the record of which crates may own a runtime. Adding a holder
  is a trust-zone decision, not a build fix; the table's rationale column is why.
- Do not merge the vector checkers for tidiness. They share no rule, and the merge
  would move four entry points without deleting a check.
