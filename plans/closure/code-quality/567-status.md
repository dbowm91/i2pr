# Plan 567 — daemon decomposition

**Closure record.** The plan of record is
`plans/implementation/code-quality/567-daemon-decomposition.md`.
This record is the authority on what the plan closed, what it did not, and on
what the evidence is.

## Status

Plan 567 is **closed**. `register_ssu2_service` is 234 lines.
`build_control_spec_with_filter_root` is 81 lines.
`provision_all_service_router_material` is 44 lines. The daemon's only base32
encoder is `i2pr_proto::base32_encode`. `ssu2_pump.rs` is 1,054 lines and is
the recorded exception: the supervision `select!` is one ownership seam.

## What the plan closed

- **WP0.** The behaviour oracle is the daemon suites named in the plan. No
  separate census file was added.
- **WP1.** The SSU2 registration entry point is wiring. Bind, timers,
  supervision helpers, relay roles, transit, the destination-group or
  router-only owner, the peer-pool spawn, enabled setup, and the publication
  task are separate modules. The supervision `select!` lives in
  `run_ssu2_central_pump` and was not rewritten.
- **WP2.** Accepted I2PControl options are descriptor tables. Pool shaping is
  `POOL_SHAPING_KEYS`. The other accepted options are ten family tables in
  `i2pcontrol_tunnel_options.rs`: `IDENTITY_OPTIONS`, `HTTP_FILTER_OPTIONS`,
  `HTTP_SERVER_OPTIONS`, `ENDPOINT_OPTIONS`, `CONNECTION_RATE_OPTIONS`,
  `PROFILE_AND_IDLE_OPTIONS`, `PROXY_AND_ACCESS_OPTIONS`, `STREAMR_OPTIONS`,
  `SERVER_DIAL_OPTIONS`, and `ACKNOWLEDGED_OPTIONS`. Identity pairing, the
  access fold, the encrypted-service consumer check, and outproxy sealing stay
  in `i2pcontrol_tunnels.rs`. Invalid-option reason strings are unchanged.
- **WP3.** One provisioning pass is `provision_destinations` then
  `resolve_and_publish_services`. The phases live on
  `ServiceRouterProvisioning` in `service_product/provision.rs`. Creator
  RouterInfo publication still runs before the pass. The replenishment
  submission loop stays on `ServiceProduct` because it owns the progress maps
  and cancellation. The local base32 encoder is gone.
- **WP4, partial.** `SpecId` wraps `ServiceTunnelId::parse`. `B32Label` is the
  canonical `<52-char>.b32.i2p` form. `ServiceDestinationPublicInfo.destination_b32`
  is a `B32Label`. `filter` and `theme` are not converted.
  `ServiceRuntime.spec_id` stays a `String`.
- **WP5, partial.** `ServiceProductError::Provisioning` carries
  `ProvisioningFailure`. `#[from]` covers `BuildCoordinatorError`,
  `LeaseSetError`, daemon `ServiceTunnelError`, and `PeerReconcileError`, each
  displayed with `{0}` so the previous `to_string()` text is unchanged.
  `LeaseSetValidation` and `LookupResolution` keep the previous `Debug` text.
  `SamDestinationLeaseSet` and `ServicePublication` keep the SAM prefix and the
  `{spec_id} publication:` sentences. Other sentences stay `Detail(String)`.
- **WP6.** `SamDestinationSignalKind` is the outbound and established `Notify`
  lookup. The five fan-out sites use it.
- **WP7.** Comment hygiene on the files this plan touched is clean. The STREAM
  CONNECT module doc does not name a plan number (`ab220fa9`).
- **SAM CONNECT.** Resolve, dial, and handshake live in `sam/stream_connect.rs`.
  `execute_stream_connect` calls those three phases.

## Implementation commits

The 567 commits from `771b2a49` through `48a210f9`. Plan 566 and Plan 568
commits sit in that git range and are not this plan.

| Commit | What it is |
| --- | --- |
| `771b2a49` | One base32 encoder (`i2pr_proto::base32_encode`); `SamDestinationSignalKind` |
| `e250762b` | `NormalSsu2Owner` and transit-creator correlation in `ssu2_supervision.rs` |
| `7a2f6315` | SAM `STREAM CONNECT` resolve, dial, and handshake in `sam/stream_connect.rs` |
| `34aaeea8` | Enabled SSU2 bind in `ssu2_bind.rs` |
| `cd414673` | `Ssu2PumpTimers` in `ssu2_timers.rs` |
| `86b3a430` | `run_router_info_publication_task` in `router_info_publication_task.rs` |
| `8e16580f` | Relay, transit, peer-pool, and owner setup modules |
| `d83cdb85` | Predecessor boundary pins refreshed after the owner split |
| `b9040716` | Plan progress: `register_ssu2_service` line counts after that split |
| `a6e2ce20` | Supervision `select!` moved into `run_ssu2_central_pump` |
| `b6dcd8f1` | Enabled setup in `ssu2_enabled_setup.rs`; entry point meets 300 lines |
| `55185aaa` | Pool-shaping keys as a table |
| `fff86b13` | Plan progress: registration size and the shaping table |
| `54529be1` | Provisioning phases in `service_product/provision.rs` |
| `74140d7c` | `SpecId` and `B32Label` |
| `02083500` | The remaining I2PControl option families as tables |
| `b8c13589` | `ProvisioningFailure`; displayed text unchanged |
| `ab220fa9` | Plan number removed from the STREAM CONNECT module comment |
| `48a210f9` | Plan progress for the provisioning, identifier, and error passes |

