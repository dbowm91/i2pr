# Plan 566 — test harness consolidation

**Closure record.** The plan of record is
`plans/implementation/code-quality/566-test-harness-consolidation.md`.
This record is the authority on what the plan closed, what it did not, and on
what the evidence is. `b0ea1580` marked the plan closed and refreshed one
predecessor digest. That refresh was one-sided. This record replaces that
account: the four byte-pinned guards are restored, and the one-sided refresh
is reverted.

## Status

Plan 566 is **closed**. Shared scanners and fixture helpers landed for every
unpinned integration test. The twin deletion that survived is the unpinned
introducer-gate arms. Weak `contains("false")` probes were tightened only in
files that are not byte-pinned. Edits that moved a predecessor digest were
restored rather than re-hashed.

## What the plan closed

- **WP0 — pin census, with one gap.** Every raw byte pin the comment-hygiene
  checker exempts lives under `crates/i2pr-daemon/tests/*.rs`, and that set is
  `scripts/check-comment-hygiene.py`'s `PINNED_FILES`. A second style of pin,
  the `PINNED` tuple in `peer_pool_fallback_boundary.rs`, names
  `version_floor_boundary.rs` and was not in that set. See Findings.
- **WP1 — fixtures, amended.** `d17916f1` removed 22 integration-test copies
  of `temp_data_dir` (net −156). The helper lives in
  `crates/i2pr-daemon/tests/support/fixtures.rs`, included by `#[path]`.
  `ephemeral_destination` has one definition, in that same module.
  `service_tunnel_spec` was not extracted. Both helpers carry `i2pr-client` or
  `i2pr-service-tunnels` types, and `i2pr-testkit`'s dependency allowlist does
  not include those crates. Widening the allowlist is a trust-boundary change
  this polish plan does not make. Acceptance criterion 5 is amended: the
  testkit gains no helper.
- **WP2 — one boundary scanner for unpinned tests.** `df23534f` added
  `crates/i2pr-daemon/tests/support/boundary_scan.rs` and included it by
  `#[path]` (39 files, +397/−5458, net −5061). Thirty-six test binaries
  include it. The seventeen daemon tests that still define `strip_comments`
  are all in `PINNED_FILES` and were left alone. `i2pr-transport-ssu2`'s
  `profile_boundary.rs` keeps its own scanner: a path include of the daemon
  test support module would cross a crate boundary the support split does not
  own.
- **WP3 — one unpinned twin deleted.** `f61f08e9` removed the introducer-gate
  arms from `ssu2_reachability_contradiction_boundary.rs`. The same assertion
  remains in `ssu2_peer_test_verdict_boundary.rs`. The scanner self-test
  deletion in `exploratory_driver_boundary.rs` is **reverted**: that file is
  byte-pinned (`PLAN505_GUARD`, `3a0efb877ad7…`), and deleting 42 lines moved
  the digest. The same self-test also lives in `version_floor_boundary.rs`.
  Both copies stay. Owner checks that share helper text and pin different
  modules were not treated as twins.
- **WP4 — longer default-off fragments, unpinned files only.** Seven guards
  now require the body fragment `\n    false\n` instead of any `false`
  substring: `peer_pool_boundary`, `peer_test_role_boundary`,
  `router_info_publication_address_boundary`,
  `ssu2_introducer_advertisement_boundary`,
  `ssu2_introducer_publication_boundary`, `ssu2_introducer_request_boundary`,
  and `ssu2_only_reachability_boundary`. The `squeeze(...) == "false"` and
  `trim() == "false"` edits in `089f5e3d` sat inside byte-pinned files and are
  **reverted**.
- **WP5 — CONTRIBUTING.** The test-support paragraph says deterministic
  fixtures that the allowlist permits live in `i2pr-testkit`, and source
  scanners live in `tests/support/` and are included by path.

## Implementation commits

| Commit | What it is |
| --- | --- |
| `df23534f` | Shared `boundary_scan` and the first `fixtures` module. 39 files, net −5061 |
| `d17916f1` | One `temp_data_dir` for the integration tests. 22 files, net −156 |
| `f61f08e9` | Unpinned twin deletion, seven `\n    false\n` probes, `CONTRIBUTING.md`, and the pinned-file self-test deletion that this closure reverts. The transit-error typing in the same commit is Plan 568's |
| `089f5e3d` | Exact default-body probes inside three byte-pinned guards. Reverted here |
| `b0ea1580` | Premature close-out. Refreshed only `ssu2_only_reachability_boundary`'s Plan 546 digest and wrote the first closure. The digest refresh is reverted |
| (this correction) | Restore the four pinned guards, revert the one-sided digest, replace this record |

