# Plan 628 — resolve lease-gateway RouterInfos before gateway probing

**Status:** closed — `passed-resolve-lease-gateway-routerinfos`. Closure: `plans/closure/network-participation/628-status.md`. The discovery-spine wiring, bounded wait and eight deterministic tests landed; window `run-indexer-631` recorded six sampled gateways requested and resolved (0 refused, 0 wait-expired), zero `gateway_router_info_missing` terminals, five NTCP2 links with accepted gateway-boundary delivery, one dial deadline (`a50b9427`), five unproven 180-second probe reply waits, the gateway oracle `no_inbound_syn_ack`, the return-path oracle `no-inbound-with-own-return-path-proven` with `oracle_positive=false`, the `notbob` page retrieved over `ntcp2`, the own-inbound echo returned and `i2p-projekt` at its deadline; clean shutdown with `integration_store_count=344`, identity mtime unchanged, trial md5 unchanged and ports free. Overall public router capability remains open.
**Predecessor:** Plan 627 (closed passed at `passed-observe-lease-gateways-and-trial-reply-attribution`; closure `plans/closure/network-participation/627-status.md` and window 630 facts are authoritative and are not rewritten). This plan is the new plan-of-record for the next bounded public observation window `run-indexer-631`.
**Authority kept:** Plans 627, 626, 625, 624, 623, 622, 621, 620, 619, 616, 597, 589, ADR 0049, ADR 0050, ADR 0052, ADR 0054. Plan 625's closure, evidence file and checker remain valid and unchanged.
**Subsystem:** network-participation. **Classification:** capability (bounded on-demand lease-gateway RouterInfo acquisition and probe progression) plus one bounded public-network measurement.
**Registered:** 2026-12-25.
**Depends on:** Plan 627's closed passed closure and window 630 facts; Plan 624's closed passed gateway-boundary probe; Plan 615/ADR 0052's direct and reply-path discovery spine; the unchanged trial invariants and frozen reference pins (Java I2P 2.13.0, i2pd 2.61.0).
**Posture:** Public I2P. One process at a time on the trial data directory and unchanged committed trial file and identity `2ec1012d`; TCP/UDP `17654` remains forwarded to this host; `docs/operations/public-trial/i2pr.toml` stays byte-identical (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); uncommitted overlay and outside-git seed only; no local-only evidence, no second router, no hosted indexer, no local fixture, no cleartext fetch, no advertisement.

## 1. Objective

Add bounded on-demand RouterInfo acquisition for the sampled gateway-boundary probes and run one fresh bounded public observation window:

