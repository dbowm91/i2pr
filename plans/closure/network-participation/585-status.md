# Plan 585 closure — an exploratory tunnel goes out on NTCP2

**Status: closed — `passed-exploratory-tunnel-first-hop-on-ntcp2`.** Capability. ADR 0049. One authorized run installed an exploratory tunnel whose first hop was sent on NTCP2 to a public peer that also publishes SSU2. Exploration stays off in the compiled default. This does not advertise NTCP2 and does not close Plan 435, Plan 574, Plan 577, or Plan 584.

- Plan: `plans/implementation/network-participation/585-an-exploratory-tunnel-goes-out-on-ntcp2.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Evidence: `docs/operations/public-trial/ntcp2-exploratory-2026-12-09.txt`
- Commit: `72616be3` (retry a build while the NTCP2 session is still dialing). The live binary included that commit.

## What the run showed

The process used the public-trial file plus an uncommitted overlay that set `netdb.routing_table_enabled`, `netdb.exploration_enabled`, and `netdb.trial_local_destination` for that process only. The compiled default for exploration stayed off. `publish_bound_address` stayed false. The log recorded `form=declared-external` and `transition=public_ntcp2_address_installed`.

The process started 2026-12-09T05:16:44Z. The first two outbound build attempts were `delivery_rejected` with `delivery_family=unobserved`, before any NTCP2 session existed. At 05:16:47.907Z peer `9ecf3154` completed `noise_authenticated` and received the participant lookup on NTCP2. At 05:16:49.142Z the exploratory build was emitted: `transport=ntcp2`, `peer_hash_prefix=9ecf3154`, `message_id=2091852371`. At 05:16:49.258Z the reply matched. At 05:16:49.261Z the tunnel was installed on NTCP2. The inbound half to the same peer was emitted at 05:16:49.398Z (`message_id=2933103034`) and installed at 05:16:49.514Z.

Peer `9ecf3154` was taken from the public NTCP2 admission set. That snapshot's `ntcp2_only_routers` was 0, so the peer publishes SSU2 as well. Admission logged `skipped_host_not_globally_routable=0`. No second router was started.

The in-process destination lane logged `trial destination lane refused to start` because a v2 identity record was passed to the older X25519 constructor (`padding length 96 != expected 320`). That defect is outside this plan. Plan 586 is not closed by this run.

SIGTERM at 2026-12-09T05:17:40Z. The log ends with `router shutdown cleanly`. TCP and UDP 17654 were free afterward.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| First hop on NTCP2 | `transport=ntcp2` |
| Tunnel installed | `tunnel_installed=1`; log `exploratory tunnel installed` at 05:16:49.261Z |
| Build accepted | `build_reply=accepted`; log `authenticated_reply_matched` |
| Public peer prefix | `peer_hash_prefix=9ecf3154`, `first_hop_prefix=9ecf3154`, `peer_scope=public` |
| Exploration stays default-off | `exploration_default=0`; the overlay set the flag for this process only |
| LAN host not published | `published_lan_host=0` |
| No caps=f | `local_caps_f=0` |
| No second router | `second_router=0` |
| Clean shutdown | `shutdown=1` |
| Peer that also publishes SSU2 counts | `ntcp2_only_routers=0` on the same process's admission snapshots |

## Verification

Local, this working tree. Not CI. The live command was manual, with the overlay beside `docs/operations/public-trial/i2pr.toml`. The workspace floor in `AGENTS.md` was not run.

| Command | Result |
| --- | --- |
| `bash scripts/check-public-join-ntcp2-exploratory-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-ntcp2-exploratory-evidence.sh docs/operations/public-trial/ntcp2-exploratory-2026-12-09.txt` | exit 0 |
| `cargo test --locked -p i2pr-daemon --test exploratory_driver_live -- --test-threads=1 version_gated_selection` | exit 0 |
| `cargo test --locked -p i2pr-daemon --test exploratory_driver_live -- --test-threads=1 the_counters_are_reachable` | exit 0 |

## Unblock audit

Plan 586 lists Plan 585 as the live-run wait. That wait is over. Plan 586 stays registered and may run. Plan 587 still waits on Plan 586. Plan 584 stays registered: this window had no inbound NTCP2 I2NP from a peer we did not dial. Plan 588 still waits on Plan 584. Plan 435 stays blocked. Plan 574 stays registered. Plan 577 stays blocked at `peer-test-not-confirmed`. Nothing is advertised.

## What this plan does not claim

One process installed one exploratory pair whose first hop was NTCP2, to a public peer that also publishes SSU2. This is not NTCP2 advertisement, not a destination LeaseSet, not a stream, and not an unsolicited transit tunnel.

## Findings

None at critical or high. The trial destination identity loader rejected a v2 record. That blocks Plan 586 until the loader reconstructs the v2 shape. It does not undo this tunnel.
