# Plan 624 closure — type the OBEP/gateway boundary and the SYN-timeout causes

**Status: closed — `passed-typed-obep-gateway-boundary-counters-and-syn-timeout-oracle`.** Infrastructure (observability) plus one bounded public-network measurement. Plan 623's named next owner: bounded typed counters and a pure oracle at the only OBEP/gateway boundary this router can own. Window 627 on the unchanged identity `2ec1012d` and the unchanged committed trial file opened the Plan 589 gate at 16:37:09Z and recorded 8 probe attempts across 8 gateway prefixes (6 `gateway_router_info_missing`; 2 dialed and linked with an accepted `TunnelGateway` delivery and an elapsed 60-second reply deadline; 0 typed terminations, 0 delivery refusals, 0 `unresolved`) and 25 admitted trial Streaming sends over NTCP2 (1 refused, `NoActiveSession`), with `page_retrieved=0`. The pure oracle classifies the aggregate snapshot as (c) `no_inbound_syn_ack`; the six missing-RouterInfo prefixes are (a) at per-prefix level. No prefix recorded (b) or the positive `remote_obep_leg` row. Clean shutdown at 16:55:18Z with `integration_store_count=303`, identity mtime unchanged and ports free. Sanitized evidence `docs/operations/public-trial/ntcp2-gateway-boundary-2026-12-23.txt` passes `scripts/check-public-join-gateway-boundary-evidence.sh`.

- Plan: `plans/implementation/network-participation/624-type-the-obep-gateway-boundary-and-the-syn-timeout-causes.md`
- Predecessor: Plan 623 (closed passed at `passed-pinned-source-ntcp2-address-and-lease-gateway-audit`; closure `plans/closure/network-participation/623-status.md` is authoritative and is not rewritten)
- Authority kept: Plans 622, 621, 620, 619, 616, 597, 589, ADR 0049, ADR 0050, ADR 0052, ADR 0054. Plan 619's blocked closure remains as written.
- Preserved: `router.version=0.9.62`, zero advertised `specs/support.toml` entries, `caps=f` refusal, SAM/I2CP/console/service-tunnel/transit/floodfill off.
- Reference pins: Java I2P `2.13.0` at `9134f808` and i2pd `2.61.0` at `635b013a`; unchanged, and this plan opened no reference checkout.
- Data: the trial data directory (`netdb/routers` 3,926 files; the trial `netdb` holds only `routers`), identity `2ec1012d`, the unchanged committed `docs/operations/public-trial/i2pr.toml` (md5 `bff0042fc4d0279adf85fd9cf1e7374b`), TCP/UDP `17654` forwarded to this host.
- Window: `run-indexer-627` (outside git); accepted evidence `docs/operations/public-trial/ntcp2-gateway-boundary-2026-12-23.txt`.
- Commit: the commit that adds this record, the implementation, the tests, the evidence, the checker and the plan-header, registry and roadmap updates.

## What changed

No wire format, configuration key, dependency, crypto primitive, or `unsafe` code. One new daemon module, one bounded seam change, and the typed trial-stage counters:

