# Plan 597 closure — shutdown stops admitting transit builds

**Status: closed — `passed-shutdown-stops-admitting-transit-builds`.** Infrastructure. The
shared lifecycle admission flag now reaches the transit owner: `request_graceful`
clears the flag, and the transit owner checks it before participation revalidation on
every inbound short-build dispatch. A post-signal build is refused with the typed
`ShuttingDown` reason, counted under its own `shutting-down` label, and allocates no
registration; an already established tunnel keeps forwarding until the existing outer
token is cancelled. The four transit-owner log paths now derive `tier` from the ingress
transport (`ssu2-transit`, `ntcp2-transit`, or neutral `transit`) while leaving
`transport=` authoritative. No live run is claimed by this plan and nothing is
advertised.

- Plan: `plans/implementation/network-participation/597-shutdown-stops-admitting-transit-builds.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Lifecycle seam: `crates/i2pr-daemon/src/service_lifecycle.rs:144` (flag clear in
  `request_graceful`) and `:168` (`admit_new_sessions_flag`)
- Composition path: `crates/i2pr-daemon/src/ssu2_enabled_setup.rs:388` →
  `Ssu2TransitInputs.admit_new_sessions` (`ssu2_transit_setup.rs:26`) →
  `TransitCompositionInputs.admit_new_sessions` (`transit_composition.rs:113`) →
  `build_transit_owner` (`transit_composition.rs:302`) →
  `TransitLiveOwner::install_admission_flag` (`transit_owner.rs:765`)
- Refusal seam: `TransitRefusalReason::ShuttingDown`
  (`crates/i2pr-daemon/src/transit_participation.rs:115`, label `shutting-down` at
  `:128`, counter field `shutting_down` at `:172`); checked at
  `crates/i2pr-daemon/src/transit_owner.rs:1296` in
  `refuse_unless_participating` before participation revalidation
- Log tier: `TransitIngressTransport::tier` (`transit_owner.rs:93`): NTCP2 →
  `ntcp2-transit`, SSU2 → `ssu2-transit`, unspecified → `transit`; used by all four
  transit-owner log paths (`transit_owner.rs:1090`, `:1108`, `:1123`, `:1135`)
- Default construction: `TransitLiveOwner` owns an always-true `Arc<AtomicBool>` until
  `install_admission_flag` replaces it (`transit_owner.rs:736`); tests that do not own
  a lifecycle pass `admit_new_sessions: None`
- Commit: the commit that adds this record. The commands below were run on that tree
  before the commit.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| 4.1 graceful closes admission, not established data | `the_graceful_signal_stops_build_admission_without_cancelling_the_owner` proves a pre-signal build is admitted, `request_graceful` clears the shared flag without cancelling the owner token, the next build returns `LiveBuildOutcome::ParticipationRefused(ShuttingDown)`, the active count is unchanged, and the shutdown refusal count is 1; `the_graceful_signal_keeps_established_tunnel_data_and_cancel_still_stops_it` proves an established tunnel forwards after the signal and stops after token cancellation |
| 4.2 cancellation semantics stay | the outer token is not cancelled by graceful, and the second test cancels it explicitly and observes the data path stop; `request_hard` still stores the same flag false and issues the hard command |
| 4.3 no race after the signal | the owner reads the shared `Arc<AtomicBool>` with `Ordering::Acquire` at each build dispatch (`transit_owner.rs:1296`); the lifecycle clears it with `Ordering::Release` before publishing the graceful command |
| 4.4 refusal counted and sanitized | `TransitRefusalReason::ShuttingDown` records into `TransitRefusalCounts.shutting_down`; the refusal path logs `build_accepted=0`, `refusal_reason=shutting-down`, `tier`/`transport`, and the existing 8-character `peer_hash_prefix`, with no key, hash, or payload added; `the_shutdown_refusal_has_its_own_label_and_counter` passes |
| 4.5 tier matches transport | `transit_inbound_tier_labels_name_the_ingress_transport` asserts SSU2 → `ssu2-transit`, NTCP2 → `ntcp2-transit`, unspecified → `transit`; the four log paths use `transport.tier()` and keep `transport=`; existing NTCP2 evidence and the transit checker self-test stay green |
| 4.6 no advertisement or capability change | no wire/config default/dependency/socket/task/timer added; `router.version` stays `0.9.62`; participation remains opt-in and non-advertised |
| WP1 lifecycle propagation | production path passed from `prepare_ssu2_enabled_service` through both transit inputs into the live owner; all other callers stay explicit with `admit_new_sessions: None` |
| WP2 refuse after graceful | typed variant, counter, top-of-refusal check, accept-before/refuse-after and established-forward/cancel tests pass |
| WP3 tier label | `TransitIngressTransport::tier` plus unit assertions and log call sites updated; NTCP2 fixtures keep `ntcp2-transit` |
| WP4 end-to-end lifecycle | `the_graceful_signal_stops_build_admission_without_cancelling_the_owner` drives `ServiceLifecycleController::request_graceful` against a composed `TransitLiveOwner` built by `build_transit_owner` |
| §15 no live run claimed | every verification below is a deterministic unit or shell self-test; no router process was started for this plan |

## Verification

Local, this working tree, 2026-12-14. No router process was started and no socket was
opened by this plan. The workspace-wide routine floor was not run for this plan; the
plan's §11 block and the production transit-composition integration test are the
acceptance surface.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-daemon --lib transit_owner -- --test-threads=1` | exit 0, 4 passed |
| `cargo test --locked -p i2pr-daemon --lib transit_composition -- --test-threads=1` | exit 0, 9 passed |
| `cargo test --locked -p i2pr-daemon --lib service_lifecycle -- --test-threads=1` | exit 0, 9 passed |
| `cargo test --locked -p i2pr-daemon --lib transit_participation -- --test-threads=1` | exit 0, 17 passed |
| `cargo test --locked -p i2pr-daemon --test transit_composition -- --test-threads=1` | exit 0, 3 passed |
| `bash tests/integration/network-participation/run-transit-window.sh --self-test` | exit 0, `self-test: ok` |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` | exit 0, `self-test ok` |
| `cargo fmt --all --check` | exit 0 |
| `python3 scripts/check-comment-hygiene.py` | exit 0, clean |

## Compatibility

No wire change and no config schema change. A peer sees the existing participation
refusal path; no new reply type is invented. Existing NTCP2 log lines keep
`tier=ntcp2-transit`; only SSU2 ingress lines change tier, and `transport=` is
unchanged. `specs/support.toml`, the committed trial file, and historical closure
records are untouched.

## Unblock audit

Plan 592 stays blocked at `exploration-slow`; its closure is not edited. Plan 595 is
not unblocked by this plan and remains on its own live-window outcome. Plan 596 is
independent and owns the classed dual-transport install. Plan 587 stays ready; Plans
574, 571, 572, and 577 keep their recorded states; Plans 598–601 await their external
prerequisites. No plan is promoted to ready or closed by this closure, and nothing is
advertised.

## What this plan does not claim

No live transit build was observed after a graceful signal in a running router; the
proof is deterministic in-process composition and lifecycle tests. The graceful path
stops build admission only; established tunnels continue under the existing retirement
allowance and outer-token cancellation. No transit capability, public participation, or
protocol support is promoted.