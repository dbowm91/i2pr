# Plan 626 — fix the inbound ECIES ratchet key-trim panic and observe a bounded public window

**Status:** closed — `passed-fix-inbound-ecies-ratchet-key-trim-panic`. Closure: `plans/closure/network-participation/626-status.md`. The fix landed with deterministic before/after tests; window 629 recorded the `notbob` page retrieved, the own-inbound echo returned, 0 panic lines and 150 authenticated/accepted streaming packets, while `i2p-projekt` still reached its deadline with no SYN-ACK, six of eight gateway probes ended `gateway_router_info_missing`, and the return-path oracle records `no-inbound-with-own-return-path-proven` (`oracle_positive=false`). This plan is the new plan-of-record required by Plan 625 §8 for the next public observation window (`run-indexer-629`). Window 628 ended with `page_retrieved=0` and a local fatal defect in its raw log: `thread 'main' panicked at crates/i2pr-crypto/src/ecies.rs:909:24: attempt to subtract with overflow` between `08:11:56.716632Z` and `08:11:56.811324Z`, during the `notbob` response traffic after the SYN-ACK and request send; no further `trial inbound garlic dispatched` line and no `indexer page fetch ended` line followed while the process kept running and shut down cleanly.
**Predecessor:** Plan 625 (closed passed at `passed-typed-return-path-boundary-and-own-inbound-tunnel-echo`; closure `plans/closure/network-participation/625-status.md` and evidence `docs/operations/public-trial/ntcp2-return-path-boundary-2026-12-24.txt` are authoritative and are not rewritten).
**Authority kept:** Plans 625, 624, 622, 621, 620, 619, 616, 597, 589, ADR 0049, ADR 0050, ADR 0052, ADR 0054. Plan 625's checker, evidence file and closure remain valid and unchanged.
**Subsystem:** network-participation. **Classification:** correctness fix (crypto/session layer) plus deterministic tests and one bounded public-network observation.
**Registered:** 2026-12-25.
**Depends on:** Plan 625's closed passed closure and window 628 facts; the frozen i2pd 2.61.0 pin `635b013a612ff47278ef02acf8580a28e10e26c5` for ratchet inspection semantics; the unchanged trial invariants.
**Posture:** Public I2P. One process at a time on the trial data directory and unchanged committed trial file and identity `2ec1012d`; TCP/UDP `17654` remains forwarded to this host; `docs/operations/public-trial/i2pr.toml` stays byte-identical (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); uncommitted overlay and outside-git seed only; no local-only evidence, no second router, no hosted indexer, no local fixture, no clearnet fetch, no advertisement.

## 1. Objective

Fix the concrete inbound ECIES ratchet defect that killed the already-armed `notbob` page fetch in window 628, prove the fix with deterministic before/after tests, and run one bounded public observation window (`run-indexer-629`) to see whether the page is retrieved now that the fatal panic is removed. In scope:

1. A late/out-of-order Existing Session tag still present in the managed inbound tag window must decrypt without panicking; an index below the trimmed key base must return a typed `EciesError` instead of subtracting with overflow.
2. The inbound manager owns bounded key retention for tags remaining in its window and expires tags behind a bounded trim-behind watermark, matching the pinned i2pd 2.61.0 ratchet behavior (intermediate symmetric keys retained for out-of-order indices; a missing/expired key is a typed/observed failure, never a panic).
3. One bounded public window records the page-fetch outcome and the existing typed return-path counters/stages without adding a forced cause, and records any remaining first missing fact for the next owner.

## 2. Why ready

Window 628's raw log has the exact panic site and timing; the defect is local to `EciesTagSet::symm_key` and the manager's key trimming, not the public network. The deterministic regression added before the fix fails at the same `crates/i2pr-crypto/src/ecies.rs:909:24` line and passes after the fix. Pinned i2pd 2.61.0 `libi2pd/ECIESX25519AEADRatchetSession.cpp` shows `RatchetTagSet::GetSymmKey` retaining intermediate keys in `m_ItermediateSymmKeys` and `HandleExistingSessionMessage` setting a trim-behind watermark (`ECIESX25519_MAX_NUM_GENERATED_TAGS = 800`), with an absent key logged rather than panicking; our fix follows that bounded-retention contract. The trial path, counters, driver and frozen trial invariants already exist and are unchanged. No wire format, configuration key, dependency, crypto primitive derivation or advertisement change is required.

## 3. Current implementation evidence

