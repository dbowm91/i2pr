# Plan 602 — a loaded cache and inbound NTCP2 links before the transit window

**Status:** in-progress — `in-progress-cache-and-inbound-attribution`. Successor to blocked Plan 595.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-14.
**Depends on:** Plan 595 is blocked at `integration-not-established`, and its
closure is authoritative for the 2026-12-14 run. Plan 592 stays blocked at
`exploration-slow` and its closure is not edited. Plan 589 passed (the
integration gate), Plan 584 passed (a public peer dials on NTCP2), Plan 596
passed the classed dual-transport install, and Plan 597 passed the graceful
shutdown admission stop and tier labels. Plan 574 stays registered, Plan 587 is
ready, and Plans 598–601 await their external prerequisites.
**Posture:** Public I2P. One process at a time on the trial data directory; no
second router.

## 1. Objective

Determine and, where the source supports it, correct why the store-independent
integration gate of Plan 595 did not hold on the public trial data directory,
then run one fresh bounded store-independent transit window on the unchanged
identity that either reaches the gate and observes an unsolicited inbound
NTCP2 transit build with one forwarded cell, or closes blocked with the six
facts, their times, and the source-attributed missing prerequisite. The two
blocking facts are the loaded-cache baseline (0, then 77 after reseed, against
a floor of 500) and the absence of inbound NTCP2 link promotions (0 against a
floor of 5), with the first post-baseline routing-table tick at 25 against a
floor of 40.

## 2. Why ready

Plan 595's one 30-minute run measured three of the six facts and failed three:
the identity loaded before the baseline and its file stayed unchanged, six
exploratory tunnels were installed and 159 exploratory lookups were sent inside
the budget, but the cache baseline was 0 on the first startup and 77 after the
reseed, zero inbound NTCP2 links were promoted, and the first post-baseline
routing-table tick was 25. The driver stopped at the budget with
`integration-not-established`; no hour started and no transit window opened.

The same production rule that can produce a zero load is visible in the tree:
`RouterInfo` validation uses a 24-hour `DEFAULT_MAX_AGE` and rejects older
records before insertion. The cache loader validates every persisted file
through that path, and the trial data directory held records persisted on
earlier days. Whether that expected freshness rule alone explains the 595 load
and whether a warm, fresh store can reach the floor must be confirmed rather
than assumed; the absence of inbound promotions needs its own attribution
before a fresh window is meaningful. The existing driver already implements the
store-independent gate, its 30-minute budget, the 10-minute idle stop, and the
gate-to-shutdown bounds; the existing checker already recomputes the six facts
and the classed-install observation.

## 3. Current implementation evidence

- `crates/i2pr-netdb/src/router_info.rs:20` — `DEFAULT_MAX_AGE` is 24 hours;
  `:283-291` rejects a RouterInfo whose age exceeds `max_age`.
- `crates/i2pr-netdb-persist/src/cache_loader.rs:209` and `:218` — the cache
  loader scans persisted entries, decodes and validates each through
  `ValidatedRouterInfo::from_router_info`, and counts only inserted records.
- `crates/i2pr-daemon/src/bootstrap.rs:819` — the startup log records
  `cache_loaded_count`; `:850` starts a sparse reseed when the store count is
  zero.
- `plans/closure/network-participation/595-status.md` — the six facts, their
  times, the zero inbound NTCP2 promotions, and the
  `integration-not-established` stop.
- `tests/integration/network-participation/run-transit-window.sh` —
  `store_gate_state` reads the first post-load baseline, applies the 30-minute
  budget and 10-minute exploration-idle stop, and records the six facts.
- `scripts/check-public-join-transit-ntcp2-evidence.sh` — kind-aware checker
  for the store-independent gate and the observed classed install.
- `plans/closure/network-participation/592-status.md` — Plan 592 measured 13
  inbound NTCP2 promotions and a table of 59 to 70 on 2026-12-12, so the
  inbound path and table growth are reachable when the public record and store
  are in a healthy state.

## 4. Invariants

1. **The gate is not lowered.** The six facts, their floors, the 30-minute
   budget, the 10-minute exploration-idle stop, and the one-hour window after a
   held gate stay as Plan 595 defined them. The first post-baseline tick floor
   of 40 stays; no threshold is reduced and no budget is extended.
