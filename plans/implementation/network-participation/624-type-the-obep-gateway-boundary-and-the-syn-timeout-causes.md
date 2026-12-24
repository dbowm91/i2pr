# Plan 624 — type the OBEP/gateway boundary and the SYN-timeout causes

**Status:** closed — `passed-typed-obep-gateway-boundary-counters-and-syn-timeout-oracle`. Closure: `plans/closure/network-participation/624-status.md`. One bounded public-network observation (window 627) on unchanged identity `2ec1012d` and the unchanged committed trial file recorded 8 probe attempts across 8 gateway prefixes: the aggregate oracle is (c) `no_inbound_syn_ack`, six prefixes record (a) `gateway_router_info_missing`, two prefixes established an NTCP2 link with an accepted `TunnelGateway` delivery and an elapsed 60 s reply deadline, no prefix records (b) or the positive `remote_obep_leg` row, and `page_retrieved=0`.
**Predecessor:** Plan 623 (closed passed at `passed-pinned-source-ntcp2-address-and-lease-gateway-audit`; closure `plans/closure/network-participation/623-status.md` is authoritative and is not rewritten), whose named next bounded owner this plan is.
**Authority kept:** Plan 622 (closed passed; window 626 accepted evidence `docs/operations/public-trial/ntcp2-indexer-page-2026-12-22.txt`), Plan 621, Plan 620, Plan 616, Plan 597, Plan 589, ADR 0049, ADR 0050, ADR 0052, ADR 0054. Plan 619's blocked closure remains as written.
**Subsystem:** network-participation. **Classification:** infrastructure (observability) plus one bounded public-network measurement.
**Registered:** 2026-12-23.
**Depends on:** Plan 623's closed passed audit and its named next owner; Plan 622's accepted window 626 evidence and the unchanged trial destination; Plan 616's `RouterDeliveryOutcome` and bounded on-demand dial seam; Plan 620's counter style; Plan 597's shutdown semantics (a probe is cancelled at shutdown); Plan 589's integration gate; the pinned Java I2P 2.13.0 OBEP source.
**Posture:** Public I2P. One process at a time on the trial data directory and the unchanged committed trial file and identity `2ec1012d`; TCP/UDP `17654` remains forwarded to this host; `docs/operations/public-trial/i2pr.toml` unchanged; no local-only evidence, no second router, no hosted indexer, no local fixture, no clearnet fetch, no advertisement.

## 1. Objective

Define, implement and qualify in one bounded public-network observation the typed counters and the oracle that distinguish the unresolved causes of the `i2p-projekt.i2p` SYN timeout: (a) no NTCP2 link from the OBEP to the lease gateway, (b) the gateway rejecting the outbound link, and (c) the gateway's inbound tunnel not returning a SYN-ACK.

The boundary under test is the OBEP-to-gateway leg. After an outbound tunnel's `OutboundEndpointRole` decrypts a `DeliveryInstruction::Tunnel { tunnel_id, gateway }` (`crates/i2pr-tunnel/src/roles.rs:783-810`), the OBEP wraps the inner message in an I2NP `TunnelGatewayMessage` addressed to the lease gateway and sends it to that router over its transport (pinned Java `router/java/src/net/i2p/router/tunnel/OutboundMessageDistributor.java` `distribute` builds the `TunnelGatewayMessage` and queues one `OutNetMessage` to the gateway; `OutboundTunnelEndpoint.java` is the OBEP that hands the message to it). In window 626 that OBEP was the remote first hop `0c0068bf`; this router saw only the outer `TunnelData` delivery to it (`crates/i2pr-daemon/src/outbound_lookup.rs:283-314`). No local counter can observe a remote router's link to the gateway.

The counters therefore live at the only OBEP/gateway boundary this router can own: a bounded **trial gateway-boundary probe** in which i2pr's own router performs the OBEP step for a selected lease of the resolved LeaseSet2. Using the composed trial send (`OutboundDeliveryPlan`: `selected_lease` gateway router hash and tunnel id, plus `garlic_i2np_bytes`, `crates/i2pr-client/src/routing.rs:155-175`), the probe:

1. resolves the gateway's validated RouterInfo from the local netdb and records whether it is present;
2. requires a usable public NTCP2 address through the existing `Ntcp2RouterAddress` gate and records whether one is usable;
3. requests one bounded outbound NTCP2 dial through the existing dial seam and waits for an authenticated link;
4. wraps the trial `garlic_i2np_bytes` plus the selected lease tunnel id in the canonical `TunnelGateway` envelope and delivers it to the gateway through the bounded router-delivery seam, recording the typed `RouterDeliveryOutcome`;
5. waits, until a bounded reply deadline, for the trial streaming SYN-ACK to return through this router's own inbound tunnel.

### Typed counters

Bounded, privacy-safe, one set per 8-character gateway prefix and one aggregated snapshot at shutdown. Every probe attempt ends in exactly one terminal counter (deterministic invariant: terminal counters sum to `probe_attempts`).

- `probe_attempts`
- `gateway_router_info_missing` — no validated RouterInfo for the gateway in the local netdb
- `gateway_ntcp2_address_unusable` — a record is present but no usable public NTCP2 address is admitted
- `gateway_dial_requested`, `gateway_dial_request_refused` — the bounded dial queue refused
- `gateway_link_established` — an authenticated NTCP2 link to the gateway became live
- `gateway_dial_deadline_elapsed`
- `gateway_termination_received` plus one counter per exposed NTCP2 `TerminationReason` class (`crates/i2pr-transport-ntcp2/src/block.rs:400-470`): `normal`, `banned`, `clock_skew`, `incompatible_options`, `incompatible_signature_type`, `router_info_signature_failure`, `router_info_static_key_failure`, `other`
- `gateway_delivery_accepted` plus one counter per `RouterDeliveryOutcome` label (`crates/i2pr-daemon/src/router_i2np.rs:1480-1510`): `queue_full`, `resource_denied`, `no_active_session`, `too_large`, `deadline_elapsed`, `cancelled`
- `gateway_inbound_ack_seen`, `gateway_reply_deadline_elapsed`
- `gateway_probe_unresolved` — no typed outcome was produced; a cause is never forced from it

The same snapshot carries the unchanged trial path's typed stage counts (`trial_syn_sent`, `trial_syn_ack_seen`, `trial_request_sent`, `trial_deadline`), so the oracle compares the two paths in one window.

### Oracle

A pure function over the snapshot. It names a cause only from a counter that produced it; a log line alone never names one.

| Snapshot at the i2pr-owned OBEP boundary | Outcome named |
| --- | --- |
| `gateway_router_info_missing`, `gateway_ntcp2_address_unusable`, `gateway_dial_request_refused`, or `gateway_dial_deadline_elapsed` with `gateway_link_established == 0` | (a) no NTCP2 link to the lease gateway; the exact sub-reason is recorded |
| link established, then a peer `TerminationReason` or a refused `RouterDeliveryOutcome` on a live link | (b) the gateway rejected the outbound link; the typed label is recorded |
| `gateway_delivery_accepted` and `gateway_inbound_ack_seen == 0` at the reply deadline | (c) the gateway's inbound tunnel did not return a SYN-ACK |
| `gateway_delivery_accepted` and `gateway_inbound_ack_seen == 1` | `remote-obep-leg` — positive at i2pr's OBEP boundary; the trial timeout is then outside the gateway and is not forced into (a), (b) or (c) |
| a dial that ends silently, with no typed termination and no typed refusal | `unresolved` — (a) and (b) are not separable from a silent timeout; (b) is never recorded without a typed peer termination or a typed refusal |

The oracle result never exceeds what the snapshot proves. If the window produces no probe attempt, or the local netdb still lacks the gateway record, the closure records that limit and names the next owner instead of a cause.

## 2. Why ready

