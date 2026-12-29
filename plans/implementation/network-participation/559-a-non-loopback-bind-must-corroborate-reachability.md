# Plan 559 — a non-loopback bind must be able to corroborate reachability

**Status:** retained-superseded-by-plans-547-and-550. **Subsystem:** network-participation.
**Registered:** 2026-12-06. **Authority:** ADR 0043 (D3 R2).
**Depends on:** Plan 546 (hard: both write to the same corroboration model, and 546 settles the
publication authority this plan feeds).

## 1. Objective

Give the runtime a production source of reachability corroboration that does not require a
loopback bind, so an operator-authorized non-loopback host can reach `Reachable` honestly —
and give it one that cannot be manufactured by configuration alone.

Today there is exactly one route to `Reachable`: `explicit_bind_corroboration` is set by the
daemon unconditionally (`crates/i2pr-daemon/src/router_i2np.rs`), and the corroboration is
recorded only through `note_explicit_bind_for_controlled_qualification`, which refuses every
non-loopback bind. Plan 546 relaxes that refusal behind an operator key. This plan adds the
**second** source — an actual peer test — so the corroboration stops being only an operator's
assertion.

Plan 546 §5.3 names this work and its owner problem in as many words: "Feeding a peer test's
verdict into runtime reachability. Without it, `Reachable` for a NAT'd host cannot be
established honestly, so live-network testing from behind NAT stays blocked. The pieces exist
but are not joined... **Owner:** a successor plan that joins them. It is a wiring job, not a
build." This is that plan.

## 2. Why ready

**Every piece exists and is named.**

- `PeerTestOwner` (Plan 521, `crates/i2pr-daemon/src/peer_test.rs`) is built from
  `ssu2.peer_test`, and its production chain is closed:
  `plans/closure/network-participation/550-status.md` is titled "the SSU2 **three-party** peer
  test runs in production" and records it as implemented and guarded.
- `Ssu2RuntimeService::note_peer_test_outcome` exists and is **called only from the runtime's
  own controlled verdict path** — never from the owner.
- `note_observed_external_address` exists and has **no production caller**.
- The corroboration model is complete (`crates/i2pr-transport/src/reachability.rs`): five kinds,
  classes `0..=4`, floors 2/1, a 30-minute TTL.
- Plan 552 shipped `ReachabilityClassMask`, so the router can name which class lapsed.

**The defect class is already characterized.** `PeerTestOwner` is constructed inside
`ServiceProduct`, which the daemon builds only when `service_tunnels_active(config)` is true —
the same gate Plan 542 found and named. Plan 542's finding is the precedent this plan applies:
the router's ability to *use* a facility must not be the condition of its ability to *observe*
one. A router that has asked for a peer test must get one whether or not a service tunnel is
enabled.

**No new protocol.** No wire change, no new message, no new role. The verdict vocabulary exists.

## 3. Current implementation evidence

```text
// Plan 546 §3, on the single route to Reachable:
"In production ReachabilityState::Reachable arrives by exactly one route:
 explicit_bind_corroboration is set unconditionally by the daemon
 (crates/i2pr-daemon/src/router_i2np.rs), and the corroboration is recorded
 only through the loopback-gated bind note. note_observed_external_address
 has no production caller, and note_peer_test_outcome is reached only from
 the runtime's own controlled verdict path."
```

The consequence is structural, not merely conservative: a host behind NAT has no bound address
that equals its observed address, so no bind note — loopback or otherwise — can answer the
question the peer test exists to answer.

## 4. Invariants

1. **The class model is not widened.** This plan adds a producer for a class that already
   exists; it does not lower a floor, raise the corroboration count, extend the TTL, or add a
   kind. Plan 552's `ReachabilityClassMask` remains the single computation of `corroboration`.
2. **A verdict is not an assertion.** No configuration key may produce a peer-test verdict.
   The only input is a completed test with a named peer.
3. **Reachability is not conditioned on an unrelated subsystem.** The owner must be built when
   the operator asked for peer tests, independently of `service_tunnels_active`. This is Plan
   542's rule, applied to a second gate.
4. **Every verdict is attributed.** A verdict carries the peer, the class, and the outcome; an
   unattributed success is not admitted. Plan 552's dedupe key (the class set, not the count)
   is reused rather than re-derived.
5. **Default unchanged.** `ssu2.peer_test` stays `false`; with it absent nothing runs and
   `Reachable` is reached exactly as today.
6. **The controlled path keeps working.** The runtime's existing controlled verdict path is not
   removed and not bypassed.
7. **No advertisement.** No `caps`, no inventory, no `router.version` change.

## 5. Scope

### 5.1 In scope

- `crates/i2pr-daemon/src/lib.rs` — construction of `PeerTestOwner` moved out from behind
  `service_tunnels_active`, gated on `ssu2.peer_test` alone.
- `crates/i2pr-daemon/src/peer_test.rs` — the verdict's exit path.
- `crates/i2pr-runtime/src/ssu2_runtime.rs` — `note_peer_test_outcome` called from the
  production path with the attributed verdict.
- A decision on `note_observed_external_address`: wire it from the handshake, or retire it with
  a recorded reason. Leaving it callerless is not an option this plan may take, because Plan 546
  §5.3 named it as a finding with an owner.
- A lane and a guard.

### 5.2 Out of scope

