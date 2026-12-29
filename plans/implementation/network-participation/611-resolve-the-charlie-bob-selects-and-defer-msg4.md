# Plan 611 — resolve the Charlie Bob selects and defer Msg 4 inside the transport lifetime

**Status:** blocked — `blocked-integration-not-established`. **Closure:** `plans/closure/network-participation/611-status.md`. Successor: Plan 612, registered.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-17.
**Depends on:** Plan 604 is blocked at `blocked-peer-test-not-confirmed`, and its closure is authoritative for the 2026-12-17 run. Plan 513 passed (the live NetDB discovery spine), Plan 550's closure records the production three-party peer test, Plans 574 and 576 passed (public join and a public peer answered a participant lookup), and ADR 0050 is the forward authority for the reachability letter `R`. Plans 598–601 await their external prerequisites; Plans 435, 493 and 494 keep their recorded blockers. Plan 603, 602, 595, 592, 587 and 577 closures are not edited.
**Posture:** Public I2P. One process at a time on the public-trial data directory; no second router, reference router, or fixture.

## 1. Objective

On the unchanged public-trial identity `2ec1012d`, when Bob's signed Msg 4 names a Charlie that the router does not hold in its validated NetDB, resolve that Charlie's `RouterInfo` through the **existing** bounded RouterInfo-kind discovery lookup, defer the signed Msg 4 while the lookup is in flight, and complete the existing seven-message exchange only if a validated record arrives and the carried signature verifies before the transport's `10-second` peer-test table lifetime expires. Then run one bounded live gate on the **unchanged** six-fact gate and 30-minute budget: pass only with the six facts, a confirmed peer-test outcome and `R` transition, and one post-gate forwarded cell, or close blocked naming the first missing fact and the source-attributed owner. No wire-format change, no unvalidated record acceptance, no lowered threshold, and no claim of transit forwarding or eepsite streaming without their own observed lines.

## 2. Why ready

Plan 604's closure is final: on identity `2ec1012d`, the fresh 529-record store, 6 exploratory tunnels, 524 exploratory lookups, routing table 47→74, and 5 in-budget inbound NTCP2 promotions held all six gate facts at 2026-12-17T13:06:43.787852Z. The declared-external peer test **started** (`three_party_peer_test_started role=alice address=declared_external`), and the classed dual-transport install carried its bandwidth letter (`class_letter=N`). The first missing event is Alice's Msg 4 signer lookup: the Bob-selected Charlie has no validated `RouterInfo` in the live `Bootstrap` store, and `validated_signer` (`crates/i2pr-daemon/src/peer_test_three_party.rs:1163-1170`) refuses `no_charlie_record`. Across 10 starts in the process there were 0 outcomes, 18 `no_charlie_record` refusals, 1 `no_third_peer`, 0 `confirmed_external_installed`, and no reachable-true install.

The pieces needed are already present and closed:

