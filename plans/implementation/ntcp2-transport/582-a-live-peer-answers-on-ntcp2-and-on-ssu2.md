# Plan 582 — a live peer answers on NTCP2 and on SSU2

**Status:** registered.
**Subsystem:** ntcp2-transport. **Classification:** capability.
**Registered:** 2026-12-08.
**Depends on:** Plans 579, 580, and 581 closed. Plan 576 is the SSU2 oracle's shape and is not re-run as this plan's SSU2 evidence: the SSU2 exchange is measured again in this run, on this binary. Plan 435 stays blocked. Plan 574 stays registered. ADR 0048.
**Posture:** Public I2P, both transports. Each answering peer has a globally routable address and is reached over this host's public forward. The socket binds the address with the default route (`192.168.182.143` on this host). That bind is the NAT path. It is not a loopback test and it is not the private-LAN lab. Nodes on `192.168.182.0/24` are not the peers. `qualification_profile = "controlled_loopback"` is only the existing parse gate that allows `public_dial`.

## 1. Objective

On one authorized run, a public peer accepts an NTCP2 session and answers a RouterInfo DatabaseLookup, or ACKs that lookup, and the same process also completes one SSU2 participant exchange of the same kind.

The NTCP2 listener binds the address with the default route, the same NAT path SSU2 already uses. `publish_bound_address` stays false, so the published RouterInfo contains no NTCP2 host. The SSU2 handshake still names `ssu2.external_ipv4`. Both peers are on the public I2P network.

## 2. Why ready

After Plans 579–581 the process can listen, can choose a public NTCP2 peer from the netdb, and cannot publish the LAN address. Plan 576 showed the SSU2 half once, on an earlier binary. This plan requires both families from the binary that contains the NTCP2 dial.

The participant lookup today is a single latch, `PARTICIPANT_LOOKUP_ATTEMPTED`, spent on the first SSU2 session. An NTCP2 proof that reused that latch would either steal the SSU2 send or never send on NTCP2. This plan sends one lookup on an NTCP2 session and one on an SSU2 session. They are different I2NP ids.

## 3. Current implementation evidence

Plan 576's file `docs/operations/public-trial/peer-answer-2026-12-08.txt` is SSU2 only. The trial config has no NTCP2 block. Loopback NTCP2 replies (Plans 459 and 461) are not public-network evidence.

No evidence file for this plan exists.

## 4. Invariants

1. **Each family has its own exchange.** The evidence names `transport=ntcp2` and `transport=ssu2`, each with its own lookup id, peer-hash prefix, and reply or ACK.
2. **The peer accepted the data phase.** A Noise handshake, a TCP accept, or `ssu2_outbound_dial_established` is not the oracle. The oracle is a DatabaseStore or DatabaseSearchReply from the asked peer, or an ACK that retires that lookup id before the retransmit schedule is exhausted.
3. **The published record has no LAN NTCP2 host.** `published_lan_host=0` and `ntcp2_published=0` for this run.
4. **Peers come from the netdb.** One peer may answer both if it publishes both families. Two peers are acceptable. A hardcoded address is a stop.
5. **Missing environment fails.** The run is manual. A missing trial file or a busy TCP or UDP `17654` fails the start.
6. **Plan 435 stays open.** This file is not a two-family qualification matrix and does not set `advertised = true`.
7. **Both peers are public.** The evidence records `peer_scope=public` for each family. The checker rejects `peer_scope=loopback` and `peer_scope=private-lan`. A peer address in `192.168.182.0/24`, `127.0.0.0/8`, or any other non-routable range fails the file.

## 5. Scope

### 5.1 In scope

- The trial file gains a `[transport.ntcp2]` block: enabled, the existing `public_dial` parse gate, `public_dial = true`, `publish_bound_address = false`, listen port `17654`. The bind is the address with the default route. It is not loopback. The plan does not publish that bind. The peers are public routers from the reseeded netdb.
- A second participant lookup, on the NTCP2 session, with its own id. The existing SSU2 lookup stays.
- Log lines that name the family, the 8-character peer prefix, the lookup id, and `DatabaseStore`, `DatabaseSearchReply`, or `acked`.
- `scripts/check-public-join-either-transport-evidence.sh` with `--self-test`, and one sanitized evidence file.
- Graceful shutdown after both outcomes are known, or after either schedule is exhausted. An exhausted schedule fails that family.

