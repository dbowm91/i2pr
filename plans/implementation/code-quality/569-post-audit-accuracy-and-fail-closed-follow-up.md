# 569 — post-audit accuracy and fail-closed follow-up

Status: registered

## Objective

Close the defects the 2026-12-08 audit of the code-quality program found in its own
apparatus: the comment-hygiene checker's vacuous pass on an empty enumeration, the
roadmap's stale state line, three outproxy request-path claims in the architecture
deep-dive, and the unrecorded partial state of 566 and 568. Correct closed records by
dated addendum only. Change no production code, guard assertion, capability, or pinned
byte.

## Why ready

562–565 are closed and their closures were audited against the tree. 566–568 remain
registered with committed partial work. Every defect is in a live document, a plan, or
one checker, and each has a reproduced line and command. No hard dependency and no ADR.

## Current implementation evidence

The audit is the evidence; each item was reproduced.

- `scripts/check-comment-hygiene.py:273` and `:282` enumerate Rust sources and
  `scripts/check-*` headers. `main:370` treats an empty enumeration as clean: a copy of
  the checker in a tree with no `crates/`, `tools/` or `fuzz/` prints
  `comment-hygiene: clean` and exits 0. This is the vacuous-pass class 563 closed for
  three other rules.
- `plans/subsystems/code-quality-roadmap.md:42` says "none is started" and `:122` says
  "closed 0", while `:76-79` mark 562–565 closed. `:107` predicts five Tokio holders;
  the tree and 563 have eight.
- `docs/architecture/i2pr-service-tunnels.md:682-687`, `:1045` and `:1148` say no
  request path consults the outproxy provider and that Plan 342 remains registered.
  `plans/registry.md:357` records Plan 342 as a scoped pass that wired all four request
  paths, and `open_client_route` is called at
  `crates/i2pr-daemon/src/service_tunnels_http.rs:488,1015` and
  `crates/i2pr-daemon/src/service_tunnels_socks5.rs:945`.
- `plans/closure/code-quality/564-status.md:35-37` and `plans/registry.md:585` say
  `AGENTS.md` still claims no HTTP/SOCKS handler consults the provider. Commit
  `0378e57c` replaced that bullet, and the replacement is true.
- 566 WP1 (`plans/implementation/code-quality/566-test-harness-consolidation.md:62`)
  targets `i2pr-testkit`. `temp_data_dir` is at
  `crates/i2pr-daemon/tests/support/fixtures.rs` for integration tests, six
  `#[cfg(test)]` copies remain in `crates/i2pr-daemon/src/service_tunnels.rs`, the five
  product tests still define `ephemeral_destination` locally, and `service_tunnel_spec`
  was not extracted.
- Commits `df23534f` and `d17916f1` (566 WP2/WP1) and `af45d892` (568 partial) are
  named in neither plan nor registry row.

## Invariants that must not regress

- No production code, wire, config default, listener, capability, `specs/support.toml`,
  `Cargo.toml`, `Cargo.lock`, fixture byte, or pinned-file digest changes.
- The checker's four rules and its accept set are unchanged; only the enumerability
  contract is added.
- A closed record is not rewritten: corrections are dated addenda appended after the
  existing text, leaving every existing line intact.
- No status token of a closed plan moves, and no open plan's work package is executed
  here.

## Scope

In: `scripts/check-comment-hygiene.py`; `plans/subsystems/code-quality-roadmap.md`;
`plans/registry.md`; `plans/implementation/code-quality/566-*.md` and `568-*.md`;
`plans/closure/code-quality/562-status.md`, `564-status.md` and `569-status.md`;
`docs/architecture/i2pr-service-tunnels.md`.

Out: production crates and tests, fixtures, the 566 and 568 work packages themselves,
and any other document.

## Required production changes

None.

## Work packages

1. **Fail closed on an empty enumeration.** Factor the two list checks into a predicate
   that raises when either list is empty; `main` already maps a raised error to exit 2.
   Add self-test arms for empty Rust, empty scripts, and the non-empty pass. Reproduce
   the empty-tree exit 2 from a copy outside the repository.