1. **The discovery spine owns a live RouterInfo-kind lookup.** Plan 513 closed `NetDbDiscoverySpine::begin_peer_resolution`, which starts wire lookup type `2` through the **outbound** exploratory tunnel and takes the reply through the **inbound** exploratory tunnel's reply path. Its validation uses the lookup engine's rules and inserts only into the router's `Bootstrap` store through `store_mut`; an unvalidated record changes nothing (`netdb_participation.rs:`1806-1990`).
2. **The driver already has the live validated store and the runtime service.** `peer_test_three_party.rs` receives `bootstrap: Option<&Mutex<Bootstrap>>` and `service: &Ssu2RuntimeService`, and `ssu2_pump.rs` owns the same pump where `SSU2` supervision already drives discovery and delivers its composed requests. The `Ssu2ServiceState` and pump setup already carry an `Option<Arc<NetDbDiscoverySpine>>`.
3. **The transport table bounds one exchange at `10 seconds.** `PEER_TEST_TIMEOUT_MS` in `i2pr-transport-ssu2/src/peer_test.rs:62` is the only lifetime; the driver has a 60-second retry and a 10-minute interval and owns no task or timer. The existing group tick can process a deferred Msg 4 without adding a timer.
4. **No new wire format or trust decision is needed.** Msg 4 already carries Charlie's hash, the runtime checks the carried signature under the validated Charlie key, and `ingest_peer_test_block` already binds the Charlie and drives the state machine. The missing work is composition and bounded retention, not a protocol change.

## 3. Current implementation evidence

- `plans/closure/network-participation/604-status.md` — the six facts, the 10 starts, the 18 `no_charlie_record` refusals, the 0 outcomes, the post-gate hour and the driver repair `d182de24`.
- `plans/closure/network-participation/513-status.md` — the closed live discovery spine, its RouterInfo-kind lookup and its validation/insertion rules.
- `crates/i2pr-daemon/src/netdb_participation.rs` — `NetDbDiscoveryState` (`1421`), `pending_resolutions` (`1468`), `begin_peer_resolution` (`1806`), `ingest_routerinfo_store` (`1898`), `follow_routerinfo_referral` (`1939`), and the `pending_resolution_target` / `resolving_expires_ms` lifecycle.
- `crates/i2pr-daemon/src/peer_test_three_party.rs` — `LiveTest` (`126`), `ThreePartyCounters` (`85`), `drive` (`263`), `on_in_session_block` (`409`), Msg 4 handling (`690-780`), `validated_signer` (`1163-1170`), and `resolve_target` (`1131`).
- `crates/i2pr-daemon/src/lib.rs` — `drive_live_discovery` (`2276-2340`) and `NetDbParticipation::discovery` (`2385`).
- `crates/i2pr-daemon/src/ssu2_pump.rs` — the `group_tick` peer-test drive (`810-850`) and `Ssu2CentralPumpInputs` (`38-85`).
- `crates/i2pr-daemon/src/ssu2_enabled_setup.rs` — `Ssu2ServiceState.discovery` (`97`), the `build_normal_ssu2_owner` call (`333`) and the pump input construction (`470`).
- `crates/i2pr-transport-ssu2/src/peer_test.rs` — `PEER_TEST_TIMEOUT_MS = 10_000` and the peer-test table's own expiry.

## 4. Invariants

1. **The gate is not lowered.** The six facts, floors 500/3/60/5 and table 40+5, the 30-minute budget, the 10-minute exploration-idle stop, and the one-hour post-gate window stay exactly as Plan 604 defined them. No threshold is reduced and no budget extended.
2. **Only validated records are accepted.** The peer test resolves Charlie's key only from the live `Bootstrap` validated store; a lookup answer is inserted only through the existing lookup-engine validation and `store_mut` path. An unvalidated, stale, wrong-key or wrong-signature record changes nothing and is counted. The Msg 4 signature is still verified under the resolved Charlie key before the block is ingested.
3. **One resolution at a time, bounded.** The discovery spine keeps at most one active RouterInfo-kind lookup and a bounded requested-resolution queue (`MAX_REQUESTED_RESOLUTIONS = 8`); the driver keeps at most one pending Msg 4 per live nonce, bounded by `THREE_PARTY_MAX_LIVE`. A full queue refuses with a typed counted reason; a lookup that never answers expires on the existing clock and is counted.
4. **The transport lifetime owns the exchange.** A deferred Msg 4 is re-ingested only before the transport peer-test entry expires; the driver adds no timer, no task, no socket and no second table. A record that arrives after expiry is counted as a timeout refusal, not used to revive the exchange.
5. **No second router and no fabricated peer.** Helpers come only from the router's own public sessions and validated NetDB records. No second router, reference router, loopback fixture, hand-seeded record, or fake peer is introduced; the committed trial file stays unchanged.
6. **No wire or advertisement change.** No SSU2 block, message, preimage or signature changes. No configuration key is added; `ssu2.peer_test` remains the single opt-in. No `caps=f`, no advertisement, and `router.version` stays `0.9.62`. `R` remains governed solely by ADR 0050's fresh class-3 confirmation of the exact published external endpoint plus the derived bandwidth class (`caps=RN`, never `R` alone).
7. **Privacy and bounds.** Logs, counters, receipts and closure evidence carry counts, stable typed reasons, booleans and 8-character prefixes only; no raw RouterInfo, host, key, nonce, endpoint or payload. No new dependency, `unsafe` code, unbounded queue, listener or timer is added.

## 5. Scope

### 5.1 In scope

- A bounded targeted-resolution request on `NetDbDiscoverySpine` and its prioritization in `drive_live_discovery`, reused only for the peer test's Bob-selected Charlie and cleaned up on completion, timeout and terminal refusal.
- A bounded deferred Msg 4 state in `ThreePartyPeerTest`, re-checking the validated store on the existing tick, verifying and ingesting the stored Msg 4 when the record arrives, and counting each deferral, completion and timeout.
- Passing the existing `Arc<NetDbDiscoverySpine>` into the SSU2 pump and peer-test driver; no new timer, task or config key.
- Typed counted refusal/observability for request-capacity, lookup-timeout, resolved-charlie and Msg 4 re-ingestion outcomes, through the existing three-party counters cell.
- Deterministic tests, boundary/guard checks, and one bounded live gate on identity `2ec1012d` with the unchanged thresholds and trial file.

### 5.2 Out of scope

- Replacing the discovery spine, changing lookup validation, or changing candidate selection (Plan 489/497/513).
- Changing the seven-message peer-test exchange, signatures, role gates or the transport's 10-second lifetime.
- Lowering any gate threshold, extending the budget, seeding fresh records, or adding a second router or fixture.
- Claiming transit forwarding or an eepsite stream unless the live lines are observed; those remain separate facts from peer-test confirmation.
- Changing ADR 0050's evidence gate, the bandwidth class, `caps=f`, `router.version`, the loopback `fR` lane, or any support-inventory advertisement.
- Editing historical closure records, Plan 604's recorded evidence, or Plan 598–601's external prerequisites.

## 6. Production changes

### 6.1 `crates/i2pr-daemon/src/netdb_participation.rs`

- Add `pub const MAX_REQUESTED_RESOLUTIONS: usize = 8`.
- Add `requested_resolutions: VecDeque<RouterHash>` to `NetDbDiscoveryState` and counts-only fields to `NetDbDiscoveryCounters` (`requested_resolutions_queued`, `requested_resolutions_refused_bound`, `requested_resolutions_cleared`).
- Add `request_resolution(&self, target: RouterHash) -> bool`: refuse and count when the requested queue is full; dedupe against both queues; do not insert a router-hash duplicate; return whether the target is queued or already being resolved. It never writes the store and never starts a lookup itself.
- Add `targeted_resolution_target(&self, store: &RouterInfoStore) -> Option<RouterHash>` returning the first requested target the store does not hold.
- In `pending_resolution_target`, check the requested queue first, then the existing exploration queue; skip a target the store already holds.
- Remove the target from both queues when: `ingest_routerinfo_store` resolves it; `advance_time` expires the active resolution; `begin_peer_resolution` returns `Terminal`; `follow_routerinfo_referral` drops the walk; or a resolution ends through the seam's own cancellation. Count the clear once.
- Keep `resolving` and `exploratory_lookup` separate: the seam already owns two lookup state machines, so one requested RouterInfo-kind resolution can run while an exploration is in flight.

### 6.2 `crates/i2pr-daemon/src/lib.rs`

- In `drive_live_discovery`, replace the single early return with: return only if a RouterInfo-kind resolution is already in flight; otherwise start a requested target when one is pending (even if an exploration is in flight), then keep the existing exploration-in-flight check, then the exploration-named resolution, then a new exploration.
- Use the existing `begin_peer_resolution`, `set_dispatch` and `record_delivery` paths and the existing routing-key derivation; do not add a second lookup engine, a new timer, or a new task.

### 6.3 `crates/i2pr-daemon/src/peer_test_three_party.rs`

- Add `PendingCharlie` (nonce, Charlie hash, the signed Msg 4 block, the transport-entry deadline in milliseconds) with no derived `Debug` of peer values; add `pending_charlie: BTreeMap<u32, PendingCharlie>` bounded by `THREE_PARTY_MAX_LIVE`.
- Add `now_ms: u64` to `on_in_session_block` and pass it from the pump; derive the pending deadline from the same `now_ms` used for the Alice start plus the transport's `PEER_TEST_TIMEOUT_MS`. The driver adds no clock of its own.
- Factor the existing Msg 4 completion (`verify_peer_test_carrier`, `ingest_peer_test_block`, bind `entry.charlie_hash`, `register_signer`, `resolve_target`, build/send Msg 6) into one helper shared by the direct path and the deferred path. The direct path is unchanged when a validated signer exists.
- On Msg 4 with no validated signer: verify the sender/role/hash gates first as today; then store or update the pending block, call `discovery.request_resolution(RouterHash::from_bytes(charlie_hash))` when a discovery handle is present, log `transition=three_party_peer_test_deferred reason=charlie_lookup role=alice`, and **do not** increment `refused_charlie_record` yet. If no discovery handle exists or the queue refuses, count the existing typed refusal and log the stable reason.
- On every `drive_once` before the "nothing due" return, process pending entries: drop and count timeout when `now_ms >= expires_ms` or `service.owns_peer_test(nonce)` is false; when `validated_signer` now returns `Some`, run the shared completion helper against the stored Msg 4; on signature or ingestion failure count the existing typed refusal. Remove the pending entry after completion or timeout.
- Add counts-only fields to `ThreePartyCounters`: `deferred_charlie_lookups`, `completed_charlie_lookups`, `refused_charlie_lookup_timeout`, `refused_charlie_lookup_capacity`. Keep the existing `refused_charlie_record` and `refused_charlie_signature` meanings for direct and re-validated refusals.
- No change to `start_peer_test`, to Bob's `select_third_peer`, to the 60-second retry, to the 10-minute interval, or to the wire messages.

### 6.4 `crates/i2pr-daemon/src/ssu2_pump.rs` and `ssu2_enabled_setup.rs`

- Add `discovery: Option<Arc<NetDbDiscoverySpine>>` to `Ssu2CentralPumpInputs` and pass the same spine already given to `build_normal_ssu2_owner`.
- Pass `discovery.as_deref()` and `now_ms` to `three_party.on_in_session_block` and `three_party.drive`; do not change the pump's task ownership, cadence or shutdown path.

### 6.5 Tests and guards

- `netdb_participation` unit tests for queue bounds (1, exact, max+1), dedupe, store-present skip, requested-before-exploration order, starting a resolution while an exploration is in flight, one-resolution bound, cleanup on completion/timeout/terminal, and counts.
- `peer_test_three_party` unit tests for deferral without premature refusal, typed capacity refusal, resolution completion before deadline, signature/ingestion failure, timeout expiry, no raw values in logs, and counters cell publication.
- `ssu2_three_party_peer_test_mesh`: a deterministic chain where Bob selects a Charlie absent from Alice's store, the driver defers Msg 4, a validated Charlie record appears, and the exchange completes without Alice holding a session to Charlie; keep the existing three-router and divergent-helper cases green.
- Extend `crates/i2pr-daemon/tests/ssu2_three_party_peer_test_boundary.rs` and `netdb_discovery_boundary.rs` with structural rules for the bounded requested queue, the single resolution engine, the validated-store-only signer lookup, no new timer/spawn, and no wire change. Keep every existing rule and inverted probe.

## 7. Work packages

1. **WP1 — bounded targeted resolution on the discovery spine.** Implement §6.1–§6.2 and its unit tests. Prove a requested target starts ahead of an exploration-named peer, while an exploration is in flight, with one resolution at a time and bounded queue, and is cleaned up on every terminal path.
2. **WP2 — deferred Msg 4 in the peer-test driver.** Implement §6.3–§6.4 and its deterministic tests, including the mesh chain where Alice has no session to Charlie. Prove the direct path is unchanged, no raw values are logged, and timeout/capacity refusals are counted.
3. **WP3 — guards, focused suite and docs.** Extend the boundary tests, run the focused suite and self-tests, and update the plan/registry/roadmap and any affected docs. No historical closure is edited.
4. **WP4 — one bounded live gate.** Preflight identity `2ec1012d`, free ports and the fresh store; build the daemon binary; run the unchanged `store-independent` gate. If the gate holds, observe the peer-test confirmation and `R` transition and one post-gate forwarded cell; otherwise close blocked with the first missing fact. Record whether the confirmation came from the deferred resolution, and do not claim forwarding or streaming without their observed lines.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A deterministic test or guard failure stops the plan at that work package; no live run follows. A gate that misses its budget is `integration-not-established`. A peer test whose Charlie record never arrives before expiry is `peer-test-not-confirmed` (counted `refused_charlie_lookup_timeout`). A confirmed peer test that names another address is `address-mismatch`. A missing deterministic record is `no-peer-test-record`. A missing bandwidth class with evidence is `no-bandwidth-class`. A gate that opens and confirms but forwards no cell is `no-tunnel-data`. A refused or unvalidated lookup record is never a confirmation.

**Cancellation.** Graceful shutdown stops gate counting and pending Charlie processing; any line after the first graceful-shutdown marker is excluded. The transport's 10-second lifetime, the driver's 60-second retry, the 10-minute interval and the existing tick are the only cadence; no new timer or task is created.

**Restart.** The identity and data directory are reused; a restart after a stop is a new run with its own baseline. No warm-up overlaps the gate. The identity file is never replaced, and a changed identity fails preflight closed.

**Contention.** One router process at a time; TCP and UDP 17654 are free before launch. One RouterInfo-kind resolution runs at a time; a requested Charlie resolution may run beside an exploration because the seam keeps separate lookup state machines, and the pump's drive gate serializes discovery starts. A full requested queue or a full pending table refuses with a typed reason; the driver never blocks, sleeps, or queues without bound. If the discovery spine is unavailable, the peer test refuses `no_charlie_record` rather than faking a resolution.

## 9. Compatibility and migration

- No SSU2 peer-test block, message, preimage, signature or wire type changes; the seven-message exchange remains wire-compatible with the existing codec and pinned references.
- No configuration schema change; the committed trial file stays unchanged and `ssu2.peer_test` remains the single opt-in. The uncommitted overlay stays routing table, exploration, bandwidth and participation only.
- The ordinary public RouterInfo still gains `R` only under ADR 0050's evidence gate (a fresh class-3 confirmation of the exact published external endpoint plus the derived bandwidth class), and loses it on withdrawal; no stock reader or codec changes.
- Plan 604's recorded evidence and historical closures are untouched; Plan 611 is the forward successor. Support inventory advertised count stays zero; no surface is promoted.

## 10. Required tests

- Discovery spine: requested queue capacity 1, exact load and max+1; dedupe; store-present target skipped; requested target starts before exploration-named target; a requested resolution starts while an exploration is in flight; only one resolution in flight; cleanup on resolve, expiry, terminal start, referral drop and cancellation; counts increment exactly once.
- Peer-test driver: unknown Charlie defers and requests resolution without incrementing `refused_charlie_record`; no discovery handle or full queue refuses with typed counted reasons; a validated record before deadline completes Msg 4 with signature verification and an Msg 6 send; an invalid signature or failed ingestion is counted and changes nothing; expiry counts `refused_charlie_lookup_timeout`; direct known-Charlie path is unchanged; no raw hash, endpoint, nonce or key in logs.
- Mesh: a chain where Alice has no session to Charlie and Bob's selected Charlie is initially absent from Alice's store; after the validated record appears the exchange completes and records the confirmed outcome. Existing three-router and divergent-helper cases remain green.
- Boundary/guard: the new queue is bounded; one lookup engine; signer lookup reads only the live validated store; no new timer, task, socket or `unsafe` code; no wire change; every inverted probe fails closed.
- Live gate: the unchanged six facts; a fresh class-3 confirmation and `R` transition, and one post-gate forwarded cell, or a blocked closure with the first missing fact and the source owner.

## 11. Verification commands

`text
cargo fmt --all --check
cargo test --locked -p i2pr-daemon --lib netdb_participation -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib peer_test_three_party -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib i2pcontrol_inspection -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_mesh -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --test netdb_discovery_live -- --test-threads=1
cargo test --locked -p i2pr-daemon --test netdb_discovery_boundary -- --test-threads=1
cargo test --locked -p i2pr-transport-ssu2 --lib peer_test -- --test-threads=1
cargo test --locked -p i2pr-netdb --lib local -- --test-threads=1
bash scripts/check-m12-floodfill-boundaries.sh
bash tests/integration/network-participation/run-transit-window.sh --self-test
bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-adr-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
python3 scripts/check-doc-paths.py
python3 scripts/check-comment-hygiene.py
python3 -m unittest discover -s tests/planning -p 'test_*.py'
`

Live gate, one process after the focused checks and preflight:

`text
cargo build --locked -p i2pr-daemon --bin i2pr
bash tests/integration/network-participation/run-transit-window.sh \
  --binary target/debug/i2pr \
  --data-dir /home/sugarwookie/.local/share/i2pr-public-trial \
  --trial docs/operations/public-trial/i2pr.toml \
  --run-dir /home/sugarwookie/.local/share/i2pr-public-trial/run-transit-611 \
  --integration-gate store-independent \
  --gate-deadline 1800 --seconds 3600 --creator-public
