# Plan 629 — probe gateway-boundary samples from SYN sends only

**Status:** closed — `passed-probe-gateway-boundary-from-syn-samples`. Closure: `plans/closure/network-participation/629-status.md`. The SYN-only capture, `send_kind` evidence and four deterministic tests (including a pre-fix failure) landed; window `run-indexer-632` recorded five `send_kind=Syn` samples while 30 non-SYN sends produced none, three RouterInfo lookups resolved (3 requested, 0 refused, 0 wait-expired), five NTCP2 links with accepted gateway-boundary delivery, five unproven 180-second probe reply waits (`probe_reply_proven=0`, four other-destination and one pre-delivery SYN-ACKs ignored), gateway oracle `no_inbound_syn_ack`, return-path oracle `inbound-rejected-ecies_authentication` with `oracle_positive=false` and 90 `ecies_authentication` rejections, the `notbob` page retrieved over `ntcp2`, `i2p-projekt` at its deadline with `syn_ack_seen=false` and zero inbound arrivals, an own-inbound echo reply-deadline elapsed, and clean shutdown with `integration_store_count=551`, identity mtime unchanged, trial md5 unchanged and ports free. Overall public router capability remains open.**Predecessor:** Plan 628 (closed passed at `passed-resolve-lease-gateway-routerinfos`; closure `plans/closure/network-participation/628-status.md` and window 631 facts are authoritative and are not rewritten). This plan is a forward corrective for the gateway-probe sample payload kind discovered from window 631.
**Authority kept:** Plans 628, 627, 626, 625, 624, 623, 622, 621, 620, 619, 616, 597, 589, ADR 0049, ADR 0050, ADR 0052, ADR 0054. Plan 625's closure, evidence file and checker remain valid and unchanged; Plans 626, 627 and 628 closures remain valid and unchanged.
**Subsystem:** network-participation. **Classification:** capability (typed gateway-probe sample selection and evidence) plus one bounded public-network measurement.
**Registered:** 2026-12-27.
**Depends on:** Plan 628's closed passed closure and window 631 facts; Plan 627's destination-prefix attribution and lease-gateway observation; Plan 625's per-probe reply attribution and 180 s reply wait; Plan 624's gateway-boundary probe; the unchanged trial invariants and frozen reference pins (Java I2P 2.13.0, i2pd 2.61.0).
**Posture:** Public I2P. One process at a time on the trial data directory and unchanged committed trial file and identity `2ec1012d`; TCP/UDP `17654` remains forwarded to this host; `docs/operations/public-trial/i2pr.toml` stays byte-identical (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); uncommitted overlay and outside-git seed only; no local-only evidence, no second router, no hosted indexer, no local fixture, no cleartext fetch, no advertisement.

## 1. Objective

Make the gateway-boundary probe sample only admitted trial Streaming sends whose payload kind is `OutboundPacketKind::Syn`, log the sample's send kind, and run one fresh bounded public observation window:

1. **Capture SYN samples only.** Pass the admitted request's `OutboundPacketKind` into `capture_gateway_probe_sample` and return before any per-gateway or bound bookkeeping unless the kind is `OutboundPacketKind::Syn`. A Data, Ack, SynAck, Close, Reset or Datagram send must neither produce a sample nor consume the gateway's pending slot or the bounded sample capacity.
2. **Record the sample kind.** Add `send_kind: OutboundPacketKind` to `GatewayProbeSample` and log it on the existing `gateway boundary probe sample` line as `send_kind=Syn` beside the gateway and destination prefixes.
3. **Preserve the gateway-boundary contract.** Keep `GatewayBoundaryCounts`'s 27-field set, the typed terminal counters, the oracle precedence and the terminal-total invariant unchanged. Keep `MAX_GATEWAY_PROBE_SAMPLES = 8`, `MAX_GATEWAY_PROBE_PREFIXES = 8`, first-per-gateway dedup, the bounded RouterInfo wait, the reply waits and the own-inbound echo unchanged. Change no other production file.
4. **One bounded public window `run-indexer-632`** on the unchanged identity, trial file and overlay, with TCP/UDP `17654` forwarded and clean shutdown. The driver derives pending probe prefixes from `gateway boundary probe sample` lines, not from admitted trial sends, re-checks after a short settle before stopping, and uses a 720 s post-page deadline. Record whether SYN-payload probes link, deliver and receive a same-destination reply; never force a cause.

