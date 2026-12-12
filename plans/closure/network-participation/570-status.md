# Plan 570 closure — reseeded floodfills are the join's first peers

**Status: closed — `passed-reseeded-public-floodfills-are-dial-candidates`.** Infrastructure. A verified SU3 bundle's floodfill RouterInfo with qualified public SSU2 is the peer-pool and publication candidate when `ssu2.public_dial` is set. No public socket was opened. This is not a public-network capability.

- Plan: `plans/implementation/network-participation/570-reseeded-floodfills-are-the-joins-first-peers.md`
- Commits: none. The work is uncommitted in the working tree at `HEAD 4b39b5f9`.

## What the plan closed

`fetch_online_reseed` ran whenever reseed was enabled and a source had a URL. It did not consult `netdb.min_router_infos` (default 50) or `netdb.min_floodfill_advertisers` (default 5). The peer pool and the publisher then treated a version-eligible floodfill as dialable whether or not it published SSU2.

The online fetch is now gated by `reseed_sparsity`. A disabled reseed does not call `fetch_online_reseed`. An enabled reseed fetches once when either threshold is unmet, and does not fetch when both are already met. One fetch that is sparse for both reasons increments both attempt counters. The counters are `reseed_skipped_sufficient`, `reseed_attempted_sparse_routers`, and `reseed_attempted_sparse_floodfills`.

After the existing version gate, `admit_ssu2_dial_targets` keeps a target only when the validated record carries a qualified SSU2 address and does not name a `netId` other than `"2"`. A missing `netId` stays admitted, so private-lab fixtures are unchanged. A present `netId` other than `"2"` is omitted and is not `skipped_no_ssu2`. Every remaining target with no `is_qualified_ssu2_address` increments `skipped_no_ssu2`. That counter is distinct from `Ssu2ServiceError::ControlledProfile`. The peer pool and the publisher both call this admission. The floodfill-then-empty fallback still decides on the version-gated set, before admission.

No configuration key was added. `public_dial`, the operator reseed sources, and the two NetDB thresholds are the authorities. `router.version` stays `0.9.62`. `specs/support.toml` gains no `advertised = true`.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| Four-record SU3 fixture: one public SSU2 floodfill, one NTCP2-only floodfill, one below `0.9.62`, one `netId` other than 2 | `crates/i2pr-daemon/tests/public_join_reseed.rs` ingests through `Bootstrap::run` |
| The qualified floodfill is the only pool candidate and the only publication target | same test: `planned.len() == 1` and the publication plan names that hash |
| NTCP2-only is a counted skip, not a profile refusal | `skipped_no_ssu2 == 1`; admission does not name `ControlledProfile` |
| `public_dial` true builds `Ssu2DialTarget::new_public` for the record's own endpoint and does not connect | `daemon_dial_target_for_profile` in the same test |
| `public_dial` false and `private_lan_qualification` refuse that literal | `Ssu2ServiceError::ControlledProfile` |
| Documentation `192.0.2.1` stays `NotPublicUnicast` | `a_documentation_range_literal_is_still_not_public_unicast` |
| Local `router.version` stays `0.9.62` | `the_controlled_router_version_stays_at_the_specification_floor` and the boundary rule |
| Fetch below either threshold, not at or above both, never when disabled | `reseed_sparsity_fetches_below_either_threshold_and_never_when_disabled` |
| Guard, one inverted probe per rule | `crates/i2pr-daemon/tests/public_join_reseed_boundary.rs`, 6 tests |
| No new key, no default flip | the production diff adds no config field; reseed and SSU2 stay default-off |

## Focused verification

Local, this working tree, `--locked` and `--test-threads=1`. Not CI.

| Command | Result |
| --- | --- |
| `cargo test -p i2pr-daemon --test public_join_reseed` | 3 passed |
| `cargo test -p i2pr-daemon --test public_join_reseed_boundary` | 6 passed |
| `cargo test -p i2pr-daemon --test peer_pool` | 17 passed |
| `cargo test -p i2pr-daemon --test router_info_publication` | 8 passed |
| `cargo test -p i2pr-daemon --test router_info_publication_retry` | 14 passed |
| `cargo test -p i2pr-daemon --test router_info_publication_off_loop` | 15 passed |
| `cargo test -p i2pr-daemon --lib bootstrap` | 19 passed |
| `cargo test -p i2pr-daemon --lib peer_pool` | 14 passed |
| `cargo test -p i2pr-runtime --lib ssu2_runtime` | 27 passed |
| `cargo fmt --all --check` | clean |

The workspace floor in `AGENTS.md` was not run. Acceptance here is the plan's own fixture, guard, and the suites those edits touch. No `--ignored` run. No public host.

## Unblock audit

Plan 571 listed Plan 570 as a hard dependency. That dependency is now closed. Plan 571 stays blocked: this tree has no operator-authorized public-egress host, and the ignored lane fails closed before any session (`plans/closure/network-participation/571-status.md`). It is not moved to ready.

Plan 572 does not depend on Plan 570 directly. It stays blocked on Plan 549, which is still registered, and on Plan 571, which did not pass. A blocked Plan 571 does not unblock Plan 572.

Plans 433, 435, 493, 494, and 548 stay with their recorded owners. ADR 0042 D1 still has no plan.

## What this plan does not claim

No interoperability row moved. The fixture address `8.8.8.8` was parsed into a dial target and was not dialed. An NTCP2-only population does not fall through to `select_version_gated_peers`, because the fallback still keys off the version-gated floodfill set before SSU2 admission. That is the plan's skip rule, recorded here so a later change does not treat it as an accidental narrowing.

## Findings

None at critical, high, or medium. One low observation: `the_pool_counts_a_peer_with_no_dialable_address` used to wait for a dial refusal. Admission now counts that peer as `skipped_no_ssu2` and starts no dial. The test asserts the skip. The peer is still not contacted.