2. **Only fresh, validated records count.** The cache baseline counts records
   the production loader accepts at startup. Stale or expired persisted
   records are not hand-edited into the store, not exempted from validation,
   and no max-age or reachability rule is weakened. A bounded preceding start
   may refresh and persist fresh records; the gate run is a separate fresh
   start whose own baseline must reach the floor.
3. **One identity, one process at a time, no second router.** The data
   directory and `router.identity` stay unchanged. The warm-up and gate starts
   never overlap; ports are free before each. No second i2pr router, reference
   router, or fabricated peer is started.
4. **Inbound promotions are real.** A counted promotion is a peer-dialed,
   authenticated NTCP2 link logged by the daemon before shutdown; outbound
   dials, loopback fixtures, and post-signal lines never count.
5. **Bounded and sanitized.** The gate run stops at its budget or gate, the
   window at its hour, and the process shuts down cleanly with ports free.
   Evidence carries counts, 8-character prefixes, and booleans only; no raw
   RouterInfo, host, key, or payload.
6. **No advertisement or capability change.** Participation stays default-off
   and opt-in, exploration stays on only in the uncommitted overlay, both
   `publish_bound_address` keys and `ssu2.advertise` stay false,
   `router.version` stays `0.9.62`, and no advertised surface is added.

## 5. Scope

### 5.1 In scope

- A bounded source-grounded attribution of the zero cache load: the cache
  loader's acceptance of persisted RouterInfos at the current time, the
  documented freshness boundary, and a deterministic test that pins the rule.
- A bounded attribution of the zero inbound NTCP2 promotions from the 595 log
  and a clean preflight: the router's public record/reachability and inbound
  NTCP2 admission path, naming the first failing owner without substituting a
  second router or a fixture connection.
- A production fix only for a defect proven by those attributions, with a
  deterministic regression and no weakened validation, reachability,
  publication, or admission rule.
- When no defect is proven and the records are simply past freshness, a
  bounded preceding warm-up start on the same identity that refreshes and
  persists fresh records, stops cleanly, and leaves the gate run as a separate
  fresh start; the warm-up is not the gate and its counts are not the evidence.
- One fresh store-independent window via the existing driver and checker, with
  a sanitized evidence file or a blocked closure recording the six facts and
  their times.

### 5.2 Out of scope

- Plans 596 and 597 (closed), Plan 587's indexer fetch, Plan 574's join
  demonstration, Plan 577's confirmed peer test, and Plans 598–601.
- Lowering a gate threshold, extending the budget or hour, or weakening
  RouterInfo freshness, publication, reachability, or inbound admission.
- Starting a second i2pr router, a reference router, or a public relay to
  generate an inbound link.
- Turning exploration off or editing the committed trial file.

### 5.3 Explicitly refused

- Hand-seeding the cache, editing persisted RouterInfos, or bypassing the
  loader's validation to make the baseline pass.
- Counting outbound NTCP2 dials, loopback fixtures, or post-signal events as
  inbound promotions.
- Re-running unchanged inputs without a causal delta.
- Editing Plan 592's or Plan 595's closure record.

## 6. Required production changes

None authorized in advance. If the attribution proves a source defect in the
cache loader, RouterInfo freshness handling, public record publication, or
inbound NTCP2 admission, fix it inside this plan with a deterministic
regression that opens no public socket and re-run the affected lane. Expected
freshness expiry is not a defect: it is answered by fresh record persistence
and a fresh gate start, not by changing the 24-hour rule.

## 7. Work packages

1. **WP1 — cache-load attribution.** Reproduce the 595 cache-load result from
   persisted record age and the loader path; add or cite a deterministic test
   for the 24-hour acceptance boundary and the loader's accepted/rejected
   counts. State whether the zero load is the documented freshness rule or a
   defect; fix only the latter.
2. **WP2 — inbound promotion attribution.** Mine Plan 595's log for inbound
   NTCP2 attempts, publication/reachability outcomes, and peer-pool outcomes,
   then perform a bounded clean preflight of the public record, reachability
   state, and inbound NTCP2 path. Name the first failing owner; do not start a
   second router or a fixture dialer to manufacture a pass.
