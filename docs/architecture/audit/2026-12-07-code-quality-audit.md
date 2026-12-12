# Code-quality audit — 2026-12-07

Point-in-time assessment of repository legibility, duplication, documentation accuracy, and
agent-facing artifacts. This file records the measurements that justify the work; the plans
under `plans/implementation/code-quality/` are authoritative for what gets changed.

## Method

Read-only measurement at `HEAD = cc1efc37`: structure maps per crate, `grep` censuses,
a 10-line-window duplication hash over all Rust sources, and eight role-scoped audits
(daemon core, runtime/transports, tests, comments, top-level docs, skills, guard scripts,
library crates). No source file was modified. Every count below is reproducible from the
tree with the command named beside it.

## Baseline

| Measure | Value |
| --- | --- |
| Workspace members | 31 (30 under `crates/` + `tools/i2pr-interop`) |
| Rust files / lines | 705 / 621,525 |
| Comment-only lines | 97,933 (15.8% of Rust lines) |
| Comment lines naming plans, WPs, plan paths, or `§` | 7,515 in 593 of 705 files |
| Integration-test files / lines | 275 / 235,723 |
| `*_boundary.rs` files / lines | 56 / 53,030 |
| Files over 2,000 lines | 39 |
| `.expect()` / `.unwrap()` outside `#[cfg(test)]` | 469 / 24 |
| `check-*` scripts | 67 |
| Checker invocations in `ci.yml` / in the `AGENTS.md` floor | 54 / 70 |
| Skill files / lines | 13 / 2,675 (three historical skills account for 1,528) |

## Findings

Severity is about risk to the repository's own guarantees, not style preference.

### Guard scripts — high

| # | Finding | Evidence | Plan |
| --- | --- | --- | --- |
| G1 | The Tokio manifest rule is fail-open and has never fired | `scripts/check-runtime-boundaries.sh:32` matches `^(tokio|tokio-util)[[:space:]]*=`; every real manifest uses `tokio.workspace = true`. The Python pass repeats it at `:802`, and `:913` re-asserts the dead literal | 563 |
| G2 | `tools/` is never scanned for runtime leaks | `check-runtime-boundaries.sh:29` iterates `crates/*/Cargo.toml` only; `tools/i2pr-interop/Cargo.toml:24` holds Tokio | 563 |
| G3 | Eight scripts need bash 4+ but declare nothing; `AGENTS.md` lists seven | `declare -A`/`mapfile` at `check-fixture-manifest.sh:7`, `check-ntcp2-vectors.sh:9`, `check-ssu2-vectors.sh:9`, `check-i2cp-vectors.sh:9`, `check-streaming-tunnel-evidence.sh:66`, `check-java-source-lock-gating.sh:39`, `check-m11-per-epoch-composition.sh:942` (unlisted), plus the `<<'PY'`-in-`$()` construct at `check-service-tunnel-acceptance-evidence.sh:1683` | 563 |
| G4 | Empty globs can pass vacuously | `check-console-boundaries.sh:801,808,825,834,844` and `check-portable-service-tunnel-consumer.sh:70` swallow `find`/`grep` errors without `nullglob`; the fail-closed pattern to copy is `check-service-tunnel-boundaries.sh:222` | 563 |
| G5 | Self-tests assert that anchor literals exist, not that they match | `check-runtime-boundaries.sh:908-925` | 563 |
| G6 | Only 19 of 67 checkers have a mutation-grade `--self-test`; all `*-acceptance-evidence.sh` lanes lack one | census of `--self-test` entry points | 563 |

### Source comments — high for legibility

7,515 comment lines carry plan provenance (`Plan 351 added…`), plan sections (`Plan 212
§8`), work-package tags (`WP2`), or `plans/` paths. Examples: `java_tunnel_external.rs:1`
(a 60-line Plan 199/200 ledger), `service_tunnels.rs:4032` (`Plan 212 §8`), `service_product.rs:9`
(`Plan 209 §5`), `ssu2_runtime.rs:19` and ~80 inline tags. Six guard/test files pin plan text; one pins a comment string
and the rest pin attributes or identifiers, so only the comment site must be migrated first.
Plan 562.

### Duplication — high for review cost

- A 120-line `strip_comments` scanner is pasted into 51 boundary tests; a brace/string
  scanner into 45 (93 function definitions); `temp_data_dir` into 22;
  `ServiceTunnelSpec` literals appear 46 times across 28 files.
