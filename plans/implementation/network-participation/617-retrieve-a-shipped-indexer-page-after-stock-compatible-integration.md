# Plan 617 — retrieve a shipped indexer page after stock-compatible integration

**Status:** blocked — `blocked-page-not-retrieved`. Closure: `plans/closure/network-participation/617-status.md`. **Predecessor:** blocked Plan 587 (a shipped indexer page, retrieved from inside I2P); this plan is its registered successor/corrective. **Successor:** none.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-18.
**Depends on:** Plan 615's direct-lookup ADR must be accepted and Plan 615 must close passed before this plan runs; it supplies the direct exploratory DatabaseLookup and bounded peer rotation for the no-reply-path case that Plan 587 lacked. Plan 589's integration gate and Plan 591's dropped-tunnel retry remain in force. Plan 587's implementation and checker remain the fetch owner and are not rewritten. Plans 613, 614 and 616 are independent registered plans and are not causal prerequisites of this plan. Plan 502's transit-owner closure, Plan 597's shutdown refusal, Plan 604's classed install/ADR 0050 `R` gate and Plan 612's checked send are unchanged.
**Posture:** Public I2P. One process at a time on the unchanged public-trial identity; no second router, no hosted indexer, no local fixture as the live peer. The indexer is a destination already published on the network. No `caps=f`, no floodfill, no support-surface advertisement and no `router.version` change.

## 1. Objective

After Plan 615's ADR is accepted and Plan 615 closes passed, run **one bounded public-trial window** on the unchanged identity `2ec1012d` and the unchanged committed `docs/operations/public-trial/i2pr.toml`, using the already-shipped Plan 587 address-book, destination-streaming and indexer-page code and the existing checker. The window must:

1. **Resolve and fetch a shipped subscription over our own tunnel.** Enable the address book in an uncommitted overlay derived from the committed trial file, configure the two subscriptions Java I2P 2.13.0 ships (`notbob.i2p` and `i2p-projekt.i2p`, as `http://i2p-projekt.i2p/hosts.txt` and `http://notbob.i2p/hosts.txt`), and seed only those hostnames from a file outside git. Attempt the shipped destination(s), and retrieve the hosts page through a Streaming connection whose first hop is NTCP2.
2. **Require a streamable LeaseSet2 and the integration gate.** Before the first indexer lookup, the existing Plan 589 gate must hold in this process (`indexer_integration_ready`: the loaded identity matches, the cache reloaded, exploratory tunnel(s) are installed and at least three post-baseline floodfills were stored). The destination LeaseSet used for the page must be a streamable LeaseSet2; ElGamal/classic LeaseSet Streaming, offline-signed Streaming and new Streaming wire changes are out of scope. If only a classic/ElGamal LeaseSet or a non-streamable form is available, close blocked naming that missing fact; do not pass on it.
3. **Pass only with a real page over our tunnel.** The pass is one HTTP 200 body containing at least one valid hosts line, produced by an origin-form GET on a Streaming connection to the resolved destination, with NTCP2 as the first hop. The existing checker `scripts/check-public-join-indexer-page-evidence.sh` must accept the sanitized evidence file with all of its required tokens: `tier=ntcp2-indexer`, `integration_gate=1`, `page_retrieved=1`, `http_status=200`, `first_hop_transport=ntcp2`, `indexer=notbob` or `indexer=i2p-projekt`, `entries>=1`, `body_bytes>=1`, `destination_prefix=[0-9a-f]{8}`, `sam_listener=0`, `i2cp_listener=0`, `floodfill_enabled=0`, `local_caps_f=0`, `published_lan_host=0`, `second_router=0` and `shutdown=1`. It must reject SSU2 first hop, `page_retrieved=0`, `caps=f`, a URL, PEM material, a full hash and non-routable host tokens.
4. **Name the causal delta and use no new production code.** Plan 587 closed blocked because public-peer build responsiveness inside the Plan 589 window did not arrive (`86 no-reply-path` refusals, zero exploratory lookups sent, gate never opened). Plan 617 is not an unchanged replay: the causal delta is Plan 615's accepted direct typed `DatabaseLookup`/peer rotation for the `NoActiveSession`/no-reply-path case, which removes the no-reply-path refusal that stopped Plan 587. Plans 613, 614 and 616 are independent and not causal prerequisites. Plan 617 expects **no new production code** because the Plan 587 fetch/address-book/destination-streaming path and checker already exist; any source defect is a stop and is attributed, not patched here.
5. **Keep the window and the evidence bounded and honest.** One public-trial process, one destination/stream at a time, both shipped indexers attempted sequentially, the first valid page ends the attempt. The committed trial file stays unchanged; the overlay and seed stay uncommitted/outside git; the identity stays `2ec1012d`; ports are free after clean shutdown. Evidence is sanitized to counts, tokens, booleans, event times and an 8-character destination prefix; no URL, full hash, hosts body, seed, host address or key appears. Nothing is advertised and no support claim is raised.

