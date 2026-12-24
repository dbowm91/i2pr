# Plan 625 — type the return-path boundary and the own-inbound-tunnel echo

**Status:** closed — `passed-typed-return-path-boundary-and-own-inbound-tunnel-echo`. Closure: `plans/closure/network-participation/625-status.md`. One bounded public-network observation (window 628) on unchanged identity `2ec1012d` and the unchanged committed trial file recorded 8 gateway probe attempts all `gateway_router_info_missing` (`gateway_delivery_accepted=0`), one own-inbound-tunnel echo attempt with an established NTCP2 link and accepted delivery but no received echo before the 180 s reply deadline, 91 authenticated streaming packets on `notbob` (`6e27989e`) and none on `i2p-projekt` (`a0ce38ce`, deadline), and `page_retrieved=0`; the return-path oracle records `no_ntcp2_link_router_info_missing` with `oracle_positive=0`, so the window is recorded as inconclusive for the own-OBEP return-path separation and the closure names the next owners.
**Predecessor:** Plan 624 (closed passed at `passed-typed-obep-gateway-boundary-counters-and-syn-timeout-oracle`; closure `plans/closure/network-participation/624-status.md` is authoritative and is not rewritten). This plan is the first named next owner in that closure: `f0beb2e9` and `f82a0981` (c), the remote gateway inbound forwarding and the return path after an own-OBEP accepted delivery. The other two named next owners stay separate and out of scope: the six `gateway_router_info_missing` prefixes (`0bad1ad2`, `e85a9aa9`, `69c54857`, `922a014d`, `4747321e`, `bac46ff2`) and the (b) peer-termination observation seam.
**Authority kept:** Plans 622, 621, 620, 619, 616, 597, 589, ADR 0049, ADR 0050, ADR 0052, ADR 0054. Plan 619's blocked closure remains as written. Plan 624's 27-field `GatewayBoundaryCounts` contract, its oracle table, its accepted evidence file `docs/operations/public-trial/ntcp2-gateway-boundary-2026-12-23.txt` and its checker `scripts/check-public-join-gateway-boundary-evidence.sh` remain valid for window 627 and are not rewritten.
**Subsystem:** network-participation. **Classification:** infrastructure (observability) plus one bounded public-network measurement.
**Registered:** 2026-12-24.
**Depends on:** Plan 624's closed passed closure and window 627 facts; Plan 623's closed passed audit (authoritative on gateway address and lease gates); Plan 622's window 626 accepted evidence and the unchanged trial destination; Plan 620's counter style; Plan 597's shutdown semantics; Plan 589's integration gate; the pinned Java I2P 2.13.0 and i2pd 2.61.0 sources.
**Posture:** Public I2P. One process at a time on the trial data directory and the unchanged committed trial file and identity `2ec1012d`; TCP/UDP `17654` remains forwarded to this host; `docs/operations/public-trial/i2pr.toml` stays byte-identical (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); uncommitted overlay and outside-git seed only; no local-only evidence, no second router, no hosted indexer, no local fixture, no clearnet fetch, no advertisement.

## 1. Objective

Define, implement and qualify in one bounded public-network observation a typed **return-path boundary** at i2pr's own inbound endpoint, per-probe reply attribution, and a bounded **own-inbound-tunnel echo control**, so that the next observation of the `i2p-projekt.i2p` lease gateways separates the two cases Plan 624 left conflated:

1. **Own-OBEP probe, gateway forwarding or i2pr return path unproven** — the echo control does not return to i2pr's inbound endpoint, so gateway forwarding and return-path loss cannot be separated; and
2. **Own-OBEP probe, a remote gateway's forwarding and i2pr's return path proven in-window** — the echo control returns, so an accepted `TunnelGateway` delivery to the `i2p-projekt` lease gateway with no new same-destination inbound arrival before the reply deadline is not an i2pr return-path failure; the missing return is specific to that destination lease gateway/tunnel/destination response.

The boundary under test is i2pr's return path after the own-OBEP `TunnelGateway` delivery: the remote gateway's inbound tunnel endpoint returns a `TunnelData` cell, i2pr's inbound endpoint dispatches it, the garlic authenticates (or is rejected with a typed class), and the trial Streaming path records the SYN-ACK. Plan 624 counted only the outbound own-OBEP boundary (`gateway_delivery_accepted`) and read a cumulative trial SYN-ACK counter; it could not observe whether i2pr's own inbound path was live in-window, and its positive reply check accepted any trial SYN-ACK, including one that predated the delivery or belonged to the other indexer.

The plan adds three bounded measurements:

