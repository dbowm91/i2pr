# Plan 574 — demonstrate that the router joined the public network

**Status:** passed. Closure: `plans/closure/network-participation/574-status.md`.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-08.
**Depends on:** ADR 0046. Plan 570 is closed (a reseeded floodfill is a dial candidate). Plan 573 is closed (the public-dial path and the observed-address candidate). Plans 571 and 572 stay blocked on their own measurements and are **not** hard dependencies. Plan 549 stays the path-sustain owner of Plan 572 and is not a hard dependency of this plan.

## 1. Objective

On one authorized public run, while the process is still up, show that the router has joined the public I2P network as ADR 0046 defines joining.

That demonstration is three facts together:

1. a netdb of public routers at or above the existing sparsity floor;
2. a live SSU2 session to a router taken from that netdb;
3. ordinary participant I2NP sent on that session.

The following are not blockers, and the run passes with all of them absent: a confirmed globally routable address, a DatabaseStore of this router's own record, a DatabaseLookup correlated to this router's own RouterInfo, a peer `DeliveryStatus`, a peer-test verdict, and any session still open after graceful shutdown.

## 2. Why ready

Plan 570 closed the dial candidate. Plan 573 closed the public-dial grant on the publisher and the candidate rule for a globally routable observation. The corrected trial on 2026-12-08 already produced (1) and four `ssu2_outbound_dial_established` events to reseeded floodfills. It sent no participant I2NP: publication waited for a direct host, and by shutdown no session remained.

ADR 0046 records why that wait and those missing proofs are not the join. Pinned i2pd 2.61.0 (`635b013a612ff47278ef02acf8580a28e10e26c5`) holds sessions and runs netdb traffic before `IsReachableBy` allows `Publish`. Java I2P's OK and Firewalled statuses are both connected; the peer test chooses the grade.

The lookup engine already emits a RouterInfo-kind DatabaseLookup. This plan sends one, aimed at some other router in the netdb, on a session the pool already holds. It does not turn the exploration job on, and it does not adopt Plan 571's correlation oracle.

## 3. Current implementation evidence

The corrected trial log `/tmp/i2pr-public-trial.log` (18:42:38Z–18:49:39Z) is the baseline this plan must beat. Reseed was skipped as sufficient (77 routers, 27 floodfills). Four outbound SSU2 sessions reached `Established` (18:43:11Z, 18:44:38Z, 18:44:39Z, 18:45:38Z). Publication logged `waiting for a direct SSU2 address` through 18:49:08Z and never logged `outcome=Published`. Shutdown logged `no transport sessions remain`, then `router shutdown cleanly`.

That run is not a pass. It lacks fact (3). The earlier start the same day logged `Published` for the RFC1918 bind and is not a pass either.

A later run the same day (`/tmp/i2pr-public-trial-574.log`, lookup handed at 19:42:28Z) did send the lookup and is still not a pass of peer acceptance. The same I2NP id was retransmitted with no reply. SessionConfirmed named the LAN bind `192.168.182.143`. This host's public IPv4 is `96.236.59.180`. Plan 575 changes that record. Plan 576 measures whether a public peer then answers. Neither fact changes this plan's three-fact bar, and `ssu2_outbound_dial_established` remains a local send-side line.

## 4. Invariants

1. **ADR 0046's non-blockers stay non-blockers.** A checker or a closure that fails the run for a missing confirmed address, a missing self-store, a missing correlated self-lookup, a missing `DeliveryStatus`, a missing peer-test verdict, or an empty session table after shutdown is a defect in this plan.
2. **ADR 0045's direct-host rule stands.** The RFC1918 bind is not published. A direct host is installed only after a confirming peer test. The 10-second wait applies to that publication and does not apply to holding the session or sending the I2NP in fact (3).
3. **ADR 0042 D1 stands.** Compiled defaults stay off. The trial config may enable the keys it already enables. This plan adds no default-on key.
4. **No advertisement.** `router.version` stays `0.9.62`. `caps` gains no `f`. Floodfill stays deferred. NTCP2 stays off. `publish_bound_address` stays false on the public trial.
5. **Plans 571 and 572 are not rewritten and are not the oracle.** Their blocked closures stay. This plan's evidence file is not an R1 file and not an R2-public file.
6. **Missing environment fails.** The live test is `#[ignore]`. An explicit run without its environment exits as a failure.
7. **Sanitized evidence only.** Counts and hash prefixes. No raw RouterInfo, no key, no reseed URL with userinfo or a query.
8. **The peer is selected from the netdb.** A hardcoded floodfill address is a stop condition.

## 5. Scope

### 5.1 In scope

- One participant I2NP send on an SSU2 session to a router the reseed ingest admitted, performed while that session is established and before shutdown is requested. The preferred message is a DatabaseLookup whose target is some other router hash from the same netdb. A tunnel-build message satisfies fact (3) only if the existing tunnel owner is already live; this plan does not install exploratory tunnels and does not take over Plan 433.
- The publication wait must not be the reason that send is skipped.
- An ignore-gated test and a checker. The checker accepts the three facts and rejects a file that requires any ADR 0046 non-blocker. `--self-test` covers that rejection.
- One authorized run of the existing public-trial config, then a graceful shutdown, then the evidence file.

### 5.2 Out of scope

