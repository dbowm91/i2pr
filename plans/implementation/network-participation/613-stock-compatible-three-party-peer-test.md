# Plan 613 — stock-compatible three-party peer test

**Status:** blocked — `blocked-integration-not-established`. Closure: `plans/closure/network-participation/613-status.md`. **Predecessor:** blocked Plan 612. **Successor:** Plan 614 (truthful capability publication), remains blocked on this closure. Plan 617 is not a successor and is not gated on this plan.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-18.
**Depends on:** an accepted ADR from this plan is a hard prerequisite; no production implementation starts before it. Plan 612's closure is authoritative for the 2026-12-18 run, Plan 611's closure for the 2026-12-17 run, and Plan 604's closure for the 2026-12-17 run; they are not edited. Plan 589 passed (integration gate), Plan 591 passed (dropped-tunnel retry), Plan 550's closure records the production three-party peer test, Plan 577 stays blocked at `peer-test-not-confirmed`, and ADR 0049 and ADR 0050 remain the NTCP2-first and public `R` authorities. Plans 435, 493 and 494 keep their recorded blockers; Plans 598–601 await their external prerequisites.
**Posture:** Public I2P. One process at a time on the public-trial data directory; no second router, reference router, or fixture. No new task, timer, socket, dependency, configuration key, or advertisement.

## 1. Objective

On the unchanged public-trial identity `2ec1012d`, make i2pr's own three-party SSU2 peer test speak the stock Java I2P 2.13.0 and i2pd 2.61.0 protocol instead of an i2pr-only variant. The change must:

1. Build and parse stock out-of-session peer-test datagrams as the specification's shape — DateTime, optional Address (not required for Msg 5; required for Msg 6/7), PeerTest, and optional Padding — with a minimum payload of 8 bytes, exact consumption of the blocks present, no required 1280-byte floor, and the stock endpoint authority below.
2. Send and accept the stock Msg 5/6/7 bodies — version, nonce, timestamp, address-size, port and IP — in both stock forms: a fresh unsigned body (Java Msg 6/7) or a copied signed block reused from Msg 1–4 (specification-permitted; i2pd and Emissary reuse it). Msg 1–4 signatures and Charlie's signed Msg 5 data remain verified; no trailing signature is required for Msg 5–7, because the specification makes it optional.
3. Accept stock ordering and apply the stock result table. Charlie sends Msg 5 on an accepted Msg 2 and Msg 7 on an accepted Msg 6; Alice accepts Msg 5 before Msg 4, waits after Msg 4 and sends Msg 6 even when Msg 5 has not arrived, accepts a Msg 7 received without Msg 5 under the stock `4 y, 5 n, 7 y => FIREWALLED or SYMNAT` row, discards Msg 5 after sending Msg 6, ignores duplicate Msg 5/7, and correlates Msg 7 with the same endpoint. Apply the stock table conservatively to the existing reachability transition.
4. Select and answer only stock-eligible helpers — published `B`, router version at or above 0.9.62, the tested address family, a known validated RouterInfo, and not-too-close — with a typed, counted refusal when Bob names a Charlie with no validated record. Java's `pickTestPeer` does not test public routability; i2pd's `IsSSU2PeerTesting` additionally requires reachability (`IsReachableSSU`). Do not claim a stock routability predicate; any reachability check i2pr keeps is an explicit stricter local policy.

The plan must preserve Plan 612's checked out-of-session send result, Plan 604's classed install and ADR 0050 `R` gate, and Plan 597's shutdown admission rule. It must feed a stock-confirmed peer-test result to Plan 604's existing class-3 proof; it must not add a forwarded-cell requirement (transit delivery is Plan 616) or lower the six-fact gate or 30-minute budget. Then run one bounded live gate on the unchanged trial file: pass only with the six facts, a stock-confirmed outcome and the `R` transition; otherwise close blocked naming the first missing fact and the source-attributed owner.

## 2. Why ready

This plan is registered but **not ready for implementation** until the ADR below is accepted. Its source contract is bounded by the pinned references and by the current tree; the unresolved decision is semantic, not a missing implementation primitive:

1. **Stock confirmation authority.** Stock Java sends fresh unsigned Msg 6/7 bodies; i2pd and Emissary accept or reuse a signed Msg 5–7 block copied from Msg 1–4, and the specification makes the signature optional. i2pr currently requires a signed Msg 7 before it can confirm. The ADR must accept both stock unsigned and copied-signed Msg 5/6/7, decide whether a correctly correlated Msg 7 (including the stock `4 y, 5 n, 7 y` FIREWALLED/SYMNAT result) is completion-grade evidence for Plan 604's `R` transition, and pin duplicate, order and endpoint rules. Until then, accepting an unsigned or copied-signed Msg 7 would silently weaken the current confirmation gate.
2. **Endpoint authority.** Stock Msg 6 carries Charlie's IP/port in its outer AddressBlock and inner body; stock Msg 7 carries Alice's actual IP/port as seen by Charlie in both, and the Msg 7 handler compares the Msg 4 and Msg 7 IP/port. Msg 5's AddressBlock is not required and i2pd omits it; Java's builder includes one and copies Charlie's signed Msg 3 data. The ADR must pin which block is authoritative for each message and confirm that the tested endpoint is the declared external endpoint, never a source-inferred, loopback or mismatched one.
3. **Stock order and duplicate semantics.** Stock accepts Msg 5 before Msg 4, waits after Msg 4 then sends Msg 6 even without Msg 5, discards a Msg 5 after Msg 6, ignores duplicate Msg 5/7, and requires an accepted Msg 6 before Msg 7; i2pd and Emissary accept a Msg 7 without Msg 5 for the SYMNAT result. The ADR must adopt this order and define the bounded pending-Msg-5 state, the delay before Msg 6, timeout and duplicate handling without changing the transport's one-central-scheduler rule.
4. **Stock helper eligibility and result table.** Java's `pickTestPeer` requires a known validated RouterInfo, the published `B` cap, a version at or above 0.9.62, the tested family and not-too-close; it has no explicit public-routability test. i2pd's `IsSSU2PeerTesting` also requires `IsReachableSSU`. Stock accepts results according to the `4/5/7` table — including `4 y, 5 n, 7 y => FIREWALLED or SYMNAT` — rather than requiring a forwarded cell. The ADR must adopt the table conservatively and state which reachability checks are stock; any i2pr-only reachability check is local policy. The tree's `B` publication is Plan 614's dependency on this closure, so this plan reads remote stock eligibility without changing i2pr's own advertised letters.

The pinned references make the deltas concrete: Java `PacketBuilder2.encryptPeerTest` always adds DateTime, Address (even for Msg 5), PeerTest and Padding to 1280, while i2pd's `SSU2OutOfSession.cpp` adds Address only for Msg 6/7, reuses copied signed data and omits the 1280 floor; `PeerTestManager` cases 2, 5, 6 and 7 define the stock data, order and endpoint handling; `SSU2Util.createPeerTestData` and `validateSig` define the signed Msg 1–4 / Msg 5 data shape; `UDPTransport.pickTestPeer` and `UDPTransport.java:3034–3051` define Java's stock capability eligibility; Emissary's `PeerTestBuilder` always includes its address, accepts copied signed Msg 5/6/7 and has no 1280 floor, and its handler does not verify the Msg 5/6/7 signature (`peer_test/mod.rs` TODO). Java's 1280 padding and i2pd/Emissary's omission are both accepted shapes. i2pd `libi2pd/RouterInfo.cpp:561–584` parses the same `4`/`6`/`B`/`C` address alphabet. No reference pin changes.

## 3. Current implementation evidence

