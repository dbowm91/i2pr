# Plan 619 — correct trial-destination build peer selection and delivery

**Status:** blocked — `blocked-page-not-retrieved`. Closure: `plans/closure/network-participation/619-status.md`. Corrective to blocked Plan 617. **Predecessor:** Plan 617 (retrieve a shipped indexer page after stock-compatible integration), closed blocked at `blocked-page-not-retrieved`; closure `plans/closure/network-participation/617-status.md` is authoritative and is not rewritten. **Successor to Plan 617:** this corrective plan.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-20.
**Depends on:** Plan 615 passed (direct exploratory DatabaseLookup and peer rotation, ADR 0052). Plan 589's public integration gate, Plan 591's dropped-tunnel retry, Plan 587's fetch/addressbook/streaming path and checker, Plan 526's live-only `C`, Plan 597's shutdown admission and ADR 0050's `R` gate remain in force. Plan 618 is an independent corrective and does not gate this plan.
**Posture:** Public I2P. One process at a time on unchanged identity `2ec1012d` and unchanged committed `docs/operations/public-trial/i2pr.toml`; no second router, hosted indexer, local fixture or clearnet fetch. Overlay and outside-git seed remain uncommitted; evidence is sanitized.

## 1. Objective

Correct the source-attributed cause of Plan 617's failure — the in-process trial destination never submitted a build on a live session — then run one bounded public indexer-page window and pass only with a real page retrieved over the router's own tunnel with NTCP2 as first hop.

1. **Decouple the build peer from the floodfill store/fetch pair.** `TrialDestinationRunner::try_begin_builds` must keep distinct store/fetch floodfill targets for publication/lookup, but choose its one-hop destination build peer (also the inbound gateway material) from authenticated live sessions and validated RouterInfo records, preferring live NTCP2 peers under ADR 0049, then other live session peers. A floodfill candidate with no live session must not be handed to `deliver_with_ticket` merely because it is in the routing table. Preserve the gateway semantics: the build peer used for the inbound gateway is the hash placed in the LeaseSet2 lease source.
2. **Bounded dial/wait and rotation.** When no live eligible build peer exists, request the existing bounded outbound dial seam for a selected validated candidate (store floodfill first) and wait for an authenticated session rather than submitting into `NoActiveSession`. Bound the wait, then rotate/skip that peer (`MAX_SKIPPED_BUILD_PEERS` bounded) so a dead or NTCP2-failed peer cannot pin selection. Do not open a new task/timer/socket/queue; reuse the existing dial-request queue and tick.
3. **Fresh wire/message IDs on every attempt.** A synchronous `SubmitResult::Rejected` / `Ok(false)` must not leave cached `TrialWireIds`; clear the direction's wire slot and allocate fresh receive/next/creator/terminal/outer IDs on the next attempt. Clear submitted flags for the rejected direction; preserve any direction that actually submitted. Never reuse a terminal/outer message ID or tunnel ID seen in a rejected attempt log.
4. **Regression tests.** Deterministic tests must prove: live NTCP2 peer outside the floodfill target list is selected for builds while store/fetch remain distinct floodfills; a peer with no validated record is refused; no live peer leads to a bounded dial request/retry rather than a rejected submit; rejected submits rotate/skip and mint fresh wire IDs; gateway lease source uses the selected build peer; existing trial/exploratory/router_i2np behavior and pinned tests remain green.
5. **One bounded public indexer window.** With Plan 618's gate code if present (or Plan 589's gate as already observed), run the unchanged trial identity/config using the uncommitted overlay that enables the two shipped subscriptions and the outside-git seed. Pass only when the existing `scripts/check-public-join-indexer-page-evidence.sh` accepts sanitized evidence with `tier=ntcp2-indexer`, `integration_gate=1`, `page_retrieved=1`, `http_status=200`, `first_hop_transport=ntcp2`, `indexer=notbob` or `indexer=i2p-projekt`, `entries>=1`, `body_bytes>=1`, an 8-character destination prefix, `sam_listener=0`, `i2cp_listener=0`, `floodfill_enabled=0`, `local_caps_f=0`, `published_lan_host=0`, `second_router=0`, `shutdown=1`, plus unchanged identity and free ports. Otherwise close blocked naming the first missing fact and source-attributed owner.

## 2. Why ready

Plan 617's closure identifies the exact source gap and preserves the fetch path/checker:

- `plans/closure/network-participation/617-status.md` records 366 in-budget trial-destination build attempts with `delivery_rejected`, every one `delivery_family="unobserved"` with empty `delivery_links`, while exploratory pairs built over live NTCP2 links. The trial destination selected floodfill targets using only `delivery.live_ntcp2_peers()`; none of those live peers were in the closest-floodfill target list, so `distinct_floodfill_pair` fell back to a non-live target and `submit_trial_build` synchronously delivered into `NoActiveSession`. `submit_trial_build` maps that `Ok(false)` to `TrialSubmit::NotSent`; `try_begin_builds` leaves cached wire IDs and retries the same peer, producing the repeated IDs observed in the log.
- `crates/i2pr-daemon/src/trial_destination.rs:434-523` shows the coupled selection/submission and `:1756-1850` the `Ok(false) -> false` mapping; `release_uninstalled_direction` only runs on coordinator outcomes, so immediate delivery rejection never rotates.
- `crates/i2pr-daemon/src/router_i2np.rs:2161-2181` already exposes `live_session_peers()` and `live_ntcp2_peers()`, and `:2123-2129` exposes the bounded `request_outbound_dial`; `exploratory_driver.rs:824-888` already proves live-NTCP2-first selection works for exploratory builds.
- The indexer fetch, addressbook and checker already exist and are preserved. No new protocol, destination path, checker, task, socket, dependency, configuration key or `unsafe` code is needed.

## 3. Current implementation evidence

- `crates/i2pr-daemon/src/trial_destination.rs`: fields and constructor :128-287; `apply_build_outcome`/`release_uninstalled_direction` :358-419; `wire_ids`/`try_begin_builds` :421-524; `try_publish` :526-659 (lease gateway uses `build_peer`); `distinct_floodfill_pair` :1669-1689; `allocate_trial_wire_ids` :1720-1736; `submit_trial_build`/`submit_exploratory_build` :1756-1851; tests :1877+.
- `crates/i2pr-daemon/src/exploratory_build.rs`: `submit_path` delivery and rejection logging :1990-2345; rejected submits return `SubmitResult::Rejected` without inserting pending IDs, so fresh trial wire IDs are safe and necessary.
- `crates/i2pr-daemon/src/router_i2np.rs`: `RouterDeliveryService::live_session_peers` :2161-2175, `live_ntcp2_peers` :2177-2181, `request_outbound_dial` :2123-2129; dial-failure semantics :2272-2288 and tests :5147-5275 remain pinned.
- `crates/i2pr-daemon/src/exploratory_driver.rs`: live NTCP2 selection :824-888 and version eligibility :908-925.
- `scripts/check-public-join-indexer-page-evidence.sh`: existing exact checker and self-tests; Plan 617 closure confirms it rejects `page_retrieved=0`, SSU2 first hop, `caps=f`, URLs, PEM, full hashes and non-routable host tokens.

## 4. Invariants

1. **Distinct roles.** Store and fetch floodfills remain distinct, version-gated floodfill targets; the build peer/inbound gateway may be any validated eligible live peer and is not required to be a floodfill target. Publication targets `store_floodfill`; lookup targets `fetch_floodfill`; LeaseSet2 lease source names the actual inbound gateway build peer and its gateway tunnel.
2. **Live-session proof.** A build is submitted only when the selected peer has an authenticated live session (prefer NTCP2). A no-session attempt is not submitted and does not count as a delivery failure; it requests bounded dial and/or waits/rotates within the existing tick. No loopback/test peer is selected in the public lane.
3. **Bounded rotation and fresh IDs.** At most `MAX_SKIPPED_BUILD_PEERS` skipped build peers; each failed/rejected attempt clears the direction's cached wire IDs and submitted flag; next attempt mints unused IDs. No retry uses the same message/tunnel IDs as a rejected attempt.
4. **Preserved APIs and semantics.** Existing `RouterDeliveryService` dial-failure/wait/SSU2-fallback tests unchanged; exploratory driver, Plan 589/591/597 gates, Plan 526 `C`, ADR 0050 `R` gate, `caps=f` refusal, `router.version=0.9.62`, zero advertised support entries, and committed trial file unchanged.
5. **Public evidence only.** The pass requires a real remote page over a Streaming connection with NTCP2 first hop; loopback or deterministic tests are not substituted. No hosted indexer/local fixture/clearnet fetch. Sanitized evidence only; no URL, full hash, host body, seed, address or key.

## 5. Scope

### 5.1 In scope

- `crates/i2pr-daemon/src/trial_destination.rs` build-peer selection, decoupled floodfill pair, bounded dial/wait/rotation, wire-ID clearing/fresh allocation, lease gateway consistency, tests.
- Possibly narrow helper exposure in `router_i2np.rs` only if needed to read live session peers/dial-request result; no behavior change to existing delivery/dial semantics.
- Trial driver/overlay outside git and one bounded public indexer run; sanitized evidence and closure.
- Documentation/plan/registry/roadmap updates describing the corrected selection.

### 5.2 Out of scope

- Changing RouterDeliveryService dial-failure policy, SSU2 dialing/task timers, peer-test, integration gate thresholds, protocol codecs, Streaming wire behavior, indexer checker, addressbook seed format, or Plan 587's fetch code.
- Plan 614 `B` publication, new configuration keys, capabilities, advertisement, dependencies, or `unsafe`.

### 5.3 Explicitly refused

- Submitting builds into `NoActiveSession` and calling that a retry; counting deterministic/loopback pages as public evidence; hosting the indexer locally; fetching the page over clearnet; adding a new task/timer/socket/queue; lowering gate or checker criteria; editing Plan 617's closure; reusing message IDs/tunnel IDs from rejected attempts.

## 6. Required production changes