Plan 623 closed passed and named this plan's scope: a remote-observable measurement or new typed counters at the OBEP/gateway boundary with an oracle distinguishing (a), (b) and (c), not a repeated window 626 and not a production change under Plan 623. The seams the probe needs already exist and are bounded: `OutboundDeliveryPlan` carries `selected_lease` and `garlic_i2np_bytes`; the canonical `TunnelGateway` envelope encoder is `wrap_tunnel_gateway_envelope` (`crates/i2pr-daemon/src/transit_compose.rs:2906-2920`); `RouterDeliveryOutcome` is the typed delivery result; `request_outbound_dial` and `ntcp2_peer_link` are the bounded dial and link-observation seams (`crates/i2pr-daemon/src/router_i2np.rs:2126-2129,2156-2159`); the trial destination already uses the bounded dial-wait pattern (`crates/i2pr-daemon/src/trial_destination.rs:479-620`); `DestinationTunnelCounters` and `RemoteDeliveryCounters` are the counter style; `TerminationReason` is a typed NTCP2 class. The remaining work is the counter struct, the probe, the pure oracle, deterministic companion tests, one bounded public observation, a sanitized evidence file and a checker. One gap was found while implementing: the outbound NTCP2 dial loop selects an explicit `requested_peer` only from `Bootstrap::validated_router_info_snapshot()`, which is capped at `MAX_GROUP_PROVIDER_ROUTER_INFOS = 256` records in `RouterHash` order, so a validated lease-gateway record outside that prefix is silently skipped. This plan adds a bounded single-record resolution from the validated bootstrap store for an explicit request; the periodic opt-in dial's 256-record prefix and the admission gate are unchanged.

## 3. Current implementation evidence

- `crates/i2pr-daemon/src/trial_destination.rs:149-196` — `TrialDestinationRunner` state; `:479` `try_begin_builds`; `:681` `try_publish`; `:1611` `drain_streaming_sends`; `:1679` `note_send_refusal`; `:2023` `trial_lease_source`; `:2142-2198` `submit_exploratory_build` with the one-hop roles at `:2155-2156` (`OutboundEndpoint` for the outbound build, `InboundGateway` for the inbound build). No typed counters exist in that runner.
- `crates/i2pr-daemon/src/destination_streaming.rs:387-554` — the indexer page SYN/SYN-ACK/request/response stage records (`syn_sent`, `syn_ack_seen`, `request_sent`, `response_bytes`, `reason="deadline"`) are log records, not typed counters.
- `crates/i2pr-client/src/routing.rs:155-175` — `OutboundDeliveryPlan` carries `selected_lease`, `inner_envelope_bytes`, `encrypted_message`, `garlic_i2np_bytes` and `cells`; `:1196-1205` sets the inner `DeliveryInstruction::Tunnel { tunnel_id, gateway }`.
- `crates/i2pr-daemon/src/outbound_lookup.rs:283-314` — `deliver_outbound_cells` wraps each `TunnelData` cell to `cell.target_router`, the outbound tunnel first hop.
- `crates/i2pr-tunnel/src/roles.rs:783-810` — `OutboundEndpointRole` maps `DeliveryInstruction::Tunnel` to `RouterDeliveryKind::TunnelGateway` with `target_router = gateway`.
- `crates/i2pr-daemon/src/router_i2np.rs:1480-1510` — `RouterDeliveryOutcome` (Accepted, QueueFull, ResourceDenied, NoActiveSession, TooLarge, DeadlineElapsed, Cancelled) and its sanitized labels; `:2126` `request_outbound_dial`; `:2156` `ntcp2_peer_link`; `:2177` `live_ntcp2_peers`.
- `crates/i2pr-daemon/src/transit_compose.rs:1400-1419` — `deliver_obep_tunnel` wraps the reconstructed message in the canonical `TunnelGateway` envelope and delivers through `router_delivery.deliver`; `:2906-2920` `wrap_tunnel_gateway_envelope`.
- `crates/i2pr-daemon/src/transit_owner.rs:1661-1690` — the existing OBEP `TunnelGateway` delivery outcome path (self-loop check, typed outcome).
- `crates/i2pr-daemon/src/destination_tunnels.rs:249` `DestinationTunnelCounters`, `:959-965` snapshot; `crates/i2pr-daemon/src/service_delivery.rs:144-210` `RemoteDeliveryCounters` — the bounded counter style.
- `crates/i2pr-transport-ntcp2/src/block.rs:400-470` — typed `TerminationReason` codes; `crates/i2pr-tunnel/src/short_record.rs:556-585` — typed `ShortResponseCode` (accepted / bandwidth-rejected / unknown).
- `crates/i2pr-runtime/src/ntcp2_data_oracle.rs` — the schema-marked bounded typed-counter precedent (`OracleCounters`); it has no daemon trial-path caller (`tools/i2pr-interop` only), so this plan does not depend on it.
- Pinned Java anchors: `router/java/src/net/i2p/router/tunnel/OutboundMessageDistributor.java` (`distribute` wraps `TunnelGatewayMessage`, queues one `OutNetMessage` to the gateway, and has a new-router throttle with `tunnel.dropAtOBEP` plus a participating-lookup bandwidth drop); `OutboundTunnelEndpoint.java` `dispatch`; `OutboundReceiver.java`; `TunnelGatewayZeroHop.java`; `TunnelCreatorConfig.java` ("0 hop is length 1").
- Local zero-hop boundary: `crates/i2pr-tunnel/src/zero_hop.rs` — `LocalZeroHopInbound`/`LocalZeroHopOutbound` are localhost forms whose entries are never offered to the remote participant/IBGW/OBEP data plane; this plan does not use them.
- `crates/i2pr-daemon/src/lib.rs:151-166` `revalidate_ntcp2_peer_snapshot`; `:3577-3601` the outbound NTCP2 dial loop builds `outbound_peers` from `Bootstrap::validated_router_info_snapshot()` and only dials a `requested_peer` present in that snapshot (a missing record is a silent `continue`); `crates/i2pr-daemon/src/bootstrap.rs:57,678-686` caps that snapshot at `MAX_GROUP_PROVIDER_ROUTER_INFOS = 256`; `crates/i2pr-netdb/src/store.rs:84,340` iterates the records as a `BTreeMap<RouterHash, _>`. The trial netdb holds 3,705 records (`00111c2b`..`ffd1c7f2`), so the snapshot exposes the lowest 256 hashes (`00111c2b`..`0ec79a82`); the `i2p-projekt.i2p` lease gateways `4b75275b` and `c464facd` are local records outside that prefix and `ea1bba75` has no local record. `request_outbound_dial(PeerId)` therefore cannot dial those gateways until the explicit-request resolution below is added.
- Window 626 facts kept: 52 admitted trial sends, all `transport="ntcp2"` to the first hop `0c0068bf`; nine in-budget `i2p-projekt` SYNs across the three lease gateway prefixes; deadline with `syn_ack_seen=false`; 0 trial inbound garlic before the later `notbob` SYN-ACK.

