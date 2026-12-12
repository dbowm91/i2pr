# Plan 588 — an unsolicited transit tunnel arrives on NTCP2

**Status:** blocked — `blocked-no-unsolicited-build`. The closure stands. The next window is Plan 592, after the router has integrated and the public record carries the bandwidth letter. This plan's 30-minute run is not repeated.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-09.
**Depends on:** Plan 584 passed, so a peer can open an NTCP2 session to us. Plan 502 closed the transit owner in the product. Plan 492 closed the participation posture. Plan 577 is not a dependency. Plan 435 stays blocked.
**Posture:** Public I2P. The creator of the tunnel is a router already on the network. We do not build this tunnel, and we do not run the creator.

## 1. Objective

With transit participation opted in for one public run, a peer we did not dial sends a tunnel build on an inbound NTCP2 session, this router accepts it, and this router forwards one TunnelData cell on that tunnel.

## 2. Why ready

The transit owner and the participation posture exist and default off. `[transit] participation = true` requires `[bandwidth] enabled = true` and is refused otherwise. The public trial sets neither. Plan 584 is what makes a peer able to reach the published NTCP2 address; without that, enabling participation only arms a listener nobody prefers to dial.

This plan does not start its live run until Plan 584 has passed. A network that still does not build through us closes blocked. It does not close by us sending the build from a second router.

## 3. Current implementation evidence

`crates/i2pr-daemon/src/transit_owner.rs` admits a build through `TransitParticipationBinding` and refuses it, with a counted reason, when participation is off. `crates/i2pr-daemon/src/config.rs` defaults `participation` to false and rejects participation without a bandwidth policy. No public-trial log contains an accepted transit build.

## 4. Invariants

1. **The build is unsolicited and inbound.** The NTCP2 session's direction is inbound. A build we sent as the creator is Plan 585, not this plan.
2. **The creator is already on the network.** Starting a router to send the build is a stop, not a fallback after `no-unsolicited-build`.
3. **Acceptance and one forward.** A refused build is not a pass. An accepted build with no forwarded TunnelData is not a pass.
4. **The posture stays bounded.** The existing share limit, participating-tunnel cap, and peer cap are not raised for the run. Bandwidth stays the gate.
5. **The default stays off.** The trial file for this run sets the keys. The compiled default does not.
6. **Nothing is advertised.** No `caps=f`. `router.version` stays `0.9.62`. The NAT bind is not published. Plan 435 stays open.

## 5. Scope

### 5.1 In scope

- The trial run sets `[bandwidth] enabled = true` inside the existing bounds and `[transit] participation = true` inside the existing caps.
- Log an inbound build on NTCP2 with the peer prefix, accept or the refusal reason, and a forwarded TunnelData count.
- A checker and a sanitized evidence file. The tooling row lands with the script.

### 5.2 Out of scope

- Becoming a floodfill so more peers select us.
- Raising caps or share above the values the config already accepts.
- Exploratory builds we create. Plan 585.
- Plan 493's two-family lab qualification.

### 5.3 Explicitly refused

- Counting a build we created.
- Counting a build that arrived on SSU2.
- Answering `no-unsolicited-build` by launching i2pd or Java I2P.

## 6. Required production changes

The owner already admits and forwards. This plan adds the log line that names `direction=inbound`, `transport=ntcp2`, the peer prefix, the disposition, and `tunnel_data_forwarded`. No new build type and no new cap. The trial file for the run carries the existing keys; it does not gain a new one.

## 7. Work packages

1. **WP1 — wait for Plan 584.**
2. **WP2 — the log line.** Reuse the participation refusal reasons already counted.
3. **WP3 — one run.** Done. The 2026-12-09 window is the closure. It is not run again. Plan 592 is the next window.
4. **WP4 — the checker.** Requires `direction=inbound`, `transport=ntcp2`, `build_accepted=1`, `tunnel_data_forwarded=1`, `second_router=0`. Rejects a creator-side build, an SSU2 build, `caps=f`, and a LAN peer.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** No inbound build in the window is `no-unsolicited-build` and the closure is blocked. A refusal by our posture is `participation-refused` and means the run's caps were wrong, not that the network must be supplemented. An accept with zero forwarded cells is `no-tunnel-data`.

**Cancellation.** Shutdown stops admitting new builds. A forward after SIGTERM does not count.

**Restart.** One process. Caps reset with it.

**Contention.** The transit owner is the only admitter. The build is not also handled as an exploratory build we created.

## 9. Compatibility and migration

No tunnel wire change. Peers that do not select us see the same network as before. The default-off posture is unchanged, so a trial file without the keys still participates in nothing.

## 10. Required tests

- Participation defaults off, and the existing bandwidth requirement still fails a config that sets participation alone.
- The plan predicate accepts only an inbound NTCP2 build with a forward count of at least one.
- A build this router created fails the predicate.
- The peer cap and the tunnel cap in the run's config are inside the values `config.rs` already allows.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib transit_owner -- --test-threads=1
bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test
```

The checker is created in WP4. The live command is the public trial config with the existing bandwidth and participation keys set for that run.

## 12. Documentation

The trial README states that participation is opt-in for this run, that the creator has to be a router already on the network, and that a quiet window is a blocked result. No inventory change.

## 13. Acceptance criteria

`direction=inbound`, `transport=ntcp2`, `build_accepted=1`, `tunnel_data_forwarded=1`, `creator_prefix` an 8-character prefix, `peer_scope=public`, `participation_default=0`, `local_caps_f=0`, `second_router=0`, `published_lan_host=0`, `shutdown=1`.

## 14. Stop conditions

- Plan 584 has not passed.
- A second router is started to send the build.
- `caps=f` is set to attract the build.
- Caps or share are raised past the config module's existing ceiling.
- The build this router sent in Plan 585 is copied in as the transit evidence.

## 15. Closure evidence required

Sanitized file, or a blocked closure at `blocked-no-unsolicited-build` that records the window and names no second router as the next step. Plan 493 stays blocked either way.

## 16. Handoff notes

The owner is `crates/i2pr-daemon/src/transit_owner.rs`. The switch is `[transit] participation` in `crates/i2pr-daemon/src/config.rs`, and it already requires bandwidth. Do not add a parallel admit path. Do not repeat this window. Plan 592 starts after Plan 589 and Plan 590.
