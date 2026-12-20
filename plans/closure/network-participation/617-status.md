# Plan 617 closure — retrieve a shipped indexer page after stock-compatible integration

**Status: blocked — `blocked-page-not-retrieved`.** Capability. ADR 0052 (accepted 2026-12-18). One bounded public-trial window on identity `2ec1012d` and the unchanged committed trial file, run on 2026-12-20 from 05:37:00Z. Plan 589's integration gate opened at 05:41:56.552914Z (`integration_gate=1 new_floodfills=3 exploratory_tunnel=1`), both exploratory directions and three post-baseline floodfills held, and 31 in-budget exploratory `DatabaseLookup` messages were sent (22 after the gate). The in-process trial destination, however, never installed its own outbound/inbound tunnel pair: all 366 in-budget trial-destination build attempts were `delivery_rejected` with `delivery_family="unobserved"` and empty `delivery_links`. It therefore never reached `Publishing` or `LookingUp`, no indexer lookup or page fetch opened, and `page_retrieved=1` is absent. The driver stopped at 05:49:59Z (8 minutes after the gate) with `reason=page-not-retrieved`; shutdown was clean at 06:00:04Z with 453 records, identity unchanged and TCP/UDP 17654 free.

- Plan: `plans/implementation/network-participation/617-retrieve-a-shipped-indexer-page-after-stock-compatible-integration.md`
- ADR: `docs/adr/0052-direct-exploratory-database-lookup.md` (Plan 615's direct-lookup authority)
- Prerequisite closure: `plans/closure/network-participation/615-status.md` (passed)
- Causal predecessor: `plans/closure/network-participation/587-status.md` (blocked at not-integrating; unchanged)
- Plan 589 gate and Plan 591 retry: passed authorities, unchanged
- Evidence: none. `page_retrieved=0`; no pass evidence file exists and the checker was not run against a pass file. The existing checker self-test passed and rejects `page_retrieved=0`, an SSU2 first hop, `caps=f`, URLs, PEM material, full hashes and non-routable host tokens. Sanitized attempt counts are recorded here; the raw log, overlay and seed remain uncommitted outside git.
- Driver: an uncommitted copy of the Plan 587 bounded driver under `/home/sugarwookie/.local/share/i2pr-public-trial/`; it stops after the first valid page, the Plan 589 early stops, or 480 seconds after the gate, then requests graceful shutdown.
- Identity: `2ec1012d`; `router.identity` mtime `2026-12-08 16:24:23.307307330 +0000` unchanged before and after.
- Data directory: the public-trial directory on this workstation; `netdb store count at shutdown integration_store_count=453`.
- Run directory: `run-indexer-617` under `/home/sugarwookie/.local/share/i2pr-public-trial/`; `window.log`, `window.clean.log`, the overlay and `indexer-seed-617.txt` are uncommitted artifacts.
- Commit: the commit that adds this record and the Plan 613–617 plan, closure and documentation changes. The live run used the working tree's binary before that commit.

## What the run showed

Startup loaded identity `2ec1012d` at 05:37:00.944595Z. The cache reloaded 397 records at 05:37:20.230533Z (`post_load_cache_count=397`, `reseed_skipped_sufficient=1`, `anchors_configured=16 anchors_verified=16`) and the bootstrap completed with `record_count=397 floodfill_advertisers=243`. The uncommitted overlay enabled `[netdb]` routing table, exploration and `trial_local_destination="trial-lease"`, and `[addressbook]` with the two shipped subscriptions and the outside-git seed; it left floodfill off, both `publish_bound_address` keys false, `ssu2.advertise` false, and SAM, I2CP, console and service tunnels off. The committed trial file stayed byte-identical.

`cargo build --locked -p i2pr-daemon --bin i2pr` built the binary with the uncommitted Plan 613/615/616 changes; `check-config` accepted the overlay without touching network or persistent state. One process ran; no second router, hosted indexer, local fixture or clearnet fetch was used.

### Plan 589 integration gate — held

| Gate fact | Value | Result |
| --- | --- | --- |
| identity loaded before baseline and file not replaced | `router_prefix=2ec1012d` at 05:37:00.944595Z; mtime unchanged at shutdown | held |
| cache reloaded and post-load baseline captured | `post_load_cache_count=397`, `record_count=397` at 05:37:20.230533Z | held |
| both exploratory directions installed | outbound build matched at 05:37:28.877296Z and inbound at 05:37:29.123732Z; exploratory tunnels installed at 05:37:28.877786Z and 05:37:29.123968Z | held |
| at least three post-baseline floodfills stored | `new_floodfills=3` at 05:41:56.528820Z; gate opened at 05:41:56.552914Z | held |

The gate line was `indexer integration gate open integration_gate=1 new_floodfills=3 exploratory_tunnel=1`. Four exploratory tunnel installs occurred inside the budget (the pair at 05:37:28Z/29Z and a refresh pair at 05:47:28.158252Z/28.413334Z); 10 new floodfills and 31 exploratory `DatabaseLookup` sends occurred inside the budget (9 before the gate and 22 after it). The direct lookup path that Plan 615 added is observable: Plan 587's valid attempt sent zero exploratory lookups with 86 `no-reply-path` refusals, while this run sent 31 in-budget lookups and opened the Plan 589 gate. Only 3 pre-gate `no-reply-path` refusals and 2 pre-gate `NoEligibleCandidates` refusals were logged. This run is therefore not an unchanged replay of Plan 587; the causal delta is present.

### Why no indexer page was fetched — the first missing acceptance fact

The trial destination never installed its own destination tunnel pair. Inside the budget it logged 370 `destination build attempt ... transition="selected"` lines and 366 `transition="delivery_rejected"` outcomes; every rejection carried `delivery_family="unobserved"` and `delivery_links=[]`. The remaining four selected attempts were the four admitted/matched builds of the two exploratory pairs (`tier="ntcp2-exploratory"`); no destination-role tunnel was admitted, and no `trial destination lookup sent`, `trial destination publication`, `indexer page fetch opening`, `indexer lookup sent`, `recovered database store`, classic-LeaseSet match or `indexer page retrieved` line appeared. Without a destination outbound/inbound pair the trial runner could not leave its build phase for `Publishing` and `LookingUp`, so `streaming_bridge()` returned `None`, `prepare_indexer()` did not spawn the fetch, and no LeaseSet2 lookup for either subscription was made.

**First missing acceptance fact:** the in-process destination tunnel pair (outbound and inbound) was never built and installed, so the indexer lookup and page fetch never opened and `page_retrieved=1` is missing. The streamable-LeaseSet2 / NTCP2 first-hop gate was never reached; no classic or ElGamal LeaseSet was preferred, no SSU2 first hop was observed and no non-200/empty page was accepted or rejected.

**Source-attributed owner:** `crates/i2pr-daemon/src/trial_destination.rs` — `TrialDestinationRunner::try_begin_builds` and `distinct_floodfill_pair` choose a floodfill pair for the destination; when no live NTCP2 floodfill target is present, `distinct_floodfill_pair` falls back to a non-live candidate and `submit_trial_build` sends it through `RouterDeliveryService::deliver_with_ticket` (through `submit_exploratory_build`), which returns no active session and logs `delivery_rejected` with an unobserved transport. This path does not request the existing bounded outbound dial seam (`RouterDeliveryService::request_outbound_dial`). By contrast, `exploratory_driver.rs::live_ntcp2_build_peer` prefers live NTCP2 peers and its two pairs installed, so the delivery path itself works when a live session exists. The selected floodfill candidates and the exploratory live NTCP2 peers did not coincide in this window. This is a source-attributed gap in the trial destination's build selection/delivery path, not a proven defect in Plan 615's direct lookup, Plan 589's gate, Plan 587's indexer fetch, the address book, Streaming or the checker; it was not patched here and needs its own plan-of-record. No indexer was hosted, no clearnet fetch was made, and no second router was started as a remedy.

After the stop request at 05:49:59.213526Z, 458 build-attempt lines (including the post-stop pair installed at 05:57:33.070929Z and 05:57:41.174063Z), 36 exploratory lookups and 27 new floodfills occurred during drain and are excluded from the in-budget counts. The graceful shutdown allowance elapsed at 06:00:02.820306Z (`transport_sessions=3 elapsed_secs=600`); the router logged `netdb store count at shutdown integration_store_count=453` and `router shutdown cleanly`. TCP and UDP 17654 were free afterwards and no i2pr process remained.

## Requirement-to-evidence matrix

| Requirement | Evidence | Result |
| --- | --- | --- |
| Plan 615's accepted ADR and passed closure exist; causal delta recorded | `docs/adr/0052-direct-exploratory-database-lookup.md` accepted; `plans/closure/network-participation/615-status.md` passed. This run sent 31 in-budget exploratory lookups (22 after the gate) against Plan 587's zero sends and opened the Plan 589 gate; 3 `no-reply-path` and 2 `NoEligibleCandidates` refusals all preceded the gate | passed |
| One public-trial process, unchanged identity and committed file, uncommitted overlay and outside-git seed, clean shutdown and free ports | One process; identity `2ec1012d` mtime unchanged; `docs/operations/public-trial/i2pr.toml` byte-identical; overlay derived from it with address book, two shipped subscriptions and outside-git seed; `check-config` valid; clean shutdown at 06:00:04Z; port 17654 free | passed |
| Plan 589 gate before first indexer lookup | Gate opened at 05:41:56.552914Z with both exploratory directions, reloaded 397-record cache and 3 post-baseline floodfills; no indexer lookup ever started | passed |
| Streamable LeaseSet2, NTCP2 first hop, HTTP 200 hosts page over our tunnel | Destination-role tunnel pair never installed; trial destination never reached `Publishing`/`LookingUp`; no indexer fetch opening, LeaseSet2 lookup, store type, HTTP status, entry count or page log | blocked — first missing fact |
| Exact sanitized checker tokens and pass file | Checker `--self-test` exit 0; no pass file exists because `page_retrieved=0`; no URL, PEM material, full hash, hosts body, seed, host address or key is recorded | blocked, no pass claimed |
| No production code, checker or Streaming change; no advertisement | No source or checker edit for this plan; Plan 615, Plan 587/589/591 and historical closures untouched; floodfill and transit off; no `caps=f`; `router.version` stays `0.9.62`; `specs/support.toml` advertised count stays zero; no second router or local indexer | passed |

## Verification

Local, this working tree, 2026-12-20. No CI claim. The run used the built binary from the working tree before the closure commit; the overlay, seed and raw logs remain uncommitted.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-daemon --lib indexer_page -- --test-threads=1` | exit 0, 6 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib indexer_seed -- --test-threads=1` | exit 0, 1 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib addressbook_subscriptions_require -- --test-threads=1` | exit 0, 1 passed, 0 failed |
| `bash scripts/check-public-join-indexer-page-evidence.sh --self-test` | exit 0 |
| `cargo build --locked -p i2pr-daemon --bin i2pr` | exit 0 |
| `target/debug/i2pr check-config --config "$RUN_DIR/i2pr-overlay.toml"` | exit 0, `configuration is valid; no network or persistent state was touched` |
| bounded public-trial run (`run-indexer-617`) | `reason=page-not-retrieved`, `elapsed_seconds=1384`, `shutdown_clean=1`, `page_retrieved=0`, `gate_open=1`, `classic_leaseset=0` |
| in-budget sanitized counts | gate at 05:41:56Z; 370 selected, 366 `delivery_rejected` (all unobserved, empty links), 4 admitted builds forming 4 exploratory tunnel installs; 31 exploratory lookups; 10 new floodfills; 0 indexer fetch/lookup/page lines |
| post-run checks | identity mtime unchanged; TCP/UDP 17654 free; `git diff --exit-code -- docs/operations/public-trial/i2pr.toml` unchanged |

## What this plan does not claim

No shipped indexer page was retrieved, no streamable LeaseSet2 was validated for the page, no NTCP2 first-hop fetch occurred, and no HTTP 200 hosts page was observed. Plan 617 publishes no `B`/`C` and grants no `R`; no support-surface advertisement is raised and `router.version` stays `0.9.62`. Plan 614 remains blocked at `blocked-plan613`, and Plan 526's live-only `C` is unchanged. Plan 613/615/616 records are not absorbed or rewritten, and Plan 587, Plan 589 and Plan 591 closures are untouched. A retry is not authorized as an unchanged replay: the trial destination's build-selection/delivery gap must be fixed in its own plan-of-record, and a new bounded window would need its own causal delta and authorization.
