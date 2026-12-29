# Plan 619 closure — correct trial-destination build peer selection and delivery

**Status: blocked — `blocked-page-not-retrieved`.** Capability, corrective successor to blocked Plan 617. One bounded public-trial window on identity `2ec1012d` and the unchanged committed trial file, run on 2026-12-20 from 17:40:42Z. The corrective build-peer selection and delivery worked: the in-process trial destination built its own tunnel pair, emitted its signed LeaseSet2 store through an NTCP2-first hop, opened the Plan 589 gate at 17:41:50.918Z, and opened both shipped indexer page fetches and destination LeaseSet2 lookups. Eight `DatabaseStore` records of type `leaseset2` were recovered from the public network, but none was accepted as a validated streamable LeaseSet2 for either indexer destination, so no Streaming SYN was sent and `page_retrieved=1` is absent. The driver stopped at 17:49:52Z with `reason=page-not-retrieved`; shutdown was clean at 17:59:57Z with 490 records, identity unchanged and TCP/UDP 17654 free.

- Plan: `plans/implementation/network-participation/619-corrective-trial-destination-build-peer-delivery.md`
- Predecessor: `plans/closure/network-participation/617-status.md` (blocked at `blocked-page-not-retrieved`; unchanged and not rewritten)
- Preserved: Plan 615's ADR 0052 direct exploratory lookup, Plan 589's integration gate, Plan 591's dropped-tunnel retry, Plan 587's fetch/addressbook/streaming path and checker, Plan 526's live-only `C`, Plan 597's shutdown admission, ADR 0050's `R` gate and Plan 618 (independent corrective)
- Evidence: none for a passing page. `page_retrieved=0`; no pass evidence file exists and `check-public-join-indexer-page-evidence.sh` was not run against a pass file. Its self-test passed and still rejects `page_retrieved=0`, an SSU2 first hop, `caps=f`, URLs, PEM material, full hashes and non-routable host tokens. Sanitized attempt counts are recorded here; raw logs, overlay and seed remain uncommitted outside git.
- Driver: the bounded trial driver under `/home/sugarwookie/.local/share/i2pr-public-trial/run-indexer-619-driver.sh` stops after the first valid page, the Plan 589 early stops, or 480 seconds after the gate, then requests graceful shutdown.
- Identity: `2ec1012d`; `router.identity` mtime `2026-12-08 16:24:23.307307330 +0000` unchanged before and after
- Trial file: `docs/operations/public-trial/i2pr.toml` byte-identical before and after (md5 unchanged); uncommitted overlay kept floodfill, both `publish_bound_address` keys, `ssu2.advertise`, SAM, I2CP, console, service tunnels and transit off, and enabled the routing table/exploration and the two shipped addressbook subscriptions with an outside-git seed
- Data directory: the public-trial directory on this workstation; `netdb store count at shutdown integration_store_count=490`
- Run directory: `run-indexer-619` under `/home/sugarwookie/.local/share/i2pr-public-trial/`; `window.log`, `window.clean.log`, the overlay and `indexer-seed-619.txt` are uncommitted artifacts outside git
- Commit: the commit that adds this record, the Plan 619 code/tests and the registry/roadmap updates. The live run used the working tree's built binary before that commit.

## What the run showed

Startup loaded identity `2ec1012d` with no online reseed attempt and captured the post-load baseline at 17:41:02.841Z (`post_load_cache_count=552`). The Plan 619 build-peer correction was active: the in-process trial destination selected a live authenticated NTCP2 peer outside the floodfill store/fetch pair, admitted its outbound/inbound tunnel builds over NTCP2, and logged the destination's signed store at 17:41:12.431Z:

```text
local leaseset store emitted through outbound tunnel tier="ntcp2-leaseset" leaseset_store=1 first_hop_transport="ntcp2" first_hop_prefix=0f0395cb store_floodfill_prefix=a0210853
```

One process ran. No second router, hosted indexer, local fixture or clearnet fetch was used. In budget before the stop request (17:49:52.035Z), the clean log recorded 16 trial-destination build-attempt lines (4 `delivery_admitted`, 2 `delivery_rejected`, 4 exploratory tunnel installs including the destination pair), 35 new post-baseline floodfills, 141 exploratory `DatabaseLookup` sends and the single destination store emission above. The driver's post-shutdown `status.txt` totals include drain traffic after the stop request (258 exploratory lookups and 6 tunnel installs total; 117 lookups and 2 tunnel installs occurred during drain) and are not used as in-budget counts.

### Plan 589 integration gate — held

| Gate fact | Evidence value | Result |
| --- | --- | --- |
| identity loaded before baseline and file not replaced | `router_prefix=2ec1012d`; mtime unchanged at shutdown | held |
| cache reloaded and post-load baseline captured | `post_load_cache_count=552` at 17:41:02.841Z | held |
| exploratory tunnels installed | 4 in-budget installs including outbound/inbound destination pair; `exploratory_tunnel=1` in gate line | held |
| at least three post-baseline floodfills stored | `new_floodfills=3` at gate open | held |

