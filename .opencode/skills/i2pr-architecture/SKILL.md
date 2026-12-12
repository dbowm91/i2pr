---
name: i2pr-architecture
description: Navigate the i2pr Rust I2P router architecture documentation, ADRs, plans, specs, and source-tree ownership. Use when an agent is asked to find the canonical deep-dive for a crate, locate the ADR for a specific decision, understand why a boundary is enforced, follow a plan-of-record, or audit doc-vs-source drift. Also use when asked to update an existing architecture deep-dive or write a new one consistent with the rest of `docs/architecture/`.
---

# I2PR Architecture

The on-disk documentation surface and how to keep it in sync with the source
tree. Deep-dives live under `docs/architecture/`; drift audits under
`docs/architecture/audit/`.

Load this skill to:

- Find the deep-dive for a crate, the ADR for a decision, or a plan-of-record
- Register or close an implementation plan (`i2pr-planning` owns the lifecycle,
  `registry.md` mechanics, and closure-evidence rules)
- Know which doc is authoritative for a behavioral claim
- Audit doc-vs-source drift before editing, or write a deep-dive

For the M6 Java second-family boundary use
`plans/closure/mixed-router-interop/236-status.md` and
`docs/architecture/interop-apparatus.md`: the Java response path is
source-locked and closes at an observability gap, without claiming Router-A or
i2pr delivery.

## Documentation surface

```text
AGENTS.md                    # Repository guidelines (read first)
README.md                    # Status, build/test/lint, workspace layout
GUARDRAILS.md                # Non-negotiable engineering + security constraints
CONTRIBUTING.md              # Local quality checks, conventions

docs/
  architecture.md            # Top-level narrative (modular monolith, four planes)
  architecture/
    overview.md              # Crate graph, crate index, data-flow narrative
    dependency-graph.md      # Per-crate allowlist (script: check-dependency-direction.sh)
    tooling.md               # Scripts, fixtures, integration lanes, CI, fuzz
    interop-apparatus.md     # Closed NTCP2 interop apparatus (historical)
    i2pr-<crate>.md          # One per-crate deep-dive per crates/* member
    audit/                   # Dated doc-vs-source drift audits
  adr/                       # Architecture decision records
  security-model.md          # Memory hygiene, secret-bearing types, codec errors
  private-testnet.md         # Private testnet operation guidance
  protocol-support.md        # Generated from specs/support.toml

plans/                       # Plan-of-record + closure records (NNN-name.md, NNN-status.md)
specs/
  CONFORMANCE.md             # What counts as evidence
  IMPLEMENTATIONS.md         # Which router each spec claim is borrowed from
  SOURCES.md                 # Pin-locked upstream references
  support.toml               # Machine-readable support inventory
  references/                # Per-protocol provenance notes
  protocols/                 # Per-protocol dossiers
```

## Authority hierarchy

When two documents disagree, the closure record and the executable test win.
Highest to lowest:

1. **Closure records**: `plans/closure/<subsystem>/NNN-status.md`, and the
   `passed-*` / `superseded-by-*` / `closed-for-progression-*` tokens they
   declare. Index: `plans/registry.md`; roadmaps:
   `plans/subsystems/<subsystem>-roadmap.md`.
2. **Executable tests** (`cargo test -p <crate>`, `bash scripts/check-*.sh`). A
   passing test is a passing contract.
3. **Static boundary scripts** under `scripts/`. Source of truth for
   non-negotiable invariants: fix the boundary, never weaken the script.
4. **ADR records** (`docs/adr/NNNN-name.md`). The decision token is binding.
5. **Per-crate deep-dives**. Authoritative for current state; may drift in detail.
6. **Per-plan narratives** (`plans/implementation/<subsystem>/NNN-name.md`).
   Historical context, not a live contract.
7. **`AGENTS.md`**: workspace conventions; does not override a closure record.
8. **`README.md`**: mirrors the closure record for top-level claims.

## Per-crate deep-dives