Only `crates/i2pr-daemon/src/trial_destination.rs` (and a narrow read-only helper exposure if required) for live build peer selection, decoupled floodfill pair, bounded dial/wait/rotation, and wire-ID clearing/fresh allocation. No wire/config/task/socket/dependency/unsafe change.

## 7. Work packages

1. **WP1 — build peer selection and decoupled roles.** Add a helper that chooses the build peer from live session peers (NTCP2 first), validated records and version eligibility, excluding skipped/failed peers; keep distinct floodfill pair selection separate. Add unit tests with a live non-floodfill peer and a non-live floodfill target; assert build peer is live while store/fetch remain distinct floodfills, and assert non-validated peer refusal.
2. **WP2 — bounded dial/wait/rotation and wire IDs.** When no live peer exists, call `request_outbound_dial` on a validated candidate and wait/retry on the existing tick; bound wait then skip/rotate. On synchronous `Ok(false)`/`Rejected`, clear the direction's wire slot/submitted flag and skip a no-session peer when neither direction submitted; ensure next IDs are new. Add regression tests.
3. **WP3 — gateway/lease consistency.** Verify the selected build peer is the inbound gateway and LeaseSet2 lease source; publication still targets `store_floodfill` and lookup `fetch_floodfill`. Add test or assertion.
4. **WP4 — focused verification.** Run trial_destination/exploratory_build/router_i2np tests, workspace checks, clippy/docs and all floor checkers.
5. **WP5 — public indexer window.** Build binary; verify overlay/seed outside git and identity mtime; start one process on unchanged config with uncommitted overlay; wait for Plan 589 gate and retrieve a real indexer page over NTCP2-first Streaming; stop cleanly; sanitize evidence; run existing checker; close passed or blocked naming first missing fact/owner.
6. **WP6 — closure and handoff.** Write closure record with matrix/commands/evidence, update registry/roadmap/docs, run focused commit(s).

## 8. Failure, cancellation, restart and contention semantics

One process at a time; port 17654 free before/after; stop at gate early stops or 480s after gate with no page; SIGTERM graceful shutdown up to existing allowance; identity mtime unchanged; no second process on same data dir. A failed attempt closes blocked naming missing fact/owner rather than replaying unchanged inputs or adding machinery. Cancellation/shutdown follows Plan 597.

## 9. Compatibility and migration

No wire/config compatibility change; committed trial file unchanged; existing trial destination wire IDs/roles remain internal. Existing tests pinning RouterDeliveryService behavior remain unchanged.

## 10. Required tests

- `cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --lib exploratory_build -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --lib router_i2np -- --test-threads=1` (or focused router delivery tests)
- `cargo test --locked -p i2pr-daemon --lib traffic` equivalents as existing; `bash scripts/check-public-join-indexer-page-evidence.sh --self-test`
- Routine floor per `AGENTS.md`.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib exploratory_build -- --test-threads=1
bash scripts/check-public-join-indexer-page-evidence.sh --self-test
```

Live run: unchanged trial config + uncommitted overlay under `/home/sugarwookie/.local/share/i2pr-public-trial/` enabling exploration, trial destination and the two shipped subscriptions with outside-git seed; one `target/debug/i2pr run --config <overlay>`; bounded driver stops on first page or 480s after gate; sanitize log.

## 12. Documentation

Update registry/roadmap, trial README if behavior description changes, daemon architecture trial-destination note, closure record. No advertisement.

## 13. Acceptance criteria

Source tests pass (live build peer selected, non-live fallback refused/waits, distinct floodfills, fresh IDs on rejection, gateway consistency). Public indexer evidence accepted by `check-public-join-indexer-page-evidence.sh` with `tier=ntcp2-indexer`, `integration_gate=1`, `page_retrieved=1`, `http_status=200`, `first_hop_transport=ntcp2`, `indexer=notbob` or `indexer=i2p-projekt`, `entries>=1`, `body_bytes>=1`, `destination_prefix`, zero listeners/floodfill/caps=f/published LAN/second router, `shutdown=1`, unchanged identity `2ec1012d`, free ports. If missing, close blocked naming first missing fact and source owner.

## 14. Stop conditions

No live-session build delivery; loopback substitution; hosted/local indexer; clearnet fetch; lowered gate/checker; changed committed trial file; new task/timer/socket/queue or dependency; edited historical closure; secret/raw hash/URL/seed committed; `caps=f`/`router.version`/advertisement change; orphan process.

## 15. Closure evidence required

Closure under `plans/closure/network-participation/619-status.md` with requirement matrix, exact commands/results, sanitized public evidence counts/fields, driver status, identity mtime/prefix, clean shutdown/ports, limitations and registry/roadmap updates.

## 16. Handoff notes

Owner: `crates/i2pr-daemon/src/trial_destination.rs`. Reuse `RouterDeliveryService::live_session_peers`, `live_ntcp2_peers`, `request_outbound_dial`, `distinct_floodfill_pair`, and `ExploratoryDriver::live_ntcp2_build_peer` behavior as reference. Do not touch Plan 617's closure or Plan 587's checker/fetch contract.
