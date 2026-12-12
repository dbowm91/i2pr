# Plan 591 — a stream retries when its tunnel drops

**Status:** passed. Closure: `plans/closure/network-participation/591-status.md`.
**Subsystem:** network-participation. **Classification:** infrastructure.
**Registered:** 2026-12-11.
**Depends on:** Plan 586 passed, so an in-process stream already has a tunnel and a LeaseSet. Plan 577 is not a dependency. Plan 435 stays blocked.
**Posture:** No live socket. Dropped tunnels are normal on I2P. A single drop is not a failed stream.

## 1. Objective

When the tunnel carrying an open in-process stream is gone, the stream selects a replacement lease and resends the streaming packets that have not been acknowledged. The retry is bounded. The indexer fetch uses this path, so one dropped tunnel does not end the attempt.

## 2. Why ready

Plan 586 stored and fetched a LeaseSet and Plan 587's fetch sends one Streaming GET on the tunnel that lookup returned. I2P tunnels expire and fail while a stream is open. i2pd and Java I2P resend unacknowledged streaming data on a new lease. Our streaming manager treats a send failure as terminal for that attempt. A live indexer run that loses its outbound tunnel during the GET records no page even when the destination answered.

## 3. Current implementation evidence

`crates/i2pr-client/src/streaming/manager.rs` clears sequence 0 when there is nothing to retry, and it stops rather than retrying forever. It does not, on the loss of the current lease, bind another lease from the same LeaseSet and resend the unacknowledged range. `run_indexer_page` has one deadline and one stream.

## 4. Invariants

1. **The replacement is a lease from the same LeaseSet.** A dropped tunnel does not start a new destination lookup and does not open a second stream to a different destination.
2. **Only unacknowledged bytes move.** Acknowledged streaming data is not sent again. The retry is a resend of the outstanding range, not a second copy of the body the peer has already accepted.
3. **The budget is 3 replacements.** The fourth loss fails the stream. The count is per stream, not per process.
4. **The indexer attempt survives a replacement.** `run_indexer_page` keeps reading across a retry that stays inside the deadline. Exhausting the budget, or the deadline, ends that attempt. It does not by itself mean the LeaseSet was missing.
5. **No new wire.** Streaming framing is unchanged. No clearnet socket.

## 5. Scope

### 5.1 In scope

- The streaming manager binds a new lease from the installed LeaseSet when the current tunnel is gone and outstanding data or an unanswered SYN remains.
- The indexer fetch treats that retry as the same attempt.
- Tests for a drop after SYN, a drop after part of the response, and a fourth drop that fails.

### 5.2 Out of scope

- A new LeaseSet lookup when every lease is dead. Plan 587 owns the lookup.
- Raising the indexer deadline.
- A live network run.

### 5.3 Explicitly refused

- An unbounded retry.
- Resending acknowledged application bytes.
- Opening a clearnet connection when the tunnel drops.

## 6. Required production changes

The streaming manager gains the replacement and the resend of the unacknowledged range, capped at 3 replacements. The indexer fetch consumes that behavior and does not add a second retry loop. No new crate and no new dependency.

## 7. Work packages

1. **WP1 — the replacement.** One LeaseSet, next live lease, resend of the outstanding range.
2. **WP2 — the budget.** Three replacements, then a typed stream failure.
3. **WP3 — the indexer.** The fetch keeps the same deadline and the same destination across a replacement.
4. **WP4 — the tests.** Drop after SYN, drop mid-body, fourth drop fails, acknowledged bytes are not repeated.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** The fourth drop, or a LeaseSet with no remaining lease, fails that stream. The caller sees the failure. It does not open a new destination.

**Cancellation.** Shutdown aborts the stream. A retry after cancel does not send.

**Restart.** The budget resets with the stream, not with the process.

**Contention.** One stream, one outstanding range. A retry does not run beside the send it replaces.

## 9. Compatibility and migration

No Streaming wire change. A peer sees a resend of unacknowledged packets, which is the ordinary recovery. A stream that never loses its tunnel sends exactly what it sends today.

## 10. Required tests

- After an unanswered SYN, a tunnel drop produces one resend on a different lease of the same LeaseSet.
- After part of the response has been acknowledged, the retry does not include those bytes.
- The fourth drop fails the stream and does not send again.
- The indexer fetch does not finish as an empty page solely because the first tunnel dropped inside the deadline.

## 11. Verification commands

```text
cargo test --locked -p i2pr-client --lib stream_tunnel_retry -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib indexer_page -- --test-threads=1
```

No live process.

## 12. Documentation

No trial README change beyond Plan 587 stating that a tunnel drop during the GET is a retry inside this budget. No inventory advertisement.

## 13. Acceptance criteria

The tests in §10 pass. The indexer fetch has one attempt per destination and uses the streaming retry rather than a second loop. No support surface is advertised.

## 14. Stop conditions

- The budget is removed or raised past 3 to make a test pass.
- Acknowledged bytes are resent.
- A live router is started to close this plan.

## 15. Closure evidence required

The test names and their results. No sanitized network file.

## 16. Handoff notes

The streaming owner is `crates/i2pr-client/src/streaming/manager.rs`. The fetch owner is `crates/i2pr-daemon/src/destination_streaming.rs`. Plan 587 does not run its live window until this plan and Plan 589 have passed. This plan may proceed beside Plan 589 and Plan 590.