2. **Correct the roadmap state.** §4, §10, §12 and the §6 hard-edge sentence about
   comment-coupled guards; add the 569 row to §7. State that the completion definition's
   comment scope is Rust comments and guard-script headers, not every script body.
3. **Correct the outproxy claims.** Replace the three passages with the registry's
   current state: the option surface and all four request paths are wired and reachable
   through Streaming, the evidence is loopback-only, Plan 342 is a scoped pass, and Plan
   327 remains blocked on live-failover and restart evidence. Change no capability claim.
4. **Record the partial 566 and 568 work.** Add a dated Progress section to each plan.
   Amend 566 WP1 and acceptance criterion 5 with the reason already documented in
   `tests/support/fixtures.rs`: the testkit's dependency allowlist excludes the client
   and service-tunnel crates, and `temp_data_dir` stays with its daemon-test consumers.
   Name the commits.
5. **Correct the closed records by addendum.** Append to 562 the empty-enumeration defect
   and the header-only scope, and correct the pinned-path count. Append to 564 the fact
   that `0378e57c` fixed the `AGENTS.md` bullet, that three deep-dive passages (not two)
   remained, and that `i2pr-service-tunnels.md:1148` is a different false claim. Correct
   the 564 registry row.
6. **Close out.** Write `plans/closure/code-quality/569-status.md` with the
   requirement-to-evidence matrix, update the registry and the roadmap rows, and run the
   unblock audit.

## Failure, cancellation, restart, contention

Each correction is a separate file and independently revertible. The checker change is
confined to the enumeration predicate and its self-test. If a sentence's current state
cannot be restated without a capability claim, record the passage as a finding instead of
guessing.

## Compatibility and migration

No interface, delegation, or status-token change. The registry's 564 row and the roadmap
become the live correction pointers; the closed records keep their text and gain an
addendum.

## Required tests

- `python3 scripts/check-comment-hygiene.py --self-test` and the live scan.
- The empty-tree negative control: exit 2, not "clean".
- `check-doc-paths.py`, `check-skill-claims.py`, `check-tooling-inventory.py`,
  `check-plan-registry-drift.py`, `check-global-plan-number-uniqueness.py` and
  `check-comment-hygiene.py`.
- `cargo fmt --all --check` (no Rust changes expected).

## Exact verification commands

```text
python3 scripts/check-comment-hygiene.py --self-test
python3 scripts/check-comment-hygiene.py
python3 scripts/check-doc-paths.py
python3 scripts/check-skill-claims.py
python3 scripts/check-tooling-inventory.py
python3 scripts/check-plan-registry-drift.py
python3 scripts/check-global-plan-number-uniqueness.py
cargo fmt --all --check
```

## Documentation updates

The files named in Scope. No new checker and no new floor entry, so no inventory count
changes.

## Acceptance criteria

1. An empty enumeration exits 2 with a message naming the missing list, proved from a copy
   outside the repository.
2. `code-quality-roadmap.md` reports the same state in §4, §7 and §12, and the Tokio
   holder count matches the tree.
3. The three outproxy passages state the registry's current position and add no capability
   claim.
4. 566 and 568 each carry a dated progress section naming their commits and the amended
   WP1 reason; the registry rows say they are partial.
5. 562 and 564 carry appended corrections; no existing line in either record changed.
6. Every checker in the verification list exits 0.

## Stop conditions

Stop if a correction would require changing a closed record's existing text, a guard rule,
a pinned byte, or a capability claim. Record the item as an open finding instead.

## Closure evidence required

The before/after checker output for the empty tree; the diffstat per record; the three
corrected passages; the two progress sections; the checker and inventory runs; the commit
range.

## Handoff notes

The registry and these addenda are the correction pointers; do not rewrite the 562 or 564
records. The checker's new predicate is enumerability, not a minimum file count, so a
renamed directory fails closed without a brittle threshold.