- `crates/i2pr-daemon/src/gateway_boundary.rs` (new) — the bounded typed counters, the shutdown snapshot, the typed outcome labels and the pure oracle: `GatewayTerminationClass`, `GatewayBoundaryCounter`, `GatewayBoundaryCounts` (27 fields), `GatewayBoundaryCounters` (`new`, `begin_attempt` one attempt per gateway prefix per window, `note`, `note_trial_stage`, `trial_syn_ack_seen`, `snapshot`, `log_prefix`, `log_snapshot`), `TrialStage`, `TrialStageCounts`, `GatewayBoundarySubReason`, `GatewayRejectionLabel`, `GatewayBoundaryOutcome`, `classify_gateway_boundary`, `classify_gateway_boundary_counts`; 13 module unit tests.
- `crates/i2pr-daemon/src/trial_destination.rs` — captures one `GatewayProbeSample` (selected lease gateway and tunnel id, composed `garlic_i2np_bytes`) per admitted trial Streaming send, bounded by `MAX_GATEWAY_PROBE_SAMPLES` and one attempt per gateway prefix; runs the probe: validated record lookup, `admit_ntcp2_dial_target`, one `request_outbound_dial`, a 30-second link wait, the canonical `wrap_tunnel_gateway_envelope` delivery through `deliver_ntcp2_only_with_ticket`, a 60-second reply wait; records exactly one terminal counter on every path, cancels and snapshots at shutdown; deterministic probe tests.
- `crates/i2pr-daemon/src/peer_reconcile.rs` — `validated_record`: one validated record for a router hash.
- `crates/i2pr-daemon/src/transit_compose.rs` — `wrap_tunnel_gateway_envelope` is `pub(crate)`; the canonical `TunnelGateway` encoder is reused, not duplicated.
- `crates/i2pr-daemon/src/lib.rs` — `resolve_outbound_dial_candidates`: an explicit `requested_peer` resolves one validated record from the bootstrap store by `RouterHash`; the periodic wake keeps `validated_router_info_snapshot()` and its 256-record bound; deterministic test.
- `crates/i2pr-daemon/src/ssu2_owner_setup.rs`, `crates/i2pr-daemon/src/ssu2_supervision.rs` — create the single `GatewayBoundaryCounters` and finalize/log its snapshot at shutdown.
- `crates/i2pr-daemon/src/destination_streaming.rs`, `crates/i2pr-daemon/src/stream_probe.rs` — `TrialStage` counts on the unchanged trial path (`SynSent`, `SynAckSeen`, `RequestSent`, `Deadline`); the trial send/compose path, build peer selection and page behavior are unchanged.
- `docs/architecture/tooling.md` — the new checker row (`Floor: no | CI: no`) and the inventory counts.
- `scripts/check-public-join-gateway-boundary-evidence.sh` — the evidence checker with `--self-test` and negative controls.

## Typed counters and snapshot

Bounded, sanitized to counts, booleans, field names and 8-character gateway prefixes. Every probe attempt ends in exactly one terminal counter; the deterministic invariant is that the 15 terminal counters sum to `probe_attempts`.

- `probe_attempts`
- (a) sub-reasons: `gateway_router_info_missing`, `gateway_ntcp2_address_unusable`, `gateway_dial_request_refused`, `gateway_dial_deadline_elapsed`
- dial and link: `gateway_dial_requested`, `gateway_link_established`
- (b) termination: `gateway_termination_received` plus `gateway_termination_normal`, `gateway_termination_banned`, `gateway_termination_clock_skew`, `gateway_termination_incompatible_options`, `gateway_termination_incompatible_signature_type`, `gateway_termination_router_info_signature_failure`, `gateway_termination_router_info_static_key_failure`, `gateway_termination_other`, and `gateway_termination_unobserved`
- (b) refusals and (c): `gateway_delivery_accepted`, `gateway_delivery_queue_full`, `gateway_delivery_resource_denied`, `gateway_delivery_no_active_session`, `gateway_delivery_too_large`, `gateway_delivery_deadline_elapsed`, `gateway_delivery_cancelled`, `gateway_inbound_ack_seen`, `gateway_reply_deadline_elapsed`
- `gateway_probe_unresolved`

The terminal sum is the four (a) sub-reasons, `gateway_termination_received`, `gateway_termination_unobserved`, the six delivery refusals, `gateway_inbound_ack_seen`, `gateway_reply_deadline_elapsed`, and `gateway_probe_unresolved`; the per-class termination counters are subdivisions of `gateway_termination_received` and are not added a second time.

The snapshot (`GatewayBoundarySnapshot`) carries the aggregate `probe` counts, the trial path's `TrialStageCounts` (`trial_syn_sent`, `trial_syn_ack_seen`, `trial_request_sent`, `trial_deadline`), and one `GatewayPrefixSnapshot` per 8-character gateway prefix with its own counts. `begin_attempt` admits one attempt per gateway prefix per window and `snapshot` at shutdown logs both the aggregate snapshot and each prefix line.

## Oracle

The pure oracle `classify_gateway_boundary` / `classify_gateway_boundary_counts` follows the table. A cause is named only from a counter that produced it; a log line alone never names one.

