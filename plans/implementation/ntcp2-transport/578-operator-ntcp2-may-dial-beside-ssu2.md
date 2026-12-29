# Plan 578 — operator NTCP2 may dial beside SSU2

**Status:** registered.
**Subsystem:** ntcp2-transport. **Classification:** invariant.
**Registered:** 2026-12-08.
**Depends on:** ADR 0048, accepted with this plan. Plan 553 is closed and its closure is not rewritten. Plan 496 is closed for the private-LAN profile. Plan 435 stays blocked and is not a dependency.
**Posture:** Public I2P. This plan makes the config that dials the public network legal. The token `qualification_profile = "controlled_loopback"` is the existing parse gate for `public_dial`. It is not a loopback test, and this plan does not add a loopback or private-LAN acceptance path. A later live pass is Plan 582, against a public peer. Plan 496's RFC1918 profile stays that plan's scope.

## 1. Objective

An operator config may enable NTCP2 outbound next to the public SSU2 trial keys, and the posture guard accepts that shape while a default config still binds no NTCP2 socket and publishes no NTCP2 address.

## 2. Why ready

ADR 0048 is the decision. The keys already exist: `transport.ntcp2.enabled` defaults false, `listen_port` defaults 0, and `public_dial` is refused unless `qualification_profile` is `controlled_loopback`. The public-trial SSU2 block already uses that profile. What the tree still says, in Plan 553's guard and in `specs/CONFORMANCE.md`, is that production is SSU2-only with no operator exception.

## 3. Current implementation evidence

`crates/i2pr-daemon/tests/ntcp2_posture_boundary.rs` is the Plan 553 guard. `default_ntcp2_enabled` returns false and `default_ntcp2_listen_port` returns 0 in `crates/i2pr-daemon/src/config.rs`. The public-trial file has no `[transport.ntcp2]` table. Controlled-loopback NTCP2 product passes (Plans 456, 459, 461, 467, 469, 475) are not this plan's evidence and are not promoted.

## 4. Invariants

1. **The default stays off.** A config that omits NTCP2 parses, binds no NTCP2 listener, and publishes no NTCP2 address.
2. **The opt-in is explicit.** `enabled`, `public_dial = true`, and `listen_port` at least 1024, with `publish_bound_address = false`. The existing parse gate for `public_dial` is the token `qualification_profile = "controlled_loopback"`. That token unlocks a public dial. It is not permission to pass this work on a loopback or private-LAN peer.
3. **That opt-in may sit beside the SSU2 public-trial keys.** `ssu2.public_bind`, `ssu2.public_dial`, and `ssu2.external_ipv4` stay valid in the same file.
4. **Nothing is advertised.** `specs/support.toml` gains no `advertised = true`. `router.version` stays `0.9.62`.
5. **Plan 553's closure stays.** The guard is extended with a new accepted shape. Existing refusal cases stay refusals.
6. **Plan 435 stays blocked.** This plan does not dial a peer and does not claim stock interoperability.
7. **No local-network pass.** The guard's accepted fixture is the public-trial shape: `public_dial` set, external host a globally routable literal, bind not the published host. A fixture whose peer or published host is loopback or RFC1918 is a refusal, not the new accepted case.

## 5. Scope

### 5.1 In scope

- The posture guard's new accepted fixture: SSU2 public-trial keys plus the NTCP2 opt-in in invariant 2.
- The guard's existing default-off fixture, still a refusal of any published NTCP2 address.
- One paragraph in `specs/CONFORMANCE.md` that cites ADR 0048 and states the default and the opt-in. The paragraph does not say NTCP2 is supported or advertised.
- A parse test that the combined file is accepted and that `publish_bound_address = true` on a non-routable public bind is still refused. Plan 581 owns the address bytes; this plan owns the config decision.

### 5.2 Out of scope

- Binding the socket in the SSU2 publication task (Plan 579).
- Dial admission (Plan 580).
- The published host form (Plan 581).
- A live peer (Plan 582).
- Plan 435's two-family matrix.

### 5.3 Explicitly refused

- Changing `default_ntcp2_enabled` to true.
- Deleting a Plan 553 refusal to make the new fixture pass.
- Writing `96.236.59.180` into the guard as a required address. The fixture uses a routable literal such as `203.0.113.10`.

## 6. Required production changes

Config normalization accepts the combined shape and refuses `publish_bound_address` on a public path whose bind is not globally routable. The posture test pins both. `specs/CONFORMANCE.md` states ADR 0048 in the NTCP2 posture paragraph.

No new config key. No listener opened by this plan. No dependency change.

## 7. Work packages

1. **WP1 — the accepted shape.** Extend normalization so the opt-in parses beside the SSU2 public keys, with `publish_bound_address` false.
2. **WP2 — the refusal.** `publish_bound_address = true` while the NTCP2 bind is not globally routable fails at parse on the public path. The private-LAN profile's RFC1918 bind stays valid under Plan 496.
3. **WP3 — the guard and the conformance paragraph.** Add the fixture. Re-derive the existing Plan 553 cases and keep them.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A parse that accepts the default as NTCP2-enabled, or accepts a LAN publish on the public path, fails the plan. Fix it in this plan.

**Cancellation.** No process and no socket. Nothing to cancel.

**Restart.** Not applicable. The change is a config rule and a test.

**Contention.** None. No port and no data directory.

## 9. Compatibility and migration

Existing configs that omit NTCP2 parse as they do today. The private-LAN profile's keys keep their Plan 496 meaning. No migration of stored RouterInfo.

## 10. Required tests

- `ntcp2_posture_boundary` covers the new accepted shape and the LAN-publish refusal, and the previous default-off cases still fail closed.
- A config parse test for the combined TOML.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --test ntcp2_posture_boundary -- --test-threads=1
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
python3 scripts/check-adr-number-uniqueness.py
```

The routine floor is named in the closure if it was not run.

## 12. Documentation

- `specs/CONFORMANCE.md` gains the ADR 0048 paragraph.
- No `specs/support.toml` advertisement change.
- The public-trial file is not modified in this plan. Plan 582 adds the NTCP2 block when the live run is authorized.

## 13. Acceptance criteria

The posture test accepts the opt-in beside SSU2 and rejects a default config that publishes NTCP2. The LAN-publish case fails at parse. `advertised` stays false. Plan 553's closure file is byte-identical.

## 14. Stop conditions

- ADR 0048 is not accepted.
- The only way to accept the opt-in is to delete a Plan 553 refusal or to set `advertised = true`.
- Any edit to the Plan 553, 496, or 558 closure records.
- The accepted fixture is a loopback listener talking to a loopback or private-LAN peer.

## 15. Closure evidence required

The matrix maps each invariant to the test that pins it, quotes the conformance paragraph, and records that no socket was opened and no closure was rewritten.

## 16. Handoff notes

Plan 579 starts after this closure. Do not wire `refresh_ntcp2` in this plan. Do not describe the loopback NTCP2 passes as production evidence.