- `crates/i2pr-crypto/src/ecies.rs`: `EciesTagSet::symm_key` computed `let position = (index - self.symm_keys_base) as usize;` after a forward-only derivation loop; when `index < symm_keys_base` the subtraction underflows (debug), then indexes out of bounds. `open_existing_session` trimmed keys to `index.saturating_sub(1)` inside the primitive.
- `crates/i2pr-client/src/session.rs`: `InboundTagWindow` pre-derives `max_tag_look_ahead` tags (balanced config = 8) and consumes them by arrival order via `BTreeMap<[u8; 8], u32>` remove-on-hit; out-of-order delivery within that window can present a tag whose index is below the base trimmed by an earlier open.
- Window 628: 91 authenticated inbound streaming packets on `notbob` between `08:11:49.625Z` and `08:11:56.716Z`, then the panic; `page_retrieved=0`, clean shutdown, identity unchanged, `integration_store_count=438`. All other window facts remain as Plan 625 recorded.
- Deterministic reproduction: `crates/i2pr-client/tests/plan626_trajectory.rs` test `out_of_order_existing_session_delivery_decrypts_without_panic` failed before the fix with the exact panic at `ecies.rs:909:24` and passes after the fix; a second test covers skipped-tag expiry behind the bounded window without panic.

## 4. Invariants

- No change to ECIES wire formats, HKDF labels, tag/key/nonce derivation, handshake transcript, or key schedule.
- No unchecked subtraction or unchecked index in the symmetric-key retention path; every out-of-range index returns a typed `EciesError`; retained keys stay bounded under `MAX_TAG_SET_RETAINED_KEYS`.
- Remove-on-hit replay rejection remains the manager's tag window responsibility; out-of-order acceptance must not weaken it.
- No change to the committed trial file, identity `2ec1012d`, overlay policy, target order, advertisement, `router.version=0.9.62`, zero advertised support entries, `caps=f` refusal, or disabled services.
- No new dependency, configuration key, wire change, local zero-hop path, synthetic LeaseSet, second router, or remote instrumentation. Checkers are never weakened; prior closures/evidence are not rewritten.
- Sanitized evidence only: counts, booleans, field names and 8-character prefixes; no IP literals, URLs, full hashes, RouterInfo bytes, keys, seeds or payloads.

## 5. Scope

**In scope:** `EciesError::TagSetIndexTrimmed`; fail-closed `symm_key`; removal of implicit trim from `open_existing_session`; manager-owned bounded retention/trim-behind in `InboundTagWindow`; deterministic regression tests in `i2pr-crypto` and `i2pr-client`; one bounded public observation window `run-indexer-629` on the unchanged trial; closure record and registry/roadmap updates.

**Out of scope:** the echo `endpoint_role` rejection cause, the gateway-probe `RouterInfoMissing` oracle blind spot, `i2p-projekt` SYN timeout, Streaming data-plane behavior beyond the panic, any advertisement, spec support entry, transport/tunnel changes, or closing Plan 625's remaining return-path questions. These stay open with their recorded limits.

## 6. Required production changes

- `crates/i2pr-crypto/src/ecies.rs`: add typed `EciesError::TagSetIndexTrimmed { index, base }`; make `symm_key` reject an index below `symm_keys_base` typed and compute the retained-key end bound without unchecked arithmetic; remove the implicit `trim_keys_below` from `open_existing_session` and document caller-owned retention; add the typed-trim unit test.
- `crates/i2pr-client/src/session.rs`: add bounded trim-behind retention (`INBOUND_TAG_TRIM_BEHIND = 800`, matching the pinned i2pd bound) to `InboundTagWindow`; expire tags below the watermark and trim keys only below the oldest remaining tag; open the tag before trimming; keep replay removal and classify behavior unchanged.
- `crates/i2pr-client/tests/plan626_trajectory.rs`: deterministic out-of-order decrypt/replay and bounded skipped-tag tests.
- No daemon production source change is required for the panic fix; the next public window uses the existing trial path and counters.

## 7. Work packages

1. **WP1 — crypto primitive fix.** Typed `TagSetIndexTrimmed`, guarded `symm_key`, caller-owned trim in `open_existing_session`, unit test; run `i2pr-crypto` tests.
2. **WP2 — manager bounded retention.** `InboundTagWindow` watermark/trim, open-before-trim, out-of-order/replay/skipped-tag tests; run `i2pr-client` trajectory tests.
3. **WP3 — verification.** Run the focused and workspace checks in §11, the existing Plan 625 evidence checker, comment hygiene and diff checks; confirm frozen trial md5 and build the `i2pr` binary.
4. **WP4 — bounded public observation.** Run one fresh window `run-indexer-629` on unchanged identity/trial/overlay with TCP/UDP `17654` forwarded, one process, clean shutdown; record page/streaming/panic/counter facts in a sanitized evidence record or closure; do not force a cause.
5. **WP5 — closure, registry, roadmap, commit.** Write `plans/closure/network-participation/626-status.md`, update this plan header, `plans/registry.md`, `plans/subsystems/network-participation-roadmap.md` and the public-trial note as applicable; run planning checks; commit.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** Every out-of-range or trimmed key index is a typed error; a late tag outside the bounded window is a typed unknown-tag classification, never a panic. A panicking indexer task must not be required for router shutdown; if the window still does not retrieve the page, the closure names the observed first missing fact without forcing a cause.

**Cancellation.** One process per window; driver SIGTERM and bounded drain as in window 628; clean shutdown, unchanged identity and free ports recorded. One window under this plan; any further window needs its own plan-of-record unless this plan explicitly records a retry allowance.