## 2. Why ready

This plan is registered but **not ready to run** until Plan 615's direct-lookup ADR is accepted and Plan 615 closes passed. Its remaining work is a live trial of existing code, not new design:

1. **Plan 587's fetch and checker already exist and are preserved.** `crates/i2pr-daemon/src/destination_streaming.rs:318` is `run_indexer_page` and `:470–475` logs the sanitized page-retrieved line; `crates/i2pr-daemon/src/indexer_page.rs:235–250` emits `page_retrieved=1`, the HTTP status, body bytes, entries, indexer token, 8-character destination prefix and `first_hop_transport`; `crates/i2pr-daemon/src/trial_destination.rs:922` resolves the configured subscription targets and `:1345` drives `run_indexer_page`. `crates/i2pr-daemon/src/addressbook.rs:246–270` installs the seed only for configured subscription hostnames.
2. **The gate and retry authorities are already closed.** `crates/i2pr-daemon/src/ssu2_supervision.rs:93` `indexer_integration_ready` requires an inbound and outbound exploratory tunnel, a captured baseline and `integration_growth() >= 3`. Plan 589 passed and remains authoritative; Plan 591 passed and makes one dropped tunnel retry within the existing budget. Plan 587's closure proves the same fetch path reached only the early integration stop because the public-peer pair did not complete; no local source defect was proven.
3. **The checker is already shipped and exact.** `scripts/check-public-join-indexer-page-evidence.sh:28–63` requires the tokens in `1` and rejects SSU2 first hop, missed page, `caps=f`, URL/PEM/full hash and non-routable host tokens; `:67–123` self-tests both indexer tokens and the rejection cases. No checker change is needed.
4. **The committed trial defaults stay off.** `docs/operations/public-trial/i2pr.toml` keeps `[floodfill]` off, both `publish_bound_address` keys false and the address book default-off; subscriptions, the seed and the trial run belong only in an uncommitted overlay under the run directory, with the seed outside git.
5. **The causal delta is concrete.** Plan 587 closed with zero exploratory lookups sent and 86 `no-reply-path` refusals; Plan 615 changes the reply-path setup/direct-lookup behavior and peer rotation, and its accepted ADR is the causal prerequisite. Plans 613, 614 and 616 are independent and do not address the Plan 587 refusal. Plan 617 therefore names a changed source condition rather than repeating the unchanged 2026-12-14 attempt. It creates no code; it runs one bounded window after Plan 615's ADR/closure and records the result.
6. **No new mechanism or advertisement is needed.** The address book, destination streaming, indexer-page log, existing checker, Plan 589 gate, Plan 591 retry, existing public-trial data directory and committed trial file are sufficient. No new task, timer, socket, dependency, config key, Streaming wire change, second router or hosted indexer is required.