This record, the registry row, the roadmap, and the daemon module-map rows are
the docs commit that follows `48a210f9`.

## Requirement-to-evidence matrix

| # | Requirement | Evidence |
| --- | --- | --- |
| 1 | `register_ssu2_service` ≤300 lines; every function this plan touched ≤400 lines, or a recorded reason | Entry point 234 lines (signature through the closing brace). Phase functions in `provision.rs` are 14 to 361 lines. `prepare_ssu2_enabled_service` is 365. `run_ssu2_central_pump` is 974. That function, and the 1,054-line `ssu2_pump.rs`, stay together because the supervision `select!` is one ownership seam. Splitting it would change who owns cancellation and the ticks. |
| 2 | Exactly one base32 encoder is reachable from the daemon | `service_product/ids.rs` and the service-product characterization test call `i2pr_proto::base32_encode`. The local encoder is gone (`771b2a49`). |
| 3 | The I2PControl option table covers every accepted option, and every rejected option keeps its exact error string | Ten family tables plus `POOL_SHAPING_KEYS`. `control_option_table_covers_every_accepted_option` checks set equality, a full `ControlSpecInputs` round-trip, and the exact rejection for every invalid value and denied kind. `control_option_table_preserves_parse_side_conditions` pins parse order. Reason strings were not edited. Those tests were not re-run in this close-out. |
| 4 | The behaviour census is unchanged | The six daemon suites named in the plan passed locally at close-out. No wire reply, method name, stage label, failure class, counter name, config default, or pinned `Display` string was an intended change. |
| 5 | The named daemon suites pass | Local, this worktree. Counts below. The routine floor and workspace clippy were not re-run at close-out. |

## Before and after

Signature through the closing brace. The before column is the plan's
registration census. The after column was remeasured at close-out, on
`48a210f9`.

| Unit | Before | After |
| --- | ---: | ---: |
| `register_ssu2_service` | 2,288 | 234 |
| `build_control_spec_with_filter_root` | 1,657 | 81 |
| `provision_all_service_router_material` | 1,021 | 44 |
| `execute_stream_connect` | 467 | 8 |

The CONNECT body is `resolve_stream_connect` (218), `dial_stream_connect` (77),
and `handshake_stream_connect` (209). `sam/stream_connect.rs` is 651 lines.

New modules at close-out, whole file:

| Module | Lines | What it owns |
| --- | ---: | --- |
| `ssu2_bind.rs` | 255 | Enabled bind |
| `ssu2_timers.rs` | 42 | Pump intervals |
| `ssu2_supervision.rs` | 145 | `NormalSsu2Owner` |
| `ssu2_relay_roles.rs` | 253 | Introducer, requester, target |
| `ssu2_transit_setup.rs` | 172 | Transit owner and LOCAL consumer |
| `ssu2_owner_setup.rs` | 271 | Destination-group product or router-only owner |
| `ssu2_enabled_setup.rs` | 579 | Enabled setup after bind; `prepare_ssu2_enabled_service` is 365; `spawn_router_info_publication` is 90 |
| `ssu2_pump.rs` | 1,054 | Receipt exporter and the supervision `select!`. `run_ssu2_central_pump` is 974. Accepted exception |
| `i2pcontrol_tunnel_options.rs` | 1,437 | The ten option-family tables |
| `service_product/provision.rs` | 1,396 | Resolve, provision, publish, and the replenishment submit-cap plan |
| `service_product/ids.rs` | 112 | `SpecId`, `B32Label` |

Provisioning phase functions, same measurement: `provision_destinations` 14,
`provision_one_destination` 69, `resolve_group_build_targets` 46,
`stage_one_build` 160, `bootstrap_first_outbound` 178,
`install_inbound_generation` 361, `gate_usable_leases` 28,
`submit_pending_outbound` 168, `publish_destination_lease_set` 86,
`resolve_and_publish_services` 90, `destination_replenishment_plan` 16.
Each is ≤400.

## Verification

Local, this worktree. Not a CI receipt. These six suites are the close-out run.
The routine floor was not re-run.

