# Plan 616 closure — bounded on-demand transit delivery and terminal telemetry

**Status: closed — `passed-bounded-on-demand-transit-delivery-and-terminal-telemetry`.** Capability. Plan 616 forward-amends the rollback timing of retained Plan 253 (corrective passed Plan 254) without rewriting either closure: a `NoActiveSession` dispatch that is queued pending rolls back its just-committed receive-tunnel registration only when the pending dispatch reaches a terminal non-`Accepted` outcome, while a validation, dial or queue refusal still rolls back immediately. Both no-live-session cases are now held in the existing `TransitAdmissionPolicy` pending ceilings; the two WP0 seams reuse the existing `Bootstrap` validated store and private bounded dial request; `TransitBuildEvidence.delivery` remains terminal-only and no pending outcome variant exists. Deterministic and loopback proof only; no live public window or stock-peer transit claim.

- Plan: `plans/implementation/network-participation/616-bounded-on-demand-transit-delivery-and-terminal-telemetry.md`
- Authorities: Plan 502 passed transit owner (`plans/closure/network-participation/502-status.md`), Plan 597 passed shutdown admission (`plans/closure/network-participation/597-status.md`), Plan 253/254 retained rollback rule (`plans/closure/transit-tunnels/253-status.md`, `254-status.md`)
- WP0 seams: bounded read-only validated-target resolver from `Bootstrap` `RouterInfoStore`/`validated_router_info_snapshot()`; narrow callable `RouterDeliveryService` seam to the existing private `Ntcp2RouterDeliveryRegistry::request_outbound_dial`
- Preserved: Plan 502 reconciliation, Plan 597 graceful-shutdown refusal, Plan 604 classed install/`R` gate, Plan 612 checked send, Plan 589 six-fact gate, Plan 591 retry
- Commit: the commit that adds this record and the Plan 616 production, test and documentation changes. The commands below were run on that tree before the commit.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| Bounded queue by existing policy ceilings | `crates/i2pr-daemon/src/transit_compose.rs` reuses `TransitAdmissionPolicy` global/per-peer pending ceilings (`max_pending`, `max_pending_per_peer`) with no new configuration key. `plan616_pending_per_peer_capacity_exact_and_refusal`, `plan616_pending_global_capacity_exact_two_and_refusal` and the capacity-one helper cover exact capacity accepted, capacity plus one typed refusal and distinct-peer counting |
| Validated-target resolver and narrow dial seam | `crates/i2pr-daemon/src/router_i2np.rs` adds `ValidatedTransitTarget`, `TransitTargetRefusal`, the `pub(crate)` `ValidatedTransitTargetResolver`, `install_validated_target_resolver`, `resolve_validated_target`, `request_outbound_dial` and `live_session_peers`; `Bootstrap` supplies the validated store/snapshot through `BootstrapValidatedTargetResolver`. `plan616_bootstrap_resolver_returns_only_validated_store_records` proves only validated records resolve and unknown targets are typed refusals; no new task, socket or dial worker is added |
| Both no-live-session cases and the existing dial authority | `TransitServiceError::NoActiveSession` from a `peer_index` miss queues one pending entry and issues one bounded `request_outbound_dial` through the narrow seam; a delivery `RouterDeliveryOutcome::NoActiveSession` reuses `deliver_inner`'s existing request and issues no second request. `plan616_peer_index_miss_issues_one_bounded_dial_request`, `plan616_delivery_no_active_session_issues_no_second_dial_request`, `plan616_tunnel_data_delivery_no_active_session_no_second_dial` pass |
| Typed refusal and immediate rollback | A missing/unvalidated record, bare hash, refused dial request or queue refusal returns a typed refusal and immediately rolls back a just-committed build registration. `plan616_absent_resolver_seam_keeps_terminal_rollback`, `plan616_unvalidated_target_is_typed_refusal_with_immediate_rollback`, `plan616_refused_dial_request_is_typed_refusal_and_rolls_back` pass |
| Enqueue, pending disposition and flush | A validated target with an accepted dial request (or a delivery `NoActiveSession` whose request was already made) queues an entry under the existing deadline and keeps receive-tunnel registration live; the flush uses the existing `install_peer`/`flush_pending_for_peer_at` path and the same bounded delivery seam. `plan616_pending_build_flushes_accepted_on_live_session`, `plan616_live_owner_pending_is_not_terminal_and_flushes_on_install_peer_at` pass |
| Terminal rollback and release on every path | Every terminal non-`Accepted` outcome rolls back the build registration; expiry at 30 seconds, session close, cancellation, graceful/hard shutdown and service cancel release pending work and never deliver afterwards. `plan616_pending_expiry_sweep_releases_at_deadline`, `plan616_flush_at_deadline_releases_instead_of_delivering`, `plan616_session_close_releases_pending_as_no_active_session`, `plan616_cancellation_releases_pending_and_never_delivers`, `plan616_shutdown_releases_pending_and_never_delivers`, `plan616_flushed_queue_full_rolls_back_build_registration`, `plan616_restart_starts_without_pending_work` pass |
| `TunnelData` parity without build-registration rollback | `plan616_tunnel_data_pending_and_flush_gates_volume_on_accepted` and `plan616_tunnel_data_release_never_counts_volume_or_rolls_back` prove pending data uses the same bounds and flush, has no registration to roll back, and records forwarded volume only on terminal `Accepted` |
| Terminal-only evidence and honest snapshot | `TransitBuildEvidence.delivery` stays a terminal `RouterDeliveryOutcome`; no `Pending` variant is added and no `build_accepted=1` or terminal delivery evidence is emitted while pending. Accepted-build logging/counting names the terminal outcome on immediate and flushed paths; `transit_owned_queued_work` and the snapshot report pending counts and return to zero after release. The owner and gateway loops count `pending` separately from failures; `plan616_*` plus `transit_compose` 60 passed cover the paths |
| Regression and static | Plan 502, Plan 597, Plan 253/254, Plan 604, Plan 612 and self-reply/self-loop tests stay green (below); `check-m11-transit-boundaries.sh`, `check-m11-per-epoch-composition.sh`, `check-runtime-boundaries.sh`, `check-dependency-direction.sh`, scoped clippy and `cargo fmt --all --check` pass |
| No new mechanism or claim | No new task, timer, socket, thread, dial worker, tunnel, crypto primitive, dependency, configuration key, `unsafe` code or `RouterDeliveryOutcome` variant; no live public gate or stock-peer transit claim; identity and committed trial file unchanged; support-surface advertisement zero; `router.version` stays `0.9.62` |

