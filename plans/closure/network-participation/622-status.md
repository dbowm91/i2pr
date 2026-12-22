# Plan 622 closure — trial-destination NTCP2 first hop and hybrid ECIES delivery

**Status: closed — `passed-public-ntcp2-first-hop-indexer-page`.** Capability, corrective successor to blocked Plan 619. One bounded public-trial window on unchanged identity `2ec1012d` and the unchanged committed trial file retrieved the `notbob.i2p` page over an NTCP2 first hop with HTTP 200, 261,936 body bytes and 486 entries; the Plan 589 gate opened at 06:34:11.184Z, all 52 in-budget trial Streaming sends were admitted over `ntcp2`, and the sanitized evidence passes `scripts/check-public-join-indexer-page-evidence.sh`. The `i2p-projekt.i2p` SYN was sent over NTCP2 but received no SYN-ACK before the 180-second deadline — recorded as an open observation, not a pass. Shutdown was clean at 06:47:26Z with 711 records, identity unchanged and TCP/UDP 17654 free. No advertisement; no second router, hosted indexer, local fixture, or clearnet fetch was used.

- Plan: `plans/implementation/network-participation/622-corrective-trial-destination-first-hop-and-hybrid-ecies-delivery.md`
- Predecessor: `plans/closure/network-participation/619-status.md` (blocked at `blocked-page-not-retrieved`; unchanged and not rewritten)
- Companion: Plan 621 (verification-only legacy LeaseSet2 signatures), whose implementation and closure land separately; window 626 is shared evidence for both plans, and neither rewrites the other's closure.
- Preserved: Plan 615 and ADR 0052, Plan 589's integration gate, Plan 591's dropped-tunnel retry, Plan 597's shutdown admission, Plan 587's fetch/addressbook/Streaming path and checker, Plan 526's live-only `C`, ADR 0050's `R` gate, Plan 614 and Plan 618 closures, `deliver_inner`'s existing SSU2 fallback for other callers, `router.version=0.9.62`, zero advertised `specs/support.toml` entries, and `caps=f` refusal.
- Evidence: `docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt`, accepted by `bash scripts/check-public-join-indexer-page-evidence.sh`; its `--self-test` passes.
- Driver: `run-indexer-624-driver.sh` reused for `run-indexer-626` under `/home/sugarwookie/.local/share/i2pr-public-trial/`; it stops on a retrieved page, the Plan 589 early stops, 480 seconds after the gate, or a typed rejection, then requests graceful shutdown.
- Identity: `2ec1012d`; `router.identity` mtime `2026-12-08 16:24:23.307307330 +0000` unchanged before and after.
- Trial file: `docs/operations/public-trial/i2pr.toml` byte-identical before and after (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); the uncommitted overlay was copied byte-identically from the Plan 619 window and kept floodfill, both `publish_bound_address` keys, `ssu2.advertise`, SAM, I2CP, console, service tunnels, and transit off.
- Data directory: the public-trial directory on this workstation; `netdb store count at shutdown integration_store_count=711`.
- Run directory: `run-indexer-626` under `/home/sugarwookie/.local/share/i2pr-public-trial/`; `window.log`, `window.clean.log`, `status.txt`, `retrieved-line.txt`, the overlay and `indexer-seed-619.txt` are uncommitted artifacts outside git. Windows 621–625 are the pre-corrective attempts.
- Commit: the commit that adds this record, the Plan 622 plan/code/tests, the sanitized evidence, the public-trial README note, and the registry/roadmap updates. The live run used the working tree's built binary before that commit; the tree also contained the uncommitted Plan 621 verification change, committed separately.

## What the run showed

One process ran from 06:33:13.647Z on the unchanged committed trial file with the uncommitted overlay and outside-git seed. The identity loaded at 06:33:13.653Z as `router_prefix=2ec1012d`, and the local signed LeaseSet2 store was emitted at 06:33:44.943Z through the outbound tunnel tier `ntcp2-leaseset` with `first_hop_transport="ntcp2"`. The Plan 589 gate opened at 06:34:11.184Z:

```text
2026-12-22T06:34:11.184397Z  INFO i2pr_daemon::ssu2_supervision: indexer integration gate open integration_gate=1 new_floodfills=3 exploratory_tunnel=1
```

The driver requested the stop at 06:37:20.879Z, seconds after the page was retrieved, and graceful shutdown finished at 06:47:26.843Z (`elapsed_seconds=853`). The in-budget counts below exclude the drain (the post-shutdown `status.txt` totals include 56 more exploratory lookups, 2 tunnel installs and 4 floodfills stored during drain: 86/6/24 total).

### In-budget events (before the 06:37:20.879Z stop request)

