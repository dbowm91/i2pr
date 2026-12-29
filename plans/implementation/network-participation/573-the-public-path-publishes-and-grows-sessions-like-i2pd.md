# Plan 573 — the public path publishes and grows sessions the way i2pd does

**Status:** closed. See `plans/closure/network-participation/573-status.md`.
**Subsystem:** network-participation. **Classification:** infrastructure.
**Registered:** 2026-12-08.
**Depends on:** Plan 570 (closed: a reseeded floodfill is a dial and publication candidate), Plan 550 (closed: the three-party peer test runs when `ssu2.peer_test` is set), ADR 0045 (the observed address is the publishable host). Plan 549, Plan 571, and Plan 572 stay on their own closures and are not hard dependencies of this plan.

## 1. Objective

When the operator has granted SSU2 public dial, the router treats the live network as the path it is on. It adopts a peer-observed globally routable address, peer-tests that address, puts it on the RouterInfo only when the test confirms it, sends that record to floodfills over a session the dial grant allows, and keeps opening sessions to further reseeded floodfills. Floodfill capability stays deferred. Compiled defaults stay off.

This is infrastructure. A correlated `DeliveryStatus` remains Plan 572. A measured RouterInfo lookup remains Plan 571. Neither closure is rewritten.

## 2. Why ready

Plan 570 is closed, so a reseeded floodfill with a direct SSU2 address is already a candidate. Plans 515–519 closed the publication cycle: re-dating, a nonzero reply token, a ladder of at most fifteen floodfills, delivery off the transport loop. Plan 550 closed the peer-test driver behind the existing default-off key. ADR 0045 records the one decision ADR 0043 does not already cover: the published host on a NAT binding is the confirmed observation, not the bound address.

The 2026-12-08 trial is the defect this plan closes. Reseed stored 77 routers and 27 floodfills. The first pool tick established two SSU2 sessions. Every later dial in that process failed, and the pool selected the same later candidates again. In the same second the publisher logged `publication_material_refused` at `ObservedUnconfirmed`, then `DeliveryRefused { targets: 3 }` five times, then `RefusedNoTarget`. The handshake Address block had been compared with `192.168.182.143` and the router moved to `Firewalled` with no peer test. The publication task dials with the public-dial argument fixed at `false` (`crates/i2pr-daemon/src/router_info_publication.rs`, `deliver_publication_attempt`). The process was stopped with SIGTERM at 18:08:19Z; no transport session remained, and shutdown completed on the next second.

Pinned i2pd 2.61.0 at `635b013a612ff47278ef02acf8580a28e10e26c5` is the behavior to match, from `libi2pd/RouterContext.h` and `RouterContext.cpp`:

- `ROUTER_INFO_INITIAL_PUBLISH_INTERVAL = 10`. `HandleInitialPublishTimer` calls `Publish` only when `IsReachableBy` is true. Otherwise it refreshes the timestamp and waits another 10 seconds.
- `Publish` sends a `DatabaseStore` to the closest floodfill not yet asked. An existing session, or a floodfill this router can connect to while status is not Proxy or Stan, is a direct send. The exploratory-tunnel branch is the other case.
- `ROUTER_INFO_CONFIRMATION_TIMEOUT = 1600` milliseconds, `ROUTER_INFO_MAX_PUBLISH_EXCLUDED_FLOODFILLS = 15`, then `ROUTER_INFO_PUBLISH_INTERVAL = 39 * 60`.
- `UpdateAddress` stores the address the peer reported. `SetStatus(eRouterStatusFirewalled)` calls `SetUnreachable`, which clears the published host. `SetStatus(eRouterStatusOK)` calls `SetReachable`.
- `IsLimitedConnectivity` is Proxy or Stan only. Firewalled is not a reason to refuse a direct send once the record is reachable by a transport.

## 3. Current implementation evidence