1. **Typed return-path boundary counters.** Every inbound I2NP message presented to the trial destination is accounted: the trial-phase gate, body class, `InboundDispatchOutcome` variant, typed `InboundDispatchError` class, recovered garlic count, queue-full count, `RouterInboundDispatchReport` fields (`garlic_authenticated`, `garlic_rejection: Option<RouterGarlicRejection>` by class, `payloads_dequeued`, `streaming_packets_accepted`, `streaming_rejected`, `synack_observed`, `synack_accepted`), and trial SYN-ACK stage counts per 8-character destination prefix. No `Err(_) => return` and no silently ignored outcome remains.
2. **Per-probe reply attribution.** Each accepted own-OBEP delivery captures its destination prefix, the selected lease expiration (`SelectedLease::lease_expiration_seconds`, `crates/i2pr-client/src/lease_selection.rs:31-48`) and the per-destination SYN-ACK baseline at acceptance. A positive requires a **new** same-destination SYN-ACK (or typed inbound arrival) strictly after acceptance and within the reply deadline. A pre-delivery or other-destination SYN-ACK is never positive; the cumulative check at `crates/i2pr-daemon/src/trial_destination.rs:1509,1613` and the test that encodes it (`gateway_probe_ack_before_accepted_delivery_is_remote_obep_leg`) are corrected forward. The reply wait covers the trial page deadline (`INDEXER_FETCH_DEADLINE`, 180 s, `crates/i2pr-daemon/src/destination_streaming.rs:319`), with one bounded reply wait per accepted probe attempt instead of one global 60-second wait, so a SYN-ACK inside the trial's own deadline is observed. The lease-validity state at delivery is recorded as a typed counter.
3. **Own-inbound-tunnel echo control.** The trial destination's own published LeaseSet2 names its live NTCP2 build peer as the inbound gateway and the gateway receive tunnel id (`trial_destination.rs:437-440,718-745,2341-2354`). One bounded echo attempt per window captures that published lease, wraps a minimal standard-encoded I2NP `Garlic` probe envelope with a fresh echo message id in the canonical `wrap_tunnel_gateway_envelope`, delivers it NTCP2-only to the gateway through the existing bounded dial/delivery seam, and waits for the recovered nested message at i2pr's inbound endpoint. The echo exercises the same own-OBEP `TunnelGateway` → remote gateway → tunnel → i2pr inbound endpoint path as the gateway probes, with a return attributable by message id. A match counts `echo_inbound_received` and is dropped before the trial destination's garlic dispatch, so it cannot consume `probe_garlic` capacity or perturb the trial path. Every echo path ends in exactly one typed terminal counter.

### Typed counters and snapshot

A bounded, privacy-safe new module (`crates/i2pr-daemon/src/return_path_boundary.rs` or equivalent) follows the `GatewayBoundaryCounters` and `DestinationTunnelCounters` style: counts, booleans, field names and 8-character prefixes only; a leaf lock; no I/O under the lock; no raw payload, key, hash or address.

- Inbound dispatch: one counter per `InboundDispatchOutcome` variant and per `InboundDispatchError` class (`unknown_tunnel`, `invalid_tunnel`, `endpoint_role`, `codec`, `unsupported_body`, `expired`, `no_active_inbound`), plus the trial-phase-gate and non-`TunnelData`-body counters. Deterministic invariant: every considered message ends in exactly one outcome-or-error counter.
- Garlic and Streaming: recovered, queue-full, dispatch-refused, authenticated, and one typed rejection counter per `RouterGarlicRejection` class; `payloads_dequeued`, `streaming_packets_accepted`, `streaming_rejected`, `synack_observed`, `synack_accepted`. Per-destination 8-character prefix rows carry the SYN-ACK stage counts needed for baseline and attribution.
- Probe reply attribution: starts, baselines, same-destination post-acceptance SYN-ACKs and inbound arrivals, other-destination or pre-delivery SYN-ACKs ignored, lease-expired-at-delivery, return-path-proven and return-path-unproven deadline terminals, cancelled. Every accepted delivery ends in exactly one reply terminal.
- Echo control: attempts; RouterInfo missing, NTCP2 address unusable, dial refused, dial deadline, link established; delivery outcome classes; `echo_inbound_received`; reply deadline; unresolved; cancelled. Deterministic invariant: the echo terminal counters sum to the echo attempt count.
- Shutdown snapshot and sanitized log line, created alongside `GatewayBoundaryCounters` in `crates/i2pr-daemon/src/ssu2_owner_setup.rs:296-300` and logged at shutdown next to `runner.log_gateway_boundary_snapshot()` (`crates/i2pr-daemon/src/ssu2_supervision.rs:829`).

### Oracle

A pure function over the return-path snapshot, naming only observations i2pr owns. Precedence is explicit and deterministic: lease-expired → probe-no-delivery (Plan 624 link/delivery rows apply) → positive same-destination post-acceptance SYN-ACK → typed inbound rejection after acceptance → echo-proven no-return → trial-return-with-echo-unobserved → return-path-unproven → unresolved.