1. **Wire the existing discovery spine into the trial destination.** Pass the daemon's shared `NetDbDiscoverySpine` through `Ssu2OwnerInputs.discovery` into `TrialDestinationSpec`/`TrialDestinationRunner`. No new task, timer, channel, socket, lookup policy or queue bound.
2. **Request targeted resolution for a missing sampled gateway.** When a gateway-probe attempt starts and the gateway's validated RouterInfo is absent from the local bootstrap store, request one targeted RouterInfo resolution through the existing `NetDbDiscoverySpine::request_resolution` path, at most one trial-requested target outstanding at a time in probe order. A refused request (bounded requested queue full) is retried within the same attempt up to three total request calls, with sanitized log lines.
3. **Hold a bounded watch before the existing terminal.** Keep the begun attempt in a bounded `gateway routerinfo wait` instead of immediately terminating `RouterInfoMissing`: when the validated record arrives, continue through the existing `admit_ntcp2_dial_target` and dial-request path; when the wait deadline (12 s, covering the spine's 5 s lookup total deadline plus drive cadence and margin) passes without the record, keep the existing `RouterInfoMissing` terminal; when discovery is absent, preserve the existing immediate `RouterInfoMissing` terminal; when the router shuts down while waiting, keep the existing `ProbeUnresolved` terminal. Lease expiry remains checked at delivery as before.
4. **Preserve the gateway-boundary contract.** Keep `GatewayBoundaryCounts`'s 27-field set, the typed terminal counters, the oracle precedence and the terminal-total invariant unchanged. Only sanitized, bounded log lines are added for the lookup wait.
5. **One bounded public window `run-indexer-631`** on the unchanged identity, trial file and overlay, with TCP/UDP `17654` forwarded and clean shutdown. Record whether the sampled gateways resolve, dial, link, deliver and receive a reply; never force a cause.

Explicitly out of scope: remote gateway instrumentation, `i2p-projekt` SYN-timeout diagnosis or repair, the own-inbound echo observation, the (b) peer-termination seam, the nine-message garlic residual, changes to `MAX_REQUESTED_RESOLUTIONS`, the lookup policy deadlines, `drive_live_discovery` ordering or the spine seam, wire/config/dependency/crypto changes, advertisement, and any rewrite of Plans 625/626/627 closures, evidence files or checkers.

## 2. Why ready

- **Window 630 named the exact first missing fact.** All eight sampled remote lease gateways (`42795e81`, `56d13a8d`, `aa6bff28` for `a0ce38ce`; `ee851d91`, `00d0affd`, `68a8024e`, `eea26dd4`, `0bb9f2f1` for `6e27989e`) had `router_info_present=false`, and all eight gateway probes ended `gateway_router_info_missing` with no dial, link, delivery or reply wait; the aggregate oracle records `no_ntcp2_link_router_info_missing` with `oracle_positive=false`.
- **The discovery machinery is already live and working in the trial.** Window 630 recorded 125 exploratory DatabaseLookup sends, 509 `RouterInfo lookup` lines, 226 `RouterInfo store recovered` lines and 133 `new floodfill RouterInfo stored` lines, while all eight lease gateways remained locally absent. The missing step is a targeted request for those sampled gateway hashes, not a new discovery engine.
- **Targeted resolution already exists and is prioritized.** `NetDbDiscoverySpine::request_resolution` dedups against resolving/requested/pending targets and bounds the requested queue at `MAX_REQUESTED_RESOLUTIONS = 8` (counting refusals); `drive_live_discovery` checks `resolution_in_flight`, then starts `targeted_resolution_target` first, ahead of exploration and pending peers, and `advance_time` clears an expired target so the queue advances. `RouterExploratory::advance` and the maintenance tick both drive the same spine every second with the published reply path.
- **Both reply paths land in the store `PeerReconcile::validated_record` reads.** Tunneled replies are ingested through `spine.ingest_routerinfo_store(bootstrap.store_mut(), ...)` and direct authenticated `DatabaseStore` replies are ingested into the same bootstrap store through `ingest_authenticated_router_store`; the validated store then makes the gateway dialable.
- **The probe seam is small and the fallback is explicit.** `TrialDestinationSpec` is constructed in exactly two places (`ssu2_owner_setup.rs` and the `trial_destination.rs` test helper); existing probe tests run without discovery, so `discovery: None` preserves their immediate `RouterInfoMissing` behavior while new tests exercise a real spine.
- **No wire, configuration, dependency, crypto or protocol change is needed.** The trial path, gateway-boundary counters, oracle, driver pattern and frozen trial invariants exist and are unchanged.

## 3. Current implementation evidence

- `crates/i2pr-daemon/src/trial_destination.rs`: `TrialDestinationSpec` and `TrialDestinationRunner` have no discovery handle; `start_gateway_probe` resolves `peer_reconcile.validated_record` once and immediately notes `RouterInfoMissing` when absent; `advance_gateway_probe` handles only `gateway_probe: Option<GatewayProbeHandle>` (link wait), bounded reply waits and echo; `finalize_gateway_probe_on_shutdown` terminals `gateway_probe` and reply waits as `ProbeUnresolved` and clears queued samples. `test_runner_with_bootstrap` is the sole test constructor. `MAX_GATEWAY_PROBE_SAMPLES = 8`.
- `crates/i2pr-daemon/src/ssu2_owner_setup.rs`: `Ssu2OwnerInputs` carries `discovery: &'a Option<Arc<NetDbDiscoverySpine>>`; the trial destination spec construction has no discovery field; `RouterExploratory::new` receives `discovery.clone()`.
- `crates/i2pr-daemon/src/netdb_participation.rs`: `MAX_REQUESTED_RESOLUTIONS = 8`; `request_resolution` returns true for resolving/requested/pending duplicates and false for a full requested queue (incrementing `requested_resolutions_refused_bound`); `advance_time` expires a resolving target, clears it from both queues and counts `resolutions_expired`; `targeted_resolution_target` returns the first requested target not in the store; `ingest_routerinfo_store` clears the target when the record resolves.
- `crates/i2pr-daemon/src/lib.rs`: `drive_live_discovery` awaits an in-flight resolution and otherwise starts `targeted_resolution_target` before exploration or pending peers; `start_peer_resolution` composes a RouterInfo DatabaseLookup through `begin_peer_resolution` with the published reply path (or ADR 0052 direct fallback only when no reply path plus a live direct session is eligible); the lookup policy is `DEFAULT_TOTAL_DEADLINE_MS = 5_000` and `DEFAULT_PER_ATTEMPT_DEADLINE_MS = 1_500` (`crates/i2pr-netdb/src/lookup_policy.rs`).
- `crates/i2pr-daemon/src/ssu2_supervision.rs` and `crates/i2pr-daemon/src/ssu2_pump.rs`: `RouterExploratory::advance` publishes the reply path and drives discovery every second; `ingest_tunnel_data` ingests a DatabaseStore via the spine; direct authenticated DatabaseStore replies are inserted into the bootstrap validated store, so a direct reply is visible to `validated_record` even if the spine's resolving state only clears at its 5 s expiry.
- `crates/i2pr-daemon/src/gateway_boundary.rs`: `FIELD_COUNT = 27`; the oracle maps no link with `gateway_router_info_missing > 0` to `NoNtcp2Link(RouterInfoMissing)`; the tests pin `terminal_total() == probe_attempts` and the non-terminal counter set.
- Window 630 facts are recorded in `plans/closure/network-participation/627-status.md` and are not rewritten.

## 4. Invariants

- The committed trial file stays byte-identical (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); identity `2ec1012d`, the outside-git seed and the byte-identical overlay policy stay unchanged; one process at a time on TCP/UDP `17654`.
- No advertisement: `router.version=0.9.62`, zero advertised `specs/support.toml` entries, `caps=f` refusal, SAM/I2CP/console/service-tunnels/transit/floodfill off.
- Sanitized evidence only: counts, booleans, field names, 8-character lowercase prefixes, timestamps and md5; no IP literals, URLs, full 64-hex hashes, RouterInfo bytes, keys, seeds or payloads. Gateway lookup log lines are bounded per gateway: at most three request/refusal lines total, one resolved line and one wait-expired line, across at most `MAX_GATEWAY_PROBE_SAMPLES` (8) gateways.
- `GatewayBoundaryCounts` field set (27), typed terminal counters, oracle precedence and terminal-total invariant are unchanged; every begun attempt ends in exactly one existing terminal counter. Record arrival uses the existing admission/dial outcomes; wait deadline expiry uses `RouterInfoMissing`; shutdown while waiting uses `ProbeUnresolved`; lease expiry remains checked after an accepted delivery and is not moved into the wait.
- The shared discovery spine's lookup policy, queue bounds and drive ordering are unchanged. At most one trial-requested resolution target is outstanding at a time; a refused request retries at a 2 s cadence up to three total request calls inside the same fixed 12 s wait; an accepted request is never re-requested by this plan. No unbounded retry loop, new task, timer, channel, socket or wire message.
- `discovery: None` preserves the existing immediate `RouterInfoMissing` behavior; discovery `Some` but not driven still terminates by the same bounded wait deadline.
- No wire format, configuration key, dependency, crypto primitive, storage format, listener, public API or advertisement change; no local zero-hop path, synthetic LeaseSet, second router, hosted indexer or cleartext fetch. Checkers are never weakened and prior closures/evidence are not rewritten.
- Rust comments and checker headers never carry plan tokens, work-package tokens, `plans/` paths or plan-section references.

## 5. Scope

**In scope:** passing the existing discovery handle into the trial runner; bounded targeted RouterInfo request at probe start with refusal retry and sanitized bounded logs; bounded gateway-RouterInfo wait state (record arrival dial path, deadline expiry terminal, shutdown terminal, lease-expiry preservation, no-discovery fallback); deterministic tests including a pre-fix failure; one bounded public window `run-indexer-631`; closure, registry/roadmap/README updates.

**Out of scope:** changes to `NetDbDiscoverySpine`, `drive_live_discovery`, lookup policy deadlines or `MAX_REQUESTED_RESOLUTIONS`; changing `GatewayBoundaryCounts`/oracle/return-path counters; remote gateway instrumentation; `i2p-projekt` SYN-timeout diagnosis or repair; the own-inbound echo observation; the (b) peer-termination seam; the nine-message garlic residual; any change to Plans 625/626/627 closures, evidence files or checkers; any capability or support-inventory claim.

## 6. Required production changes

- `crates/i2pr-daemon/src/trial_destination.rs`: add `discovery: Option<Arc<NetDbDiscoverySpine>>` to `TrialDestinationSpec` and the runner (clone the `Arc` on construction); import `NetDbDiscoverySpine` from `crate::netdb_participation`. Add `GatewayRouterInfoWait { sample: GatewayProbeSample, deadline_ms: u64, next_request_ms: u64, requests: u8 }` and constants `GATEWAY_ROUTERINFO_WAIT_MS: u64 = 12_000`, `GATEWAY_ROUTERINFO_RETRY_MS: u64 = 2_000`, `MAX_GATEWAY_ROUTERINFO_REQUESTS: u8 = 3`. Extract the existing record-present admission/dial branch of `start_gateway_probe` into a helper used both by immediate start and by wait resolution. In `start_gateway_probe`, after `begin_attempt` and the existing sample log, if `validated_record` is absent: with `discovery` present, call `request_resolution` for the gateway, log `gateway routerinfo lookup requested` (accepted) or `gateway routerinfo lookup refused` (bound=1) with `gateway_prefix`, `destination_prefix` and `attempt`; store a `GatewayRouterInfoWait` with a deadline 12 s ahead and return; with `discovery: None` keep the existing immediate `RouterInfoMissing` terminal. In `advance_gateway_probe`, process the wait state before starting the next probe: if `validated_record` now returns Some, log `gateway routerinfo resolved` with `gateway_prefix`, `destination_prefix`, `waited_ms`, clear the wait and run the extracted admission/dial helper; if still missing, on refusal retry at `next_request_ms` while `requests < 3`, logging each request/refusal with its attempt; on deadline expiry log `gateway routerinfo wait expired` with `gateway_prefix`, `destination_prefix`, `waited_ms`, `requests`, note `RouterInfoMissing` and clear the wait. In `finalize_gateway_probe_on_shutdown`, take any pending wait and terminal it `ProbeUnresolved` like the existing `gateway_probe` and reply waits. Do not change `GatewayBoundaryCounts`, the oracle, or existing reply-wait/echo/delivery semantics.
- `crates/i2pr-daemon/src/ssu2_owner_setup.rs`: pass `discovery: discovery.clone()` into the trial destination spec, leaving the existing `RouterExploratory::new` argument unchanged.
- `crates/i2pr-daemon/src/trial_destination.rs` tests: add `discovery: None` to `test_runner_with_bootstrap`; add a test spine helper over `RoutingTableDriver`/`RoutingTableConsumer`/`NetDbDiscoverySpine::new(table, LookupPolicy::default())` and a runner helper accepting the optional discovery handle; add the deterministic tests listed in §10.
- `crates/i2pr-daemon/src/gateway_boundary.rs`: unchanged. No other production file should change.

## 7. Work packages

1. **WP1 — discovery seam and pre-fix failure.** Add the discovery field/wiring and the test spine helper; write `gateway_probe_wait_without_record_requests_resolution_and_holds_attempt` asserting that a missing-record probe attempt with discovery present is held with its resolution queued; run it before the wait behavior lands and record the pre-fix failure (immediate `RouterInfoMissing`, `terminal_total=1`, no wait state).
2. **WP2 — bounded wait behavior.** Implement the request/refusal/retry logging, wait state, record-arrival admission/dial helper, deadline expiry terminal, shutdown finalize and lease-expiry preservation; add the remaining deterministic tests in §10; run the focused `trial_destination` tests.
3. **WP3 — verification.** Run the focused and workspace checks in §11, comment hygiene, frozen trial md5 check and build the `i2pr` binary; run the unchanged Plan 625 evidence checker; record any routine-floor items not run with their reason.
4. **WP4 — bounded public observation.** Write the outside-git `run-indexer-631` driver mirroring window 630 (fixed `recovered leaseset2 lease gateway ` extraction, same identity/trial/overlay/port checks) with a 480 s post-page probe wait covering the worst-case eight probes of 12 s wait plus 30 s link wait, and capture the new gateway-routerinfo log lines in its status; run one fresh window on unchanged identity/trial/overlay with TCP/UDP `17654` forwarded, one process and clean shutdown; record sanitized gateway lookup, probe terminal/oracle, page, echo and streaming facts without forcing a cause.
5. **WP5 — closure and commit.** Write `plans/closure/network-participation/628-status.md`, update this plan header, `plans/registry.md`, `plans/subsystems/network-participation-roadmap.md` and the public-trial README window note; run planning/comment/doc/sanitizer checks; commit.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** If discovery is absent, the probe keeps the existing immediate `RouterInfoMissing` terminal. If discovery is present but the requested queue stays full, the bounded retries end at the fixed wait deadline with `RouterInfoMissing` as before. If the record arrives but its NTCP2 address is unusable or the dial request is refused, the existing typed terminals apply. If the record arrives after the lease expired, the existing delivery-time check still ends the attempt `ProbeUnresolved` and counts the lease-expired probe reply. If the spine is not driven, the wait expires in 12 s with no hang. A failed resolution changes nothing in the store and no cause is inferred.

**Cancellation.** One process per window; driver SIGTERM and bounded drain as in window 630; clean shutdown, unchanged identity and free ports recorded. One window under this plan; any further window needs its own plan-of-record unless this plan explicitly records a retry allowance (none).

**Restart.** A new process starts on the same trial data directory; no state persists in the router beyond existing trial data and the validated bootstrap store; the driver refuses an existing run directory/log/status.

**Contention.** No concurrent public window; single listener on TCP/UDP `17654`; no second router; one trial-requested resolution outstanding at a time within the shared bounded requested queue.

## 9. Compatibility and migration

Additive internal `TrialDestinationSpec` field, internal wait state and sanitized log lines only; no wire, config, storage, dependency, crypto, service-posture or public API change. Existing gateway-boundary snapshot fields, counters, oracle precedence and terminal totals are unchanged; Plan 625's evidence checker and evidence file and Plans 626/627 closures remain valid and unchanged. The committed trial file and identity stay byte-identical. With `discovery: None` the existing behavior and existing tests are unchanged.

## 10. Required tests

- `cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1` including the new pre-fix-failing test and existing gateway-probe/echo tests.
- New deterministic tests in `trial_destination.rs`:
  1. `gateway_probe_wait_without_record_requests_resolution_and_holds_attempt` — with a real `NetDbDiscoverySpine` and a missing gateway record, the attempt is begun, no terminal is recorded, the wait state is held, the gateway is in `requested_resolutions()` and `requested_resolutions_queued == 1`.
  2. `gateway_probe_wait_resolves_and_dials_when_record_arrives` — insert the validated record into the bootstrap store while the wait is held (with an attached dial request sender); the next advance logs resolved, clears the wait and records `gateway_dial_requested=1`.
  3. `gateway_probe_wait_deadline_without_record_is_router_info_missing` — set the wait deadline to zero; advance; `gateway_router_info_missing=1`, `terminal_total()==probe_attempts==1`, wait cleared and oracle `NoNtcp2Link(RouterInfoMissing)`.
  4. `gateway_probe_without_discovery_keeps_immediate_missing_terminal` — `discovery: None` ends immediately with no wait state (existing missing-record test assertions plus explicit wait check).
  5. `gateway_probe_refused_resolution_retries_up_to_bound_then_expires` — fill the real spine's requested queue to `MAX_REQUESTED_RESOLUTIONS`; start the probe; assert the refusal is counted in the spine and the attempt stays open; advance the wait retry clock without wall-clock sleeps to reach the three-request cap; set the deadline to zero; assert `RouterInfoMissing` and the terminal invariant.
  6. `gateway_probe_wait_cancelled_at_shutdown_is_typed_terminal` — cancel/finalize while waiting; `gateway_probe_unresolved=1`, `terminal_total()==probe_attempts==1`, wait cleared.
  7. `gateway_probe_lease_expired_during_wait_is_typed_limit` — arrive a validated record during the wait with an already-expired sample lease and a live NTCP2 link; the attempt dials, accepts delivery and ends `ProbeUnresolved` with the existing lease-expired reply counter, matching the immediate-record test.
  8. `gateway_probe_undriven_discovery_wait_expires_bounded` — discovery present and not driven; set the wait deadline to zero; assert the bounded expiry terminal (covers the disabled/undriven fallback).
- `cargo test --locked -p i2pr-daemon --lib -- --test-threads=1` after the sibling fixture build and both fixture-variant steps in AGENTS.md.
- Workspace check/fmt/clippy/rustdoc/doc-tests and planning/comment/doc checkers in §11; unchanged Plan 625 evidence checker self-test and evidence file; sanitizer scan over added lines.
- The acceptance is the bounded public window on unchanged trial invariants; no local fixture substitutes for it.

## 11. Exact verification commands

```text
cargo fmt --all --check
cargo check --locked --workspace --all-targets
cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1
cargo build --locked -p i2pr-app-fixture -p i2pr-apphost -p i2pr-appd -p i2pr-appctl
cargo rustc --locked -p i2pr-app-fixture --bin i2pr-app-fixture -- -C target-feature=+crt-static
cp target/debug/i2pr-app-fixture target/debug/i2pr-app-fixture-secured
cargo build --locked -p i2pr-app-fixture --bin i2pr-app-fixture
cargo test --locked -p i2pr-daemon --lib -- --test-threads=1
cargo test --locked --workspace --all-targets -- --test-threads=1
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps
cargo test --locked --workspace --doc
cargo build --locked -p i2pr-daemon --bin i2pr
cargo deny check advisories bans sources
bash scripts/check-public-join-return-path-boundary-evidence.sh --self-test
bash scripts/check-public-join-return-path-boundary-evidence.sh docs/operations/public-trial/ntcp2-return-path-boundary-2026-12-24.txt
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
python3 scripts/check-comment-hygiene.py
python3 scripts/check-doc-paths.py
python3 scripts/check-tooling-inventory.py
python3 scripts/check-tooling-inventory.py --self-test
python3 -m unittest discover -s tests/planning -p 'test_*.py'
python3 scripts/check-license-metadata.py
git diff --check
```

Run the sibling fixture build and the static-fixture copy/rebuild before any focused daemon test that execs siblings; run the full daemon library target and workspace all-target tests with `--test-threads=1`. A sanitizer scan over added lines is required before commit.

## 12. Documentation

- `plans/implementation/network-participation/628-resolve-lease-gateway-routerinfos-before-gateway-probing.md` (this plan).
- `plans/closure/network-participation/628-status.md` on completion.
- `plans/registry.md` plan 628 row; `plans/subsystems/network-participation-roadmap.md` narrative block, §7 milestone row and §8 sequence; no rewrite of Plans 619-627 rows/records.
- `docs/operations/public-trial/README.md` sanitized window-631 note; no support-inventory, operator trial config or advertisement change.

## 13. Acceptance criteria

1. The trial destination receives the existing shared discovery handle from `Ssu2OwnerInputs.discovery`; for each sampled missing gateway one bounded targeted resolution is requested through the existing `request_resolution` path, with at most one trial request outstanding at a time, refusal retries capped at three total request calls and sanitized bounded log lines.
2. A missing-record probe attempt with discovery present is held in a bounded 12 s wait instead of an immediate `RouterInfoMissing`; record arrival proceeds through the existing `admit_ntcp2_dial_target`/dial path; wait deadline expiry terminals `RouterInfoMissing`; shutdown while waiting terminals `ProbeUnresolved`; `discovery: None` preserves the immediate terminal; lease expiry at delivery is unchanged; `GatewayBoundaryCounts` field set, oracle and terminal-total invariant are unchanged.
3. Deterministic tests including a pre-fix failure cover request/queue hold, record arrival and dial, wait expiry, queue refusal with retry cap, undriven/disabled discovery expiry, shutdown while waiting and lease expiry during wait; the sanitizer scan over added lines is clean; all §11 commands pass (or any not run are recorded with their reason).
4. One bounded public window `run-indexer-631` runs on unchanged identity/trial/overlay with TCP/UDP `17654` forwarded and clean shutdown; its sanitized gateway lookup, probe terminal/oracle, page, echo and streaming facts are recorded truthfully; identity unchanged and ports free; the closure names the next owner from the observed first missing fact without forcing a cause. No advertisement, dependency, crypto, config, wire or frozen pin change; prior closures/evidence are untouched.

## 14. Stop conditions

Stop if the changes require a wire/config/dependency/advertisement change, a second router, local zero-hop, synthetic LeaseSet, remote instrumentation or checker weakening; if any logged field carries an IP literal, URL, full hash, RouterInfo bytes, key, seed or payload; if the trial file/identity/overlay changes; if a window result is fabricated or a silent timeout is labelled a cause; or if prior closures/evidence, the gateway-boundary field set/oracle, the Plan 625 checker/evidence, or the shared spine's lookup policy/queue bounds are changed to force a pass.

## 15. Closure evidence required

`plans/closure/network-participation/628-status.md` with: the pre-fix failing test evidence and post-fix deterministic tests; changed production files and invariants; window 631 start/end, gate status, driver status, sanitized gateway lookup requested/refused/resolved/wait-expired counts per gateway and destination, gateway-probe terminal/dial/link/delivery/reply counters and oracle, page/streaming/echo/panic counters, identity/trial md5/ports/clean shutdown; records of tests not run and why; remaining limits and named next owner; registry/roadmap/README updates.

## 16. Handoff notes

Do not turn a local `RouterInfo` arrival into a reachability or remote-gateway claim; it only makes the existing probe dialable. Keep the shared spine limits, lookup policy and oracle untouched; request only the bounded sampled gateways, one at a time, and keep `discovery: None` behavior intact. Keep the trial untouched, run one fresh window, and if a gateway still ends missing or without a reply, record the first missing fact and the next owner without forcing a cause. The lease-expiry check stays at delivery; shutdown while waiting must remain a typed terminal.
