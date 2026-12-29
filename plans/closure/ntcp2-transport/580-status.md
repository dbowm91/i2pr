# Plan 580 closure — public NTCP2 peers are dial candidates

**Status: closed — `passed-public-ntcp2-peers-are-dial-candidates`.** Capability. With `transport.ntcp2.public_dial` set, a reseeded router whose RouterInfo carries a qualified public NTCP2 address is admitted as an NTCP2 dial candidate. The acceptance evidence is the admission predicate on parsed fixtures only; this closure does not record a live dial.

- Plan: `plans/implementation/ntcp2-transport/580-public-ntcp2-peers-are-dial-candidates.md`
- Depends on: Plan 579 closed. Plan 570 SSU2 admission unchanged.
- Commits: none. The work is uncommitted in the working tree.

## What the plan closed

`admit_ntcp2_dial_targets` and `admit_ntcp2_dial_target` in `crates/i2pr-daemon/src/ssu2_admission.rs` apply beside Plan 570's SSU2 admission. A candidate needs a transport-parsable NTCP2 address on a globally routable host, production `netId` `2`, and `router.version` at least `0.9.62`. Loopback and RFC1918 hosts skip with `Ntcp2DialSkipReason::HostNotGloballyRoutable`. `public_dial` false skips with `Ntcp2DialSkipReason::DialNotGranted` and yields an empty list. The SSU2 pool still counts an NTCP2-only router as `skipped_no_ssu2` and does not dial it. `router.version` stays `0.9.62`. Nothing is advertised. Plan 435 stays blocked.

No TCP connect to a public host left the test process. The admitted fixtures use `8.8.8.8`, not loopback or RFC1918.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| Qualified public NTCP2 router admitted when `public_dial` is true | `a_dual_address_floodfill_is_admitted_by_both_families`; `an_ntcp2_only_floodfill_is_skipped_by_ssu2_and_admitted_by_ntcp2` |
| `public_dial` false admits nobody | `public_dial_false_admits_nobody` — `Err(Ntcp2DialSkipReason::DialNotGranted)` and empty `ntcp2.targets` |
| Private/RFC1918 NTCP2 host skipped | `a_private_ntcp2_host_is_skipped_by_public_admission` — `Err(Ntcp2DialSkipReason::HostNotGloballyRoutable)`; `ntcp2.skips.skipped_host_not_globally_routable == 1` |
| Documentation hosts are not globally routable | `documentation_hosts_are_not_globally_routable` — `203.0.113.10` is not admitted by `is_globally_routable_unicast` |
| NTCP2-only router skipped by SSU2 (`skipped_no_ssu2`) and admitted by NTCP2 | `an_ntcp2_only_floodfill_is_skipped_by_ssu2_and_admitted_by_ntcp2` — `ssu2.skipped_no_ssu2 == 1`, `ssu2.targets` empty; `ntcp2.targets == vec![hash]` |
| Dual-address router admitted by both families | `a_dual_address_floodfill_is_admitted_by_both_families` — SSU2 and NTCP2 both list the hash |
| Existing peer-pool and reseed boundary suites unchanged | `peer_pool` 17 passed; `public_join_reseed_boundary` 9 passed |

## Spec anchor

`specs/protocols/03-ntcp2.md` states:

> When `transport.ntcp2.public_dial` is set, outbound NTCP2 dial candidacy requires a transport-parsable NTCP2 address whose host is a globally routable unicast address, production `netId` `2` when present, and `router.version` at least at the same floodfill floor the SSU2 peer pool uses. **The SSU2 peer pool does not apply this predicate.** It admits only SSU2 dial targets and still counts a router with no qualified SSU2 address as `skipped_no_ssu2`. This rule does not assert protocol support or interoperability.

## Focused verification

Local, this working tree, `--locked` and `--test-threads=1`. Not CI. The `AGENTS.md` workspace floor was not run.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-daemon --test ntcp2_dial_admission -- --test-threads=1` | `test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| `cargo test --locked -p i2pr-daemon --test peer_pool -- --test-threads=1` | `test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| `cargo test --locked -p i2pr-daemon --test public_join_reseed_boundary -- --test-threads=1` | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |

## Unblock audit

Plan 582 depends on Plan 580 and Plan 581. Plan 581 is closing in the same pass. Plan 582 is being closed from an already-finished manual run. Plan 435 stays blocked. Plan 570's closure was not edited.

## What this plan does not claim

No live public NTCP2 dial. No interoperability. No support-inventory change. Admission on parsed RouterInfo fixtures is not session establishment.

## Findings

None at critical or high.