# Plan 575 — SessionConfirmed names the address public peers see

**Status:** registered.
**Subsystem:** network-participation. **Classification:** infrastructure.
**Registered:** 2026-12-08.
**Depends on:** ADR 0047. Plan 573 is closed (a peer-reported global address stays a candidate; the publisher waits while the record has no publishable direct host). Plan 574 stays registered and is not a hard dependency. Plans 571 and 572 stay blocked and are not hard dependencies.

## 1. Objective

On a public-internet socket whose bind is not globally routable, the RouterInfo carried in SessionConfirmed is one a pinned i2pd 2.61.0 and pinned Java I2P 2.13.0 will accept into the data phase.

That record names the operator's external IPv4 and the forwarded port, or it names no host and carries i2pd's unpublished SSU2 address. It does not name the LAN bind.

This plan does not claim that a live peer answered. That measurement is Plan 576.

## 2. Why ready

ADR 0047 is accepted. The defect is measured. The Plan 574 trial on 2026-12-08 handed a RouterInfo DatabaseLookup to peer `0a2fbb22` and retransmitted I2NP id `1244270` at 19:42:28Z, +1s, +2s, +4s, and +8s. No `participant lookup reply` was logged. Reachability stayed `ObservedUnconfirmed` with only `local-configured-bind`. This host's public IPv4, read the same day, is `96.236.59.180`. The RouterInfo names `192.168.182.143`.

Pinned i2pd drops SessionConfirmed before `Established()` when the SSU2 host is in `192.168.0.0/16` or is a published host other than the packet source. Pinned Java destroys the session on that mismatch and accepts a missing host when the caps name IPv4 and the intro key is present. Both are cited in ADR 0047. No further protocol decision is open.

The identity generator, the install gate, and the SSU2 address parser are the owners. No new crate is required.

## 3. Current implementation evidence

`generate_operator_bind_identity_with_keys` writes `host` from the bind string (`crates/i2pr-daemon/src/router_i2np.rs`, `generate_identity_with_keys`). The public-trial file sets `bind_ipv4 = "192.168.182.143"`, `port = 17654`, `public_bind = true`, and `publish_bound_address = false`. There is no external-address key. `96.236.59.180` appears nowhere in the tree.

`install_local_router_info_inner` accepts a direct SSU2 host when it equals the bound socket or a peer-test-confirmed global endpoint. `Ssu2AddressClass::UnpublishedStatic` is refused. The address parser refuses a port without a host and an intro key without a host (`crates/i2pr-transport-ssu2/src/address.rs`). The publication snapshot that omits the host also omits the intro key (`firewalled_snapshot`). Java's `gotRI` rejects a missing intro key, and i2pd does not store an SSU2 address that failed the intro-key check. That snapshot is not the unpublished form.

`record_has_publishable_direct_address` treats any globally routable direct host as publishable. A peer-reported host is installed only after `DirectReachabilityConfirmed` (Plan 573). An operator-declared host has no key, so that path never runs for `96.236.59.180`.

## 4. Invariants

1. **ADR 0047.** A public-internet bind that is not globally routable is not the SSU2 `host` in SessionConfirmed. `publish_bound_address` stays the only permission that publishes the bind, and the trial leaves it false.
2. **ADR 0045 stands for a peer-reported address.** A handshake observation does not replace the declared external host, and it is not installed as the direct host, until a peer test confirms it. A firewalled verdict removes a direct host, including one that came from `external_ipv4`.
3. **The unpublished form is i2pd's, not the static-and-version snapshot.** It carries the static key, the intro key, the port, and IPv4 caps, and it carries no host. `published` is false in the sense i2pd uses: no host.
4. **Caps stay honest.** The declared-host address carries `B`, and `C` only while the introducer role is live. Unconditional `BC` and `caps=f` are refused. `router.version` stays `0.9.62`.
5. **ADR 0042 D1 stands.** `external_ipv4` defaults absent. No compiled default turns on. Private-LAN qualification still names its RFC1918 bind.
6. **The address is not a constant.** Library tests use `8.8.8.8` or another globally routable unicast that `is_globally_routable_unicast` accepts. They do not use `192.0.2.0/24`, `198.51.100.0/24`, or `203.0.113.0/24`. They do not embed `96.236.59.180`.
7. **Plans 571, 572, and 573 are not rewritten.**

