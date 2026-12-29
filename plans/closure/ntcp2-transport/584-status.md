# Plan 584 closure — a public peer dials us on NTCP2

**Status: closed — `passed-a-public-peer-dials-us-on-ntcp2`.** Capability. ADR 0049. One authorized run accepted an inbound NTCP2 session from a public peer and forwarded one counted I2NP message on that session before shutdown was requested. This does not advertise NTCP2 and does not close Plan 435, Plan 574, Plan 577, or Plan 588.

- Plan: `plans/implementation/ntcp2-transport/584-a-public-peer-dials-us-on-ntcp2.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Evidence: `docs/operations/public-trial/ntcp2-inbound-2026-12-09.txt`
- Commit: `a4a5b43e` (the inbound promotion and the forwarded message name `direction`, the peer prefix, and the I2NP type). The live binary included that commit.

## What the run showed

The process used the public-trial file. `publish_bound_address` stayed false. The log records `transition=public_ntcp2_address_installed` and `form=declared-external`. It did not publish the NAT bind. No second router was started.

The process was up from 2026-12-09T05:27:40Z. At 05:27:53Z floodfill `20ba3fe7` accepted this router's record. At 05:28:27.517Z an inbound NTCP2 handshake reached `noise_authenticated`. The same link was promoted `direction=inbound`, `link_generation=6`, peer prefix `258303d4`. That generation is not one of the outbound promotions in the window. The inbound stages never wrote a SessionRequest. At 05:28:27.655Z the same link forwarded `i2np_type=ShortTunnelBuild` with `accepting=1`.

The peer also publishing SSU2 is not a reason to discard the session. This plan's pass is the inbound NTCP2 exchange. The local store at shutdown did not contain a file named for `258303d4`; the peer authenticated by dialing the published address after the record was stored.

Graceful shutdown was requested at 2026-12-09T05:33:38Z, after the message. The log then records `hard shutdown requested` and ends with `router shutdown cleanly`. The window is shorter than 30 minutes because the message was already logged. The 02:25Z drain handshake is a different process and is not this evidence. Transit participation stayed off, so the build message does not close Plan 588.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| Inbound session | `direction=inbound`; handshake stages are inbound and do not write SessionRequest |
| Noise completed on that link | `noise_authenticated=1` at 05:28:27.517Z, then promotion of `link_generation=6` |
| One counted I2NP type | `i2np_type=ShortTunnelBuild` |
| Public peer prefix | `peer_hash_prefix=258303d4`, `peer_scope=public` |
| Message before shutdown | `accepting=1`, `before_shutdown=1`; shutdown requested at 05:33:38Z |
| LAN host not published | `published_lan_host=0`; log form was the declared external host |
| No caps=f | `local_caps_f=0` |
| No second router | `second_router=0` |
| Clean shutdown | `shutdown=1` |
| Not the 02:25Z drain | this window starts 05:27:40Z |
| Not Plan 588 | transit participation stayed off; no forwarded TunnelData on a transit tunnel |

## Verification

Local, this working tree. Not CI. The live command was the public trial config. The workspace floor in `AGENTS.md` was not run.

| Command | Result |
| --- | --- |
| `bash scripts/check-public-join-ntcp2-inbound-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-ntcp2-inbound-evidence.sh docs/operations/public-trial/ntcp2-inbound-2026-12-09.txt` | exit 0 |
| `cargo test --locked -p i2pr-daemon --lib ntcp2_inbound -- --test-threads=1` | exit 0 |

## Unblock audit

Plan 588 lists Plan 584 as the live-run wait. That wait is over. Plan 588 stays registered: the live run may start, and a quiet window closes blocked. The ShortTunnelBuild in this window is not that pass. Plan 587 stays registered until the operator names a remote destination. Plan 435 stays blocked. Plan 574 stays registered. Plan 577 stays blocked at `peer-test-not-confirmed`. Nothing is advertised.

## What this plan does not claim

One public peer opened one inbound NTCP2 session and sent one ShortTunnelBuild before shutdown. This is not NTCP2 advertisement, not an accepted transit tunnel, and not a stream.

## Findings

None at critical or high. The peer's router record was not among the 77 files in the local store. The session is still the inbound dial this plan measures.