| Snapshot at i2pr's return-path boundary | Outcome named |
| --- | --- |
| echo delivered and `echo_inbound_received == 1` | `own-gateway-return-path-proven` — a remote gateway forwarded a `TunnelGateway` message into the referenced tunnel and i2pr's inbound endpoint recovered it in-window; the own-OBEP positive control |
| echo received, probe delivery accepted with a valid lease, and a new same-destination SYN-ACK after acceptance within the reply deadline | `own-obep-leg-observed` — positive at i2pr's OBEP/return boundary |
| echo received, probe delivery accepted with a valid lease, and no new same-destination inbound arrival before the reply deadline | `no-inbound-with-own-return-path-proven` — own-OBEP mechanism, a remote gateway's forwarding and i2pr's own inbound path are proven in the same window; the missing return is specific to that destination lease gateway/tunnel/destination response and is not an i2pr inbound-path failure |
| probe delivery accepted and a new same-destination inbound garlic was rejected after acceptance | `inbound-rejected-<typed-class>` — the return path delivered a message that failed a typed check; the class is recorded and no remote cause is inferred |
| echo not received (typed failure or deadline) and probe delivery accepted with no new same-destination arrival | `no-inbound-return-path-unproven` — gateway forwarding and return-path loss are not separated; the closure records the limit and names the next owner |
| probe delivery accepted but the lease was already past `lease_expiration_seconds` at delivery | `lease-expired-at-delivery` — a typed limit, never (c) or a gateway/destination cause |
| echo not received, yet the trial path recorded an authenticated inbound `synack_accepted` in-window | `own-gateway-control-unproven-with-trial-return` — i2pr's inbound endpoint is live in-window while the own gateway echo did not return; recorded as a limit, no remote cause forced |
| no echo attempt delivered and no probe delivery accepted | `unresolved` — no cause named |

A log line alone never names a cause. A silent timeout never becomes a gateway or destination cause. The oracle result never exceeds what the snapshot proves.

## 2. Why ready

Plan 624 closed passed and named this plan's scope: the gateway inbound/return path after an own-OBEP accepted delivery. The needed seams exist and are bounded: the trial destination's own published lease (gateway, tunnel id, expiration) is held in `trial_destination.rs`; the canonical `TunnelGateway` encoder is `wrap_tunnel_gateway_envelope` (`crates/i2pr-daemon/src/transit_compose.rs:2906-2925`) and the production OBEP call is `deliver_obep_tunnel` (`:1400-1419`); the inbound boundary is `accept_tunnel_payload` / `dispatch_inbound_tunnel_data` with typed outcomes and errors (`crates/i2pr-daemon/src/inbound_dispatch.rs:44-73,160-190,205-253`); the garlic dispatch report and typed rejection classes are `RouterInboundDispatchReport` / `RouterGarlicRejection` (`crates/i2pr-daemon/src/sam/streams.rs:368-419`); the bounded dial and NTCP2-only delivery seams are `request_outbound_dial` / `deliver_ntcp2_only_with_ticket`; the trial runner already inserts the probe on the existing pump tick and snapshots at shutdown. The remaining work is the new counter module and oracle, the echo control, the reply attribution/lease fix, the inbound-boundary wiring, deterministic companion tests, one bounded public observation, a sanitized evidence file and a checker. No new dependency, crypto primitive, configuration key, wire format or `unsafe` code is required.

## 3. Current implementation evidence