- Dial admission accepts a direct SSU2 address the transport parser accepts (host, port, static key, intro key). The publication qualifier `is_qualified_ssu2_address` still decides what this router may sign about its own bound address. The trial's floodfills carry `B` / `C` / `BC`, usually with `mtu` omitted.
- `ensure_peer_session_for_record` chooses an address whose family has a bound socket and, when `public_dial` is true, builds `Ssu2DialTarget::new_public`.
- The peer pool passes `ssu2_config.public_dial`. The publisher passes `false`.
- `note_observed_external_address_locked` records `FirewalledLikely` whenever the observed address differs from the bound socket (`crates/i2pr-runtime/src/ssu2_runtime.rs`, called from `construct_session` on the handshake Address block).
- `publication_material` emits a direct address only at `ReachabilityState::Reachable`. The trial never reached that state.
- `ssu2.peer_test` defaults false. The trial config does not set it.
- The pool plans at most two dials per 30-second period, ceiling `MAX_POOLED_PEERS` (15). A failed peer is eligible again on the next tick, so later candidates wait.

## 4. Invariants

1. **ADR 0042 D1 stands.** `ssu2.enabled`, `reseed.enabled`, `ssu2.public_dial`, `ssu2.public_bind`, `ssu2.publish_bound_address`, `ssu2.advertise`, `ssu2.peer_test`, and `[floodfill] enabled` stay default false.
2. **The bound RFC1918 address is not the published host.** `publish_bound_address = false` still refuses it. ADR 0043 D2 is unchanged for that key.
3. **No floodfill capability.** The published `caps` gain no `f`. Plan 560's permit stays a refusal. Plans 493 and 494 stay blocked.
4. **`router.version` stays `0.9.62`.** NTCP2 stays off. No TCP listener is added.
5. **Loopback and private-LAN behavior holds.** A disagreement between two addresses in the same scope is still a contradiction. Publishing a bound loopback or RFC1918 address still requires the keys that require it today.
6. **Routine acceptance opens no public socket.** The live check is an operator run, ignored, and fails when its environment is missing.
7. **The publication qualifier for our own bound address is not weakened.** `is_qualified_ssu2_address` stays the rule for an address this router signs about a bind it holds.

## 5. Scope

### 5.1 In scope

- The handshake Address block, when it names a globally routable address and the bind is not globally routable, is stored as the external candidate. It does not set `Firewalled`.
- With `ssu2.peer_test` enabled, a confirming peer test publishes that candidate as the direct SSU2 address (host, port, `v=2`, static key, intro key, caps `BC` for IPv4). A firewalled peer-test result publishes no direct host.
- The publisher reads `ssu2.public_dial` from the operator config. A target that already has a session gets the DatabaseStore on that session. A target that does not is dialed with that grant. A dial the profile refuses is a counted skip, and the ladder continues.
- While the installed record has no publishable direct SSU2 address, the publisher waits 10 seconds and checks again. It does not ask fifteen floodfills and then sleep 39 minutes.
- The peer pool defers a peer whose dial failed or timed out until it has offered a dial to the other admitted candidates, still at two dials per period and still under the existing ceiling of 15.
- The public-trial config sets `ssu2.peer_test = true`. It does not set `publish_bound_address`, `advertise`, or `[floodfill] enabled`.

### 5.2 Out of scope

- Exploratory tunnels as the publish path when no session can be dialed (Plan 433). i2pd has that branch. This plan skips the floodfill and asks the next one.
- Introducer acquisition after a firewalled peer test. `SetUnreachable` in i2pd also clears introducers; adding a learned introducer set so a closed port is still reachable is the existing introducer owner, not a work package here. Until a peer test confirms the observed address, this router sends no direct-address store.
- `caps=f`, the floodfill role, transit, NTCP2, UPnP, NAT-PMP.
- Raising the compiled defaults (ADR 0042 D1).
- Plan 549's sustain of `ValidatedPath` across a quiet session. This plan does not require `ReachabilityState::Reachable` before a peer-test-confirmed address may be installed. Plan 572 still requires Plan 549 before it can close.
- Rewriting the Plan 571 or Plan 572 closure records. The trial's two sessions are evidence for this plan's defect statement. They are not a passing R1 or R2 measurement.

