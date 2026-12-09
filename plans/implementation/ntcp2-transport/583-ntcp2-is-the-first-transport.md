# Plan 583 — NTCP2 is the first transport

**Status:** registered.
**Subsystem:** ntcp2-transport. **Classification:** capability.
**Registered:** 2026-12-09.
**Depends on:** ADR 0049. Plans 580, 581, and 582 are closed. Plan 577 is not a dependency. Plan 435 stays blocked. Plan 574 stays registered.
**Posture:** Public I2P. The other router is already operating. The socket bind is the NAT path, not the network under test.

## 1. Objective

When a public peer publishes a qualified NTCP2 address, this router sends participant I2NP to that peer on NTCP2, including when an SSU2 session to the same peer is already up. A peer with no qualified NTCP2 address still receives that I2NP on SSU2.

## 2. Why ready

Plans 580–582 closed admission, the public host form, and one answered lookup on each family. The delivery owner was not part of that work. `RouterDelivery::deliver_inner` in `crates/i2pr-daemon/src/router_i2np.rs` still returns as soon as SSU2 accepts the send, and calls NTCP2 only on `NoActiveSession`. The SSU2 pool still counts NTCP2-only routers as `skipped_no_ssu2`. Those two facts are why a peer that prefers NTCP2 either never sees our traffic on the transport it dials, or never sees us at all.

Pinned i2pd 2.61.0 and Java I2P 2.13.0 dial NTCP2 when the RouterInfo publishes it. This plan confirms the call sites in those pins before changing the selector. It does not vendor either tree.

## 3. Current implementation evidence

Plan 582's file records one NTCP2 DatabaseStore and one SSU2 ACK. That run did not require the lookup to prefer NTCP2 when both sessions existed. The 2026-12-09 publish run stored a RouterInfo naming the declared external host on NTCP2 and still delivered through the SSU2-first function.

## 4. Invariants

1. **SSU2 remains.** A peer with no qualified NTCP2 address is delivered on SSU2. `skipped_no_ssu2` stays the SSU2 pool's counter.
2. **NTCP2 wins when it is qualified.** An established NTCP2 session is selected ahead of an established SSU2 session to the same peer. A qualified public NTCP2 address with no session yet is a dial, and that attempt does not also send the message on SSU2.
3. **Fallback is a later attempt.** After the NTCP2 dial has failed, a peer that also has qualified SSU2 may be sent the next message on SSU2. A dial still in progress is not a failure.
4. **The published host is unchanged.** `ssu2.external_ipv4` and the listen port, or no NTCP2 host. The NAT bind is not written as `host`.
5. **No second router.** The peer comes from the reseeded netdb. Starting i2pr, i2pd, or Java I2P to be the other side is a stop.
6. **Nothing is advertised.** `router.version` stays `0.9.62`. `caps` gains no `f`. The compiled default stays NTCP2-off. Plan 435 stays open. Plan 577 is not measured here.
7. **The peer is public.** Globally routable. Loopback, `192.168.182.0/24`, and other non-routable ranges fail the evidence file.

## 5. Scope

### 5.1 In scope

- The delivery order in `deliver_inner`.
- A log line on the participant lookup that names the family actually selected.
- An offline test for three peers: both sessions, SSU2 only, NTCP2 address and no SSU2 session.
- One authorized public run and a sanitized evidence file.
- A checker with `--self-test`. The implementation adds its row to `docs/architecture/tooling.md` in the same change as the script.

### 5.2 Out of scope

- Exploratory tunnels, destinations, Streaming, and transit. Those are Plans 585–588.
- Inbound sessions we did not dial. That is Plan 584.
- Closing Plans 435, 574, or 577.
- Hole punching. A default flip.

### 5.3 Explicitly refused

- Sending the same message on both families and counting whichever answers.
- Treating `ssu2_outbound_dial_established` or a Noise handshake as the oracle.
- Dropping SSU2 so the preference is trivial.
- Operating a second router because the netdb sample had no NTCP2 peer.

## 6. Required production changes

1. Read the pinned i2pd 2.61.0 connect/send path and the pinned Java I2P 2.13.0 transport bid path. Record the function names in the closure. Do not copy source into this tree.
2. Change `RouterDelivery::deliver_inner` so the NTCP2 registry is tried first when that peer has an established NTCP2 link. When it does not, and the peer's RouterInfo has a qualified public NTCP2 address, call `request_outbound_dial` and return without sending on SSU2. When the peer has no qualified NTCP2 address, keep today's SSU2 send.
3. Remember a failed NTCP2 dial for that peer long enough that the next delivery may use SSU2 if the peer also has qualified SSU2. A dial that has not finished is not that failure.
4. Leave `admit_ssu2_dial_targets` and `skipped_no_ssu2` as they are. The NTCP2 dial loop remains the owner of the skipped population.

No new crate, dependency, listener, or default-on key.

## 7. Work packages

