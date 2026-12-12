# Plan 576 closure — a public peer accepts the session and answers

**Status: closed — `passed-a-public-peer-accepts-the-session-and-answers`.** Capability. On one authorized run, a router taken from this host's reseeded netdb accepted the SSU2 data phase and answered the participant RouterInfo lookup. The same lookup was ACKed, so the unacked schedule stopped. This is not an R1 measurement, not an R2-public measurement, and not a support claim.

- Plan: `plans/implementation/network-participation/576-a-public-peer-accepts-the-session-and-answers.md`
- ADR: `docs/adr/0047-public-session-address.md`
- Evidence: `docs/operations/public-trial/peer-answer-2026-12-08.txt`
- Commits: none. The work is uncommitted in the working tree.

## What the run showed

The trial file set `external_ipv4` to `96.236.59.180`, the public IPv4 read from this host on 2026-12-08, with UDP bound on the LAN address and `publish_bound_address` false. At 2026-12-08T20:53:57Z the operator session address logged `form="declared-external"`. Reseed was skipped: 77 router records, 27 floodfill advertisers.

At 2026-12-08T20:55:27Z the peer pool's first successful public dial handed one RouterInfo lookup to that session. The log lines, in order, are:

- `participant lookup handed to session peer_prefix=7b5e95d6 target_prefix=0012fc6e message_id=1244270`
- `udp_emitted` with `i2np_message_ids=[1244270]`
- `outbound i2np acked peer_prefix=7b5e95d6 message_id=1244270` (143 ms later)
- `participant lookup reply peer_prefix=7b5e95d6 reply="DatabaseStore"` (twice, both from that peer)

The message id is the first four bytes of the target hash. There is no `outbound i2np retransmit exhausted` line for that id, and no session destroy of that peer before the reply. Earlier ACKs of message ids `678023345` and `4173378422` from peer prefix `0a2fbb22` are publication and peer-test traffic. They are not this oracle. The local `ssu2_outbound_dial_established` line is the send of SessionConfirmed and is not acceptance.

Reachability stayed `ObservedUnconfirmed` with only `local-configured-bind`. That does not retract the lookup answer. Several other pool dials in the same window failed. One dial established, and that dial is the one that was asked.

SIGTERM was sent after the reply. The process exited and UDP `17654` was unbound. The tee log does not contain the graceful-shutdown sentence: the pipeline reader had already been signaled, so that line had no reader. The socket table after exit is the shutdown evidence. `shutdown=1` records that the process is gone and the forwarded port is free.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| SessionConfirmed names the trial external address, not the LAN bind | log `operator session address form="declared-external"`; evidence `handshake_host_is_external=1`, `handshake_host_is_lan_bind=0` |
| The peer comes from the netdb | pool dial against the reseeded store (77 routers, 27 floodfills); `hardcoded_peer=0` |
| The asked peer answers with DatabaseStore or DatabaseSearchReply, or ACKs that lookup | both: `lookup_reply=DatabaseStore` and `lookup_acked=1` for message id `1244270`, peer prefix `7b5e95d6` |
| Five unacked retransmissions are a fail | `retransmit_schedule_exhausted=0`; the ACK arrived before a retransmission |
| Local SessionConfirmed is not acceptance | `local_established_counted_as_acceptance=0`; the evidence file does not contain that log name |
| R1 and R2-public were not measured | `r1_measured=0`, `r2_public_measured=0` |
| The process is not left bound to the forwarded port | process exited after SIGTERM; UDP `17654` unbound |
| Public IPv4 used for `external_ipv4` | `96.236.59.180`, named in the evidence file and in `docs/operations/public-trial/i2pr.toml` |

## Verification

Local, this working tree. Not CI. The live command was:

```text
cargo run --locked -p i2pr-daemon --bin i2pr -- run --config docs/operations/public-trial/i2pr.toml
```

Started 2026-12-08T20:53:34Z. The outcome above is from that process. The workspace floor in `AGENTS.md` was not run.

| Command | Result |
| --- | --- |
| `bash scripts/check-public-join-peer-answer-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-peer-answer-evidence.sh docs/operations/public-trial/peer-answer-2026-12-08.txt` | exit 0 |
| `python3 scripts/check-global-plan-number-uniqueness.py` | exit 0 |
| `python3 scripts/check-plan-registry-drift.py` | exit 0 (401 plan rows; 0 advertised) |
| `python3 scripts/check-doc-paths.py` | exit 0 |
| `python3 scripts/check-comment-hygiene.py` | exit 0 |

## Unblock audit

No registered plan lists Plan 576 as a hard dependency. Plan 574 stays registered. Its three facts are a separate closure, and this record does not write one. Plan 571 stays blocked at `session-not-measured`. Plan 572 stays blocked at `delivery-status-not-measured`. Plans 493 and 494 stay blocked. ADR 0042 D1 stays unimplemented. Nothing is advertised.

## What this plan does not claim

One peer answered one RouterInfo lookup on one run. The router did not measure a correlated self-lookup, a DeliveryStatus, a confirmed globally routable address, or floodfill behaviour. `router.version` stays `0.9.62`. NTCP2 stays off. `caps=f` was not set.

## Findings

None at critical or high.

Low: the graceful-shutdown sentence was not captured in the tee log, because the pipeline reader was signaled before the router. The process and the UDP bind were confirmed gone afterward.
