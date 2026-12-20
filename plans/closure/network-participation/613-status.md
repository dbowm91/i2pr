# Plan 613 closure — stock-compatible three-party peer test

**Status: blocked — `blocked-integration-not-established`.** Capability. ADR 0051 (accepted 2026-12-18). One bounded store-independent gate run started at 2026-12-19T18:06:01Z with identity `2ec1012d` and the unchanged committed trial file. The stock-compatible codec, message order, helper eligibility and result table were implemented and the live exchange produced a stock-confirmed outcome (`three_party_peer_test_outcome outcome=direct_reachability_confirmed` at 18:27:42.659719Z and `confirmed_external_installed` at 18:27:42.659667Z), but the six-fact gate did not hold inside its 30-minute budget: the post-load cache was 0 (77 after the single bounded reseed reload) against a floor of 500, the first post-baseline routing-table tick was 17 against a floor of 40 (maximum 70, growth +53), and inbound NTCP2 promotions were 0 against a floor of 5. Identity, 6 exploratory tunnels and 369 exploratory DatabaseLookups held. The driver ended the budget with `FAILED: integration-not-established` (exit 1); no hour started. No `R` transition occurred: reachability stayed `Unreachable` with supporting classes `local-configured-bind,validated-path,peer-test-result` and missing classes `authenticated-peer-observed-address,relay-firewalled-signal`; the only classed NTCP2 install carried `class_letter=N reachable=false`.

- Plan: `plans/implementation/network-participation/613-stock-compatible-three-party-peer-test.md`
- ADR: `docs/adr/0051-stock-compatible-three-party-peer-test.md`
- Evidence: none. A pass requires all six gate facts, a stock-confirmed outcome and the `R` transition; this run has the stock-confirmed outcome but not the six facts or the `R` transition.
- Driver: `tests/integration/network-participation/run-transit-window.sh` with `--integration-gate store-independent --gate-deadline 1800 --seconds 3600 --creator-public`
- Checker: `scripts/check-public-join-transit-ntcp2-evidence.sh` (no pass file; blocked run)
- Identity: `2ec1012d`; `router.identity` mtime `2026-12-08 16:24:23.307307330 +0000` unchanged at shutdown
- Data directory: the public-trial directory on this workstation; `integration_store_count=397` at clean shutdown
- Run directory: `run-peer-test-613` under the public-trial data directory; the raw `window.log` and `window.log.clean` are uncommitted artifacts
- Commit: the commit that adds this record and the Plan 613 production, test and documentation changes. The live run used that working tree before the commit.

## What the run showed

The router is one process with two ordered bootstrap passes: the first post-load baseline captured `post_load_cache_count=0` at 18:06:18.897748Z, then the sparsity policy performed at most one bounded online reseed (`accepted=77 stored=77` at 18:06:20.689409Z) and the second bootstrap captured `post_load_cache_count=77` at 18:06:38.886456Z. The driver's gate state reads the first post-load baseline (fact order unchanged from Plan 604).

| Gate fact (unchanged Plan 604 section 4.1 gate) | Value | Result |
| --- | --- | --- |
| 1. identity loaded before baseline and file not replaced | `router_prefix=2ec1012d` before the first baseline; identity file mtime unchanged at shutdown | held |
| 2. `post_load_cache_count` at least 500 | 0 at the first baseline; 77 after the single bounded reseed reload | failed (0 and 77 < 500) |
| 3. exploratory tunnel installs at least 3 | 6 inside the budget (first at 18:06:41.244933Z, last at 18:26:42.263187Z) | held |
| 4. exploratory DatabaseLookup sent at least 60 | 369 inside the budget (first at 18:06:42.180632Z, last at 18:36:06.264270Z) | held |
| 5. routing table at least +5 over first post-baseline tick, first tick at least 40 | first post-baseline tick 17 at 18:06:38.909724Z; maximum 70, growth +53 | failed (first tick 17 < 40) |
| 6. inbound NTCP2 link promotions at least 5 | 0 inside the budget and 0 in the whole process | failed (0 < 5) |

The driver's 1800-second budget ended with `FAILED: integration-not-established` (exit 1). The first missing fact in the six-fact order is the post-load cache floor: the fresh cache was 0 and the one bounded reseed reached 77, both below 500. The gate's hold condition also failed the routing-table floor (first tick 17 < 40) and the inbound NTCP2 promotion floor (0 < 5). No source defect is proven for these missing external facts; the source-attributed owner is external public-trial NetDB/cache population and external public-peer inbound NTCP2 dial demand.

### The stock-compatible peer test path