## 4. Invariants

1. **No invented remote observation.** Every counter belongs to a boundary this router owns. The plan never claims a counter observes the remote OBEP `0c0068bf`'s link, another router's internal state, or a remote peer's counters.
2. **No silent-cause forcing.** (b) requires a typed peer termination or a typed delivery refusal on a live link. A completed bounded link wait that recorded no link is the (a) sub-reason `gateway_dial_deadline_elapsed`; an attempt that ended with no typed terminal counter (`gateway_probe_unresolved`) is `unresolved`. A positive own-OBEP result is `remote-obep-leg`, not (a), (b) or (c).
3. **No local zero-hop reuse, no synthetic LeaseSet.** The probe never uses `LocalZeroHopInbound`/`LocalZeroHopOutbound`, never publishes a zero-hop or synthetic LeaseSet, and keeps the LeaseSet2 lease on the remote inbound gateway. The probe is a boundary measurement, not the trial delivery path, not a default, and not an advertised path.
4. **The trial path is unchanged.** `try_begin_builds`, `try_publish`, `drain_streaming_sends`, the one-hop build peers and the page stage records keep their behaviour. The trial still sends through its remote OBEP; the probe neither replaces, retries nor reorders the trial sends.
5. **No production authority or advertisement change.** `router.version` stays `0.9.62`; advertised `specs/support.toml` entries stay zero; `caps=f` stays refused; SAM/I2CP/console/service tunnels/transit/floodfill stay off; no new configuration key, crypto primitive, dependency or `unsafe` code.
6. **Trial posture preserved.** `docs/operations/public-trial/i2pr.toml` stays byte-identical; TCP/UDP `17654` stays forwarded to this host for the whole observation; `public_bind`, `public_dial`, `ssu2.external_ipv4`, `publish_bound_address = false` and `[transport.ntcp2]` stay unchanged; one process at a time on the trial data directory; identity unchanged.
7. **No local-only evidence.** Deterministic tests and loopback fixtures are companions only. Acceptance needs the bounded public-network observation with real I2P peers; a loopback run, local fixture, hosted indexer, second router or clearnet fetch never satisfies it.
8. **Sanitized evidence only.** Counts, booleans, field names and 8-character prefixes; no IP literals, URLs, full hashes, RouterInfo bytes, keys, seeds or payloads.
9. **No rewriting authority.** Plan 619's blocked closure and Plans 620-623 closures remain as written; this plan adds a forward record.