| Event | Evidence | Result |
| --- | --- | --- |
| exploratory tunnels installed | 4 in-budget `exploratory tunnel installed` (6 after drain) | reached |
| post-baseline floodfills stored | 20 in-budget `new floodfill RouterInfo stored` (24 after drain); gate line `new_floodfills=3` | reached |
| exploratory lookups sent | 30 in-budget `exploratory DatabaseLookup sent` (86 after drain) | reached |
| trial Streaming sends admitted | 52 in-budget `trial streaming send admitted`, every line `transport="ntcp2"` (Syn 10, Data 1, Ack 41); 0 refused | reached — no SSU2 trial send |
| shipped destination lookups | 2: `a0ce38ce` at 06:34:11.199Z and `6e27989e` at 06:37:11.204Z, both to `peer_prefix="7a30bc0b"` | reached |
| indexer page SYN sent | 2, both `first_hop_transport="ntcp2"` (`i2p-projekt` 06:34:11.718Z; `notbob` 06:37:11.579Z) | reached |
| indexer page SYN-ACK received | 1: `notbob` 06:37:15.333Z, `first_hop_transport="ntcp2"` | reached |
| indexer page request sent | 1: `notbob` 06:37:15.333Z, `request_bytes=91` | reached |
| indexer page retrieved | 1: `notbob` 06:37:20.421Z | passed |
| typed validation rejections | 0 `indexer leaseset2 validation rejected`; 0 classic LeaseSet matches | absent |

### Per-indexer outcome

| Indexer | Lookup | SYN | Outcome |
| --- | --- | --- | --- |
| `i2p-projekt.i2p` (prefix `a0ce38ce`) | 06:34:11.199Z | 06:34:11.718Z over NTCP2 | `indexer page fetch ended` 06:37:11.200Z: `syn_sent=true syn_ack_seen=false request_sent=false response_bytes=0 reason="deadline"` — **no SYN-ACK; open observation** |
| `notbob.i2p` (prefix `6e27989e`) | 06:37:11.204Z | 06:37:11.579Z over NTCP2 | SYN-ACK 06:37:15.333Z; request 91 bytes 06:37:15.333Z; retrieved 06:37:20.421Z: `tier="ntcp2-indexer" indexer=notbob page_retrieved=1 http_status=200 body_bytes=261936 entries=486 destination_prefix=6e27989e first_hop_transport="ntcp2"` — **passed** |

### Pre-corrective windows on the same identities

