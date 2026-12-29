# Plan 627 — observe LeaseSet2 lease gateways and attribute trial replies

**Status:** closed — `passed-observe-lease-gateways-and-trial-reply-attribution`. Closure: `plans/closure/network-participation/627-status.md`. The observability work landed with deterministic before/after tests and one bounded public window `run-indexer-630`: three LeaseSet2 gateway summaries and nine per-lease rows recorded the own lease gateway `de8e5689` locally present while all eight remote lease gateways (`42795e81`, `56d13a8d`, `aa6bff28`, `ee851d91`, `00d0affd`, `68a8024e`, `eea26dd4`, `0bb9f2f1`) were `router_info_present=false`, and all eight gateway probes ended `gateway_router_info_missing`; 57/57 admitted trial sends and eight probe samples carried logged destination prefixes; the `notbob` page was retrieved over `ntcp2` (`http_status=200`, `body_bytes=173744`, `entries=322`); `i2p-projekt` reached its deadline with `syn_ack_seen=false` and zero inbound arrivals; the own-inbound echo ended `echo_reply_deadline_elapsed=1`; and the return-path oracle records `no_ntcp2_link_router_info_missing` with `oracle_positive=false`. Clean shutdown with `integration_store_count=317`, identity mtime unchanged, trial md5 unchanged and ports free. Test-only floor alignment: the dependency-posture name allowlist and the Cargo manifest/lock digest guards (with their predecessor digest pins) were aligned to the reviewed, already-locked ADR 0054 dependencies; no dependency, manifest or lock change.
**Predecessor:** Plan 626 (closed passed at `passed-fix-inbound-ecies-ratchet-key-trim-panic`; closure `plans/closure/network-participation/626-status.md` and window 629 facts are authoritative and are not rewritten). This plan is the new plan-of-record for the next bounded public observation window `run-indexer-630`.
**Authority kept:** Plans 626, 625, 624, 623, 622, 621, 620, 619, 616, 597, 589, ADR 0049, ADR 0050, ADR 0052, ADR 0054. Plan 625's closure, evidence file and checker remain valid and unchanged.
**Subsystem:** network-participation. **Classification:** infrastructure (observability) plus one bounded public-network measurement; includes one corrective observability change to the probe reply-wait path.
**Registered:** 2026-12-25.
**Depends on:** Plan 626's closed passed closure and window 629 facts; Plan 625's closed passed return-path boundary; Plan 624's closed passed gateway-boundary probe; the unchanged trial invariants and frozen reference pins (Java I2P 2.13.0, i2pd 2.61.0).
**Posture:** Public I2P. One process at a time on the trial data directory and unchanged committed trial file and identity `2ec1012d`; TCP/UDP `17654` remains forwarded to this host; `docs/operations/public-trial/i2pr.toml` stays byte-identical (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); uncommitted overlay and outside-git seed only; no local-only evidence, no second router, no hosted indexer, no local fixture, no clearnet fetch, no advertisement.

## 1. Objective

Add the minimal privacy-safe observation and one reply-wait corrective needed to read the window 629 gaps, then run one fresh bounded public observation window:

1. **Per-LeaseSet2 lease-gateway observation at ingest.** For every recovered `LeaseSet2`, log an aggregate summary and one line per lease with the destination prefix, lease index, gateway prefix, local RouterInfo presence, lease expiry and remaining seconds. `router_info_present` means only that the local bootstrap validated RouterInfo store (`PeerReconcile::validated_record`) holds a record for that gateway; it is not a remote reachability claim.
2. **Destination-prefix attribution.** Add the destination prefix to the admitted trial-send line and to a bounded gateway-probe sample line at attempt start, so each gateway prefix maps to its destination from a logged field instead of timestamp inference.
3. **Probe reply-wait SYN-ACK observation.** Count a dispatched `RouterInboundDispatchReport::synack_observed` as a new same-destination post-acceptance SYN-ACK for the reply wait, without double-counting a page-task stage observation of the same SYN-ACK and without changing existing snapshot field names or the stage-only counters.
4. **One bounded public window `run-indexer-630`** on the unchanged identity, trial file and overlay, with TCP/UDP `17654` forwarded and clean shutdown; record the observed lease-gateway facts, per-destination send/probe attribution and reply-wait counters truthfully. Do not force a cause.