`

The trial file stays unchanged; the driver derives the same uncommitted overlay. The command is not run while another router process exists, and TCP/UDP 17654 must be free before it starts.

## 12. Documentation

- Update this plan on closure, `plans/registry.md`, `plans/subsystems/network-participation-roadmap.md`, and add `plans/closure/network-participation/611-status.md`.
- Add no new ADR: ADR 0050's public `R` gate and ADR 0049's NTCP2-first participation remain unchanged. The RouterInfo-kind lookup is Plan 513's closed contract.
- Update `docs/architecture/i2pr-daemon.md` and `docs/architecture/tooling.md` only where they describe the discovery spine or peer-test composition; do not mirror plan status outside `plans/`.
- Update `docs/operations/public-trial/README.md` only if a new command or sanitized fact is added; do not weaken any evidence rule.
- Do not edit Plan 604's closure or any historical closure record.

## 13. Acceptance criteria

- The requested-resolution queue is bounded and tested at 1, exact load and max+1; a requested Charlie target is prioritized, starts while an exploration is in flight, and only one RouterInfo-kind resolution runs at a time; every completion, timeout and terminal path clears the queue and counts once.
- With a Bob-selected Charlie initially absent from Alice's validated store, the driver defers the signed Msg 4, requests the RouterInfo lookup, and completes the exchange after a validated record arrives and the signature verifies; an invalid record, failed signature, timeout or full queue is a typed counted refusal with no state change.
- No new timer, task, socket, dependency, `unsafe` code, config key or wire change is added; the driver's direct known-Charlie path is unchanged; the committed trial file is unchanged.
- The existing and new unit, mesh, boundary and guard tests pass; the focused suite and planning checks exit 0.
- One bounded live gate on identity `2ec1012d` uses the unchanged thresholds and trial file: either the six facts hold with a confirmed peer-test outcome, a `reachable=true` install and one post-gate forwarded cell, or a blocked closure records the first missing fact, the new counted refusal/deferral lines, and the source-attributed owner. No second router, no lowered threshold, no hand-seeded store, ports free afterwards, identity unchanged.

## 14. Stop conditions

- A deterministic test cannot pass without accepting an unvalidated record, lowering the reachability or signature gate, widening the lookup selection, or dropping the bounded queue.
- The live gate can hold only by lowering a floor, extending the budget, seeding records, or counting outbound, post-shutdown or fixture events.
- The peer test confirms an address other than the published external endpoint, or the evidence gate accepts a stale, contradictory or class-3-missing snapshot.
- `R` would appear from configuration, from a loopback/private-LAN fixture, without a bandwidth class, or with `f` or another capability letter.
- The identity file changes, ports are busy, another router process exists, or a historical closure/ADR would need rewriting.
- The discovery spine cannot be passed into the pump without a new task, timer, socket or ownership violation.

## 15. Closure evidence required

- `plans/closure/network-participation/611-status.md` with the requirement-to-evidence matrix, exact commands and outcomes, local-versus-CI truth, invariant/security/migration review, and the live facts with times (or the blocked stop).
- If the live gate holds, a sanitized evidence file accepted by `scripts/check-public-join-transit-ntcp2-evidence.sh` with `integration_gate_kind=store-independent`, the six gate facts, a confirmed peer-test outcome, `confirmed_external_installed`, a reachable-true install and one post-gate forwarded cell; the closure also records the sanitized deferral, resolution and completion lines with counts and 8-character prefixes only.
- Deterministic test results for the queue, deferral, resolution, signature/ingestion refusal, mesh and boundary guards; planning checks; the workspace floor if run.
- Updated registry and roadmap and affected docs; no historical closure edited; no new advertised support surface; identity unchanged, ports free, no live router.

## 16. Handoff notes

- Implement WP1–WP3 before any live launch; an unchanged replay of Plan 604 without the resolution path is refused.
- Keep the transport's 10-second peer-test lifetime authoritative: if a lookup answer cannot arrive and be ingested before the entry expires, refuse and count it; do not extend the transport lifetime to make a lookup fit.
- Do not change `PEER_TEST_TIMEOUT_MS`, the 60-second retry, the 10-minute interval, the six-fact gate, the 30-minute budget, ADR 0050, the bandwidth class, `caps=f`, `router.version` or the committed trial file.
- Keep the pending Msg 4, requested target and signer cache bounded and free of raw peer values in logs; no new task or timer.
- The live command writes a new `run-transit-611` directory; keep run artifacts and the overlay uncommitted.