One deep-dive per `crates/*` member, named `docs/architecture/<crate>.md`;
`tools/i2pr-interop` is covered by `docs/architecture/tooling.md`. Derive the
set — never copy a count, because a copied count rots:

```text
cargo metadata --format-version 1 --no-deps
ls crates/
```

Every deep-dive follows one outline: Purpose, Module layout, Public surface,
Key contracts, Errors, Dependencies, Tests, Distinctive design choices,
Cross-references. `overview.md`'s crate index must link every member.

## ADRs

ADR tokens bind: `Accepted` records the decision, `Rejected` binds in the
opposite direction, `Superseded` binds with its replacement number. ADRs are
append-only — supersede, never rewrite.

Lookup: `ls docs/adr/`. The range is `0000`–`0044`. Numbers are
uniqueness-checked by `python3 scripts/check-adr-number-uniqueness.py`, with
fixtures in `tests/planning/test_adr_number_uniqueness.py`. Three duplicate
pairs are tolerated and ledger-linked — `0030`, `0032`, `0033` — so cite a
colliding ADR by full filename, never by number alone. The ledger is
`plans/global-number-collision-ledger.md`; renumbering an accepted ADR needs a
plan-of-record.

## Plan-of-record index

**Do not maintain a plan ledger here.** A ledger that used to live in this file
went roughly 90 plans stale while `plans/closure/` moved on. `plans/registry.md`
is the live index, maintained with the code; a copy can only rot.

Navigate in this order:

1. `plans/registry.md` — roadmaps, milestone authorities, ready plans,
   blockers, recent closures.
2. `plans/subsystems/<subsystem>-roadmap.md` — the workstream and its
   milestone table.
3. `plans/closure/<subsystem>/NNN-status.md` — **authoritative**. The declared
   token wins over this skill, `registry.md` prose, and `specs/support.toml`.
4. `plans/archive/legacy-flat-registry-2026-09-18.md` — pre-migration history
   for Plans 000-215.

There is no single "active plan": authority is milestone-keyed with parallel
lanes. Read the registry for the current value; never copy a token from here.

When opening a plan, pair a narrative with an explicit closure record the way
`plans/closure/destination-streaming/134-m6-recv-window-ack-ceiling-closure.md`
and `plans/closure/destination-streaming/134-status.md` do: the closure record
carries the status token, the focused checks, and the test list. See
`i2pr-planning` for the mechanics.

## Static boundary scripts (source of truth)

Fix the boundary; never weaken the script. **"In this table" is not "enforced
on CI"** — the disposition of every checker is in
`docs/architecture/tooling.md`, and the open holes are under "Known enforcement
gaps" below. Verify a script exists with `ls scripts/`; this table has carried
rows for deleted files before.