The gate opened at 17:41:50.918Z with `indexer integration gate open integration_gate=1 new_floodfills=3 exploratory_tunnel=1`. Both indexer lookups and page fetches followed the gate.

### Indexer attempts and the first missing acceptance fact

| Event (in budget) | Evidence | Result |
| --- | --- | --- |
| first page fetch opened | 17:41:55.185Z `indexer page fetch opening indexer=i2p-projekt` | reached |
| first destination lookup sent | 17:41:55.188Z `indexer lookup sent destination_prefix=a0ce38ce peer_prefix="2b121a4c"` | reached |
| recovered `DatabaseStore` responses | 8 in total, all `store_type="leaseset2"` (17:41:55.313Z, 17:42:01.319Z, 17:42:10.713Z, 17:42:15.657Z for `a0ce38ce`; 17:44:55.751Z, 17:45:05.419Z, 17:45:11.320Z, 17:45:21.850Z for `6e27989e`) | reached |
| lookup continuation / timeout | 34 `indexer lookup continued after search reply`, 28 `indexer lookup continued after silence`, 2 `indexer lookup stopped` (17:44:46.750Z `a0ce38ce`, 17:47:52.117Z `6e27989e`) | reached |
| classic LeaseSet match | 0 `indexer lookup matched a classic leaseset` | absent |
| streamable LeaseSet2 installed / Streaming SYN | 0 `streaming probe lookup completed`, 0 `streaming probe syn sent` | absent |
| full page fetch | second fetch opened 17:44:55.216Z `indexer=notbob`; 0 `indexer page retrieved`; 0 HTTP status/entries/body bytes | blocked — first missing fact |

**First missing acceptance fact:** a validated, streamable Standard LeaseSet2 was never installed for either shipped indexer destination, so the Streaming probe never sent SYN and no HTTP 200 page was retrieved (`page_retrieved=1`, `http_status=200`, `entries>=1`, `body_bytes>=1` all absent). The build/delivery and gate path that failed in Plan 617 now works: the destination tunnel pair installed, the signed LeaseSet2 store was emitted over NTCP2 first hop, the gate opened, both page fetches opened and both destination lookups were sent to remote peers, and eight `leaseset2` DatabaseStore records came back. The failure is strictly between receiving those records and accepting a validated streamable LeaseSet2.

**Source-attributed owner and candidate cause:** the received records are passed to `DestinationTunnelCoordinator::ingest_tunnel_lease_store` (`crates/i2pr-daemon/src/destination_tunnels.rs`) and `handle_database_store_lease_set2` (`crates/i2pr-netdb/src/lookup_engine.rs`), which validates through `ValidatedLeaseSet2::from_lease_set2` (`crates/i2pr-netdb/src/lease_set2.rs`). Three source facts bound the failure; the exact failing validation stage is **not observable** in the sanitized log because `handle_database_store_lease_set2` maps every `from_lease_set2` error to `Ok(ResponseOutcome::Continue)`, `ingest_tunnel_lease_store` returns `LeaseStoreIngestOutcome::Continue` with no typed reason, and `TrialDestinationRunner::finish_lease_ingest`/`finish_probe_ingest` (`crates/i2pr-daemon/src/trial_destination.rs`) neither log nor record the error:

1. `ValidatedLeaseSet2::from_lease_set2` verifies the signature through `verify_lease_set2` → `verify_signature` (`crates/i2pr-crypto/src/lib.rs`). `verify_signature` accepts only `EdDsaSha512Ed25519` and returns `UnsupportedAlgorithm` for every other signing type.
2. The two outside-git seed destinations supplied by the shipped subscriptions are legacy-algorithm destinations, not Ed25519: prefix `a0ce38ce` (`i2p-projekt.i2p`) has a 3-byte Null certificate with ElGamal encryption and DSA-SHA1 signing; prefix `6e27989e` (`notbob.i2p`) has a 7-byte certificate with signing type 1 (ECDSA-P256-SHA256) and crypto type 0 (ElGamal).
3. `from_lease_set2` also requires a usable X25519 encryption key (`usable_x25519_key`), which legacy ElGamal destinations do not carry; either the signature check or the X25519 policy check rejects these LeaseSet2 records before any streamable lease set can be installed.

The first validation error is therefore source-identified as a legacy-signing/ElGamal LeaseSet2 validity gap on the `ValidatedLeaseSet2`/crypto verification path, not a Plan 619 build/delivery, Plan 615 lookup, Plan 589 gate, Streaming or checker defect. The exact stage remains unlogged. This plan did not add legacy crypto primitives or host a local indexer; fixing legacy LeaseSet2 verification or choosing a signed Ed25519 indexer requires its own plan-of-record, crypto review and a new bounded window.

