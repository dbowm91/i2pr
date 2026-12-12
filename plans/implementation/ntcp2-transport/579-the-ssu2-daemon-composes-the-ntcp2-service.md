# Plan 579 — the SSU2 daemon composes the NTCP2 service

**Status:** registered.
**Subsystem:** ntcp2-transport. **Classification:** infrastructure.
**Registered:** 2026-12-08.
**Depends on:** Plan 578 closed. Plan 558 is retained and its publication builder is reused, not replaced. Plan 456's service owner is the listener this plan composes. Plan 435 stays blocked.
**Posture:** Public I2P. The composition exists so the public-trial process can hold an NTCP2 socket while it talks to public routers. The socket bind is the address with the default route. The test that closes this plan is offline and uses a globally routable literal for any host it publishes or withholds. A loopback or private-LAN session does not close it. The live peer is Plan 582.

## 1. Objective

When SSU2 and NTCP2 are both enabled, the running daemon registers the NTCP2 service and the publication task tells the self-publication owner about that socket. With `publish_bound_address` false, the published RouterInfo stays SSU2-only and the withhold counter increments.

## 2. Why ready

Plan 558 delivered `refresh_ntcp2` and `Ntcp2Publication`. The publication task in `crates/i2pr-daemon/src/router_info_publication_task.rs` calls `self_publication.refresh` and passes no NTCP2 payload, so every cycle with the authority set counts `withheld_no_bound_socket` even after `register_ntcp2_service` has bound a socket. `register_ntcp2_service` already runs when `transport.ntcp2.enabled` is true. The missing piece is the handoff from that socket to the publication owner inside the SSU2-enabled graph.

Plan 578 makes the combined config legal. This plan does not start until that closure exists.

## 3. Current implementation evidence

Plan 558's closure states that the live composition refreshes with no NTCP2 publication. `ssu2_enabled_setup.rs` documents that the SSU2 publication path binds no NTCP2 surface. Inbound NTCP2 frames already enter `router_ingress` when the service is registered; this plan does not re-prove that dispatch.

## 4. Invariants

1. **A bound socket is visible to publication.** `refresh_ntcp2` receives the endpoint the listener bound and the activation scope.
2. **The trial shape publishes SSU2 only.** `publish_bound_address = false` yields a RouterInfo with no NTCP2 address, and the withhold is counted.
3. **SSU2 publication is undisturbed.** The SSU2 host rules from Plans 573 and 575 stay in force. This plan does not install an NTCP2 host to satisfy the SSU2 direct-address wait.
4. **The default graph is unchanged.** NTCP2 disabled means no listener and no NTCP2 refresh argument.
5. **No LAN address is introduced.** This plan does not call `published_ntcp2_address` with `192.168.182.143` on the public path. Plan 581 owns the bytes of a published NTCP2 host. Until that plan, the public path withholds.
6. **The consumer is the public trial.** The combined-config test is the public-trial shape. It does not use the private-LAN profile and it does not treat a loopback peer as the router under test.

## 5. Scope

### 5.1 In scope

- The composition root passes the live NTCP2 endpoint and scope into the publication task when the service is registered.
- The task calls `refresh_ntcp2` when it has that endpoint, and the existing withhold path when it does not or when `publish_bound_address` is false.
- A daemon test that the combined config withholds NTCP2 and still builds the SSU2 record.

### 5.2 Out of scope

- Which peers are dialed (Plan 580).
- Replacing the bound host with `external_ipv4` (Plan 581).
- A live network run (Plan 582).
- Rewriting Plan 558's closure. An additive note in this plan's closure is enough.

### 5.3 Explicitly refused

- Publishing an NTCP2 address because the socket exists.
- Skipping the withhold counter when the operator has not granted publication.
- Starting a second publication task.

## 6. Required production changes

`router_info_publication_task` learns the NTCP2 endpoint from the composition root and calls `refresh_ntcp2`. `publish_bound_address = false` keeps the published record SSU2-only. The SSU2-only daemon path stays byte-identical in its NTCP2 arguments: there are none.

No new config key. No new crate or dependency. The listener Plan 456 already owns is the socket. This plan does not bind a second one.

## 7. Work packages

1. **WP1 — the handoff.** The SSU2-enabled setup receives the NTCP2 endpoint when the service registered one.
2. **WP2 — the refresh.** The publication tick calls `refresh_ntcp2` with that endpoint. Absent endpoint, or publication not granted, counts the existing withhold and leaves the record SSU2-only.
3. **WP3 — the test.** Combined config, `publish_bound_address = false`: the record has an SSU2 address under the existing rules and no NTCP2 address, and the withhold counter moved.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A refresh that adds an NTCP2 address while publication is withheld fails the test. Fix the handoff in this plan.

**Cancellation.** The NTCP2 service uses the daemon's existing cancellation token. Shutdown closes the listener with the process. No new task is spawned beyond the service Plan 456 already starts.

**Restart.** The service re-binds on process start, as it does today. This plan adds no restart policy.

**Contention.** One listener per process on `transport.ntcp2.listen_port`. A busy port fails the bind through the existing service error. The plan does not pick another port.

## 9. Compatibility and migration

Configs with NTCP2 disabled keep today's publication path. Stored RouterInfo on disk is rewritten only by the existing refresh, and the public shape writes no NTCP2 address.

## 10. Required tests

- The withhold test in WP3.
- The existing RouterInfo publication boundary tests still pass, including the SSU2 external-host cases from Plan 575.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --test router_info_publication -- --test-threads=1
cargo test --locked -p i2pr-daemon --test router_info_publication_address_boundary -- --test-threads=1
python3 scripts/check-plan-registry-drift.py
```

The closure names the new test's exact command. The routine floor is named if it was not run.

## 12. Documentation

- `docs/architecture/i2pr-daemon.md` gains one sentence that the SSU2 publication tick can see an NTCP2 endpoint and withholds it unless publication is granted. No plan ledger.
- No support-inventory change.

## 13. Acceptance criteria

With both transports enabled and `publish_bound_address` false, the publication tick calls `refresh_ntcp2` or the withhold path, the stored record has no NTCP2 address, and the withhold counter is greater than zero after one tick. With NTCP2 disabled, the tick's NTCP2 argument is absent.

## 14. Stop conditions

- Plan 578 is not closed.
- The only way to compile the handoff is to publish the bound address.
- Any edit to the Plan 553 or 558 closure records.
- The closure cites a loopback or private-LAN run as the reason the composition is done.

## 15. Closure evidence required

The matrix shows the call site, the withhold count in the test, the SSU2-only encoded record, and the disabled-NTCP2 control. No live peer was contacted.

## 16. Handoff notes

Plan 580 adds dial admission after this closure. Plan 581 is the only plan that may put a host into a published NTCP2 address, and only the external host.
