# Plan 625 closure — type the return-path boundary and the own-inbound-tunnel echo

**Status: closed — `passed-typed-return-path-boundary-and-own-inbound-tunnel-echo`.** Infrastructure (observability) plus one bounded public-network measurement. Plan 624's first named next owner: the return-path boundary and own-inbound echo after an accepted own-OBEP delivery. Window 628 on unchanged identity `2ec1012d` and the unchanged committed trial file opened the Plan 589 gate at 08:08:25Z with TCP/UDP 17654 forwarded and recorded 689 inbound messages considered at the trial destination (116 accepted `TunnelData` outcomes, 117 recovered garlic messages, 390 typed `unknown_tunnel` errors, 1 `endpoint_role` error), 91 authenticated streaming packets and one accepted SYN-ACK on `notbob` (`6e27989e`), none on `i2p-projekt` (`a0ce38ce`, deadline), one own-inbound-tunnel echo attempt on an established NTCP2 link with accepted delivery but no echo received before its 180 s reply deadline, and 8 gateway probe attempts all `gateway_router_info_missing` with no accepted delivery. The return-path oracle records `no_ntcp2_link_router_info_missing` with `oracle_positive=0`; the window is recorded as **inconclusive** for the own-OBEP return-path separation and the token names the implemented boundary, corrected attribution, bounded echo and evidence checker, not an observed separation. `page_retrieved=0`; clean shutdown at 08:28:34Z with `integration_store_count=438`, identity mtime unchanged and ports free. Sanitized evidence `docs/operations/public-trial/ntcp2-return-path-boundary-2026-12-24.txt` passes `scripts/check-public-join-return-path-boundary-evidence.sh`.

- Plan: `plans/implementation/network-participation/625-type-the-return-path-boundary-and-the-own-inbound-tunnel-echo.md`
- Predecessor: Plan 624 (closed passed at `passed-typed-obep-gateway-boundary-counters-and-syn-timeout-oracle`; closure `plans/closure/network-participation/624-status.md` is authoritative and is not rewritten)
- Authority kept: Plans 622, 621, 620, 619, 616, 597, 589, ADR 0049, ADR 0050, ADR 0052, ADR 0054. Plan 619's blocked closure remains as written. Plan 624's 27-field `GatewayBoundaryCounts` contract, oracle, window 627 evidence file and checker remain valid and are not rewritten.
- Preserved: `router.version=0.9.62`, zero advertised `specs/support.toml` entries, `caps=f` refusal, SAM/I2CP/console/service-tunnel/transit/floodfill off.
- Reference pins: Java I2P `2.13.0` at `9134f808` and i2pd `2.61.0` at `635b013a`; unchanged, and this plan opened no reference checkout.
- Data: the trial data directory, identity `2ec1012d`, the unchanged committed `docs/operations/public-trial/i2pr.toml` (md5 `bff0042fc4d0279adf85fd9cf1e7374b`), the same uncommitted overlay as window 627, TCP/UDP `17654` forwarded to this host.
- Window: `run-indexer-628` (outside git); accepted evidence `docs/operations/public-trial/ntcp2-return-path-boundary-2026-12-24.txt`.
- Commit: the commit that adds this record, the implementation, the tests, the evidence, the checker, and the plan-header, registry, roadmap, README and tooling updates.

## What changed

No wire format, configuration key, dependency, crypto primitive, or `unsafe` code. One new daemon module, the bounded inbound-boundary and reply-attribution wiring, the echo control, the evidence file, the checker and documentation updates:

- `crates/i2pr-daemon/src/return_path_boundary.rs` (new) — bounded typed return-path counters, shutdown snapshot and pure oracle: `InboundOutcomeClass` (5 variants), `InboundErrorClass` (7), `InboundBoundaryCounts` (18 fields), `GarlicRejectionClass` (19 classes), `GarlicRejectionCounts`, `GarlicStreamingCounts` (14 counters plus rejection-class rows), `ReturnPathStageCounts`, `ReplyWaitBaseline`, `ProbeReplyTerminal`, `ProbeReplyCounts` (14 fields), `EchoCounter` (20 variants; 14 terminal labels), `EchoCounts` (21 fields), `ReturnPathDestinationSnapshot`, `ReturnPathBoundarySnapshot`, `ReturnPathBoundaryCounters` (`new`, `snapshot`, `log_snapshot`), `ReturnPathBoundaryOutcome` (9 variants) and `classify_return_path_boundary`; constants `MAX_RETURN_PATH_DESTINATION_PREFIXES = 8`, `MAX_PROBE_REPLY_WAITS = 8`, `RETURN_PATH_REPLY_WAIT_MS = 180_000`; module unit tests.
- `crates/i2pr-daemon/src/gateway_boundary.rs` — `GATEWAY_REPLY_WAIT_MS` removed (the return-path module owns the 180 s reply wait); `trial_syn_ack_seen()` is retained for tests under `#[cfg(test)]`; Plan 624's 27-field contract and oracle are unchanged.
- `crates/i2pr-daemon/src/trial_destination.rs` — `GatewayProbeSample` carries the destination prefix, the selected lease expiration and the per-destination baseline; per-attempt bounded reply waits (`MAX_PROBE_REPLY_WAITS`) with the 180 s deadline; exact post-acceptance same-destination attribution and typed `lease-expired-at-delivery`; inbound-boundary accounting in `process_inbound` / `accept_tunnel_payload` / `dispatch_garlic` (trial-phase gate, non-tunnel body, dispatch outcome/error class, garlic recovered/queue-full/dispatch-refused/authenticated/rejected by class, streaming accepted/rejected, SYN-ACK observed/accepted, per-destination stages); `OwnPublishedLease` capture and the bounded `advance_echo` control; `finalize_gateway_probe_on_shutdown`; corrected forward test `gateway_probe_ack_before_accepted_delivery_is_not_positive`; new tests for other-destination SYN-ACK, lease expiry, wait cancellation, delivery refusal, shutdown cancellation, echo round-trip, echo delivery/match, mismatch/deadline, typed echo failures and inbound-boundary counting.
- `crates/i2pr-daemon/src/lib.rs` — declares `mod return_path_boundary;`.
- `crates/i2pr-daemon/src/ssu2_owner_setup.rs`, `crates/i2pr-daemon/src/ssu2_supervision.rs` — create the single `ReturnPathBoundaryCounters` and call `runner.log_return_path_boundary_snapshot()` at shutdown after the gateway snapshot.
- `docs/operations/public-trial/ntcp2-return-path-boundary-2026-12-24.txt` — new sanitized evidence (197 lines, 14,319 bytes).
- `scripts/check-public-join-return-path-boundary-evidence.sh` — new evidence checker with `--self-test` and negative controls (50,756 bytes).
- `docs/architecture/tooling.md` — new checker row (`Floor: no | CI: no`) and inventory counts (88 top-level `check-*`, 91 with `scripts/interop/`, 82 checker rows).
- `docs/operations/public-trial/README.md` — truthful note on the 2026-12-24 observation, marked inconclusive.
- `plans/registry.md`, `plans/subsystems/network-participation-roadmap.md`, and the Plan 625 header — closure state and recorded outcome.
- `plans/closure/network-participation/625-status.md` — this record.

## Typed counters and snapshot

Bounded, sanitized to counts, booleans, field names and 8-character destination/gateway prefixes. No raw payload, key, hash or address; a leaf lock; no I/O under the lock; no state persists after the window.