## 5. Scope

### 5.1 In scope

- Optional `[ssu2] external_ipv4`. Absent by default. When set, a globally routable IPv4. The port is the existing `ssu2.port`. Setting it together with `publish_bound_address` is a configuration error: those keys name different addresses on a NAT host. Setting it under `qualification_profile = "private_lan"` is a configuration error: that profile's peers see the LAN bind.
- The public-bind identity uses `external_ipv4` and `ssu2.port` as the direct SSU2 host when the key is set and the bind is not globally routable.
- When the key is absent on that same bind, the identity uses i2pd's unpublished address: static key, intro key, port, caps containing `4`, no host. The address parser accepts that option set. It still refuses a host without a port.
- The install gate accepts a direct host that equals the configured external address, and it accepts the unpublished form when no external address is configured. It still refuses a direct RFC1918 host while `publish_bound_address` is false.
- A firewalled peer-test result clears the declared direct host so the next record is the unpublished form.
- The public-trial file sets `external_ipv4 = "96.236.59.180"` after the implementer re-reads this host's public IPv4. The 2026-12-08 reading was that address. A different reading is written instead, and the closure says so. The bind stays `192.168.182.143`.
- Offline tests for the two forms, the config refusals, and the install gate.

### 5.2 Out of scope

- The live peer-acceptance run (Plan 576).
- Changing Plan 574's pass bar. A locally logged `ssu2_outbound_dial_established` remains that plan's session fact and is not this plan's claim.
- Exploratory tunnels, SAM, I2CP, NTCP2, transit, floodfill, `caps=f`, and hole punching.
- IPv6. This host's forward is IPv4.
- Rewriting ADR 0045 or any closed or blocked closure.

### 5.3 Explicitly refused

- Publishing `192.168.182.143` on the public path so a session will "establish" locally.
- Hardcoding `96.236.59.180` in `i2pr-daemon`, `i2pr-runtime`, or `i2pr-transport-ssu2`.
- Reusing `firewalled_snapshot`'s intro-key-less options as the unpublished address.
- Copying i2pd's unconditional `BC` onto the declared host.
- Treating a documentation-range address as globally routable in a test.

## 6. Required production changes

`RawSsu2Config` gains optional `external_ipv4`. `deny_unknown_fields` stays. The default is absent.

`generate_identity_with_keys` for the operator-bind path takes the external address when the key is set. The options are `host`, `port`, `v=2`, `s`, `i`, and `caps` of `B` or `BC` per invariant 4. When the key is absent, the options are `port`, `v=2`, `s`, `i`, and `caps` containing `4`, with no `host`.

`Ssu2RouterAddress::from_parsed` accepts port and intro key without host. Host without port stays an error. Intro key without host and without port stays an error, because i2pd's unpublished form includes the port. The class of that address is the unpublished form, distinct from a direct endpoint.

`install_local_router_info_inner` accepts the declared global endpoint when it equals `external_ipv4` and `ssu2.port`, and accepts the unpublished form when `external_ipv4` is absent. A direct host that equals only the non-routable bind is still refused on this path.

The peer-test firewalled arm clears a declared direct host. It does not clear it on `ObservedUnconfirmed` or on a missing verdict.

`record_has_publishable_direct_address` needs no new predicate: a globally routable declared host is publishable, which is i2pd's configured-host publish, and the unpublished form has no host, so the 10-second wait still applies. The RFC1918 bind stays unpublishable.

No new crate, dependency, listener, or socket. `Cargo.lock` stays byte-identical unless a floor step forces a lock refresh that this plan did not cause; that refresh is a stop, not a silent edit.

## 7. Work packages