| Event | In budget |
| --- | --- |
| `three_party_peer_test_started role=alice address=declared_external` | 3: 18:07:39.660300Z, 18:17:40.471626Z, 18:27:40.660742Z |
| `three_party_peer_test_deferred reason=charlie_lookup` | 3: 18:07:40.159453Z, 18:17:40.909867Z, 18:27:40.909441Z |
| `three_party_peer_test_resolved reason=charlie_record` | 3: 18:07:44.928464Z, 18:17:46.177931Z, 18:27:42.427827Z |
| `three_party_peer_test_refused reason=no_third_peer` | 1: 18:06:38.911338Z, before the first start |
| `three_party_peer_test_outcome` | 2: `address_mismatch` at 18:07:45.159555Z; `direct_reachability_confirmed` at 18:27:42.659719Z |
| `confirmed_external_installed` | 1: 18:27:42.659667Z |

The two outcomes show both the conservative mismatch handling and a stock-confirmed direct-reachability result. The accepted out-of-session Msg 6 sends completed all three deferred exchanges; no `charlie_send` refusal or send failure appeared. The confirmed outcome added the `peer-test-result` class; reachability remained `Unreachable` because `authenticated-peer-observed-address` and `relay-firewalled-signal` were still missing, so no `R` was earned and no reachable-true install occurred. The only published dual-transport install in the run was `branch=classed class_letter=N reachable=false` at 18:06:38.946881Z. The publication gate's retryable `publication_material_refused reason=reachability_unqualified` line at 18:06:38.921361Z also shows the publication gate was not bypassed.

At shutdown the graceful allowance elapsed after 600 seconds (`elapsed_secs=600`, `transport_sessions=8`) at 18:46:29Z, the router shut down cleanly, the store held 397 records, the identity was unchanged and no i2pr listener remained. The run directory and logs are uncommitted.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| WP1 stock datagram shape exactly consumed | `crates/i2pr-transport-ssu2/src/peer_test.rs` and block codec accept DateTime, optional Msg 5 Address, required Msg 6/7 Address, PeerTest and optional Padding, an 8-byte minimum and no 1280-byte floor; malformed/duplicate/truncated blocks are typed refusals. `cargo test -p i2pr-transport-ssu2 --lib peer_test` 22 passed and `--all-targets` 262 passed cover Java-padded and smaller forms and IPv6 |
| WP2 fresh unsigned and copied-signed Msg 5/6/7 bodies | The stock body form accepts a fresh unsigned body or a copied signed Msg 1–4 block for Msgs 5–7 while Msg 1–4 signatures and signed Msg 5 data remain verified; no signature is required for Msg 5–7. The mesh and daemon tests cover both forms; live runs produced a stock-confirmed outcome (`direct_reachability_confirmed`) and `confirmed_external_installed` |
| WP3 stock order, endpoint authority and result table | Alice accepts Msg 5 before Msg 4, waits and sends Msg 6 after Msg 4 with or without Msg 5, discards Msg 5 after Msg 6 and compares the Msg 4/Msg 7 endpoints; Charlie sends Msg 5 on accepted Msg 2 and Msg 7 on accepted Msg 6. The conservative `4/5/7` table includes `4 y, 5 n, 7 y => FIREWALLED or SYMNAT` mapped conservatively to `Inconclusive`; duplicate/stale/timeout/cancel paths are typed. The 3 starts/deferred/resolved, 2 outcomes and 0 outcome-based `R` show the live path; the daemon tests cover the exact rows |
| WP4 stock helper eligibility and no-Charlie refusal | `resolve_target` requires a validated `Bootstrap` record, the `0.9.62` peer-test floor, a same-family SSU2 address, the `B` capability and the local endpoint policy; Java's no-public-routability path is kept and no i2pd-only `IsReachableSSU` gate is invented. A missing Charlie or ineligible helper is a typed counted refusal. `helper_eligibility_checks_b_version_family_and_endpoint_posture`, `msg7_before_msg6_is_refused_and_endpoint_mismatch_is_contradicted`, `accepted_msg4_without_msg5_waits_then_sends_and_unsigned_msg7_is_ambiguous` and the boundary rule R15 pass |
| Live gate truth | The gate did not hold: cache 0/77 below 500, first routing-table tick 17 below 40 and inbound NTCP2 promotions 0 below 5; identity, 6 exploratory tunnels and 369 lookups held. Driver exit 1 `FAILED: integration-not-established`; no hour started; closure blocked and names the first missing fact and external owner. The stock-confirmed outcome and `confirmed_external_installed` are recorded without claiming the six-fact gate or an `R` transition |
| Invariants and authority | Plan 612's checked send, Plan 604's classed install/`R` gate, Plan 589's six-fact gate, Plan 591's retry and Plan 597's shutdown admission are preserved; no forwarded-cell requirement was added; no `B`/`C` advertisement, `caps=f` remains refused, `router.version` stays `0.9.62`, the committed trial file and identity are unchanged; no new task, timer, socket, dependency, configuration key, crypto primitive or `unsafe` code |
| Boundary and static guards | `ssu2_three_party_peer_test_boundary` 18 passed, updated only to match the current `resolve_target` bound-family and borrowed-record shape while preserving R01–R17; `scripts/check-ssu2-vectors.sh`, `check-m11-transit-boundaries.sh`, `check-runtime-boundaries.sh`, `check-dependency-direction.sh`, scoped clippy and `cargo fmt --all --check` pass. The scoped clippy run also required scoping the runtime test's mutex guard before its await; no production behavior changed |
| Documentation and closure | `docs/architecture/i2pr-transport-ssu2.md`, `docs/architecture/i2pr-daemon.md` and `docs/architecture/i2pr-runtime.md` record the stock block/body/order/result/eligibility rules and the confirmed-outcome limits; `specs/CONFORMANCE.md` covers only the tested deterministic subset. Plan 614 remains blocked at `blocked-plan613`; `B` is withheld; Plan 617 is not a successor and is independent |