After the stop request at 17:49:52.035Z, drain traffic (6 more build-attempt lines, 2 admitted builds, 117 exploratory lookups and the eventual shutdown) is excluded from the in-budget counts. Graceful shutdown took the allowed drain and ended at 17:59:57.021Z with `integration_store_count=490`, `router shutdown cleanly`, identity mtime unchanged, no remaining i2pr process and TCP/UDP 17654 free. The clean log contains zero secret/PEM/URL/panic/error markers; evidence uses only counts, typed reasons, booleans, timestamps and 8-character prefixes.

## Requirement-to-evidence matrix

| Requirement | Evidence | Result |
| --- | --- | --- |
| Live build peer chosen from authenticated sessions/validated records, decoupled from floodfill store/fetch pair | `crates/i2pr-daemon/src/trial_destination.rs` adds `select_live_build_peer`/`select_dial_build_peer`/`decide_build_peer` with NTCP2 preference and validated record/version checks; live run delivered destination builds over NTCP2 and emitted its store at 17:41:12Z; unit tests prove live non-floodfill peer selection and non-validated refusal | passed |
| Bounded dial/wait/rotation and fresh wire IDs on rejection | `DialWait`, `BUILD_RETRY_DELAY_MS`, `DIAL_WAIT_TIMEOUT_MS`, rotation/skip, `clear_rejected_build`, fresh wire ID tests; live log shows waiting-for-session then admitted NTCP2 build; 4 `trial_destination` tests pass | passed |
| Gateway/lease source consistency | `trial_lease_source` test asserts selected build peer is lease source; live `store_floodfill_prefix=a0210853` with NTCP2 first hop `0f0395cb` | passed |
| Plan 589 gate before indexer lookup | Gate open 17:41:50.918Z with 552-record reload baseline, exploratory tunnel and 3 new floodfills; first indexer lookup 17:41:55.188Z | passed |
| Destination LeaseSet2 validation and page retrieval | 8 recovered `leaseset2` stores, 0 classic matches, 0 probe lookups completed, 0 SYN sent, 0 pages retrieved; source attribution above | blocked — first missing fact |
| Sanitized evidence, no pass claim, no raw secrets | No pass evidence file; checker self-test exit 0; clean log 0 secret/PEM/URL/error/panic markers; raw logs/overlay/seed uncommitted outside git | passed |
| Preserved gates/authorities | No change to Plan 587 fetch/checker, Plan 589/591 gate/retry, Plan 597 shutdown, Plan 604/ADR 0050 `R` gate, Plan 526 live-only `C`; floodfill/transit/SAM/I2CP/console off; `caps=f` absent; `router.version` stays `0.9.62`; `specs/support.toml` advertised count zero; no second router/local hosted indexer/clearnet fetch | passed |

## Verification

Local, this working tree, 2026-12-20. No CI claim. The live run used the built `target/debug/i2pr` binary from the working tree before the closure commit.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1` | exit 0, 13 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib exploratory_build -- --test-threads=1` | exit 0, 29 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib router_i2np -- --test-threads=1` | exit 0, 45 passed, 0 failed, 1 ignored |
| `bash scripts/check-public-join-indexer-page-evidence.sh --self-test` | exit 0 |
| bounded public-trial run (`run-indexer-619`) | `reason=page-not-retrieved`, `elapsed_seconds=1155`, `shutdown_clean=1`, `page_retrieved=0`, `gate_open=1`, `classic_leaseset=0` |
| in-budget sanitized counts | gate 17:41:50Z; 1 destination store emitted; 2 page fetches opened; 2 indexer lookups sent; 8 recovered `leaseset2` stores; 0 classic matches; 0 probe lookups completed; 0 SYN; 0 pages retrieved; 141 exploratory lookups and 35 new floodfills |
| post-run checks | identity mtime unchanged; TCP/UDP 17654 free; no i2pr processes; `git diff --exit-code -- docs/operations/public-trial/i2pr.toml` clean (md5 unchanged); clean log 0 secrets/panics/errors |

## What this plan does not claim

No shipped indexer page was retrieved, no streamable LeaseSet2 was accepted, no NTCP2-first-hop Streaming SYN occurred, and no HTTP 200 hosts page was observed. Plan 619 publishes no `B`/`C` and grants no `R`; `specs/support.toml` advertised count stays zero and `router.version` stays `0.9.62`. Plans 613, 614, 615, 616, 617, 618 and 587/589/591 closures and accepted ADRs are not rewritten. A retry is not authorized as an unchanged replay: the legacy LeaseSet2 signing/encryption validation gap (or selection of an Ed25519-signed indexer destination) needs its own plan-of-record and crypto review before any new bounded public window.