- **Inbound boundary** (`inbound_*`, 18 fields): `inbound_considered`, `inbound_phase_gated`, `inbound_non_tunnel_body`, one counter per `InboundDispatchOutcome` variant (5), one per `InboundDispatchError` class (7: `unknown_tunnel`, `invalid_tunnel`, `endpoint_role`, `codec`, `unsupported_body`, `expired`, `no_active_inbound`), `inbound_outcome_total`, `inbound_error_total`, `inbound_partition_total`. Invariant: `inbound_partition_total == inbound_considered == inbound_phase_gated + inbound_non_tunnel_body + inbound_outcome_total + inbound_error_total`.
- **Garlic and Streaming** (`garlic_*`, `payloads_dequeued`, `streaming_*`, `synack_*`, `datagrams_accepted`, plus 19 typed rejection class rows): `garlic_recovered`, `garlic_dispatch_unavailable`, `garlic_queue_full`, `garlic_discarded_before_dispatch`, `garlic_dispatch_reports`, `garlic_dispatch_refused`, `garlic_authenticated`, `garlic_rejected_total`, `payloads_dequeued`, `streaming_packets_accepted`, `streaming_rejected`, `synack_observed`, `synack_accepted`, `datagrams_accepted`; rejection classes are the 19 `GarlicRejectionClass` labels (`structural`, `session_tag`, `ecies_authentication`, `ecies_other`, `payload`, `missing_sender_leaseset2`, `leaseset2_signature`, `leaseset2_freshness`, `leaseset2_destination`, `leaseset2_key_policy`, `leaseset2_blinded_policy`, `leaseset2_crypto`, `leaseset2_crypto_protocol`, `leaseset2_unsupported_signature_type`, `leaseset2_crypto_key`, `leaseset2_size`, `sender_key_mismatch`, `unknown_destination`, `other`).
- **Probe reply attribution** (`probe_reply_*`, 14 fields plus 19 rejection class rows): `probe_reply_accepted_deliveries`, `probe_reply_accepted_valid_lease`, `probe_reply_lease_expired_at_delivery`, `probe_reply_wait_starts`, `probe_reply_wait_refused`, `probe_reply_proven`, `probe_reply_unproven_deadline`, `probe_reply_cancelled`, `probe_reply_same_destination_synack_seen`, `probe_reply_other_destination_synack_ignored`, `probe_reply_pre_delivery_synack_ignored`, `probe_reply_same_destination_inbound_arrivals`, `probe_reply_same_destination_inbound_rejected`, `probe_reply_terminal_total`. Invariants: `proven + unproven_deadline + cancelled == wait_starts`; `wait_starts + wait_refused == accepted_valid_lease`; `terminal_total == lease_expired + wait_refused + proven + unproven_deadline + cancelled == accepted_deliveries`; `proven <= same_destination_synack_seen`; `same_destination_inbound_rejected <= same_destination_inbound_arrivals`; `gateway_inbound_ack_seen == proven`; `gateway_reply_deadline_elapsed == unproven_deadline`; `gateway_probe_unresolved >= lease_expired + wait_refused + probe_reply_cancelled`.
- **Echo control** (`echo_*`, 21 fields plus 14 terminal class rows): `echo_attempts`, `echo_dial_requested`, `echo_link_established`, `echo_delivery_accepted`, the typed no-listen failure counters (`echo_router_info_missing`, `echo_ntcp2_address_unusable`, `echo_dial_refused`, `echo_dial_deadline_elapsed`, `echo_delivery_queue_full`, `echo_delivery_resource_denied`, `echo_delivery_no_active_session`, `echo_delivery_too_large`, `echo_delivery_deadline_elapsed`, `echo_delivery_cancelled`), `echo_inbound_received`, `echo_late_dropped`, `echo_inbound_mismatch`, `echo_reply_deadline_elapsed`, `echo_cancelled`, `echo_unresolved`, `echo_terminal_total`. Invariant: the 14 terminal counters sum to `echo_terminal_total == echo_attempts <= 1`; `echo_link_established <= echo_attempts`; `echo_delivery_accepted + failure classes + echo_unresolved <= echo_link_established`; `echo_inbound_received + echo_reply_deadline_elapsed <= echo_delivery_accepted`.
- **Per-destination rows** (up to 8 prefixes): `destination_prefix`, `syn_sent`, `syn_ack_seen`, `request_sent`, `deadline`, `inbound_arrivals`, `rejected_total`; sums are bounded by the aggregate trial stages, garlic dispatch and rejection counts.
- **Per-gateway prefix rows** (up to 8 prefixes): each row carries the 28 gateway fields and `terminal_total=1`; rows sum exactly to the aggregate gateway snapshot and row count equals `probe_prefixes`.

At shutdown the aggregate snapshot is logged as the `return path boundary snapshot` line, followed by the garlic, probe-reply and echo lines, one line per destination prefix, one per inbound outcome and error class, one per echo terminal class, one per garlic and probe-reply rejection class, the two oracle fields, and one line per gateway prefix.

## Oracle

The pure oracle `classify_return_path_boundary` follows the explicit precedence below (it composes the unchanged `classify_gateway_boundary` for the probe-no-delivery row). A cause is named only from a counter that produced it; a silent timeout or ambiguous snapshot never names a gateway or destination cause.

| Precedence | Snapshot condition | Outcome | Window 628 observation |
| --- | --- | --- | --- |
| 1 | `probe_reply_lease_expired_at_delivery > 0` | `lease-expired-at-delivery` | not observed: counter 0 |
| 2 | `probe_attempts > 0`, `gateway_delivery_accepted == 0`, `probe_reply_accepted_deliveries == 0`, and the gateway outcome is a typed (a) no-link sub-reason or a typed (b) refusal | `ProbeNoDelivery(gateway outcome)` | **returned**: gateway outcome (a) `NoNtcp2Link(RouterInfoMissing)`; oracle label `no_ntcp2_link_router_info_missing`, `oracle_positive=0` |
| 3 | valid-lease delivery and a new same-destination post-acceptance SYN-ACK or typed inbound arrival | `own-obep-leg-observed` when the echo returned, else `own-gateway-control-unproven-with-trial-return` | not observed: no accepted delivery |
| 4 | `probe_reply_same_destination_inbound_rejected > 0` | `inbound-rejected-<first class in fixed order>` (fallback `other`) | not observed: 0 |
| 5 | echo received, valid-lease delivery, no new same-destination arrival, `unproven_deadline > 0` | `no-inbound-with-own-return-path-proven` | not observed: `echo_inbound_received=0` |
| 6 | echo not received and `synack_accepted > 0` | `own-gateway-control-unproven-with-trial-return` | condition would match (`echo_inbound_received=0`, `synack_accepted=1`), but precedence row 2 returns first |
| 7 | echo received | `own-gateway-return-path-proven` | not observed |
| 8 | echo not received, valid-lease delivery, no new same-destination arrival, `unproven_deadline > 0` | `no-inbound-return-path-unproven` | not observed: no accepted delivery |
| 9 | otherwise | `unresolved` | not returned |

