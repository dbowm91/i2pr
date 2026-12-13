# Plan 592 — an unsolicited transit tunnel after the router has integrated

**Status:** blocked — `blocked-exploration-slow`. The closure stands: the Plan 589 integration gate did not hold inside its thirty-minute budget, so no hour ran. Plans 584, 589, and 590 passed.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-11.
**Depends on:** Plan 584 passed. Plan 589 passed, on the same data directory. Plan 590 passed, so the published record carries the bandwidth letter. Plan 588 stays blocked. Its closure is the window this plan does not repeat. Plan 577 is not a dependency. Plan 435 stays blocked.
**Posture:** Public I2P. The creator is a router already on the network. We do not build this tunnel, and we do not run the creator.

## 1. Objective

After the router has integrated and the public RouterInfo carries the enforced bandwidth letter, a peer we did not dial sends a tunnel build on an inbound NTCP2 session, this router accepts it, and this router forwards one TunnelData cell on that tunnel.

## 2. Why ready

Plan 584 passed with participation off: peer `258303d4` opened an inbound NTCP2 session and sent `ShortTunnelBuild` about 40 seconds after a floodfill stored our record. That build was not transit.

Plan 588's closure records the next run. Participation was on, exploration and the trial destination were off, and the published record stayed classless because the bandwidth letter can only be signed onto a loopback host. Thirty minutes from startup produced no inbound session. A stock router is often not a hop peers prefer until it has been up, explored, and published a capacity well past that. The 588 window measured the classless record, not an integrated participant.

Plan 589 is the integration proof: same identity, reloaded cache, exploratory tunnels, at least three floodfills that were not in the post-load snapshot. Plan 590 puts the derived letter on the public host without `caps=f`. This plan is the transit window that waits for both.

## 3. Current implementation evidence

`crates/i2pr-daemon/src/transit_owner.rs` admits a build when participation is on and logs `direction=inbound`, `transport=ntcp2`, the peer prefix, the disposition, and a forwarded cell. The 588 closure is `blocked-no-unsolicited-build`. That record stands. This plan does not reuse its log.

## 4. Invariants

1. **Integration first.** The data directory has passed Plan 589. The transit clock does not start at process start. It starts once this process has loaded that identity, reloaded the cache, installed an exploratory tunnel, and holds at least 3 floodfills that were not in the post-load snapshot. Until then, the early stops in Plan 589 apply: an idle exploration stops the process.
2. **The letter is on the public record.** The published caps contain the letter Plan 590 derives and do not contain `f`. The host is the declared external host.
3. **The build is unsolicited and inbound.** The NTCP2 session's direction is inbound. A build this router sent as the creator, including an exploratory build, is not this plan. Exploration stays on so the router remains integrated. The checker still rejects a creator-side build.
4. **One hour after the gate, then stop.** The observation is 60 minutes from the moment §1's gate holds. No inbound build in that hour is `no-unsolicited-build` and a blocked close. Do not extend the hour. Before the gate, do not accumulate this hour.
5. **The posture stays bounded.** Share, participating-tunnel cap, and peer cap stay the values the config already accepts. `router.version` stays `0.9.62`. The NAT bind is not published. No second router.

## 5. Scope

### 5.1 In scope

- The overlay sets bandwidth on, participation on, and exploration on. The committed trial file stays unchanged.
- The same transit log lines Plan 588 already required.
- A sanitized evidence file that also records `integration_gate=1` and the bandwidth letter. The existing transit checker gains those requirements in this plan.

### 5.2 Out of scope

- Becoming a floodfill.
- The indexer fetch. That is a different process.
- Plan 588's log as evidence.

### 5.3 Explicitly refused

- Repeating a 30-minute run on a classless record with exploration off.
- Counting a build this router created.
- Counting a build that arrived on SSU2.
- Answering a quiet hour by launching i2pd or Java I2P.
- Leaving the process up past the hour or past an early integration stop.

## 6. Required production changes

None beyond Plans 589 and 590. The transit owner already admits and forwards. This plan does not add a build type, a cap, or a second admit path.

## 7. Work packages

1. **WP1 — wait for Plans 589 and 590.**
2. **WP2 — the checker.** The existing transit requirements, plus `integration_gate=1` and a single capacity letter. Rejects a missing letter, `f`, a creator-side build, an SSU2 build, and a LAN peer.
3. **WP3 — one run.** Gate first. Then 60 minutes, unless the forward was already logged. SIGTERM. Ports free. The committed trial file does not keep participation on.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** An early integration stop is that stop, not `no-unsolicited-build`. A full hour after the gate with no inbound build is `no-unsolicited-build`. A refusal by our posture is `participation-refused`. An accept with zero forwarded cells is `no-tunnel-data`.

**Cancellation.** Shutdown stops admitting new builds. A forward after SIGTERM does not count.

**Restart.** One process for the hour. The data directory is the one Plan 589 passed. The identity file is not replaced.

**Contention.** The transit owner is the only admitter. Exploratory builds this process creates are not handed to it as unsolicited accepts.

## 9. Compatibility and migration

No tunnel wire change. The default-off posture is unchanged. Peers that saw the classless record now see the letter Plan 590 published. That is the selection input this window exists to give them.

## 10. Required tests

- The checker accepts a fixture with the inbound NTCP2 accept, one forwarded cell, `integration_gate=1`, and one capacity letter.
- The checker rejects a missing letter, `caps=f`, a creator-side build, and a file that cites the Plan 588 window as this run.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib transit_owner -- --test-threads=1
bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test
```

The live command is the public trial file plus an uncommitted overlay: bandwidth on, participation on, exploration on, on the Plan 589 data directory.

## 12. Documentation

The trial README states that this window starts after integration, that the published record carries the bandwidth letter, that exploration stays on, and that a quiet hour is a blocked result. Plan 588's README sentence about the 30-minute window stays, as the record of that run.

## 13. Acceptance criteria

`direction=inbound`, `transport=ntcp2`, `build_accepted=1`, `tunnel_data_forwarded=1`, `creator_prefix` an 8-character prefix, `peer_scope=public`, `integration_gate=1`, `bandwidth_letter` one of `KLMNOPX`, `participation_default=0`, `local_caps_f=0`, `second_router=0`, `published_lan_host=0`, `shutdown=1`.

## 14. Stop conditions

- Plan 589 or Plan 590 has not passed.
- The identity file is replaced.
- Exploration is turned off to make attribution easier.
- `caps=f` is set, or caps or share are raised past the config module's ceiling.
- A second router is started to send the build.
- The process is kept up after the hour or after an early integration stop.

## 15. Closure evidence required

A sanitized file with the fields in §13, or a blocked closure at `blocked-no-unsolicited-build` that records the hour after the gate and names no second router as the next step. Plan 588's closure is not edited. Plan 493 stays blocked either way.

## 16. Handoff notes

The transit owner is `crates/i2pr-daemon/src/transit_owner.rs`. The letter owner is Plan 590. The integration owner is Plan 589. Do not add a parallel admit path. Do not copy the 2026-12-09 05:58Z log forward.