### 5.2 Out of scope

- Publishing the NTCP2 address. Plan 581 built the form. This run does not grant publication.
- Inbound sessions initiated by a stranger as the oracle. The proof is our outbound lookup and the peer's answer.
- Java and i2pd matrix rows, both directions, which remain Plan 435.
- Closing Plan 574, 571, or 572.
- Hole punching.

### 5.3 Explicitly refused

- Counting a loopback NTCP2 fixture as the public peer.
- Reusing Plan 576's evidence file as this plan's SSU2 half.
- Setting `caps=f` or `advertised = true` so a peer will answer.
- Leaving the process bound to TCP or UDP `17654` after the outcome.

## 6. Required production changes

The one-shot SSU2 latch stays the SSU2 send. Add one NTCP2 send, attempted once, on the first NTCP2 session that admission selected and the handshake completed. A failed send does not consume the SSU2 latch, and a failed SSU2 send does not consume the NTCP2 send.

If the log cannot tell an NTCP2 ACK from silence, add the retirement line. Do not change the lookup body: RouterInfo, type 2, direct, from this router.

No new crate or dependency. No default flip.

## 7. Work packages

1. **WP1 — the second send.** One NTCP2 lookup, one SSU2 lookup, distinct ids, each latched on its own family.
2. **WP2 — the trial block.** Document the NTCP2 keys in `docs/operations/public-trial/README.md`. Do not start the router in this work package.
3. **WP3 — the checker.** `--self-test` accepts a fixture with both families and rejects handshake-only, LAN-published, SSU2-only, and NTCP2-only fixtures.
4. **WP4 — one run and shutdown.** SIGTERM. Confirm both ports are free.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** NTCP2 unanswered, SSU2 unanswered, and a published LAN host are separate failures. One family succeeding does not pass the plan.

**Cancellation.** SIGTERM drains. A second SIGTERM stops immediately.

**Restart.** One run. A defect in the NTCP2 lookup latch is fixed in this plan and the run is repeated once. A second unrelated failure stops.

**Contention.** TCP `17654` and UDP `17654` are the forwarded ports. A busy port fails the start.

## 9. Compatibility and migration

The trial file gains the NTCP2 block. A default config is unchanged. Existing trial netdb and identity stay.

## 10. Required tests

- An offline test that the two latches are independent.
- The checker's `--self-test`.
- The authorized run is manual and is not part of the routine floor.

## 11. Verification commands

```text
bash scripts/check-public-join-either-transport-evidence.sh --self-test
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
python3 scripts/check-doc-paths.py
```

The live command, labeled manual in the closure:

```text
cargo run --locked -p i2pr-daemon --bin i2pr -- run --config docs/operations/public-trial/i2pr.toml
```

## 12. Documentation

- The evidence file and the README note live under `docs/operations/public-trial/`.
- `docs/architecture/tooling.md` gains the checker row.
- No `specs/support.toml` change. The closure states that Plan 435 remains blocked.

## 13. Acceptance criteria

The evidence file shows `peer_scope=public` on both families, `ntcp2_peer_accepted=1` and `ssu2_peer_accepted=1`, each with a reply type or `lookup_acked=1`, distinct lookup ids, 8-character prefixes, `ntcp2_published=0`, and `published_lan_host=0`. The checker accepts it and rejects the false fixtures. The process has exited and both ports are free.

## 14. Stop conditions

- Plan 579, 580, or 581 is not closed.
- The only way to get an NTCP2 answer is to publish `192.168.182.143` or to set `caps=f`.
- Two unrelated live failures after one latch correction.
- Either peer is loopback, on `192.168.182.0/24`, or otherwise not globally routable.
- Any edit to the Plan 435, 553, 576, or 574 documents that would mark them passed from this file.

## 15. Closure evidence required

The matrix covers both families, both ids, both prefixes, the unpublished NTCP2 address, the shutdown, and the statement that Plan 435 and Plan 574 were not closed. Commands are labeled manual or local.

## 16. Handoff notes

Read the host's public IPv4 before the run and keep `ssu2.external_ipv4` matched to it. Do not grant `publish_bound_address`. Shut down when both lookups have an outcome. A pass means this process talked to the live network on both transports. It does not mean NTCP2 is advertised.