## 5. Scope

### 5.1 In scope

- A bounded typed counter struct and shutdown snapshot for the gateway-boundary probe, per 8-character gateway prefix and aggregated, plus the unchanged trial path's typed stage counts.
- The bounded trial gateway-boundary probe: RouterInfo presence, NTCP2 address admission, one bounded dial request, bounded link wait, canonical `TunnelGateway` envelope from the composed `garlic_i2np_bytes` and the selected lease tunnel id, the typed `RouterDeliveryOutcome`, and the bounded reply wait for the trial streaming SYN-ACK.
- The bounded explicit-request dial resolution: when the existing dial request queue names one peer, resolve that single validated RouterInfo from the bootstrap store, re-validate it with `revalidate_ntcp2_peer_snapshot`, apply the existing `admit_ntcp2_dial_target` admission, and dial through the unchanged `dial_authenticated_peer_in_scope` call. The periodic opt-in dial keeps the unchanged capped snapshot.
- A bounded, read-only link-termination observation where the existing NTCP2 seam exposes a typed `TerminationReason` without a wire or state change; otherwise `termination_unobserved` and `unresolved`.
- A pure oracle function mapping the snapshot to `NoNtcp2Link`, `GatewayRejected`, `NoInboundSynAck`, `RemoteObepLeg`, `Positive` or `Unresolved`.
- One bounded public-network observation on the unchanged trial file and identity with TCP/UDP `17654` forwarded: the unchanged trial page fetch records the normal-path stages and the probe records the per-gateway-boundary counts in the same window.
- One sanitized accepted-evidence file under `docs/operations/public-trial/` and a new checker with `--self-test` and negative controls.
- Deterministic companion tests for the counters, the envelope construction, the oracle table and the fail-closed paths.

### 5.2 Out of scope

- Changing the trial delivery path, the outbound tunnel build selection, the LeaseSet2 or the trial configuration.
- Observing or instrumenting the remote OBEP `0c0068bf` or any other router's counters.
- Publishing a zero-hop inbound LeaseSet, using `LocalZeroHop*` for remote delivery, or claiming reachability from a probe.
- Any advertisement, `R` letter, support entry, or capability claim.
- A second router, a hosted indexer, a local fixture as evidence, or a clearnet fetch.
- Repeating window 626 unchanged.

### 5.3 Explicitly refused

- Presenting the own-OBEP probe as if it measured the remote OBEP's link.
- Mapping a silent dial timeout to (b), or naming a cause from a log line without the counter that produced it.
- Shortcutting the LeaseSet2 gateway or reusing the localhost zero-hop types.
- Committing raw addresses, hashes, RouterInfo bytes, keys or payloads.
- Weakening an existing checker or rewriting a closure to pass.

## 6. Required production changes

Bounded and named; nothing else:

- a typed `GatewayBoundaryCounters` (or equivalent) with a sanitized snapshot, in the daemon trial-observability code, following `DestinationTunnelCounters`/`RemoteDeliveryCounters`;
- a bounded, cancellable gateway-boundary probe that reuses the canonical `TunnelGateway` envelope encoder, the bounded `RouterDeliveryService::deliver` seam, `request_outbound_dial` and `ntcp2_peer_link`; it composes one `DeliveryRequest` for the gateway's `PeerId` and never skips validation;
- a bounded read-only link-termination observation from the NTCP2 seam only if it needs no wire or state change;
- the pure oracle function and its typed outcome labels;
- the trial observation driver hook that runs the probe for the resolved destination's selected lease gateways, bounded by the lease count and the window deadline;
- the bounded explicit-request dial resolution in the outbound NTCP2 dial loop (`crates/i2pr-daemon/src/lib.rs`): one validated record looked up by `RouterHash` from `Bootstrap::store()` when the bounded request queue names a peer, re-validated and admitted through the unchanged helpers; the periodic dial keeps `validated_router_info_snapshot()` and its 256-record bound;
- deterministic tests and the new evidence checker.

No wire format, validation acceptance, tunnel cryptography, `router.version`, configuration key, dependency, task/socket ownership or advertisement change. No new timer beyond the window's bounded deadlines; the probe is cancelled at shutdown.

## 7. Work packages