## Verification

Local, this working tree, 2026-12-20. No CI claim. The deterministic suite was run after the boundary expectation and runtime guard fixes. The live run used the same final production tree; the run logs and overlay remain uncommitted. The full workspace routine floor was not run for this plan.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 (after formatting the boundary-test edit) |
| `cargo test --locked -p i2pr-transport-ssu2 --lib peer_test -- --test-threads=1` | exit 0, 22 passed, 0 failed |
| `cargo test --locked -p i2pr-transport-ssu2 --all-targets` | exit 0, 6 targets, 262 passed, 0 failed |
| `cargo test --locked -p i2pr-runtime --lib peer_test -- --test-threads=1` | exit 0, 15 passed, 0 failed |
| `cargo test --locked -p i2pr-runtime --lib pump_counts_a_failed_peer_test_send_without_message_ids -- --test-threads=1` | exit 0, 1 passed, 0 failed (after scoping the test mutex guard) |
| `cargo test --locked -p i2pr-daemon --lib peer_test_three_party -- --test-threads=1` | exit 0, 18 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test -- --test-threads=1` | exit 0, 6 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_mesh -- --test-threads=1` | exit 0, 5 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_boundary -- --test-threads=1` | exit 0, 18 passed, 0 failed (after updating the two stale exact-text expectations to the current bound-endpoint and borrowed-record code) |
| `cargo test --locked -p i2pr-daemon --test peer_test_address_under_test -- --test-threads=1` | exit 0, 2 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test reachability_peer_test_join -- --test-threads=1` | exit 0, 8 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_peer_test_verdict -- --test-threads=1` | exit 0, 10 passed, 0 failed |
| `bash scripts/check-ssu2-vectors.sh` | exit 0, vector manifest complete and hashes match |
| `bash scripts/check-m11-transit-boundaries.sh` | exit 0, passed |
| `bash scripts/check-runtime-boundaries.sh` | exit 0, passed |
| `bash scripts/check-dependency-direction.sh` | exit 0, `dependency direction: ok` |
| `cargo clippy --locked -p i2pr-transport-ssu2 -p i2pr-runtime -p i2pr-daemon --all-targets --all-features -- -D warnings` | exit 0 |
| live gate command (section 11 `run-peer-test-613`) | exit 1, `FAILED: integration-not-established`; gate facts: cache 0/77, tunnels 6, lookups 369, inbound 0, first table tick 17, max 70; no hour started; no `R` |

## Invariant, security and migration review

The change is confined to SSU2 peer-test blocks, the three-party driver and the runtime's peer-test send/observation path. No RouterInfo, LeaseSet2, Streaming, SAM, I2CP or transit wire shape changes; no configuration schema, trial file, identity, dependency, socket, task, timer or `unsafe` code is added. Msg 1–4 signatures and signed Msg 5 data remain verified; Msg 5–7 accept both stock forms only inside the correlated three-party exchange, and no reachability is claimed from an unsigned datagram alone. The conservative result table never grants `R`, the endpoint policy never infers a dial target, and all logs/counters carry counts, booleans, stable reasons and 8-character prefixes only (no raw hash, address, payload or key). The run had one process, one identity file, one transport lifetime and a clean shutdown; the committed trial file and historical closures were not edited. Plan 614 stays blocked at `blocked-plan613`, so `B` stays unpublished and Plan 526's live-only `C` is unchanged. No support-surface advertisement is raised and `specs/support.toml` advertised entries stay zero.

## What this plan does not claim

No live stock-peer interoperability, stock-confirmed result in a passing six-fact window, or `R` capability is claimed. The peer test confirmed direct reachability and the external host in this run, but the six-fact gate did not hold, no hour started and no reachable-true classed record was installed. Plan 613 does not publish `B`/`C`, does not add a forwarded-cell or reply-path requirement, does not edit Plan 604, 611, 612 or any historical closure, and does not absorb Plans 614–617. A replay of this exact blocked run is not authorized; a successor would need its own scope and evidence.
