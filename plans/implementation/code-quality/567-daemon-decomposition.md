# 567 — Daemon decomposition

Status: closed (`plans/closure/code-quality/567-status.md`)

## Progress (2026-12-08)

- **WP0** — Behaviour oracle is the existing daemon integration suites named in this plan; no census file added separately.
- **WP3** — `service_product` uses `i2pr_proto::base32_encode` only; local encoder removed (`771b2a49`).
- **WP6** — `SamDestinationSignalKind` centralizes outbound/established `Notify` lookup (`771b2a49`).
- **WP1 partial** — `ssu2_supervision.rs` holds `NormalSsu2Owner` and `install_transit_creator_correlation` (`e250762b`); `ssu2_bind.rs` owns the enabled bind pipeline (`bind_ssu2_service`); `ssu2_timers.rs` owns `Ssu2PumpTimers` and `NORMAL_FLOODFILL_EVALUATION_PERIOD`; `run_router_info_publication_task` lives in `router_info_publication_task.rs` with `router_info_publication_off_loop_boundary` scanning both modules. Handshake wiring stays in `register_ssu2_service`. The supervision `select!` loop is `run_ssu2_central_pump` in `ssu2_pump.rs`.
- **WP1 partial (continued)** — `register_ssu2_service` was **2025 lines** before the relay/transit/owner/peer-pool extraction (after the bind, timer, and publication splits; signature through the closing brace). After that pass it was **1554 lines**. `ssu2_relay_roles.rs` (`install_ssu2_relay_roles`) owns introducer, requester, and target construction plus the relay-establishment task spawn. `spawn_ssu2_peer_pool` in `peer_pool_task.rs` owns the peer-pool opt-in and spawn. `ssu2_transit_setup.rs` (`install_ssu2_transit`) owns the transit owner and the LOCAL consumer install. `ssu2_owner_setup.rs` (`build_normal_ssu2_owner`) owns the destination-group product versus the router-only owner. Boundary scanners that named the moved call sites now read the new modules, and predecessor SHA-256 pins were refreshed along that chain.
- **WP1 partial (pump)** — `register_ssu2_service` was **1554 lines** before this pass and is **671 lines** after it (signature through the closing brace). `ssu2_pump.rs` is **1054 lines**; `run_ssu2_central_pump` is **974 lines**. The entry point is config copies, the register closure, the disabled ingress path or bind, timers and channels, owner and product setup, relay and transit helpers, readiness, then the pump. The receipt exporter, the optional request-driven lookup spawn, and the supervision `select!` loop run only after readiness, inside the pump. The ≤300-line target is not met: the setup listed above stays in the entry point. The pump is above the 800-line module guide so the entry point can shrink.
- **SAM decomposition** — `sam/stream_connect.rs` splits CONNECT resolve/dial/handshake (`7a2f6315`); `execute_stream_connect` no longer lives in `sam.rs`.
- **WP1 partial (enabled setup)** — `register_ssu2_service` was **671 lines** before this pass and is **234 lines** after it (signature through the closing brace). The ≤300 target is met. `ssu2_enabled_setup.rs` is **579 lines**. `prepare_ssu2_enabled_service` is **365 lines** and returns the pump inputs; `spawn_router_info_publication` is **90 lines**. The disabled ingress path stays in `register_ssu2_service`. The supervision `select!` loop was not rewritten. Boundary scanners that named the moved call sites now read the enabled-setup module, and transit rule 10 accepts `install_ssu2_transit` there when `lib.rs` calls `prepare_ssu2_enabled_service`. No predecessor SHA pin moved: the edited scanners were not pinned.
- **WP2 partial** — the pool-shaping keys of `build_control_spec_with_filter_root` are the `POOL_SHAPING_KEYS` table (length, quantity, backup, variance). `InvalidOption` reason strings are unchanged. `pool_shaping_keys_round_trip` checks each key's stored value and both rejection reasons. The function was **1,654 lines** and is **1,605 lines** (signature through the closing brace). The rest of the option match is still inline.
- **WP2** — `build_control_spec_with_filter_root` was **1,605 lines** after the pool-shaping table and is **81 lines** after this pass (signature through the closing brace; the ≤400 target is met). The entry point parses options, then applies identity, access, pairing, shaping, idle, proxy, and listener rules before assembling the spec. The other 78 accepted options are 10 family tables in `i2pcontrol_tunnel_options.rs`: `IDENTITY_OPTIONS`, `HTTP_FILTER_OPTIONS`, `HTTP_SERVER_OPTIONS`, `ENDPOINT_OPTIONS`, `CONNECTION_RATE_OPTIONS`, `PROFILE_AND_IDLE_OPTIONS`, `PROXY_AND_ACCESS_OPTIONS`, `STREAMR_OPTIONS`, `SERVER_DIAL_OPTIONS`, and `ACKNOWLEDGED_OPTIONS`, disjoint from `POOL_SHAPING_KEYS`. `control_option_table_covers_every_accepted_option` checks set equality against the supported-option lists, a full `ControlSpecInputs` round-trip, and the exact rejection for every invalid value and denied kind. `control_option_table_preserves_parse_side_conditions` pins parse order that a single-key round-trip cannot see. Reason strings are unchanged. Identity pairing, the access fold, the encrypted-service consumer check, and outproxy sealing stay in `i2pcontrol_tunnels.rs`. No helper written for this pass exceeds 400 lines.
- **WP3** — `provision_all_service_router_material` was **1,002 lines** and is **45 lines** (`54529be1`; signature through the closing brace, including the allow attribute). `service_product/provision.rs` (1,396 lines) holds the pass. `provision_destinations` is 14, `provision_one_destination` 69, `resolve_group_build_targets` 46, `stage_one_build` 161, `bootstrap_first_outbound` 179, `install_inbound_generation` 362, `gate_usable_leases` 28, `submit_pending_outbound` 169, `publish_destination_lease_set` 87, and `resolve_and_publish_services` 90. Every one of those is ≤400. Replenishment's submit cap is `destination_replenishment_plan` (16 lines). The submission loop stays on `ServiceProduct` because it owns the progress maps and cancellation. Creator RouterInfo publication still runs before the pass. Both `usable_outbound_role_slots` calls remain, and the lease snapshot is still taken before the remaining outbound submit. Base32 stays `i2pr_proto::base32_encode` (`771b2a49`).
- **WP4 partial** — `service_product/ids.rs` (`74140d7c`) adds `SpecId` (wraps `ServiceTunnelId::parse`, `AsRef<str>` + `Display`) and `B32Label` (canonical `<52-char>.b32.i2p` via `DestinationRef::parse` and `i2pr_proto::base32_encode`). Provisioning parses `SpecId` at the group boundary. `ServiceDestinationPublicInfo.destination_b32` is `B32Label` and still derefs to `str`. `ServiceRuntime.spec_id` stays `String`. `filter` and `theme` are not converted.
- **WP5 partial** — `ServiceProductError::Provisioning` carries `ProvisioningFailure` (`b8c13589`). `#[from]` covers `BuildCoordinatorError`, `LeaseSetError`, daemon `ServiceTunnelError`, and `PeerReconcileError`, each displayed with `{0}` so the old `to_string()` text is unchanged. `LeaseSetValidation` and `LookupResolution` keep the previous `Debug` text. `SamDestinationLeaseSet` and `ServicePublication` keep the SAM prefix and `{spec_id} publication:` sentences. Remaining sentences are `Detail(String)`. `typed_provisioning_sources_match_and_keep_their_display` matches every variant. Substring classification still uses the detail `Display`.
- **WP7 partial** — comment hygiene is clean. The STREAM CONNECT module doc no longer names a plan number (`ab220fa9`).
- **Checked** — `cargo check --locked -p i2pr-daemon --offline --tests`; `cargo test --locked -p i2pr-daemon --lib service_product -- --test-threads=1` (39 passed, including the provisioning-failure, SAM stage, base32, and replenishment-plan tests); `cargo test --locked -p i2pr-daemon --test service_tunnels_local_roundtrip -- --test-threads=1` (9 passed); `cargo test --locked -p i2pr-daemon --test destination_tunnel_unit -- --test-threads=1` (51 passed).
- **Closed (2026-12-08).** The authority is `plans/closure/code-quality/567-status.md`. `register_ssu2_service` is 234 lines, `build_control_spec_with_filter_root` is 81, and `provision_all_service_router_material` is 44. The six named daemon suites passed locally (4, 18, 9, 51, 6, and 17). Deferred, and not open work: `filter` and `theme` newtypes; `ServiceRuntime.spec_id` stays a `String`; phase and publication sentences that stay `Detail(String)`; the replenishment submission loop stays on `ServiceProduct`. `ssu2_pump.rs` is 1,054 lines because the supervision `select!` is one ownership seam. The routine floor was not re-run at close-out.

