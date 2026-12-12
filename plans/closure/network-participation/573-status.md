# Plan 573 closure — the public path publishes and grows sessions the way i2pd does

**Status: closed — `passed-public-path-waits-for-a-confirmed-address`.** Infrastructure. A globally routable handshake address against a non-routable bind is a candidate, a confirming peer test is what installs it, and the publisher does not send that record until the installed host is publishable. This is not an R1 lookup and not an R2 `DeliveryStatus`.

- Plan: `plans/implementation/network-participation/573-the-public-path-publishes-and-grows-sessions-like-i2pd.md`
- ADR: `docs/adr/0045-observed-address-publication.md`
- Commits: none. The work is uncommitted in the working tree.

## What the plan closed

The 2026-12-08 morning trial marked the router `Firewalled` because the handshake address differed from the RFC1918 bind, then the publisher dialed with `public_dial` forced off and slept 39 minutes after fifteen refusals. The pool offered the same failed peers again.

A globally routable observation against a bind that is not globally routable is now an external candidate. A disagreement inside one scope still records `FirewalledLikely`. With `ssu2.peer_test` set, `DirectReachabilityConfirmed` for that candidate installs a direct SSU2 address (observed host and port, `v=2`, static key, intro key). Caps are `B`, and `C` only while the introducer role is live, because the install gate refuses `supports_relay()` when the role is off. A firewalled peer-test result clears the direct host. `publish_bound_address` is not consulted for the observed host and is not flipped. `peer_test = false` installs nothing.

The publisher passes the operator's `ssu2.public_dial`. While the installed record has no publishable direct host, it waits on the 10-second initial interval and does not start the fifteen-target cycle. A globally routable host is publishable. A loopback or private host is publishable only when `publish_bound_address` is set. A failed dial is deferred until every other candidate inside the ceiling of 15 has been offered a dial. `Refused` and `Cancelled` are not deferred. `MAX_DIALS_PER_PERIOD` stays 2.

No new config key, crate, dependency, or listener. `router.version` stays `0.9.62`. NTCP2 stays off. Compiled defaults stay off. Floodfill stays off. `specs/support.toml` is unchanged.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| RFC1918 bind plus a global observation is not `Firewalled`; loopback disagreement still is | `note_observed_rfc1918_bind_and_global_observation_is_not_firewalled`, `note_observed_loopback_disagreement_stays_firewalled` |
| `peer_test = false` installs nothing; a confirmation installs the observed host with caps `B` and no `f`; a firewalled result installs no direct host | the three `note_observed_*peer_test*` runtime tests |
| Publisher dial argument is `public_dial`, not a literal `false` | `deliver_publication_attempt` and `the_guard_reports_a_literal_false_publication_dial` |
| Unpublishable record waits 10 seconds and does not use the 39-minute period until a real publication | `a_record_without_a_direct_address_waits_ten_seconds_and_then_returns_to_the_period` |
| A private host is not a publishable store unless `publish_bound_address` is set; `8.8.8.8` is | `a_direct_ssu2_host_and_port_are_a_direct_address` |
| A failed dial yields to unoffered candidates and is offered again once they have been; a refusal is not deferred | `a_failed_dial_yields_until_every_other_candidate_has_been_offered` |
| NAT comparison does not record `FirewalledLikely`; same-scope disagreement still does | `public_join_reseed_boundary.rs` |
| Trial config sets `peer_test` and does not set `publish_bound_address`, `advertise`, or floodfill | `docs/operations/public-trial/i2pr.toml` |

## Focused verification

Local, this working tree, `--locked` and `--test-threads=1`. Not CI.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | clean |
| `cargo test -p i2pr-runtime --lib note_observed` | 5 passed |
| `cargo test -p i2pr-transport-ssu2 --lib an_ordinary_mtu` | 1 passed |
| `cargo test -p i2pr-daemon --lib peer_pool` | 16 passed |
| `cargo test -p i2pr-daemon --test public_join_reseed --test public_join_reseed_boundary --test router_info_publication` | 3, 9, and 10 passed |
| Publication, reachability, peer-pool, and introducer suites named in the session | passed, including `ssu2_reachability_contradiction` (9), its boundary (21), `ssu2_observed_address` (5) and its boundary (15), `ssu2_peer_test_verdict` (10) and its boundary (23), `router_info_publication_refresh_boundary` (20), `router_info_publication_confirmation_boundary` (15) |
| `python3 scripts/check-global-plan-number-uniqueness.py` | passed |
| `python3 scripts/check-adr-number-uniqueness.py` | passed |
| `python3 scripts/check-plan-registry-drift.py` | passed |

The workspace floor in `AGENTS.md` was not run. Two boundary files were pointed at `router_info_publication_task.rs`, which is where the refresh and the acknowledgement already live. The rules still require the refresh before the re-date, and they still require `publication_owner.confirm(`.

## Trial observation

Local operator run of `docs/operations/public-trial/i2pr.toml`. Not an R1 or R2 pass. Reseed skipped: the store already held 77 routers and 27 floodfills.

The first start, 18:38:48Z–18:41:54Z, treated the startup record's bound host as publishable. It logged `Published` five times and `RefusedNoTarget` once, and it did not log `Firewalled`. That is the defect the publishable-host rule now refuses. The process was stopped and shut down cleanly.

The corrected start, 18:42:38Z–18:49:39Z, logged `waiting for a direct SSU2 address` 27 times, `Published` zero times, `DeliveryRefused` zero times, and `Firewalled` zero times. Reachability moved once, from `None` to `ObservedUnconfirmed`, with only `local-configured-bind`. The pool's last tick was `population_reads=14 dials_started=28`. It recorded 4 `Established` outcomes and 47 `Failed` outcomes. Two peer-test probes were sent, and one three-party test started as Alice at 18:45:38Z. No verdict was logged before shutdown. Shutdown logged `no transport sessions remain` and `router shutdown cleanly`.

## Unblock audit

Plan 573 does not unblock Plan 571, Plan 572, Plan 493, or Plan 494. Plan 571 stays blocked at `session-not-measured`. Plan 572 stays blocked at `delivery-status-not-measured` on Plan 549 and Plan 571. Plans 493 and 494 stay blocked. ADR 0042 D1 stays unimplemented. No registered plan listed Plan 573 as a hard dependency.

## What this plan does not claim

No DatabaseLookup was correlated. No `DeliveryStatus` was correlated. No floodfill capability was advertised. The live peer test did not confirm a globally routable host in this window, so the corrected trial sent no store.

## Findings

None at critical or high.

Medium: the first minutes of the trial published the startup record because any direct host counted as publishable, including the RFC1918 bind. The corrected rule refuses that host unless `publish_bound_address` is set. The corrected run sent no store.

Low: the plan text names caps `BC`. The installed caps are `B`, plus `C` only while the introducer role is live. The install gate refuses a relay claim the role is not making.

Low: four dials established and none remained at shutdown. The pool kept offering new peers. A confirming peer-test verdict was not observed.
