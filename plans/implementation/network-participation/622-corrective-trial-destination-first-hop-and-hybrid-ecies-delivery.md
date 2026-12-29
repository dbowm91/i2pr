# Plan 622 — correct the trial destination's NTCP2 first hop and hybrid ECIES delivery

**Status:** closed — `passed-public-ntcp2-first-hop-indexer-page`. Closure: `plans/closure/network-participation/622-status.md`. Corrective successor to blocked Plan 619 and to the pre-corrective windows 621–625. **Predecessor:** Plan 619 (closed blocked at `blocked-page-not-retrieved`; closure `plans/closure/network-participation/619-status.md` is authoritative and is not rewritten). **Companion:** Plan 621 (verification-only legacy LeaseSet2 signatures), whose window 626 also supplied the accepted page; neither plan rewrites the other's closure. **Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-22. The implementation landed in the working tree during the bounded windows 622–625 before this record; the plan, closure, code, tests, sanitized evidence, and registry/roadmap updates land together, and the live runs used the working tree's built binary before that commit.
**Depends on:** Plan 620's passed observation (the typed rejection stage and key types), Plan 615's direct exploratory lookup, Plan 589's integration gate, Plan 591's retry, Plan 597's shutdown admission, Plan 526's live-only `C`, ADR 0049, ADR 0050, ADR 0052, and ADR 0054. Plan 614's capability records and Plan 618's gate remain unchanged.
**Posture:** Public I2P. One process at a time on unchanged identity `2ec1012d` and unchanged committed `docs/operations/public-trial/i2pr.toml`; no second router, hosted indexer, local fixture, or clearnet fetch. The overlay and outside-git seed remain uncommitted; evidence is sanitized.

## 1. Objective

Make the in-process trial destination reach the two shipped indexer destinations through an NTCP2 first hop and make the hybrid ECIES New Session carry the application clove, then run one bounded public window and pass only with a real indexer page retrieved under the accepted `tier=ntcp2-indexer` evidence.