- The peer test's own protocol, role logic and evidence (Plans 521/527/528/550).
- Publication (Plan 546) and NTCP2 publication (Plan 558).
- Advertisement (Plan 560).
- NAT traversal. A peer test reports what a peer observes; it does not create reachability.

### 5.3 Explicitly refused

- Inferring `Reachable` from a configured address (that is 546's operator assertion, and it
  stays labelled as an assertion).
- Counting one peer test as more than one class.
- Using the verdict to skip the floor because the operator "knows" the host is reachable.

## 6. Required production changes

1. **Owner construction** — `PeerTestOwner` built from `ssu2.peer_test` alone; the
   `ServiceProduct` gate stops being its precondition.
2. **Verdict plumbing** — the owner's completed verdict reaches
   `note_peer_test_outcome` with peer, class and outcome, on the production path.
3. **The external-address decision** — either a handshake-derived caller for
   `note_observed_external_address` or its retirement, recorded in the closure.
4. **Guard** — invariants 1, 3 and 4 with inverted probes.

## 7. Work packages

1. **WP1 — establish the party count from the tree.** Read `peer_test.rs` and Plan 550's
   closure and record whether the test is two-party or three-party. **This determines whether
   the authorized two-host pair can produce a verdict at all.** Do not assume: Plan 550's own
   closure title states the test is **three-party**, so a two-host pair may have no path to a
   verdict, and a two-party substitute is not the same claim.
2. **WP2 — move the owner's gate.**
3. **WP3 — the verdict join**, attributed, reusing Plan 552's class set.
4. **WP4 — the external-address decision**, with its rationale.
5. **WP5 — the lane.** A completed verdict produces exactly one class; an absent verdict
   produces none; the default runs nothing.
6. **WP6 — the guard and its negative controls**, including "a verdict with no peer fails",
   "one test yields one class", and "the owner runs with service tunnels disabled".
7. **WP7 — documentation and inventory.**
8. **WP8 — the private-LAN measurement (conditional on WP1).** If the test is three-party and
   only two hosts are authorized, record the measurement as blocked and state the requirement;
   do not substitute a two-party result for a three-party claim.
9. **WP9 — the floor and the closure record.**

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A failed or abandoned test produces no class and is counted; it never degrades an
existing class. The owner's cadence and ceilings are Plan 521's and are not changed here.

**Cancellation.** The owner is a supervised service with existing cancellation; the join adds
no new task.

**Restart.** Classes are in-memory with a TTL; a restart clears them. This plan does not
persist them.

**Contention.** The join writes to the runtime's existing corroboration state through its
existing entry point; no new lock, no new ordering.

## 9. Compatibility and migration

**No wire change.** Peer-test messages and roles are untouched.

**No new configuration key.** `ssu2.peer_test` already exists and stays default `false`.

**No dependency change.**

**Reversibility.** Reverting restores the `ServiceProduct` gate and the callerless helper,
returning to today's single route.

## 10. Required tests

- Owner constructed with `ssu2.peer_test` set and service tunnels disabled.
- Owner not constructed when the key is absent.
- A completed verdict produces exactly one class, attributed.
- An unattributed verdict is refused.
- Two tests do not produce more classes than the vocabulary has.
- The default posture reaches `Reachable` exactly as today.
- Guard inversions for invariants 1, 3 and 4.

## 11. Exact verification commands

```text
cargo fmt --all --check
cargo check --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked -p i2pr-daemon --test peer_test_role -- --test-threads=1
cargo test --locked -p i2pr-daemon --test reachability_peer_test_join -- --test-threads=1
cargo test --locked -p i2pr-runtime --test ssu2_local -- --test-threads=1
cargo test --locked -p i2pr-transport --all-targets
```

## 12. Documentation updates

`specs/CONFORMANCE.md`, `specs/QUALIFICATION-GATES.md` (the reachability section gains the
second source and its attribution), `specs/support.toml`, `docs/architecture/i2pr-daemon.md`,
`docs/architecture/i2pr-runtime.md`, ADR 0043.

## 13. Acceptance criteria and stop conditions

Accepted when: the owner runs from `ssu2.peer_test` alone; a completed verdict produces exactly
one attributed class; the class model is unchanged; the default posture is byte-identical;
nothing is advertised; WP1's party-count answer is recorded and WP8 is either measured or
blocked with the requirement named.

**Stops** if the join would require a new corroboration kind, if it would lower a floor, if the
only way to make the owner run is to enable an unrelated subsystem, or if the party-count
question shows the authorized host pair is insufficient — in which case the plan closes as
`retained-*` with the requirement named, not as `passed-*`.

## 14. Closure evidence required

WP1's answer with citations; the gate-move proof; the attributed-verdict lane; the guard with
its inversions; the external-address decision with rationale; the default-posture proof; the
floor; WP8 measured or blocked. The closure record must state which ADR 0043 D3 tier is reached:
**R2-LAN at best**, and only if the party count permits a LAN verdict.

## 15. Handoff notes

- Do not change `peer_test.rs`'s protocol, roles or ceilings. The wiring is the whole job.
- Plan 542's closure is the precedent for the gate defect; cite it rather than re-arguing it.
- `note_observed_external_address` must not be left callerless again. Either it is wired or it
  is retired, and the closure says which.
- If WP1 shows a three-party requirement, say so early. It changes what the authorized pair can
  prove, and discovering it at closure would repeat Plan 455's attribution problem.