- `crates/i2pr-transport-ssu2/src/block.rs:1022–1078` — `PeerTestBlock` carries message, code, optional router hash, version, nonce, timestamp, endpoint and signature; Msgs 1–4 require a non-empty signature and Msgs 5–7 make it optional. `:1627–1678` encodes the block and `:2178–2222` decodes it, so the in-tree block already has the stock data fields but the driver chooses the non-stock forms.
- `crates/i2pr-transport-ssu2/src/peer_test.rs:70` — `PEER_TEST_SIGNATURE_PROLOGUE` is `PeerTestValidate`; `:335–411` builds the preimage as prologue, Bob hash, optional Alice hash, version, nonce, timestamp, address size, port and IP, and verifies a signature, accepting empty only for Msgs 5–7. `:726–850` drives the peer-test table and currently makes Msg 7 confirmation depend on a signed block.
- `crates/i2pr-daemon/src/peer_test_three_party.rs:1027–1080` — `answer_observation` signs and sends both Msg 5 and Msg 7. `:1152–1241` — `complete_msg4` signs Msg 6 and sends it out of session. `:1090–1141` — `defer_charlie_msg4` stores a deferred Msg 4 for a missing Charlie record. `:1344–1369` — helper selection uses established peers and family/target only; `:1437–1459` — `resolve_target` checks only a bound family and the SSU2 address, with no stock `B` or version check.
- `crates/i2pr-daemon/src/peer_test_three_party.rs:316–413` — Alice starts Msg 1 with its locally selected Bob; `:989–1018` — incoming role handling logs `no_charlie_record` when the outward resolution is absent. Existing counters and bounds are `MAX_PEER_TESTS_GLOBAL = 8`, `PEER_TEST_TIMEOUT_MS = 10_000`, `THREE_PARTY_MAX_LIVE`, `THREE_PARTY_MAX_SIGNERS = 128`, `THREE_PARTY_INTERVAL_MS = 600_000` and `THREE_PARTY_RETRY_MS = 60_000`.
- Pinned Java 2.13.0: `PacketBuilder2.java:1160–1201` (`encryptPeerTest` adds DateTime, Address, optional PeerTest and Padding to 1280); `:794–809` (`buildPeerTestToAlice` Msgs 5/7); `PeerTestManager.java:429–458` (Msg 6 body is unsigned 12+IP); `:1100–1156` (Charlie sends Msg 3 and Msg 5 with the same signed data); `:1390–1474` (Msg 5 before Msg 4 is accepted); `:1478–1534` (Msg 7 is a fresh unsigned body and carries the source endpoint in the outer AddressBlock); `:550–640` (`testComplete` table). `SSU2Util.java:192–211` builds signed data and `:327–380` validates signatures for Msgs 1–4.
- Pinned i2pd 2.61.0: `libi2pd/I2NPProtocol.cpp:144–185` encodes direct and reply-tunnel lookups; `libi2pd/RouterInfo.cpp:561–584` parses `4`/`6`/`B`/`C` address caps and `:468–475` strips `B` below the peer-test version floor.
- Plan 612's closure records the 2026-12-18 gate on `2ec1012d`: 774-record baseline, 479 lookups, table 51→79, 0 inbound promotions, 3 accepted Msg 6 sends, 0 outcomes, 887 records at shutdown, identity and ports unchanged. Plan 604's closure records the classed install `class_letter=N reachable=false` and `no_charlie_record` refusals; Plan 589 and Plan 591 passed. No local source defect is proven for the missing inbound promotions.

## 4. Invariants