The aggregate return-path snapshot logged at 08:28:32.903134Z records `oracle_outcome=no_ntcp2_link_router_info_missing oracle_positive=0`. Precedence row 2 is deterministic and does not force a return-path cause: with all 8 probe attempts ending `gateway_router_info_missing` and no accepted delivery, the probe-no-delivery row applies before the trial-return branch, so the echo and trial-return counters are recorded in the snapshot but do not change the oracle label.

## Pinned-source audit anchors and what they bound

The read-only audit ran against exact-pinned checkouts (Java I2P `2.13.0` at `9134f808`, i2pd `2.61.0` at `635b013a`; no pin changed and no reference source was modified):

- Java I2P: `OutboundTunnelEndpoint.java:69-134`, `OutboundMessageDistributor.java:34,71-108,138-175`, `TunnelDispatcher.java:540-574,590-634`, `TunnelGateway.java:75-128`, `InboundGatewayReceiver.java`, `InboundEndpointProcessor.java:54-72`; Streaming `PacketHandler.java:289-372`, `ConnectionManager.java:243-424`, `ConnectionPacketHandler.java:181-249`.
- i2pd: `Tunnel.cpp:612,627-636,705-726`, `TransitTunnel.cpp:65-75,101-108,129-133,654-659`, `I2NPProtocol.cpp:72-73,399-472`, `Streaming.cpp:2136-2162,2175-2186,308-318`.

These code paths bound the stages i2pr can own or observe: a remote gateway's `TunnelGateway` envelope handling and inbound-endpoint dispatch happen inside the remote router, the return cell is a `TunnelData` message delivered to i2pr's inbound endpoint, and the SYN/SYN-ACK state is a Streaming connection action. Therefore the counters in this plan observe only i2pr's own delivery-seam outcome, its own inbound dispatch/garlic/Streaming boundary, and the echo round trip at that boundary; they cannot observe the remote gateway's forwarding decision, the remote OBEP, or another router's state. The echo control is the only in-plan way to exercise the same own-lease path with a locally attributable message id.

## Public-window facts

- Window: `run-indexer-628`, one process on the trial data directory, unchanged committed `docs/operations/public-trial/i2pr.toml` (md5 `bff0042fc4d0279adf85fd9cf1e7374b`), overlay byte-identical to window 627, outside-git seed, TCP/UDP `17654` forwarded.
- Start `2026-12-24T08:07:35.224108406Z`; Plan 589 gate opened `08:08:25.419622655Z`; driver stop requested `08:18:26.624442385Z` (`reason=page-not-retrieved`); end `08:28:34.591735354Z`; elapsed 1259 s.
- `shutdown_clean=1`, `identity_mtime_unchanged=1` (before and after `2026-12-08 16:24:23.307307330 +0000`), `port_free=1`, trial-file md5 unchanged, `integration_store_count=438`.
- Gate and page: `gate_open=1`, `page_retrieved=0`, `classic_leaseset=0`, `lookups_sent=171`, `tunnels_installed=8`, `new_floodfills=77`, `ls2_validation_rejected=0`.
- Trial Streaming sends: 44 admitted, all 44 `transport="ntcp2"` (`Syn` 10, `Data` 1, `Ack` 33); 0 refused; 0 SSU2 sends.
- Trial stages (aggregate): `trial_syn_sent=2`, `trial_syn_ack_seen=1`, `trial_request_sent=1`, `trial_deadline=1`; the destination rows match these totals exactly.
- `i2p-projekt.i2p` (`a0ce38ce`): lookup at 08:08:28.075Z, page SYN over NTCP2 at 08:08:38.434Z, fetch ended 08:11:28.120Z with `reason="deadline"` and `syn_ack_seen=false`; 0 inbound arrivals.
- `notbob.i2p` (`6e27989e`): lookup at 08:11:28.122Z, page SYN over NTCP2 at 08:11:48.847Z, SYN-ACK at 08:11:49.625Z, request sent at 08:11:49.625Z with `request_bytes=91`, followed by 91 authenticated inbound streaming packets; the fetch ended at shutdown without a page.
- Inbound dispatch: `inbound_considered=689`, `inbound_phase_gated=9`, `inbound_non_tunnel_body=50`; outcome class rows `cell_accepted=116`, `database_store_complete=2`, `database_search_reply_complete=4`, `delivery_status_complete=0`, `garlic_complete=117` (`inbound_outcome_total=239`); error class rows `unknown_tunnel=390`, `invalid_tunnel=0`, `endpoint_role=1`, `codec=0`, `unsupported_body=0`, `expired=0`, `no_active_inbound=0` (`inbound_error_total=391`); `inbound_partition_total=689`.
- Garlic and Streaming: `garlic_recovered=117`, `garlic_dispatch_unavailable=0`, `garlic_queue_full=17`, `garlic_discarded_before_dispatch=0`, `garlic_dispatch_reports=91`, `garlic_dispatch_refused=0`, `garlic_authenticated=91`, `garlic_rejected_total=0`, `payloads_dequeued=91`, `streaming_packets_accepted=91`, `streaming_rejected=0`, `synack_observed=1`, `synack_accepted=1`, `datagrams_accepted=0`; all 19 garlic rejection class rows are 0.
- Probe reply: all 14 `probe_reply_*` fields are 0 (no delivery accepted, so no reply wait started); all 19 `probe_reply_rejection_class` rows are 0.
- Echo: `echo_attempts=1`, `echo_dial_requested=0`, `echo_link_established=1`, `echo_delivery_accepted=1`, `echo_inbound_received=0`, `echo_late_dropped=0`, `echo_inbound_mismatch=0`, `echo_reply_deadline_elapsed=1`, `echo_cancelled=0`, `echo_unresolved=0`, `echo_terminal_total=1`; every other echo failure-class counter is 0; the 14 echo terminal class rows carry only `reply_deadline_elapsed count=1`.
- Gateway probe: `probe_attempts=8`, `gateway_router_info_missing=8`, every other gateway terminal/class/delivery/link counter 0, `terminal_total=8`, `gateway_oracle_cause="no_ntcp2_link"`, `gateway_oracle_label=no_ntcp2_link_router_info_missing`.