The only blocker is Plan 615's accepted direct-lookup ADR and closure. Until Plan 615 closes passed, this plan stays blocked and no live window is authorized.

## 3. Current implementation evidence

- Plan 587's closure (`plans/closure/network-participation/587-status.md`) records the valid 2026-12-14 attempt on identity `2ec1012d`: 802-record baseline, one outbound exploratory tunnel, zero inbound tunnels before the stop, 86 `no-reply-path` refusals, zero exploratory lookups sent, zero new floodfills, gate never opened, `page_retrieved=0`, post-signal pair/lookups excluded, clean shutdown at 23:01:08Z with 802 records, identity unchanged and ports free. The missing prerequisite was public-peer build responsiveness inside the Plan 589 window; no source defect was proven and no unchanged replay was authorized.
- `crates/i2pr-daemon/src/destination_streaming.rs:318–475` — `run_indexer_page` and its `log_indexer_page_retrieved` call; `crates/i2pr-daemon/src/indexer_page.rs:235–250` — the sanitized page log fields; `crates/i2pr-daemon/src/trial_destination.rs:922,1345` — configured target resolution and fetch driver; `crates/i2pr-daemon/src/addressbook.rs:246–270` — seed installation limited to configured subscriptions.
- `crates/i2pr-daemon/src/ssu2_supervision.rs:93` — `indexer_integration_ready` (both exploratory directions, baseline captured, growth at least 3); `scripts/check-public-join-indexer-page-evidence.sh:28–123` — required tokens and rejection self-tests; `docs/operations/public-trial/i2pr.toml` — floodfill off and `publish_bound_address = false`; the address book remains off unless an overlay enables it.
- Plan 589 and Plan 591 closures are passed authorities; Plan 584/586/590/591/596/597 and Plans 613, 614 and 616 remain independent registered plans, not prerequisites. Plan 587's implementation/checker is not rewritten by this plan.
- Plan 615 is registered at this date and blocked on its direct-lookup ADR (`blocked-direct-lookup-adr`); its closure does not yet exist. This plan's registration therefore records the dependency, not a run.

## 4. Invariants

1. **Prerequisites first.** No live window starts until Plan 615's direct-lookup ADR is accepted and Plan 615 closes passed, and its closure record exists. Plan 617 does not implement, repair or reopen Plan 615's code. If Plan 615 remains blocked, this plan stays blocked at `blocked-plan615`.
2. **One unchanged public identity and trial file.** The process uses identity `2ec1012d` from the public-trial data directory and an uncommitted overlay derived from the committed `docs/operations/public-trial/i2pr.toml`. The committed trial file, identity, ports and historical closure records are unchanged. The overlay and seed stay outside git; the seed carries only the two shipped hostnames and is not a hosts-file copy.
3. **Shipped subscriptions and one page.** The overlay enables the address book with the two Java I2P 2.13.0 subscriptions (`http://i2p-projekt.i2p/hosts.txt` and `http://notbob.i2p/hosts.txt`). Both are attempted sequentially; the first HTTP 200 body with at least one valid hosts line ends the attempt and names `indexer=notbob` or `indexer=i2p-projekt`. The library hardcodes neither URL nor destination.
4. **Through our tunnel, streamable LeaseSet2, NTCP2 first hop.** The request is an origin-form GET on a Streaming connection to the resolved destination; its first hop is NTCP2. The destination LeaseSet must be a streamable LeaseSet2; ElGamal/classic LeaseSet Streaming and offline-signed Streaming are not a pass. A direct clearnet socket, resolver, HTTP proxy to the indexer, SSU2 first hop, local fixture or hosted indexer is not a pass. No Streaming wire change is made.
5. **Plan 589 gate before lookup.** Before the first indexer lookup, `indexer_integration_ready` must hold in this process: identity loaded, cache reloaded, both exploratory directions/tunnel present and at least three new floodfills stored. Plan 589's early stops apply from process start; a completed walk before the gate is not `page-not-retrieved` and post-signal events are excluded. Plan 591's one-drop retry budget applies inside the fetch.
6. **Bounded book and bounded window.** At most 1000 valid hosts lines are ingested. One destination/stream at a time; one process; one bounded public-trial window per closure; no second router, no pool resize, no unchanged replay. The committed trial file keeps the address book off by default.
7. **Exact checker, sanitized evidence.** The pass evidence must satisfy `scripts/check-public-join-indexer-page-evidence.sh` with `tier=ntcp2-indexer`, `integration_gate=1`, `page_retrieved=1`, `http_status=200`, `first_hop_transport=ntcp2`, `indexer` in `notbob`/`i2p-projekt`, `entries>=1`, `body_bytes>=1`, `destination_prefix=[0-9a-f]{8}`, `sam_listener=0`, `i2cp_listener=0`, `floodfill_enabled=0`, `local_caps_f=0`, `published_lan_host=0`, `second_router=0` and `shutdown=1`. It must not contain a URL, PEM material, a full hash or a non-routable host token. Evidence names the streamable LeaseSet2/NTCP2 gate and the first missing fact on a blocked close; no raw log, hosts body, seed or key is committed.
8. **No production change and no advertisement.** Plan 617 expects zero production code, zero checker change and zero Streaming wire change; it runs the already-shipped Plan 587 code and checker. It adds no task, timer, socket, dependency, config key or `unsafe` code. No `caps=f`, no floodfill, no support-surface advertisement, no published LAN host and `router.version` stays `0.9.62`. Transit stays off on this page-fetching process; Plan 616 is independent and is not exercised here.