1. **Stock wire shape, bounded.** Out-of-session Msg 5/6/7 datagrams are DateTime, optional Address (not required for Msg 5; required for Msg 6/7), PeerTest and optional Padding, with a minimum payload of 8 bytes and exact consumption of the blocks present. Java's 1280-byte padding and i2pd/Emissary's smaller datagram are both valid; no 1280-byte floor is required. No unknown, duplicate or extra block is accepted; codec errors are typed and bounded.
2. **Stock signed-or-unsigned Msg 5/6/7 as the ADR authorizes.** Msg 5/6/7 bodies are the stock 12-plus-IP shape; the PeerTest block may be fresh and unsigned (Java Msg 6/7) or a copied signed block reused from Msg 1–4 (specification-permitted; i2pd/Emissary), with the signature optional and accepted in either form. Msg 1–4 signatures and the signed Msg 5 data remain verified; no unvalidated Charlie record or signature is accepted, and no reachability claim is made from an unsigned datagram alone.
3. **Endpoint authority.** The tested endpoint is the declared external endpoint on the unchanged trial file. Msg 7's AddressBlock/body is the source endpoint Charlie sees; Msg 6's AddressBlock/body is Charlie's IP/port, and Msg 5's AddressBlock is optional and not required. The Msg 5/6/7 fields are correlated to that endpoint and nonce. A mismatched, private, loopback, not-too-close or unvalidated endpoint is a typed refusal, never an inferred dial target.
4. **One state machine and bounded state.** One central scheduler and one live map remain authoritative. The existing global/per-peer tests, 10-second timeout, 60-second retry, 128-signer cache and pending-Msg-4 queue stay bounded. Msg 5-before-4 uses one bounded pending entry; Alice sends Msg 6 after the stock delay once Msg 4 exists, even without Msg 5; duplicate, stale, post-shutdown and post-cancellation events are ignored or counted, never applied.
5. **Stock helper eligibility without advertising.** Remote helpers must satisfy Java's known-RouterInfo, `B`, version, family and not-too-close predicates (Java does not test public routability), or i2pd's `B` plus `IsReachableSSU`; an ineligible or no-Charlie selection is a typed counted refusal. Any i2pr-only reachability gate is explicit local policy. This plan never adds `B` or `C` to i2pr's own record; Plan 614 owns capability publication.
6. **Existing authority preserved.** Plan 612's checked send result, Plan 604's classed install and ADR 0050 `R` gate, Plan 597's shutdown build refusal, Plan 589's six-fact gate and 30-minute budget, and ADR 0049's NTCP2-first participation are unchanged. No forwarded-cell requirement is added; Msg 5 does not require a reply path or forwarded cell.
7. **No new machinery or advertisement.** No new task, timer, socket, dependency, configuration key, crypto primitive or `unsafe` code is added. `router.version` stays `0.9.62`; `caps=f` stays refused; `specs/support.toml` advertisement stays zero; no second router, reference router, hosted indexer, clearnet fetch or seeded store is used.

## 5. Scope

### 5.1 In scope