Explicitly out of scope: wiring RouterInfo acquisition/validation for lease gateways, instrumenting any remote router, claiming the `i2p-projekt` SYN timeout is diagnosed, the (b) peer-termination seam, and the nine-message garlic residual cause.

## 2. Why ready

- **Window 629 sends span 8 distinct lease gateways.** The admitted trial-send lines carry `gateway_prefix` but no destination prefix. In send order the first group (`06:19:56.678986Z` to `06:20:36.905731Z`) used `f82a6361`, `5a1e4c1b`, `0c26156c`, `e874c298`, `0bad1ad2` during the `i2p-projekt` (`a0ce38ce`) page fetch, and the second group (`06:22:56.967455Z` to `06:23:12.101830Z`) used `b442bf77`, `45fe535b`, `29e18529` during the `notbob` (`6e27989e`) fetch, which received its SYN-ACK at `06:23:13.289289Z` and retrieved the page at `06:23:21.341951Z`. That mapping is inferable from timestamps and send order, not from a logged field.
- **The probe rows are also unattributed.** The 8 probe prefixes are the same 8 gateway prefixes: six ended `gateway_router_info_missing`; `5a1e4c1b` reached dial, authenticated link and accepted delivery with its reply deadline at `06:23:02.045536Z` (180 s after its `06:20:01.753704Z` sample, overlapping the `i2p-projekt` fetch deadline `06:22:56.236881Z`); `29e18529` ended `gateway_dial_deadline_elapsed` at `06:23:42.173727Z` (30 s after its `06:23:12.101830Z` sample). No probe prefix row names a destination.
- **Lease contents were only counted, not described.** `log_recovered_lease_set2_keys` logs `lease_count` (6 for `a0ce38ce`, 5 for `6e27989e`) and encryption-key types, but not each lease's gateway prefix, end date/remaining seconds or local RouterInfo presence.
- **Probe reply waits can miss dispatched SYN-ACKs.** Window 629's return-path snapshot records `synack_observed=1`, `synack_accepted=1` from dispatch reports, while `reply_wait_synack_new` checks only `destination.stages.syn_ack_seen`, which is incremented only by the page task's stage polling (`TrialProbeDelivery::note_trial_stage` via `destination_streaming`). A SYN-ACK observed by a dispatch report after the page task stops polling would not satisfy a reply wait. A deterministic test written before the production change fails on this path.
- **No wire, configuration, dependency, crypto or protocol change is needed.** The trial path, probe, counters, driver and frozen trial invariants exist and are unchanged; the new lines and fields are additive and sanitized.

## 3. Current implementation evidence

- `crates/i2pr-daemon/src/trial_destination.rs`: `drain_streaming_sends` logs `gateway_prefix`, `tunnel_id`, `send_kind`, `sequence` and `transport` but not the destination prefix; `capture_gateway_probe_sample` already carries `destination`; `start_gateway_probe` resolves `sample.gateway` through `peer_reconcile.validated_record` and logs only per-prefix terminal counters; `log_recovered_lease_set2_keys` logs key types and lease count only.
- `crates/i2pr-daemon/src/return_path_boundary.rs`: `note_garlic_dispatch_report` records the report into the global garlic counters and increments the destination's `inbound_arrivals`, but `reply_wait_synack_new` reads only `destination.stages.syn_ack_seen`; `ReplyWaitBaseline` carries `destination_synack_seen`, `global_synack_seen`, `destination_inbound_arrivals` and `destination_rejected`.
- `crates/i2pr-daemon/src/peer_reconcile.rs`: `validated_record` reads the bootstrap store under its lock and returns one validated record; the destination coordinator store is fed from that store by the reconcile pass.
- Window 629 driver status and return-path/gateway snapshots are recorded in `plans/closure/network-participation/626-status.md`; they are not rewritten by this plan.