1. **NTCP2-only trial first hop and build peer.** `TrialDestinationRunner` must select build peers only from live authenticated NTCP2 links (`live_ntcp2_peers`, never `live_session_peers`), require a dial candidate to pass `admit_ntcp2_dial_target(record, true)` in addition to version eligibility, wait for and request an NTCP2 link before submitting a trial build, submit trial builds with `ExploratoryBuildCoordinator::submit_ntcp2_only`, and send trial deliveries with `RouterDeliveryService::deliver_ntcp2_only_with_ticket` so no trial build or Streaming send can silently fall back to SSU2.
2. **Hybrid bound New Session carries the application clove.** The shipped indexer LeaseSet2s advertise a type-6 ML-KEM-768/X25519 encryption key (Plan 620's mask 80). For a remote that prefers the hybrid form, the bound New Session must carry the application clove in the same CloveSet as the bundled LeaseSet2 DatabaseStore (two cloves), matching the reference sender; the deferred second Existing Session follow-up is removed. Every reply-window tag is installed before its slot is published and rolled back if a tag step fails.
3. **Pending handshake lifetime.** An unanswered outbound New Session expires after `PENDING_HANDSHAKE_TIMEOUT_SECONDS` (15 seconds, matching exact-pinned i2pd `SESSION_ESTABLISH_TIMEOUT`) and releases its reply-window tags, so a retransmitted SYN allocates a fresh pending handshake instead of filling the bounded table and failing with `PendingHandshakeCapacity`.
4. **Indexer-page observability.** The trial Streaming fetch logs the sanitized page stages: `indexer page syn sent` with the first-hop transport and destination prefix, `indexer page syn-ack received`, `indexer page request sent` with the request byte count, typed request/response refusals, the response byte count, and a cancellation break, without URLs, full hashes, keys, or payloads.
5. **Regression tests and one bounded public window.** Deterministic tests cover the NTCP2-only delivery refusal, build-peer selection, pending-handshake expiry, hybrid application-clove delivery, and the unchanged fallback/exploratory tests. Window 626 then uses the unchanged trial identity/config with the uncommitted overlay and outside-git seed; pass only when `scripts/check-public-join-indexer-page-evidence.sh` accepts the sanitized evidence with `tier=ntcp2-indexer`, `integration_gate=1`, `page_retrieved=1`, `http_status=200`, `first_hop_transport=ntcp2`, `indexer=notbob` or `i2p-projekt`, `entries>=1`, `body_bytes>=1`, an 8-character destination prefix, all posture bits and `shutdown=1`.

## 2. Why ready

Plan 619's blocked closure and the windows 621–625 localize the remaining failures to three source owners, and every part is testable locally before one public replay:

- `plans/closure/network-participation/619-status.md` records the signed LeaseSet2 store emitted over an NTCP2 first hop, both indexer lookups sent, eight recovered `leaseset2` stores, and zero accepted streamable LeaseSet2s. Plan 620's passed closure records the two shipped destinations' key types and Plan 621 adds verification-only DSA-SHA1 and ECDSA-P256 signature verification, so both LeaseSet2s now reach later validation stages (`ls2_validation_rejected=0` in windows 621–625).
- Window 625's clean log records `trial streaming send admitted ... transport="ssu2"` and `indexer page syn sent ... first_hop_transport="ssu2"` for both destinations, with notbob's SYN-ACK and request also over SSU2. The trial build peer `2b121a4c` was chosen from `deliver.live_session_peers()` (an SSU2 session) at 03:39:09.252, before the first NTCP2 link `1cafabea` was promoted at 03:39:11.009; once the inbound installed, `can_reselect=false` fixed `build_peer` for the window. This is the Plan 619 selection fallback, not a protocol defect.
- Window 622's clean log records `ECIES pending-handshake capacity 8 exhausted` on the trial SYN retransmission: each retransmit composed a new bound New Session and none expired until the 90-second session idle, so the bounded pending table filled and the send was refused at compose. The 15-second establish timeout and tag rollback are the matching corrective.
- Windows 623 and 625 record trial sends over SSU2; window 625's notbob SYN-ACK and request show the Streaming path works once the destination accepts the New Session, which points to the hybrid bound New Session carrying the application clove (the shipped destinations advertise type 6) rather than to a tunnel or Streaming codec defect.
- `crates/i2pr-daemon/src/router_i2np.rs` already has `live_ntcp2_peers`, `ntcp2_peer_link`, `request_outbound_dial`, and `deliver_with_ticket`; `crates/i2pr-daemon/src/exploratory_build.rs` has one shared `submit_path`; `crates/i2pr-daemon/src/trial_destination.rs` owns build selection and delivery; `crates/i2pr-client/src/session.rs`, `routing.rs`, and `streaming/local_delivery.rs` own the New Session form and pending handshakes. No new task, timer, socket, wire format, configuration key, crypto primitive, or dependency is needed.
- The existing driver, overlay, identity, seed, gate, retry, shutdown, and checker are preserved.

## 3. Current implementation evidence

- `crates/i2pr-daemon/src/router_i2np.rs`: `request_outbound_dial` :2126; `ntcp2_peer_link` :2156; `live_session_peers` :2164; `live_ntcp2_peers` :2178; `deliver_with_ticket` :2219; new `deliver_ntcp2_only_with_ticket` :2245; test `deliver_ntcp2_only_requests_dial_and_never_uses_ssu2` :5313.
- `crates/i2pr-daemon/src/exploratory_build.rs`: `SubmitPathRoute` :516; `submit` / `submit_ntcp2_only` :1933–1980; `submit_destination` / `submit_destination_via_outbound_tunnel` :1986–2045; `submit_path` :2048; NTCP2-only delivery at :2249 and :2300; existing SSU2 fallback in `deliver_inner` for other callers remains.
- `crates/i2pr-daemon/src/trial_destination.rs`: `ntcp2_link_wait` field :172; cleared when a link arrives :435; `try_begin_builds` :479 with the NTCP2-link gate :593–608; `select_live_build_peer` :1956; `select_dial_build_peer` :1972 with `admit_ntcp2_dial_target` :1986; `decide_build_peer` :1994; `submit_exploratory_build` :2142 using `submit_ntcp2_only` :2184; `deliver_dispatch_with_ticket_checked` :2229 using `deliver_ntcp2_only_with_ticket` :2243 and refusing any non-NTCP2 transport.
- `crates/i2pr-daemon/src/destination_streaming.rs`: `indexer page syn sent` :406; tunnel rebind refusal :426; `indexer page syn-ack received` :444; `indexer page request sent` :454; response refusals :499/:510/:521.
- `crates/i2pr-client/src/session.rs`: `PENDING_HANDSHAKE_TIMEOUT_SECONDS` :58; `install_pending` tag rollback :543; `expire_pending_handshakes` :964 called from `encrypt_to_remote` and reply acceptance; `plan126` expiry test :520.
- `crates/i2pr-client/src/routing.rs`: `OutboundDeliveryPlan` :155 (no `application_deferred`); `compose_outbound_delivery` derives the DatabaseStore clove message id and expiration :987; `outbound_message_message_id` :1239. `crates/i2pr-client/src/streaming/local_delivery.rs`: deferred follow-up removed. `plan127` hybrid test :1540.
- Tests updated for the removed deferred form: `plan124`, `plan129`, `plan130`, `plan131`, `plan132`; `crates/i2pr-daemon/tests/streaming_tunnel_external.rs` bridge message ids 0x51A7_5002/0x51A7_5102 so the coordinator's distinct-message-id rule holds (test-only; the ignored i2pd qualification is unchanged).
- Outside-git artifacts: `/home/sugarwookie/.local/share/i2pr-public-trial/run-indexer-626/` (`window.log`, `window.clean.log`, `status.txt`, `retrieved-line.txt`, overlay, identity mtimes), `run-indexer-624-driver.sh` (reused) and `run-indexer-625-driver.sh`; `run-indexer-621`…`run-indexer-625` record the pre-corrective windows. The sanitized accepted record is committed as `docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt`.

## 4. Invariants

1. **No trial SSU2 fallback.** The trial destination's build submission and delivery must not use SSU2: build peers are live NTCP2 peers, dial candidates pass `admit_ntcp2_dial_target(record, true)`, a build requires `ntcp2_peer_link`, trial builds use `submit_ntcp2_only`, and trial delivery uses `deliver_ntcp2_only_with_ticket`; `deliver_dispatch_with_ticket_checked` refuses a non-NTCP2 transport. `deliver_inner`'s existing SSU2 fallback for other callers and its pinned tests are unchanged.
2. **Reference hybrid New Session.** A type-6 remote receives the application clove and the bundled LeaseSet2 DatabaseStore in the bound New Session; the classical path remains one application clove; no wire format, primitive, or crypto dependency changes. The removed `application_deferred` follow-up is not replaced by a second message.
3. **Bounded pending handshakes.** The 15-second establish timeout matches exact-pinned i2pd `SESSION_ESTABLISH_TIMEOUT`; expiry runs only on existing compose and reply-acceptance paths (no task, timer, or socket); capacity behaviour at the boundary remains tested; a pending handshake is dropped only after its establish window and all reply tags are released.
4. **No new authority.** No config key, log format beyond the sanitized observation fields, protocol, dependency, or `unsafe` code. `router.version` stays `0.9.62`; `specs/support.toml` advertised entries stay zero; `caps=f` stays refused; SAM/I2CP/console/service tunnels/transit stay off in the overlay; floodfill stays off locally.
5. **Public evidence only.** The pass requires a real remote page over a Streaming connection whose first hop is NTCP2; deterministic and loopback tests are not substituted; no local indexer, second router, hosted fixture, or clearnet fetch. Sanitized evidence only: no URL, full hash, host body, seed, address, or key.

## 5. Scope

### 5.1 In scope

- `crates/i2pr-daemon/src/router_i2np.rs`: `deliver_ntcp2_only_with_ticket` and its test.
- `crates/i2pr-daemon/src/exploratory_build.rs`: `submit_ntcp2_only`, `SubmitPathRoute`, NTCP2-only delivery selection; no change to `deliver_inner` or its callers.
- `crates/i2pr-daemon/src/trial_destination.rs`: build peer selection, NTCP2-link gate, dial candidate admissibility, NTCP2-only trial build/delivery, tests.
- `crates/i2pr-daemon/src/destination_streaming.rs`: sanitized indexer-page observation lines and cancellation break.
- `crates/i2pr-client/src/session.rs`: pending handshake timeout, expiry, reply-tag rollback.
- `crates/i2pr-client/src/routing.rs` and `crates/i2pr-client/src/streaming/local_delivery.rs`: hybrid bound New Session application clove; remove the deferred follow-up.
- `crates/i2pr-client/tests/plan126_trajectory.rs`, `plan127_trajectory.rs`, `plan124`/`plan129`–`plan132` updates; `crates/i2pr-daemon/tests/streaming_tunnel_external.rs` message-id literals.
- Sanitized evidence (`docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt`), public-trial README note, closure, registry/roadmap updates.

### 5.2 Out of scope

- Changing `deliver_inner`'s SSU2 fallback or dial-failure policy; changing SSU2-first delivery for other callers; new tasks, timers, sockets, or queues; protocol/wire changes; new crypto or dependencies; P-384/P-521/RSA verification; advertisement; changing `docs/operations/public-trial/i2pr.toml`, `scripts/check-public-join-indexer-page-evidence.sh`, the Plan 589 gate, Plan 591 retry, or Plan 597 shutdown; editing Plan 619/620/621 closures.
- Diagnosing the `i2p-projekt` NTCP2 SYN timeout: window 626 sent its SYN over NTCP2 and received no SYN-ACK before the 180-second deadline. It is recorded as an open observation with a named next bounded step, not a pass or a source defect.

### 5.3 Explicitly refused

- Counting loopback, local, or replay evidence as a public result; hosting an indexer; clearnet fetch; a second router; weakening a checker or gate; logging full destinations, hashes, URLs, keys, signatures, or payloads; claiming a page that was not retrieved; advertising or changing `router.version`/`caps`.

## 6. Required production changes

`i2pr-daemon` trial-destination/router-delivery/build-coordinator and indexer-page observation paths; `i2pr-client` session pending-handshake lifetime and hybrid bound New Session delivery. No wire/config/task/socket/dependency/unsafe change.

## 7. Work packages

1. **WP1 — NTCP2-only trial first hop.** Add `deliver_ntcp2_only_with_ticket`, use it in trial dispatch, restrict build selection to live NTCP2 peers and NTCP2-admissible dial candidates, require a live NTCP2 link before submitting, route trial builds through `submit_ntcp2_only`, and refuse any non-NTCP2 trial transport.
2. **WP2 — hybrid bound New Session and pending lifetime.** Bundle the application clove with the LeaseSet2 DatabaseStore in the bound New Session for a type-6 remote, remove the deferred follow-up, expire pending handshakes at 15 seconds on compose/reply acceptance, and roll back reply tags on a failed install.
3. **WP3 — indexer-page observability.** Log the sanitized SYN, SYN-ACK, request, refusal, and response-byte fields and break on cancellation.
4. **WP4 — deterministic tests.** Add the NTCP2-only delivery test, build-selection tests, pending-expiry test, hybrid application-clove test; update the removed-form tests and the bridge message-id literals; run focused suites and clippy.
5. **WP5 — bounded public window.** Run window 626 on identity `2ec1012d` and the unchanged committed trial file with the uncommitted overlay and outside-git seed; stop on a retrieved page, Plan 589 early stops, 480 seconds after the gate, or a typed rejection; sanitize, run the checker, verify identity mtimes and ports.
6. **WP6 — closure and handoff.** Commit the plan, code, tests, sanitized evidence, README note, closure, registry/roadmap updates; cite the companion Plan 621 commit.

## 8. Failure, cancellation, restart, and contention semantics

One process at a time; no second process on the same data directory; port 17654 free before and after. The bounded driver stops on a retrieved page, a Plan 589 early stop, 480 seconds after the gate, or a typed rejection; SIGTERM graceful shutdown follows Plan 597. A failed attempt closes blocked naming the first missing acceptance fact and its source owner rather than replaying unchanged inputs. A wrong-transport delivery is refused, not retried on SSU2; a pending handshake expires at the establish timeout and never pins a slot indefinitely; a tag-install failure rolls back all installed tags and returns the typed error. Cancellation of the fetch breaks the observation loop and leaves shutdown to the existing path.

## 9. Compatibility and migration

Additive internal behavior only: the classical ECIES path, Ed25519/SSU2/exploratory delivery, public API signatures, wire formats, configuration, and the committed trial file are unchanged. The pending handshake timeout is a new internal constant used only by the session manager; no existing counter, stage token, or log line is removed or renamed. No lockfile or dependency change. The existing external qualification remains env-gated `#[ignore]`; its message-id literals are corrected to satisfy the coordinator's distinct-id rule.

## 10. Required tests

- `cargo test --locked -p i2pr-daemon --lib trial_destination::tests -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --lib exploratory_build::tests -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --lib router_i2np::tests::deliver -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --test destination_tunnel_unit -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --test streaming_tunnel_external -- --test-threads=1` (the i2pd qualification is `#[ignore]` and is not claimed)
- `cargo test --locked -p i2pr-client --all-targets -- --test-threads=1`
- `cargo clippy --locked -p i2pr-daemon -p i2pr-client -p i2pr-crypto -p i2pr-netdb --all-targets --all-features -- -D warnings`
- `bash scripts/check-public-join-indexer-page-evidence.sh --self-test`

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib trial_destination::tests -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib exploratory_build::tests -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib router_i2np::tests::deliver -- --test-threads=1
cargo test --locked -p i2pr-daemon --test destination_tunnel_unit -- --test-threads=1
cargo test --locked -p i2pr-client --all-targets -- --test-threads=1
bash scripts/check-public-join-indexer-page-evidence.sh --self-test
bash scripts/check-public-join-indexer-page-evidence.sh docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt
```

Live run: unchanged `docs/operations/public-trial/i2pr.toml` plus the uncommitted overlay under `/home/sugarwookie/.local/share/i2pr-public-trial/` enabling exploration, the trial destination, and the two shipped subscriptions with the outside-git seed; one `target/debug/i2pr run --config <overlay>`; bounded driver stops on page, early stop, 480 seconds after the gate, or a typed rejection; sanitize; verify identity and ports.

## 12. Documentation

`plans/registry.md` (Plan 622 row; Plan 621 row updated by its own commit), `plans/subsystems/network-participation-roadmap.md` (§7 rows; §4/§8 narrative), `docs/operations/public-trial/README.md` (sanitized evidence note), `docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt`. No advertisement, support-inventory, README support, or operator-trial config change.

## 13. Acceptance criteria

1. No trial build or trial Streaming delivery can leave over SSU2; the NTCP2-only delivery refuses a peer with no live NTCP2 link and requests a bounded dial; `deliver_inner` fallback tests still pass.
2. Trial build peers are live NTCP2 peers only; an SSU2-only dial candidate is refused; a validated NTCP2 candidate is selected; a build waits for an NTCP2 link instead of submitting into an SSU2 session.
3. A type-6 remote receives the application clove inside the bound New Session with clove count 2 and B surfaces the payload without a second message; pending handshakes expire at 15 seconds and reply tags roll back on failed install.
4. All focused tests, clippy, formatting, and the plan checkers are green; no checker or gate is weakened.
5. Window 626 uses identity `2ec1012d` and the unchanged trial file; the Plan 589 gate opens; all trial sends and the retrieved page's first hop are NTCP2; the sanitized evidence passes `scripts/check-public-join-indexer-page-evidence.sh`; shutdown is clean; identity mtime is unchanged; ports are free.
6. The closure records the exact observed stages/fields, separates in-budget from drain counts, records the `i2p-projekt` SYN timeout as an open observation with a named next step, and names the shared evidence with Plan 621.

## 14. Stop conditions

A page is claimed from loopback/local/hosted/second-router/clearnet evidence; the committed trial file changes; a new task/timer/socket or wire change is added; a checker or gate is weakened; raw logs, destinations, hashes, URLs, keys, signatures, or payloads are committed; `caps=f`, `router.version`, or `specs/support.toml` changes; an orphan process remains.

## 15. Closure evidence required

`plans/closure/network-participation/622-status.md` with commits, requirement-to-evidence matrix, local/CI labels, exact commands and outcomes, sanitized observation fields (gate, lookups, tunnels, floodfills, trial sends by transport, page stages, validation rejections, shutdown), identity/ports, limitations, the `i2p-projekt` observation, registry/roadmap updates, and the shared-evidence note for Plan 621.

## 16. Handoff notes

Owners: `crates/i2pr-daemon/src/trial_destination.rs`, `router_i2np.rs`, `exploratory_build.rs`, `destination_streaming.rs`; `crates/i2pr-client/src/session.rs`, `routing.rs`, `streaming/local_delivery.rs`, and the listed tests. Use the existing typing and logging conventions; do not add a new logging facility, a new dependency, or `unsafe` code. Do not modify `scripts/check-public-join-indexer-page-evidence.sh`, the Plan 589 gate, Plan 591 retry, Plan 597 shutdown, the committed trial file, or Plan 619/620/621 closures. The next bounded step for `i2p-projekt` belongs to a successor plan if a source or measurement change is needed; do not repeat an identical window without new information.