Explicitly out of scope: changing the probe's `TunnelGateway` envelope or payload bytes, remote gateway instrumentation, `i2p-projekt` SYN-timeout diagnosis or repair, the own-inbound echo observation, the (b) peer-termination seam, the nine-message garlic residual, changes to `NetDbDiscoverySpine`, the lookup policy, `MAX_REQUESTED_RESOLUTIONS` or `drive_live_discovery`, wire/config/dependency/crypto changes, advertisement, and any rewrite of Plans 625–628 closures, evidence files or checkers.

## 2. Why ready

- **Window 631 verified the payload-kind confound.** Joining `run-indexer-631/gateway-probe-samples.txt` against the first `trial streaming send admitted` line per `gateway_prefix` in `window.clean.log` gives: `7e193d67` Syn, `25be7167` Syn, `a50b9427` Syn, `b95aca60` Data, `785bd762` Ack, `108e0092` Ack. All admitted kinds by gateway in that window were `7e193d67` 3 Syn, `25be7167` 6 Syn, `a50b9427` 1 Syn and 1 Ack, `b95aca60` 1 Data and 3 Ack, `785bd762` 2 Ack, `108e0092` 2 Ack.
- **Only a SYN payload can match the reply wait.** The probe reply wait proves only on a new same-destination post-acceptance SYN-ACK (`return_path.reply_wait_synack_new`), while the probe sends the sampled send's composed `garlic_i2np_bytes`. A Data or Ack payload has no protocol reason to elicit a SYN-ACK. In window 631 the five accepted-delivery probes were `7e193d67`, `25be7167`, `b95aca60`, `785bd762` and `108e0092`; three carried Data/Ack, and the two SYN deliveries went to `i2p-projekt` (`a0ce38ce`), which never SYN-ACKed in the window; the only SYN sample to the responsive `notbob` (`6e27989e`) was `a50b9427`, which reached its 30 s dial deadline. Window 631's unproven probe outcome is therefore confounded by sample payload kind and does not prove a remote return-path defect. The `a50b9427` dial deadline and the pre-delivery and other-destination SYN-ACK counts remain separate observations.
- **The seam is small and local.** `drain_streaming_sends` calls `self.capture_gateway_probe_sample(&plan)` immediately after `deliver_dispatch_with_ticket_checked` succeeds, with the `OutboundPacketKind` request still in scope; `OutboundPacketKind` is `Clone, Copy, Debug, Eq, PartialEq`; `GatewayProbeSample` is constructed in one production site and one test helper.
- **The downside is explicit.** Gateways that carry only Data/Ack trial sends are not sampled or probed in the window and remain unprobed; no cause is inferred for them. A SYN-only sample is the only payload kind whose probe can be matched to the existing same-destination SYN-ACK reply-wait oracle.
- **No wire, configuration, dependency, crypto or protocol change is needed.** The trial path, gateway-boundary counters, oracle, driver pattern and frozen trial invariants exist and are unchanged.

## 3. Current implementation evidence

- `crates/i2pr-daemon/src/trial_destination.rs`: imports `TransportSendRequest` from `i2pr_client::streaming::transport`; `GatewayProbeSample` holds `gateway`, `destination`, `tunnel_id`, `lease_expiration_seconds` and `garlic`; `capture_gateway_probe_sample` checks `prefix_attempted`, the `MAX_GATEWAY_PROBE_SAMPLES` bound and duplicate pending gateways, then pushes a sample with no send-kind filter; `drain_streaming_sends` has `request.kind` in scope when it calls capture; `start_gateway_probe` logs `gateway boundary probe sample` with `gateway_prefix` and `destination_prefix`; `enqueue_gateway_probe_samples` bounds the queue at `MAX_GATEWAY_PROBE_SAMPLES` and dedups by gateway; the test helper `gateway_sample` constructs the struct directly.
- `crates/i2pr-client/src/streaming/transport.rs`: `OutboundPacketKind` has variants `Syn`, `SynAck`, `Data`, `Ack`, `Close`, `Reset`, `Datagram` and derives `Clone, Copy, Debug, Eq, PartialEq`; `TransportSendRequest.kind` carries it.
- `crates/i2pr-daemon/src/gateway_boundary.rs`: `FIELD_COUNT = 27`; `MAX_GATEWAY_PROBE_PREFIXES = 8`; `MAX_GATEWAY_PROBE_SAMPLES = 8`; `gateway boundary prefix` is logged only by `note_gateway_probe_terminal`; the oracle maps no link with `gateway_router_info_missing > 0` to `NoNtcp2Link(RouterInfoMissing)`; the tests pin `terminal_total() == probe_attempts`.
- Window 631 facts are recorded in `plans/closure/network-participation/628-status.md` and `docs/operations/public-trial/README.md` and are not rewritten.