### 5.3 Explicitly refused

- Forcing `public_dial` false inside `deliver_publication_attempt` while the operator set it true.
- Recording `FirewalledLikely` solely because the observed address differs from an RFC1918 bind.
- Publishing `192.168.182.143`, or any other non-globally-routable bind, as the SSU2 host.
- Adding `f` or raising `router.version` so a floodfill will store the record.
- Leaving a failed peer at the front of every pool tick while admitted floodfills have not been dialed.

## 6. Required production changes

- `note_observed_external_address_locked`: a globally routable observation against a non-globally-routable bind becomes the external candidate. Same-scope disagreement stays the firewalled contradiction it is today.
- A confirmed peer test of that candidate installs a direct SSU2 address on the local RouterInfo and re-dates it through the existing refresh. A firewalled peer-test verdict removes that direct host. `publish_bound_address` is not consulted for this address, and is not flipped.
- `deliver_publication_attempt` takes the operator's `public_dial` value. The call site that passes `false` is deleted.
- The publication schedule gains the 10-second initial interval, used only while the installed record has no publishable direct SSU2 address. The 1600 ms ladder and the 39-minute interval are unchanged once a publishable record exists.
- `PeerPoolOwner::plan` skips a peer deferred by `record_dial_outcome` until the other admitted candidates have been offered a dial. `MAX_DIALS_PER_PERIOD` and `MAX_POOLED_PEERS` stay 2 and 15.
- `docs/operations/public-trial/i2pr.toml` sets `peer_test = true` under `[ssu2]`.

No new crate, dependency, listener, or configuration key.

## 7. Work packages

1. **WP1 — address candidate.** Implement the comparison in ADR 0045 §3. Loopback tests that disagree inside loopback still contradict. Add one test where the bind is RFC1918, the observation is globally routable, and the state is not `Firewalled`.
2. **WP2 — peer-test publication.** On `DirectReachabilityConfirmed` for that candidate, install the direct address. On `Firewalled`, install no direct host. `ssu2.peer_test = false` installs neither. The address options match a published i2pd direct address: `v=2`, caps `BC` on IPv4, static key, intro key, host and port, `mtu` omitted when the local MTU is the ordinary 1500.
3. **WP3 — publisher dial grant and initial wait.** The publisher uses `ssu2.public_dial`. An existing session is the send path. An unpublishable record retries every 10 seconds and does not enter the fifteen-target cycle. A profile refusal is counted and the next floodfill is asked.
4. **WP4 — pool rotation.** After a failed or timed-out dial, that peer is not selected again until every other currently admitted candidate has been offered a dial or the ceiling has refused further peers. Two live sessions plus a third admitted floodfill produce a plan that dials the third.
5. **WP5 — trial config and docs.** `peer_test = true` in the public-trial file. `docs/operations/bootstrap-first-peers.md` states the initial 10-second wait, the observed-address rule, and that floodfill stays off. No `specs/support.toml` advertisement change.
6. **WP6 — guards.** Extend the public-join boundary test so `deliver_publication_attempt` does not contain a literal `false` public-dial argument, and so the RFC1918-versus-global comparison does not record `FirewalledLikely`.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A peer-test firewalled result removes the direct host and leaves the publisher on the 10-second wait. A dial failure defers that peer and asks another. A `DeliveryRefused` for a target with no session advances the ladder inside the existing fifteen-target bound. None of these abort the process.

**Cancellation.** The publication task and the pool task already stop on the service cancellation token. SIGTERM remains the shutdown signal. The 10-minute connection allowance is unchanged.

**Restart.** The external candidate is not persisted as a published address across restart. The next session's Address block and a new peer test decide again. The reseeded store on disk is unchanged.

