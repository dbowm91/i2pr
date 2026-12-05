# 551 — the router must find its first peers without hand-seeded records

**Status: closed** (registered 2026-12-05; implementation `b24a3ce4`). **Subsystem:**
network-participation. **Classification:** capability (bootstrap), infrastructure-adjacent.

Long-term references: `GUARDRAILS.md`, `specs/CONFORMANCE.md`, `specs/support.toml`,
`docs/architecture/overview.md` §6. Related ADRs: ADR 0026 (experimental progression).

Depends on: Plan 432 (closed, verified HTTPS SU3 reseed and cold-start cache) as a hard
dependency. Interface dependency: Plan 556 (the production-posture decision) for any change
to the *default* of `[reseed]`; this plan does not flip it.

## 1. Objective

A router that follows the documented operator procedure acquires a non-zero validated peer
set **without copying records into `netdb/routers/`**, and a router that has no peer set
**refuses to claim participation** with a typed, counted reason instead of starting as a
silent listener.

## 2. Why ready

The reseed pipeline is closed and exercised: Plan 432 delivered local trusted HTTPS →
validated cold-start cache → restart reuse
(`plans/closure/core-router-recovery/432-status.md`). The pieces this plan needs already
exist: `BootstrapPolicy` (`crates/i2pr-daemon/src/bootstrap.rs:120`),
`BootstrapSnapshot` (`:143`), `BootstrapReport` (`:173`), and `build_trust_set`
(reached from `crates/i2pr-daemon/tests/netdb_integration.rs:30`,
`bootstrap_with_offline_reseed` / `bootstrap_with_online_reseed`). No hard dependency is
open. The remaining gap is composition and defaults, not protocol.

## 3. Current implementation evidence

- `[reseed] enabled` defaults **false** (`crates/i2pr-daemon/src/config.rs:1195`) and
  `sources` defaults **empty** (`:300`, `sources: Vec::new()` at `:309`).
- The operator's only measured entry path today is out-of-band: Plan 550's LAN lab
  reported `examined=0` and formed no session until each host's `export/<hash>` was
  copied into the other hosts' `netdb/routers/` and the routers restarted
  (`plans/closure/network-participation/550-status.md`, Limitations).
- The discovery spine is live (Plan 513), so a seed set is the *entry*, not the only
  mechanism; this plan does not touch discovery.

## 4. Invariants that must not regress

1. **Nothing is advertised before the peer set is real.** No publication, no floodfill
   claim, no transit participation while the validated set is empty.
2. **Reseed stays opt-in at parse time.** A config that does not name reseed does not
   make a network call; this plan adds a documented path, it does not create traffic.
3. **Trust is pinned.** An anchor is accepted only through the existing SU3 trust set;
   no plaintext HTTP, no unverified bundle, no new source format.
4. **The loopback-only default posture is unchanged.** No listener gains a non-loopback
   default.
5. **No new dependency**, no new task outside the existing service ownership, no new
   configuration key unless §6 proves one is unavoidable.
6. **Counters carry counts and stable reason labels only** — no peer hash, URL, key or
   payload in a log line.

## 5. Scope

**In:** a shipped, pinned anchor representation; the operator procedure in
`docs/operations/`; a start-up participation precondition with a typed refusal; counters;
a lane that proves a first peer set arrives without hand-copied files.

**Out:** flipping `[reseed] enabled` to true by default (Plan 556 decides; the flip, if
approved, is a successor with its own evidence); reseed protocol changes; public-network
routine traffic; any advertisement change; stock-peer qualification.

## 6. Required production changes

| Change | Owner | Note |
| --- | --- | --- |
| Pinned anchor set (or anchor file) shipped with the tree | `i2pr-daemon` config/docs | Reuses `build_trust_set`; no new format |
| `ParticipationRefused::NoPeerSet` typed precondition | `i2pr-daemon` start-up | Gates publication/floodfill/transit claims only |
| Counters: anchors configured / fetched / validated / refused-by-reason | inspection seam | No secrets |
| Operator procedure | `docs/operations/` | Exact commands, offline and online |

## 7. Work packages (ordered)

1. **WP1 — audit, offline.** Re-read Plan 432's closure and the reseed config surface;
   write the exact list of what a first-peer path needs. Stop if a required reference
   behaviour is not implemented (record it; do not invent a protocol).
2. **WP2 — anchor representation.** Choose the minimal representation that the existing
   trust set already verifies. Pin it by hash in this plan.
3. **WP3 — the precondition.** Add the typed refusal and its counters. It must be a
   *claim* gate, not a listener gate: the router still runs, it simply refuses to
   represent itself as a participant.
4. **WP4 — wiring and docs.** Example config, `docs/operations/`, refusal reason documented
   where the operator will look.
5. **WP5 — lane.** Extend the existing reseed harness so a fresh data dir reaches a
   non-zero validated set from a local HTTPS fixture. Negative row: no anchors ⇒ typed
   refusal, no publication attempt.

## 8. Failure, cancellation, restart, contention

- A reseed fetch that fails is counted and leaves the previous cache untouched; restart
  reuses the validated cache (Plan 432's property, unchanged).
- The precondition is evaluated once per start and on the existing maintenance tick; it
  takes no lock across an await and adds no task.
- Cancellation: the refusal is a state, not a blocking wait; shutdown is unchanged.

## 9. Compatibility and migration

No wire change, no on-disk format change, no new dependency. A config without reseed keeps
its current behaviour except for the refusal it now reports honestly. `router.version`
stays `0.9.62`; the inventory gains no advertised surface.

## 10. Required tests

- Lane: fresh data dir + documented procedure ⇒ `examined > 0` with no hand-copied file.
- Negative: empty anchor set ⇒ `NoPeerSet`, no publication attempt, counter incremented.
- Unit: refusal is not fatal to start-up; the router still binds its configured loopback
  listeners.
- Guard: no new configuration key; no new dependency edge; the advertised count stays 0.

## 11. Exact verification commands

```text
cargo test --locked -p i2pr-daemon --test netdb_integration -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib bootstrap -- --test-threads=1
cargo fmt --all --check
cargo clippy --locked -p i2pr-daemon --all-targets --all-features -- -D warnings
bash scripts/check-dependency-direction.sh
bash scripts/check-runtime-boundaries.sh
```

## 12. Documentation updates

`docs/operations/` (new bootstrap procedure), `README.md` only if the operator procedure
changes, `specs/support.toml` if a surface is added (advertised = false), and the
network-participation roadmap §7 row.

## 13. Acceptance criteria

1. A fresh data dir reaches a non-zero validated peer set through the documented procedure,
   with no hand-copied `netdb/routers/` file.
2. An empty anchor set produces the typed refusal, is counted, and publishes nothing.
3. No default changes: reseed remains opt-in until Plan 556 decides otherwise.
4. `router.version` unchanged; advertised count unchanged; manifests byte-identical.

## 14. Stop conditions

Stop and record if: the pinned reference's reseed requires a protocol this tree does not
implement; an anchor cannot be verified through the existing trust set; or the work would
require a new configuration key to be safe (re-scope rather than add a knob).

## 15. Closure evidence required

Requirement-to-evidence matrix, exact commands and outcomes, the lane transcript, the
negative row, the refusal reason in the log, and a statement of what is still not claimed
(public-network admission, stock peers).

## 16. Handoff notes

Do not turn reseed on by default here. Do not add a second trust mechanism. If the
verification wants a live reseed server, that is an external lane and must be
environment-gated and fail-closed, never simulated.