## 4. Invariants

- The committed trial file stays byte-identical (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); identity `2ec1012d`, the outside-git seed and the byte-identical overlay policy stay unchanged; one process at a time on TCP/UDP `17654`.
- No advertisement: `router.version=0.9.62`, zero advertised `specs/support.toml` entries, `caps=f` refusal, SAM/I2CP/console/service-tunnels/transit/floodfill off.
- Sanitized evidence only: counts, booleans, field names, 8-character lowercase prefixes, timestamps and md5; no IP literals, URLs, full 64-hex hashes, RouterInfo bytes, keys, seeds or payloads. The sample line adds only the typed `send_kind=Syn` field.
- `GatewayBoundaryCounts` field set (27), typed terminal counters, oracle precedence and terminal-total invariant are unchanged; every begun attempt ends in exactly one existing terminal counter.
- Only an admitted `OutboundPacketKind::Syn` trial send may produce a gateway-probe sample. Non-SYN sends return before `prefix_attempted`, the `pending_gateway_samples` bound, the duplicate check and the push, so they cannot consume a gateway slot or a bounded sample slot. The first SYN admitted per gateway is the sample; later SYNs for the same gateway are ignored as before. `MAX_GATEWAY_PROBE_SAMPLES` and `MAX_GATEWAY_PROBE_PREFIXES` stay 8.
- The RouterInfo wait, lease-expiry-at-delivery check, reply waits, echo control, `GatewayProbeSample.garlic`, `tunnel_id` and lease expiration capture are unchanged; only the sampled send kind is constrained.
- No wire format, configuration key, dependency, crypto primitive, storage format, listener, public API or advertisement change; no local zero-hop path, synthetic LeaseSet, second router, hosted indexer or cleartext fetch. Checkers are never weakened and prior closures/evidence are not rewritten.
- Rust comments and checker headers never carry plan tokens, work-package tokens, `plans/` paths or plan-section references.

## 5. Scope

**In scope:** SYN-only filtering in `capture_gateway_probe_sample`; the `send_kind` field on `GatewayProbeSample` and its log field; test-helper and deterministic test updates including a pre-fix failure; one bounded public window `run-indexer-632` with an updated outside-git driver; closure, registry/roadmap/README updates.

**Out of scope:** changes to `GatewayBoundaryCounts`/oracle/return-path counters or bounds; changing how the probe builds or sends its envelope; changes to `OutboundPacketKind`, transport, routing, discovery spine, lookup policy or `drive_live_discovery`; remote gateway instrumentation; `i2p-projekt` SYN-timeout diagnosis or repair; the own-inbound echo observation; the (b) peer-termination seam; the nine-message garlic residual; any change to Plans 625–628 closures, evidence files or checkers; any capability or support-inventory claim.

## 6. Required production changes

- `crates/i2pr-daemon/src/trial_destination.rs`: import `OutboundPacketKind` alongside `TransportSendRequest` from `i2pr_client::streaming::transport`. Add `send_kind: OutboundPacketKind` to `GatewayProbeSample`. Change `capture_gateway_probe_sample` to take the admitted send kind (for example `fn capture_gateway_probe_sample(&mut self, plan: &OutboundDeliveryPlan, send_kind: OutboundPacketKind)`), returning immediately when `send_kind != OutboundPacketKind::Syn` and before the `prefix_attempted`, capacity and duplicate checks; pass `request.kind` at the call site. Store `send_kind` in the pushed sample. Add `send_kind = ?sample.send_kind` to the `gateway boundary probe sample` tracing fields in `start_gateway_probe`. Set `send_kind: OutboundPacketKind::Syn` in the test helper `gateway_sample`.
- `crates/i2pr-daemon/src/trial_destination.rs` tests: add a minimal `OutboundDeliveryPlan` test builder (using the exported `i2pr_client::SelectedLease` and `i2pr_client::EncryptedOutbound` types and the existing `sample_gateway_garlic` helper) and the deterministic tests listed in §10.
- `crates/i2pr-daemon/src/gateway_boundary.rs`: unchanged. `crates/i2pr-client`: unchanged. No other production file should change.

## 7. Work packages

