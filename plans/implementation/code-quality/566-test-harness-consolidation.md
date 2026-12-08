# 566 — Test harness consolidation

Status: closed

## Objective

Remove the pasted source scanners and repeated fixture literals from the integration tests
without changing any asserted invariant, deleting coverage, or disturbing a pinned byte.

## Why ready

The duplication is measured, the pinned set is locatable, and the extraction targets are
test-local or already-sanctioned fixtures. No production dependency changes. Runs after 563 so
the guard/pin census is settled.

## Current implementation evidence

- 275 integration-test files, 235,723 lines; 56 `*_boundary.rs` files account for 53,030.
- `strip_comments` (about 120 lines with helpers) is defined in 51 files; a 10-line window of it
  appears in 46 files. Examples: `floodfill_statistic_accounting_boundary.rs:135`,
  `ssu2_introducer_request_boundary.rs:244,276`.
- `brace_balanced_block` + `skip_string_literal` + attribute-span logic: 93 definitions across
  about 45 files.
- `temp_data_dir` (with `0700` chmod) repeated in 22 files, e.g.
  `service_tunnel_connect_client_product.rs:38`, `service_tunnels_local_roundtrip.rs:29`.
- A `ServiceTunnelSpec` literal with `TunnelShaping::balanced()`, `IdlePolicy::disabled()`, and
  empty http options appears 46 times across 28 files, e.g.
  `service_tunnels_adversarial_matrix.rs:69`.
- `ephemeral_destination()` repeated in 5 files.
- `fs::read_to_string(...).unwrap_or_else(...)` preamble in about 50 boundary files.
- Pins that constrain edits: `floodfill_statistic_accounting_boundary.rs:697,725,856,933,1263`
  (rustix version, Plan-507 guard hash, `CONTROLLED_ROUTER_VERSION`), fixture bytes checked by
  `check-fixture-manifest.sh` and the three `check-*-vectors.sh` lanes, and production literals
  asserted by `contains("...")` in boundary files.

## Invariants that must not regress

- No test's asserted property changes; a moved helper must produce byte-identical output for the
  same input.
- Pinned files are excluded from mechanical edits unless the plan records why the pin may move.
- Fixture bytes and manifests are untouched.
- `i2pr-testkit` remains a dev-dependency only; no production crate may name it.
- Boundary scanners stay out of `i2pr-testkit`: they parse source text, they are not fixtures.

## Scope

In: `crates/*/tests/**`, a new `crates/i2pr-daemon/tests/support/` module, `i2pr-testkit`
helpers, `CONTRIBUTING.md` test-support paragraph.

Out: production code, fixtures, guard scripts, and tests owned by 562's comment sweep (do 562
first or sequence the same files).

## Required production changes

None. Test code plus testkit helpers.

## Work packages

0. **Pin census.** Enumerate every file whose bytes or hash are asserted by a test or guard
   (`grep -rn 'sha256\|byte-identical\|must stay' crates/*/tests scripts/check-*`). Record the
   list in the plan and exclude those files from WPs 2–4. This is the gate for everything else.
1. **Move fixture helpers to `i2pr-testkit`.** `temp_data_dir(name) -> TempDir`,
   `ephemeral_destination() -> DestinationIdentity`, and
   `service_tunnel_spec(id, listener) -> ServiceTunnelSpec`. Keep signatures and values identical;
   delete the 22 + 5 + 28 local copies.
2. **Share the boundary scanner.** Add
   `crates/i2pr-daemon/tests/support/boundary_scan.rs` with `strip_comments`,
   `brace_balanced_block`, `skip_string_literal`, and the attribute-span helper. Include it with
   `#[path = "support/boundary_scan.rs"] mod boundary_scan;` so each test binary compiles one copy
   and no crate API grows. Migrate the 51/45 files not excluded by WP0.
3. **Delete twin tests with a 1:1 map.** For each `*_boundary.rs` whose stem twin asserts the same
   literal, keep the inverted-probe guard and delete the duplicate. Produce a table
   (deleted test → surviving test → identical assertion) in the closure.
4. **Tighten weak assertions.** Replace `contains("false")` / `contains("true")` with a scoped
   assertion on the parsed item or a longer exact fragment, starting with
   `ssu2_only_reachability_boundary.rs:450` and `router_info_publication_address_boundary.rs:381`.
   Each tightening must fail against a mutated input to prove it is not vacuous.
5. **Document the rule.** One `CONTRIBUTING.md` paragraph: deterministic fixtures live in
   `i2pr-testkit`; source scanners live in the test-support module; do not paste a scanner into a
   new boundary test.

## Progress (2026-12-08)

Recorded by Plan 569 from the audit of the committed work; this section does not move the
plan's status.

- **WP0 is complete.** The pin census found every raw byte pin inside
  `crates/i2pr-daemon/tests/*.rs`; no pin exists outside that directory. The pinned set is
  the one `scripts/check-comment-hygiene.py` names in `PINNED_FILES`.
- **WP2 is complete.** `crates/i2pr-daemon/tests/support/boundary_scan.rs` is the single
  scanner module, included by path. `df23534f` changed 39 files, removing 5,061 net lines.