| Snapshot at the i2pr-owned OBEP boundary | Outcome named | Window 627 observation |
| --- | --- | --- |
| `gateway_link_established == 0` with `gateway_router_info_missing`, `gateway_ntcp2_address_unusable`, `gateway_dial_request_refused`, or `gateway_dial_deadline_elapsed` | (a) no NTCP2 link; its typed sub-reason is recorded | six prefixes (`0bad1ad2`, `e85a9aa9`, `69c54857`, `922a014d`, `4747321e`, `bac46ff2`) recorded `gateway_router_info_missing=1` with every other counter 0: (a) `RouterInfoMissing` |
| link established, then a peer `TerminationReason` or a refused `RouterDeliveryOutcome` on a live link | (b) the gateway rejected the outbound link; the typed label is recorded | not observed: `gateway_termination_received=0` and every termination class 0; `gateway_delivery_queue_full=0`, `resource_denied=0`, `no_active_session=0`, `too_large=0`, `deadline_elapsed=0`, `cancelled=0`; the two accepted deliveries were not refused |
| `gateway_delivery_accepted` and `gateway_inbound_ack_seen == 0` at the reply deadline | (c) the gateway's inbound tunnel did not return a SYN-ACK | two prefixes (`f0beb2e9`, `f82a0981`) recorded `gateway_dial_requested=1`, `gateway_link_established=1`, `gateway_delivery_accepted=1`, `gateway_reply_deadline_elapsed=1`, `gateway_inbound_ack_seen=0`: (c) `NoInboundSynAck`; the aggregate snapshot also classifies (c) `no_inbound_syn_ack` |
| `gateway_delivery_accepted` and `gateway_inbound_ack_seen == 1` | `remote-obep-leg` — positive at i2pr's OBEP boundary | not observed: `gateway_inbound_ack_seen=0`; the 16:40:40.624 SYN-ACK is the trial connection's `notbob` SYN-ACK, after both reply deadlines |
| a dial ending silently with no typed termination and no typed refusal (`gateway_probe_unresolved`) | `unresolved` | not observed: `gateway_probe_unresolved=0`; `terminal_total=8` equals `probe_attempts=8` |

Aggregate snapshot logged at 16:55:16.802136Z: `probe_attempts=8 gateway_router_info_missing=6 gateway_ntcp2_address_unusable=0 gateway_dial_requested=2 gateway_dial_request_refused=0 gateway_link_established=2 gateway_dial_deadline_elapsed=0 gateway_termination_received=0 gateway_termination_normal=0 gateway_termination_banned=0 gateway_termination_clock_skew=0 gateway_termination_incompatible_options=0 gateway_termination_incompatible_signature_type=0 gateway_termination_router_info_signature_failure=0 gateway_termination_router_info_static_key_failure=0 gateway_termination_other=0 gateway_termination_unobserved=0 gateway_delivery_accepted=2 gateway_delivery_queue_full=0 gateway_delivery_resource_denied=0 gateway_delivery_no_active_session=0 gateway_delivery_too_large=0 gateway_delivery_deadline_elapsed=0 gateway_delivery_cancelled=0 gateway_inbound_ack_seen=0 gateway_reply_deadline_elapsed=2 gateway_probe_unresolved=0 terminal_total=8 trial_syn_sent=2 trial_syn_ack_seen=1 trial_request_sent=1 trial_deadline=1 oracle_cause="no_inbound_syn_ack" oracle_label=no_inbound_syn_ack`.

## Public-window facts

- Window: `run-indexer-627`, one process on the trial data directory, unchanged committed `docs/operations/public-trial/i2pr.toml` (md5 `bff0042fc4d0279adf85fd9cf1e7374b`), uncommitted overlay and outside-git seed, TCP/UDP `17654` forwarded.
- Start 16:33:12Z; Plan 589 gate opened 16:37:09Z; driver stop requested 16:45:10Z (`reason=page-not-retrieved`, 480 s after the gate); end 16:55:18Z; elapsed 1326 s.
- `shutdown_clean=1`, `identity_mtime_unchanged=1` (before and after `2026-12-08 16:24:23.307307330 +0000`), `port_free=1`, `integration_store_count=303`.
- Gate and page: `gate_open=1`, `page_retrieved=0`, `classic_leaseset=0`, `lookups_sent=144`, `tunnels_installed=6`, `new_floodfills=149`, `ls2_validation_rejected=0`.
- Trial Streaming sends: 25 admitted, all 25 `transport="ntcp2"`; 1 refused at 16:40:25 (`stage="deliver"`, `reason=delivery`, `outcome NoActiveSession`, `send_kind=Syn`).
- Trial stages: `trial_syn_sent=2`, `trial_syn_ack_seen=1`, `trial_request_sent=1`, `trial_deadline=1`.
- `i2p-projekt.i2p`: SYN over NTCP2 at 16:37:10.244Z; fetch ended 16:40:09.500Z with `syn_sent=true syn_ack_seen=false request_sent=false response_bytes=0 reason="deadline"` (open observation, not a page claim).
- `notbob.i2p`: lookup at 16:40:09.819Z, SYN over NTCP2 at 16:40:10.697Z, SYN-ACK at 16:40:40.624Z, request sent at 16:40:40.625Z with `request_bytes=91`; the fetch was cancelled at shutdown and no page was retrieved.
- Probe attempts: 8, from 16:37:10.244Z to 16:40:30.757Z, one per gateway prefix. The two accepted-delivery probes' reply deadlines elapsed at 16:38:20.500Z (`f0beb2e9`) and 16:39:20.916Z (`f82a0981`), both before the single trial SYN-ACK at 16:40:40.624Z.