Test-source numstat that still stands: `df23534f` −5061, `d17916f1` −156, and
the unpinned part of `f61f08e9` (+13/−91, the 42-line self-test deletion
excluded). **Net −5295 test lines**, above the 5,000-line acceptance floor.
`CONTRIBUTING.md` gained 8 lines and is not in that figure. `089f5e3d` was
+3/−3 and no longer stands.

The plan's registration snapshot (275 files, 235,723 lines) is not a clean
before-image: Plan 562's comment edits and later tests sit in the same
history. The acceptance figure is the commit-scoped numstat above. A later
count of `crates/*/tests/**/*.rs` is 277 files and 230,414 lines; that count
is not attributed to 566 alone.

## Twin map

| Deleted or kept | Surviving assertion | Why |
| --- | --- | --- |
| Deleted from `ssu2_reachability_contradiction_boundary`: `the_gate_stays_fail_closed`, `the_guard_reports_a_gate_that_is_not_fail_closed`, and the missing-item arm of `check_the_gate_stays_fail_closed` | `ssu2_peer_test_verdict_boundary` still has both tests and `check_the_gate_stays_fail_closed` (`if !firewalled`, `requests_refused_not_firewalled`) | The contradiction file is not a byte-pin target. The assertion is identical |
| Kept in `exploratory_driver_boundary`: `the_function_body_extractor_handles_nested_blocks_strings_and_a_trailing_item` | The same test in `version_floor_boundary` | Deleting the pinned copy moved `PLAN505_GUARD`. Both copies remain |

No other `*_boundary.rs` pair was a 1:1 duplicate of one assertion. Pairs that
share scanner text and pin different `OWNER_MODULE` sources were left intact.

## Requirement-to-evidence matrix

| # | Requirement | Evidence |
| --- | --- | --- |
| 1 | At least 5,000 test lines removed; the pass set changes only for the documented twin | Commit-scoped net −5295. The only removed tests are the two gate tests named above; the same names still run under `ssu2_peer_test_verdict_boundary` |
| 2 | One scanner and one fixture helper per compilation unit that can include `tests/support/` | `boundary_scan.rs` and `fixtures.rs`, 36 and 23 `#[path]` includes. Pinned files and the unit-test module in `service_tunnels.rs` cannot include that module |
| 3 | No pinned file stays edited; every pin that matched before the WP3/WP4 pin-moving edits matches again | The four restored files hash to `3a0efb877ad7…`, `ec7ddc4eebe6…`, `36bd51fb125c…`, and `4823f8f37e3c…`. A 103-pair census after the restore has one remaining mismatch, and it predates this plan (Findings) |
| 4 | Each tightened assertion fails on a mutated input | The seven surviving probes reject an absent item (`the_guard_reports_a_missing_named_item` and its equivalents). Four of them also rewrite the default body to `true` and require the rule to report it (`the_probe_fires_when_the_opt_in_defaults_on` in the peer-pool, peer-test, introducer-request, and SSU2-only guards) |
| 5 | `i2pr-testkit` gains no helper and no production dependency (amended) | No testkit diff. `CONTRIBUTING.md` states the allowlist reason |

## Verification

Local, on the tree after the pin restore. Not CI.

```text
cargo test --locked -p i2pr-daemon --test floodfill_statistic_accounting_boundary -- --test-threads=1
  32 passed
cargo test --locked -p i2pr-daemon --test lab_store_exchange_boundary -- --test-threads=1
  9 passed
cargo test --locked -p i2pr-daemon --test participation_release_boundary -- --test-threads=1
  15 passed
cargo test --locked -p i2pr-daemon --test peer_pool_fallback_boundary -- --test-threads=1
  11 passed, 1 failed: the_predecessors_evidence_is_untouched
  (version_floor_boundary.rs must stay byte-identical)
cargo test --locked -p i2pr-daemon --test service_tunnel_connect_client_product -- --test-threads=1
  7 passed
cargo test --locked -p i2pr-daemon --test ssu2_only_reachability_boundary -- --test-threads=1
  16 passed
cargo test --locked -p i2pr-daemon --test ssu2_relay_requester_lock_boundary -- --test-threads=1
  33 passed
cargo test --locked -p i2pr-daemon --test ssu2_relay_target_lock_boundary -- --test-threads=1
  29 passed
bash scripts/check-fixture-manifest.sh                              exit 0
bash scripts/check-ntcp2-vectors.sh                                 exit 0
bash scripts/check-ssu2-vectors.sh                                  exit 0
bash scripts/check-i2cp-vectors.sh                                  exit 0 (15 passed)
python3 scripts/check-plan-registry-drift.py                        exit 0 (390 rows)
python3 scripts/check-global-plan-number-uniqueness.py              exit 0
```