3. **WP3 — bounded corrective or warm-up.** If WP1/WP2 prove a source defect,
   fix it with a regression. If freshness alone explains the cache, run one
   bounded preceding start on the same identity to refresh and persist fresh
   records, stop it cleanly, verify the identity file is unchanged and ports
   are free, and record its store count as a precondition only.
4. **WP4 — one store-independent window and closure.** Start a fresh process
   on the same data directory with the store-independent gate; stop at the
   gate budget or after the hour, record the sanitized six-fact evidence (or
   the blocked closure with the facts and times), and re-run the existing
   checker and driver self-tests. Do not extend a budget to force a pass.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** An absent gate at its budget is `integration-not-established`;
ten lookup-free minutes is `exploration-idle`; an hour after the gate with
no inbound build is `no-unsolicited-build`; an accept without a forwarded
cell is `no-tunnel-data`; a posture refusal is `participation-refused`. A
precondition that cannot be satisfied without weakening a rule is a named
blocked outcome with its source owner and attempt count.

**Cancellation.** Shutdown stops the counting; a line after the first graceful
shutdown marker does not count. Both the warm-up start and the gate start stop
cleanly with their own bounded drain.

**Restart.** The warm-up and the gate run are separate sequential starts on
the same identity; they never overlap. A second start after a stop is a new
run with its own baseline. The identity file is never replaced.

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

- A deterministic cache-loader/freshness test proves a RouterInfo inside the
  24-hour window is accepted and one older than the boundary is rejected, and
  that the loader reports the accepted count rather than a hand-seeded store
  size.
- Any source fix from WP1/WP2 has a deterministic regression that fails before
  the fix and opens no public socket.
- The existing store-independent gate driver self-test passes its six-fact,
  budget, idle-stop, identity, and late-install cases, and the transit checker
  self-test passes its store-global and classed-install cases.
- The precondition checks fail closed: missing identity, stale/unloaded cache,
  unavailable ports, or absent inbound path produce a named blocked outcome,
  not a fabricated pass.

## 11. Verification commands

```text
cargo test --locked -p i2pr-netdb-persist --lib cache_loader -- --test-threads=1
cargo test --locked -p i2pr-netdb --lib router_info -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib bootstrap -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib transit_owner -- --test-threads=1
bash tests/integration/network-participation/run-transit-window.sh --self-test
bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test
```

The live command is the trial file plus the uncommitted overlay and
`--integration-gate store-independent` on the same data directory, after the
attribution and any bounded warm-up; it is not a second concurrent router.

## 12. Documentation

Update `docs/operations/public-trial/README.md` and the tooling row with the
cache-freshness attribution, the warm-up rule (a separate sequential start,
never the gate), and the inbound-promotion preflight fields. Keep the committed
trial configuration unchanged and do not mirror plan status outside
`plans/`.

## 13. Acceptance criteria

A fresh sanitized evidence file accepted by
`scripts/check-public-join-transit-ntcp2-evidence.sh` with
`integration_gate_kind=store-independent`, the six gate facts, the classed
install observation, and one real post-gate inbound NTCP2 accept with one
forwarded cell; or a blocked closure recording the six facts and their times,
the cache-load and inbound-promotion attribution, and the source-attributed
stop. Identity stable, one process at a time, no lowered threshold, no second
router, ports free afterwards, deterministic tests and both self-tests pass,
and nothing advertised.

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

## 15. Closure evidence required

The sanitized evidence file with the section 13 fields and checker result, or a
blocked closure with the six facts, times, and stop; the WP1 cache-load
attribution and its deterministic test output; the WP2 inbound-promotion
attribution and first failing owner; the warm-up precondition record when one
is used; the exact verification command outputs; and the identity-stability
and ports-free record.

## 16. Handoff notes

Plan 595's closure is the authority for the 2026-12-14 run. The gate driver is
`tests/integration/network-participation/run-transit-window.sh` with
`--integration-gate store-independent`; the checker is
`scripts/check-public-join-transit-ntcp2-evidence.sh`. The visible freshness
rule is `DEFAULT_MAX_AGE` in `crates/i2pr-netdb/src/router_info.rs:20` with
validation at `:283-291`, and the loader is
`crates/i2pr-netdb-persist/src/cache_loader.rs:209`. Plan 596 owns the classed
dual-transport install and Plan 597 owns shutdown admission and the tier
label; do not fold either into this plan or edit Plan 592's or 595's closure.
Nothing is advertised.