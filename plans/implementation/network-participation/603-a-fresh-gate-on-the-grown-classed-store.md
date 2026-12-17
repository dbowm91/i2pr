# Plan 603 — a fresh gate on the grown classed store before the transit window

**Status:** blocked — `blocked-integration-not-established`. Closure: `plans/closure/network-participation/603-status.md`. Successor to blocked Plan 602.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-14.
**Depends on:** Plan 602 is blocked at `integration-not-established`, and its
closure is authoritative for the 2026-12-14 run. Plan 589 passed (the
integration gate), Plan 596 passed (classed dual-transport install), and
Plan 597 passed (shutdown admission and tier labels). Plan 592 stays blocked at
`blocked-exploration-slow`; Plan 595 stays blocked at
`blocked-integration-not-established`; their closures are not edited. Plan 587
stays ready, Plan 574 stays registered, Plan 577 stays blocked, and Plans
598–601 await their external prerequisites.
**Posture:** Public I2P. One process at a time on the trial data directory; no
second router.

## 1. Objective

On the unchanged public-trial identity `2ec1012d`, run one fresh bounded
store-independent transit window after Plan 602's source fix and the fresh
store persisted at its clean shutdown, and either reach the unchanged six-fact
gate and observe an unsolicited inbound NTCP2 transit build with one forwarded
cell, or close blocked with the six facts, their times, and the
source-attributed missing prerequisite. The six facts and their floors are
unchanged: identity loaded before the baseline and file not rewritten; loaded
cache at least 500; exploratory tunnel installs at least 3; exploratory
DatabaseLookup sends at least 60; first post-baseline routing-table tick at
least 40 with at least +5 growth; inbound NTCP2 link promotions at least 5, all
inside the 30-minute gate budget and before graceful shutdown.

## 2. Why ready

Plan 602 closed its 2026-12-14 gate run `602c` with five of six facts held:
identity `2ec1012d` loaded at 21:17:10Z, fresh cache baseline 692 at
21:17:21Z, 8 exploratory tunnels, 423 exploratory lookups, and routing table
54 to 76. Only the inbound promotion floor failed, at 1 promotion (`52b917cf`
at 21:32:14Z) against 5. The run also logged `branch=classed class_letter=N`
at 21:17:22Z after Plan 602 fixed the publication-start race, and a second
inbound link (`2abe7d03`) was promoted at 21:54:12Z after graceful shutdown
began, with two ShortTunnelBuild messages refused as `shutting-down`. The
in-budget link carried 113 authenticated inbound TunnelData messages, so the
local inbound admission path is live; the missing prerequisite is remote public
peers choosing this router for five distinct inbound NTCP2 links inside the
30-minute budget.

Plan 602's clean shutdown persisted `integration_store_count=795`, up from the
692 baseline, while keeping the identity file unchanged and freeing TCP and UDP
17654. A fresh start therefore loads a larger fresh netdb with the classed
install fix already in place. Plan 602's earlier `run-transit-602` failed
only because the publication race left its record SSU2-only and it persisted
645; `run-transit-602b-aborted` persisted 692; `run-transit-602c` persisted
795. The existing driver and checker already implement the store-independent
gate, the unmodified 30-minute budget, the 10-minute exploration-idle stop, and
the post-gate window; no new gate implementation is needed.

## 3. Current implementation evidence

- `plans/closure/network-participation/602-status.md` — the six facts, their
  times, the classed install, WP1 cache attribution, the WP2 publication-race
  fix, and the blocked stop.
- `crates/i2pr-daemon/src/router_info_publication_task.rs` — the bounded
  `PUBLIC_NTCP2_ENDPOINT_WAIT_MS` wait, `base_router_info` preservation, and
  `delayed_ntcp2_endpoint_still_installs_the_classed_record`.
- `crates/i2pr-netdb-persist/src/cache_loader.rs` —
  `cache_loader_counts_fresh_inserted_and_stale_invalid`.
- `crates/i2pr-netdb/src/router_info.rs` — `DEFAULT_MAX_AGE` and the
  validation boundary used by the loader.
- `tests/integration/network-participation/run-transit-window.sh` — the
  store-independent gate driver and self-test.
- `scripts/check-public-join-transit-ntcp2-evidence.sh` — the pass/blocked
  evidence checker and self-test.
- `crates/i2pr-daemon/src/ssu2_supervision.rs` — the exploratory integration
  gate the driver's facts measure.

## 4. Invariants

1. **The gate is not lowered.** The six facts, floors 500/3/60/5 and table
   40+5, the 30-minute budget, the 10-minute exploration-idle stop, and the
   one-hour window after a held gate stay as Plan 595 defined them. No
   threshold is reduced and no budget is extended.