- `crates/i2pr-daemon/src/gateway_boundary.rs`: 27-field `GatewayBoundaryCounts` with the 15-terminal sum invariant; `GATEWAY_LINK_WAIT_MS = 30_000` and `GATEWAY_REPLY_WAIT_MS = 60_000` (`:26-28`); cumulative `trial_syn_ack_seen()` (`:582-587`); aggregate/prefix snapshot and logging (`:625-673`); pure oracle (`:823-895`).
- `crates/i2pr-daemon/src/trial_destination.rs`: `GatewayProbeSample` has only gateway, tunnel id and garlic (`:112-116`); reply wait reads cumulative `trial_syn_ack_seen() > 0` at start (`:1509`) and acceptance (`:1613`); single global `GatewayProbeStage::AwaitingReply` (`:118-121`); probe delivery uses canonical `wrap_tunnel_gateway_envelope` and `deliver_ntcp2_only_with_ticket` (`:1569-1662`); shutdown finalization (`:1675-1684`); sample capture (`:1960-1985`); `capture_gateway_probe_sample` from `OutboundDeliveryPlan`; `TrialProbeDelivery` holds `remote: DestinationHash` (`:1815-1828`) and notes stages at `:2108`.
- Plan 624 tests that pin the current reply behavior: `gateway_probe_accepted_delivery_without_ack_is_no_inbound_syn_ack` (`:2977`), `gateway_probe_accepted_delivery_with_ack_is_remote_obep_leg` (`:3039`), and `gateway_probe_ack_before_accepted_delivery_is_remote_obep_leg` (`:3079-3111`). The last asserts a SYN-ACK recorded before delivery acceptance yields `RemoteObepLeg`; this plan corrects that attribution forward.
- `crates/i2pr-daemon/src/trial_destination.rs:400-419`: `process_inbound` calls `accept_tunnel_payload` only when the phase is `LookingUp` or `probe_bridge.is_some()`; messages in other phases are ignored with no counter. `:956-1046`: `accept_tunnel_payload` returns silently on `dispatch_inbound_tunnel_data` errors (`:967`), ignores `CellAccepted`, `DeliveryStatusComplete` and other outcomes (`:1044`), and pushes `GarlicComplete` only when `probe_bridge.is_some()` and `probe_garlic` has capacity (`:1038-1043`).
- `crates/i2pr-daemon/src/trial_destination.rs:1856-1888`: `dispatch_garlic` logs `RouterInboundDispatchReport` fields only as log arguments; no typed counters exist at this boundary.
- `crates/i2pr-daemon/src/trial_destination.rs:1750-1786`: `spawn_indexer_fetch` iterates indexer targets sequentially and breaks after the first retrieved page. Reordering subscriptions in the overlay is therefore not a safe way to obtain a return-path proof before `i2p-projekt`; this plan does not rely on target reordering.
- `crates/i2pr-daemon/src/trial_destination.rs:437-440,718-745,2341-2354`: the inbound build installs `inbound_local_receive = wire.next` and `inbound_gateway_tunnel = wire.receive`; `try_publish` builds the signed LeaseSet2 with `trial_lease_source(build_peer, gateway_tunnel, published)`; `trial_lease_source` sets the lease gateway to the live NTCP2 `build_peer`, the gateway receive tunnel id, and expiration `published + 600` s.
- `crates/i2pr-client/src/lease_selection.rs:31-48`: `SelectedLease` carries `destination_hash`, `gateway_router_hash`, `tunnel_id`, `lease_expiration_seconds` and `lease_set2_published_seconds`; the selector rejects a lease with less than 60 s remaining (`:236-252`).
- `crates/i2pr-client/src/routing.rs:1133-1213`: the composed `OutboundDeliveryPlan` carries `selected_lease` and `garlic_i2np_bytes`; the standard Garlic envelope's I2NP date is `u64::from(now_seconds).saturating_mul(1_000)` (`:1170`, `:1180`), so a captured garlic is not safe to defer across a later lease or reply window without checking expiry. `wrap_tunnel_gateway_envelope` wraps the nested message with `future_expiration_seconds()` (`transit_compose.rs:2918`).
- `crates/i2pr-daemon/src/destination_streaming.rs:319,438-462`: `INDEXER_FETCH_DEADLINE = 180` s; the indexer fetch notes `TrialStage::SynAckSeen` when the target connection observes a SYN-ACK; the stream probe path notes `SynAckSeen` at `:179`.
- `crates/i2pr-daemon/src/inbound_dispatch.rs`: `InboundDispatchError` classes (`:44-73`), `InboundDispatchOutcome` variants (`:160-190`), `dispatch_inbound_tunnel_data` (`:205-253`). `crates/i2pr-daemon/src/sam/streams.rs`: `RouterInboundDispatchReport` fields (`:368-385`), `RouterGarlicRejection` classes (`:399-419`), `dispatch_router_garlic_to_canonical_streaming` (`:1772`).
- `crates/i2pr-daemon/src/lib.rs`: explicit-request dial resolution from Plan 624; `peer_reconcile.rs:479` `validated_record`; `ssu2_owner_setup.rs:296-300` counter construction; `ssu2_supervision.rs:829` shutdown snapshot/log.
- Window 627 facts (Plan 624 closure; unchanged): gate open 16:37:09Z; 8 probe attempts across 8 prefixes; `f0beb2e9` and `f82a0981` linked, accepted delivery, 60 s reply deadline elapsed at 16:38:20.500Z and 16:39:20.916Z; aggregate oracle (c) `no_inbound_syn_ack`; `page_retrieved=0`; clean shutdown 16:55:18Z with `integration_store_count=303`, identity unchanged, ports free.
- Window 627 sanitized log facts: 66 `trial inbound garlic` lines, 39 recovered and 27 dispatched; first at 16:40:20.520Z with `garlic_authenticated=false garlic_rejection=Some(EciesAuthentication)`; the only authenticated SYN-ACK at 16:40:40.624Z (`synack_observed=1 synack_accepted=1`, the `notbob` trial connection, after both probe deadlines and the `i2p-projekt` fetch deadline); 25 authenticated streaming-Packet lines with no SYN-ACK at 16:40:41 and later; zero inbound garlic lines during the `i2p-projekt` phase or either probe reply window. The trial's inbound data boundary had no typed counters, so dispatch errors and incomplete cells are invisible.
- Pinned-source pins: Java I2P `2.13.0` at `9134f808`; i2pd `2.61.0` at `635b013a`; Plan 623's audit remains authoritative on the lease and NTCP2 address gates.

## 4. Invariants

