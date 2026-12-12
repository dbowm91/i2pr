# Plan 585 — an exploratory tunnel goes out on NTCP2

**Status:** registered.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-09.
**Depends on:** ADR 0049. Plan 583 must have passed before this plan's live run. Plan 505 closed the exploratory build driver. Plan 577 is not a dependency. Plan 433 stays on its owner. Plan 435 stays blocked.
**Posture:** Public I2P. The hops are routers already in the reseeded netdb.

## 1. Objective

On one authorized public run, this router builds one exploratory tunnel whose first-hop build message is sent on an NTCP2 session, and the peer at that hop returns a build reply that installs the tunnel.

## 2. Why ready

The build machinery is already in the product. Plan 505 installed `ExploratoryBuildCoordinator`. Pending builds already carry a delivery ticket for SSU2 (`send_i2np_with_receipt`) and for NTCP2 (`deliver_with_link_and_receipt`). The public trial never turns the job on: `netdb.exploration_enabled` is unset, and the default is false.

What is not ready is the transport the first hop uses. Until Plan 583 lands, `deliver_inner` sends the build on SSU2 whenever that session exists. This plan's live run waits for that selector. The registration exists so the step is specified; it is not a licence to start the run early.

## 3. Current implementation evidence

`crates/i2pr-daemon/src/lib.rs` reads `exploration_enabled` and refuses the exploratory request when it is false. The trial file does not set it. No public-trial log contains an exploratory tunnel install.

## 4. Invariants

1. **The first hop is NTCP2.** The build message's delivery ticket is `transport=ntcp2`. A tunnel that came up over SSU2 does not pass, even if the reply is valid.
2. **The default stays off.** `exploration_enabled` remains false unless the trial file for this run sets it. The compiled default does not change.
3. **The hops are already on the network.** Peer hashes come from the netdb. This plan does not start a router to be a hop.
4. **A rejection is not a pass.** A build reply that refuses the records closes at `build-rejected` with the peer prefix and the reply code. It is not success and it is not a prompt to add a hop we operate.
5. **Nothing is advertised.** No `caps=f`. `router.version` stays `0.9.62`. The NAT bind is not published. Plan 433 and Plan 435 stay open. Plan 577 is not measured.

## 5. Scope

### 5.1 In scope

- The trial run sets `netdb.exploration_enabled = true` for that process only.
- The build log names the family, the first-hop peer prefix, the message id, and whether the reply installed a tunnel.
- One installed exploratory tunnel.
- A checker and a sanitized evidence file. The tooling row lands with the script.

### 5.2 Out of scope

- A client destination and its LeaseSet. Plan 586.
- Streaming. Plan 587.
- Accepting a tunnel someone else built through us. Plan 588.
- Raising the exploratory pool's length or its peer caps.
- Enabling exploration in the compiled default.

### 5.3 Explicitly refused

- Counting a build that was emitted and never replied to.
- Counting an SSU2 first hop.
- Seeding the hop list with a router this plan started.

## 6. Required production changes

The coordinator already submits builds. This plan makes the emission log state the transport family from the delivery ticket, and makes the install log state the same family and the peer prefix. If Plan 583's selector is in place, no second selector is added here. If a build is handed to SSU2, the log says so and the run fails this plan.

The trial file gains `exploration_enabled = true` only in the run this plan executes. The committed trial file stays unchanged until that run is the one being started, and the key is removed again if a later plan does not need it. The compiled default stays false.

## 7. Work packages

1. **WP1 — wait for Plan 583.** Do not start the process for this plan first.
2. **WP2 — the emission line.** Family, peer prefix, message id, installed or refused.
3. **WP3 — one run.** Exploration on. One installed tunnel whose first hop is NTCP2. SIGTERM. Ports free.
4. **WP4 — the checker.** Requires `transport=ntcp2`, `tunnel_installed=1`, a public peer prefix, and `exploration_default=0`. Rejects an SSU2 first hop and a router-we-started flag.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** No installed tunnel in the window is `no-exploratory-tunnel`. A refusal is `build-rejected`. An SSU2 first hop is `wrong-transport`.

**Cancellation.** Shutdown abandons pending builds. An install that completes after SIGTERM does not count.

**Restart.** One process. A previous process's tunnels are not this run.

**Contention.** The build uses the session Plan 583 already selected. It does not open its own dial policy.

## 9. Compatibility and migration

No new build message type. Peers see an ordinary exploratory build on the NTCP2 session they already accept from other routers. The exploration switch stays opt-in.

## 10. Required tests

- A delivery ticket marked NTCP2 is the one the install log accepts.
- A delivery ticket marked SSU2 fails the plan predicate.
- `exploration_enabled` defaults false, and the trial file parses true only when the key is set.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib exploratory_build -- --test-threads=1
bash scripts/check-public-join-exploratory-ntcp2-evidence.sh --self-test
```

The checker is created in WP4. The live command is the public trial config with exploration enabled for that run.

## 12. Documentation

The trial README gains the exploration key's meaning for this run: it builds tunnels through routers already on the network, and it does not require a second local router. No inventory change.

## 13. Acceptance criteria

`transport=ntcp2`, `tunnel_installed=1`, `first_hop_prefix` an 8-character lowercase hex prefix, `peer_scope=public`, `build_reply=accepted`, `published_lan_host=0`, `local_caps_f=0`, `second_router=0`, `shutdown=1`.

## 14. Stop conditions

- Plan 583 has not passed.
- The first hop is a process this plan started.
- The run sets `caps=f` to become a more attractive hop.
- Exploration is flipped on in the compiled default to make the run easier.

## 15. Closure evidence required

Sanitized file, or a blocked closure at `build-rejected` or `no-exploratory-tunnel` that does not add a local hop. Plan 586 stays unstarted until a pass.

## 16. Handoff notes

The local owner is `ExploratoryBuildCoordinator` in `crates/i2pr-daemon/src/exploratory_build.rs`. The gate is `exploration_enabled` in `crates/i2pr-daemon/src/lib.rs`. Do not invent a second build path.
