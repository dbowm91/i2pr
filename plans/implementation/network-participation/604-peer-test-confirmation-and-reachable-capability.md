# Plan 604 — a starting peer test, the Charlie Bob selects, and the reachability letter the test earns

**Status:** blocked — `blocked-peer-test-not-confirmed`. **Closure:** `plans/closure/network-participation/604-status.md`. Successor: Plan 611.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-16.
**Depends on:** Plan 603 is blocked at `integration-not-established`, and its closure is authoritative for the 2026-12-14 run. Plan 550's closure records the production three-party peer test, and Plan 559's closure records the 23-start private-LAN evidence. Plans 590, 594 and 596 passed (the public record's bandwidth class and classed dual-transport NTCP2 install). ADR 0050 (accepted with this plan) resolves the public reachability letter for this one evidence path. Plan 577 stays blocked at `peer-test-not-confirmed`; Plan 592 stays blocked at `blocked-exploration-slow`; Plans 595 and 602 stay blocked at `blocked-integration-not-established`; their closures are not edited. Plans 598–601 await their external prerequisites. Plans 435, 493 and 494 keep their recorded blockers.
**Posture:** Public I2P. One process at a time on the public-trial data directory; no second router, reference router, or fixture.

## 1. Objective

On the unchanged public-trial identity `2ec1012d`, make the router's own three-party SSU2 peer test start for its **declared external endpoint**, accept the Charlie that Bob selects, and record a fresh class-3 `peer-test-result` for that endpoint. Then, only while that evidence is fresh and the bandwidth class is available, publish the router-level reachability letter `R` beside the bandwidth class (`caps=RN`) in the ordinary dual-transport RouterInfo, withdrawing it when the evidence lapses or is contradicted. Verify every source change with deterministic tests, and run one bounded live gate on the unchanged six-fact gate and 30-minute budget: pass with the six facts and one post-gate forwarded cell plus the peer-test and `R` transition lines, or close blocked naming the first missing fact and the source-attributed owner.

## 2. Why ready

Plan 603's closure is final and authoritative: on the 802-record store, identity `2ec1012d`, cache 802, 6 exploratory tunnels, 387 exploratory lookups, and routing table 55→75 held, but inbound NTCP2 promotions were 0 against floor 5. The classed dual record installed at 23:20:35Z (`branch=classed class_letter=N`), and publication was accepted and acknowledged at 23:20:47Z. The router logged one `three_party_peer_test_refused reason=no_third_peer` at 23:20:35.173659Z, no `three_party_peer_test_started`, and reachability later changed to `CandidateReachable` with supporting `local-configured-bind,validated-path` and missing `authenticated-peer-observed-address,peer-test-result,relay-firewalled-signal`. The wire record's only capability is `caps=N`.

Three source-level causal deltas are proven:

1. **Alice's endpoint and the runtime disagree by construction.** `peer_test_three_party::address_under_test` returns `declared_external_peer_test_endpoint()` when `ssu2.external_ipv4` is set (the trial sets `96.236.59.180`). `Ssu2RuntimeService::start_peer_test` accepts the Alice endpoint only when it equals the **bound** socket (`192.168.182.143:17654`), and returns `ProductionPeerTestError::BindingMismatch` otherwise. The existing daemon test `peer_test_address_under_test.rs:108`, `address_under_test_names_the_declared_external_host`, asserts the caller returns the declared external endpoint, so the two contracts contradict. The private-LAN lane passed only because `external_ipv4` was unset; the declared-external path was never exercised live.
2. **The start refusal is silent.** In `ThreePartyPeerTest::drive`, the `start_peer_test(...).is_err()` branch increments `refused_role` and sets the 60-second retry, but logs nothing and publishes nothing. `ssu2_enabled_setup.rs:290` publishes only the I2NP `peer_test` owner's counters, not the three-party driver's. The single `no_third_peer` line and the absence of later `no_third_peer` lines are consistent with the first retry reaching `start_peer_test` and failing silently every 60 seconds; WP2 makes that observable.
3. **Alice pre-selects a Charlie that Bob does not use.** `ThreePartyPeerTest::select_helpers` chooses both Bob and Charlie from **Alice's** live SSU2 sessions and stores `charlie_hash` in Alice's `LiveTest`. Bob receives Msg 1 and chooses his own Charlie with `select_third_peer`, then sends Msg 2. Bob's Msg 4 carries the real Charlie hash in `PeerTestBlock::router_hash` (`build_block(4, Some(entry.charlie_hash), ...)`), but Alice's Msg 4 handler ignores `block.router_hash()`, looks up her pre-selected `entry.charlie_hash` in the signer cache, and resolves that same hash for Msg 6. In a public NetDB Bob's Charlie generally differs from Alice's pick, so the exchange fails at signer lookup or at the Msg 5/7 sender gate. The three-router private mesh hides this because Bob has only one eligible third peer. The runtime-neutral `PeerTestTable::start` also requires a `charlie_hash` for Alice, and `ingest` gates Alice's Msgs 5/7 on it, so the table contract changes with the driver.

A fourth source gap blocks inbound NTCP2 demand even after reachability is earned:

4. **The ordinary dual record has no path to carry `R`.** `validate_options` (`crates/i2pr-netdb/src/local.rs`) rejects caller-supplied `R`; `build_with_published_dual_transport_bandwidth_class` strips any `caps` and pushes only the bandwidth class, producing `caps=N`; `build_with_published_dual_transport_addresses` appends no `caps`; and `install_public_ntcp2_dual_record` (`router_i2np.rs`) calls those builders with no reachability input. Java's `ProfileManagerImpl.shouldCreate` requires `R`, and `TunnelPeerSelector.shouldExclude` excludes `R` alone while accepting `R` beside the derived bandwidth class (`specs/QUALIFICATION-GATES.md:203-216`). With `caps=N`, Java never creates a profile and never selects or dials this router. This is a proven source gap in the Java half of inbound demand; it is not claimed as the sole cause of the 603 zero count.

No unresolved architectural decision remains: ADR 0050 amends ADR 0030's public-`R` prohibition and ADR 0043 D3 R3 for the reachability letter `R` only, with the exact evidence gate below. The `f` permit, the bandwidth-class gate, the loopback `fR` lane, and the rule that configuration never infers reachability all stand.

## 3. Current implementation evidence

- `plans/closure/network-participation/603-status.md` — the six facts, the classed install, the one `no_third_peer` line, and the blocked stop.
- `crates/i2pr-daemon/src/peer_test_three_party.rs` — `address_under_test`, `drive`, `select_helpers`, `select_third_peer`, `on_in_session_block` (Msgs 1–4), `on_out_of_session_block` (Msgs 5/7 and 6), `ThreePartyCounters`, and the 60-second retry / 10-minute interval constants.
- `crates/i2pr-runtime/src/ssu2_runtime.rs` — `start_peer_test` (Alice bound-only endpoint check), `declared_external_peer_test_endpoint`, `bound_peer_test_endpoint`, `ingest_peer_test_block`, `record_peer_test_outcome_locked`, `note_confirmed_external_locked`, `self_publication_material`, `publication_material`, and `build_observed_publication_material`.
- `crates/i2pr-runtime/src/ssu2_peer_relay.rs` — `start_peer_test` and `on_peer_test_with_signer`.
- `crates/i2pr-transport-ssu2/src/peer_test.rs` — `PeerTestTable::start`, `PeerTestEntry`, `ingest`, the sender gate, and the Msg 4 → Msg 7 confirmation path.
- `crates/i2pr-transport/src/reachability.rs` — class 3 `PeerTestResult`, `ReachabilityClassMask::contains`, the corroboration floor of 2, and the 30-minute TTL.
- `crates/i2pr-netdb/src/local.rs` — `validate_options`, `build_with_published_dual_transport_addresses`, `build_with_published_dual_transport_bandwidth_class`, and the loopback `build_floodfill_reachable` proof pattern.
- `crates/i2pr-daemon/src/router_i2np.rs` — `install_public_ntcp2_dual_record` and the classed/classless branches.
- `crates/i2pr-daemon/src/router_info_publication_task.rs` — the per-cycle self-publication refresh, the classed dual install, and the `public_ntcp2_address_installed` transition.
- `crates/i2pr-daemon/src/ssu2_enabled_setup.rs:290` — the only published peer-test counters (the I2NP owner's).
- `crates/i2pr-daemon/tests/peer_test_address_under_test.rs:107-127` — the declared-external assertion that contradicts the runtime check.
- `crates/i2pr-daemon/tests/ssu2_three_party_peer_test_mesh.rs` — the three-router mesh that hides the Bob-chosen Charlie mismatch.
- `specs/QUALIFICATION-GATES.md:203-216`; `docs/adr/0030-loopback-controlled-floodfill-reachability-advertisement.md`; `docs/adr/0043-public-participation-envelope.md`; `docs/adr/0050-peer-test-confirmed-public-reachability.md`.

## 4. Invariants

1. **The gate is not lowered.** The six facts, floors 500/3/60/5 and table 40+5, the 30-minute budget, the 10-minute exploration-idle stop, and the one-hour post-gate window stay exactly as Plan 595 and Plan 603 defined them. No threshold is reduced and no budget is extended.
2. **One identity, one process, no second router.** The trial data directory and `router.identity` stay unchanged; TCP and UDP 17654 are free before each launch; no second i2pr router, reference router, loopback fixture, or fabricated peer is started. Helpers are selected only from the router's own public SSU2 sessions and validated NetDB records.
3. **Reachability and `R` are earned, never configured.** `R` appears only with a fresh `ReachabilityState::Reachable`, supporting class 3 (`peer-test-result`), and `confirmed_external` equal to the exact published external endpoint. No configuration key, `ssu2.advertise` flag, or caller-supplied `caps` can grant `R`; `validate_options` keeps rejecting caller `R`; no `f` appears.
4. **`R` is never alone.** The reachable builder requires the derived bandwidth class and emits `R` beside it (`caps=RN`); a missing class means no `R`. The bandwidth governor's eligibility and the class letter's authority are unchanged.
5. **Withdrawal is automatic.** Evidence expiry, a contradiction, loss of `Reachable`, loss of class 3, loss of the matching confirmed external, shutdown, or peer-test disable removes `R` on the next publication tick and counts it; no stale record keeps `R`.
6. **No advertisement beyond the reachability letter.** No `f`, no `O`, no new bandwidth tier, no `router.version` change (stays `0.9.62`), no support inventory `advertised = true`, and no addressbook or capability-surface claim. `specs/support.toml`'s advertised count stays zero.
7. **Privacy and bounds.** Logs and counters carry counts, stable typed reasons, booleans, and 8-character prefixes only; no raw RouterInfo, host, key, nonce, endpoint, or payload. No new dependency, unsafe code, unbounded queue, listener, timer, or configuration key is added.

## 5. Scope

### 5.1 In scope

- The runtime Alice endpoint ownership check accepting the declared external endpoint as well as the bound endpoint, with a typed refusal for any other endpoint.
- The optional-Charlie peer-test state: Alice picks only Bob; Bob picks Charlie; Alice learns the actual Charlie from Msg 4's `router_hash`, verifies with that Charlie's validated signing key, binds it, and uses it for Msg 5/7.
- Typed, counted, privacy-safe refusal logging for every three-party start and relay refusal path, and publication of the three-party counters through the existing inspection seam.
- ADR 0050; the sealed `PeerTestReachabilityProof`; the `build_with_published_dual_transport_reachable_bandwidth_class` builder; the runtime public peer-test evidence gate; the publication task's single mint site; the guard-script extension; the `public_ntcp2_address_installed` reachability field.
- Deterministic tests, boundary/guard checks, and one bounded live gate run on identity `2ec1012d` with the unchanged thresholds and trial file.

### 5.2 Out of scope

- Rewriting Plans 577, 587, 592, 595, 602 or 603 closure records; re-running Plan 587; Plans 598–601; Plan 435, 493 or 494.
- Lowering any gate threshold, extending the 30-minute budget or the hour, hand-seeding fresh records, editing persisted RouterInfos, or starting a second router/fixture/reference router.
- Raising the bandwidth class without a fresh governor permit; adding `caps=f`, `O`, or any other capability letter; changing `router.version`; changing the committed trial file; using `ssu2.advertise` to grant reachability; adding an advertised support surface.
- Changing the SSU2 peer-test wire layout, block types, signatures, preimages, or the transport reachability model's thresholds and classes.

### 5.3 Explicitly refused

- Repeating Plan 603 unchanged without the source-level causal deltas.
- Publishing `R` from configuration, a loopback or private-LAN fixture, a single peer observation, or a peer test that does not name the exact published external endpoint.
- Publishing `R` without a bandwidth class (`caps=R` alone), or weakening `validate_options` to accept caller-supplied `R`.
- Counting outbound promotions, post-shutdown lines, or fixture links as gate facts.
- Treating an unsigned Msg 5/7 or an inferred observation as confirmation-grade evidence.

## 6. Required production changes

### 6.1 `crates/i2pr-transport-ssu2/src/peer_test.rs`

- Change `PeerTestEntry.charlie_hash` to `Option<[u8; 32]>`.
- `PeerTestTable::start` takes `charlie_hash: Option<[u8; 32]>`. Alice requires `None`; Bob and Charlie require `Some`. No wire or codec change.
- On Alice's Msg 4 ingest, require `block.router_hash()` to be `Some`, reject it when it equals Alice's or Bob's hash, and bind it into the entry only after the signature and freshness gates pass. A later Msg 4 that names a different Charlie is refused.
- The sender gate for Alice's Msgs 5/7 reads the bound `charlie_hash`; no Msg 5/7 can match before Msg 4 has bound it.
- Keep `PeerTestCounters` and its privacy-safe shape.

### 6.2 `crates/i2pr-runtime/src/ssu2_peer_relay.rs` and `crates/i2pr-runtime/src/ssu2_runtime.rs`

- Thread the optional `charlie_hash` through `Ssu2PeerRelayService::start_peer_test`.
- `Ssu2RuntimeService::start_peer_test` takes `charlie_hash: Option<[u8; 32]>`. Role bindings: Alice requires `alice_hash == local` and `charlie_hash.is_none()`; Bob requires `bob_hash == local` and `charlie_hash.is_some()`; Charlie requires `charlie_hash == Some(local)`.
- For Alice, replace the bound-only endpoint check with: the endpoint equals the bound v4 or v6 socket **or** equals `declared_external_peer_test_endpoint()`; otherwise return `ProductionPeerTestError::BindingMismatch`. Update the function's doc comment, which currently says Alice may only attest a bound endpoint.
- Add an opaque `Ssu2PeerTestReachability` evidence value, constructible only inside `ssu2_runtime.rs`, returned by `Ssu2RuntimeService::public_peer_test_reachability(&self) -> Option<Ssu2PeerTestReachability>` only when all of: not shutdown; `ssu2.peer_test` enabled; `external_ipv4` set and globally routable; `configured_ssu2_port` nonzero; `confirmed_external == declared_external_peer_test_endpoint()`; the reachability snapshot after `poll_expiry` is fresh, is `Reachable`, is IPv4, and its `supporting_classes` contains class 3; and no contradiction is present.
- Do not change `publication_material`'s loopback clamp or `self_publication_material`'s observed-address path. The evidence value gates only the dual-record builder.
- Add runtime tests for the positive gate and for every negative condition (shutdown, peer-test off, missing external, stale snapshot, `CandidateReachable`, missing class 3, mismatched `confirmed_external`).

### 6.3 `crates/i2pr-daemon/src/peer_test_three_party.rs`

- Change `LiveTest.charlie_hash` to `Option<[u8; 32]>`.
- Replace `select_helpers` with a single-Bob chooser: pick one `Bob` from `established_peers` in the existing deterministic order. Do not pre-pick Charlie.
- `drive` starts Alice with `charlie_hash: None` and stores `charlie_hash: None`. Map every `start_peer_test` refusal to a stable typed reason (`not_permitted`, `unavailable`, `binding_mismatch`, `resource_denied`, or `start_refused`) and log `transition="three_party_peer_test_refused", reason="...", role="alice"`. Count each reason in `ThreePartyCounters`; keep the existing `no_third_peer` log and counter.
- In the Msg 4 handler, read `block.router_hash()`, refuse a missing hash or one equal to Alice's or Bob's hash, resolve Charlie's signing key from the validated NetDB through `validated_signer`, pass that key to `service.ingest_peer_test_block`, bind the actual hash into the live entry, register the signer, and resolve Msg 6's target from the bound hash. A missing validated record counts and logs `reason=no_charlie_record`; a failed signature logs `reason=charlie_signature`.
- In the out-of-session Msg 5/7 handler, require the bound `charlie_hash` and use it for both the sender gate and the signer lookup; a missing binding counts and logs `reason=charlie_unbound`.
- Bob's Msg 1 and Charlie's Msg 2 pass `Some(charlie_hash)` to `start_peer_test`. Keep Bob's `select_third_peer` and the existing helper signer registration.
- Add a typed counter cell and `counters_cell()` accessor; keep the counters counts-only.

### 6.4 Inspection publication

- Extend `crates/i2pr-daemon/src/i2pcontrol_inspection.rs` with `publish_three_party_peer_test_counters`, `three_party_peer_test_counters`, and `three_party_peer_test_counters_snapshot` beside the existing peer-test cell.
- In `crates/i2pr-daemon/src/ssu2_enabled_setup.rs`, publish `three_party.counters_cell()` immediately after the existing `peer_test` publication at line 290.
- A deterministic test reads the snapshot and proves the typed refusal counters increment; an unpublished cell stays a gap, not a fabricated zero.

### 6.5 `crates/i2pr-netdb/src/local.rs`, `floodfill_role.rs` and `lib.rs`

- Add the sealed `PeerTestReachabilityProof` with `attest_public_peer_test()` and a redacted `Debug`. Export it from `lib.rs`.
- Add `build_with_published_dual_transport_reachable_bandwidth_class(published, options, ssu2, ntcp2, proof: &PeerTestReachabilityProof, class: BandwidthClass)`. It repeats the bandwidth builder's qualification, dual-host, family and encode checks; strips any caller `caps`; appends `R` plus the class letter (for example `RN`); refuses any `f`; and leaves `validate_options` and every existing builder unchanged.

### 6.6 `crates/i2pr-daemon/src/router_i2np.rs` and `router_info_publication_task.rs`

- `install_public_ntcp2_dual_record` takes `reachability_proof: Option<&i2pr_netdb::PeerTestReachabilityProof>`. With a proof and a capacity class it calls the reachable bandwidth builder; with a class and no proof it calls the existing bandwidth builder; with no class it calls the classless builder and never emits `R`.
- Carry a boolean `reachable` in `PublicDualRecordInstall` and log `reachable = installed.reachable` in the `public_ntcp2_address_installed` transition. The class letter is still logged when present.
- In `router_info_publication_task.rs`, ask `handle.service().public_peer_test_reachability()` before the install and mint `PeerTestReachabilityProof::attest_public_peer_test()` **only** when that returns `Some`. This file is the single mint site. Pass the proof to `install_public_ntcp2_dual_record`.
- Do not change the order: self-publication refresh, then the base record, then the classed dual install. The task's existing `public_ntcp2_endpoint_wait` and `base_router_info` logic stay.

### 6.7 Guard script

Extend `scripts/check-m12-floodfill-boundaries.sh` without weakening a rule:

- Require `build_with_published_dual_transport_reachable_bandwidth_class` to take both `PeerTestReachabilityProof` and `BandwidthClass`.
- Require `attest_public_peer_test` to appear only in `crates/i2pr-daemon/src/router_info_publication_task.rs`; refuse it in `config.rs`, `router_i2np.rs`, `self_publication.rs` and every other daemon source file.
- Require the ordinary builders and `validate_options` to stay free of an appended `R`; assert the forbidden-letter list still contains `R` and that `router_i2np.rs` passes the proof through rather than constructing one.
- Keep every existing positive and negative assertion; the guard is a strengthening, never a replacement.

## 7. Work packages

1. **WP1 — endpoint contract and refusal observability.** Implement §6.1–§6.2's endpoint and optional-Charlie runtime contract, §6.3's typed refusal logging/counters, and §6.4's inspection publication. Run the runtime, transport, daemon driver and inspection snapshot tests. The existing declared-external test must pass, and a new runtime test must prove that the declared external endpoint is accepted while a foreign endpoint is refused.
2. **WP2 — Bob-chosen Charlie.** Implement the optional-Charlie table state and the driver's Bob-only helper choice and Msg 4 binding. Run the peer-test unit, mesh and boundary tests, including a three-router chain where Alice has no session to Charlie and a four-router case where Bob's Charlie differs from a peer Alice would have picked. No wire-format change.
3. **WP3 — evidence-gated reachability letter.** Implement §6.5–§6.7 and confirm ADR 0050. Run the netdb builder tests, the runtime evidence-gate tests, the publication-task tests, and the guard script. Prove `caps=RN` with evidence, `caps=N` without, classless without a class, caller `R` still refused, and withdrawal on each evidence loss.
4. **WP4 — verification and one bounded live gate.** Run the affected focused tests, the two self-tests, the guard scripts, and the workspace floor. Preflight identity `2ec1012d` and the fresh store; confirm ports free and no live router; build the daemon binary; run one bounded `store-independent` gate with the unchanged command and thresholds. Record the new peer-test and `R` transition lines, write a sanitized pass evidence file if the gate holds, or close blocked with the first missing fact and its source-attributed owner. Update the registry, roadmap, `specs/CONFORMANCE.md`, `specs/QUALIFICATION-GATES.md`, the public-trial README if a new fact is added, and the closure record.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A deterministic test or guard failure stops the plan at that work package; no live run follows. A live gate that misses its budget is `integration-not-established`; a peer test that starts but never confirms is `peer-test-not-confirmed`; a peer test that confirms an address other than the published endpoint is `address-mismatch`; a missing deterministic record is `no-peer-test-record`; a missing bandwidth class with evidence is `no-bandwidth-class`. A missing validated record, signature, or signer is a typed, counted refusal and never a confirmation.

**Cancellation.** Graceful shutdown stops all gate counting; any line after the first graceful-shutdown marker is excluded. The peer-test driver's 60-second retry and 10-minute interval remain the only cadence; no new timer or task is created.

**Restart.** The identity and data directory are reused; a restart after a stop is a new run with its own baseline. No warm-up overlaps the gate. The identity file is never replaced, and a changed identity fails the preflight closed.

**Contention.** One router process at a time; ports 17654 must be free before launch. Helpers are chosen only from live public SSU2 sessions; a helper without a validated record is refused, not guessed. The inspection counter cell is read-only to consumers and published only by the composition root.

## 9. Compatibility and migration

- No SSU2 peer-test block, message, preimage or signature change; the seven-message exchange is wire-compatible with the existing codec and reference pins.
- No configuration schema change; the committed trial file stays unchanged. The uncommitted overlay remains routing table, exploration, bandwidth and participation only.
- The public RouterInfo gains `R` only under the evidence gate and loses it on withdrawal; stock readers and the pinned Java/i2pd codecs need no change. The expected Java predicates (from `specs/QUALIFICATION-GATES.md:203-216`) are `shouldCreate` true with `RN` and `shouldExclude` false; this is a source-derived expectation, not an observed stock selection claim.
- Historical closure records and ADR 0030/0043 text are untouched; ADR 0050 is the forward amendment. Support inventory advertised count stays zero; no surface is promoted.

## 10. Required tests

- Runtime: Alice accepts the declared external endpoint and the bound endpoint, refuses a foreign endpoint with `BindingMismatch`, and rejects optional-Charlie mismatches for Bob/Charlie; the public evidence gate is positive only for fresh `Reachable` with class 3 and the matching `confirmed_external`, and negative for each missing condition.
- Transport: `PeerTestTable::start` role/hash rules; Alice Mg 4 binds the block's `router_hash` and rejects a missing/duplicate/different hash; Msg 5/7 sender gate uses the bound hash; a signed Msg 7 with the observed declared endpoint still yields `DirectReachabilityConfirmed`.
- Daemon driver: a three-router chain where Alice has no session to Charlie completes; Bob's selected Charlie differs from a peer Alice had in her own established set and the exchange still completes; a rejection records the typed counter and log with no raw endpoint; the inspection snapshot exposes the counters.
- Runtime/netdb/daemon publication: with proof + class the record's `caps` is `RN` and `router.version` stays `0.9.62`; without proof + class it is `N`; with proof and no class it is classless with no `R`; `validate_options` still rejects caller `R`; withdrawal removes `R` and counts it; `build_floodfill_reachable` and `caps=f` are unchanged.
- Guard/self-tests: `scripts/check-m12-floodfill-boundaries.sh`, `tests/integration/network-participation/run-transit-window.sh --self-test`, `scripts/check-public-join-transit-ntcp2-evidence.sh --self-test`, and the planning checks below.

## 11. Verification commands

```text
cargo fmt --all --check
cargo check --locked --workspace --all-targets
cargo test --locked -p i2pr-transport-ssu2 --lib peer_test -- --test-threads=1
cargo test --locked -p i2pr-transport --lib reachability -- --test-threads=1
cargo test --locked -p i2pr-runtime --lib peer_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib peer_test_three_party -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib i2pcontrol_inspection -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib router_i2np -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib router_info_publication_task -- --test-threads=1
cargo test --locked -p i2pr-daemon --test peer_test_address_under_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_mesh -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_boundary -- --test-threads=1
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
```

Live gate, one process after the focused checks and preflight:

```text
cargo build --locked -p i2pr-daemon --bin i2pr
bash tests/integration/network-participation/run-transit-window.sh   --binary target/debug/i2pr   --data-dir /home/sugarwookie/.local/share/i2pr-public-trial   --trial docs/operations/public-trial/i2pr.toml   --run-dir run-transit-604   --integration-gate store-independent   --gate-deadline 1800 --seconds 3600 --creator-public
```

The trial file stays unchanged; the driver derives the same uncommitted overlay. The command is not run while another router process exists, and TCP/UDP 17654 must be free before it starts.

## 12. Documentation

- Add `docs/adr/0050-peer-test-confirmed-public-reachability.md` (accepted with this plan) and link it from this plan and the closure.
- Update `specs/QUALIFICATION-GATES.md` with the peer-test-confirmed public `R` evidence path and keep the Java predicates' source citations; do not weaken the `f` or bandwidth gates.
- Add a forward scope section to `specs/CONFORMANCE.md` for the peer-test-confirmed public reachability letter; do not rewrite historical scope prose.
- Update `docs/operations/public-trial/README.md` only if a new fact or command is added; do not mirror plan status outside `plans/`.
- On closure, update this plan's status, `plans/registry.md`, `plans/subsystems/network-participation-roadmap.md`, and write `plans/closure/network-participation/604-status.md`. Historical closure records stay untouched.

## 13. Acceptance criteria

- The runtime accepts the declared external endpoint for Alice, refuses every other endpoint, and the declared-external daemon test and new runtime/driver tests pass.
- The three-party exchange completes with a Charlie chosen by Bob in a topology where Alice has no session to Charlie; a divergent-helper case also completes; refusals are logged with a stable reason and counted, and the inspection snapshot exposes the counters.
- With a fresh class-3 peer-test confirmation for the exact published external endpoint, the ordinary dual record carries `caps=RN` and `router.version=0.9.62`; without the proof it carries `N`; without a class it carries no `R`; caller `R` stays rejected; withdrawal removes `R` and counts it; `f` and the floodfill `fR` builder are unchanged.
- The guard script and its existing assertions pass without weakening, and the new mint-site/ builder rules fail when inverted in an isolated check.
- One bounded live gate on identity `2ec1012d` uses the unchanged thresholds and trial file: the six facts hold with one post-gate forwarded cell and the peer-test/`R` transitions are recorded, or a blocked closure records the first missing fact, the new refusal/evidence lines, and the source-attributed owner. No second router, no lowered threshold, no hand-seeded store, ports free afterwards, identity unchanged.

## 14. Stop conditions

- A deterministic test cannot pass without weakening the reachability gate, the peer-test signature/sender gate, the dual-record qualification, or the bandwidth-class eligibility.
- The live gate can hold only by lowering a floor, extending the budget, hand-seeding records, or counting outbound, post-shutdown or fixture links.
- The peer test confirms an address other than the published external endpoint, or the evidence gate accepts a stale, contradictory, or class-3-missing snapshot.
- `R` would appear from configuration, from a loopback/private-LAN fixture, without a bandwidth class, or with `f` or another capability letter.
- The identity file changes, ports are busy, another router process exists, or a historical closure/ADR would need rewriting.
- The guard script cannot express the mint-site or builder rule without a fail-open gap.

## 15. Closure evidence required

- `plans/closure/network-participation/604-status.md` with the requirement-to-evidence matrix, exact commands and outcomes, local-versus-CI truth, invariant/security/migration review, and the live facts with times (or the blocked stop).
- If the live gate holds, a sanitized evidence file accepted by `scripts/check-public-join-transit-ntcp2-evidence.sh` with `integration_gate_kind=store-independent`, the six gate facts, the classed-install observation, and one post-gate inbound NTCP2 accept with one forwarded cell; the closure also records the sanitized `three_party_peer_test_started`, `three_party_peer_test_outcome outcome=direct_reachability_confirmed`, `confirmed_external_installed` and `public_ntcp2_address_installed reachable=true` lines with 8-character prefixes or booleans only.
- Deterministic test results for the endpoint, helper-topology, observability, proof/builder, and withdrawal tests; guard-script result; planning-check results; the workspace floor if run.
- Updated registry, roadmap and docs; no historical closure edited; no new advertised support surface; identity unchanged, ports free, no live router.

## 16. Handoff notes

- Implement WP1–WP3 before any live launch; a live gate without the deterministic fixes is the refused identical replay of Plan 603.
- The one unresolved policy decision is ADR 0050; if the maintainer rejects it, WP1–WP2 may still land as source fixes, but `R` publication must not be implemented and this plan stops at WP3.
- Do not change `caps=f`, `router.version`, the bandwidth-class eligibility, the committed trial file, or any Plan 603/602/595/592/577 closure record.
- The live command writes a new `run-transit-604` run directory; keep all run artifacts and the overlay uncommitted.
