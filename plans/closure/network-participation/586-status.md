# Plan 586 closure — a destination LeaseSet returns over NTCP2

**Status: closed — `passed-destination-leaseset-returns-over-ntcp2`.** Capability. ADR 0049. One authorized run stored an in-process destination LeaseSet2 through an NTCP2 first hop and fetched it back from a different public floodfill. Floodfill participation, SAM, and I2CP stayed off. This does not advertise NTCP2 and does not close Plan 435, Plan 574, Plan 577, or Plan 584.

- Plan: `plans/implementation/network-participation/586-a-destination-leaseset-returns-over-ntcp2.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Evidence: `docs/operations/public-trial/ntcp2-leaseset-2026-12-09.txt`
- Commit: `5013f8f4` (retry the next NTCP2 peer and send the lookup again). The live binary included that commit.

## What the run showed

The process used the public-trial file plus an uncommitted overlay that set `netdb.routing_table_enabled`, `netdb.exploration_enabled`, and `netdb.trial_local_destination` for that process only. Exploration and the destination lane stay off in the compiled default. `publish_bound_address` stayed false. `[floodfill] enabled` stayed false. SAM and I2CP were not bound off loopback. No second router was started.

The process started 2026-12-09T05:47:22Z. Peer `a525c37a` authenticated on NTCP2. At 05:47:31.707Z the LeaseSet store was emitted: `first_hop_transport=ntcp2`, `first_hop_prefix=a525c37a`, `store_floodfill_prefix=a525c37a`. At 05:47:33.224Z the fetch completed: `fetch_floodfill_prefix=b95aca60`, `leaseset_hash_prefix=a2133502`. The two floodfill prefixes differ. The fetched prefix is the in-process destination that was stored. Peer `a525c37a` also publishes SSU2; the same process's admission snapshots kept `ntcp2_only_routers=0`.

Earlier attempts the same morning did not return the record. Both directions had reused one pair of message ids, so the inbound build was refused before it was logged. A five-second lookup was dropped and not sent again. Four unanswered or refused builds paused the trial coordinator. Those are the defects `5013f8f4` corrects. The passing run is the one after that commit.

SIGTERM at 2026-12-09T05:47:41Z, after the fetch line. The log records `hard shutdown requested` and ends with `router shutdown cleanly`.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| Store through an NTCP2 tunnel | `first_hop_transport=ntcp2`, `store_transport=ntcp2`, `leaseset_store=1` |
| Record returned | `leaseset_fetch=1`, `leaseset_returned=1` |
| Distinct floodfills | `store_floodfill_prefix=a525c37a`, `fetch_floodfill_prefix=b95aca60` |
| Destination prefix | `leaseset_hash_prefix=a2133502`, `destination_hash_prefix=a2133502`, `same_hash=1` |
| SAM and I2CP stay off the public path | `sam_listener=0`, `i2cp_listener=0`, `sam_public=0` |
| Local floodfill stays off | `floodfill_enabled=0` |
| No caps=f | `local_caps_f=0` |
| LAN host not published | `published_lan_host=0` |
| No second router | `second_router=0` |
| Clean shutdown | `shutdown=1` |
| Peer that also publishes SSU2 counts | store peer `a525c37a` is from the public NTCP2 set; `ntcp2_only_routers=0` |

## Verification

Local, this working tree. Not CI. The live command was manual, with the overlay beside `docs/operations/public-trial/i2pr.toml`. The workspace floor in `AGENTS.md` was not run.

| Command | Result |
| --- | --- |
| `bash scripts/check-public-join-ntcp2-leaseset-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-ntcp2-leaseset-evidence.sh docs/operations/public-trial/ntcp2-leaseset-2026-12-09.txt` | exit 0 |
| `cargo test --locked -p i2pr-daemon --lib trial_wire_ids_are_fresh_for_each_attempt -- --test-threads=1` | exit 0 |

## Unblock audit

Plan 587 lists Plan 586 as the live-run wait. That wait is over. Plan 587 stays registered: the far destination is one the operator names for the run, and this plan does not host or invent one. Plan 584 stays registered. Plan 588 still waits on Plan 584. Plan 435 stays blocked. Plan 574 stays registered. Plan 577 stays blocked at `peer-test-not-confirmed`. Nothing is advertised.

## What this plan does not claim

One process stored one in-process LeaseSet2 through an NTCP2 tunnel and read it back from a different public floodfill. This is not NTCP2 advertisement, not a stream, and not an unsolicited transit tunnel.

## Findings

None at critical or high. A peer that also publishes SSU2 carried both the store and the tunnel. An NTCP2-only peer was not required.