## Per-prefix probe counts

Phase attribution follows the trial phase in which the probe sample was taken: `i2p-projekt` before the 16:40:09.500Z fetch end, `notbob` after the 16:40:09.765Z lookup.

| Gateway prefix | Phase | Terminal counter | Oracle row |
| --- | --- | --- | --- |
| `0bad1ad2` | i2p-projekt | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `e85a9aa9` | i2p-projekt | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `69c54857` | i2p-projekt | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `f0beb2e9` | i2p-projekt | `gateway_dial_requested=1`, `gateway_link_established=1`, `gateway_delivery_accepted=1`, `gateway_reply_deadline_elapsed=1` | (c) `NoInboundSynAck` |
| `f82a0981` | i2p-projekt | `gateway_dial_requested=1`, `gateway_link_established=1`, `gateway_delivery_accepted=1`, `gateway_reply_deadline_elapsed=1` | (c) `NoInboundSynAck` |
| `922a014d` | notbob | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `4747321e` | notbob | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |
| `bac46ff2` | notbob | `gateway_router_info_missing=1` | (a) `RouterInfoMissing` |

Every other counter on every prefix row is 0, and every prefix row has `probe_attempts=1` and `terminal_total=1`.

## Decision

The window produced typed counters for every probe attempt and the oracle named an outcome from them:

- **Aggregate oracle (c) `no_inbound_syn_ack`.** The oracle's precedence sees `gateway_link_established=2` and `gateway_delivery_accepted=2` with `gateway_inbound_ack_seen=0` and `gateway_reply_deadline_elapsed=2`, so the aggregate is (c). The six missing-RouterInfo attempts are (a) at per-prefix level and are not lost: each prefix row carries its own `gateway_router_info_missing=1`.
- **Two prefixes reach the own-OBEP boundary.** For `f0beb2e9` and `f82a0981` the probe resolved a validated RouterInfo, admitted a usable public NTCP2 address, requested one bounded dial, saw the authenticated NTCP2 link, delivered the canonical `TunnelGateway` envelope built from the composed `garlic_i2np_bytes` and the selected lease tunnel id, and recorded `gateway_delivery_accepted=1`. No inbound SYN-ACK was recorded before the 60-second reply deadline.
- **No (b).** No typed peer termination and no typed delivery refusal was recorded: `gateway_termination_received=0`, every termination class 0 (including `gateway_termination_unobserved`), and all six delivery refusal counters 0. (b) was never forced from a silent timeout.
- **No positive `remote_obep_leg`.** `gateway_inbound_ack_seen=0`. The single trial SYN-ACK at 16:40:40.624Z is the `notbob` trial connection's and came after both probe reply deadlines (16:38:20.500Z, 16:39:20.916Z); the later `notbob`-phase probes all ended `gateway_router_info_missing`.
- **No `unresolved`.** `gateway_probe_unresolved=0`; `terminal_total=8` equals `probe_attempts=8`.

**What the counters prove.** For two sampled lease gateways of `i2p-projekt.i2p`, i2pr's own OBEP boundary produced a live NTCP2 link and an accepted canonical `TunnelGateway` delivery and no inbound SYN-ACK reached the trial path within 60 seconds. For the other six sampled gateway prefixes, no validated gateway RouterInfo was present in the local store, so no link was attempted. No typed gateway rejection was observed anywhere.

**What the counters do not prove.** `gateway_delivery_accepted` is the local `RouterDeliveryService` outcome on the live NTCP2 link, not a remote acknowledgement of receipt: whether the two gateways forwarded the envelope into their inbound tunnel and whether a SYN-ACK was generated and lost on the return path are both unobserved. The six missing-RouterInfo gateways are not claimed reachable or unreachable. The NTCP2 `TerminationReason` observation seam has no daemon caller in this tree (`crates/i2pr-daemon/src/gateway_boundary.rs:32` names it only in a comment; no daemon module references `TerminationReason`), so no peer-termination class could be produced in this window and the (b) peer-termination branch is covered by deterministic tests only. No remote OBEP or remote peer state is observed.