1. **No invented remote observation.** Every counter belongs to a boundary this router owns: i2pr's outbound delivery outcome, the own-lease echo return at i2pr's inbound endpoint, the inbound dispatch result, and the typed garlic/Streaming result. No counter claims to observe a remote gateway's internal forwarding decision, the remote OBEP, or another router's state.
2. **No forced cause.** An accepted delivery with no inbound arrival is never labelled a gateway drop or a destination non-response. `no-inbound-with-own-return-path-proven` says only that the own-OBEP mechanism, a remote gateway's forwarding and i2pr's inbound path were proven in the same window; `no-inbound-return-path-unproven` records the limit. A silent timeout never becomes a gateway or destination cause.
3. **The echo is a bounded probe, not a trial-path change.** The echo uses only the trial destination's already-published lease, the canonical `TunnelGateway` encoder and the existing NTCP2-only delivery seam; it never uses `LocalZeroHopInbound`/`LocalZeroHopOutbound`, never synthesizes a LeaseSet or lease, never replaces, retries or reorders trial sends, and never lets its recovered bytes enter the trial destination's garlic dispatch.
4. **The trial path is unchanged.** `try_begin_builds`, `try_publish`, the build peers, the page fetch stages, target order and the unchanged trial configuration keep their behaviour. The probe and echo are observation; they do not alter the trial's sends, retries or ordering.
5. **Attribution is exact.** A positive reply requires a new same-destination SYN-ACK (or typed inbound arrival) strictly after acceptance and within the deadline. A SYN-ACK before acceptance or from another destination is never positive; the reply wait deadline covers the trial page deadline (180 s).
6. **No production authority or advertisement change.** `router.version` stays `0.9.62`; advertised `specs/support.toml` entries stay zero; `caps=f` stays refused; SAM/I2CP/console/service tunnels/transit/floodfill stay off; no new configuration key, crypto primitive, dependency or `unsafe` code.
7. **Trial posture preserved.** `docs/operations/public-trial/i2pr.toml` stays byte-identical; TCP/UDP `17654` stays forwarded for the whole observation; `public_bind`, `public_dial`, `ssu2.external_ipv4`, `publish_bound_address = false` and `[transport.ntcp2]` stay unchanged; one process at a time on the trial data directory; identity unchanged.
8. **No local-only evidence.** Deterministic tests and loopback fixtures are companions only. Acceptance needs one bounded public-network observation with real I2P peers; a loopback run, local fixture, hosted indexer, second router or clearnet fetch never satisfies it.
9. **Sanitized evidence only.** Counts, booleans, field names, 8-character prefixes; no IP literals, URLs, full hashes, RouterInfo bytes, keys, seeds or payloads.
10. **No rewriting authority.** Plans 619-624 closures, evidence files and checkers remain as written; this plan adds a forward record and corrects only the named forward-corrective tests and reply attribution.

## 5. Scope

### 5.1 In scope

- A new bounded typed return-path boundary module and shutdown snapshot (aggregate, per 8-character destination prefix, per-attempt reply and echo counters) with sanitized log lines and deterministic invariants.
- Inbound-boundary accounting at `process_inbound` / `accept_tunnel_payload` / `dispatch_garlic`: trial-phase gate, body class, dispatch outcome/error class, garlic recovered/queue-full/authenticated/rejected by class, streaming accepted/rejected, SYN-ACK observed/accepted; no silent drop.
- Per-probe reply attribution: capture destination prefix, `SelectedLease::lease_expiration_seconds` and per-destination SYN-ACK/inbound baselines at acceptance; one bounded reply wait per accepted probe attempt with the 180 s deadline; pre-delivery or other-destination SYN-ACK not positive; lease-expired-at-delivery typed counter; correct the cumulative check and its false-positive test.
- The bounded own-inbound-tunnel echo control: capture the trial destination's published lease (gateway, tunnel id, expiration), build the minimal standard-encoded I2NP `Garlic` probe envelope with a fresh echo message id, wrap it in the canonical `TunnelGateway` envelope, deliver it NTCP2-only through the existing bounded dial/delivery seam, match the recovered nested message id at i2pr's inbound endpoint, count `echo_inbound_received`, and drop the matched echo before trial garlic dispatch. One attempt per window; typed terminal on every path; cancelled at shutdown.
- A pure oracle function over the snapshot with the table in §1 and deterministic companion tests for every row and precedence.
- One bounded public-network observation on the unchanged trial file and identity with TCP/UDP `17654` forwarded: the unchanged trial page fetch records the normal-path stages and the return-path boundary, the echo control, and the gateway probe record their typed counts in the same window.
- One sanitized accepted-evidence file under `docs/operations/public-trial/` and a new checker with `--self-test` and negative controls; a `docs/architecture/tooling.md` checker row and inventory update.
- A focused pinned-source audit (read-only, exact pins) of `TunnelGateway` gateway handling and destination duplicate-SYN/SYN-ACK behavior recorded in the closure, to bound what a no-arrival or rejection observation can mean.

### 5.2 Out of scope

