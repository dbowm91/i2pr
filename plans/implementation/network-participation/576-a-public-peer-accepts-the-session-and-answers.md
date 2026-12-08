# Plan 576 — a public peer accepts the session and answers

**Status:** passed-a-public-peer-accepts-the-session-and-answers (closed). See `plans/closure/network-participation/576-status.md`.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-08.
**Depends on:** Plan 575 closed (SessionConfirmed names the declared external IPv4, or the unpublished address, and does not name the LAN bind). ADR 0047. Plan 570 is closed. Plan 574 stays registered: its three facts do not require a peer to accept the RouterInfo, and this plan does not rewrite that bar. Plans 571 and 572 stay blocked and are not hard dependencies.

## 1. Objective

On one authorized run from this host, a router on the public I2P network accepts the SSU2 session and answers the participant DatabaseLookup, or ACKs that lookup so this router stops retransmitting it.

The peer is a floodfill taken from this router's reseeded netdb. The socket bind stays the LAN address. The address in SessionConfirmed is the forwarded public address, which on 2026-12-08 was `96.236.59.180:17654`.

`ssu2_outbound_dial_established` is not the oracle. That line is written when we send SessionConfirmed.

## 2. Why ready

Plan 575 is the hard dependency and is registered with this plan. It is not yet closed. This plan stays registered until that closure exists, and it is not started before then.

The failure this plan measures is already in `/tmp/i2pr-public-trial-574.log`. The lookup was the direct RouterInfo form i2pd answers on a live session (type 2, delivery flag clear, `from` this router, no reply tunnel). The peer did not ACK it. ADR 0047 records why: SessionConfirmed named `192.168.182.143`, and both pinned routers drop that record before the data phase. After Plan 575 the record names the address those routers compare to the packet source.

This host is not firewalled. TCP and UDP `17654` are forwarded. Hole punching is not the missing piece: SessionCreated already returned on the failed trial, which is how SessionConfirmed was sent.

## 3. Current implementation evidence

The Plan 574 trial, 2026-12-08 19:42:28Z through shutdown, established four sessions in our log and received no `participant lookup reply`. The lookup id `1244270` was retransmitted on the unacked schedule. Reachability stayed `ObservedUnconfirmed`. The trial file did not set an external address, because the key did not exist.

No evidence file for this plan exists. The 2026-12-08 trials are not a pass.

## 4. Invariants

1. **The oracle is the peer's data phase.** A pass is a `participant lookup reply` of `DatabaseStore` or `DatabaseSearchReply` from the session that was asked, or the lookup's I2NP id retired by an ACK so the unacked schedule stops. Five retransmissions of the same id are a fail.
2. **Plan 574's weaker bar is not this plan's bar.** Handing the lookup to a session we locally call established does not pass Plan 576.
3. **ADR 0047's record is the one on the wire.** The run uses the Plan 575 trial file. The bind is not the SSU2 host. `publish_bound_address` stays false. `caps` gains no `f`. NTCP2 stays off. `router.version` stays `0.9.62`.
4. **The peer comes from the netdb.** A hardcoded floodfill address is a stop.
5. **Missing environment fails.** The run is manual and is not part of the routine floor. A missing trial file or a process that is already bound to `17654` is a failed start, not a skip.
6. **Sanitized evidence only.** Counts and 8-character hash prefixes. No raw RouterInfo, no key, no reseed URL with userinfo or a query.
7. **Plans 571, 572, and 573 are not rewritten.** This evidence file is not an R1 file and not an R2-public file.

## 5. Scope

### 5.1 In scope

- One run of `docs/operations/public-trial/i2pr.toml` after Plan 575 has set `external_ipv4` to this host's current public IPv4 and the forwarded port `17654`.
- The existing participant lookup on the first established public-dial session.
- A log line, if one is missing, that distinguishes "we sent SessionConfirmed" from "an inbound data-phase datagram retired the lookup or carried a DatabaseStore or DatabaseSearchReply". The line carries the peer hash prefix and the outcome. It does not carry the RouterInfo or the public address in full if an 8-character prefix is enough; the evidence file may record that `external_ipv4` was set, not the address bytes of a peer.
- An evidence checker with `--self-test`. It accepts `peer_accepted=1` only together with `lookup_reply=DatabaseStore`, `lookup_reply=DatabaseSearchReply`, or `lookup_acked=1`. It rejects `ssu2_outbound_dial_established` as the acceptance line. It rejects a file that requires `caps=f`, a published LAN host, or a hardcoded peer.
- Graceful shutdown after the outcome is known, or after the lookup has finished its retransmit schedule without an ACK or a reply.

### 5.2 Out of scope

- Implementing the address forms (Plan 575).
- Closing Plan 574. A Plan 576 pass supplies facts Plan 574 can cite later; it does not edit Plan 574's closure, because Plan 574 has none yet.
- Measuring R1's correlated self-lookup or R2-public's `DeliveryStatus`.
- Hole punching, exploratory tunnels, floodfill, NTCP2, and changing the lookup type away from RouterInfo (`2`).
- A second live run after an unrelated failure.

