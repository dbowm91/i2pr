# Plan 572 closure — publish a globally routable address

**Status: blocked — `blocked-delivery-status-not-measured`.** Capability. ADR 0043 R2-public was not measured. Plan 549 is still registered. Plan 571 closed `blocked-session-not-measured`, and that blocked close does not unblock this plan.

- Plan: `plans/implementation/network-participation/572-publish-a-globally-routable-address.md`
- Commits: none. The work is uncommitted in the working tree at `HEAD 4b39b5f9`.

## Stage

`delivery-status-not-measured`.

Two prerequisites are unmet. Plan 549, which keeps `Reachable` across one 30-minute `ValidatedPath` TTL, has no closure. Plan 571 has no passing public session. This tree also has no operator-authorized public egress, which R2-public needs in addition to those two plans.

The ignored test fails when `I2PR_PUBLIC_JOIN_R2_CONFIG` or `I2PR_PUBLIC_JOIN_R2_EVIDENCE` is unset. The explicit `--ignored --exact` run panicked with `missing required env I2PR_PUBLIC_JOIN_R2_CONFIG` and exited 101. After a config that passes the preflight, the same test stops at `delivery-status-not-measured` and does not publish. No evidence file was written. Routine CI does not send this traffic.

Plan 561's R2-LAN measurement is a different tier. The checker rejects `tier=R2-lan`, `address_class=rfc1918`, `address_class=loopback`, and an address literal.

## What landed

- `crates/i2pr-daemon/tests/public_join_lane.rs`: `public_join_r2_publish_a_globally_routable_address` behind `#[ignore]`. The ordinary preflight requires `public_bind` and `publish_bound_address` together, and it requires the bind to pass `Ssu2DialTarget::new_public`. Loopback, RFC1918, and `192.0.2.1` fail that rule. `8.8.8.8` passes the preflight and is not dialed. `public_bind` on `private_lan_qualification` remains a parse error.
- `scripts/check-public-join-r2-evidence.sh`: accepts one sanitized R2-public file (`tier=R2-public`, `ignore_gate=1`, `delivery_status_correlated=1`, `address_class=globally-routable`, a 64-hex `address_sha256`, `reachable_after_ttl=1`, and `local_caps_f`, `local_caps_R`, and `local_caps_C` all 0). It rejects an R2-LAN file, an address literal, a capability letter, and an uncorrelated status. No arguments exits 2.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| Ordinary run skips the ignored test | `cargo test -p i2pr-daemon --test public_join_lane`: 2 passed, 2 ignored |
| Missing environment fails | `--ignored --exact public_join_r2_publish_a_globally_routable_address` exited 101 |
| Checker rejects an R2-LAN file | `bash scripts/check-public-join-r2-evidence.sh --self-test` printed `self-test ok` |
| Correlated DeliveryStatus for a globally routable address, held across one observation TTL | not measured |
| No `f`, `R`, or `C` on the published record | not measured; the checker rejects each letter |
| A pass unblocks Plans 493 and 494 | not applicable; this record is blocked |

## Unblock audit

No registered plan lists Plan 572 as a hard dependency that this record could release. Plans 493 and 494 stay blocked. ADR 0042 D1 still has no plan. Plan 549 stays registered.

## What this plan does not claim

Nothing was published. No DeliveryStatus was received. `Reachable` was not observed across a TTL. No UPnP or NAT-PMP was added. `router.version` stays `0.9.62`. ADR 0043 was not edited.

## Findings

The missing measurement is the blocker. Plan 549's sustain and Plan 571's session are both absent, so there is no public publish path to debug in this tree. No critical, high, or medium source defect was found on the preflight.