### Trial-stage counts per destination

| Destination prefix | SYN sent | SYN-ACK seen | Request sent | Deadline | Inbound arrivals | Rejected |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `6e27989e` (`notbob`) | 1 | 1 | 1 | 0 | 91 | 0 |
| `a0ce38ce` (`i2p-projekt`) | 1 | 0 | 0 | 1 | 0 | 0 |

### Per-gateway probe counts

| Gateway prefix | Phase | Probe attempts | Terminal counter | Oracle row |
| --- | --- | ---: | --- | --- |
| `5a1e4c1b` | i2p-projekt | 1 | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `77eb51c0` | notbob | 1 | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `7de4f6bb` | notbob | 1 | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `7f76b940` | i2p-projekt | 1 | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `a57fbd3c` | notbob | 1 | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `b680f290` | notbob | 1 | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `d52cfe5d` | i2p-projekt | 1 | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `f07ff20f` | notbob | 1 | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |

Every other gateway counter on every prefix row is 0, every prefix row has `probe_attempts=1` and `terminal_total=1`, and no prefix recorded a dial, link, delivery or probe-reply counter. The eight prefixes are different from the eight window 627 prefixes; Plan 624's `f0beb2e9` and `f82a0981` were not sampled in window 628.

## Decision

The window produced typed counters at every return-path stage and the oracle named an outcome from them:

- **Aggregate oracle `no_ntcp2_link_router_info_missing`, `oracle_positive=0`.** All 8 probe attempts ended `gateway_router_info_missing`, so `gateway_delivery_accepted=0`, `probe_reply_accepted_deliveries=0` and precedence row 2 applies. The snapshot is not a return-path separation and does not name a gateway or destination cause.
- **Own-inbound boundary was live and typed.** All 689 considered messages partitioned into 9 phase-gated, 50 non-tunnel bodies, 239 outcomes and 391 errors; all 117 recovered garlic messages had 0 rejections; 91 streaming packets were accepted and one SYN-ACK on `notbob` was observed and accepted, while `i2p-projekt` sent its page SYN and reached its deadline with no inbound arrival.
- **Echo control executed once and reached its reply deadline.** The single echo attempt had an established NTCP2 link and an accepted delivery (`echo_dial_requested=0`, `echo_link_established=1`, `echo_delivery_accepted=1`), and the 180 s reply deadline elapsed with `echo_inbound_received=0`; `echo_terminal_total=1`. No echo message was dropped late or mismatched.
- **No probe delivery.** Eight sampled gateway prefixes had no validated RouterInfo in the local store, so no link was dialed and no per-probe reply wait started; the gateway oracle is (a) `no_ntcp2_link_router_info_missing`.