### 5.3 Explicitly refused

- Counting the local established log as `peer_accepted=1`.
- Publishing `192.168.182.143` if the peer still does not answer.
- Pointing the lookup at a floodfill address typed into the source.
- Leaving the process running after the outcome is known.

## 6. Required production changes

Only if Plan 575's record is on the wire and the run still cannot tell an ACK from silence.

The known gap after Plan 575 is observational. Inbound datagrams are counted and not logged per packet, and `udp_emitted` can show `i2np_fragments=[]` for a send whose message id is still outstanding. The fix logs the lookup's retirement: acked, answered (`DatabaseStore` or `DatabaseSearchReply`), or retransmit schedule exhausted. It does not change the lookup body, the peer selection, or the RouterInfo.

If the first run shows the peer destroying the session or continuing the unacked schedule, the closure stops at that fact. It does not invent a second address to try. A source defect in the Plan 575 record (wrong host, missing intro key, unconditional `BC`) is fixed in a corrective that names Plan 575, not by weakening this oracle.

No new crate or dependency. No default flip.

## 7. Work packages

1. **WP1 — the oracle.** After Plan 575 is closed, confirm the installed record's SSU2 host is the trial file's `external_ipv4` and not `192.168.182.143`. Then start one run.
2. **WP2 — read the outcome.** A reply log or an ACK retirement passes. Five unacked retransmissions, or a session destroy and no reply, fails. Record which.
3. **WP3 — the checker.** `--self-test` accepts a passing fixture and rejects the local-established fixture, a LAN host, and `caps=f`.
4. **WP4 — shutdown and closure.** SIGTERM, then the evidence file. Do not leave UDP `17654` occupied.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** No established session, an unacked lookup, and a session destroy are three outcomes. Each fails this plan. They are not folded into one "no reply" line without the log fact that distinguishes them.

**Cancellation.** SIGTERM starts the existing graceful drain. A second SIGTERM stops now. The evidence is taken from the log after the process has exited.

**Restart.** One run. A defect in the Plan 575 record is fixed under that plan's corrective rules and this run is repeated once. A second unrelated failure stops.

**Contention.** The run uses the trial data directory and UDP `17654`. If that port is already bound, the run fails at start. It does not pick another port: the forward is `17654`.

## 9. Compatibility and migration

No new config key. The trial file is Plan 575's file. The netdb and identity already in the trial data directory stay. This plan does not reseed by deleting them.

## 10. Required tests

- The checker's `--self-test`.
- No new live test in the routine floor. The authorized run is the capability evidence and is recorded as manual.

## 11. Verification commands

```text
bash scripts/check-public-join-peer-answer-evidence.sh --self-test
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
```

The checker is added by WP3. The live command, recorded in the closure, is:

```text
cargo run --locked -p i2pr-daemon --bin i2pr -- run --config docs/operations/public-trial/i2pr.toml
```

Missing config, a busy port, or a record that still names `192.168.182.143` fails the run. The routine floor is named if it was not run.

## 12. Documentation

- The evidence file lives under `docs/operations/public-trial/` and contains only the sanitized lines the checker accepts.
- `docs/architecture/tooling.md` gains the checker inventory row when the script is added.
- No `specs/support.toml` row. No capability advertisement. A pass is one peer answering on one run, not a support claim.

## 13. Acceptance criteria

The closure may say a public peer accepted the session only when the evidence file shows `peer_accepted=1` with either a lookup reply of `DatabaseStore` or `DatabaseSearchReply`, or `lookup_acked=1`, and the checker accepts that file and rejects the local-established substitute. The RouterInfo host on that run was the trial `external_ipv4`, not `192.168.182.143`.

A run that only logs `ssu2_outbound_dial_established` does not pass. A run whose lookup is retransmitted through the unacked schedule does not pass.

## 14. Stop conditions

- Plan 575 is not closed.
- The installed host is `192.168.182.143` or any other non-routable address.
- The only way to obtain an ACK is to set `caps=f`, enable NTCP2, or publish the bind.
- Two unrelated live failures after one correction of the Plan 575 record.
- Any edit to the 571, 572, or 573 closure records.

## 15. Closure evidence required

The matrix covers the host in the handshake record, the peer hash prefix, the lookup id's ACK or reply, the shutdown line, and the statement that R1 and R2-public were not measured. The public IPv4 reading used for `external_ipv4` is named. Commands are labeled local. The routine floor is named if it was not run.

## 16. Handoff notes

Do not start the run until Plan 575 is closed and the trial file's `external_ipv4` matches a fresh reading of this host's public IPv4. Shut the process down when the outcome is known. Do not describe the 2026-12-08 trials as this pass.