1. **WP1 — kind seam and pre-fix failure.** Add the `send_kind` field, the capture parameter and the call-site argument without the SYN filter; update the test helper; add the plan builder and the test `gateway_probe_capture_ignores_non_syn_sends_and_keeps_gateway_slot`; run it before the filter lands and record the pre-fix failure (a Data send is captured pre-fix).
2. **WP2 — SYN-only filter and evidence.** Add the early `OutboundPacketKind::Syn` check and the `send_kind` log field; add the remaining deterministic tests in §10; run the focused `trial_destination` tests.
3. **WP3 — verification.** Run the focused and workspace checks in §11, comment hygiene, frozen trial md5 check and build the `i2pr` binary; run the unchanged Plan 625 evidence checker; record any routine-floor items not run with their reason.
4. **WP4 — bounded public observation.** Write the outside-git `run-indexer-632` driver from the window-631 driver with: the new run directory; `sampled_prefixes()` derived from `gateway boundary probe sample` lines instead of admitted trial sends; unchanged `terminal_prefixes()` from `gateway boundary prefix`; a settle re-check when pending becomes empty (wait a short bounded interval and confirm no new sample line appeared and still no pending prefix) so a queued sample cannot be missed; a 720 s post-page deadline covering the worst-case eight serial probe waits (8 × (12 s RouterInfo wait + 30 s link wait) plus the final 180 s reply wait ≈ 516 s) plus margin; and status fields for sample lines and terminal prefixes. Run one fresh window on unchanged identity/trial/overlay with TCP/UDP `17654` forwarded, one process and clean shutdown; record sanitized sample, gateway lookup, probe terminal/oracle, reply-wait, page, echo and streaming facts without forcing a cause.
5. **WP5 — closure and commit.** Write `plans/closure/network-participation/629-status.md`, update this plan header, `plans/registry.md`, `plans/subsystems/network-participation-roadmap.md` and the public-trial README window note; run planning/comment/doc/sanitizer checks; commit.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** If no SYN trial send is admitted in the window, no probe sample is enqueued and the driver ends at its bounded post-page deadline with no probe attempts; no cause is inferred. If only Data/Ack sends reach a gateway, that gateway is not sampled and remains unprobed. If a SYN sample is enqueued, the Plan 628 RouterInfo wait, dial, link, delivery and reply-wait outcomes are unchanged. A failed resolution, refused dial, unusable address, expired lease or unproven reply changes nothing else and names no remote cause.

**Cancellation.** One process per window; driver SIGTERM and bounded drain as in window 631; clean shutdown, unchanged identity and free ports recorded. One window under this plan; any further window needs its own plan-of-record unless this plan explicitly records a retry allowance (none).

**Restart.** A new process starts on the same trial data directory; no state persists in the router beyond existing trial data and the validated bootstrap store; the driver refuses an existing run directory/log/status.

**Contention.** No concurrent public window; single listener on TCP/UDP `17654`; no second router; one probe attempt and one trial-requested resolution outstanding at a time.

## 9. Compatibility and migration

Additive internal field, internal capture parameter and one additive log field only; no wire, config, storage, dependency, crypto, service-posture or public API change. Existing gateway-boundary snapshot fields, counters, oracle precedence and terminal totals are unchanged; Plan 625's evidence checker and evidence file and Plans 626/627/628 closures remain valid and unchanged. The committed trial file and identity stay byte-identical. Existing tests that construct `GatewayProbeSample` directly use the updated helper with the SYN kind and otherwise behave unchanged.

## 10. Required tests

- `cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1` including the new pre-fix-failing test and existing gateway-probe/echo tests.
- New deterministic tests in `trial_destination.rs`:
  1. `gateway_probe_capture_ignores_non_syn_sends_and_keeps_gateway_slot` — a Data send for a gateway produces no pending sample and does not set `prefix_attempted`; a later Syn send for the same gateway is captured with `send_kind == OutboundPacketKind::Syn`. Pre-fix, the Data send is captured (the failure record required by WP1).
  2. `gateway_probe_capture_keeps_first_syn_per_gateway` — two Syn sends for the same gateway produce one pending sample; a Syn for a second gateway produces a second sample; each captured sample records `send_kind == OutboundPacketKind::Syn`.
  3. `gateway_probe_capture_ignores_every_non_syn_kind` — Ack, SynAck, Close, Reset and Datagram sends are ignored, with the gateway slot still available for a Syn afterwards.
  4. `gateway_probe_capture_bounds_syn_samples_at_max` — `MAX_GATEWAY_PROBE_SAMPLES + 1` distinct gateways with Syn sends leave exactly `MAX_GATEWAY_PROBE_SAMPLES` pending samples; non-SYN sends interleaved before the cap do not consume capacity.
  5. Existing `enqueue_gateway_probe_samples` dedup/bound and gateway-probe tests still pass with the helper's `send_kind`.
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