**What the counters prove.** At i2pr's own inbound boundary in window 628, every considered inbound message was accounted in one typed outcome-or-error class, 91 authenticated streaming packets and one accepted SYN-ACK arrived on `notbob`, no inbound arrival reached `i2p-projekt`, the one own-lease echo attempt had a live NTCP2 link and accepted delivery but no echo returned before 180 s, and all eight sampled gateway probe attempts lacked a validated RouterInfo so no probe delivery was accepted. The window shut down cleanly with the identity, committed trial file, overlay and port state unchanged.

**What the counters do not prove.** Whether the remote gateway forwarded the echo envelope, whether the echo construction or the trial destination's published lease was usable by that gateway, whether the gateway's inbound tunnel returned any cell, or whether a returned cell was lost before i2pr's inbound endpoint is unobserved; the window is inconclusive for the own-OBEP/return-path separation. No claim is made that any sampled gateway is reachable or unreachable. The nine-message residual between `garlic_recovered=117` and `garlic_dispatch_reports=91 + garlic_queue_full=17` (with 0 dispatch-refused, discarded or unavailable) is not attributed; the scalar counters do not partition recovered exactly and the checker asserts only the bounded `queue_full + reports + refused + discarded + unavailable <= recovered` relation. No page was retrieved.

**Named next owners.**

- **Own-inbound gateway/echo path.** The one bounded echo attempt used an established NTCP2 link and an accepted delivery to the trial destination's own published lease gateway but no echoed message reached i2pr's inbound endpoint before the 180 s reply deadline, while the trial path accepted authenticated traffic and a SYN-ACK on `notbob`. The cause (echo envelope/lease construction, remote gateway forwarding, gateway inbound tunnel, or the return path) is unobserved. A new plan-of-record must define a measurement that separates those without instrumenting the remote gateway, without `LocalZeroHop*` and without a synthetic LeaseSet; repeating window 628 unchanged is not a new fact.
- **RouterInfo acquisition/validation for the sampled gateway prefixes.** Eight new prefixes (`5a1e4c1b`, `77eb51c0`, `7de4f6bb`, `7f76b940`, `a57fbd3c`, `b680f290`, `d52cfe5d`, `f07ff20f`) all ended `gateway_router_info_missing`, blocking the accepted own-OBEP-delivery path; Plan 624's second named owner remains open. Plan 624's `f0beb2e9` and `f82a0981` return-path owner was not sampled in this window.
- **The (b) peer-termination seam** remains a separate successor (typed `TerminationReason` observation without a wire change), unchanged by this plan.

## Findings

| Severity | Finding |
| --- | --- |
| Critical | None. |
| High | None. |
| Medium | No counter, snapshot or oracle defect is shown in window 628: `inbound_partition_total=689` equals `inbound_considered`, `inbound_outcome_total=239` and `inbound_error_total=391` match their class rows, the echo terminal sum is 1, the gateway terminal sum is 8, and the destination rows sum to the aggregate trial stages. |
| Low / evidence limit | The oracle's probe-no-delivery precedence row returns before the trial-return branch: `echo_inbound_received=0` and `synack_accepted=1` would otherwise match `own-gateway-control-unproven-with-trial-return`, but with `probe_attempts=8`, `gateway_delivery_accepted=0` and gateway outcome (a) `RouterInfoMissing` the recorded outcome is `no_ntcp2_link_router_info_missing` (`oracle_positive=0`). The precedence is explicit and tested; it is recorded, not forced. |
| Low / evidence limit | Nine recovered garlic messages are not attributed by the scalar dispatch counters (117 recovered vs 91 dispatch reports + 17 queue-full + 0 refused/discarded/unavailable); the checker asserts the bounded inequality, not an exact partition. |
| Low / evidence limit | No probe delivery was accepted, so the per-probe 180 s reply-wait attribution and rejection-class counters are covered by deterministic tests only in this window; all 14 probe-reply fields and all 19 probe-reply rejection rows are 0. |
| Low / evidence limit | `gateway_delivery_accepted` remains a local delivery-seam outcome; remote gateway receipt and forwarding are unobserved. The (b) termination branch still has no daemon caller. |
| Open | The own-OBEP return-path separation remains unestablished; the own-inbound gateway/echo path is the first named next owner. |
| Open | Eight sampled gateway prefixes have no validated RouterInfo in the local store and could not be probed. |

## Requirement-to-evidence matrix