## 5. Scope

### 5.1 In scope

- Verifying Plan 615's accepted direct-lookup ADR and closure record.
- Re-running the existing Plan 587 deterministic indexer tests and checker self-test.
- Preparing an uncommitted overlay from the committed trial file with the address book enabled, the two shipped subscriptions, a seed file outside git, exploration on, floodfill/`caps=f`/transit off and the existing destination fetch enabled.
- One public-trial process using `target/debug/i2pr check-config` and `run` on that overlay, on identity `2ec1012d`, with clean shutdown and free ports.
- Requiring the Plan 589 integration gate before the first indexer lookup and a streamable LeaseSet2 plus NTCP2 first hop for the page.
- Capturing a sanitized evidence file, running the existing checker, and writing the pass or blocked closure with the first missing acceptance fact and source owner.

### 5.2 Out of scope

- Implementing or changing Plan 615; any direct-DatabaseLookup or peer-rotation code. Plans 613, 614 and 616 remain independent and out of scope.
- New production code, a new checker or evidence field, a new driver script, a new Streaming wire feature or an offline-signed Streaming path.
- ElGamal/classic LeaseSet Streaming as a pass; the pass requires a streamable LeaseSet2.
- Hosting an indexer, starting a second router, starting i2pd/Java I2P, seeding a second store or using a local fixture as the live peer.
- A clearnet copy, HTTP proxy, DNS/clearnet resolver, `stats.i2p` fetch, outproxy or direct socket as the page source.
- Floodfill, `caps=f`, transit participation on this process, a published LAN host, support-surface advertisement, `router.version` change or historical closure rewrite.

### 5.3 Explicitly refused

- Running before Plan 615's direct-lookup ADR is accepted and Plan 615 closes passed, or calling Plan 587's blocked attempt an unchanged replay/pass.
- Editing the committed trial file, changing identity `2ec1012d`, committing the seed, vendoring the pinned hosts file or hardcoding a destination hash/URL in a crate/fixture.
- Treating a classic/ElGamal LeaseSet, an offline-signed Streaming path, an SSU2 first hop, a pre-gate lookup, a post-signal event, a seed-only response or a clearnet/proxy copy as a retrieved page.
- Hosting an indexer or starting a second router to make the page answer; weakening the loopback service-tunnel refusal or Plan 589's gate.
- Enabling `caps=f`/floodfill/transit, publishing a LAN host, adding production code/Streaming changes to force a pass, or weakening the checker/evidence sanitization.