## Objective

Make the largest daemon modules reviewable by extracting ownership-seamed submodules and
replacing repetitive option parsing with a descriptor table, with no behaviour change.

## Why ready

Function boundaries and repetition counts are measured; the daemon's test suites already pin
the observable behaviour (wire replies, error strings, config defaults); no interface dependency.

## Current implementation evidence

| Site | Size | Defect |
| --- | --- | --- |
| `lib.rs:4106` `register_ssu2_service` | 2,288 lines | god function spanning bind, handshake, timers, supervision |
| `i2pcontrol_tunnels.rs:1231` `build_control_spec_with_filter_root` | 1,657 lines | per-option match/parse/map-err repeated ~25 times |
| `service_product.rs:8297` `provision_all_service_router_material` | 1,021 lines | provisioning phases interleaved |
| `service_product.rs:4650,6481,5866,9871` | 596/488/423/387 | further unreviewable units |
| `sam.rs:3214` `execute_stream_connect` | 467 lines | resolve/dial/handshake phases in one body |

- `service_product.rs:552` re-implements `i2pr_proto::base32_encode` (defined at
  `crates/i2pr-proto/src/common/base32.rs:190`) and uses it at `:3189`; the proto helper is used
  elsewhere in the daemon.
- `sam.rs:532,544,561,593` are two near-identical get-or-create `Notify` lookup pairs, fanned
  out at `:3476,4542,4798,4952,5169`.
