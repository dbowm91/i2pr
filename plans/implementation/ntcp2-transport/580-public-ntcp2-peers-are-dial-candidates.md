# Plan 580 — public NTCP2 peers are dial candidates

**Status:** registered.
**Subsystem:** ntcp2-transport. **Classification:** capability.
**Registered:** 2026-12-08.
**Depends on:** Plan 579 closed. Plan 570 is closed and its SSU2 admission stays. Plan 461's delivery registry is reused. Plan 435 stays blocked.
**Posture:** Public I2P. A dial candidate has a globally routable NTCP2 host. Loopback and RFC1918 hosts are skips. The private-LAN lab is not the population this admission is for. Fixtures use a routable literal such as `203.0.113.10`. They open no socket. The live dial of a public peer is Plan 582.

## 1. Objective

With `transport.ntcp2.public_dial` set, a reseeded router whose RouterInfo carries a qualified public NTCP2 address is a dial candidate for the NTCP2 service. The SSU2 pool's admission is unchanged, including `skipped_no_ssu2` for a router that has no qualified SSU2 address.

## 2. Why ready

Plan 570's `admit_ssu2_dial_targets` in `crates/i2pr-daemon/src/ssu2_admission.rs` is the SSU2 rule, and `peer_pool.rs` applies it. An NTCP2-only floodfill is counted `skipped_no_ssu2` and is never dialed. The NTCP2 service can already dial inside `Ntcp2DialScope::Public` when `public_dial` is set. Nothing builds the candidate list from the reseeded netdb the way the SSU2 pool does.

Plan 579 puts the service in the same process as SSU2. This plan gives that service its peers.

## 3. Current implementation evidence

There is no `admit_ntcp2_dial_targets`. Outbound NTCP2 in `register_ntcp2_service` walks a bootstrap snapshot under the existing dial scope. The public-trial netdb is full of floodfills that publish both families and some that publish NTCP2 only. Today only the SSU2-qualified ones are pool candidates.

## 4. Invariants

1. **NTCP2 admission is its own function.** A candidate has a qualified NTCP2 address on a globally routable host, `netId` 2, and `router.version` at least `0.9.62`. The same floors the SSU2 admission uses. A loopback or RFC1918 host is a skip with its own reason, including `192.168.182.0/24`.
2. **The SSU2 pool does not gain NTCP2 targets.** `skipped_no_ssu2` still counts an NTCP2-only router in the SSU2 pool. A dual-address router remains an SSU2 candidate when `ssu2.public_dial` is set.
3. **The dial is gated.** `transport.ntcp2.public_dial` false yields an empty NTCP2 candidate list. The service does not dial a public host from a default config.
4. **The peer comes from the store.** A hardcoded floodfill address is a stop.
5. **No published self-address.** This plan does not change the RouterInfo this router publishes. Plan 581 owns that.

## 5. Scope

### 5.1 In scope

- `admit_ntcp2_dial_targets`, beside the SSU2 admission, pure and runtime-neutral in its inputs: a validated record in, a typed admit or skip out.
- The NTCP2 service's outbound loop uses that admission when `public_dial` is set.
- Tests: a dual-address floodfill is admitted by both families; an NTCP2-only floodfill is skipped by SSU2 and admitted by NTCP2; a private host is skipped by NTCP2 public admission; `public_dial` false admits nobody.

### 5.2 Out of scope

- Replacing SSU2-first delivery in `RouterDeliveryService`. An established SSU2 session stays the first choice for a peer that already has one.
- The bytes of our own NTCP2 address (Plan 581).
- A live dial (Plan 582).
- Marking NTCP2-only routers as SSU2 candidates so the existing pool will dial them.

### 5.3 Explicitly refused

- Dialing when `public_dial` is false.
- Using the SSU2 pool as the NTCP2 dialer.
- Dropping `skipped_no_ssu2`.

## 6. Required production changes

Add the admission function and call it from the NTCP2 service's existing outbound selection. The SSU2 peer pool's call to `admit_ssu2_dial_targets` stays. Caps, version floor, and netId match the SSU2 admission so the two families cannot disagree about what a public floodfill is.

No new config key. `public_dial` is the existing one. No new dependency.

## 7. Work packages

1. **WP1 — the predicate.** `admit_ntcp2_dial_targets` returns a typed reason for every skip: no NTCP2 address, host not globally routable, bad version, wrong netId, dial not granted.
2. **WP2 — the caller.** The NTCP2 outbound loop asks the predicate before it dials. A skip is counted. It is not a log of the RouterInfo.
3. **WP3 — the SSU2 control.** The existing `skipped_no_ssu2` test still passes, and a new test shows the same record admitted on the NTCP2 side.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A public dial with the grant false, or an SSU2 pool that dials an NTCP2-only router, fails the plan. Fix the admission in this plan.

**Cancellation.** The outbound loop uses the service's existing token. A dropped candidate is not retried inside the same selection pass.

**Restart.** No new task. The next process start reads the store again.

**Contention.** The store read releases the netdb lock before the dial, matching the SSU2 pool. The lock is not held across the TCP connect.

## 9. Compatibility and migration

SSU2 public-dial behavior is unchanged. A config with NTCP2 disabled never calls the new admission.

## 10. Required tests

- The three fixtures in section 5.1.
- The existing peer-pool and public-join reseed boundary tests still pass.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --test peer_pool -- --test-threads=1
cargo test --locked -p i2pr-daemon --test public_join_reseed_boundary -- --test-threads=1
python3 scripts/check-plan-registry-drift.py
```

The closure names the new admission test's exact command.

## 12. Documentation

- `specs/protocols/03-ntcp2.md` gains a short paragraph that public dial admission requires a globally routable host, and that the SSU2 pool does not use this predicate. No support claim.

## 13. Acceptance criteria

The NTCP2 admission lists a qualified public NTCP2 router when `public_dial` is set, lists nobody when it is not, and the SSU2 pool's `skipped_no_ssu2` count still moves for an NTCP2-only router.

## 14. Stop conditions

- Plan 579 is not closed.
- The implementation dials a public host from a unit test.
- Any edit to the Plan 570 closure that would make `skipped_no_ssu2` mean something else.
- The admitted fixture uses a loopback or RFC1918 host, or the closure cites the private-LAN lab as the candidate population.

## 15. Closure evidence required

The matrix maps each skip reason to a fixture, shows the SSU2 control, and records that no TCP connect left the test process.

## 16. Handoff notes

Plan 582 is the first plan that may open a public TCP session, and only as a manual run. This plan's tests use parsed RouterInfo fixtures.