**Contention.** The pool still takes the NetDB lock only to read, and releases it before a dial. The publisher still releases it before a send. Two dials per period stand. The publisher's own delivery timeout stands.

## 9. Compatibility and migration

No config key is added or renamed. Operators who leave `public_dial` and `peer_test` false see no new dial and no observed address on the record. Operators who set `public_dial` without `peer_test` can open sessions and still publish no observed address. The public-trial file is the only config this plan edits. Loopback suites keep their binds.

## 10. Required tests

- The RFC1918 bind plus a globally routable observation does not enter `Firewalled`. A loopback observation that disagrees with the loopback bind still does.
- `ssu2.peer_test = false` does not install the candidate. A confirming outcome installs a direct address whose host is the observation and whose caps do not contain `f`. A firewalled outcome installs no direct host.
- The publisher's dial argument is the configured `public_dial`. A target with a live session is sent the store without a dial. An unpublishable record does not start the fifteen-target cycle.
- The pool's third admitted floodfill is planned when the second candidate's dial has failed and two sessions are already held.
- The boundary guard fails if the publisher passes a literal `false` dial grant, and fails if the NAT comparison records `FirewalledLikely`.
- Ordinary `cargo test` does not dial a public address. The ignored public-join lanes still fail when their environment is missing.

## 11. Exact verification commands

```text
cargo fmt --all --check
cargo test --locked -p i2pr-daemon --lib peer_pool -- --test-threads=1
cargo test --locked -p i2pr-daemon --test public_join_reseed --test public_join_reseed_boundary -- --test-threads=1
cargo test --locked -p i2pr-runtime --lib note_observed -- --test-threads=1
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-adr-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
```

The `note_observed` filter is fixed to the test names WP1 adds. Focused runtime and daemon tests that already cover `ssu2_reachability_contradiction`, `ssu2_observed_address`, and `router_info_publication` are run with `--test-threads=1` in the same pass. An operator rerun of the public trial is recorded in the closure as a local observation. It is not a substitute for Plan 571 or Plan 572.

## 12. Documentation updates

ADR 0045, this plan, the registry row, and the roadmap §6 graph and §7 row. `docs/operations/bootstrap-first-peers.md` gains the initial-interval and observed-address paragraphs in WP5. `specs/protocols/09-ssu2.md` gains a short statement that a globally routable handshake address against a non-routable bind is a candidate. No support-inventory advertisement. ADR 0042 and ADR 0043 are not rewritten.

## 13. Acceptance criteria and stop conditions

**Acceptance.** The offline tests in §10 pass. With `public_dial` and `peer_test` set, a confirming observation becomes the direct SSU2 host and the publisher can send on an existing session or dial under that grant. With those keys unset, no observed address is installed and the publisher does not dial a public floodfill. `caps` has no `f`. `router.version` is `0.9.62`.

**Stop** when the only way to publish is to put the RFC1918 bind in the record, when matching i2pd would require an exploratory tunnel, or when a floodfill's refusal is being answered by adding `f`. Those belong to Plans 433, 493, and 494.

## 14. Closure evidence required

`plans/closure/network-participation/573-status.md` after the tests in §11 have run. The closure states that this is infrastructure: no R1 lookup and no R2 `DeliveryStatus` are claimed. Plan 571 and Plan 572 stay blocked. Plans 493 and 494 stay blocked. ADR 0042 D1 stays unimplemented.

## 15. Handoff notes

After this plan, the live measurement is still the ignored lanes:

- Plan 571 — one session to a reseeded floodfill and one correlated RouterInfo DatabaseLookup. The 2026-12-08 sessions are not that lane's evidence file.
- Plan 572 — a correlated `DeliveryStatus` for the globally routable address, held across one observation TTL, which still depends on Plan 549.
- Plan 433 — exploratory tunnels, which are i2pd's publish path when it cannot dial.
- Plans 493 and 494 — two-family participation and `caps=f`. Deferred. This plan must not be closed by advertising floodfill.