2. **Only fresh, validated records count.** The cache baseline counts records
   the production loader accepts at startup. Stale records are not hand-edited
   into the store, not exempted from validation, and no max-age or
   reachability rule is weakened. If the fresh baseline is below the cache
   floor because records aged out, a separate bounded preceding start may
   refresh and persist fresh records as a precondition only; the gate is a
   separate fresh start.
3. **One identity, one process at a time, no second router.** The data
   directory and `router.identity` stay unchanged. A warm-up and the gate
   never overlap; TCP and UDP 17654 are free before each launch. No second
   i2pr router, reference router, or fabricated peer may be started.
4. **Inbound promotions are real.** A counted promotion is a peer-dialed,
   authenticated NTCP2 link logged by the daemon before graceful shutdown.
   Outbound dials, loopback fixtures, and post-signal lines never count; the
   602c post-signal link and refused builds remain excluded.
5. **Bounded and sanitized.** The gate stops at its budget or gate, the window
   at its hour, and the process shuts down cleanly with ports free. Evidence
   carries counts, 8-character prefixes, and booleans only; no raw RouterInfo,
   host, key, or payload.
6. **No advertisement or capability change.** Participation stays default-off
   and opt-in, exploration stays on only in the uncommitted overlay, both
   `publish_bound_address` keys and `ssu2.advertise` stay false,
   `router.version` stays `0.9.62`, and no advertised surface is added.

## 5. Scope

### 5.1 In scope

- A bounded preflight of the fresh store, identity, ports, classed-install
  regression, and driver/checker self-tests.
- One fresh store-independent window on identity `2ec1012d` using the
  unchanged driver and the uncommitted overlay derived from the committed trial
  file (routing table, exploration, bandwidth at 131072 B/s each way with share
  100, participation), with the same six-fact gate and 30-minute budget.
- A bounded preceding warm-up start only if the fresh baseline is below the
  cache floor due freshness; it is a precondition, not the gate.
- If a source defect is proven in publication, inbound NTCP2 admission, or the
  probe/evidence path, a fix with a deterministic regression and a focused
  rerun inside this plan.
- A sanitized evidence file accepted by the transit checker on a held gate with
  a post-gate unsolicited inbound NTCP2 accept and one forwarded cell, or a
  blocked closure recording the six facts and their times.

### 5.2 Out of scope

- Plans 587 (indexer page), 574 (SSU2 join), 577 (confirmed peer test), and
  598–601 (parity ladder). Their own plans own those runs.
- Lowering any gate threshold, extending the 30-minute budget or the hour, or
  weakening RouterInfo freshness, publication, reachability, or inbound
  admission.
- Starting a second i2pr router, a reference router, or a loopback fixture
  dialer to manufacture an inbound link.
- Hand-seeding the cache or editing persisted RouterInfos.

### 5.3 Explicitly refused

- Repeating the 602c run unchanged without a new causal delta.
- Counting the 602c post-signal inbound promotion, outbound dials, loopback
  fixtures, or post-signal transit builds as gate facts.
- Editing Plan 592's or Plan 595's closure record.
- Treating the 795-record shutdown store as a gate fact.

## 6. Required production changes

None authorized in advance. If the attribution proves a source defect in the
cache loader, RouterInfo freshness handling, public record publication, or
inbound NTCP2 admission, fix it inside this plan with a deterministic
regression that opens no public socket and re-run the affected focused lane.
Expected freshness expiry is not a defect, and no second router or fixture
promotion is authorized. No new crate, dependency, listener, or config key.

## 7. Work packages

1. **WP1 — preflight.** Verify identity `2ec1012d` and the fresh store count
   from Plan 602's clean shutdown; confirm the cache floor, classed-record
   publication regression, and driver/checker self-tests; confirm TCP and UDP
   17654 are free and no router process is live. If the fresh baseline is
   below 500 because records aged out, run one bounded separate warm-up start
   and stop it cleanly before the gate.
2. **WP2 — one fresh store-independent gate.** Start the fresh process with
   `--integration-gate store-independent`, the 30-minute budget, and the
   unmodified six-fact gate. Stop at the budget or exploration-idle stop. If
   the gate holds, observe up to one hour for an unsolicited inbound NTCP2
   transit build and one forwarded cell, then stop cleanly. Do not lower,
   extend, or substitute a fixture.
3. **WP3 — closure.** Write the sanitized evidence file and run the checker if
   the gate held and one forwarded cell was observed. Otherwise close blocked
   naming the first missing fact, its source-attributed owner, the six facts
   and their times, and the predecessor's preconditions. Do not register
   another identical window without a new causal delta.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** An absent gate at its budget is `integration-not-established`;
