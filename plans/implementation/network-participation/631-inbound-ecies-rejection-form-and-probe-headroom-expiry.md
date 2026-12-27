# Plan 631 — inbound ECIES rejection form, pre-headroom pending expiry and shutdown garlic accounting

**Status:** registered — `registered-inbound-ecies-rejection-form-and-probe-headroom-expiry`. This plan is the new plan-of-record for the next bounded public observation window `run-indexer-634`.
**Predecessor:** Plan 630 (closed passed at `passed-exact-probe-reply-attribution-and-fresh-syn-probe`; closure `plans/closure/network-participation/630-status.md` and window 633 facts are authoritative and are not rewritten). This plan is a forward observability and bounded-correction step for the first facts left open by window 633: the form of the inbound `ecies_authentication` rejections was not observable, two `BoundNewSession` probes were refused with `NoSessionHeadroom` while stale pending handshakes still occupied slots, and shutdown left queued recovered garlic unaccounted.
**Authority kept:** Plans 630, 629, 628, 627, 626, 625, 624, 623, 622, 621, 620, 619, 616, 597, 589, ADR 0049, ADR 0050, ADR 0052, ADR 0054. Plan 625's closure, evidence file and checker remain valid and unchanged; Plans 626–630 closures remain valid and unchanged.
**Subsystem:** network-participation. **Classification:** observability and bounded corrective (inbound ECIES authentication-failure form counts, stale pending-handshake expiry before probe headroom, shutdown garlic-discard accounting) plus one bounded public-network measurement.
**Registered:** 2026-12-27.
**Depends on:** Plan 630's closed passed closure and window 633 facts; Plan 628's lease-gateway RouterInfo resolution; Plan 627's destination-prefix attribution; Plan 625's per-probe reply attribution and 180 s reply wait; the unchanged trial invariants and frozen reference pins (Java I2P 2.13.0, i2pd 2.61.0).
**Posture:** Public I2P. One process at a time on the trial data directory and unchanged committed trial file and identity `2ec1012d`; TCP/UDP `17654` remains forwarded to this host; `docs/operations/public-trial/i2pr.toml` stays byte-identical (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); uncommitted overlay and outside-git seed only; no local-only evidence, no second router, no hosted indexer, no local fixture, no cleartext fetch, no advertisement.

## 1. Objective

Make the first facts left open by window 633 observable or corrected, within one coherent pass, and run one fresh bounded public observation window:

1. **Inbound ECIES authentication-failure form observability.** Record, per structure-driven inbound classification branch, when a Garlic envelope fails ECIES authentication: add `InboundEciesForm` (`NewSessionReply`, `ExistingSession`, `CandidateNewSession`) with stable sanitized labels (`new-session-reply`, `existing-session`, `new-session-candidate`) and `InboundAuthenticationFailureCounts` to `DestinationDispatcher`, incrementing only on `EciesSessionError::Ecies(EciesError::AuthenticationFailed)` in each branch's session-acceptance error arm. Expose the cumulative counts and a per-dispatch delta; carry `garlic_rejection_form: Option<InboundEciesForm>` on `RouterInboundDispatchReport` without changing `InboundDispatchError` or which branch accepts which message. Add per-form counters to `GarlicStreamingCounts` and `ProbeReplyCounts`, a per-wait `rejected_by_form` accumulated at `finish_probe_reply_wait`, sanitized aggregate snapshot fields and `counts_by_field` names, and the typed form label on the trial inbound dispatch log line. Keep the 19 rejection classes, the gateway-boundary field set (27 fields), the oracle precedence, terminal invariants and bounds unchanged.
2. **Stale pending-handshake expiry before probe headroom.** Make `EciesSessionManager::expire_pending_handshakes(now_seconds)` public (no logic or timeout change) and call it in `compose_router_probe_syn` before `planned_outbound_form` and the `pending.saturating_add(1) >= maximum` headroom check, so a stale pending handshake beyond the 15-second window frees its slot at probe composition time instead of causing a `NoSessionHeadroom` refusal.
3. **Shutdown garlic-discard accounting.** In `finalize_gateway_probe_on_shutdown`, drain queued `probe_garlic` into `note_garlic_discarded_before_dispatch` once, closing the recovered-garlic disposition invariant at shutdown alongside the existing `clear_probe_lookup` drain; no dispatch, no new counter and no oracle change.
4. **One bounded public window `run-indexer-634`** on the unchanged identity, trial file and overlay, with TCP/UDP `17654` forwarded, using a new outside-git driver derived from the window-633 driver: fix the quoted form-label regexes (`form=\"new-session\"`, `form=\"existing-session\"`, `form=\"new-session-reply\"`) and extract the new per-form dispatch and aggregate snapshot counters plus the shutdown discard count. The window records sanitized facts without forcing a cause.

