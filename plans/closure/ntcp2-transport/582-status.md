# Plan 582 closure — a live peer answers on NTCP2 and on SSU2

**Status: closed — `passed-a-live-peer-answers-on-ntcp2-and-on-ssu2`.** Capability. ADR 0048. On one authorized run, the same process handed a RouterInfo lookup over NTCP2 to a public peer that answered with DatabaseStore, and handed a separate lookup over SSU2 to a public peer that ACKed before the unacked schedule exhausted. This does not advertise NTCP2 and does not close Plan 435 or Plan 574.

- Plan: `plans/implementation/ntcp2-transport/582-a-live-peer-answers-on-ntcp2-and-on-ssu2.md`
- ADR: `docs/adr/0048-either-transport-participation.md`
- Evidence: `docs/operations/public-trial/either-transport-2026-12-09.txt`
- Commits: none. The work is uncommitted in the working tree.

The README section `Measured on 2026-12-09` in `docs/operations/public-trial/README.md` and the tooling row for `scripts/check-public-join-either-transport-evidence.sh` in `docs/architecture/tooling.md` already document this run and checker. They were not edited for this closure.

## What the run showed

The trial file set `ssu2.external_ipv4` to `96.236.59.180`, with `publish_bound_address` false on both SSU2 and NTCP2. The socket bind follows the NAT path on this host and is not published. `qualification_profile = "controlled_loopback"` is only the existing parse gate that allows `public_dial`; `public_dial` is what admitted the peers. The process started 2026-12-09T00:43:13Z.

**NTCP2.** At 2026-12-09T00:43:28.907581Z the first NTCP2 session received a participant lookup handoff: `transport=ntcp2`, peer prefix `0012fc6e`, target prefix `0066d13a`, message id `4195516143`. At 2026-12-09T00:43:29.066754Z that peer returned a DatabaseStore (`note_ntcp2_participant_lookup_reply`). That logger emits only for the latched peer and does not correlate the message id. The reply arrived 159 ms after the handoff. Netdb records for prefix `0012fc6e` show a globally routable IPv6 host on the NTCP2 address, not a LAN bind.

**SSU2.** At 2026-12-09T00:44:44.031225Z the SSU2 session received a separate handoff: `transport=ssu2`, peer prefix `7b5e95d6`, target prefix `0012fc6e`, message id `1244270`, with UDP emission of that id. At 2026-12-09T00:44:44.166282Z: `outbound i2np acked transport=ssu2 peer_prefix=7b5e95d6 message_id=1244270` (135 ms). This process has no SSU2 `participant lookup reply` line for that exchange; acceptance is the ACK. Netdb records for prefix `7b5e95d6` show globally routable host `168.231.117.201` on SSU2. This SSU2 half is a new measurement on this binary in `either-transport-2026-12-09.txt`. It is not a reuse of `docs/operations/public-trial/peer-answer-2026-12-08.txt`, even though message id `1244270` is derived from the target hash and matches Plan 576's id on a different run.

Neither family counted a Noise handshake line, `ssu2_outbound_dial_established`, or a TCP accept as acceptance. Lookup ids `4195516143` and `1244270` differ. Peers came from the reseeded netdb; no hardcoded address was used. `local_caps_f=0`.

`ntcp2_published=0` and `published_lan_host=0` because both `publish_bound_address` keys are false and the publication owner withholds an NTCP2 address when the grant is false. The LAN bind is not a publishable host while that grant is false.

SIGTERM once at 2026-12-09T00:47:32Z. The log recorded graceful shutdown allowance 600s with four sessions. At 2026-12-09T00:57:32Z the allowance elapsed with three sessions remaining, then `router shutdown cleanly`. TCP and UDP `17654` were free afterward. `shutdown=1`.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| NTCP2 family: public peer scope | evidence `ntcp2_peer_scope=public`; peer `0012fc6e` publishes a globally routable IPv6 host in netdb |
| SSU2 family: public peer scope | evidence `ssu2_peer_scope=public`; peer `7b5e95d6` publishes host `168.231.117.201` in netdb |
| NTCP2 lookup id | `ntcp2_lookup_message_id=4195516143` |
| SSU2 lookup id | `ssu2_lookup_message_id=1244270` |
| NTCP2 peer hash prefix | `ntcp2_peer_hash_prefix=0012fc6e` |
| SSU2 peer hash prefix | `ssu2_peer_hash_prefix=7b5e95d6` |
| NTCP2 peer accepted via reply or ACK, not handshake | `ntcp2_peer_accepted=1`, `ntcp2_lookup_reply=DatabaseStore`, `ntcp2_lookup_acked=0`; no handshake counted as acceptance |
| SSU2 peer accepted via reply or ACK, not handshake | `ssu2_peer_accepted=1`, `ssu2_lookup_reply=none`, `ssu2_lookup_acked=1`; ACK at 135 ms; no `ssu2_outbound_dial_established` as oracle |
| Unpublished NTCP2 address | `ntcp2_published=0` |
| No published LAN host | `published_lan_host=0`; both families `publish_bound_address` false |
| Peers from the netdb | `hardcoded_peer=0` |
| Process exited and ports free | `shutdown=1`; TCP and UDP `17654` free after clean shutdown |
| Plan 435 not closed | this record does not close Plan 435 or claim two-family qualification |
| Plan 574 not closed | this record does not close Plan 574 or claim join demonstration |
| `caps=f` not set for a reply | `local_caps_f=0` |
| Distinct ids and families on one process | both `transport=ntcp2` and `transport=ssu2` handoffs in one run; ids differ |

## Verification

Local, this working tree. Not CI. The live command was manual:

```text
cargo run --locked -p i2pr-daemon --bin i2pr -- run --config docs/operations/public-trial/i2pr.toml
```

Started 2026-12-09T00:43:13Z. The outcome above is from that process only. It was not run again for this closure. The workspace floor in `AGENTS.md` was not run.

| Command | Result |
| --- | --- |
| `bash scripts/check-public-join-either-transport-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-either-transport-evidence.sh docs/operations/public-trial/either-transport-2026-12-09.txt` | exit 0 |
| `cargo test --locked -p i2pr-daemon --lib participant_lookup_latches_are_independent -- --test-threads=1` | exit 0 |
| `cargo test --locked -p i2pr-daemon --lib participant_lookup_message_ids_differ_between_transports -- --test-threads=1` | exit 0 |

## Unblock audit

No registered plan lists Plan 582 as a hard dependency. Plan 435 stays blocked. Plan 574 stays registered. Nothing is advertised.

## What this plan does not claim

One process, on one run, completed one NTCP2 participant lookup answered with DatabaseStore and one SSU2 participant lookup ACKed on the public I2P network. This is not NTCP2 advertisement, not Plan 435's two-family qualification matrix, not Plan 574's join demonstration, and not a support or interoperability claim. `router.version` stays `0.9.62`. The compiled default stays NTCP2-off. Plan 576's evidence file is not the SSU2 half of this closure.

## Findings

None at critical or high.