| Requirement | Evidence | Result |
| --- | --- | --- |
| 1. Bounded, sanitized return-path counters and shutdown snapshot accounting for every inbound outcome/error, garlic class, streaming packet and SYN-ACK per destination prefix, with terminal-sum invariants | `return_path_boundary.rs`: 18-field `InboundBoundaryCounts`, 19-class `GarlicRejectionCounts`, 14-field `ProbeReplyCounts`, 21-field `EchoCounts`, `classify_return_path_boundary`, `snapshot`/`log_snapshot`; construction in `ssu2_owner_setup.rs` and shutdown log in `ssu2_supervision.rs`; module tests; evidence snapshot/partition lines | passed |
| 2. Exact per-probe reply attribution; new same-destination post-acceptance SYN-ACK within 180 s required; pre-delivery or other-destination SYN-ACK not positive; typed lease expiry; cumulative test corrected forward | `trial_destination.rs`: `GatewayProbeSample`, per-attempt `advance_gateway_reply_waits`, `ProbeReplyCounts`; tests `gateway_probe_ack_before_accepted_delivery_is_not_positive`, `gateway_probe_other_destination_synack_is_not_positive`, `gateway_probe_lease_expired_at_delivery_is_typed_limit`, `gateway_probe_accepted_delivery_without_ack_is_no_inbound_syn_ack`, `gateway_probe_accepted_delivery_with_ack_is_remote_obep_leg`, `gateway_probe_reply_wait_cancelled_is_typed_terminal`; all 14 reply fields 0 in window 628 | passed |
| 3. Bounded own-inbound-tunnel echo over the published own lease and canonical `TunnelGateway` envelope; message-id match at i2pr's inbound endpoint; dropped before trial dispatch; one typed terminal; no `LocalZeroHop*`; no synthetic LeaseSet; trial path unchanged | `trial_destination.rs`: `OwnPublishedLease`, `EchoHandle`, `advance_echo`, `deliver_echo`, `MAX_PROBE_GARLIC`; tests `gateway_probe_source_never_uses_local_zero_hop`, `echo_probe_round_trips_through_gateway_envelope_with_message_id`, `echo_control_is_delivered_once_and_matched_at_inbound`, `echo_mismatch_is_not_counted_and_reply_deadline_is_typed`, `echo_failures_are_typed_and_terminal`; window echo counters and terminal sum 1 | passed |
| 4. Pure oracle proves its table and precedence (echo-proven positive control, positive own-OBEP leg, echo-proven no-return, unproven no-return, typed inbound rejection, lease expired, trial-return-with-echo-unobserved, unresolved); no silent timeout or ambiguous snapshot names a gateway or destination cause | `classify_return_path_boundary` + `ReturnPathBoundaryOutcome` (9 variants) + module tests; window `oracle_outcome=no_ntcp2_link_router_info_missing`, `oracle_positive=0`; checker replicates oracle precedence | passed |
| 5. One bounded public observation on the unchanged trial file and identity, TCP/UDP `17654` forwarded, one process, clean shutdown, identity unchanged, ports free; no local-only substitute | Window 628: gate open 08:08:25Z, 44 admitted NTCP2 trial sends, 8 probes, 1 echo, 689 inbound considered, `page_retrieved=0`; clean shutdown 08:28:34Z with `integration_store_count=438`, identity mtime unchanged, port free, trial md5 unchanged | passed |
| 6. Sanitized evidence accepted by the new checker (self-test and negative controls); Plan 624 evidence/checker still pass and are not rewritten | `docs/operations/public-trial/ntcp2-return-path-boundary-2026-12-24.txt` (197 lines); `scripts/check-public-join-return-path-boundary-evidence.sh --self-test` and file run exit 0; `scripts/check-public-join-gateway-boundary-evidence.sh --self-test` and window 627 file run exit 0 | passed |
| 7. No advertisement, `router.version`, support, configuration, dependency or crypto change; frozen pins and Plans 619-624 closures not rewritten | `router.version=0.9.62`, zero advertised `specs/support.toml` entries, `caps=f` refused, committed trial md5 unchanged, overlay identical to window 627, pins `9134f808`/`635b013a` unchanged; Plans 619-624 untouched | passed |
| 8. Inconclusive windows record the exact limit and name the next owner; no forced cause or unchanged replay of window 627 | This closure records `no_ntcp2_link_router_info_missing`, `oracle_positive=0`, `echo_inbound_received=0`, all 8 probes `gateway_router_info_missing`, the limits and the named next owners; Plan 625 ran one window only and did not replay window 627 | passed as recorded |

## Compatibility and migration

No wire, configuration, dependency, runtime behavior, or migration change. The frozen reference pins, the committed trial file, the overlay and the identity are unchanged. The plan adds the counter/oracle module, the bounded inbound-boundary/reply-attribution wiring, the echo control, the evidence file, the checker, the README note and the plan-header, registry, roadmap and tooling updates. The counters keep no state after the window and persist no RouterInfo, key, seed or payload. Plan 624's 27-field contract, oracle, window 627 evidence file and checker remain valid.