- Acquiring or validating RouterInfo records for the six `gateway_router_info_missing` prefixes; that is the second Plan 624 named next owner.
- The (b) peer-termination observation seam; that is the third Plan 624 named next owner.
- Changing the trial destination's build, publish, target order, LeaseSet2, page behavior, or the committed trial file.
- Observing or instrumenting the remote OBEP, a remote gateway's counters or any other router's internal state.
- Using `LocalZeroHop*`, publishing a zero-hop or synthetic LeaseSet, or reusing the localhost zero-hop path.
- Any advertisement, support-inventory entry, capability claim, second router, hosted indexer, local fixture as evidence, or clearnet fetch.
- Repeating window 627 unchanged; if the window's catalogue is only Plan 624 counters without the new return-path measurement, the plan is not satisfied.

### 5.3 Explicitly refused

- Presenting the own-lease echo as a measurement of any specific lease gateway's forwarding; it is an own-OBEP control through the trial destination's own gateway.
- Mapping a silent timeout or an unproven return path to a gateway or destination cause.
- Allowing a pre-delivery or other-destination SYN-ACK to mark the probe positive.
- Sending the trial garlic with a stale chain date into a later window; if a lease or composed envelope is past its validity, record the typed limit rather than delivering it.
- Committing raw addresses, URLs, full hashes, RouterInfo bytes, keys, seeds or payloads.
- Weakening any existing checker or rewriting a closure to pass.

## 6. Required production changes

Bounded and named; nothing else:

- a new typed `ReturnPathBoundaryCounters` (or equivalent) module with counters, snapshot, sanitized log lines and pure oracle;
- inbound-boundary counter wiring in `trial_destination.rs` (`process_inbound`, `accept_tunnel_payload`, `dispatch_garlic`, `TrialProbeDelivery::note_trial_stage`), including the trial-phase-gate and non-`TunnelData`/dispatch-error classes;
- per-probe destination/lease capture and bounded reply-wait set in `trial_destination.rs`: capture destination prefix and `lease_expiration_seconds` in `GatewayProbeSample`; capture baselines at delivery acceptance; replace the single 60 s `AwaitingReply` handle (or supplement it) with a bounded set of reply waits with the 180 s deadline; correct the attribution check and the pre-delivery test; add lease-expired-at-delivery counter;
- the bounded own-inbound-tunnel echo attempt in `trial_destination.rs` using the published lease, `wrap_tunnel_gateway_envelope`, `request_outbound_dial`, `deliver_ntcp2_only_with_ticket`, and the recovered nested-message-id match at the inbound boundary;
- create the new counters alongside `GatewayBoundaryCounters` in `ssu2_owner_setup.rs`, thread them through the trial runner and `TrialProbeDelivery`, and log/snapshot at shutdown in `ssu2_supervision.rs`;
- deterministic tests and the new evidence checker; a read-only pinned-source audit recorded in the closure.

No wire format, validation acceptance, tunnel cryptography, `router.version`, configuration key, dependency, task/socket ownership or advertisement change. No new timer beyond the window's bounded deadlines; all waits and the echo are cancelled at shutdown.

## 7. Work packages

1. **WP0 — pinned-source audit.** Read the exact pins (Java I2P 2.13.0 at `9134f808`, i2pd 2.61.0 at `635b013a`) for `TunnelGateway` handling by a gateway (unknown/expired tunnel id, invalid nested message, date/expiration handling) and for destination duplicate-SYN/SYN-ACK behavior; record exact source anchors in the closure. No checkout modification, no reference change, no production code.
2. **WP1 — typed return-path boundary counters and snapshot.** Add the new bounded module and wire it through `process_inbound`, `accept_tunnel_payload`, `dispatch_garlic` and stage counts per destination prefix. Prove the terminal sum invariants, bounded capacity, sanitized log fields, and that no inbound result is silently dropped. Tests cover every `InboundDispatchOutcome` and `InboundDispatchError` class, every `RouterGarlicRejection` class, queue-full, trial-phase gate and non-tunnel body.
3. **WP2 — per-probe reply attribution and lease validity.** Extend `GatewayProbeSample` with the destination prefix and `lease_expiration_seconds`; capture baselines at acceptance; replace the cumulative check with a new same-destination post-acceptance arrival; add the bounded concurrent reply-wait set with the 180 s deadline; record lease-expired-at-delivery; correct `gateway_probe_ack_before_accepted_delivery_is_remote_obep_leg` forward. Tests cover new SYN-ACK after acceptance, SYN-ACK before acceptance (not positive), other-destination SYN-ACK (not positive), lease expired at delivery, reply deadline, cancellation, and bounded wait capacity.
4. **WP3 — own-inbound-tunnel echo control.** Capture the published own lease once (gateway `build_peer`, tunnel id `inbound_gateway_tunnel`, expiration), build the minimal `Garlic` probe with a fresh echo message id, wrap and deliver NTCP2-only with one bounded link/delivery wait, match the recovered nested message id at the inbound boundary, count and drop it before trial dispatch; count every failure class and terminal; cancel at shutdown. Tests cover echo delivered and received (message-id match), dial/link/delivery failures, reply deadline, cancellation, mismatch not counted, echo queue bounded, no `LocalZeroHop*` and no synthetic LeaseSet.
5. **WP4 — pure oracle.** Add the oracle with the §1 table and explicit precedence; deterministic tests for every row, including echo-proven no-return, unproven no-return, positive, inbound-rejected class, lease-expired, trial-return-with-echo-unobserved, no attempt → `unresolved`; assert that no ambiguous snapshot yields a gateway or destination cause.
6. **WP5 — the bounded public observation.** Run one bounded window (outside git) on unchanged identity `2ec1012d`, byte-identical committed trial file and unchanged overlay policy with TCP/UDP `17654` forwarded: the unchanged trial fetch, the typed return-path counters, the echo control and the attributed gateway probe in one window, then clean shutdown (identity unchanged, ports free). Record the typed counts in a new sanitized accepted-evidence file, add the checker with `--self-test` and negative controls, update `docs/architecture/tooling.md`, and record the oracle outcome truthfully.
7. **WP6 — closure, registry, roadmap, commit.** Write `plans/closure/network-participation/625-status.md`, update the plan header, `plans/registry.md` and `plans/subsystems/network-participation-roadmap.md` (the narrative block, §7 milestone row, §8 sequence), run the planning checks and a diff sanitization scan, and commit.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** Every inbound dispatch terminates in one typed outcome-or-error; every accepted probe delivery terminates in one reply terminal; every echo attempt terminates in one typed terminal. Missing gateway RouterInfo, unusable address, refused dial, link deadline, refused delivery, reply deadline, lease expiry, echo failure and cancellation are recorded classes, never hangs. Failure never forces a cause the counters do not prove.