1. **WP1 — pin the other side's order.** Function names from the two pinned trees, written into the closure, before the selector changes.
2. **WP2 — the selector.** NTCP2 first under the rules in §6. One regression test per peer shape.
3. **WP3 — the lookup log.** The existing participant lookup uses the new selector. The line names `transport=ntcp2` or `transport=ssu2`, the 8-character peer prefix, and the message id.
4. **WP4 — the checker and one run.** SIGTERM after the answer, or after the retransmit schedule is exhausted. An exhausted schedule fails. Both ports free afterward.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A lookup that went out on SSU2 to a peer with a live NTCP2 session is a failure even if that peer answers. A missing answer is a separate failure. A published LAN host is a separate failure.

**Cancellation.** Shutdown stops new dials. A lookup already handed to a session may finish. The run does not count a reply that arrives only after the operator has given up and started another router.

**Restart.** One fresh process. The failed-dial memory does not survive restart, which is the existing session lifetime.

**Contention.** The selector runs on the caller's delivery path. It does not take the publication cycle's target list.

## 9. Compatibility and migration

No wire change. No config key. A peer that only has SSU2 sees the same SSU2 delivery as before. Operators who leave NTCP2 disabled see no NTCP2 dial, because the registry is absent and every peer then takes the SSU2 arm.

## 10. Required tests

- Both sessions exist: the ticket's transport is NTCP2.
- SSU2 session only, and the RouterInfo has no NTCP2 address: the ticket's transport is SSU2.
- Qualified NTCP2 address, no NTCP2 session yet: the outcome is a dial request, and SSU2 is not asked to send that message.
- After a recorded NTCP2 dial failure, the next message to a dual-address peer uses SSU2.
- `skipped_no_ssu2` still increments for an NTCP2-only RouterInfo passed to the SSU2 admission function.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib deliver_inner -- --test-threads=1
bash scripts/check-public-join-ntcp2-first-evidence.sh --self-test
```

The live command is manual, after the offline tests pass:

```text
cargo run --locked -p i2pr-daemon --bin i2pr -- run --config docs/operations/public-trial/i2pr.toml
```

The checker script is created in WP4. It does not exist at registration.

## 12. Documentation

- `specs/CONFORMANCE.md` already names this decision. Update it to say the selector matches the decision once the code does.
- `specs/protocols/03-ntcp2.md` likewise, in the same change.
- One paragraph in `docs/operations/public-trial/README.md` for the run. Do not start the router from the documentation change.

## 13. Acceptance criteria

One authorized run, while the process is up:

- a public peer that publishes NTCP2 is handed a RouterInfo lookup on `transport=ntcp2`;
- that peer returns `DatabaseStore` or `DatabaseSearchReply`, or ACKs that message id before the retransmit schedule is exhausted;
- if an SSU2 session to that same peer exists, the lookup line is still `transport=ntcp2`;
- a peer with no qualified NTCP2 address, if the run sends to one, is `transport=ssu2`;
- `published_lan_host=0`, `local_caps_f=0`, `hardcoded_peer=0`, `shutdown=1`.

A dialable NTCP2-only router is not required. On the 2026-12-09 04:51Z run the admitted NTCP2 set was 76 and every snapshot logged `ntcp2_only_routers=0`: each admitted record also parsed as a direct SSU2 address, and the one record without SSU2 had no globally routable host (`skipped_no_ntcp2=1`), so the dial loop had no such peer to attempt. The lookup oracle is the dual-address case. Peer `0012fc6e` publishes both families, the lookup line was `transport=ntcp2`, and that peer returned `DatabaseStore` for message id `4195516143`. SSU2 sessions in the same window were other peers (`0a2fbb22`, then `18dab25d`). `skipped_no_ssu2` stays the SSU2 pool's counter and stayed 0 because no selected floodfill lacked a direct SSU2 address. Evidence may record `ntcp2_only_routers=0` only together with `dual_address_lookup=1` and `answering_peer_publishes_ssu2=1`. An omitted count, or zero without those lines, still fails. The remedy for a missing lookup answer is another run against the live netdb, not a router we start.

## 14. Stop conditions

- The selector is implemented by deleting the SSU2 send.
- The evidence peer is loopback, RFC1918, or a process this plan started.
- `caps=f` or `advertised = true` is set so a peer will answer.
- The NAT bind is published.
- The pinned-tree function names were not recorded before the selector changed.

## 15. Closure evidence required

Sanitized file under `docs/operations/public-trial/`. Counts and 8-character prefixes. No raw RouterInfo, no key, no reseed URL with userinfo. Commands and outcomes, local versus the manual run. Plan 435, Plan 574, and Plan 577 named as not closed.

## 16. Handoff notes

Execute this plan before Plans 585, 586, and 587. Plan 584 may proceed beside it. The function to change is `RouterDelivery::deliver_inner`. The comment on `deliver_with_transport` calls the current policy SSU2-first.