| Window | What it showed | Missing fact |
| --- | --- | --- |
| 621 (14:05–14:25Z) | 0 typed validation rejections after Plan 621's verifier; page not retrieved; no page-stage instrumentation yet | destination observability |
| 622 (15:58–16:20Z) | `i2p-projekt` SYN sent over NTCP2; then `trial streaming send refused stage="compose" reason=... ECIES pending-handshake capacity 8 exhausted` at 16:03:18Z and 16:06:45Z; `notbob` never sent | pending handshake lifetime, page stages |
| 623 (18:34–18:54Z) | Both SYNs sent over **SSU2**; no SYN-ACK | NTCP2-only first hop |
| 624 (22:52–23:11Z) | Both SYNs sent over NTCP2; no SYN-ACK | hybrid bound New Session application clove (and first-hop selection not pinned) |
| 625 (03:38–04:00Z) | Both SYNs over **SSU2**; `notbob` SYN-ACK and 91-byte request over SSU2; no accepted page | trial first hop must be NTCP2 (Plan 619's live-session fallback fixed the build peer to an SSU2 session before any NTCP2 link was live) |

### Sanitized observation fields

```text
reason=page-retrieved
start=2026-12-22T06:33:13.647687673Z
gate_open=1
gate_opened=2026-12-22T06:34:11.184397000Z
stop_requested=2026-12-22T06:37:20.879238921Z
end=2026-12-22T06:47:26.843132291Z
elapsed_seconds=853
in_budget_exploratory_lookups=30
in_budget_exploratory_tunnels=4
in_budget_new_floodfills=20
in_budget_trial_streaming_sends=52
in_budget_trial_streaming_ssu2_sends=0
in_budget_indexer_lookups=2
in_budget_page_syn_sent=2
in_budget_page_syn_ack=1
in_budget_page_request_sent=1
in_budget_ls2_validation_rejected=0
classic_leaseset=0
page_retrieved=1
http_status=200
body_bytes=261936
entries=486
destination_prefix=6e27989e
first_hop_transport=ntcp2
shutdown_clean=1
integration_store_count=711
identity_mtime_unchanged=1
port_free=1
```

The post-shutdown `status.txt` totals (`lookups_sent=86`, `tunnels_installed=6`, `new_floodfills=24`, `shutdown_clean=1`, `page_retrieved=1`, `identity_mtime_unchanged=1`, `port_free=1`, all rejection counters 0) are reported separately and are not used as in-budget counts. The clean log has 0 validation rejections, 0 `classic_leaseset` matches, 0 trial send refusals, and no secret/PEM/URL/hash markers in the evidence.

## Requirement-to-evidence matrix

| Requirement | Evidence | Result |
| --- | --- | --- |
| Trial builds and sends cannot fall back to SSU2 | `deliver_ntcp2_only_with_ticket` in `router_i2np.rs`; trial build path `submit_ntcp2_only`; `deliver_dispatch_with_ticket_checked` requires `RouterDeliveryTransport::Ntcp2`; live window has 52/52 trial sends `transport="ntcp2"` and 0 refused | passed |
| Build peers are live NTCP2 peers; dial candidates are NTCP2-admissible | `select_live_build_peer` uses only `live_ntcp2_peers`; `select_dial_build_peer` requires `admit_ntcp2_dial_target(record, true)`; tests `live_ntcp2_peer_is_selected_without_a_session_peer_list`, `ssu2_only_peer_is_never_a_dial_build_candidate`; live window: 2/2 page SYNs over NTCP2 | passed |
| A trial build waits for an NTCP2 link instead of submitting into SSU2 | `ntcp2_link_wait` gate in `try_begin_builds` requests a bounded dial and retries; `deliver_ntcp2_only_requests_dial_and_never_uses_ssu2` proves no SSU2 receives bytes; window 625's SSU2-built pages became 626's NTCP2-only sends | passed |
| A type-6 remote receives the application clove in the bound New Session | `plan_127_hybrid_bound_new_session_carries_the_application_clove`: hybrid NS, clove count 2, B surfaces the application payload without a second message; `application_deferred` removed; `plan124`/`plan129`–`plan132` updated; `notbob` (type-6 mask 80) SYN-ACK and page retrieved in window 626 | passed |
| Pending handshakes expire at the 15-second establish timeout with reply-tag rollback | `PENDING_HANDSHAKE_TIMEOUT_SECONDS = 15`; `plan_126_pending_handshake_expires_at_establish_timeout` (capacity still enforced at 15 s, fresh handshake at 16 s); tag rollback in `install_pending`; window 626 has zero capacity refusals | passed |
| Indexer-page stages are observable and sanitized | `destination_streaming.rs` logs SYN/first-hop, SYN-ACK, request bytes, typed refusals, response bytes and cancellation break; window 626 logs both SYNs over NTCP2, one SYN-ACK, one 91-byte request, one retrieved page | passed |
| Deterministic tests and checks are green | `i2pr-crypto` all-targets; `i2pr-netdb` all-targets (348 lib + suites); `i2pr-client` all-targets (159 lib + suites incl. 10 `plan126`, 17 `plan127`); daemon `trial_destination::tests` 14, `exploratory_build::tests` 23, `router_i2np::tests::deliver` 6, `destination_tunnel_unit` 57, `lookup_target_version_boundary` 12, `streaming_tunnel_external` 4 passed / 1 ignored; `cargo clippy ... -D warnings` exit 0; `cargo fmt --all --check` exit 0 | passed (local) |
| One bounded public window with accepted sanitized evidence | `docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt` passes `scripts/check-public-join-indexer-page-evidence.sh`; gate open 06:34:11.184Z; page retrieved 06:37:20.421Z; clean shutdown; identity unchanged; ports free | passed |
| No advertisement or authority change | `router.version=0.9.62`, zero advertised support entries, `caps=f` refused, SAM/I2CP/console/service tunnels/transit/floodfill off; committed trial file md5 unchanged | held |
| `i2p-projekt` outcome recorded truthfully | SYN over NTCP2 at 06:34:11.718Z; deadline at 06:37:11.200Z with `syn_ack_seen=false`; no page claimed | open observation |

## Findings, limitations, and named next step

- **No critical or high findings remain in the Plan 622 scope.** The trial destination no longer selects or delivers over SSU2, the hybrid bound New Session carries the application clove, and pending handshakes no longer pin the table.
- **Open observation — `i2p-projekt.i2p`.** Its LeaseSet2 validates (0 typed rejections since Plan 621's verifier) and its SYN leaves over NTCP2, but no SYN-ACK arrived before the 180-second deadline in window 626. **Named next bounded step:** a successor plan owns a pinned-source audit of `i2p-projekt`'s published NTCP2 address and lease gateways in the trial NetDB, and one bounded dial/observation that distinguishes (a) no NTCP2 link to its router, (b) its router rejecting the outbound link, and (c) the inbound gateway/tunnel not returning a SYN-ACK, using typed counters; no production change is authorized here and no identical window is repeated without new information.
- **Tooling limit:** the i2pd external Streaming qualification remains `#[ignore]` and was not run; its message-id literals were corrected to satisfy the coordinator's distinct-message-id rule, and no external qualification is claimed.
- **Scope limit:** this is one page from one indexer on the public network; it is not an advertisement, a support-inventory entry, or a claim about `i2p-projekt` or transit/floodfill behavior.

## Roadmap disposition

Closed passed. Plan 619's blocked closure is not rewritten; the corrective lands here. Plan 621's closure is committed separately and cites the same window evidence with its own verification tests. The roadmap §7 rows and §4/§8 narrative record the pass and the `i2p-projekt` open observation.