- Measuring ADR 0043 R1's correlated self-lookup (Plan 571) or R2-public (Plan 572).
- Exploratory-tunnel installation, SAM, I2CP, NTCP2, transit, and the floodfill role.
- SSU2 hole punching. Java I2P and i2pd can punch a firewall. This router must reach that parity in a later plan. This host is not firewalled: TCP and UDP 17654 are forwarded to it, and a live router has run here before. The join does not wait on hole punching, and it does not treat a missing peer-test verdict as Firewalled.
- Flipping `exploration_enabled`, `publish_bound_address`, `advertise`, or `[floodfill] enabled`.
- Rewriting ADR 0043, ADR 0045, or any closed or blocked closure record.
- Declaring the 2026-12-08 trial a join.

### 5.3 Explicitly refused

- `|| true`, `continue-on-error`, a missing-env early success, or the private LAN labeled as a public join.
- Publishing `192.168.182.143` so a store can be sent.
- Raising `router.version` or adding `f` so a peer will answer.
- Treating `router shutdown cleanly` with zero sessions as a failed join.

## 6. Required production changes

Authorized only where the current tree prevents fact (3) while a session to a reseeded router is up.

The known gap is that the publication task waits until a publishable direct host exists, and no other owner sends participant I2NP on the pooled session. The fix sends one lookup of another netdb router on an established session without consulting `record_has_publishable_direct_address`. It does not clear the publication wait, does not install the RFC1918 bind as the published host, and does not require a reply of any particular type for the send itself to count. A reply, if one arrives, is counted and is not a pass condition.

If the session is torn down by this router's own idle path before that send, the fix keeps the session at least until the send has been handed to it. Shutdown's drain is unchanged.

No new crate, dependency, listener, or config key. `Cargo.toml` and `Cargo.lock` stay byte-identical.

## 7. Work packages

1. **WP1 — the send.** On the public-dial path, once an SSU2 session to a reseeded router is established, hand one DatabaseLookup for a different router hash from that netdb to that session. Do not gate the handoff on a confirmed address, a peer-test verdict, or a publishable direct host.
2. **WP2 — the checker.** Accept an evidence file with the three counts (netdb at or above the sparsity floor, one established session to a hash from that netdb, one participant I2NP handed to that session before shutdown). Reject a file whose pass depends on a confirmed address, a self-store, a correlated self-lookup, a `DeliveryStatus`, or a peer-test verdict. `--self-test` fails each of those inversions.
3. **WP3 — one authorized run.** Use `docs/operations/public-trial/i2pr.toml`. Record the commit, the router and floodfill counts, the session hash prefix (8 hex chars), the I2NP type handed to the session, and whether shutdown then reported no sessions remaining. Stop the process if it is up and not making progress. Do not leave it running.
4. **WP4 — closure.** Pass only if WP3 shows the three facts during the run. Otherwise close blocked at the first missing fact. Do not mark R1 or R2-public measured. Do not edit Plans 571, 572, or 573.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A dial that never establishes, and a session that dies before the lookup is handed off, are distinct counts. Either one fails fact (2) or fact (3). A lookup that is handed off and then times out still satisfies fact (3).

**Cancellation.** SIGTERM is the shutdown. The 10-minute drain stays. A second SIGTERM stops now, as the process already documents. The evidence is written from the log of the run, after shutdown completes.

**Restart.** One causal attempt. A source defect found by the attempt is fixed inside this plan and the run is repeated once. A second unrelated failure stops.

**Contention.** The send uses a session the pool already holds. It does not take the publication cycle's target list, and it does not call `begin_cycle`.

## 9. Compatibility and migration

No config migration. The public-trial file is unchanged unless WP1 cannot name its target without a key, in which case the plan stops and records that, rather than adding a key. On-disk netdb and identity in the trial data directory stay.

## 10. Required tests

- A daemon test that the handoff does not read `record_has_publishable_direct_address` and does not require `DirectReachabilityConfirmed`.
- The checker's `--self-test`, including the inverted non-blocker probes.
- The existing publication and peer-pool tests, unchanged in what they require of a direct host.

## 11. Verification commands

```text
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-adr-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
```

The live run is manual, ignore-gated, and is not part of the routine floor. Its command is recorded in the closure with the evidence path. Missing environment must exit non-zero.

## 12. Documentation

- ADR 0046 is the decision.
- This plan, `plans/registry.md`, and `plans/subsystems/network-participation-roadmap.md` name Plan 574 as the join and name Plans 571 and 572 as reach-tier measurements that do not block it.
- No `specs/support.toml` row. No capability advertisement.

## 13. Acceptance criteria

The closure may say the router joined only when one authorized run, before shutdown was requested, shows the three ADR 0046 facts, and the checker accepts that file while rejecting each non-blocker as a required field.

A run that establishes sessions and sends no participant I2NP does not pass. A run that sends the I2NP and then shuts down with no sessions remaining does pass. A run that never receives a `DeliveryStatus` does pass.

## 14. Stop conditions

- The only way to send the message is to publish the bound RFC1918 address, enable floodfill, set `caps=f`, or enable NTCP2.
- The send cannot be aimed at a hash from the netdb without a hardcoded address.
- Two unrelated live failures after one source correction.
- Any edit to `plans/closure/network-participation/571-status.md`, `572-status.md`, or `573-status.md`.

## 15. Closure evidence required

The requirement-to-evidence matrix covers the three facts, each non-blocker as an explicit non-gate, the shutdown line, and the statement that R1 and R2-public were not measured. Commands are labeled local. The routine floor is named if it was not run.

## 16. Handoff notes

Implement WP1 and WP2, then run WP3 once and shut the router down. Do not describe the 2026-12-08 trial as the pass. Do not unblock Plan 572, Plan 493, or Plan 494 from this plan.