## 4. Invariants

- The committed trial file stays byte-identical (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); identity `2ec1012d`, the outside-git seed and the byte-identical overlay policy stay unchanged; one process at a time on TCP/UDP `17654`.
- No advertisement: `router.version=0.9.62`, zero advertised `specs/support.toml` entries, `caps=f` refusal, SAM/I2CP/console/service-tunnels/transit/floodfill off.
- Sanitized evidence only: counts, booleans, field names, 8-character lowercase prefixes, timestamps and md5; no IP literals, URLs, full 64-hex hashes, RouterInfo bytes, keys, seeds or payloads. Log output is bounded: at most `MAX_LEASES` (16) per-lease lines per recovered LeaseSet2 and at most one probe sample line per gateway prefix.
- `router_info_present` is a local bootstrap validated RouterInfo store observation only; `lease_expired`/`remaining_seconds` are relative to the local wall clock. Neither is a claim about a remote router, remote clock, reachability or selection outcome.
- The reply-wait corrective must not double-count a page-task stage observation of the same SYN-ACK, must ignore pre-delivery and other-destination SYN-ACKs, must leave existing snapshot field names and stage-only counter values unchanged in the existing paths, and must not alter oracle precedence. No existing checker or prior closure/evidence is weakened or rewritten.
- No wire format, configuration key, dependency, crypto primitive, storage format, listener or advertisement change; no local zero-hop path, synthetic LeaseSet, second router, hosted indexer or clearnet fetch.
- Rust comments and checker headers never carry plan tokens, work-package tokens, `plans/` paths or plan-section references.

## 5. Scope

**In scope:** per-LeaseSet2 lease-gateway summary and per-lease sanitized lines at ingest; destination-prefix fields on admitted trial sends and gateway-probe sample attempts; report-driven same-destination SYN-ACK accounting for probe reply waits; deterministic unit tests including a pre-fix failure for the reply-wait gap; one bounded public window `run-indexer-630`; closure, registry/roadmap/README updates.

**Out of scope:** RouterInfo acquisition/validation wiring (a named successor if the lease observations justify it), remote gateway or OBEP instrumentation, `i2p-projekt` SYN-timeout diagnosis or repair, the (b) peer-termination seam, the nine-message garlic residual, any change to Plans 625/626 closures, evidence files or checkers, and any capability or support-inventory claim.

## 6. Required production changes

- `crates/i2pr-daemon/src/return_path_boundary.rs`: add an internal per-destination `reported_synack_observed` counter incremented from `RouterInboundDispatchReport::synack_observed` in `note_garlic_dispatch_report`; carry its baseline in `ReplyWaitBaseline`; make `reply_wait_synack_new` true when a new stage SYN-ACK or a new report-observed SYN-ACK exists for the same destination; in `finish_probe_reply_wait` count the maximum of stage and report deltas for the same-destination SYN-ACK figure while keeping other-destination subtraction based on the stage delta. Add deterministic tests: report-only post-delivery SYN-ACK proves, pre-delivery report SYN-ACK is ignored, other-destination report SYN-ACK is ignored, and a stage + report pair for one SYN-ACK counts once.
- `crates/i2pr-daemon/src/trial_destination.rs`: add a pure `observe_lease_gateways` helper over `Lease2` records (bounded by `MAX_LEASES`) returning aggregate and per-lease facts, and a method that logs `recovered leaseset2 lease gateways` (destination prefix, `lease_count`, `expired_lease_count`, `unexpired_lease_count`, `router_info_present_count`, `minimum_remaining_seconds`) plus `recovered leaseset2 lease gateway` lines (destination prefix, `lease_index`, `gateway_prefix`, `router_info_present`, `lease_expired`, `remaining_seconds`) at recovered LeaseSet2 ingest; add `destination_prefix` to the admitted trial-send line and a `gateway boundary probe sample` line with `gateway_prefix` and `destination_prefix` at probe attempt start. Add deterministic unit tests for the helper's expiry boundary, remaining seconds, prefix extraction, RouterInfo presence and counts.
- No other production source change.