**Cancellation.** Shutdown cancels the probe waits and the echo through the existing cancellation path, snapshots the counters before exit, and keeps post-shutdown lines out of the window's counts. An aborted attempt counts as cancelled/unresolved per stage, never as a positive or a cause.

**Restart.** One process per window on the trial data directory; the echo runs at most once per window (per published lease) and each gateway prefix is attempted at most once; no second window under this plan without a new plan-of-record.

**Contention.** No second router and no second listener; the probe and echo use this router's existing outbound NTCP2 dial path and the trial bind unchanged. Deterministic tests open no public socket. A concurrent live window is not run. The echo's recovered message is dropped before trial garlic dispatch so it cannot take bounded queue capacity from trial traffic.

## 9. Compatibility and migration

No wire, configuration, dependency, storage or migration change. The committed trial file and identity stay unchanged; the new counters keep no state after the window and persist no RouterInfo, key or payload. Plan 624's 27-field contract, evidence file and checker stay valid. `plans/registry.md` and the roadmap add one plan row; the evidence file, checker and new module are the new artifacts.

## 10. Required tests

Deterministic companion tests (not the acceptance):

- counters/snapshot: zero state, capacity/bounds, terminal-sum invariants for inbound dispatch, probe reply and echo; sanitized field names; no secret fields; no log line names a cause.
- inbound boundary: every `InboundDispatchOutcome` and `InboundDispatchError` class counted exactly once; every `RouterGarlicRejection` class counted; queue-full; trial-phase gate; non-`TunnelData` body; no silent return on error.
- reply attribution: same-destination SYN-ACK after acceptance → positive; SYN-ACK before acceptance → not positive; other-destination SYN-ACK → not positive; typed inbound rejection after acceptance → rejected class; lease expired at delivery → typed limit; bounded concurrent reply waits and deadline; shutdown cancellation.
- echo control: message-id match at the inbound endpoint → `echo_inbound_received` and dropped before trial dispatch; mismatch not counted; missing RouterInfo/address/dial/link/delivery failures; reply deadline; cancellation; bounded once-per-window attempt; no `LocalZeroHop*`; no synthetic LeaseSet; trial path unchanged.
- oracle: every table row, precedence, and no forced cause for ambiguous snapshots; `no-inbound-with-own-return-path-proven` only when the echo was received and the probe delivery accepted with a valid lease; `no-inbound-return-path-unproven` otherwise.
- checker self-test: accepted sample passes; missing counter, forced cause, raw IPv4, URL, full hash and PEM key block each fail.

The public-network observation is the plan's acceptance. It runs on the unchanged trial file and identity, TCP/UDP `17654` forwarded, one process, with the normal trial page fetch, the return-path counters, the echo control and the attributed probe in one window.

## 11. Exact verification commands

```text
cargo fmt --all --check
cargo check --locked --workspace --all-targets
cargo test --locked -p i2pr-daemon --lib -- --test-threads=1
cargo test --locked -p i2pr-tunnel --all-targets
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
python3 -m unittest discover -s tests/planning -p 'test_*.py'
python3 scripts/check-doc-paths.py
python3 scripts/check-comment-hygiene.py
python3 scripts/check-tooling-inventory.py
python3 scripts/check-tooling-inventory.py --self-test
git diff --check
```

Then the new evidence checker (`--self-test` and the accepted evidence file), the unchanged Plan 624 evidence checker and boundary/evidence checkers that already exist, and a sanitizer scan over the added lines. The focused daemon test target and the checker are named when WP1-WP5 add them; no test that does not exist is named as passing.