Explicitly out of scope: changing wire formats, configuration keys, dependencies, crypto primitives, storage formats or public API variants; changing `DestinationDispatcher` classification, precedence or acceptance behavior or the `InboundDispatchError` variants; changing the oracle precedence, the 19 rejection classes, `GatewayBoundaryCounts` (27 fields), the gateway oracle, pending-handshake timeout (15 s), the one-slot headroom rule, RouterInfo wait, reply waits, lease-expiry-at-delivery terminal or echo; diagnosing or repairing the `i2p-projekt` SYN timeout or the own-inbound echo; the (b) peer-termination seam; remote gateway instrumentation; changes to `NetDbDiscoverySpine`, lookup policy, `MAX_REQUESTED_RESOLUTIONS` or `drive_live_discovery`; changing the trial file, identity or overlay; advertisement or `specs/support.toml`; rewriting Plans 625–630 closures, evidence files or checkers; a second window or an unchanged replay.

## 2. Why ready

- **Window 633 recorded 10 garlic `ecies_authentication` rejections with unknown form.** One was at `09:49:51.579545Z` and nine at `09:49:52.077737Z`–`09:49:52.403127Z` during the `6e27989e` existing-session probe wait; nine same-destination inbound arrivals during the wait were all rejected `ecies_authentication`, and the in-window recovered garlic sizes were mostly 1954–1956 bytes (one 614 bytes). The 19-class counter cannot distinguish a New Session Reply branch failure, an Existing Session branch failure, or a Candidate New Session branch failure. This is the first missing fact for the inbound rejection owner; it is not a cause claim.
- **The three inbound branches are explicit and the acceptance errors are typed.** `DestinationDispatcher::dispatch_garlic_envelope` classifies with `session.classify(&bytes)` into `NewSessionReply` (when the first 8-byte tag is in `pending_reply_tags` and length ≥ 72), `ExistingSession` (when the tag is in a paired session's inbound window), or `CandidateNewSession` (any other message of length ≥ 96 + 16 = 112) / `Unknown`; each branch calls one session-acceptance method whose error is wrapped as `InboundDispatchError::Session(error)`. An `EciesError::AuthenticationFailed` can therefore be attributed to the exact branch that produced it with a counter beside the existing dispatch state and no error-type change.
- **Pending-handshake expiry is already implemented and called on outbound compose.** `EciesSessionManager::expire_pending_handshakes` drops pending handshakes where `now_seconds.saturating_sub(created_seconds) > PENDING_HANDSHAKE_TIMEOUT_SECONDS` (15 s) and prunes their reply tags. `encrypt_to_remote` calls it before its capacity check, but the probe headroom check in `compose_router_probe_syn` runs before `encrypt_to_remote`. Window 633 admitted i2p-projekt trial SYNs at `09:46:32.727Z` through `09:47:02.872Z` and composed fresh probes at `09:46:47.404Z`, `09:46:57.687Z` and `09:46:59.793Z`; at `09:47:02.872Z` the whole-second difference for the `09:46:47` handshake was exactly 15, so it survived, and the probe compositions at `09:47:05.055959Z` and `09:47:05.363412Z` hit `pending + 1 >= 8` with pending 7 and refused `NoSessionHeadroom`. Expiring at `now_seconds` before the headroom check is a deterministic, local accounting correction; no remote cause is inferred.
- **Shutdown garlic accounting is incomplete.** Window 633 recorded `garlic_recovered=77`, `garlic_queue_full=17`, `garlic_discarded_before_dispatch=0` and `garlic_dispatch_reports=52` (42 authenticated + 10 rejected): 52 + 17 = 69, leaving 8 recovered messages queued at `09:49:55.291Z`–`09:50:43.679Z` after the last trial probe delivery stopped draining `probe_garlic`. `clear_probe_lookup` drains `probe_garlic`, but `finalize_gateway_probe_on_shutdown` does not. Draining it there makes each recovered message reach exactly one accounted disposition.
- **Driver bug is known and outside the run artifacts.** The window-633 driver matched unquoted `form=new-session` patterns while the tracing logs quote the values (`form=\"new-session\"`), so its composed-form status counters read 0 while the four composed lines exist. The next outside-git driver fixes only the regexes and adds the new counters; window-633 artifacts are not edited.
- **No wire, configuration, dependency, crypto or protocol change is needed.** `DestinationDispatcher::dispatch_garlic_envelope` already takes `&mut self`; `EciesSessionManager` is exported; `RouterInboundDispatchReport` has a finite set of in-repo literal constructors; `probe_garlic` and `finalize_gateway_probe_on_shutdown` live on the trial runner. The new log fields carry only counts, typed labels, field names and timestamps.

## 3. Current implementation evidence

- `crates/i2pr-client/src/dispatch.rs`: `DestinationDispatcher` holds `destinations` and `destination_hashes` only; `dispatch_garlic_envelope` (line 486) classifies via `session.classify(&bytes)` and routes to the `NewSessionReply` branch (507–556), the `ExistingSession` branch (568–587) or the `CandidateNewSession | Unknown` branch (599–636); each session-acceptance error becomes `InboundDispatchOutcome::Rejected(InboundDispatchError::Session(error))`; there is no per-form counter.
- `crates/i2pr-client/src/session.rs`: `PENDING_HANDSHAKE_TIMEOUT_SECONDS = 15` (63); private `expire_pending_handshakes(now_seconds)` (994–1012) uses `now_seconds.saturating_sub(created_seconds) > PENDING_HANDSHAKE_TIMEOUT_SECONDS` and prunes `pending_reply_tags`; `pending_handshake_count()` (416); `planned_outbound_form` (435–450); `encrypt_to_remote` calls expiry before its capacity checks (500); `EciesSessionConfig::balanced()` uses 8 pending slots; `classify` uses pending reply tags, then paired inbound tag windows, then `len >= 96 + 16` `CandidateNewSession`; `InboundTagWindow::consume` removes a tag on hit; `accept_new_session` rejects duplicate ephemerals.
- `crates/i2pr-daemon/src/sam/streams.rs`: `RouterInboundDispatchReport` (368–395) has `garlic_authenticated`, `garlic_rejection`, `payloads_dequeued`, `streaming_packets_accepted`, `streaming_rejected`, `datagrams_accepted`, `synack_observed` and `synack_accepted`; `compose_router_probe_syn` (1422–1523) computes `planned_outbound_form` and refuses a `BoundNewSession` when `pending.saturating_add(1) >= maximum` (1464–1470) without calling expiry; `dispatch_router_garlic_to_canonical_streaming` (1891–2061) builds reports at 1973, 1989 and 2049 and classifies with `classify_router_garlic_rejection`.
- `crates/i2pr-daemon/src/return_path_boundary.rs`: `GarlicRejectionClass` has 19 classes and `GarlicRejectionCounts` is a fixed `[u64; 19]`; `GarlicStreamingCounts::record_report` (528) records aggregates and rejection classes; `ProbeReplyCounts` has accepted/wait/proven/deadline/cancelled/partition/ignored/arrival/rejection/writer/terminal fields; `ActiveReplyWait` holds `rejected: GarlicRejectionCounts`; `note_garlic_dispatch_report_with_originator_ids` (1542–1586) adds the destination and wait rejection classes; `finish_probe_reply_wait` (1748–1826) moves wait rejections into the aggregate; `log_snapshot` (1866–2024) logs aggregate snapshots, class loops and the oracle outcome; `counts_by_field` helpers exist for garlic (564) and probe reply (753); `RouterInboundDispatchReport` literal constructors exist at 2311, 2346, 2393, 2467, 2766 and 2994.
- `crates/i2pr-daemon/src/trial_destination.rs`: `probe_garlic: Vec<Vec<u8>>` (278); `handle_recovered_garlic` (1185) pushes until `MAX_PROBE_GARLIC` or counts `garlic_queue_full`; `clear_probe_lookup` (1262) drains `probe_garlic` into `note_garlic_discarded_before_dispatch`; `finalize_gateway_probe_on_shutdown` (2203) drains waits and echo but not `probe_garlic`; `TrialProbeDelivery::dispatch_garlic` (2460) logs `garlic_rejection = ?report.garlic_rejection` and the dispatch counters.
- `crates/i2pr-daemon/src/service_tunnels.rs` has two test-only `RouterInboundDispatchReport` literals (11339, 11361); `crates/i2pr-daemon/src/sam/streams.rs` has three test literals (2918, 2930, 2941).
- The window-633 driver is outside git at `run-indexer-633-driver.sh`; its status and artifacts are not modified by this plan.

## 4. Invariants

- `InboundDispatchError` variants, dispatcher classification precedence, session acceptance behavior, tag consumption, replay handling and every ECIES wire primitive are unchanged.
- `GatewayBoundaryCounts` (27 fields), the gateway oracle, the RouterInfo wait, the delivery-time fresh SYN probe composition (session form, one-slot headroom rule, pin restore, selected-lease verification, refusal terminal), the event-time reply-wait registry, partition sum, writer counters and the return-path oracle precedence are unchanged; `ProbeReplyCounts::terminal_total() == accepted_total()` for finished waits and all bounds/caps remain exact.
- The 19 garlic rejection classes and their counters, including `garlic_rejected_total`, remain unchanged and continue to count every rejection; form counters are additive and never replace a class.
- No wire, configuration key, dependency, crypto primitive, storage format, listener, advertisement or public API breaking change; `router.version=0.9.62`, zero advertised `specs/support.toml` entries, `caps=f`, SAM/I2CP/console/service-tunnels/transit/floodfill off; no advertisement.
- The committed trial file stays byte-identical (md5 `bff0042fc4d0279adf85fd9cf1e7374b`), identity `2ec1012d` and identity mtime are unchanged, the outside-git overlay stays `06e90ab78ed9159fdfbc4d63d5b1e765`, and TCP/UDP `17654` is forwarded and free after shutdown.
- Logs and docs carry only counts, booleans, field names, 8-character lowercase prefixes, typed labels, timestamps and md5; no IP literal, URL, full hash, tunnel id, stream id, RouterInfo bytes, key, seed or payload. Plans 625–630 closures, Plan 625 evidence/checker and all other checkers are not weakened or rewritten; Rust comments and `check-*` script headers stay free of plan tokens.
- No cause is forced: a silent timeout, an unproven reply wait or a rejection form names only the observed state; one bounded window only, no unchanged replay.

## 5. Scope

In scope:

- `crates/i2pr-client/src/dispatch.rs`, `crates/i2pr-client/src/session.rs`, `crates/i2pr-client/src/lib.rs`
- `crates/i2pr-daemon/src/sam/streams.rs`, `crates/i2pr-daemon/src/return_path_boundary.rs`, `crates/i2pr-daemon/src/trial_destination.rs`
- Test-only report literals in `crates/i2pr-daemon/src/service_tunnels.rs`
- `plans/implementation/network-participation/631-inbound-ecies-rejection-form-and-probe-headroom-expiry.md`, `plans/closure/network-participation/631-status.md`, `plans/registry.md`, `plans/subsystems/network-participation-roadmap.md`, `docs/operations/public-trial/README.md`
- One outside-git driver `run-indexer-634-driver.sh` and its run directory under the public-trial data directory

Explicitly out of scope: all items listed in §1's out-of-scope sentence, plus any dispatcher policy change, automatic resynchronization, retry or tag-window redesign, and any change to the trial posture.

## 6. Required production changes

1. `crates/i2pr-client/src/dispatch.rs`: add `pub enum InboundEciesForm { NewSessionReply, ExistingSession, CandidateNewSession }` with `pub const ALL: [Self; 3]` and `pub const fn label(self) -> &'static str` returning `new-session-reply`, `existing-session`, `new-session-candidate`; add `pub struct InboundAuthenticationFailureCounts` (`[u64; 3]` or equivalent) with `count(form)`, `total()` and `delta_since(&self, earlier: &Self) -> Self`; add a private counter field on `DestinationDispatcher` and `pub fn authentication_failure_counts(&self) -> InboundAuthenticationFailureCounts`; increment the counter in each of the three session-acceptance error arms only when the error matches `EciesSessionError::Ecies(EciesError::AuthenticationFailed)`.
2. `crates/i2pr-client/src/session.rs`: change `expire_pending_handshakes` from private to `pub` with a doc comment stating the 15-second window, tag pruning and returned dropped count; no logic change.
3. `crates/i2pr-client/src/lib.rs`: re-export `InboundEciesForm` and `InboundAuthenticationFailureCounts`.
4. `crates/i2pr-daemon/src/sam/streams.rs`: add `pub garlic_rejection_form: Option<InboundEciesForm>` to `RouterInboundDispatchReport`; snapshot `self.dispatcher.authentication_failure_counts()` around the `dispatch_garlic_envelope` call; set `garlic_rejection_form` to the single delta form in the rejected report when present and `None` in the authenticated/unattributed reports; update every literal constructor; in `compose_router_probe_syn`, call `state.session_manager.expire_pending_handshakes(now_seconds)` before `planned_outbound_form` and the headroom check, keeping the 15-second window and `pending.saturating_add(1) >= maximum` rule.
5. `crates/i2pr-daemon/src/return_path_boundary.rs`: add `GarlicRejectionFormCounts` indexed by `InboundEciesForm` with `add`, `add_counts`, `count`, `total`; add `garlic_rejected_by_form` to `GarlicStreamingCounts` and `probe_reply_rejected_by_form` to `ProbeReplyCounts`; add `rejected_by_form` to `ActiveReplyWait`; increment the garlic form counter in `record_report` and the wait form counter in `note_garlic_dispatch_report_with_originator_ids`; aggregate the wait form counts in `finish_probe_reply_wait`; log `garlic_rejected_form_new_session_reply`, `garlic_rejected_form_existing_session`, `garlic_rejected_form_candidate_new_session` in the garlic snapshot event and `probe_reply_rejected_form_new_session_reply`, `probe_reply_rejected_form_existing_session`, `probe_reply_rejected_form_candidate_new_session` in the probe reply snapshot event; add the same six names to the corresponding `counts_by_field` maps; leave classes, oracle, bounds and existing fields unchanged.
6. `crates/i2pr-daemon/src/trial_destination.rs`: include `garlic_rejection_form` as the typed form label or `none` on the `trial inbound garlic dispatched` log line; in `finalize_gateway_probe_on_shutdown`, drain `probe_garlic` and record its count with `note_garlic_discarded_before_dispatch` once; no other behavior change.
7. Test-only report literals in `service_tunnels.rs` and `sam/streams.rs` and `return_path_boundary.rs` gain `garlic_rejection_form: None` (or a form in new tests).
8. Documentation: this plan, closure record, registry row, roadmap narrative/sequence/milestone, public-trial README window-634 note.

## 7. Work packages

1. **WP1 — registration.** Write this plan, add the registry row and roadmap registration narrative/sequence entry. No production change.
2. **WP2 — client observability and expiry surface.** Implement `InboundEciesForm`, `InboundAuthenticationFailureCounts`, dispatcher counters and accessor, public `expire_pending_handshakes`, and lib re-exports; add the client dispatch tests.
3. **WP3 — daemon report, headroom expiry and return-path forms.** Add `garlic_rejection_form` to the report and all constructors; compose-time expiry; return-path form counters, per-wait accumulation, snapshot fields and `counts_by_field` entries; trial dispatch log label and shutdown `probe_garlic` drain.
4. **WP4 — deterministic tests and pre-fix discrimination.** Add the expiry test and shutdown-discard test first and record their pre-fix failures (`NoSessionHeadroom` at `T+16`; `garlic_discarded_before_dispatch = 0`), then implement and rerun; add the dispatch-form, non-authentication-failure, return-path form-accumulation and report-form-propagation tests; run all focused suites in §11.
5. **WP5 — verification.** Run the §11 commands, including the managed-app sibling build and both fixture variants before the daemon suite, full daemon library and workspace all-target suites with `--test-threads=1`, fmt/check/clippy/rustdoc/doc-tests/deny, planning/comment/doc/evidence/dependency/runtime checkers and a sanitizer scan over added lines; build `target/debug/i2pr` and confirm its mtime postdates the final source edit.
6. **WP6 — bounded public window.** Derive `run-indexer-634-driver.sh` outside git from the window-633 driver with a new run directory, quoted form-label regexes fixed, extraction of `trial inbound garlic dispatched` lines and the new aggregate snapshot fields, and status counters for the quoted composed forms, per-dispatch form occurrence counts, aggregate garlic/probe-reply form counts, `garlic_discarded_before_dispatch`, headroom refusals and every existing window-633 counter. Keep the gate/settle re-check, 720 s post-page deadline, identity/trial md5/port checks and clean-shutdown capture. Run one fresh window on unchanged identity/trial/overlay with TCP/UDP `17654` forwarded; record sanitized facts without forcing a cause.
7. **WP7 — closure and commit.** Write `plans/closure/network-participation/631-status.md`, update this plan header, the registry row state/content, roadmap narrative/sequence/milestone and the public-trial README window note; run planning/comment/doc/sanitizer checks; commit.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A rejected Garlic envelope remains `Rejected(InboundDispatchError::Session(...))` with the same class; the form counter only records the branch of an `AuthenticationFailed`. If a probe composition still refuses for headroom after expiry, it remains the typed `NoSessionHeadroom` refusal ending `ProbeUnresolved` without delivery. A wait with no matched SYN-ACK still ends at its 180 s deadline; unmatched same-destination events still partition `other_stream`/`unidentified` and do not prove. A shutdown drain records the exact number of queued messages once; a second finalize call is a no-op. Counter arithmetic saturates. If the window cannot open the gate, retrieve the page or complete shutdown cleanly, the closure records the observed facts and status truthfully; no cause is inferred.

**Cancellation.** One process per window; driver SIGTERM and bounded drain as in window 633; pending waits settle their tickets and finish `Cancelled`; queued `probe_garlic` is drained into `garlic_discarded_before_dispatch`; clean shutdown, unchanged identity and free ports are recorded. One window under this plan; any further window needs its own plan-of-record (none is reserved here).

**Restart.** A new process starts on the same trial data directory; no new router state persists beyond existing trial data and the validated bootstrap store; the driver refuses an existing run directory, log or status file.

**Contention.** No concurrent public window; single listener on TCP/UDP `17654`; no second router; one probe attempt and one trial-requested resolution outstanding at a time; no heavy local test runs during the window.

## 9. Compatibility and migration

Additive internals and additive public items only: `InboundEciesForm` and `InboundAuthenticationFailureCounts` are new public types in `i2pr-client`; `EciesSessionManager::expire_pending_handshakes` changes from private to public with identical behavior; `RouterInboundDispatchReport` gains one field and all in-repo literal constructors are updated; `GarlicStreamingCounts` and `ProbeReplyCounts` gain additive form counters and snapshot fields; the trial dispatch log gains one sanitized label; the shutdown path records queued garlic as discarded. `InboundDispatchError` variants, the 19 rejection classes, the gateway-boundary field set (27 fields), the gateway and return-path oracles, terminal invariants, bounds, the one-slot headroom rule, the 15-second pending timeout and echo are unchanged. Plans 625–630 closures/evidence/checkers remain valid and unchanged; the committed trial file and identity stay byte-identical.

## 10. Required tests

- `cargo test --locked -p i2pr-client --lib dispatch -- --test-threads=1` with new tests:
  1. `inbound_authentication_failure_form_counts_each_branch` — with real handshake material, a corrupted New Session Reply (pending reply-tag branch) increments only `NewSessionReply`; a corrupted Existing Session message whose tag is in the paired inbound window increments only `ExistingSession`; a corrupted bound New Session of length ≥ 112 with an unknown tag increments only `CandidateNewSession`; each outcome is `Rejected(Session(Ecies(AuthenticationFailed)))`; `total()` is 1, other forms 0, `delta_since` isolates the increment, and `label()` returns exactly `new-session-reply`, `existing-session`, `new-session-candidate`.
  2. `inbound_authentication_failure_form_ignores_other_failures` — a non-Garlic envelope, a too-short envelope and a non-authenticating candidate decode failure leave the form counters at 0.
- `cargo test --locked -p i2pr-client --lib session -- --test-threads=1`: existing session tests pass with the public expiry method; add a focused assertion only if a natural gap exists (the method is already covered by `advance_time` and outbound expiry tests).
- `cargo test --locked -p i2pr-daemon --lib return_path_boundary -- --test-threads=1` with new test:
  3. `garlic_and_probe_reply_rejection_forms_accumulate` — a report with `garlic_rejection = Some(EciesAuthentication)` and `garlic_rejection_form = Some(ExistingSession)` increments the garlic form counter and the active wait's form counter; finishing the wait aggregates it into `ProbeReplyCounts`; the class count, oracle outcome and existing fields are unchanged; `counts_by_field` exposes all six sanitized form names; a report with `garlic_rejection_form = None` leaves the form counters unchanged.
- `cargo test --locked -p i2pr-daemon --lib sam::streams -- --test-threads=1` with:
  4. The existing `compose_router_probe_syn_refuses_without_state_and_lease_and_succeeds_with_installed_router_state` extended to assert that a compose at `now_seconds + 16` succeeds after the stale pending handshake expires (pre-fix failure: `NoSessionHeadroom`), leaving one pending handshake, the prior pin restored and `next_outbound_role` unchanged. Optionally add a separate `compose_router_probe_syn_expires_stale_pending_before_headroom` test with the same setup if the extension makes the existing test less clear.
  5. `router_inbound_dispatch_report_carries_authentication_failure_form` — a corrupted candidate New Session envelope through `dispatch_router_garlic_to_canonical_streaming` yields a report with `garlic_authenticated=false`, `garlic_rejection=Some(EciesAuthentication)`, `garlic_rejection_form=Some(CandidateNewSession)`; the existing authenticated report path yields `garlic_rejection_form=None`.
- `cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1` with new test:
  6. `shutdown_discards_queued_probe_garlic_once` — with a probe bridge installed, two recovered non-echo Garlic messages queue in `probe_garlic`; before finalize `garlic_discarded_before_dispatch=0` (pre-fix the finalize also leaves 0); after `finalize_gateway_probe_on_shutdown` the queue is empty, `garlic_discarded_before_dispatch=2` and a second finalize does not increment it; `garlic_recovered` equals the accounted dispositions.
- Updated report literals in `return_path_boundary.rs`, `sam/streams.rs` and `service_tunnels.rs` compile and existing tests pass unchanged.
- Full daemon library and workspace suites with `--test-threads=1`, fmt/check/clippy/rustdoc/doc-tests/deny, all §11 checkers and the sanitizer scan. The acceptance is the bounded public window; no local fixture substitutes for it.

## 11. Exact verification commands

```text
cargo fmt --all --check
cargo check --locked --workspace --all-targets
cargo test --locked -p i2pr-client --lib dispatch -- --test-threads=1
cargo test --locked -p i2pr-client --lib session -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib return_path_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib sam::streams -- --test-threads=1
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
bash scripts/check-dependency-direction.sh
bash scripts/check-runtime-boundaries.sh
bash scripts/check-console-boundaries.sh
bash scripts/check-console-browser-security.sh
git diff --check
```

Run the sibling fixture build and the static-fixture copy/rebuild before any focused daemon test that execs siblings; run the full daemon library and workspace all-target tests with `--test-threads=1`. A sanitizer scan over added lines is required before commit.

## 12. Documentation

- `plans/implementation/network-participation/631-inbound-ecies-rejection-form-and-probe-headroom-expiry.md` (this plan).
- `plans/closure/network-participation/631-status.md` on completion.
- `plans/registry.md` plan 631 row; `plans/subsystems/network-participation-roadmap.md` narrative block, §6 sequence entry and §7 milestone row; no rewrite of Plans 625–630 rows/records.
- `docs/operations/public-trial/README.md` sanitized window-634 note; no support-inventory, operator trial config or advertisement change.

## 13. Acceptance criteria

1. Inbound form observability: `InboundEciesForm` and its stable labels exist; `InboundAuthenticationFailureCounts` increments only on `EciesError::AuthenticationFailed` in the matching structure-driven branch; `delta_since` isolates a single dispatch; `RouterInboundDispatchReport.garlic_rejection_form` is populated only for a rejected authentication failure and is `None` for authenticated/unattributed dispatches; `InboundDispatchError` is unchanged.
2. Return-path forms: per-form garlic and probe-reply counters, per-wait accumulation, wait-finish aggregation and the six sanitized snapshot/`counts_by_field` entries exist; the 19 classes, oracle precedence, `GatewayBoundaryCounts` (27), terminal invariants, bounds and echo are unchanged.
3. Probe headroom: `compose_router_probe_syn` expires stale pending handshakes at `now_seconds` before `planned_outbound_form` and the headroom check; the 15-second window and `pending + 1 >= maximum` rule are unchanged; deterministic tests prove the pre-fix `NoSessionHeadroom` refusal at `T+16` and post-fix success, with pin, role and pending counts verified.
4. Shutdown accounting: `finalize_gateway_probe_on_shutdown` drains queued `probe_garlic` into `garlic_discarded_before_dispatch` once; deterministic tests prove pre-fix 0 and post-fix exact, idempotent accounting.
5. Deterministic tests and all §11 commands pass (or any not run are recorded with their reason); the sanitizer scan over added lines is clean; no wire/config/dependency/crypto/API-breaking/advertisement change; no prior closure, evidence file or checker is rewritten or weakened.
6. One bounded public window `run-indexer-634` runs on unchanged identity/trial/overlay with TCP/UDP `17654` forwarded and clean shutdown; the new outside-git driver matches quoted form labels, records the per-dispatch and aggregate form counts, headroom refusals, shutdown discard count and all prior window counters truthfully; identity unchanged and ports free; the closure names the next owner from the observed first missing fact without forcing a cause.

## 14. Stop conditions

Stop if the changes require a wire/config/dependency/advertisement change, a second router, local zero-hop, synthetic LeaseSet, remote instrumentation or checker weakening; if any logged field carries an IP literal, URL, full hash, tunnel id, stream id, RouterInfo bytes, key, seed or payload; if the trial file/identity/overlay changes; if a window result is fabricated or a silent timeout/unproven event is labelled a cause; if prior closures/evidence/checkers, the gateway-boundary field set/oracle, the 19 classes or the oracle precedence change to force a pass; or if dispatcher classification, acceptance or error types are altered to force a form result.

## 15. Closure evidence required

`plans/closure/network-participation/631-status.md` with: pre-fix failing-test evidence for the headroom expiry and shutdown discard corrections and post-fix deterministic tests; changed production files and invariants; window 634 start/end, gate status, driver status and reason, sanitized per-dispatch and aggregate per-form counts against the 19-class `ecies_authentication` count, headroom composed/refused counts and pending context, shutdown garlic accounting (`recovered = reports + queue_full + discarded + unavailable + refused`), probe reply partition/terminal/oracle, page/streaming/echo/panic/gateway counters, identity mtime/trial md5/overlay/ports/clean shutdown; tests not run and why; remaining limits and named next owner; registry/roadmap/README updates.

## 16. Handoff notes

Do not turn an inbound `ecies_authentication` form count into a remote cause: `new-session-candidate` says only how the dispatcher classified the message, not why; `existing-session` says the tag was in a paired inbound window when the failure occurred; `new-session-reply` says a pending reply tag selected the branch. Do not add automatic retry, resynchronization or classification changes in this plan. Keep the trial untouched, run one fresh window, fix only the next driver's regexes, and keep Plans 625–630 closures, Plan 625 evidence/checker and the gateway-boundary oracle unchanged; the next owner is chosen from the observed first missing fact after window 634.