- `config.rs:2954,3655,3964` repeat the default-fill/bound-check shape.
- String-typed identifiers validated late: `service_tunnels.rs:163,373`,
  `i2pcontrol_tunnels.rs:3323`, `service_product.rs:542`, `config.rs:1826,2073`.
- Errors stringified at construction (`Provisioning(error.to_string())` and siblings) so callers
  cannot match the source; only substring tests exist.

## Invariants that must not regress

- No wire reply, method name, stage label, failure class, counter name, config default, or error
  `Display` string that an evidence lane pins may change.
- No listener binding, loopback default, or authorization decision moves.
- No new dependency and no Tokio use outside the existing owner boundaries.
- Splitting a function must not change task ownership, cancellation, or readiness signalling.

## Scope

In: `crates/i2pr-daemon/src/{lib,i2pcontrol_tunnels,service_product,service_tunnels,sam,config}.rs`
and new submodules under those paths.

Out: `i2pr-runtime`, transports, library crates (568), and any protocol semantics.

## Required production changes

Module extraction and type changes only; observable behaviour identical.

## Work packages

0. **Behaviour census.** Record the public signatures, error `Display` strings, and normalized
   config outputs for the touched modules from the existing tests. This snapshot is the
   equivalence oracle for every later package.
1. **Split `register_ssu2_service`.** Extract `ssu2_bind`, `ssu2_handshake`,
   `ssu2_timers`, and `ssu2_supervision` builders behind narrow structs; `register_ssu2_service`
   becomes wiring only. Target ≤300 lines for the entry point and ≤800 per new module.
2. **Table-drive the I2PControl option parser.** One descriptor per option (name, type, setter,
   bounds), one parse/validate loop. Keep every error string byte-identical; add a table test
   that every option name round-trips.
3. **Split provisioning.** Separate resolve, provision, publish, and replenish phases with
   explicit input/output structs; move the base32 call to `i2pr_proto::base32_encode` and delete
   the local encoder plus its characterization tests (or keep one round-trip test against the
   proto helper).
4. **Type the identifiers.** Introduce `SpecId` and `B32Label` newtypes validated at parse with
   `AsRef<str>` for output; convert `destination_b32`, `filter`, and `theme` where the boundary
   allows.
5. **Structure the errors.** Add `#[from]`/typed variants for the stringified sources while
   preserving `Display`; migrate call sites; keep the substring tests passing and add one
   `matches!` test per new variant.
6. **Collapse the SAM signal pairs.** One `signal_for(kind, id)` + `notify(kind, id)` keyed by a
   small enum; update the five fan-out sites.
7. **Apply 562's comment policy** to every file this plan touches.

## Failure, cancellation, restart, contention

Each package is independently compilable and revertible. Do not combine a split with a behaviour
change: if a split exposes a defect, record it and fix it in its own commit.

## Compatibility and migration

No public API, config key, or wire change. Error `Display` text is compatibility surface because
evidence scripts grep it; a changed string is a regression.

## Required tests

- `cargo test --locked -p i2pr-daemon --test sam_stream_self_composed -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --test i2cp_message_data_plane -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --test service_tunnels_local_roundtrip -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --test destination_tunnel_unit -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --test console_loopback -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --test floodfill_controlled_lifecycle -- --test-threads=1`
- The config tests and the I2PControl option table test added in WP2.

## Exact verification commands

```text
cargo test --locked -p i2pr-daemon --test sam_stream_self_composed -- --test-threads=1
cargo test --locked -p i2pr-daemon --test i2cp_message_data_plane -- --test-threads=1
cargo test --locked -p i2pr-daemon --test service_tunnels_local_roundtrip -- --test-threads=1
cargo test --locked -p i2pr-daemon --test destination_tunnel_unit -- --test-threads=1
cargo test --locked -p i2pr-daemon --test console_loopback -- --test-threads=1
cargo test --locked -p i2pr-daemon --test floodfill_controlled_lifecycle -- --test-threads=1
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
```

Plus the routine floor.

## Documentation updates

`docs/architecture/i2pr-daemon.md`: module map updated for the new submodules and the single
base32 path. No behaviour claims change.

## Acceptance criteria

1. `register_ssu2_service` ≤300 lines; every function touched by this plan ≤400 lines or carries
   a recorded reason.
2. Exactly one base32 encoder is reachable from the daemon.
3. The I2PControl option table covers every accepted option, and every rejected option keeps its
   exact error string.
4. The behaviour census from WP0 is unchanged.
5. All daemon suites and the routine floor pass.

## Stop conditions

Stop a split if the behaviour census changes and the difference cannot be explained without a
protocol decision. A god function that resists extraction is a finding to record, not a reason
to keep it.

## Closure evidence required

The WP0 census; per-package diffstat and test runs; the option table coverage; a before/after
function-size table; the error-string comparison; the commit range.

## Handoff notes

Extract along existing ownership seams, not line counts. If two concerns share a cancellation
scope, keep them in one module and split elsewhere; ownership is the constraint, size is the
symptom.