1. **WP1 — the key and the two records.** Parse `external_ipv4`. Build the declared-host record and the unpublished record. Refuse the combinations in §5.1.
2. **WP2 — the parser and the install gate.** Accept i2pd's unpublished option set. Accept the declared global host that is not the bound socket. Keep the RFC1918 refusal.
3. **WP3 — a firewalled verdict clears the declared host.** The next installed record is the unpublished form. A missing verdict does not.
4. **WP4 — the trial file and the docs.** Set `external_ipv4` from a fresh reading of this host's public IPv4. State in the trial README that the bind and that address are different.
5. **WP5 — offline tests.** No live socket to a public peer. Plan 576 owns that run.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A config value that is not a globally routable IPv4 fails at parse. An install of a LAN host on the public path fails closed. A parser change that accepts a host without a port is a defect.

**Cancellation.** No long-running task is added. Existing shutdown is unchanged.

**Restart.** The new record is built at process start from the config and the persisted transport keys. A restarted process does not keep a declared host that the config no longer sets.

**Contention.** The identity is installed before the peer pool dials. Publication keeps its own cycle. This plan does not call `begin_cycle`.

## 9. Compatibility and migration

Existing configs that omit `external_ipv4` keep parsing. On a public bind that is not globally routable, the handshake record changes from the LAN host to the unpublished form. That is the compatible change. Private-LAN and loopback records stay as they are. On-disk identity keys are not rotated. The trial data directory is not deleted.

## 10. Required tests

- Operator-bind identity with `external_ipv4 = 8.8.8.8` and port `17654` encodes `host=8.8.8.8` and does not encode `192.168.182.143`.
- The same identity with the key absent encodes no `host`, and encodes `port`, `i`, `s`, `v=2`, and caps containing `4`. The parser accepts that encoding.
- `192.168.182.143`, `127.0.0.1`, `0.0.0.0`, and `203.0.113.1` are refused as `external_ipv4`.
- `external_ipv4` with `publish_bound_address = true` is refused. `external_ipv4` with `qualification_profile = "private_lan"` is refused.
- The install gate accepts `8.8.8.8` when that is the configured external address and the socket is bound to an RFC1918 address, and it rejects `192.168.182.143` as the direct host while `publish_bound_address` is false.
- A firewalled peer-test result removes `8.8.8.8` from the installed record. `ObservedUnconfirmed` does not.
- Private-LAN identity generation still names its RFC1918 bind.

## 11. Verification commands

```text
cargo test --locked -p i2pr-transport-ssu2 --all-targets
cargo test --locked -p i2pr-daemon --test public_join_membership_boundary -- --test-threads=1
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-adr-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
```

Add the new daemon test to that list in the closure, with `--test-threads=1`. The routine floor is named if it was not run. No public socket is opened by these commands.

## 12. Documentation

- ADR 0047 is the decision.
- `docs/operations/public-trial/README.md` and `i2pr.toml` distinguish the bind `192.168.182.143` from `external_ipv4`.
- `specs/protocols/09-ssu2.md` gains a short statement that a public-internet SessionConfirmed uses the declared external host or the unpublished address, and does not use a non-routable bind. No support row. No advertisement.

## 13. Acceptance criteria

The closure may say the handshake record is public-acceptable only when the offline tests show both forms and the refusals, and the trial file names a globally routable `external_ipv4` that a fresh reading of this host confirmed. It may not say a peer accepted the session. That sentence belongs to Plan 576.

## 14. Stop conditions

- The unpublished form cannot be represented without accepting a host that has no port.
- The only installable public record is the RFC1918 bind.
- The implementer hardcodes `96.236.59.180` outside the trial file.
- Any edit to `plans/closure/network-participation/571-status.md`, `572-status.md`, or `573-status.md`.

## 15. Closure evidence required

The matrix covers the declared-host encoding, the unpublished encoding, each config refusal, the install-gate pair, the firewalled clear, and the statement that no live peer was contacted. Commands are labeled local. `router.version` and the advertised count are unchanged.

## 16. Handoff notes

Implement WP1 through WP5. Do not start the public-trial process. Do not describe the 2026-12-08 trials as a peer acceptance. Plan 576 is the authorized run, after this plan has closed.