## 6. Required production changes

**None planned.** Plan 587 already ships the address-book subscription/seed path, `run_indexer_page`, `trial_destination`, the `indexer_integration_ready` gate, the sanitized page log and `scripts/check-public-join-indexer-page-evidence.sh`. Plan 617 is a live-trial and closure plan; it must not add production code, change the checker or alter Streaming.

If the live window fails, close it blocked with the first missing acceptance fact and the source-attributed owner. Do not repair upstream Plan 615, add a local indexer, lower the Plan 589 gate or write a clearnet fetch in this plan. A proven source defect is a stop condition and belongs to a separate plan-of-record.

## 7. Ordered work packages

1. **WP0 — verify prerequisites.** Confirm Plan 615's direct-lookup ADR is accepted and Plan 615 closed passed, link its closure, and confirm Plan 587's fetch/checker and Plan 589/591 authorities remain unchanged. If Plan 615 is blocked, stop: no live run.
2. **WP1 — deterministic preflight.** Run the existing Plan 587 tests and checker self-test; verify the committed trial file and identity are unchanged, the address book is default-off, and the existing checker still rejects SSU2/`page_retrieved=0`/`caps=f`/URL/PEM/full hash/non-routable tokens. No production edit.
3. **WP2 — prepare the uncommitted overlay.** Under a fresh run directory, derive an overlay from the committed trial file; enable the address book, the two shipped subscriptions, the outside-git seed matching only those hostnames and exploration; keep floodfill/`caps=f`/publish-bound-address/transit off and SAM/I2CP/console/service tunnels off. Run `check-config` against the overlay; keep the overlay and seed uncommitted and outside git.
4. **WP3 — one bounded public window.** Run one `target/debug/i2pr run --config` process on identity `2ec1012d`. Wait for the Plan 589 `indexer_integration_ready` gate before the first indexer lookup; attempt both shipped subscriptions sequentially; stop after the first valid page, the early stop, the deadline or a blocked acceptance fact. Capture the sanitized logs, clean shutdown and free ports; exclude post-signal events.
5. **WP4 — sanitize and check.** Produce the evidence file with the exact checker tokens and the streamable-LeaseSet2/NTCP2 first-hop note; run `scripts/check-public-join-indexer-page-evidence.sh`. If it passes, record the pass and the indexer token. If blocked, name the first missing acceptance fact and owner; do not add a local indexer, clearnet fetch or unchanged replay.
6. **WP5 — closure and records.** Write `plans/closure/network-participation/617-status.md` with the prerequisite links, causal delta from Plan 587, requirement-to-evidence matrix, exact commands/results, local-versus-CI truth and sanitized evidence link; update the registry and roadmap. Do not edit Plan 587, Plan 589, Plan 591 or any historical closure.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A blocked Plan 615 is no run. A Plan 589 early stop is `not-integrating`, not `page-not-retrieved`. A missing streamable LeaseSet2, a classic/ElGamal-only destination, an SSU2 first hop, a first lookup before the gate, a non-NTCP2 hop, a non-200 response, an empty/invalid hosts line, a seed-only result, a clearnet/proxy source or a failed checker is a blocked close naming the exact missing acceptance fact and the source-attributed owner. A dropped tunnel inside Plan 591's budget is retried; the fourth drop or the deadline ends the attempt. No failure authorizes hosting the indexer, starting a second router, lowering the gate or fetching on the clearnet.

**Cancellation.** Shutdown aborts the stream; bytes or tunnel/lookup lines that arrive after the stop request, graceful marker or cancel are excluded. Post-signal events never count as page evidence or as a fresh attempt. A cancellation does not produce `page_retrieved=1`.