ten lookup-free minutes is `exploration-idle`; an hour after the gate with no
inbound build is `no-unsolicited-build`; an accept without a forwarded cell is
`no-tunnel-data`; a posture refusal is `participation-refused`. A
precondition that cannot be satisfied without weakening a rule is a named
blocked outcome with its source owner.

**Cancellation.** Shutdown stops the counting; a line after the first graceful
shutdown marker does not count. The gate and any warm-up stop cleanly with
their own bounded drain.

**Restart.** The warm-up, if any, and the gate run are separate sequential
starts on the same identity; they never overlap. A second start after a stop is
a new run with its own baseline. The identity file is never replaced.

**Contention.** One router process at a time on the trial data directory; TCP
and UDP 17654 are free before each launch. The transit owner remains the only
admitter; exploratory builds created by this process are never counted as
unsolicited accepts.

## 9. Compatibility and migration

No wire format or config schema change in advance. No qualification,
freshness, reachability, publication, or admission rule is weakened. The
committed trial file stays unchanged; exploration and bandwidth exist only in
the uncommitted overlay. Historical closure records remain untouched, and no
protocol or capability is advertised.

## 10. Required tests

- The carrier tests from Plan 602 remain green:
  `cache_loader_counts_fresh_inserted_and_stale_invalid` and
  `delayed_ntcp2_endpoint_still_installs_the_classed_record`.
- The store-independent gate driver self-test passes its six-fact, budget,
  idle-stop, identity, late-install, and post-signal cases, and the transit
  checker self-test passes its store-global and classed-install cases.
- Any fix from WP1/WP2 has a deterministic regression that fails before the fix
  and opens no public socket.
- The precondition checks fail closed: missing identity, stale/unloaded cache,
  unavailable ports, or absent inbound path produce a named blocked outcome,
  not a fabricated pass.

## 11. Verification commands

```text
cargo test --locked -p i2pr-netdb-persist --lib cache_loader -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib router_info_publication_task -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ntcp2_composed_publication_withhold -- --test-threads=1
bash tests/integration/network-participation/run-transit-window.sh --self-test
bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test
```

The live command is the trial file plus the uncommitted overlay and
`--integration-gate store-independent --gate-deadline 1800 --seconds 3600 --creator-public`
on the same data directory, as one process after any bounded warm-up; it is not
a second concurrent router.

## 12. Documentation

Update `docs/operations/public-trial/README.md` and the tooling row if this
plan adds a new fact or command. Keep the committed trial configuration
unchanged and do not mirror plan status outside `plans/`. Update this plan,
`plans/registry.md`, and `plans/subsystems/network-participation-roadmap.md` on
closure.

## 13. Acceptance criteria

A fresh sanitized evidence file accepted by
`scripts/check-public-join-transit-ntcp2-evidence.sh` with
`integration_gate_kind=store-independent`, the six gate facts, the classed
install observation, and one real post-gate inbound NTCP2 accept with one
forwarded cell; or a blocked closure recording the six facts and their times,
the source-attributed missing prerequisite, and the stop. Identity stable, one
process at a time, no lowered threshold, no second router, ports free
afterwards, deterministic tests and both self-tests pass, and nothing
advertised.

## 14. Stop conditions

- The attribution cannot name a producer-side cause and the gate cannot hold
  without weakening a rule, hand-seeding the cache, or fabricating an inbound
  link.
- Reaching the cache floor would require exempting stale records or editing
  persisted RouterInfos.
- Reaching the inbound floor would require a second router, a reference
  router, or a loopback fixture counted as a public peer.
- The identity file changes, ports are busy, or the budget needs extending.
- A historical closure record is edited, an advertisement changes, or a
  production change is added without a deterministic regression.
- Two unrelated live failures occur after one source correction.

## 15. Closure evidence required

The sanitized evidence file with the section 13 fields and checker result, or a
blocked closure with the six facts, times, and stop; the WP1 preflight and any
warm-up precondition record; the WP2 run log counts and first failing owner;
the exact verification command outputs; and the identity-stability and
ports-free record.

## 16. Handoff notes

Plan 602's closure is the authority for the 2026-12-14 run and owns the
classed-install publication fix. The gate driver is
`tests/integration/network-participation/run-transit-window.sh` with
`--integration-gate store-independent`; the checker is
`scripts/check-public-join-transit-ntcp2-evidence.sh`. Plan 587, Plan 574, and
Plans 598–601 remain separate; do not fold them into this plan. The 795-record
shutdown store is a precondition, not evidence. Nothing is advertised.