- `service_product.rs:552` re-implements `i2pr_proto::base32_encode`
  (`crates/i2pr-proto/src/common/base32.rs:190`).
- 3,004 ten-line blocks repeat in three or more files. Plans 566, 567.

### Size — high for review cost

| File | Lines | Worst construct |
| --- | --- | --- |
| `i2pr-daemon/src/service_tunnels.rs` | 12,336 | 60+ plan-tagged comments before line 850 |
| `i2pr-runtime/src/ssu2_runtime.rs` | 11,799 | 10 hand-rolled `WriteDatagram` arms |
| `i2pr-daemon/src/service_product.rs` | 10,502 | `provision_all_service_router_material` 1,021 lines |
| `i2pr-daemon/src/i2pcontrol_tunnels.rs` | 9,483 | `build_control_spec_with_filter_root` 1,657 lines |
| `i2pr-daemon/src/lib.rs` | 7,737 | `register_ssu2_service` 2,288 lines |

Plans 567 (daemon) and 568 (libraries).

### Documentation — high where it is false

| Doc | Claim | Reality |
| --- | --- | --- |
| `README.md:239` | 21 crates (20 + testkit) | 31 members |
| `README.md:241` | `i2pr-runtime` is the only Tokio owner | `i2pr-daemon`, `appd`, `apphost`, `app-fixture`, `interop` also carry Tokio |
| `CONTRIBUTING.md:160` | license not selected | MIT (`LICENSE`) |
| `AGENTS.md:106` | ADRs 0000–0035 | 0000–0044 |
| `AGENTS.md:231` | seven bash-4 checkers | eight; `check-m11-per-epoch-composition.sh` missing |
| `AGENTS.md:241-244` | failure at `~1667`/`1954` | heredoc is at `1683`; file is 1,978 lines |
| `AGENTS.md:106` | one deep-dive per workspace member | `tools/i2pr-interop` has none |
| `docs/architecture/i2pr-daemon.md:3-4` | two conflicting `**Size:**` lines | 77/134,855 and 79/135,808 |
| `docs/architecture/i2pr-runtime.md:52` | Tokio only in runtime + testkit | stale for the same reason as G1 |
| `docs/architecture/tooling.md:32` | 29 members / 28 crates | 31 / 30 |

Plan 564.

### Skills — high where they misdirect

| Skill | Claim | Reality |
| --- | --- | --- |
| `i2pr-planning/SKILL.md:198-199` | no ADR uniqueness checker; two `0030-*` records | checker exists (Plan 361); three tolerated pairs 0030/0032/0033; range 0000–0044 |
| `i2pr-architecture/SKILL.md:49,148,185` | ADRs 0000–0034; colliding-number table | 0000–0044 |
| `i2pr-architecture/SKILL.md:294,320` | `check-m12-floodfill-boundaries.sh` exits 1 / is broken | Plan 364 fixed it; `--self-test` passes |
| `i2pr-architecture/SKILL.md:264,311` | 22 allowlist keys for 22 members | 30 crates |
| `i2pr-local-dev/SKILL.md:48-105` | `active_plan=plan284` and a plan ledger | registry says none; violates the planning skill's own no-mirror rule |
| `i2pr-local-dev/SKILL.md:309` | no `i2pr-api` section; grouped `use` evades | Plan 362 closed both |

The three historical skills (NTCP2, Multipass, rootless) total 1,528 lines and describe one
closed lane; `AGENTS.md` already marks them archaeology-only. Plan 565.

### Library crates — medium

Sampled idiom defects in `i2pr-netdb`, `i2pr-client`, `i2pr-tunnel`, `i2pr-api`,
`i2pr-i2pcontrol`, `i2pr-service-tunnels`; details in Plan 568. Production panic surface
outside test modules is 469 `expect` + 24 `unwrap`, concentrated in `i2pr-daemon` (173),
`i2pr-transport` (64), `i2pr-transport-ssu2` (55), `i2pr-netdb` (35).

## Deliberate non-goals

- No wire, protocol, config-default, capability, or support-matrix change. `router.version`
  stays `0.9.62`; `specs/support.toml` keeps zero advertised surfaces.
- No guard rule is relaxed to make a refactor pass. Where a guard changes, the new form must
  assert at least as much and carry an inverted probe.
- No plan or ADR renumbering; no rewrite of accepted ADR text; no rewrite of closure records.
- No rewrite of protocol-constant comment tables, where the comments are the payload.