1. **WP1 — typed counters and snapshot.** Add the bounded counter struct, its per-gateway-prefix log line (8 characters, counters only) and the shutdown snapshot carrying both the probe counts and the unchanged trial stage counts. Prove the terminal-counter sum invariant.
2. **WP2 — the gateway-boundary probe.** Add the bounded probe: RouterInfo presence; NTCP2 address admission; one bounded dial request and link wait; canonical `TunnelGateway` envelope from `garlic_i2np_bytes` and the selected lease tunnel id; typed `RouterDeliveryOutcome`; bounded reply wait for the SYN-ACK. Every path is typed, counted, and cancelled on shutdown; no retry loop after the deadline. Add the bounded explicit-request dial resolution so the dial loop resolves one requested validated record from the bootstrap store (single-record lookup), keeping the periodic dial's capped snapshot and admission unchanged.
3. **WP3 — the oracle.** Add the pure oracle function with the table in §1 and deterministic tests for every row, including the silent-dial `unresolved` row and the `remote-obep-leg` positive row. Assert that no ambiguous snapshot yields `GatewayRejected`.
4. **WP4 — the bounded public observation.** Run one window on the unchanged identity and committed trial file with TCP/UDP `17654` forwarded: the unchanged trial fetch first, then the bounded per-lease gateway probe, then the deadline and clean shutdown (identity unchanged, ports free). Record the counts in a new sanitized accepted-evidence file, add its checker with `--self-test` and negative controls, and record the oracle outcome truthfully.
5. **WP5 — closure, registry, roadmap, commit.** Write `plans/closure/network-participation/624-status.md`, update `plans/registry.md` and `plans/subsystems/network-participation-roadmap.md` (§4, §7, §8), run the planning checks and a diff sanitization scan, and commit.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** Every probe attempt ends in exactly one terminal counter. A dial/link/reply deadline is a recorded outcome, not a hang. A missing gateway RouterInfo or absent NTCP2 address is recorded, not replaced by a lookup of a different gateway. Failure never escalates to a cause the counters do not prove.

**Cancellation.** Shutdown cancels the probe through the existing cancellation path, snapshots the counters before exit, and keeps post-shutdown lines out of the window's counts. An aborted attempt counts as `gateway_delivery_cancelled` or `gateway_probe_unresolved` per its stage, never as a cause.

**Restart.** One process per window on the trial data directory; the probe runs at most once per window per gateway prefix; no second window under this plan without a new plan-of-record.

**Contention.** No second router and no second listener; the probe uses this router's existing outbound NTCP2 dial path and the trial bind unchanged. Deterministic tests open no public socket. A concurrent live window is not run.

## 9. Compatibility and migration

No wire, configuration, dependency, storage or migration change. The committed trial file and identity stay unchanged; the probe keeps no state after the window and persists no RouterInfo, key or payload. `plans/registry.md` and the roadmap add one plan row; the evidence file and checker are the only new artifacts.

## 10. Required tests

Deterministic companion tests (not the acceptance):

- counter snapshot: zero state, capacity/bounds, terminal-sum invariant, sanitized field names, no secret fields;
- envelope: `TunnelGateway` from the composed `garlic_i2np_bytes` and selected lease tunnel id encodes and round-trips; zero tunnel id refused; over-size refused;
- oracle: every table row; completed bounded link wait with no link → `NoNtcp2Link(DialDeadlineElapsed)`; an attempt with no typed terminal counter (`gateway_probe_unresolved`) → `Unresolved` (never `GatewayRejected`); accepted delivery with no SYN-ACK → `NoInboundSynAck`; accepted delivery with SYN-ACK → `RemoteObepLeg`; no probe attempt → `Unresolved`;
- dial resolution: a validated record outside the 256-record `RouterHash` prefix is resolved by one explicit `PeerId` request and still revalidated and admitted; `validated_router_info_snapshot()` still excludes it and its bound is unchanged;
- probe lifecycle: dial refusal, dial deadline, link established, typed termination classes, delivery outcomes, cancellation at shutdown, one terminal counter per attempt;
- boundaries: no `LocalZeroHop*` type is used; the LeaseSet2 lease still names the remote inbound gateway; the trial path's send/compose functions are unchanged;
- checker self-test: accepted sample passes; missing counter, forced cause, raw IPv4, full hash and key block each fail.