**Restart.** A new process starts on the same trial data directory; no state persists in the router beyond existing trial data; the driver refuses an existing run directory/log.

**Contention.** No concurrent public window; single listener on TCP/UDP `17654`; no second router.

## 9. Compatibility and migration

Additive typed error variant only; no wire, config, storage, dependency or service-posture change. Existing public APIs keep their signatures; `open_existing_session` semantics become caller-retention-owned (the only production caller is the session manager, updated in the same change). The committed trial file and identity stay byte-identical.

## 10. Required tests

- `cargo test --locked -p i2pr-crypto --all-targets` (including `symm_key_below_trimmed_base_returns_typed_error` and existing ECIES vectors).
- `cargo test --locked -p i2pr-client --all-targets` (including `plan626_trajectory`, `plan121_trajectory`, `plan126_trajectory`, `plan132_trajectory`).
- The before-fix failure of `out_of_order_existing_session_delivery_decrypts_without_panic` at `ecies.rs:909:24` is recorded in the closure; the after-fix pass, replay rejection, and 900-message skipped-tag expiry pass.
- Workspace check/fmt/clippy and planning/comment/doc checkers in §11; Plan 625 evidence checker self-test and accepted evidence still pass unchanged.
- The acceptance is the bounded public window on unchanged trial invariants; no local fixture substitutes for it.

## 11. Exact verification commands

```text
cargo fmt --all --check
cargo check --locked --workspace --all-targets
cargo test --locked -p i2pr-crypto --all-targets -- --test-threads=1
cargo test --locked -p i2pr-client --all-targets -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib -- --test-threads=1
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
bash scripts/check-public-join-return-path-boundary-evidence.sh --self-test
bash scripts/check-public-join-return-path-boundary-evidence.sh docs/operations/public-trial/ntcp2-return-path-boundary-2026-12-24.txt
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
python3 scripts/check-comment-hygiene.py
python3 scripts/check-doc-paths.py
python3 scripts/check-tooling-inventory.py
python3 scripts/check-tooling-inventory.py --self-test
python3 -m unittest discover -s tests/planning -p 'test_*.py'
git diff --check
```

The focused daemon test target needs the sibling fixture binary build if a focused daemon test that execs siblings is run; no daemon source change is in this plan. A sanitizer scan over added lines is required before commit.

## 12. Documentation

- `plans/implementation/network-participation/626-fix-inbound-ecies-ratchet-key-trim-panic.md` (this plan).
- `plans/closure/network-participation/626-status.md` on completion.
- `plans/registry.md` plan 626 row; `plans/subsystems/network-participation-roadmap.md` narrative block, §7 milestone row and §8 sequence; no rewrite of Plans 619-625 rows/records.
- Sanitized window-629 evidence in the closure and optionally a dedicated public-trial evidence file; no support-inventory, operator trial config or advertisement change.

## 13. Acceptance criteria

1. `EciesTagSet::symm_key` returns typed `TagSetIndexTrimmed` below its retained base and never underflows/panics; deterministic out-of-order and skipped-tag tests prove it and the before-fix failure is recorded.
2. The manager retains keys for tags remaining in its bounded window, expires behind the trim-behind watermark, opens before trimming, and keeps remove-on-hit replay rejection.
3. Workspace check, focused crypto/client tests, clippy, planning/comment/doc checks and the unchanged Plan 625 checker pass.
4. One bounded public window `run-indexer-629` runs on unchanged identity/trial/overlay with TCP/UDP `17654` forwarded and clean shutdown; its page-fetch, streaming, panic and typed-counter facts are recorded truthfully; identity unchanged and ports free.
5. The closure names the next owner from the observed first missing fact; it does not force a cause or claim capability beyond tested evidence. No advertisement, dependency, config, wire or frozen pin change.

## 14. Stop conditions

Stop if the fix requires a wire/config/dependency/advertisement change, a second router, local zero-hop, synthetic LeaseSet, remote instrumentation, or checker weakening; if a key index would still be unchecked; if the trial file/identity/overlay changes; if a window result is fabricated or a silent timeout is labelled a cause; or if prior closures/evidence are rewritten.

## 15. Closure evidence required

`plans/closure/network-participation/626-status.md` with: the before/after deterministic test evidence and exact commands; the changed production files and invariants; pinned i2pd ratchet anchor; window 629 start/end, gate status, page_retrieved/streaming/sends/typed counters/panic count, identity/trial md5/ports/clean shutdown; records of tests not run and why; remaining limits and named next owner; registry/roadmap updates.

## 16. Handoff notes

The fix is narrow and must not be conflated with Plan 625's remaining return-path questions (echo non-return, gateway-probe store blind spot, `i2p-projekt` SYN timeout). Keep the trial untouched and run one fresh window; if the page is retrieved, record exactly which counters support it; if not, record the first missing fact and the next owner without forcing a cause.