- `plans/implementation/network-participation/629-probe-gateway-boundary-from-syn-samples.md` (this plan).
- `plans/closure/network-participation/629-status.md` on completion.
- `plans/registry.md` plan 629 row; `plans/subsystems/network-participation-roadmap.md` narrative block, §6 sequence entry and §7 milestone row; no rewrite of Plans 619-628 rows/records.
- `docs/operations/public-trial/README.md` sanitized window-632 note; no support-inventory, operator trial config or advertisement change.

## 13. Acceptance criteria

1. Only admitted `OutboundPacketKind::Syn` trial sends produce gateway-probe samples; non-SYN sends return before slot, bound and duplicate bookkeeping and never consume the gateway's pending sample slot or the bounded capacity; `GatewayProbeSample` carries `send_kind` and `gateway boundary probe sample` logs `send_kind=Syn`; `MAX_GATEWAY_PROBE_SAMPLES`, `MAX_GATEWAY_PROBE_PREFIXES` and first-per-gateway dedup are unchanged.
2. `GatewayBoundaryCounts` field set (27), typed terminals, oracle precedence, terminal-total invariant, RouterInfo wait, lease-expiry-at-delivery, reply waits and echo are unchanged; no wire/config/dependency/crypto/API/advertisement change.
3. Deterministic tests including a pre-fix failure cover Data/Ack ignored with a later Syn captured, every non-SYN kind ignored, first-Syn-per-gateway dedup, the bounded sample count and existing enqueue behavior; the sanitizer scan over added lines is clean; all §11 commands pass (or any not run are recorded with their reason).
4. One bounded public window `run-indexer-632` runs on unchanged identity/trial/overlay with TCP/UDP `17654` forwarded and clean shutdown; the driver derives pending prefixes from `gateway boundary probe sample` lines with a settle re-check and 720 s post-page deadline; its sanitized `send_kind=Syn` samples, gateway lookup, probe terminal/oracle, reply-wait, page, echo and streaming facts are recorded truthfully; identity unchanged and ports free; the closure names the next owner from the observed first missing fact without forcing a cause. Prior closures/evidence/checkers are untouched; the `a50b9427` dial deadline and pre-delivery/other-destination SYN-ACK counts stay separate observations; the Data/Ack-only gateways left unprobed are stated explicitly.

## 14. Stop conditions

Stop if the changes require a wire/config/dependency/advertisement change, a second router, local zero-hop, synthetic LeaseSet, remote instrumentation or checker weakening; if any logged field carries an IP literal, URL, full hash, RouterInfo bytes, key, seed or payload; if the trial file/identity/overlay changes; if a window result is fabricated or a silent timeout is labelled a cause; or if prior closures/evidence, the gateway-boundary field set/oracle, the Plan 625 checker/evidence, or the shared spine's lookup policy/queue bounds are changed to force a pass.

## 15. Closure evidence required

`plans/closure/network-participation/629-status.md` with: the pre-fix failing test evidence and post-fix deterministic tests; changed production files and invariants; window 632 start/end, gate status, driver status and reason, sanitized per-prefix `send_kind=Syn` samples, gateway lookup requested/refused/resolved/wait-expired counts, gateway-probe terminal/dial/link/delivery/reply counters and oracle, reply-wait proven/unproven/ignored counts kept separate from pre-delivery and other-destination SYN-ACKs, page/streaming/echo/panic counters, identity/trial md5/ports/clean shutdown; records of tests not run and why; remaining limits (including unprobed Data/Ack-only gateways and the `a50b9427` dial deadline) and named next owner; registry/roadmap/README updates.

## 16. Handoff notes

Do not turn a SYN-only sample's unproven reply or a non-sampled gateway into a reachability or remote-gateway claim; record the first missing fact and name the next owner. Keep the shared spine limits, lookup policy and oracle untouched. Keep the trial untouched, run one fresh window, and keep the `a50b9427` dial deadline and the pre-delivery/other-destination SYN-ACK counts as separate observations. The Data/Ack-only gateways are not probed by this plan; that downside is intentional and must be stated in the closure.