| Script | Catches |
| --- | --- |
| `scripts/check-dependency-direction.sh` | Crate-layer DAG violations. Every workspace member has an allowlist key, and `scripts/check-console-boundaries.sh` rule 7 fails when a member is added without one. |
| `scripts/check-runtime-boundaries.sh` | `unbounded_channel`, `tokio::*`/`std::net`/`std::fs` in transport/API/service crates, raw `JoinHandle`s, ownerless `tokio::spawn`. Normalises grouped `use` trees. |
| `scripts/check-global-plan-number-uniqueness.py` | Cross-subsystem implementation-plan number ownership. **Run with `python3`, not `bash`.** |
| `scripts/check-adr-number-uniqueness.py` | Duplicate ADR numbers, with the three-ledger-tolerated pairs as the only exception. |
| `scripts/check-java-source-lock-gating.sh` | Java source-lock tests stay `#[ignore]`-gated. CI-enforced, not in the `AGENTS.md` floor. |
| `scripts/check-fixture-manifest.sh` | I2NP fixture corpus drift. |
| `scripts/check-ntcp2-vectors.sh` | NTCP2 crypto vector corpus drift. |
| `scripts/check-ssu2-vectors.sh` | SSU2 v2 fixture corpus drift. |
| `scripts/check-i2cp-vectors.sh` | I2CP fixture corpus drift. |
| `scripts/check-ntcp2-interoperability.sh` | Forbidden artifacts in the synthetic private NTCP2 lane. |
| `scripts/check-constrained-host-lane-boundary.sh` | Constrained-host lane order. |
| `scripts/check-rootless-interop-boundary.sh` | Closed rootless lane (no `sudo`/`ip netns`/`nft`/`setcap`/`--privileged`/`--network host`). |
| `scripts/check-multipass-interop-boundary.sh` | Closed Multipass lane (no global `multipass purge`). |
| `scripts/check-sam-acceptance-evidence.sh` | SAM evidence integrity (no synthetic `passed` rows). |
| `scripts/check-ssu2-acceptance-evidence.sh` | SSU2 evidence integrity. |
| `scripts/check-i2cp-acceptance-evidence.sh` | I2CP evidence integrity. |
| `scripts/check-i2pcontrol-acceptance-evidence.sh` | Proposal 170 I2PControl evidence integrity. |
| `scripts/check-service-tunnel-boundaries.sh` | M10 runtime-neutral invariants — no Tokio/sockets in service-tunnels, no Garlic/I2NP, single pump, no unbounded channels, one entry point — plus the outproxy rules: the provider policy and daemon route owner may not name a clearnet socket/resolver/TLS client, load a plugin, or spawn a process. |
| `scripts/check-console-boundaries.sh` | Console invariants: `i2pr-console` has no `i2pr-*` dependency, names no `tokio`/`std::net`, opens no socket, reaches no router state outside `ControlClient`; rule 7 asserts dependency-map coverage. |
| `scripts/check-console-browser-security.sh` | Centralised CSP and hardening headers, no `Server` advertisement, no plaintext console password surviving config parse, no vendored third-party theme, bounded rendering. |
| `scripts/check-m11-transit-boundaries.sh` | M11 transit runtime-neutral invariants. |
| `scripts/check-m11-per-epoch-composition.sh` | M11 per-epoch tunnel composition. |
| `scripts/check-m11-transit-qualification-evidence.sh` | M11 one-family qualification evidence integrity. Floor, not CI. |
| `scripts/check-service-anonymity-boundaries.sh` | Anonymity boundary invariants (ADR 0029/0030). |
| `scripts/check-service-tunnel-acceptance-evidence.sh` | Plan 181/213/214/215 service-tunnel evidence integrity; no literal passes. |
| `scripts/check-exploratory-tunnel-evidence.sh` | Exploratory-tunnel evidence integrity through exit-code-gated helpers. |
| `scripts/check-netdb-tunnel-evidence.sh` | NetDB-over-tunnel evidence integrity. |
| `scripts/check-destination-tunnel-evidence.sh` | Destination-tunnel evidence integrity across local and mixed-router harnesses. |
| `scripts/check-streaming-tunnel-evidence.sh` | Streaming-tunnel evidence integrity across the i2pd and Java harnesses. |
| `scripts/check-m6-mixed-router-acceptance-evidence.sh` | M6 mixed-router evidence integrity: rejects `i2p.vmCommSystem=true`, obsolete keys, mutation of the verified Java cache, non-loopback reseed URLs, and `|| true`; holds the `pq` parser-tolerance invariants. |
| `scripts/check-m6-final-closure-evidence.sh` | Exact-head provenance, exact family pins, no blocked/failed/missing mandatory row. **Manual external workflow only** — cannot go green without the exact-pinned Java cache. Not a floor candidate. |
| `scripts/check-m12-floodfill-qualification-evidence.sh` | M12 floodfill qualification evidence integrity: guarded i2pd and Java matrix rows, exact pins, loopback bind, frozen attempt budgets; `--self-test` proves the gates. |
| `scripts/check-m12-floodfill-boundaries.sh` | M12 floodfill boundary invariants. Green, in the floor, with a passing `--self-test`. |
| `scripts/check-streaming-fingerprint-evidence.sh` | Takes a plan argument; not a zero-arg floor candidate. |
| `scripts/check-http-anonymity-evidence.sh` | Requires a Plan 308 evidence manifest that does not exist yet. Not a floor candidate. |