**Named next owners.**

- `f0beb2e9` and `f82a0981` (c): the remote gateway inbound forwarding and the return path after an own-OBEP accepted delivery. A new plan-of-record must define a measurement that separates gateway forwarding from return-path loss (or observe a trial SYN-ACK within the reply deadline); another window repeating this probe unchanged is not a new fact. This is not a gateway address or lease-selection defect; Plan 623's audit remains authoritative on those gates.
- `0bad1ad2`, `e85a9aa9`, `69c54857`, `922a014d`, `4747321e`, `bac46ff2` (a, `RouterInfoMissing`): the local validated RouterInfo store for those gateway prefixes. The probe cannot dial a gateway whose record is absent; the owner is the RouterInfo acquisition and validation path, not the oracle.
- The (b) peer-termination branch: a separate successor must expose a typed `TerminationReason` from the existing NTCP2 seam without a wire change before it can be counted in a window.

## Findings

| Severity | Finding |
| --- | --- |
| Critical | None. |
| High | None. |
| Medium | No counter, snapshot, or oracle defect is shown in window 627: `terminal_total=8` equals `probe_attempts=8`, and the aggregate and per-prefix oracle rows follow the snapshot counts. |
| Low / evidence limit | `TerminationReason` has no daemon caller (`crates/i2pr-daemon/src/gateway_boundary.rs:32` is a comment only), so the termination counters and `gateway_termination_unobserved` stayed 0 by construction; the (b) peer-termination branch is covered by deterministic tests only. |
| Low / evidence limit | `gateway_delivery_accepted` is a local delivery-seam outcome on the live NTCP2 link; remote gateway receipt is not observed. |
| Low / evidence limit | `gateway_inbound_ack_seen` reads the trial path's SYN-ACK count; the only SYN-ACK (16:40:40.624Z) is the `notbob` trial connection's and postdates both probe reply deadlines. |
| Open | The gateway inbound/return path after an accepted own-OBEP delivery remains unresolved for `f0beb2e9` and `f82a0981`. |
| Open | Six sampled gateway prefixes have no validated RouterInfo in the local store and could not be probed. |

## Requirement-to-evidence matrix

| Requirement | Evidence | Result |
| --- | --- | --- |
| Typed counters distinguish (a), (b), (c) | `gateway_boundary.rs`: 27-field `GatewayBoundaryCounts`, the 15-terminal sum invariant, `GatewayBoundarySubReason`, `GatewayRejectionLabel`; 13 module tests | passed |
| Bounded probe uses i2pr-owned seams only | `trial_destination.rs` probe: `validated_record`, `admit_ntcp2_dial_target`, `request_outbound_dial`, `wrap_tunnel_gateway_envelope`, `deliver_ntcp2_only_with_ticket`, 30 s link wait, 60 s reply wait; no `LocalZeroHop*`, no synthetic LeaseSet | passed |
| Explicit-request dial resolution outside the 256-record snapshot | `lib.rs` `resolve_outbound_dial_candidates`; test `explicit_dial_request_resolves_a_record_outside_the_capped_snapshot`; periodic wake unchanged | passed |
| Pure oracle table and no forced cause | `classify_gateway_boundary_counts`; 39 focused daemon gateway tests; silent dial `unresolved`, `NoActiveSession`/`Cancelled`/`TerminationUnobserved` never yield (b) | passed |
| One bounded public observation on unchanged trial file and identity | Window 627: gate open 16:37:09Z, 25 admitted NTCP2 trial sends, 8 probe attempts across 8 prefixes, `page_retrieved=0`, clean shutdown 16:55:18Z, `integration_store_count=303`, identity mtime unchanged, ports free | passed |
| Sanitized evidence and checker | `docs/operations/public-trial/ntcp2-gateway-boundary-2026-12-23.txt` (62 lines); `scripts/check-public-join-gateway-boundary-evidence.sh --self-test` exit 0 (missing counter, forced cause, raw IPv4, full hash, PEM key block, `caps=f` and unbalanced row each rejected); accepted file exit 0 | passed |
| No advertisement, support, configuration, dependency or crypto change | `router.version=0.9.62`, zero advertised `specs/support.toml` entries, `caps=f` refused, committed trial file md5 unchanged, frozen pins unchanged | passed |
| Inconclusive or partial outcomes recorded, not forced | Aggregate (c) with two accepted deliveries and no SYN-ACK; six (a) `RouterInfoMissing`; no positive row; limits and next owners recorded in this closure | passed as recorded |

