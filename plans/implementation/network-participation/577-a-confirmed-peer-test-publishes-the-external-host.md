# Plan 577 — a confirmed peer test publishes the external host

**Status:** registered.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-08.
**Depends on:** Plans 550, 573, and 575 closed. ADR 0045 and ADR 0047. Plan 549 stays registered and is not a hard dependency: ADR 0045's confirmed host is class 1 plus class 3, and Plan 573 already said the publish path does not wait on Plan 549. Plan 572 stays blocked and is not this plan. A pass here supplies no `DeliveryStatus`. Plan 574 stays registered.
**Posture:** Public I2P. Bob, Charlie, and the floodfill that receives the store are routers on the public network, with globally routable addresses, reached over this host's public forward. The socket bind `192.168.182.143` is the NAT path, not the peer. A loopback session, a session to the private-LAN lab (`192.168.182.0/24`), or a session to any other RFC1918 router does not pass. Offline tests may use a documentation literal such as `203.0.113.10`. They are not the run.

## 1. Objective

On one authorized run of the public-trial config, a confirming SSU2 peer test installs `ssu2.external_ipv4` as this router's direct host, and the publisher sends that RouterInfo in a DatabaseStore to a floodfill from the reseeded netdb.

The socket stays on `192.168.182.143`. The host in the stored record is the trial file's external IPv4 (`96.236.59.180` on the 2026-12-08 reading) and port `17654`.

## 2. Why ready

Plans 550, 573, and 575 are closed. The peer-test driver runs when `ssu2.peer_test` is set, and the trial file sets it. The publisher already waits until the installed SSU2 host is globally routable, then stores. What the public path has not done is complete that wait.

The address Alice submits today is the bound socket. `bound_endpoint` in `crates/i2pr-daemon/src/peer_test_three_party.rs` reads `bound_peer_test_endpoint`, and `start_peer_test` is called with that value. On this host that is `192.168.182.143:17654`. A peer asked to probe an RFC1918 address cannot confirm `96.236.59.180`. `note_confirmed_external_locked` in `crates/i2pr-runtime/src/ssu2_runtime.rs` installs an observation only when it is a globally routable candidate against the non-routable bind. Until that install happens, `router_info_publication_task.rs` logs that publication is waiting for a direct SSU2 address and does not start a store cycle.

Plan 576's answered lookup is a session fact. It is not a store of this router's record.

## 3. Current implementation evidence

`confirmed_observed_publication_material` returns material only when `peer_test` is on and `confirmed_external` is a globally routable address. The trial config has never produced that state on a public run. The 2026-12-08 peer-answer evidence records `published_lan_host=0` and does not record a DatabaseStore of this router.

No evidence file for this plan exists.

## 4. Invariants

1. **The stored host is the external address.** The SSU2 `host` in the DatabaseStore is `ssu2.external_ipv4`. The port is `ssu2.port`.
2. **The bind stays unpublished.** `publish_bound_address` stays false. A record whose SSU2 host is `192.168.182.143` fails the plan.
3. **Confirmation precedes the store.** The store cycle starts after `DirectReachabilityConfirmed` has installed that external host. SessionConfirmed's declared host is not the confirmation.
4. **The peer comes from the netdb.** Bob and Charlie are validated routers the reseed already admitted. A hardcoded introducer is a stop.
5. **This is not R2-public.** No `DeliveryStatus` is required. Plan 572's checker is not this plan's checker.
6. **Advertises nothing.** `caps` gains no `f`. `router.version` stays `0.9.62`. NTCP2 stays off for this run. The routine floor does not dial the public network.
7. **The peer is public.** The evidence records `peer_scope=public`. The checker rejects `peer_scope=loopback` and `peer_scope=private-lan`.

## 5. Scope

### 5.1 In scope

- The address Alice submits when `ssu2.external_ipv4` is set: that host, on `ssu2.port`, not the bound socket.
- The install path that sets `confirmed_external` from a confirming observation of that host.
- One publication cycle that leaves the 10-second wait and hands a DatabaseStore to a floodfill.
- A sanitized evidence file and `scripts/check-public-join-publish-evidence.sh` with `--self-test`.
- `docs/architecture/tooling.md` gains the checker row when the script is added.

### 5.2 Out of scope

- Plan 572's correlated `DeliveryStatus`, Plan 571's correlated self-lookup, and Plan 574's join evidence.
- Plan 549's path revalidation.
- Exploratory tunnels, floodfill role, NTCP2, and hole punching.
- A second IP key. The host is the existing `ssu2.external_ipv4`.

### 5.3 Explicitly refused

