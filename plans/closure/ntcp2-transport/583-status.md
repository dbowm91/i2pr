# Plan 583 closure — NTCP2 is the first transport

**Status: closed — `passed-dual-address-ntcp2-lookup-answered-with-databasestore`.** Capability. ADR 0049. One authorized run handed a RouterInfo lookup to a public peer on NTCP2, and that peer returned DatabaseStore. The peer also publishes SSU2. The admitted set contained no dialable NTCP2-only router. This does not advertise NTCP2 and does not close Plan 435, Plan 574, or Plan 577.

- Plan: `plans/implementation/ntcp2-transport/583-ntcp2-is-the-first-transport.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Evidence: `docs/operations/public-trial/ntcp2-first-2026-12-09.txt`
- Commits: `a4a5b43e` (NTCP2-preferred delivery), `30b3309f` (evidence and the dual-address acceptance)

## What the run showed

The trial file kept `publish_bound_address` false. The process started 2026-12-09T04:51:06Z and logged `transition=public_ntcp2_address_installed` for the declared external host. It did not publish the NAT bind.

At 2026-12-09T04:51:22.729Z the participant lookup was handed to an NTCP2 session: `transport=ntcp2`, peer prefix `0012fc6e`, target prefix `0066d13a`, message id `4195516143`. At 2026-12-09T04:51:23.013Z that peer returned DatabaseStore, about 283 ms later. The same peer's stored RouterInfo contains both an NTCP2 address and a direct SSU2 address. SSU2 acknowledgements in the window were peer prefixes `0a2fbb22` (04:51:07Z) and `18dab25d` (05:01:37Z), not `0012fc6e`.

Every 15-second NTCP2 snapshot logged `validated_peer_records=76` and `ntcp2_only_routers=0`. Admission logged `skipped_no_ntcp2=1` for the one record with no dialable host. The SSU2 pool logged `skipped_no_ssu2=0` on every tick, because that counter still only counts selected floodfills and every selected floodfill had direct SSU2. The dial loop therefore had no NTCP2-only peer to attempt. That count is a diagnostic. It does not decide the run. A peer that publishes both transports is the ordinary peer, and the answered NTCP2 lookup is the pass.

Publication of this router's own record was accepted once (`floodfill_prefix=20ba3fe7`) and acknowledged. No inbound NTCP2 I2NP arrived before shutdown. That fact belongs to Plan 584, which this record does not close.

SIGTERM after the 720-second window. The log ends with `router shutdown cleanly`. TCP and UDP 17654 were free afterward. `shutdown=1`. No second router was started.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| Public peer that publishes NTCP2 | `peer_scope=public`, `peer_hash_prefix=0012fc6e` |
| Lookup sent on NTCP2 | `lookup_transport=ntcp2` |
| Peer returned DatabaseStore or DatabaseSearchReply, or ACKed the id | `lookup_reply=DatabaseStore`, `lookup_message_id=4195516143`, `lookup_acked=0` |
| Dual-address peer still receives the lookup on NTCP2 | `dual_address_lookup=1`, `answering_peer_publishes_ssu2=1`, `lookup_peer_ssu2_session=0`; SSU2 acks were `0a2fbb22` and `18dab25d` |
| SSU2 pool counter unchanged | `skipped_no_ssu2_unchanged=1`; live counter stayed 0 |
| No dialable NTCP2-only router is not a failed lookup | `ntcp2_only_routers=0`, `admitted_ntcp2_peers=76`, `skipped_no_ntcp2=1` |
| LAN host not published | `published_lan_host=0`; log form was the declared external host |
| No caps=f | `local_caps_f=0` |
| Peer from the netdb | `hardcoded_peer=0` |
| No second router | `second_router=0` |
| Clean shutdown | `shutdown=1` |
| Plan 435, Plan 574, and Plan 577 not closed | this record does not close them |

## Verification

Local, this working tree. Not CI. The live command was manual:

```text
target/debug/i2pr run --config docs/operations/public-trial/i2pr.toml
```

Window 2026-12-09T04:51:06Z through 2026-12-09T05:03:20Z. The workspace floor in `AGENTS.md` was not run.

| Command | Result |
| --- | --- |
| `bash scripts/check-public-join-ntcp2-first-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-ntcp2-first-evidence.sh docs/operations/public-trial/ntcp2-first-2026-12-09.txt` | exit 0 |

## Unblock audit

Plan 585 lists Plan 583 as the live-run wait. That wait is over. Plan 585 stays registered. Plan 584 stays registered: this window had no inbound NTCP2 I2NP. Plan 586 still waits on Plan 585. Plan 588 still waits on Plan 584. Plan 435 stays blocked. Plan 574 stays registered. Plan 577 stays blocked at `peer-test-not-confirmed`. Nothing is advertised.

## What this plan does not claim

One process, on one run, completed one NTCP2 participant lookup that a dual-address public peer answered with DatabaseStore. The admitted netdb had no dialable NTCP2-only router. This is not NTCP2 advertisement, not Plan 435's two-family qualification, not Plan 574's join demonstration, not Plan 577's confirming peer test, and not Plan 584's inbound session.

## Findings

None at critical or high. Medium: a 12-minute window produced no inbound NTCP2 message after the RouterInfo publication was acknowledged. Plan 584 still owns that gate.