## Compatibility and migration

No wire, configuration, dependency, runtime behavior, or migration change. The frozen reference pins, the committed trial file and the identity are unchanged. The plan adds the counter module, the probe, the explicit-request dial resolution, the typed trial-stage counts, the evidence file, the checker, this closure, and the plan-header, registry and roadmap updates. The probe persists no RouterInfo, key, or payload and keeps no state after the window.

## Verification

Local, this working tree, 2026-12-23. No CI claim. The full pass ran in the sorted order below; the first daemon-lib attempt failed only because `i2pr-app-fixture-manager` was absent from `target/debug`, and the fixture sibling build (including the Linux `i2pr-app-fixture-secured` static variant, then the ordinary fixture rebuild) was run before the green rerun.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo check --locked --workspace --all-targets` | exit 0, 26.72 s, zero warnings |
| `cargo build --locked -p i2pr-app-fixture -p i2pr-apphost -p i2pr-appd -p i2pr-appctl` | exit 0 |
| `cargo rustc --locked -p i2pr-app-fixture --bin i2pr-app-fixture -- -C target-feature=+crt-static` and copy to `target/debug/i2pr-app-fixture-secured`, then `cargo build --locked -p i2pr-app-fixture --bin i2pr-app-fixture` | exit 0 |
| `cargo test --locked -p i2pr-daemon --lib -- --test-threads=1` | 1181 passed, 0 failed, 3 ignored, 277.71 s |
| `cargo test --locked -p i2pr-tunnel --all-targets` | unit tests 401 passed; `plan111_reference_vectors` 5 passed |
| `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` | exit 0, zero warnings |
| `cargo test --locked -p i2pr-daemon --lib -- --test-threads=1 gateway` | 39 passed before the public window; the module tests are inside the full run above |
| `bash scripts/check-public-join-gateway-boundary-evidence.sh --self-test` | exit 0 |
| `bash scripts/check-public-join-gateway-boundary-evidence.sh docs/operations/public-trial/ntcp2-gateway-boundary-2026-12-23.txt` | exit 0 |
| `python3 scripts/check-tooling-inventory.py` and `--self-test` | passed |
| `python3 scripts/check-global-plan-number-uniqueness.py` | passed |
| `python3 scripts/check-plan-registry-drift.py` | passed |
| `python3 -m unittest discover -s tests/planning -p 'test_*.py'` | passed |
| `python3 scripts/check-doc-paths.py` | passed |
| `python3 scripts/check-comment-hygiene.py` | passed |
| `git diff --check` and `git diff --cached --check` | exit 0 |
| Sanitizer scan over the accepted evidence file and this closure | 0 IPv4 literals, 0 URLs, 0 64-hex hashes, 0 PEM key blocks; only 8-hex network prefixes, field names and counts |
| Sanitizer scan over the diff | IPv4, URL, 64-hex and PEM-header strings occur only as deterministic unit-test fixtures (`8.8.8.8`, `127.0.0.1`) and the checker `--self-test` negative controls (`203.0.113.7`, an `http://` sample, a 64-hex sample, a PEM header line); no raw address, URL, full hash or key appears in the evidence file, the closure or the registry/roadmap rows |

## What this plan does not claim

No complete diagnosis of the `i2p-projekt.i2p` SYN timeout. No claim that the gateway's inbound tunnel or the destination is at fault: `gateway_delivery_accepted` is a local delivery-seam outcome, not remote receipt. No claim that the six missing-RouterInfo gateways are reachable or unreachable. No claim that any gateway rejected the outbound link; no typed termination or typed refusal was recorded, and the termination observation seam has no daemon caller. No claim that the 16:40:40.624Z SYN-ACK is the probe's. No page retrieval in window 627. No positive `remote_obep_leg`. No claim about the remote OBEP `0c0068bf` or any other router's state. No advertisement, support entry, capability, configuration, or operator-trial change. No second router, no localhost zero-hop path, no synthetic LeaseSet, no local fixture as evidence, no new window or dial beyond window 627.

## Roadmap disposition

Closed passed as infrastructure (observability) plus one bounded public-network measurement; the Plan 623 closure remains authoritative and is not rewritten. The registry row and roadmap §4/§7/§8 record the same outcome, the aggregate (c) `no_inbound_syn_ack` with six (a) `RouterInfoMissing` prefixes, and the named next owners for the gateway inbound/return path, the missing RouterInfo records, and the (b) peer-termination observation seam.
