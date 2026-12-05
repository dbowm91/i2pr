# 554 — the router must terminate its own outbound tunnel endpoint

**Status: closed** (2026-12-05; consumer installed, destination delivery stopped at §14).
**Subsystem:** transit-tunnels. Closure: `plans/closure/transit-tunnels/554-status.md`
(`passed-local-obep-actions-reach-a-counted-consumer-destination-delivery-stopped`).
**Classification:** capability (LOCAL endpoint consumer), no advertisement.

Long-term references: `GUARDRAILS.md`, `specs/CONFORMANCE.md` (M11 rows),
`docs/architecture/overview.md` §6. Related ADRs: ADR 0026.

Depends on: Plan 502 (closed — the transit data-plane owner in the product composition),
Plan 268 (closed — receipt-family install path). Does not reopen Plans 262/265/266/267.

## 1. Objective

A **LOCAL** transit action has a production consumer: the router terminates its own
outbound tunnel endpoint and delivers to a locally owned destination, measured in the
controlled lane.

## 2. Why ready

The owner, the routing metadata and the refusal already exist; only the consumer is
missing. `TransitLiveError::NoLocalConsumer` is defined at
`crates/i2pr-daemon/src/transit_owner.rs:76` and returned at `:1414`. Plan 502's closure
records the gap in its own words: "The daemon has no production consumer for a LOCAL
action" and "a LOCAL action refuses with `NoLocalConsumer`"
(`plans/closure/network-participation/502-status.md:525`, `:596`). Plan 268 closed the
install-path and receipt family, so the surrounding composition is stable.

## 3. Current implementation evidence

- The refusal is real, typed and reached: `transit_owner.rs:1414`.
- The lane already asserts the refusal (`crates/i2pr-daemon/tests/m11_transit_live_owner.rs:897`),
  which means the missing consumer is measured, not assumed.
- M11 remains non-advertised; public transit is disabled by default
  (`docs/architecture/overview.md` §6).

## 4. Invariants that must not regress

1. **Transit stays default-off and non-advertised**; no RouterInfo capability changes.
2. **No new listener, socket, task or dependency.** The consumer rides the existing
   service ownership.
3. **Bounded queues and per-peer/global ceilings** are unchanged; a LOCAL delivery does not
   become an unbounded path.
4. **One owner**: the consumer is the daemon's; the transport and tunnel crates are used,
   not edited.
5. **No reachability or capability claim** follows from terminating a local endpoint.
6. **No secret or payload is logged**; counts and stable reason labels only.

## 5. Scope

**In:** the daemon's consumer for a LOCAL action; delivery to a locally owned destination
through the existing Streaming/I2NP path; counters; one controlled lane row that proves
delivery and one that proves the refusal is gone only where a consumer exists.

**Out:** public transit, advertisement, stock-peer qualification, a new tunnel protocol, a
new outbound-endpoint role for remote peers, and any change to the M11 receipt family.

## 6. Required production changes

| Change | Owner | Note |
| --- | --- | --- |
| LOCAL action dispatch to the local consumer | `i2pr-daemon` | Existing owner, no new task |
| Counters: delivered / refused-by-reason | inspection seam | Counts only |
| Lane rows | daemon tests | Deterministic, loopback |

## 7. Work packages (ordered)

1. **WP1 — map the LOCAL action.** Trace where the action is produced and why it currently
   falls through to `NoLocalConsumer`; write the exact call path.
2. **WP2 — compose the consumer.** Dispatch a LOCAL action to the existing local delivery
   path; keep the refusal for the cases that still have no consumer, with distinct reasons.
3. **WP3 — bound it.** Assert the delivery uses the existing queue ceilings and that a full
   queue is a counted refusal, not a drop.
4. **WP4 — lane.** A locally originated build reaches the endpoint, an OTBRM is emitted, and
   the local destination receives the data; a negative row keeps a refusal for the
   unsupported case.
5. **WP5 — guard.** No new listener/socket/dependency; transit remains non-advertised.

## 8. Failure, cancellation, restart, contention

Delivery is on the existing pump; a cancelled service drops its queue under the existing
teardown. No lock is added. A missing local destination is a typed refusal, counted, and
never a panic or a silent drop.

## 9. Compatibility and migration

No wire change (the tunnel messages already exist). No configuration key is added; the
consumer is gated by the existing transit opt-in. `router.version` unchanged; advertised
count unchanged; manifests byte-identical.

## 10. Required tests

- Lane: LOCAL delivery observed end to end; refusal counters for the unsupported case.
- Unit: queue ceiling refusal; no unbounded allocation.
- Guard: no new listener/socket; transit advertised = false.
- Regression: M11 lanes and Plan 268's evidence checker stay green.

## 11. Exact verification commands

```text
cargo test --locked -p i2pr-daemon --test m11_transit_live_owner -- --test-threads=1
cargo test --locked -p i2pr-daemon --test m11_transit_boundaries -- --test-threads=1
bash scripts/check-m11-transit-boundaries.sh
bash scripts/check-m11-transit-qualification-evidence.sh
cargo fmt --all --check
```

## 12. Documentation updates

`docs/architecture/i2pr-daemon.md` (the LOCAL consumer), the transit roadmap §7 row, and
`specs/support.toml` only if a surface is added (advertised = false).

## 13. Acceptance criteria

1. A LOCAL action reaches a real local delivery; the data arrives at the destination.
2. The remaining unsupported cases still refuse, with distinct counted reasons.
3. No new listener, socket, task, dependency or configuration key.
4. Public transit remains disabled and unadvertised.

## 14. Stop conditions

Stop if the consumer would require a new listener, a new owner, or a change to the tunnel
protocol; that is a different plan with a different boundary.

## 15. Closure evidence required

The call path, the lane transcript, the refusal counters, the guard's negative controls, and
an explicit statement of what is still unproven (remote peers, stock peers, advertisement).

## 16. Handoff notes

This plan closes the "LOCAL action has no consumer" finding only. It does not make transit
public, does not qualify delivery to a remote peer, and does not touch the receipt family.