**Restart.** One process per attempt and one bounded window per closure. The indexer is not restarted by this router. A restart after a failed/blocked attempt is not an identical replay: a new run needs a fresh causal delta or changed external condition and a new plan/closure authorization; the old overlay/seed is not silently reused as evidence. Identity and the committed trial file stay unchanged across attempts.

**Contention.** One destination, one stream at a time; both shipped indexers are attempted sequentially and a quiet indexer is skipped. The process does not resize the pool, start a second router/indexer, run transit/floodfill or open SAM/I2CP/console/service tunnels. The existing Plan 589 gate controls when the lookup may start; the existing Plan 591 retry controls a dropped tunnel; no new lock, task, timer or socket is added.

## 9. Compatibility and migration

No wiring, Streaming, RouterInfo, LeaseSet2, SAM, I2CP or configuration schema change; the committed trial file stays unchanged and leaves the address book off. An empty subscription list preserves the current trial and opens no indexer stream. The live window uses the existing Plan 587 code/checker and the existing Plan 589/591 authorities; only an uncommitted overlay and outside-git seed are added for the run. A classic/ElGamal or offline-signed LeaseSet is not migrated or accepted as a pass; the required form is a streamable LeaseSet2. A pass or blocked close does not alter Plan 587's historical record or advertise support. No support inventory entry, `caps=f` or `router.version` change.

## 10. Required tests

- **Existing deterministic suites:** `indexer_page`, `indexer_seed` and `addressbook_subscriptions_require` pass unchanged; the checker self-test accepts both `notbob` and `i2p-projekt` and rejects a closed gate, zero entries, SSU2 first hop, missing shutdown and a URL.
- **Preflight:** the committed trial file and identity are unchanged; the address book is default-off; an overlay with subscriptions but a disabled book is refused; a non-`.i2p`/non-`http(s)` subscription is refused; a seed with no matching subscription is not installed; the overlay contains the two shipped subscriptions and the outside-git seed only; `check-config` succeeds before `run`.
- **Live acceptance:** Plan 589 gate holds before the first indexer lookup; both shipped destinations are attempted sequentially; the first HTTP 200 page with at least one valid hosts line ends the attempt; the evidence has `tier=ntcp2-indexer`, `integration_gate=1`, `page_retrieved=1`, `http_status=200`, `first_hop_transport=ntcp2`, an indexer token, `entries>=1`, `body_bytes>=1`, an 8-character destination prefix, all posture bits and `shutdown=1`; the streamable-LeaseSet2/NTCP2 first-hop note is recorded.
- **Rejections:** no pass for a pre-gate lookup, SSU2 first hop, classic/ElGamal/offline-signed LeaseSet, `page_retrieved=0`, `caps=f`, floodfill, published LAN host, second router, SAM/I2CP listener, uncleaned shutdown, URL/PEM/full hash/non-routable host token, seed-only/clearnet/proxy copy or post-signal event.
- **Static:** `cargo fmt --all --check`; `python3 scripts/check-doc-paths.py`; `python3 scripts/check-comment-hygiene.py`; and the existing checker self-test. No production Rust code is changed, so no wider floor is claimed by this plan.

## 11. Verification commands

Deterministic preflight:

```text
cargo test --locked -p i2pr-daemon --lib indexer_page -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib indexer_seed -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib addressbook_subscriptions_require -- --test-threads=1
bash scripts/check-public-join-indexer-page-evidence.sh --self-test
cargo build --locked -p i2pr-daemon --bin i2pr
```

One manual public-trial process after Plan 615's ADR/closure, with an uncommitted overlay derived from the unchanged committed trial file and a seed outside git:

```text
RUN_DIR=/home/sugarwookie/.local/share/i2pr-public-trial/run-indexer-617
SEED_FILE=/home/sugarwookie/.local/share/i2pr-public-trial/indexer-seed-617.txt
target/debug/i2pr check-config --config "$RUN_DIR/i2pr-overlay.toml"
target/debug/i2pr run --config "$RUN_DIR/i2pr-overlay.toml"
bash scripts/check-public-join-indexer-page-evidence.sh "$RUN_DIR/indexer-page-evidence.txt"
```