- Publishing the LAN bind because the peer test named it.
- Treating Plan 576's lookup reply as this plan's store.
- Starting the store from the declared SessionConfirmed host before the peer test confirms it.
- Hardcoding `96.236.59.180` in a library. Tests use a routable literal such as `203.0.113.10`.

## 6. Required production changes

When `ssu2.external_ipv4` is set, the three-party request carries that host and `ssu2.port`. A `DirectReachabilityConfirmed` whose observed address is that host installs `confirmed_external`. The existing publication task then sees a publishable direct host and sends the store.

If the confirming observation names a different global address than `external_ipv4`, the host is not installed and the publisher keeps waiting. The closure records that fact and stops. It does not publish the bind to get a store.

No new config key. No default flip. No new crate or dependency.

## 7. Work packages

1. **WP1 — the address under test.** Alice's request names `ssu2.external_ipv4` when the key is set. The private-LAN and loopback profiles keep naming the bind, because those peers see the bind.
2. **WP2 — the install.** A confirming observation of that host sets `confirmed_external`. A firewalled result clears it, which ADR 0047 already requires for the declared session host.
3. **WP3 — the store.** The publication task leaves `awaiting_direct_address` and logs one DatabaseStore attempt whose SSU2 host is the external address. The log carries an 8-character floodfill prefix and the outcome. It does not carry the RouterInfo body.
4. **WP4 — the checker and one run.** `--self-test` accepts a passing fixture and rejects a LAN host, a SessionConfirmed-only fixture, and a Plan 576 lookup-reply fixture. Then one authorized run, then SIGTERM.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** No third peer, a peer test that never confirms, and a store that names the bind are three outcomes. Each fails. They stay distinct in the log.

**Cancellation.** SIGTERM uses the existing graceful drain. A second SIGTERM stops immediately. Evidence is read after the process has exited.

**Restart.** One run. A defect in the address Alice submits is fixed in this plan and the run is repeated once. A second unrelated failure stops.

**Contention.** The run uses the trial data directory and UDP `17654`. A busy port fails the start.

## 9. Compatibility and migration

No new config key. The trial file is the Plan 575 file, which already sets `peer_test`, `external_ipv4`, and `publish_bound_address = false`. Existing netdb and identity files stay.

## 10. Required tests

- A library test that the peer-test request names the declared external host when the key is set, and names the bind when the key is absent.
- A publication test that a confirmed external host leaves the wait, and that a LAN observation does not.
- The checker's `--self-test`.
- The authorized run is manual and is not part of the routine floor.

## 11. Verification commands

```text
bash scripts/check-public-join-publish-evidence.sh --self-test
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
python3 scripts/check-adr-number-uniqueness.py
```

The live command, recorded in the closure as manual, is:

```text
cargo run --locked -p i2pr-daemon --bin i2pr -- run --config docs/operations/public-trial/i2pr.toml
```

The focused tests added by WP1 and WP2 are named in the closure with their exact `cargo test --locked` lines.

## 12. Documentation

- The evidence file lives under `docs/operations/public-trial/` and contains only the sanitized lines the checker accepts.
- `docs/architecture/tooling.md` gains the checker inventory row.
- No `specs/support.toml` change.

## 13. Acceptance criteria

The evidence file shows `peer_scope=public`, `peer_test_confirmed=1`, `published_host_is_external=1`, `published_lan_host=0`, `store_attempted=1`, and an 8-character floodfill prefix. The checker accepts that file and rejects the three false fixtures in WP4. `external_ipv4` was set from a fresh reading of this host's public IPv4, named in the closure.

A run that only logs the SessionConfirmed form does not pass. A run that stores `192.168.182.143` does not pass.

## 14. Stop conditions

- Plan 550, 573, or 575 is not closed.
- The only way to obtain a store is `publish_bound_address`, `caps=f`, or NTCP2.
- The peer test confirms an address other than `external_ipv4` and the closure would have to publish it anyway.
- Two unrelated live failures after one correction of the address Alice submits.
- The only peers in the run are loopback or on the private LAN.
- Any edit to the Plan 571, 572, 573, 575, or 576 closure records.

## 15. Closure evidence required

The matrix covers the address Alice submitted, the confirming observation, the SSU2 host in the stored record, the floodfill prefix, the shutdown, and the statement that R1, R2-public, and Plan 574 were not measured. Commands are labeled local versus manual. The routine floor is named if it was not run.

## 16. Handoff notes

Do not start the run until WP1 and WP2 have a passing offline test. Read this host's public IPv4 again before the run and update the trial file if it changed. Shut the process down when the store outcome is known. Do not describe Plan 576 as this pass.