## Verification

Local, this working tree, 2026-12-24. No CI claim. The sibling builds and the public window ran on the implementation tree before the documentation, evidence and checker updates; no production Rust file changed after that build. The fmt, workspace check, daemon-lib tests, tunnel tests and clippy rows were re-run on the final source tree after the documentation, evidence and checker updates, and the checker, planning, tooling, registry and hygiene commands ran on the final tree as well.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo check --locked --workspace --all-targets` | exit 0, zero warnings |
| `cargo build --locked -p i2pr-app-fixture -p i2pr-apphost -p i2pr-appd -p i2pr-appctl` | exit 0 |
| `cargo rustc --locked -p i2pr-app-fixture --bin i2pr-app-fixture -- -C target-feature=+crt-static` and copy to `target/debug/i2pr-app-fixture-secured`, then `cargo build --locked -p i2pr-app-fixture --bin i2pr-app-fixture` | exit 0 |
| `cargo test --locked -p i2pr-daemon --lib -- --test-threads=1` | 1213 passed, 0 failed, 3 ignored |
| `cargo test --locked -p i2pr-tunnel --all-targets` | unit tests 401 passed; `plan111_reference_vectors` 5 passed |
| `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` | exit 0, zero warnings |
| `bash -n scripts/check-public-join-return-path-boundary-evidence.sh` | exit 0 |
| `bash scripts/check-public-join-return-path-boundary-evidence.sh --self-test` | exit 0 (silent on success; all negative controls rejected) |
| `bash scripts/check-public-join-return-path-boundary-evidence.sh docs/operations/public-trial/ntcp2-return-path-boundary-2026-12-24.txt` | exit 0 (silent on success) |
| `bash scripts/check-public-join-gateway-boundary-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-gateway-boundary-evidence.sh docs/operations/public-trial/ntcp2-gateway-boundary-2026-12-23.txt` | exit 0 |
| `python3 scripts/check-tooling-inventory.py` and `--self-test` | passed |
| `python3 scripts/check-global-plan-number-uniqueness.py` | passed |
| `python3 scripts/check-plan-registry-drift.py` | passed |
| `python3 -m unittest discover -s tests/planning -p 'test_*.py'` | passed |
| `python3 scripts/check-doc-paths.py` | passed |
| `python3 scripts/check-comment-hygiene.py` | passed |
| `git diff --check` | exit 0 |
| Sanitizer scan over the accepted evidence file and this closure | 0 IPv4 literals, 0 URLs, 0 64-hex hashes, 0 PEM key blocks; only 8-hex prefixes, field names and counts |
| Sanitizer scan over the diff and new files | IPv4, URL, 64-hex and PEM-header strings occur only in the checker `--self-test` negative controls; none appears in the evidence file, this closure, the new module, the registry/roadmap rows or added production/doc lines |

## What this plan does not claim

No complete diagnosis of the `i2p-projekt.i2p` SYN timeout and no proof of the own-OBEP return-path separation: the window is inconclusive (`oracle_outcome=no_ntcp2_link_router_info_missing`, `oracle_positive=0`). No claim that the remote gateway forwarded or dropped the echo envelope, that the trial destination's published lease or echo construction was accepted remotely, that the gateway's inbound tunnel returned a cell, or that a returned cell was lost on the return path: all are unobserved. No claim that any of the eight sampled gateway prefixes is reachable or unreachable; no link was dialed because no validated RouterInfo was present locally. No claim that the nine-message garlic residual has a specific cause. No page retrieval in window 628 and no claim that `i2p-projekt` is unreachable or that its gateway is at fault. No claim about any remote OBEP or router state. No advertisement, support entry, capability, configuration, identity, trial-file or operator-trial change. No second router, no localhost zero-hop path, no synthetic LeaseSet, no local fixture as evidence, no second window under this plan and no replay of window 627 unchanged.

## Roadmap disposition

Closed passed as infrastructure (observability) plus one bounded public-network measurement, with the window recorded as inconclusive for the own-OBEP return-path separation; Plan 624's closure remains authoritative and is not rewritten. The registry row and roadmap §4/§7/§8 record the same outcome, the `no_ntcp2_link_router_info_missing` oracle with `oracle_positive=0`, the eight `gateway_router_info_missing` prefixes, the one linked-and-delivered echo with no received echo before its 180 s reply deadline, the 91 authenticated streaming packets and one accepted SYN-ACK on `notbob`, and the named next owners: the own-inbound gateway/echo path, RouterInfo acquisition/validation for the sampled gateway prefixes, and the separate (b) peer-termination seam.
