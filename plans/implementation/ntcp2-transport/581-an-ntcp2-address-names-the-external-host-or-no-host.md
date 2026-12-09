# Plan 581 — an NTCP2 address names the external host or no host

**Status:** registered.
**Subsystem:** ntcp2-transport. **Classification:** infrastructure.
**Registered:** 2026-12-08.
**Depends on:** Plan 578 closed and ADR 0048. Plan 579 closed, so a published address has a composition to attach to. Plan 496 stays the private-LAN rule and is not rewritten. Plan 580 may land in parallel after 579; this plan does not depend on it.
**Posture:** Public I2P. The address this plan builds is the one a public peer would see: `ssu2.external_ipv4` on the public forward. The live network is that public path. Plan 496's RFC1918 bind remains that plan's published address and is not this plan's pass. Tests use `203.0.113.10`. They do not use the private-LAN lab.

## 1. Objective

On a public path, a published NTCP2 address names `ssu2.external_ipv4` and `transport.ntcp2.listen_port`, or the address is absent from the RouterInfo. It does not name the bound socket when that socket is not globally routable.

## 2. Why ready

ADR 0048 decided the host. `published_ntcp2_address` in `crates/i2pr-daemon/src/router_i2np.rs` copies the `SocketAddr` it is given into `host` and `port`. The caller that has a bound socket today would hand it `192.168.182.143`. ADR 0047 already records that public peers drop a record naming that prefix. Plan 578 refuses `publish_bound_address` on that bind at parse time. This plan is the builder that makes the legal public address the external host, so a later grant cannot fall through to the bind.

## 3. Current implementation evidence

The function's comment says the published address is the endpoint the socket bound. There is no external-host argument. SSU2 already has the declared-external and unpublished forms from Plan 575. NTCP2 has neither.

## 4. Invariants

1. **The public host is `ssu2.external_ipv4`.** The port is the NTCP2 listen port. There is no second IPv4 key.
2. **Absent external host, the public record has no NTCP2 address.** The withhold is counted. The bind is not substituted.
3. **The private-LAN profile still publishes its bind.** Plan 496's peers see that address. This plan's public-path rule does not apply there.
4. **The static key and IV stay the transport identity's.** The builder does not mint keys.
5. **SSU2 bytes stay Plan 575's.** This plan edits the NTCP2 address only.
6. **The public form is the pass.** Encoding `203.0.113.10` is the accepted public case. Encoding a loopback or RFC1918 host on the public path fails the test. The private-LAN case exists so Plan 496 stays intact. It does not close this plan by itself.

## 5. Scope

### 5.1 In scope

- `published_ntcp2_address` gains the external host as an explicit input for the public path. A public call with a non-routable bind and no external host returns the existing withhold, not an address.
- A public call with `203.0.113.10` produces `host=203.0.113.10` and the listen port, while the socket remains bound to a non-routable address in the test.
- The private-LAN call still produces the bind.
- The publication task uses this function only when the operator has granted publication. Plan 579's withhold stays the path when the grant is absent.

### 5.2 Out of scope

- Enabling publication in the trial file. Plan 582's first proof keeps `publish_bound_address` false.
- Inbound NTCP2 acceptance on the public host as a measured capability. The address form is the deliverable. A live inbound session is later evidence.
- Plan 435.

### 5.3 Explicitly refused

- Copying `192.168.182.143` into `host` on the public path.
- Hardcoding the operator's public IPv4.
- Omitting the static key or the IV to make a peer accept the record.

## 6. Required production changes

The public-path builder takes the external IPv4 and the listen port. The bound socket remains the listener's bind and is not the published host. The private-LAN builder keeps the bound endpoint. Callers in the publication task pass the external host from the SSU2 config when the public path is selected.

No new config key. No dependency.

## 7. Work packages

1. **WP1 — the builder.** Public path plus external host yields that host. Public path without it yields no address. Private-LAN path yields the bind.
2. **WP2 — the caller.** The publication refresh uses WP1. A grant without an external host on the public path counts the withhold.
3. **WP3 — the boundary test.** Assert the encoded `host` option. Include the LAN-bind negative.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** An encoded public record whose NTCP2 host is the bind fails the test. Fix the builder.

**Cancellation.** No session and no socket beyond the existing listener.

**Restart.** The next publication tick rebuilds the address from the config. A changed `external_ipv4` appears on the next granted refresh.

**Contention.** None beyond the publication tick Plan 579 already serializes.

## 9. Compatibility and migration

Private-LAN published addresses stay the bind. Public configs that do not grant publication stay SSU2-only, as Plan 579 left them. No on-disk migration.

## 10. Required tests

- The three builder cases in WP1.
- The Plan 575 SSU2 address-boundary test still passes, so this change did not alter the SSU2 host.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --test router_info_publication_address_boundary -- --test-threads=1
python3 scripts/check-plan-registry-drift.py
```

The closure names the new NTCP2 host test's exact command.

## 12. Documentation

- `specs/protocols/03-ntcp2.md` states that a public published host is `ssu2.external_ipv4` and that a missing declaration withholds the address.
- No support-inventory change.

## 13. Acceptance criteria

A public publication grant with `external_ipv4 = 203.0.113.10` and listen port `17654` encodes that host and port. The same grant with the key absent encodes no NTCP2 address. A private-LAN publication still encodes the RFC1918 bind. No test encodes `192.168.182.143` as a public NTCP2 host.

## 14. Stop conditions

- Plan 578 or 579 is not closed.
- The builder needs a new config key to avoid naming the bind.
- Any edit to the Plan 496 or 575 closure records.
- The closure's passing record is a private-LAN or loopback host.

## 15. Closure evidence required

The matrix shows the three encoded forms and the SSU2 boundary test result. No live peer was contacted.

## 16. Handoff notes

Plan 582 may enable the listener and `public_dial`. It keeps `publish_bound_address` false for the first proof. This plan is what makes a later grant safe.