The public-network observation is the plan's acceptance. It runs on the unchanged trial file and identity, TCP/UDP `17654` forwarded to this host, one process, with the normal trial page fetch and the bounded probe in one window.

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
git diff --check
```

Then the new evidence checker (`--self-test` and the accepted evidence file), the unchanged boundary/evidence checkers that already exist, and a sanitizer scan over the added lines. The focused daemon test target and the checker are named when WP1-WP4 add them; no test that does not exist is named as passing.

## 12. Documentation

- `plans/implementation/network-participation/624-type-the-obep-gateway-boundary-and-the-syn-timeout-causes.md` (this plan).
- `plans/closure/network-participation/624-status.md` on completion.
- `plans/registry.md`: add the Plan 624 row after Plan 623; the row state follows the closure.
- `plans/subsystems/network-participation-roadmap.md`: add Plan 624 to the §4 narrative, the §7 milestones table and the §8 sequence; do not rewrite Plan 620-623 rows.
- A new sanitized evidence file under `docs/operations/public-trial/` and a new checker once the window accepts; a note in `docs/operations/public-trial/README.md` only if the observation is accepted.
- No advertisement, support-inventory, operator-trial configuration or advertisement file change.

## 13. Acceptance criteria

1. The typed counters exist, are bounded, sanitized, per-gateway-prefix and aggregated, and are snapshotted at shutdown; every probe attempt ends in exactly one terminal counter.
2. The probe uses only i2pr-owned seams, never `LocalZeroHop*`, never a synthetic LeaseSet, and leaves the trial path, LeaseSet2, build peers and trial configuration unchanged; the explicit-request dial resolution reads one validated record and the periodic dial's 256-record prefix bound is unchanged.
3. The oracle is pure and proves its table: (a) from a recorded link sub-reason; (b) only from a typed peer termination or typed refusal on a live link; (c) from accepted delivery plus the reply deadline; `remote-obep-leg` for a positive own-OBEP delivery with a trial timeout; `unresolved` for a silent dial; no forced cause.
4. One bounded public-network observation runs on the unchanged trial file and identity, with TCP/UDP `17654` forwarded to this host, one process, clean shutdown, identity unchanged and ports free; no local-only substitute.
5. The evidence file is sanitized and accepted by the new checker (self-test and negative controls); no raw IP, URL, full hash, key, seed or payload.
6. No advertisement, `router.version`, support, configuration, dependency or crypto change; the frozen pins and the Plans 619-623 closures are not rewritten.
7. If the window is inconclusive (no probe attempt, missing gateway RouterInfo, silent dial), the closure records the exact limit and names the next owner; it does not force a cause or repeat window 626 unchanged.

## 14. Stop conditions

Stop if a counter would need to observe a remote peer's state or instrument the remote OBEP; the probe would use `LocalZeroHop*` or a synthetic/zero-hop LeaseSet; the trial path, trial configuration, identity or `17654` forwarding would change; a loopback/local-fixture result is presented as the measurement; a silent timeout is labelled (b); a cause is recorded without the counter that produced it; a raw IP, URL, full hash, key or payload enters the diff; a checker or gate is weakened; a `router.version`, support or advertisement change is proposed; a second router is used; or window 626 is replayed unchanged.

## 15. Closure evidence required

`plans/closure/network-participation/624-status.md` with: the counter list and snapshot form; the oracle table with the observed row; the public-window facts (start and end, trial-stage counts, per-gateway-prefix probe counts, identity unchanged, ports free, clean shutdown); the evidence file and checker results; the exact commands and outcomes; the registry and roadmap updates; what is not claimed; and the named next owner if the cause is still not localized.

## 16. Handoff notes

This plan defines the typed counters and the oracle; it does not claim a cause until the bounded public observation. Do not instrument the remote OBEP, do not use the localhost zero-hop path, do not publish a zero-hop or synthetic LeaseSet, and do not repeat window 626 unchanged. Keep TCP/UDP `17654` forwarded, the trial file byte-identical, the frozen pins unchanged, and no advertisement. If the window shows a positive own-OBEP delivery with a trial timeout, the closure records `remote-obep-leg` and the next owner is the remote outbound-tunnel peer path, not a gateway address or lease-selection defect. If the window shows no NTCP2 link or a typed gateway rejection, the closure names the exact sub-reason and the gateway prefix and hands off the matching corrective.
