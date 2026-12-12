# Plan 572 — publish a globally routable address

**Status:** blocked-delivery-status-not-measured. See `plans/closure/network-participation/572-status.md`. Plan 549 is still registered. Plan 571 closed blocked, which does not unblock this plan.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-08.
**Depends on:** Plan 549 (a stable session keeps `ValidatedPath`, so `Reachable` survives one observation TTL) and Plan 571 (one measured SSU2 session to a public floodfill, ADR 0043 R1).

## 1. Objective

On one authorized run, the router publishes its own signed RouterInfo naming its globally routable SSU2 address and receives a `DeliveryStatus` correlated to that publication.

That is ADR 0043 R2-public. R2-LAN (Plan 561) is the mechanism on RFC1918. It does not satisfy this plan.

## 2. Why ready

Not executable yet. Both hard dependencies are open.

- Plan 549 is registered. Plan 547 measured the floodfill role withdrawing when `ValidatedPath` aged out at 30 minutes. A public publication that dies on the same timer would not be a join.
- Plan 571 is blocked on Plan 570 and on a public host. Publishing before a session to a public floodfill exists repeats the `RefusedNoTarget` loop Plan 547 measured, against a larger network.

The publication machinery for a direct DatabaseStore with a nonzero reply token, retry to the next closest floodfill, re-dating, and delivery off the transport loop is closed (Plans 515–519). `ssu2.publish_bound_address` is the publish permission (Plan 546's key, implemented on the SSU2 path; ADR 0043 D2). It is default-off and does not advertise.

i2pd 2.61.0 publishes to the closest floodfill it has not yet asked, with a fresh reply token, and treats `DeliveryStatus` as confirmation (`libi2pd/RouterContext.cpp` `Publish`). When it has no direct session it falls back to exploratory tunnels. This plan uses the direct session Plan 571 established. Tunnel-carried publication stays on Plan 433.

The specification expects a published RouterInfo to carry `netId` 2 and `router.version`. Both are already on the controlled record (`crates/i2pr-netdb/src/local.rs`). Bandwidth letters and `R`/`U` are expected by the network-database overview and are not required for a floodfill to store a record. This plan does not invent a bandwidth class. Plan 437 owns a truthful class. Reachability letters stay behind Plan 560's advertisement permit, which refuses until R3.

## 3. Current implementation evidence

R2-public is "reachable in configuration and measured on nothing" (ADR 0043, implementation status 2026-12-06). R2-LAN was measured with `lab_peers` (Plan 561): three `DeliveryStatus` acknowledgements for records naming RFC1918 addresses, and the closure states a lab confirmation cannot become capability evidence.

`publication_material` refuses while reachability is below `Reachable`. That refusal is correct. Plan 549 is what makes `Reachable` hold on a quiet session.

## 4. Invariants

1. **The record names the address the socket bound, and only while reachability admits it.** `public_bind` and `publish_bound_address` are both required. Either one alone stays a refusal, as today.
2. **No capability letter.** The published `caps` gain no `f`, no `R`, and no `C`. Plan 560's permit stays a refusal. A `DeliveryStatus` does not become R3.
3. **Correlation.** The `DeliveryStatus` token matches the token on the DatabaseStore this cycle sent. A status for a different token is not a pass.
4. **One run, sanitized evidence, missing environment fails.** Same gate shape as Plan 571. Routine CI does not send the traffic.
5. **Defaults stay off.** ADR 0042 D4 (role switches and address publication as defaults) is not this plan.
6. **`router.version` stays `0.9.62`.** The spec table for API 0.9.68 already names that version as the minimum a floodfill will accept a store from. Raising it claims features this tree has not implemented (`0.9.65` tunnel-build bandwidth, `0.9.66` LeaseSet2 service-record options, `0.9.68` tunnel testing).

## 5. Scope

### 5.1 In scope

- The lane config adds `public_bind` and `publish_bound_address` to a passing Plan 571 configuration. The bind is the operator's globally routable address, explicit in the config, not discovered by UPnP or NAT-PMP. This tree has no port mapper; adding one is a different plan.
- The publisher's existing cycle sends the re-dated local record to a floodfill selected by `select_version_gated_floodfills` from the reseeded store.
- The oracle: one correlated `DeliveryStatus`, and the exported local record contains the configured address and does not contain `f`.
- The run lasts long enough to cross one 30-minute observation TTL after the session is established, so Plan 549's sustain is part of the evidence rather than assumed. If 549 has not actually held `Reachable` across that window, this plan stops. It does not weaken the TTL.

### 5.2 Out of scope

- `caps=f`, transit, introducer advertisement (Plans 493, 494, 560).
- Being selected by a stock peer (R3). A floodfill storing our record is not a stock router choosing us as a tunnel hop.
- NTCP2 addresses on the record (Plan 558's publication route stays unused; Plan 553 stands).
- UPnP, NAT-PMP, or an implicit external address. Emissary's published configuration uses those. We do not add them here.
- Client traffic through the published router (Plan 433).

### 5.3 Explicitly refused

- Publishing a loopback or RFC1918 address and calling it R2-public.
- Holding the process open with a repeated handshake just to refresh `ValidatedPath`, if Plan 549's re-validation is the owner of that refresh.
- Editing ADR 0043 in this plan. A pass is recorded in the closure. A later ADR amends the decision table.

## 6. Required production changes

None are authorized in advance. The keys and the publication cycle exist. A source defect that prevents the correlated status (wrong token, record refused by our own publish gate, dial scope dropping the floodfill) is fixed here with a regression that uses the Plan 570 fixture and does not open a public socket, then the live row is rerun once.

## 7. Work packages

1. **WP1 — config gate.** The ignored test refuses a config that sets `publish_bound_address` without `public_bind`, or that binds an RFC1918 or loopback address, before any session.
2. **WP2 — evidence checker.** Requires a correlated `DeliveryStatus`, the address family of the published host (globally routable, not the literal if the checker can avoid storing it — store a hash of the address and the prefix class), and the absence of `f` / `R` / `C`. `--self-test` rejects an R2-LAN file reused as R2-public.
3. **WP3 — one authorized run**, after Plans 549 and 571 have passing closures. Hold across one observation TTL. Record whether `Reachable` held and whether the status arrived before and after that window.
4. **WP4 — closure.** Pass only with the correlated status and `Reachable` still true at the end of the window.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** `RefusedNoTarget`, an unconfirmed cycle, and a reachability withdrawal are different outcomes. Each ends the run non-zero.

**Cancellation.** The existing publication deadline bounds one cycle. The TTL wait is one 30-minute window plus the publication interval, and it is the run's declared deadline, not a sleep added to the product.

**Restart.** One process for the window. A restart mid-window is a failed attempt.

**Contention.** The publication cycle's existing cap of fifteen floodfills stands.

## 9. Compatibility and migration

The operator config is not shipped as a default and not as a validating example in `anchors/`. Loopback and private-LAN publication behavior is unchanged.

## 10. Required tests

- Checker `--self-test`, including "an R2-LAN evidence file is not R2-public".
- The ignored test is compiled and skipped by an ordinary `cargo test`.
- Explicit run with the environment unset fails.
- The live run once both dependencies have passing closures and the operator authorizes the host.

## 11. Exact verification commands

Ordinary:

```text
cargo test --locked -p i2pr-daemon --test <lane> -- --test-threads=1
bash scripts/check-public-join-r2-evidence.sh --self-test
```

Authorized:

```text
cargo test --locked -p i2pr-daemon --test <lane> -- --ignored --exact --test-threads=1
bash scripts/check-public-join-r2-evidence.sh <evidence-file>
```

Names are fixed when the files land. The ordinary commands do not send public traffic.

## 12. Documentation updates

Closure record, registry row, roadmap row. No `specs/support.toml` advertisement change. No ADR rewrite.

## 13. Acceptance criteria and stop conditions

**Acceptance.** Correlated `DeliveryStatus` for a record whose SSU2 host is globally routable, `Reachable` true at the end of one observation TTL, no capability letter on the record.

**Stop** when Plan 549's sustain does not hold on this host, when no reseeded floodfill answers, or when our own publish gate refuses the record. Do not lengthen the TTL and do not add `R` to get the store accepted.

## 14. Closure evidence required

`plans/closure/network-participation/572-status.md`. A pass does not unblock Plan 493 or Plan 494. R3 still requires a stock peer that selected this router, across two families, which this publication does not show.

## 15. Handoff notes

After a pass, the remaining public-join work is already registered elsewhere:

- Plan 433 — multihop exploratory and client traffic over the session.
- Plan 435 — NTCP2, still the production out-of-scope transport.
- Plans 493 and 494 — two-family participation and `caps=f`.
- ADR 0042 D1 — the plan that may turn reseed and SSU2 on by default, which must not be folded into this closure.
