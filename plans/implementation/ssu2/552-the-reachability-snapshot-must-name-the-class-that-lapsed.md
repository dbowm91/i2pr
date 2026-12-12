# 552 — the reachability snapshot must name the class that lapsed

**Status: closed** (registered 2026-12-05; implementation `aaf8349b`). **Subsystem:**
ssu2 (reachability). **Classification:** capability (observability), no behaviour change
to the model.

Long-term references: `specs/protocols/09-ssu2.md`, `specs/CONFORMANCE.md`,
`specs/QUALIFICATION-GATES.md`. Related ADRs: ADR 0026.

Depends on: Plan 550 (closed — class 1 now has a production producer) as an interface
dependency. Plan 549 (registered — path re-validation) owns the *durable role* half and is
not reopened here.

## 1. Objective

The reachability snapshot carries the **set** of corroboration classes that support the
current state, and the publication gate's refusal names what was present and what was
missing at the evaluating instant — from one snapshot, with the model's vocabulary,
classes, floors, TTL and states unchanged.

## 2. Why ready

The tracker already computes the class set internally and throws it away:
`supporting_classes()` builds a five-slot mask
(`crates/i2pr-transport/src/reachability.rs:572`, `:586`, `:600`), each signal carries
`corroboration_class() -> u8` (`:223`) and `supports_reachability()` (`:174`), and
`ReachabilitySignal` has five variants (`:130`). The snapshot is produced in one place
(`:506`). Plan 550 is closed, so the class-1 producer question no longer blocks the
diagnosis.

## 3. Current implementation evidence

- `ReachabilitySnapshot` carries `state`, `corroboration: usize`, `expires_at`,
  `family` (`crates/i2pr-transport/src/reachability.rs:506-511`) — a count, not a set.
- The daemon's withdrawal line prints `reasons=[AddressUnqualified, ReachabilityUnconfirmed]`
  (`crates/i2pr-daemon/src/floodfill.rs:1040`), which co-occur only when
  `readiness.material` was `None` on the evaluating tick
  (`crates/i2pr-daemon/src/lib.rs:2854`).
- Plan 550 measured 19 withdrawals in 95 minutes and could not name the class
  (`plans/closure/network-participation/550-status.md`, Acceptance).

## 4. Invariants that must not regress

1. **The model does not change:** five signal kinds, classes 0..=4, corroboration floor 2,
   contradiction floor 1, observation TTL, and the state lattice are untouched.
2. **One observation records exactly one class**; no new producer and no second recorder.
3. **The daemon records no reachability signal of its own** — it reads a snapshot.
4. **No configuration key** and no new task or timer; the snapshot is computed where it
   already is.
5. **Counts and stable class labels only** in logs — no peer hash, nonce, endpoint or key.
6. A missing or poisoned slot remains a **gap**, never a fabricated zero.

## 5. Scope

**In:** the class mask on the snapshot; threading it into the publication-material refusal
and the withdrawal line; one guard pinning the unchanged model constants; one lane proving
the log names a lapsed class.

**Out:** changing the gate's decision, the floors, the TTL, the state vocabulary, or the
role logic; Plan 549's re-validation; any advertisement change.

## 6. Required production changes

| Change | Owner | Note |
| --- | --- | --- |
| `ReachabilitySnapshot` gains a class mask | `i2pr-transport` | Populated in `snapshot()` |
| Publication material refusal carries the mask | `i2pr-daemon` | Read-only plumbing |
| Withdrawal line prints present/missing classes | `i2pr-daemon` | Stable labels |
| Constructors updated | workspace | Enumerate every literal before editing |

## 7. Work packages (ordered)

1. **WP1 — enumerate every `ReachabilitySnapshot` constructor** (production and tests).
   This is a public struct; a missed literal is a compile error, not a silent default.
2. **WP2 — add the mask** and populate it from the same computation
   `supporting_classes()` already performs, so there is one source of truth.
3. **WP3 — thread it** to the material refusal and the withdrawal line; the line prints the
   classes present at the evaluating instant, not a replay of the last evaluation.
4. **WP4 — guard:** assert the five variants, the two floors and the TTL constant are
   unchanged, and that exactly one snapshot producer exists.
5. **WP5 — lane:** drive a known lapse and assert the log names the missing class.

## 8. Failure, cancellation, restart, contention

Pure read-path change. No lock is added and none is held longer. A tracker with no
signals yields an empty mask and the existing refusal; the mask never panics on an
out-of-range class (it is a fixed five-bit field by construction).

## 9. Compatibility and migration

Adding a field to a public struct is a source-compat break inside the workspace only; every
constructor is updated in the same commit. No wire, disk, or configuration change.
`router.version` unchanged; advertised count unchanged.

## 10. Required tests

- Unit: mask equals the expected set for each class and for the empty set.
- Lane: a lapse at a known class set prints that set.
- Guard: model constants and single-producer property; a mutation that adds a sixth signal
  or changes a floor fails.
- Regression: Plan 550's lanes and Plan 521's guard stay byte-identical and green.

## 11. Exact verification commands

```text
cargo test --locked -p i2pr-transport --lib reachability -- --test-threads=1
cargo test --locked -p i2pr-runtime --test ssu2_peer_relay -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --test peer_test_role_boundary -- --test-threads=1
cargo fmt --all --check
```

## 12. Documentation updates

`specs/protocols/09-ssu2.md` (the snapshot now names classes),
`docs/architecture/i2pr-runtime.md`, and the ssu2 roadmap §7 row.

## 13. Acceptance criteria

1. A withdrawal reports the classes present and missing at the evaluating instant.
2. The model is unchanged: five variants, classes 0..=4, floors 2/1, same TTL.
3. No new producer, recorder, configuration key, task or timer.
4. Plan 550's measurement is explainable from a single log line.

## 14. Stop conditions

Stop if the mask cannot be added without changing the public model or adding a second
producer; that is a design question, not a plumbing one.

## 15. Closure evidence required

The lane transcript with a named class, the guard's negative controls, the unchanged-constant
diff, and an updated statement of whether the role flap's cause is now identifiable.

## 16. Handoff notes

This plan does **not** fix the flap. It makes the next diagnosis possible. Do not widen it
into Plan 549's scope or into a change of the corroboration floor.