The overlay enables the address book with `http://i2p-projekt.i2p/hosts.txt` and `http://notbob.i2p/hosts.txt`, points at the outside-git seed, enables the trial destination and exploration, and leaves floodfill, both `publish_bound_address` keys, `ssu2.advertise`, `caps=f`, transit, SAM, I2CP, the console and service tunnels off. The overlay and seed stay uncommitted; the committed trial file stays byte-identical. Run one process, wait for the Plan 589 gate, stop after the first valid page or blocked acceptance fact, record clean shutdown and free ports, and exclude post-signal events. No second router or local indexer is started.

## 12. Documentation

- Update `docs/operations/public-trial/README.md` only for the successor run recipe: the committed trial file leaves the address book off; an overlay names the two shipped hosts and a seed file outside git; the run requires Plan 615's accepted ADR/closure, a streamable LeaseSet2 and NTCP2 first hop, and the existing checker. Do not mirror plan status or advertise support.
- The tooling inventory already carries the checker from Plan 587; no new checker/inventory entry or support-surface advertisement is added. Keep `specs/support.toml` advertised entries at zero and `router.version` at `0.9.62`.
- On closure, update this plan's status, `plans/registry.md` and `plans/subsystems/network-participation-roadmap.md`, and write `plans/closure/network-participation/617-status.md`. Do not edit Plan 587, Plan 589, Plan 591, Plan 615 or any historical closure.

## 13. Acceptance criteria

- Plan 615's direct-lookup ADR is accepted and Plan 615 is closed passed with its closure linked; Plan 617 is not run before it closes. The causal delta from Plan 587 (Plan 615's direct typed DatabaseLookup/peer rotation) is recorded; this is not an unchanged replay.
- One public-trial process uses unchanged identity `2ec1012d` and an uncommitted overlay derived from the unchanged committed `docs/operations/public-trial/i2pr.toml`; the seed is outside git and carries only the shipped hostnames; the overlay enables the address book with the two shipped subscriptions and exploration, and keeps floodfill, `caps=f`, published LAN host, transit, SAM, I2CP, console and service tunnels off. Clean shutdown leaves ports free.
- The Plan 589 `indexer_integration_ready` gate holds before the first indexer lookup; the fetch uses a streamable LeaseSet2 and an NTCP2 first hop; the page is an HTTP 200 with at least one valid hosts line over our tunnel, is not a seed/clearnet/proxy/local-indexer copy and the book is bounded to 1000 lines.
- The sanitized evidence passes `scripts/check-public-join-indexer-page-evidence.sh` with `tier=ntcp2-indexer`, `integration_gate=1`, `page_retrieved=1`, `http_status=200`, `first_hop_transport=ntcp2`, `indexer=notbob`/`i2p-projekt`, `entries>=1`, `body_bytes>=1`, an 8-character destination prefix, all posture bits and `shutdown=1`; it contains no URL, PEM material, full hash, hosts body, seed, host address or key.
- No new production code, checker change, Streaming wire change or upstream Plan 615 code; no second router, hosted indexer, seeded store, `caps=f`/floodfill/transit or support advertisement; `router.version` stays `0.9.62`; Plan 587/589/591 and historical closures are unchanged.
- The existing deterministic tests and checker self-test pass; the pass/blocked closure names the indexer token or the first missing acceptance fact and source-attributed owner; a blocked close does not add a local-indexer or clearnet remedy.

## 14. Stop conditions