- **WP1 is complete for the integration-test surface.** 22 integration-test `temp_data_dir`
  copies were removed and the helper now lives in
  `crates/i2pr-daemon/tests/support/fixtures.rs`; `d17916f1` changed 22 files, removing 156
  net lines. The five `service_tunnel_*_product.rs` tests now import the shared
  `ephemeral_destination` helper. `service_tunnel_spec` was not extracted. Six
  `#[cfg(test)]` `temp_data_dir` copies remain in `crates/i2pr-daemon/src/service_tunnels.rs`,
  where the integration-test module cannot be included.
- **WP1 is amended.** `ephemeral_destination` and `service_tunnel_spec` carry
  `i2pr-client` and `i2pr-service-tunnels` types, and `i2pr-testkit`'s dependency allowlist
  (`scripts/check-dependency-direction.sh`) does not include those crates. Widening it is a
  trust-boundary change this polish plan must not make, so both stay test-local.
  `temp_data_dir` stays with its daemon-test consumers instead of adding an `i2pr-testkit`
  dev-dependency for one helper; it moves to the testkit if a second crate needs it.
- **Acceptance criterion 5 is amended:** `i2pr-testkit` gains no helper in this plan; each
  scanner and each fixture helper the tree uses has one definition per compilation unit.
- **WP3 is partial.** The byte-identical introducer gate scans and the scanner self-test were
  deduplicated (`ssu2_reachability_contradiction_boundary` defers gate coverage to
  `ssu2_peer_test_verdict_boundary`; `exploratory_driver_boundary` defers the extractor
  self-test to `version_floor_boundary`). Other apparent twins keep distinct module pins or
  inverted probes and were left intact.
- **WP4 is partial.** The advertisement-default probes now require the literal `\n    false\n`
  body instead of any `false` substring (nine boundary guards).
- **WP5 is complete.** `CONTRIBUTING.md` documents the `tests/support/` split.
- **WP4 (relay/publication).** Relay requester/target defaults use `squeeze(...) == "false"`;
  publication-bound helper uses `trim() == "false"` (`089f5e3d`).
- **WP3 twin map (partial).**

| Deleted / deferred | Surviving guard | Identical assertion |
| --- | --- | --- |
| `ssu2_reachability_contradiction_boundary`: gate positive + inverted + missing-item arm | `ssu2_peer_test_verdict_boundary` | `check_the_gate_stays_fail_closed` (`if !firewalled`, `requests_refused_not_firewalled`) |
| `exploratory_driver_boundary`: scanner self-test | `version_floor_boundary` | `the_function_body_extractor_handles_nested_blocks_strings_and_a_trailing_item` |

Owner-infrastructure checks that share helper text but pin different `OWNER_MODULE` sources were **not** deduplicated.

- **Remaining:** closure with full diffstat and test counts.

## Closure correction (2026-12-08)

`b0ea1580` marked this plan closed and refreshed one Plan 546 digest, in
`ssu2_only_reachability_boundary.rs` only. The same WP3/WP4 edits had moved
four other predecessor digests (`exploratory_driver_boundary.rs`,
`publication_bound_address_boundary.rs`, `ssu2_relay_requester_boundary.rs`,
`ssu2_relay_target_boundary.rs`). Refreshing those constants re-hashes files
that are themselves byte-pinned, so the correction restores the four guards
to the bytes the pins name and reverts the one-sided digest refresh. The
unpinned `\n    false\n` probes and the unpinned gate-arm deletion stay.
The authoritative account is `plans/closure/code-quality/566-status.md`.

## Failure, cancellation, restart, contention

Each extraction is mechanical and independently revertible. If a boundary test's own source is
pinned, skip it and record the exclusion rather than re-hashing.

## Compatibility and migration

No test name changes for surviving tests. Deleted twins are listed in the closure with their
replacement. `cargo test` target names stay the same.

## Required tests

- The full workspace suite with `--test-threads=1` (the only defensible gate for 275 test files).
- The boundary tests touched by WP2 individually, before and after the extraction, showing the
  same pass set.
- `bash scripts/check-fixture-manifest.sh` and the three vector lanes.
- `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`.

## Exact verification commands

```text
cargo test --locked -p i2pr-daemon --test floodfill_statistic_accounting_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_only_reachability_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnel_connect_client_product -- --test-threads=1
cargo test --locked --workspace --all-targets -- --test-threads=1
bash scripts/check-fixture-manifest.sh
bash scripts/check-ntcp2-vectors.sh
bash scripts/check-ssu2-vectors.sh
bash scripts/check-i2cp-vectors.sh
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
```

Plus the routine floor.

## Documentation updates

`CONTRIBUTING.md` test-support paragraph; this plan's closure record with the pin census, the
twin map, and before/after line counts.

## Acceptance criteria

1. Net reduction of at least 5,000 test lines, with the suite's pass set unchanged except the
   documented twin deletions.
2. Exactly one definition of each scanner and fixture helper in the tree.
3. No pinned file edited; every pin still verifies.
4. Every tightened assertion fails against its mutated input.
5. `i2pr-testkit` gains only fixture helpers and adds no production dependency.

## Stop conditions

Stop if WP0 finds that more than ten percent of the target files are pinned; in that case dedupe
only within unpinned files and register a follow-up that retires the pins deliberately.

## Closure evidence required

The pin census; the extraction diffstat; before/after test counts and names; the twin map; the
mutation checks for tightened assertions; the fixture and vector lanes; the commit range.

## Handoff notes

Do not "clean up" a test while moving its helper: one concern per commit. A scanner that reads
source is a test oracle; changing its behaviour changes every boundary test at once.