- The stock out-of-session datagram codec (DateTime, optional Address, PeerTest, optional Padding; minimum 8 bytes) and tests for Msg 5, 6 and 7.
- Stock Msg 5/6/7 data and signature semantics, including fresh unsigned or copied signed blocks, Msg 5-before-4, pending Msg 5, Msg 6 after the stock delay with or without Msg 5, and Msg 7 after Msg 6 or without Msg 5 per the stock table.
- Stock helper eligibility (including Java's absence of a public-routability check), retry/refusal counters and the conservative stock result table.
- The one bounded live gate on the unchanged trial file and identity, using the existing Plan 612 run path and six-fact gate.
- Harness/simulated stock-peer tests only if they drive the existing runtime seam without a second production router process.

### 5.2 Out of scope

- Publishing i2pr's own `B` or `C` caps; Plan 614 owns truthful capability publication.
- Direct exploratory DatabaseLookup or peer rotation; Plan 615 owns it.
- Bounded pending transit delivery and terminal delivery telemetry; Plan 616 owns it.
- Retrieving the shipped indexer page is Plan 617's independent work and is not gated on this plan.
- Forwarded-cell requirements, transit-window qualification, a second router, a local indexer, clearnet fetch, ElGamal or classic LeaseSet Streaming, offline-signed Streaming, and Streaming wire changes.
- Changing Plan 612's checked send, Plan 604's classed install, ADR 0050's `R` gate, Plan 589's thresholds or the committed trial file.

### 5.3 Explicitly refused

- Accepting an unsigned or copied-signed Msg 7 as confirmation before the ADR is accepted, or accepting it without matching Msg 4/Msg 5 as the ADR requires.
- Treating a forwarded cell or a post-signal event as a pass fact.
- Selecting a Charlie with no validated record, or silently dialing an endpoint not published in the record.
- Publishing `B`/`C` from this plan, lowering a gate, extending the budget, seeding the store, or changing a historical closure.

## 6. Required production changes

1. **Typed stock codec.** Extend the transport's PeerTest block/packet builder and parser to encode and decode the stock Msg 5/6/7 body and out-of-session shape (DateTime, optional Address, PeerTest, optional Padding; minimum 8 bytes) exactly, accepting both the 1280-padded Java form and the smaller i2pd/Emissary form, and preserving Msg 1–4 signatures and strict block consumption.
2. **Stock role driver.** Update the three-party driver so Charlie sends the stock Msg 5 data on an accepted Msg 2 and Msg 7 on Msg 6; Alice accepts Msg 5 before Msg 4, waits after the signed Msg 4 and sends Msg 6 even without Msg 5, accepts Msg 7 with or without Msg 5 per the stock table, and correlates it; signed copied blocks are accepted alongside fresh unsigned bodies; Bob forwards the stock blocks. The existing checked send and timeout/retry rules stay in force.
3. **Stock result and helper predicates.** Add the stock helper predicates — known RouterInfo, `B`, version, family and not-too-close for Java; `B` plus `IsReachableSSU` for i2pd — and apply the stock `4/5/7` result table (including `4 y, 5 n, 7 y => FIREWALLED or SYMNAT`) conservatively through the existing peer-test result and reachability seams. Do not claim a stock public-routability test; any i2pr-only reachability gate is explicit local policy. Record typed refusals for ineligible helpers and missing Charlie records.
4. **Telemetry and tests.** Update sanitized counters/log fields for the new typed refusal and outcome reasons; add deterministic stock-peer, malformed, order, duplicate, timeout, helper and result-table tests. No production configuration or wire change outside the peer-test datagram shape.

## 7. Ordered work packages

1. **WP0 — accept the ADR.** Resolve the four decisions in `2`; record the accepted decision before any production change. If rejected, close this plan blocked with that decision and no code.
2. **WP1 — stock codec.** Implement and test the four-block out-of-session Msg 5/6/7 shape, unsigned Msg 6/7 body and signed Msg 5 data, with exact-consumption and malformed/oversize tests.
3. **WP2 — stock role semantics.** Implement the stock Charlie/Alice/Bob order, Msg 5-before-4 pending state, delayed Msg 6 even without Msg 5, Msg 7 correlation/result table, endpoint authority and duplicate/timeout handling; accept copied signed blocks; preserve Plan 612's checked send and Plan 589/591 behavior.
4. **WP3 — eligibility and result table.** Implement the stock helper predicates (without inventing a stock public-routability check) and conservative result-table mapping with typed refusal counters; connect the confirmed outcome to Plan 604's existing class-3 proof and `R` gate without changing that gate.
5. **WP4 — deterministic evidence and docs.** Run the focused and boundary suites; update the architecture docs and this plan's closure evidence requirements. Do not edit Plan 604, 611, 612 or any historical closure.
6. **WP5 — one bounded live gate.** After WP1–WP4 pass, run one process on the unchanged trial file and identity with the existing Plan 612 command style. Wait for the Plan 589 gate; pass only with the six facts, stock-confirmed outcome and `R` transition, or close blocked with the first missing fact, typed refusal counts and source owner. No forwarded-cell requirement.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** An ADR refusal leaves the plan blocked and authorizes no implementation. A malformed, truncated, oversized, unknown-block, duplicate-block or wrong-order datagram is a typed refusal before state mutation. A helper that lacks `B`/version/family/known RouterInfo (or i2pd's reachability) or a Charlie record is a counted refusal, not a silent skip. A Msg 5 arriving before Msg 4 is held once within the existing timeout; a Msg 5 arriving without a validated record, or after Msg 6, is refused or ignored as the ADR specifies; a Msg 7 arriving without Msg 5 is accepted only under the stock `4 y, 5 n, 7 y` row. A failed or refused Msg 6/7 send is counted and never logged as resolved; a timed-out pending test is counted and released.

**Cancellation.** Cancellation and shutdown stop new sends and pending work, release the live/pending entries, and prevent post-signal or post-shutdown lines from counting. Shutdown admission remains Plan 597's; no accept-after-stop path is added.

**Restart.** No test state is durable. A restart starts with no pending nonce or signature cache; identity and ports are checked, and a stale on-disk overlay is not reused as evidence. No identical replay is authorized without a causal delta.

**Contention.** One bounded scheduler and one live map own the test. No lock is held across a NetDB lookup or a runtime send. Global and per-peer limits, the 128-signer cache and pending queues apply before allocation; refusal is counted rather than queued without bound. One process owns the public-trial identity and ports.

## 9. Compatibility and migration

The change is confined to the SSU2 peer-test datagram exchange. Msg 1–4 signatures and the existing reply-tunnel and direct paths remain; stock peers see the specification's shape (optional Msg 5 Address/Padding, 1280-padded or smaller) and both fresh unsigned and copied signed Msg 5/6/7 bodies. If the accepted ADR retains any i2pr-only Msg 5–7 form, it is a compatibility input only and never a requirement for a stock peer. No RouterInfo, LeaseSet2, Streaming, SAM, I2CP or transit wire change; no configuration schema change; the committed trial file stays unchanged. Existing i2pr tests that assume an i2pr-only signed shape are updated to the ADR's stock rule, while the historical closure records remain untouched. No advertisement and no `caps=f`.

## 10. Required tests

- Codec: specification shape with Msg 5 Address optional and Msg 6/7 Address required, optional Padding, 8-byte minimum, Java's 1280-padded and i2pd/Emissary's smaller form, wrong block count/order, duplicate/unknown/oversized/truncated blocks, Msg 5 signed data, copied signed and fresh unsigned Msg 6/7 bodies, and IPv6 variant.
- Driver: Charlie Msg 5 on accepted Msg 2 and Msg 7 on accepted Msg 6; Alice Msg 5 before Msg 4, delayed Msg 6 after signed Msg 4 with or without Msg 5, Msg 7 without Msg 5 under the stock `4 y, 5 n, 7 y` row, endpoint mismatch; duplicate, stale, timeout, cancellation and shutdown; failed send is counted and not resolved.
- Eligibility/result: `B`, version floor, known RouterInfo, family, not-too-close and no-Charlie refusals; Java's no-public-routability path and i2pd's `IsReachableSSU` path; conservative `4/5/7` result mapping including `y n y`; no `R` before a confirmed outcome.
- Regression: Plan 612 checked send, Plan 604 classed install/`R` gate, Plan 589 six-fact gate, Plan 591 retry, existing three-party/mesh/boundary tests, and a stock-peer loopback fixture that exercises the stock shape without a second production router.
- Static: `cargo fmt --all --check`, `cargo clippy --locked -p i2pr-transport-ssu2 -p i2pr-runtime -p i2pr-daemon --all-targets --all-features -- -D warnings`, and the relevant boundary scripts.

## 11. Verification commands

```text
cargo fmt --all --check
cargo test --locked -p i2pr-transport-ssu2 --lib peer_test -- --test-threads=1
cargo test --locked -p i2pr-transport-ssu2 --all-targets
cargo test --locked -p i2pr-runtime --lib peer_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib peer_test_three_party -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_mesh -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --test peer_test_address_under_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --test reachability_peer_test_join -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_peer_test_verdict -- --test-threads=1
bash scripts/check-ssu2-vectors.sh
bash scripts/check-m11-transit-boundaries.sh
bash scripts/check-dependency-direction.sh
```

One live gate, only after the deterministic suite passes and the ADR is accepted, on unchanged identity and trial file, one process and free ports:

```text
cargo build --locked -p i2pr-daemon --bin i2pr
bash tests/integration/network-participation/run-transit-window.sh   --binary target/debug/i2pr   --data-dir /home/sugarwookie/.local/share/i2pr-public-trial   --trial docs/operations/public-trial/i2pr.toml   --run-dir /home/sugarwookie/.local/share/i2pr-public-trial/run-peer-test-613   --integration-gate store-independent   --gate-deadline 1800 --seconds 3600 --creator-public
```

The live wrapper derives its overlay without editing the committed trial file. Keep the run directory and all artifacts uncommitted. A stock-peer harness that needs a second process must remain deterministic and local, not a second production router.

## 12. Documentation

- Accept and link the new ADR in `docs/adr/`; do not renumber or rewrite ADR 0049/0050.
- Update `docs/architecture/i2pr-transport-ssu2.md` and `docs/architecture/i2pr-daemon.md` where they describe the peer-test block, signature shape, message order and helper selection; do not mirror plan status.
- Update `specs/CONFORMANCE.md` only for the tested peer-test subset and only after the closure evidence exists; keep `specs/support.toml` advertised support at zero and never raise an advertised claim.
- On closure, update this plan's status, `plans/registry.md` and `plans/subsystems/network-participation-roadmap.md`; write `plans/closure/network-participation/613-status.md`. Historical closures stay untouched.

## 13. Acceptance criteria

- The ADR is accepted and covers unsigned Msg 6/7 confirmation, endpoint authority, stock order and helper/result-table semantics; no production change lands before it.
- Stock Msg 5/6/7 datagrams (optional Address/Padding, 8-byte minimum, 1280-padded or smaller), fresh unsigned or copied signed Msg 5/6/7 bodies, signed Msg 5 data, the stock order and result table pass deterministic tests; malformed, duplicate, wrong-order, timeout and cancellation cases are typed.
- A stock-eligible helper (Java's known-RouterInfo/`B`/version/family/not-too-close or i2pd's `B`/`IsReachableSSU`) is selected or refused with a typed reason; an ineligible helper or missing Charlie record is counted; the conservative result table (including `4 y, 5 n, 7 y`) never grants `R` without a confirmed outcome.
- Plan 612's checked send, Plan 604's classed install/`R` gate, Plan 589's six-fact gate, Plan 591's retry and Plan 597's shutdown refusal remain unchanged and green.
- The live gate on identity `2ec1012d` uses the unchanged six facts, 30-minute budget and committed trial file: either all six facts hold with a stock-confirmed peer-test outcome and the `R` transition, or a blocked closure names the first missing fact, the sanitized refusal counts and the source-attributed owner. No forwarded-cell fact is required; no second router, seeded store, lowered threshold, post-signal fact, `caps=f`, `router.version` change or advertisement occurs.
- Identity and committed trial file are unchanged, ports are free after shutdown, and the focused/static suites exit zero.

## 14. Stop conditions

- The ADR rejects unsigned Msg 7 confirmation, stock endpoint authority, stock order or helper eligibility; or a gate can pass only by accepting an unvalidated record, lowering a signature/endpoint/version/eligibility floor, or counting a post-signal event.
- The implementation needs a new task, timer, socket, dependency, configuration key, crypto primitive or `unsafe` code; or the stock result requires a forwarded cell instead of the stock table.
- The live gate holds only by changing the committed trial file, seeding records, using a second router, extending the Plan 589 window or budget, or ignoring a failed send.
- `B`/`C` would be published by this plan, `caps=f` or `router.version` would change, or a historical closure/ADR would need rewriting.

## 15. Closure evidence required

- `plans/closure/network-participation/613-status.md` with the accepted ADR link, requirement-to-evidence matrix, exact commands and outcomes, local-versus-CI truth, invariant/security/migration review, and the deterministic test results.
- If the live gate passes: the sanitized six-fact lines, stock Msg 5/6/7 outcome (including fresh unsigned or copied signed and the `4/5/7` result row) and `R` transition lines with counts, booleans, event times and 8-character prefixes only; identity `2ec1012d` unchanged, committed trial file unchanged, clean shutdown and ports free. If blocked: the first missing fact, typed refusal counts, sanitized stock-codec test outcomes and source-attributed owner; no raw hashes, addresses, payloads or keys.
- Updated registry and roadmap; no historical closure edited; no new advertised support surface; `router.version` unchanged.

## 16. Handoff notes

- Start with WP0; do not implement unsigned/copied-signed Msg 5–7, optional Msg 5 Address/Padding or Msg 5-before-4 paths before the ADR is accepted. The primary risk is weakening the confirmation gate to make a live run pass, or requiring a Java-only 1280-byte floor that i2pd/Emissary do not emit.
- Preserve Plan 612's checked send, Plan 604's classed install/`R` gate and Plan 597's shutdown admission; do not let this plan absorb Plans 614–617. Plan 614 owns truthful `B`/`C` publication; Plan 615 owns direct lookups; Plan 616 owns bounded transit delivery; Plan 617 owns the public page trial.
- Do not add a forwarded-cell or reply-path requirement to this peer test. Keep the stock interpretation of Msg 6/7 signed-or-unsigned bodies and Msg 7's source endpoint (with Msg 5 optional); do not edit any historical closure or the committed trial file.
- The live command writes a new `run-peer-test-613` directory; keep the overlay, logs and run artifacts uncommitted.