## Verification

Local, this working tree, 2026-12-20. No CI claim. The plan's §11 block was run exactly and passed; no router process or public window was opened by this plan. The two WP0 seams were reviewed in `transit_composition` (10 tests) and the `Bootstrap` resolver test in `transit_composition` (10 passed); `m11_transit_i2pd_external` is the external i2pd lane and its 1 ignored test remains ignored.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo test --locked -p i2pr-daemon --lib transit_compose -- --test-threads=1` | exit 0, 60 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib transit_owner -- --test-threads=1` | exit 0, 4 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib transit_composition -- --test-threads=1` | exit 0, 10 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test transit_composition -- --test-threads=1` | exit 0, 3 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test transit_participation_lane -- --test-threads=1` | exit 0, 2 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test m11_transit_data_plane -- --test-threads=1` | exit 0, 2 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test m11_transit_live_owner -- --test-threads=1` | exit 0, 41 passed, 0 failed |
| `bash scripts/check-m11-transit-boundaries.sh` | exit 0, passed (8 rules, 9 controls exercised) |
| `bash scripts/check-m11-per-epoch-composition.sh` | exit 0, passed |
| `bash scripts/check-runtime-boundaries.sh` | exit 0, 12 NetDB rules, 7 transport rules, Tokio manifest rule ok |
| `bash scripts/check-dependency-direction.sh` | exit 0, `dependency direction: ok` |
| `cargo clippy --locked -p i2pr-daemon --all-targets --all-features -- -D warnings` | exit 0 |

## Sanitized pending and terminal evidence

The tests record counts, typed outcomes and refusal reasons, booleans and the 30-second deadline only; no raw router hash, host address, payload, cell bytes or key is written. They cover the `peer_index` miss and delivery `NoActiveSession` cases; per-peer capacity one and global capacity two exact/plus-one; the resolver/dial-seam refusals; no second dial on the delivery-outcome path; queue insertion and accepted flush; expiry, session close, cancellation, shutdown and service cancel release; immediate queue/validation/dial rollback versus deferred terminal non-`Accepted` rollback; `TunnelData` volume only on terminal `Accepted` and no build rollback; no terminal evidence while pending; and the honest snapshot baseline and return to zero. No live public window was opened for Plan 616; deterministic and loopback evidence is this plan's evidence, Plan 617 owns the public live trial, and no stock-peer transit claim is made. The identity and committed trial file are unchanged; support-surface advertisement stays zero; `router.version` stays `0.9.62`.

## What this plan does not claim

No live transit delivery, forwarded-cell volume, public participation or stock-peer interoperability is claimed. Pending work is internal and bounded; it is released on shutdown/cancellation and is never delivered afterwards. Plan 253/254's rollback rule is forward-amended only in its pending timing; both historical closures and Plans 502, 597, 604 and 612 remain untouched. Plan 616 did not absorb Plans 613–615 or 617.