- Plan 615 remains blocked or fails to close passed; its accepted direct-lookup ADR/closure is missing; or the run would repeat Plan 587 unchanged without the named causal delta.
- The identity `2ec1012d`, committed trial file, ports or historical closures would change; the seed would enter git; a destination/URL would be hardcoded; a second router, hosted indexer or local fixture would answer; or the service-tunnel loopback refusal would be weakened.
- The first indexer lookup would start before the Plan 589 gate holds; a classic/ElGamal or offline-signed LeaseSet, an SSU2 first hop, a pre-gate/post-signal event, a seed-only/clearnet/proxy copy or a non-200/empty page would be called a pass.
- Transit/`caps=f`/floodfill/published LAN host/SAM/I2CP listener/console/service tunnel would be enabled on this process; support-surface advertisement would rise; `router.version` would change.
- The evidence would contain a URL, PEM material, full hash, hosts body, seed, host address or key; the checker would be weakened; or a production code/Streaming wire/upstream Plan 615 change would be required to pass. A proven source defect stops the plan and is attributed, not patched here.
- A second process, restart loop, unchanged replay, clearnet fetch or local indexer would be used as the remedy; a historical closure/authority/pin would be rewritten.

## 15. Closure evidence required

- `plans/closure/network-participation/617-status.md` with links to Plan 615's accepted ADR/closure, Plan 587's blocked closure, Plan 589/591 authorities, the causal-delta statement, requirement-to-evidence matrix, exact commands/results, local-versus-CI truth and the sanitized evidence-file link under `docs/operations/public-trial/`.
- The evidence file must pass `scripts/check-public-join-indexer-page-evidence.sh` and carry the exact `1` tokens, the indexer token (`notbob` or `i2p-projekt`), the 8-character destination prefix, `entries>=1`, `body_bytes>=1`, the streamable-LeaseSet2 and NTCP2 first-hop note, gate timing, identity `2ec1012d` unchanged, committed trial file unchanged, clean shutdown and free ports. No URL, PEM material, full hash, hosts body, seed, host address, payload or key.
- On a pass, record the closure state naming the retrieved shipped indexer page; on a blocked close, record the first missing acceptance fact, the sanitized attempt counts and the source-attributed owner, and state that no local indexer/clearnet fetch/unchanged replay was substituted.
- State that no new production code or checker change was made and no support-surface advertisement was raised; Plan 615, Plan 587/589/591 and all historical closures remain untouched. No closure file is created by registration; write it only after the live trial and checker finish.

## 16. Handoff notes

- Start only after Plan 615's direct-lookup ADR is accepted and Plan 615 closes passed. The primary risk is repeating Plan 587's unchanged attempt or bypassing the missing public-peer build responsiveness with a local indexer, second router or clearnet fetch. Guard the causal delta: Plan 615's direct lookup/peer rotation. Plans 613, 614 and 616 are independent and not prerequisites.
- Reuse `destination_streaming::run_indexer_page`, `trial_destination`, `addressbook` and `scripts/check-public-join-indexer-page-evidence.sh` unchanged. Plan 617 adds no production code; if the live window reveals a source defect, stop and attribute it rather than patching here.
- Keep one process, unchanged identity `2ec1012d` and committed trial file; use an uncommitted overlay under the run directory and a seed outside git containing only `notbob.i2p`/`i2p-projekt.i2p`. Keep floodfill, `caps=f`, published LAN host, transit, SAM, I2CP, console and service tunnels off. Wait for the Plan 589 gate before the first lookup; stop after the first valid page or blocked fact and shut down cleanly.
- Require a streamable LeaseSet2 and NTCP2 first hop; do not pass on a classic/ElGamal/offline-signed LeaseSet or SSU2 hop, a seed-only/clearnet/proxy copy, a pre-gate/post-signal event or a checker failure. Sanitize the evidence; no URL, hash, hosts body, seed, host address or key.
- Do not absorb Plan 615 or edit Plan 587/589/591 closures. On closure, update the registry and roadmap and write `plans/closure/network-participation/617-status.md` with the pass or the first missing fact; do not retry the unchanged run.