## 7. Work packages

1. **WP1 — reply-wait corrective.** Add the deterministic report-driven SYN-ACK tests first and record the pre-fix failure of the new test; add the internal counter, baseline field and max-based accounting; run the focused return-path tests.
2. **WP2 — lease-gateway observation.** Add the pure helper, sanitized summary/per-lease logging and unit tests; restore the existing key-type line unchanged.
3. **WP3 — attribution fields.** Add destination prefixes to the admitted send and probe sample lines; keep the bounded sample dedup and existing fields unchanged.
4. **WP4 — verification.** Run the focused and workspace checks in §11, comment hygiene, frozen trial md5 check and build the `i2pr` binary; run the unchanged Plan 625 evidence checker and record any routine-floor items not run with their reason.
5. **WP5 — bounded public observation.** Run one fresh window `run-indexer-630` on unchanged identity/trial/overlay with TCP/UDP `17654` forwarded, one process, clean shutdown; capture sanitized leases, attribution, reply-wait and page facts; do not force a cause.
6. **WP6 — closure and commit.** Write `plans/closure/network-participation/627-status.md`, update this plan header, `plans/registry.md`, `plans/subsystems/network-participation-roadmap.md` and the public-trial README; run planning/comment/doc/sanitizer checks; commit.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** If a recovered LeaseSet2 has no attribution key, the summary/log use `unattributed` and no cause is inferred. If the reply-wait corrective cannot distinguish a stage observation from a report observation, the max rule is used and recorded; a reply wait that sees no new same-destination SYN-ACK ends `unproven_deadline` as before. A panicking task must not be required for shutdown.

**Cancellation.** One process per window; driver SIGTERM and bounded drain as in window 629; clean shutdown, unchanged identity and free ports recorded. One window under this plan; any further window needs its own plan-of-record unless this plan explicitly records a retry allowance.

**Restart.** A new process starts on the same trial data directory; no state persists in the router beyond existing trial data; the driver refuses an existing run directory/log/status.

**Contention.** No concurrent public window; single listener on TCP/UDP `17654`; no second router.

## 9. Compatibility and migration

Additive log fields/lines and one internal counter/baseline field only; no wire, config, storage, dependency, crypto, service-posture or public API change. Existing snapshot field names and values in existing paths remain unchanged; Plan 625's evidence checker and Plan 626's closure remain valid. The committed trial file and identity stay byte-identical.

## 10. Required tests

- `cargo test --locked -p i2pr-daemon --lib return_path_boundary -- --test-threads=1` including the new pre-fix-failing reply-wait report test and existing probe-reply/pre-delivery/other-destination tests.
- `cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1` including the new lease-gateway observation tests and existing gateway-probe/echo tests.
- `cargo test --locked -p i2pr-daemon --lib -- --test-threads=1` after the sibling fixture build and both fixture-variant steps in AGENTS.
- Workspace check/fmt/clippy/rustdoc/doc-tests and planning/comment/doc checkers in §11; unchanged Plan 625 evidence checker self-test and evidence file.
- The acceptance is the bounded public window on unchanged trial invariants; no local fixture substitutes for it.

## 11. Exact verification commands