The first four daemon binaries ran in one `cargo test` invocation. Cargo's
default fail-fast stopped that invocation when `peer_pool_fallback_boundary`
failed, so the product test, the SSU2-only guard, and the two relay-lock
guards were run in a second invocation (exit 0).

Not run, local limitation: `cargo test --locked --workspace --all-targets -- --test-threads=1`
and `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`.
The correction does not change production code. The workspace suite would
still execute `peer_pool_fallback_boundary::the_predecessors_evidence_is_untouched`,
which fails for the reason in Findings.

## Compatibility

Integration-test binary names are unchanged. Two test functions no longer
exist inside `ssu2_reachability_contradiction_boundary`; the same names still
exist in `ssu2_peer_test_verdict_boundary`. No production API, config key, or
fixture byte moved. `Cargo.toml` and `Cargo.lock` were not edited.

## Security and contention

No production crate changed for this plan. `f61f08e9` also typed a transit
error for Plan 568; that change is not part of this closure. `i2pr-testkit`
did not gain a dependency. Scanners stayed out of the testkit. The restored
files are test oracles, not secrets. No listener, advertisement, or wire
default moved.

## Documentation

`CONTRIBUTING.md` carries the test-support paragraph. This record holds the
pin census, the twin map, and the line counts. The roadmap's §4, §7, and §12
already list 566 closed; 567 and 568 stay partial.

## Limitations

- Six `#[cfg(test)]` `temp_data_dir` copies remain in
  `crates/i2pr-daemon/src/service_tunnels.rs`. That module cannot include an
  integration-test support file.
- `service_tunnel_spec` was not extracted, for the allowlist reason above.
- Seventeen pinned daemon boundary files keep a local scanner so their bytes
  stay put. `i2pr-transport-ssu2/tests/profile_boundary.rs` keeps its own.
- The extractor self-test exists twice, because one copy is byte-pinned.
- The full workspace suite and workspace clippy were not re-run.
- `peer_pool_fallback_boundary::the_predecessors_evidence_is_untouched` fails.
  The failure is the version_floor digest below, not a restored pin.

## Findings by severity

### None that block the plan

No critical or high finding. The pin-moving WP3/WP4 edits are restored, and
the tests that assert those four digests pass.

### Medium — recorded, not fixed

`peer_pool_fallback_boundary.rs` pins `version_floor_boundary.rs` at
`4a84c7689575c4b64d420ccc503526e2a76ff3a7527f306a1ca95a68418faff9`. That digest
last matched at `6af68a8b`. Plan 562's comment rewrite (`e8891cc8`) moved it,
and `df23534f` moved it again, to `7f5d21a35f435196a30a92905da1418bb4844f9e82b8921c017f41ac2527cb5e`.
The constant lives in a file that is itself byte-pinned (`PLAN545_GUARD`), so
refreshing it re-hashes a pinned successor. Restoring `version_floor_boundary.rs`
to its pre-566 bytes would still not match `4a84c768…`, because Plan 562 had
already changed it, and restoring it through Plan 562 would put plan
provenance back into comments. The test
`the_predecessors_evidence_is_untouched` fails on that one path. No router
behaviour depends on the stale digest.

### Low — corrected in this close-out

`b0ea1580` refreshed `PLAN546_GUARD_SHA256` in
`ssu2_only_reachability_boundary.rs` and left the same predecessor stale in
`lab_store_exchange_boundary.rs`, and left the exploratory and relay pins
stale. The closure it wrote treated those pins as verified. The digest line
is back to `ec7ddc4eebe6…`, the four guards are back to their pinned bytes,
and `lab_store_exchange_boundary` (9 passed) agrees with
`ssu2_only_reachability_boundary` (16 passed).

## Roadmap disposition

566 is **closed**. The unblock audit found no registered plan that lists 566
as a hard or interface dependency. 567 and 568 are the parallel Wave 2 plans;
both remain open on their own remaining work, and neither becomes ready or
blocked because 566 closed. No registry row moved.

## Handoff notes

- Do not re-hash a predecessor digest to absorb a scanner or assertion edit.
  Restore the pinned file, or leave the edit unpinned.
- Do not delete `exploratory_driver_boundary`'s extractor self-test unless a
  plan retires `PLAN505_GUARD` on purpose. The `version_floor_boundary` copy
  is not a licence to move the pinned one.
- The version_floor digest gap is older than this plan. A repair that edits
  `peer_pool_fallback_boundary.rs` has to refresh every successor that pins
  that file, and those successors are the pinned set this plan refused to
  re-hash.