## 12. Documentation

- `plans/implementation/network-participation/625-type-the-return-path-boundary-and-the-own-inbound-tunnel-echo.md` (this plan).
- `plans/closure/network-participation/625-status.md` on completion.
- `plans/registry.md`: add the Plan 625 row after Plan 624; the row state follows the closure.
- `plans/subsystems/network-participation-roadmap.md`: add Plan 625 to the narrative block (after Plan 624), the §7 milestones table and the §8 sequence; do not rewrite Plans 619-624 rows.
- A new sanitized evidence file under `docs/operations/public-trial/` and a new checker once the window accepts; a note in `docs/operations/public-trial/README.md` only if the observation is accepted; the `docs/architecture/tooling.md` checker row and inventory counts.
- No advertisement, support-inventory, operator-trial configuration or advertisement file change.

## 13. Acceptance criteria

1. The new return-path boundary counters exist, are bounded and sanitized, are snapshotted at shutdown, and account for every inbound dispatch outcome/error, garlic authenticated/rejected class, streaming packet and SYN-ACK, per destination prefix; the terminal-sum invariants hold.
2. Per-probe reply attribution is exact: destination prefix and lease expiration captured at acceptance; a new same-destination SYN-ACK (or typed inbound arrival) strictly after acceptance within the 180 s reply deadline is required for a positive; pre-delivery or other-destination SYN-ACKs are not positive; the lease-expired-at-delivery limit is typed; the cumulative-check test is corrected forward.
3. The bounded own-inbound-tunnel echo is implemented over the published own lease, canonical `TunnelGateway` envelope and existing NTCP2-only seam; its recovered nested message is matched by message id at i2pr's inbound endpoint, counted and dropped before trial dispatch; every echo path has one typed terminal; it never uses `LocalZeroHop*`, never synthesizes a LeaseSet, and leaves the trial path unchanged.
4. The oracle is pure and proves its table and precedence: echo-proven positive control, positive own-OBEP leg, echo-proven no-return, unproven no-return, typed inbound rejection, lease expired, trial-return-with-echo-unobserved, unresolved; no silent timeout or ambiguous snapshot names a gateway or destination cause.
5. One bounded public-network observation runs on the unchanged trial file and identity, with TCP/UDP `17654` forwarded to this host, one process, clean shutdown, identity unchanged and ports free; no local-only substitute.
6. The evidence file is sanitized and accepted by the new checker (self-test and negative controls); no raw IP, URL, full hash, key, seed or payload; Plan 624's evidence file and checker still pass and are not rewritten.
7. No advertisement, `router.version`, support, configuration, dependency or crypto change; the frozen pins and Plans 619-624 closures are not rewritten.
8. If the window is inconclusive (no echo received, no probe delivery accepted, missing RouterInfo, expired lease), the closure records the exact limit and names the next owner; it does not force a cause or repeat window 627 unchanged.

## 14. Stop conditions

Stop if a counter would need to observe a remote peer's state or instrument the remote OBEP or gateway; the echo or probe would use `LocalZeroHop*`, a synthetic/zero-hop LeaseSet, or a stale composed envelope past its lease/date validity; the trial path, trial configuration, identity, target order or `17654` forwarding would change; a loopback/local-fixture result is presented as the measurement; a pre-delivery or other-destination SYN-ACK is counted as positive; a silent timeout is labelled a gateway or destination cause; a cause is recorded without the counter that produced it; a raw IP, URL, full hash, key or payload enters the diff; a checker or gate is weakened; a `router.version`, support or advertisement change is proposed; a second router is used; or window 627 is replayed unchanged.

## 15. Closure evidence required

`plans/closure/network-participation/625-status.md` with: the counter list and snapshot form; the oracle table with the observed rows and precedence; the pinned-source audit anchors and what they bound; the public-window facts (start and end, trial-stage counts per destination, inbound dispatch counts, garlic rejection classes, echo counts, per-gateway probe reply counts, identity unchanged, ports free, clean shutdown); the evidence file and checker results; the exact commands and outcomes; the registry and roadmap updates; what is not claimed; and the named next owner if the separation is still not established.

## 16. Handoff notes

This plan defines the return-path measurement and the own-inbound echo; it does not claim a cause until the bounded public observation. Do not instrument the remote OBEP or gateway, do not use the localhost zero-hop path, do not publish a zero-hop or synthetic LeaseSet, do not reorder trial targets to manufacture a return-path proof, and do not repeat window 627 unchanged. Keep TCP/UDP `17654` forwarded, the trial file byte-identical, the frozen pins unchanged, and no advertisement. If the echo is observed and the `i2p-projekt` probe has an accepted valid-lease delivery with no new same-destination inbound arrival, the closure records `no-inbound-with-own-return-path-proven` and the next owner is the destination lease gateway/tunnel/destination response path, not i2pr's own inbound path. If the echo is not observed, the closure records the limit and the next owner is the own-inbound gateway/echo path, not the destination.