```text
cargo test --locked -p i2pr-daemon --test sam_stream_self_composed -- --test-threads=1
  4 passed
cargo test --locked -p i2pr-daemon --test i2cp_message_data_plane -- --test-threads=1
  18 passed
cargo test --locked -p i2pr-daemon --test service_tunnels_local_roundtrip -- --test-threads=1
  9 passed
cargo test --locked -p i2pr-daemon --test destination_tunnel_unit -- --test-threads=1
  51 passed
cargo test --locked -p i2pr-daemon --test console_loopback -- --test-threads=1
  6 passed
cargo test --locked -p i2pr-daemon --test floodfill_controlled_lifecycle -- --test-threads=1
  17 passed
python3 scripts/check-plan-registry-drift.py
  exit 0 (390 plan rows; support surfaces 144: 0 advertised, 135 not advertised, 9 unmarked)
python3 scripts/check-doc-paths.py
  every documented repository path exists
```

Earlier local runs, recorded in the plan Progress and not repeated at close-out:
`cargo check --locked -p i2pr-daemon --offline --tests`, and
`cargo test --locked -p i2pr-daemon --lib service_product -- --test-threads=1`
(39 passed, including the provisioning-failure, SAM stage, base32, and
replenishment-plan tests). Workspace `cargo clippy` was not re-run at close-out.
The I2PControl option-table tests and the config tests were not re-run at
close-out.

## Migration and compatibility

No public API, config key, listener bind, or wire byte change. Error `Display`
text that an evidence lane greps is unchanged: provisioning sources display
with `{0}`, and the I2PControl invalid-option reason strings were not edited.
Nothing is advertised.

## Security and contention

No new dependency. No Tokio use outside the existing daemon owner. The
supervision `select!` was moved as a whole, so cancellation, the ticks, and
readiness signalling keep one owner. No secret type, log line, or capability
claim changes. `SpecId` and `B32Label` reject a value the previous parsers
rejected. They do not widen what a caller may name.

## Documentation

`docs/architecture/i2pr-daemon.md` names the new SSU2 modules,
`i2pcontrol_tunnel_options.rs`, `sam/stream_connect.rs`, and the existing
`service_product/provision.rs` and `service_product/ids.rs` rows. The plan
Progress section points here. `plans/registry.md` and
`plans/subsystems/code-quality-roadmap.md` §4, §7, and §12 mark 567 closed and
the program complete. No skill, `AGENTS.md`, or `README.md` copy of this state
was added. Predecessor closure records are unchanged, including the sentences
in `plans/closure/code-quality/566-status.md`,
`plans/closure/code-quality/568-status.md`, and
`plans/closure/code-quality/569-status.md` that say 567 was still open.

## Limitations

- `filter` and `theme` are still plain strings. `ServiceRuntime.spec_id` is
  still a `String`.
- Phase and publication sentences that were not a typed source stay
  `Detail(String)`. Callers of those sentences still match on `Display`.
- The replenishment submission loop stays on `ServiceProduct`.
- `ssu2_pump.rs` is 1,054 lines. The module guide was ≤800. The supervision
  `select!` is one ownership seam, and splitting it would change that
  ownership. This is an accepted exception, not a missed extraction.
- The opening census also named four further `service_product` units. Three
  functions there are still over 400 lines and were not a work package:
  `advance_destination_pools_at` (592),
  `resolve_remote_destination_for_service_inner` (463), and
  `handle_recovered_envelope` (412), remeasured at close-out. No successor
  plan is registered for them.
- The routine floor, workspace clippy, the I2PControl option-table tests, and
  the config tests were not re-run at close-out.

## Findings by severity

### None — nothing blocks the decomposition

The six named daemon suites passed locally. No wire, bind, or `Display`
regression was found in that run.

### Low — recorded, not fixed

- `ssu2_pump.rs` stays above the 800-line module guide so the `select!` keeps
  one owner.
- `filter` and `theme` were not given newtypes.
- Three `service_product` functions named in the opening census remain over
  400 lines. They were not a work package.
- The routine floor was not re-run at close-out. The verification above is
  local.

## Unblock audit

No registered plan lists 567 as a hard or interface dependency. The Wave 2
siblings, 566 and 568, are already closed. 569 is closed. Closing 567 unblocks
nothing. No row moves to `ready`.

## Roadmap disposition

567 is **closed**. Plans 562–569 are closed. The code-quality program is
complete. The completion definition's 400-line function guide has one recorded
exception: `run_ssu2_central_pump`.

## Handoff notes

- Do not split `run_ssu2_central_pump` to meet a line count. The `select!` is
  the ownership seam.
- Do not rewrite 566, 568, or 569 to say 567 is closed. This record and the
  registry row are the correction.
- A `Display` string an evidence script greps is compatibility surface. A
  later typed-error pass has to keep that text.
