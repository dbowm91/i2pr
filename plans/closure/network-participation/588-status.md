# Plan 588 closure — an unsolicited transit tunnel arrives on NTCP2

**Status: blocked — `blocked-no-unsolicited-build`.** Capability. ADR 0049. One authorized 30-minute run opted transit participation on, published the external NTCP2 address, and received no inbound NTCP2 session. No unsolicited build was accepted and no tunnel cell was forwarded. This does not advertise NTCP2 and does not close Plan 435, Plan 574, or Plan 577.

- Plan: `plans/implementation/network-participation/588-an-unsolicited-transit-tunnel-arrives-on-ntcp2.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Evidence: none. A pass file would require `build_accepted=1` and `tunnel_data_forwarded=1`. This window has neither.
- Commit: `8c9d5cb6` (the sanitized-evidence checker). The live binary already logged an accepted build and a forwarded cell when those events occur. Neither line appeared.

## What the run showed

The process used the public-trial file plus an uncommitted overlay that set `[bandwidth] enabled` with positive inbound and outbound rates and `share_percent = 50`, and `[transit] participation = true` with `share_limit = 25`, `participating_tunnels = 4`, and `peer_participation_cap = 2`. Those limits are the existing defaults. Exploration and the trial destination stayed off, so this process did not build a tunnel of its own. `publish_bound_address` stayed false. The compiled default for participation stays off. No second router was started.

The process was up from 2026-12-09T05:58:49Z. The validated peer set was non-empty (`validated_peers=77`, `participation=claimable`). The log records `transition=public_ntcp2_address_installed` and, at 05:58:50Z, floodfill `20ba3fe7` accepted this router's record. The log does not contain `transit participation was requested but the validated peer set is empty` or `the transit data-plane owner was not installed`.

From startup through shutdown the log contains no `controlled NTCP2 inbound` handshake, no `direction=inbound` promotion, and no `unsolicited transit` line. Outbound NTCP2 handshakes in the same window are sessions this process dialed. They are not this plan.

SIGTERM at 2026-12-09T06:29:05Z, after 1800 seconds with `accepted=0` and `forwarded=0`. The log records `hard shutdown requested` and ends with `router shutdown cleanly`. TCP and UDP 17654 were free afterward.

The 05:28Z `ShortTunnelBuild` from peer `258303d4` is Plan 584. Transit participation was off on that process, and that message is not this window.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| Plan 584 has passed | closed earlier the same day; peer `258303d4` |
| Participation on for this run, default still off | overlay only; committed trial file unchanged; `participation_default` stays 0 |
| Inbound NTCP2 build we did not create | not observed |
| Build accepted | not observed |
| One TunnelData cell forwarded | not observed |
| No second router | none started |
| LAN host not published | log form was the declared external host |
| Quiet window | `blocked-no-unsolicited-build` |

## Verification

Local, this working tree. Not CI. The live command was the public trial file plus the uncommitted overlay. The workspace floor in `AGENTS.md` was not run.

| Command | Result |
| --- | --- |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` | exit 0 |

No pass evidence file was written. The checker rejects a file that lacks the accept and the forward.

## Unblock audit

Nothing unblocks. Plan 587 stays registered until the operator names a remote destination. Plan 435 stays blocked. Plan 574 stays registered. Plan 577 stays blocked at `peer-test-not-confirmed`. Plan 493 stays blocked. The next step is not a router we operate. Nothing is advertised.

## What this plan does not claim

Thirty minutes of a reachable published NTCP2 address produced no inbound session and no transit tunnel. This is not an accepted transit tunnel and not NTCP2 advertisement.

## Findings

None at critical or high. The network did not dial this process during the window. That is the blocker.

## Correction — 2026-12-12 (Plan 593)

The unblock audit above says "Plan 587 stays registered until the
operator names a remote destination." That sentence predates the reframe:
Plan 587 was rewritten at `e0cbe5ab` (2026-12-09) to the destination
subscriptions Java I2P 2.13.0 ships, and the registry records that the
library hardcodes neither destination. No operator-named destination is
part of Plan 587's run.

Nothing else in this record changes. The window's own result — no inbound
NTCP2 session, no accepted build, no forwarded cell — is what the
`blocked-no-unsolicited-build` status rests on, and that fact is not in
doubt.