**Pruned, not live:** the Plan 099 harness reduction removed the old
`check-plan095-workflow.sh` CI guard and the Plan 095-098 harness test modules.
Do not link them as live commands.

### Known enforcement gaps

A green floor is not full coverage. Currently open:

- `scripts/check-runtime-boundaries.sh` globs `crates/` only, so
  `tools/i2pr-interop` is never scanned.
- Its Tokio-manifest rule is keyed on `^tokio[[:space:]]*=`, which does not
  match this repo's `tokio.workspace = true` style, so the "Tokio is confined
  to approved runtime/testkit manifests" allowlist cannot fire and is stale.

Both need a plan-of-record; the rule is still fix the boundary, never weaken
the script. Closed gaps stay closed — `i2pr-api` has its own runtime-boundary
section with grouped-import normalisation, `check-m12-floodfill-boundaries.sh`
is green and in the floor, and ADR numbers are uniqueness-checked. See
`AGENTS.md` → "Known checker gaps".

## Doc-vs-source audit pattern

1. Read the doc end-to-end.
2. Read every source file in the target crate, in parallel.
3. Read `crates/<crate>/Cargo.toml` for the dependency allowlist.
4. Compare claim to source, line by line. Common drift: wrong numeric
   constants (`MAX_*`, fixed sizes), wrong module/variant/function counts,
   wrong dependency names (`rsa` → `sad-rsa`), missing public types
   (cross-check `pub use` in `lib.rs`), missing modules (cross-check `mod`
   declarations), a missing crate row in `overview.md`, and stale script names.
5. Report STALE / MISSING / INCORRECT BOUNDS / WRONG LINKS / GOOD, each citing
   doc line vs source line.
6. Patch surgically in one commit, scoped to the highest-impact fixes.
7. Record remaining gaps in `docs/architecture/audit/YYYY-MM-DD-doc-audit.md`.

The 2026-08-27 audit is the canonical template. The script tables in
`overview.md` and `tooling.md` are the common drift points: re-check row counts
against `ls scripts/check-*.sh` after any new script lands.

## Writing or updating a deep-dive

1. **Header**: name, path, one-line purpose.
2. **Purpose**: what the crate owns, and what it must not own.
3. **Module layout**: table of module, file, line count, responsibility, key
   public types. Recompute counts with `wc -l` when editing.
4. **Public surface**: the actual `pub use` re-exports from `lib.rs`.
5. **Key contracts**: typed error enums, bound constants, ownership rules.
6. **Dependencies**: from `Cargo.toml` plus the
   `check-dependency-direction.sh` allowlist.
7. **Tests**: which test files live where; deterministic seeds; bounded
   negative paths.
8. **Distinctive design choices**: 5–10 items, one sentence each.
9. **Cross-references**: ADR numbers, plan numbers, related deep-dives.

When the source is correct and the doc is stale, patch surgically and note it in
the next audit. When the doc is structurally right but thin, add a follow-up
edit rather than rewriting it whole.

## Cross-references

This skill lives at `.opencode/skills/i2pr-architecture/`, so repo-root paths
need `../../../`, and sibling skill paths need `../`.

- `AGENTS.md`, `README.md`, `GUARDRAILS.md`, `CONTRIBUTING.md`
- `docs/architecture/overview.md`, `docs/architecture/dependency-graph.md`,
  `docs/architecture/tooling.md`, `docs/architecture/audit/`
- `docs/architecture/interop-apparatus.md` (closed NTCP2 lane)
- `specs/support.toml`, `specs/CONFORMANCE.md`
- `plans/registry.md`
- `../i2pr-local-dev/SKILL.md` (the local product skill)
- `../i2pr-planning/SKILL.md` (registry/roadmap/closure mechanics)
- `../i2pr-historical-lanes/SKILL.md` (closed NTCP2, rootless, Multipass lanes)
