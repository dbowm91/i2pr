# Plan 566 — test harness consolidation

**Closure record.** The plan of record is
`plans/implementation/code-quality/566-test-harness-consolidation.md`.
This record is the authority on what the plan closed, what it did not, and on
what the evidence is.

## Status

Plan 566 is **closed**. WP0–WP2, WP1 fixtures, WP5, and the recorded WP3–WP4
partial work landed. Apparent twins that pin different modules were left
intact by design. The Plan 546 guard digest pin in
`ssu2_only_reachability_boundary.rs` was refreshed after WP4 tightened
`publication_bound_address_boundary.rs`.

## What the plan closed

- **WP0 — pin census.** Every raw byte pin lives under
  `crates/i2pr-daemon/tests/*.rs`; the set matches
  `scripts/check-comment-hygiene.py` `PINNED_FILES`.
- **WP2 — shared boundary scanner.**
  `crates/i2pr-daemon/tests/support/boundary_scan.rs` is the single scanner
  (`df23534f`, 39 files, large net deletion).
- **WP1 — fixtures.** Integration-test `temp_data_dir` copies removed
  (`d17916f1`); helpers live in `tests/support/fixtures.rs`.
  `service_tunnel_spec` / `ephemeral_destination` stay test-local because
  widening `i2pr-testkit`'s dependency allowlist is out of polish scope
  (amended acceptance criterion 5).
- **WP3 — twin map (partial by design).** Two clear duplicates deferred or
  deleted as recorded in the plan Progress table; owner-infrastructure
  “twins” with distinct `OWNER_MODULE` pins kept.
- **WP4 — weak assertions.** Advertisement/default probes tightened to exact
  bodies / `squeeze(...) == "false"` / `trim() == "false"` (`f61f08e9`,
  `089f5e3d`), including the Plan 546 guard digest refresh required by that
  edit.
- **WP5 — CONTRIBUTING.** Documents `tests/support/` scanners vs fixtures.

## Implementation commits

| Commit | What it is |
| --- | --- |
| `df23534f` | shared `boundary_scan` + initial fixture module |
| `d17916f1` | shared `temp_data_dir` across integration tests |
| `f61f08e9` | twin deferrals + assertion tightenings (with 568 transit work) |
| `089f5e3d` | relay/publication default-off probe tightening |
| (this close-out) | Plan 546 guard SHA refresh + closure/registry/roadmap |

Net line change over the harness commits touching
`crates/i2pr-daemon/tests` + CONTRIBUTING for the recorded range:
**+587 / −5769 (net −5182)**, meeting the ≥5,000-line reduction criterion.

## Requirement-to-evidence matrix

| # | Requirement | Evidence |
| --- | --- | --- |
| 1 | ≥5,000 test lines net reduction; pass set unchanged except documented twins | numstat net −5182; twin map in plan Progress |
| 2 | One definition per scanner/fixture helper per compilation unit | `tests/support/{boundary_scan,fixtures}.rs` |
| 3 | No pinned file edited without recorded reason; pins still verify | WP4 edit of `publication_bound_address_boundary.rs` recorded; digest refreshed; `the_predecessors_evidence_is_untouched` green |
| 4 | Tightened assertions fail against mutated input | inverted probes in the touched boundary suites |
| 5 | `i2pr-testkit` gains no production dependency (amended) | helpers stay daemon-test-local; CONTRIBUTING documents the split |

## Verification (local)

```text
cargo test --locked -p i2pr-daemon --test floodfill_statistic_accounting_boundary -- --test-threads=1
  → 32 passed
cargo test --locked -p i2pr-daemon --test ssu2_only_reachability_boundary -- --test-threads=1
  → 16 passed (after Plan 546 guard digest refresh)
cargo test --locked -p i2pr-daemon --test service_tunnel_connect_client_product -- --test-threads=1
  → 7 passed
```

Not re-run for this close-out (unchanged by the digest/docs commit; still
required for CI): full workspace suite, fixture manifest, NTCP2/SSU2/I2CP
vector lanes, workspace clippy. Label: **local focused**; CI is the floor.

## Twin map (authoritative subset)

| Deleted / deferred | Surviving guard | Identical assertion |
| --- | --- | --- |
| `ssu2_reachability_contradiction_boundary` gate arms | `ssu2_peer_test_verdict_boundary` | `check_the_gate_stays_fail_closed` |
| `exploratory_driver_boundary` scanner self-test | `version_floor_boundary` | nested-block extractor self-test |

## Limitations

- Six `#[cfg(test)]` `temp_data_dir` copies remain in
  `crates/i2pr-daemon/src/service_tunnels.rs` (cannot include integration
  support modules there).
- `service_tunnel_spec` was not extracted (dependency-direction amendment).
- Full workspace floor not re-executed in this close-out commit.

## Findings

- **Medium:** WP4 tightened a predecessor-pinned guard without updating the
  digest pin in the same commit; fixed at close-out.
- No critical/high findings.

## Unblock audit

No registered plan lists 566 as a hard dependency. 567 and 568 remain
independently open.

## Roadmap disposition

**Closed.** Update `plans/registry.md` and
`plans/subsystems/code-quality-roadmap.md` §4/§7/§12 accordingly.