```text
cargo fmt --all --check
cargo check --locked --workspace --all-targets
cargo test --locked -p i2pr-daemon --lib return_path_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1
cargo build --locked -p i2pr-app-fixture -p i2pr-apphost -p i2pr-appd -p i2pr-appctl
cargo rustc --locked -p i2pr-app-fixture --bin i2pr-app-fixture -- -C target-feature=+crt-static
cp target/debug/i2pr-app-fixture target/debug/i2pr-app-fixture-secured
cargo build --locked -p i2pr-app-fixture --bin i2pr-app-fixture
cargo test --locked -p i2pr-daemon --lib -- --test-threads=1
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps
cargo test --locked --workspace --doc
cargo build --locked -p i2pr-daemon --bin i2pr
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

Run the sibling fixture build and the static-fixture copy/rebuild before any focused daemon test that execs siblings; run the full daemon library target with `--test-threads=1`. A sanitizer scan over added lines is required before commit.

## 12. Documentation

- `plans/implementation/network-participation/627-observe-lease-gateways-and-trial-reply-attribution.md` (this plan).
- `plans/closure/network-participation/627-status.md` on completion.
- `plans/registry.md` plan 627 row; `plans/subsystems/network-participation-roadmap.md` narrative block, §7 milestone row and §8 sequence; no rewrite of Plans 619-626 rows/records.
- `docs/operations/public-trial/README.md` sanitized window-630 note; no support-inventory, operator trial config or advertisement change.

## 13. Acceptance criteria

1. The lease-gateway helper and logging produce sanitized aggregate and per-lease facts (destination prefix, per-lease gateway prefix, local RouterInfo presence, expiry, remaining seconds) with deterministic unit tests; no key or payload bytes are logged.
2. The admitted trial-send and probe sample lines carry destination prefixes; probe sample lines are bounded and deduplicated.
3. The reply-wait corrective counts a dispatched SYN-ACK report as a new same-destination post-acceptance SYN-ACK, ignores pre-delivery and other-destination reports, counts a stage + report pair once, leaves existing snapshots/fields unchanged, and its deterministic test failed before the fix.
4. Workspace check, focused daemon tests, full daemon library tests, clippy, rustdoc/doc-tests, planning/comment/doc checks and the unchanged Plan 625 checker pass; frozen trial md5 and identity check unchanged.
5. One bounded public window `run-indexer-630` runs on unchanged identity/trial/overlay with TCP/UDP `17654` forwarded and clean shutdown; its lease, attribution, reply-wait, page-fetch and typed-counter facts are recorded truthfully; identity unchanged and ports free; the closure names the next owner from the observed first missing fact without forcing a cause. No advertisement, dependency, crypto, config, wire or frozen pin change.

## 14. Stop conditions

Stop if the changes require a wire/config/dependency/advertisement change, a second router, local zero-hop, synthetic LeaseSet, remote instrumentation or checker weakening; if any logged field carries an IP literal, URL, full hash, RouterInfo bytes, key, seed or payload; if the trial file/identity/overlay changes; if a window result is fabricated or a silent timeout is labelled a cause; or if prior closures/evidence are rewritten.

## 15. Closure evidence required

`plans/closure/network-participation/627-status.md` with: the pre-fix failing test evidence and post-fix deterministic tests; changed production files and invariants; window 630 start/end, gate status, lease-gateway summary/per-lease facts, send/probe attribution, reply-wait/page/streaming/typed counters, panic count, identity/trial md5/ports/clean shutdown; records of tests not run and why; remaining limits and named next owner; registry/roadmap/README updates.

## 16. Handoff notes

Do not turn `router_info_present=false` into a reachability or remote-gateway claim; it is only local store presence. Do not treat the timestamp-inferred window 629 gateway attribution as logged fact; window 630 must use the new destination prefix fields. Keep the trial untouched, run one fresh window, and if `i2p-projekt` still times out or a gateway probe still ends missing/without a reply, record the first missing fact and the next owner without forcing a cause. The lease facts decide whether RouterInfo acquisition/validation deserves the next plan.
