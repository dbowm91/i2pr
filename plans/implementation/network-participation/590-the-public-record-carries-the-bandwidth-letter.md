# Plan 590 — the public record carries the bandwidth letter

**Status:** passed. Closure: `plans/closure/network-participation/590-status.md`.
**Subsystem:** network-participation. **Classification:** infrastructure.
**Registered:** 2026-12-11.
**Depends on:** Plan 581 passed. The bandwidth class is already derived from an enabled governor and a share. Plan 577 is not a dependency. Plan 435 stays blocked.
**Posture:** No live socket. This plan makes the published public RouterInfo say what the bandwidth governor already enforces.

## 1. Objective

When bandwidth enforcement is on, the RouterInfo published for the public trial carries the capacity letter that governor derives, on the declared external host, with no `caps=f` and no loopback host. Peers that select transit hops by that letter can see it. The loopback builders stay loopback-only.

## 2. Why ready

`CapacityEligibility` derives a `BandwidthClass` from the enabled governor and the operator share. The letter is the class's capability character (`K` through `X`). The builders that append it, `build_controlled_addressed_with_bandwidth_class` and the dual floodfill forms, call `dual_loopback_addresses_valid` and refuse any other host. The public trial publishes `ssu2.external_ipv4` with `publish_bound_address` false. That record's options are `router.version` and `netId` only, so a peer classifier treats it as untracked.

Plan 584 showed a peer will still probe that classless record: `258303d4` sent `ShortTunnelBuild` on an inbound NTCP2 session. Plan 588 then enabled bandwidth and participation for 30 minutes and received no inbound session. The bandwidth path could not sign the public host, so the letter never left the process. Local participation is not a field in the RouterInfo. Java selects hops from profiled high-capacity routers. An untracked record is not that set.

## 3. Current implementation evidence

`controlled_router_options` sets `router.version` to `0.9.62` and `netId` to `2`. `supports_floodfill_role` is true for `N` and above. A below-floor class is supposed to publish an addressed record without `f`. Both compositions require loopback addresses. `decode_controlled_dual_addresses` fails a public host before either form is installed. The public NTCP2 address path does not consult `CapacityEligibility`.

## 4. Invariants

1. **The letter is the enforced class.** The character on the public record is the one `CapacityEligibility` returns for that governor and share. A disabled governor publishes no letter. A stale permit publishes no letter.
2. **The host is the public host.** The address names `ssu2.external_ipv4`. A loopback or RFC1918 host is refused on this path. `publish_bound_address` stays false.
3. **No floodfill flag.** The public form does not contain `f`, including when the class is `N` or above. The floodfill builders are not the publisher for this record.
4. **The loopback forms stay loopback.** `dual_loopback_addresses_valid` is not weakened so a public host can pass through it.
5. **The version stays.** `router.version` stays `0.9.62`. No reachability letter is added by this plan. Plan 577 still owns a confirmed peer test.

## 5. Scope

### 5.1 In scope

- One builder for the already-published public dual record that appends the derived letter and refuses `f`.
- The publication tick uses it when bandwidth enforcement is on and the public NTCP2 address is the one being installed.
- Unit tests for the letter, the refused loopback host, the refused `f`, and the disabled-governor case.

### 5.2 Out of scope

- A live transit window. Plan 592.
- Raising share or rates so the letter is a higher class.
- `caps=f`, an `R` letter, or a version edit.

### 5.3 Explicitly refused

- Routing the public host through `dual_loopback_addresses_valid`.
- Publishing `f` because the class is at the floodfill floor.
- Treating the unit test's class `N` fixture as the only letter this path may emit. The letter follows the governor.

## 6. Required production changes

A public addressed builder that takes the derived class and the already validated public addresses, appends the letter beside the existing options, and signs. The publication tick calls it only when enforcement is on and the public address installed. Failure leaves the previous public record in place and logs the refusal. No new crate and no new dependency.

## 7. Work packages

1. **WP1 — the builder.** Letter from the class. Options keep `router.version` and `netId`. No `f`. Public host required.
2. **WP2 — the tick.** Bandwidth on and a public NTCP2 address: install this form. Bandwidth off: today's classless public record. Loopback activation is unchanged.
3. **WP3 — the tests.** The share and rates that already derive `N` in `CapacityEligibility` produce `N` on a public host. A loopback host is rejected. `f` is absent. A disabled governor does not add a letter.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A builder refusal does not install a record and does not fall through to `caps=f` or to a loopback host. The previous public record remains.

**Cancellation.** No process is started for this plan.

**Restart.** Not applicable. The tick is the existing publication tick.

**Contention.** One publisher. The loopback floodfill activation and this path do not both install on a public-host trial.

## 9. Compatibility and migration

No wire change beyond the `caps` option of our own RouterInfo. Peers that ignore an unknown letter behave as they do today. The committed trial file does not enable bandwidth. A trial file without bandwidth still publishes the classless record.

## 10. Required tests

- Public host, enabled governor, derived class `N`: the signed record's `caps` contains `N` and does not contain `f`.
- Loopback host: the public builder returns the existing invalid-address error.
- Disabled governor: the public record has no capacity letter.
- `router.version` remains `0.9.62`.

## 11. Verification commands

```text
cargo test --locked -p i2pr-netdb --lib public_bandwidth_letter -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib public_bandwidth_letter -- --test-threads=1
```

No live process. No evidence file under `docs/operations/public-trial/`.

## 12. Documentation

The trial README states that bandwidth enforcement on a public run puts the derived letter on the published record and does not set `caps=f`. No inventory advertisement.

## 13. Acceptance criteria

The tests in §10 pass. The public builder is what the publication tick calls for a public host with enforcement on. `dual_loopback_addresses_valid` still rejects a non-loopback host. No support surface is advertised.

## 14. Stop conditions

- The loopback gate is widened to accept the public host.
- The public record gains `f` or a version other than `0.9.62`.
- A live router is started to close this plan.

## 15. Closure evidence required

The test names and their results. No sanitized network file. Plan 588's closure is not rewritten.

## 16. Handoff notes

The class owner is `crates/i2pr-daemon/src/bandwidth_eligibility.rs`. The loopback builders stay in `crates/i2pr-netdb/src/local.rs`. The public install owner is `crates/i2pr-daemon/src/router_info_publication_task.rs`. Plan 592 consumes this letter on a process that has also passed Plan 589. This plan may proceed beside Plan 589 and Plan 591.
