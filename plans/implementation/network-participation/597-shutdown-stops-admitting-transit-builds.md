# Plan 597 — shutdown stops admitting transit builds

**Status:** passed. Closure: `plans/closure/network-participation/597-status.md`. Corrective to Plan 592's Medium and Low findings.
**Subsystem:** network-participation. **Classification:** infrastructure.
**Registered:** 2026-12-14.
**Depends on:** Plan 592's closure is authoritative for the six post-SIGTERM
NTCP2 build accepts and the `tier=ntcp2-transit`/`transport=ssu2` label.
Plan 595 is in progress; it excludes post-signal events from its evidence but
leaves this admission decision to its own corrective. Plan 502/492 passed for
the transit owner and participation posture. Plans 546/548/549/574/587 and the
blocked ladder are independent.
**Posture:** Public I2P on the trial data directory. No second router.

## 1. Objective

When the daemon receives the graceful-shutdown signal, transit build admission
ends immediately: a short-build request arriving after `request_graceful`
is refused with a typed shutdown reason and allocates no transit registration,
while already established transit tunnels follow the existing retirement and
cancellation semantics. Each transit-owner log line names its actual ingress
transport family (`ssu2-transit` for SSU2, `ntcp2-transit` for NTCP2), so a
reader of the tier alone cannot mis-attribute a build.

## 2. Why ready

Plan 592's closure records six NTCP2 builds accepted after SIGTERM during the
ten-minute retirement allowance, all answered, and a forward after the signal
excluded from evidence even though admission itself never stopped. It also
records the SSU2 accept logged with `tier="ntcp2-transit"` and
`transport="ssu2"`. Section 8 of Plan 592 said shutdown stops admitting new
builds; the successor owns the decision and the transit owner's cancellation
seam.

The seam is already present. `ServiceLifecycleController::request_graceful`
(`crates/i2pr-daemon/src/service_lifecycle.rs:135`) clears the shared
`admit_new_sessions` atomic and sends `LifecycleCommand::Graceful`; the
route/pool/publication tasks already read that flag, but the transit owner
does not. The SSU2 pump holds both `transit_owner` and `group_lifecycle`
(`ssu2_pump.rs:48/82`), and `install_ssu2_transit` receives the lifecycle
controller's flag through `ssu2_enabled_setup.rs`. `TransitLiveOwner`
already checks its cancellation token in `handle_inbound_observed` and in the
forward path, and `dispatch_build_body` has one centralized participation
refusal point (`transit_owner.rs:1200`).

## 3. Current implementation evidence

- `crates/i2pr-daemon/src/service_lifecycle.rs:135` — `request_graceful`
  stores false in `admit_new_sessions` and sets `LifecycleCommand::Graceful`;
  `request_hard` does the same and sets `HardStopped`.
- `crates/i2pr-daemon/src/ssu2_pump.rs` — `transit_owner: Option<TransitLiveOwner>`
  and `group_lifecycle: ServiceLifecycleController` are fields of the pump
  input; the pump calls `note_transport_sessions` on its tick and cancels the
  transit owner only on its outer token branch, not on demand.
- `crates/i2pr-daemon/src/transit_composition.rs` — `TransitCompositionInputs`
  carries the cancellation token and identity but no admission flag;
  `dispatch_transit_inbound` hands every inbound message to the owner.
- `crates/i2pr-daemon/src/transit_owner.rs:897` — cancellation is checked at
  inbound entry and forwarding, but not at graceful shutdown; the token is
  cancelled only after the retirement allowance. `dispatch_build_body`
  (`:1200`) calls `refuse_unless_participating` (`:1248`), which has no
  shutdown state.
- `crates/i2pr-daemon/src/transit_participation.rs:100` — the typed
  `TransitRefusalReason` enum and counters have no shutdown variant.
- `crates/i2pr-daemon/src/transit_owner.rs:1051/1069/1084/1096` — every
  transit-owner info line hardcodes `tier = "ntcp2-transit"` while reporting
  `transport = ingress.transport.log_field()`.

## 4. Invariants

1. **Graceful closes admission, not established data.** After
   `request_graceful`, a new short-build request is refused with a typed
   shutdown reason and no registration is allocated. An already registered
   transit tunnel keeps the existing retirement semantics until the service
   token is cancelled, hard shutdown drains it, or its lifetime expires; the
   graceful signal itself does not silently convert existing tunnels into
   dropped forwards.
2. **Cancellation semantics stay.** The outer cancellation token and hard
   shutdown continue to drain/refuse exactly as before; this plan adds a
   build-admission stop, it does not remove any existing cancellation check.
3. **No race after the signal.** Reading the shared admission flag on each
   build dispatch means a request cannot slip through between the signal and
   the next pump tick. The flag is cleared before the graceful command is
   published.
4. **The refusal is counted and sanitized.** A shutdown refusal is logged
   with `build_accepted=0`, a stable `refusal_reason=shutting-down`, the
   transport family, and an 8-character peer prefix; no full hash, key, or
   payload is added. The refusal is counted in the participation refusal
   ledger under its own reason.
5. **Tier matches transport.** SSU2 ingress logs `tier="ssu2-transit"`;
   NTCP2 ingress keeps `tier="ntcp2-transit"`; an unspecified transport uses
   a neutral tier rather than claiming NTCP2. The existing `transport=`
   field remains authoritative. NTCP2 evidence and its checker stay valid
   unchanged.
6. **No advertisement or capability change.** Transit stays opt-in, disabled
   by default, non-advertised; `router.version` stays `0.9.62`; no new
   default, socket, task, timer, or dependency is added.

## 5. Scope

### 5.1 In scope

- Wire the existing graceful admission flag (or an equivalent
  `ServiceLifecycleController` accessor) into the transit owner through
  `TransitCompositionInputs` and `install_ssu2_transit`, keeping construction
  refusal behavior unchanged when transit is off.
- Add a typed `TransitRefusalReason` variant and counter for shutdown, and
  check it in `refuse_unless_participating`/`dispatch_build_body` before
  allocating a registration.
- Make the four transit-owner log functions derive `tier` from the ingress
  transport (SSU2 vs NTCP2 vs unspecified) without changing
  `transport=`, `build_accepted=`, `tunnel_data_forwarded=`, or peer-prefix
  fields.
- Deterministic tests for the graceful stop, established-tunnel forwarding,
  hard cancellation, refusal counting, and tier labelling.
- Documentation updates for the lifecycle and transit-owner contracts.

### 5.2 Out of scope

- Public transit capability claims or any new advertisement.
- Plan 592/595's evidence window, gate, or checker.
- Changing the ten-minute retirement allowance, SSU2 service shutdown order,
  or post-signal evidence exclusion.
- Changing participation caps/posture derived from config.

### 5.3 Explicitly refused

- Cancelling the transit token at graceful signal if that drops established
  tunnels merely to make a log disappear.
- Reporting a shutdown refusal as a participation revocation or as silent
  success.
- Changing `transport=` or weakening the NTCP2 tier check to hide the SSU2
  mislabel.
- Editing Plan 592's closure record.

## 6. Required production changes

1. `TransitCompositionInputs`/`TransitLiveOwner` accept the graceful
   admission state (the shared atomic from the lifecycle controller, with a
   default-always-admit construction for tests that do not own a lifecycle).
2. `dispatch_build_body`/participation refusal checks shutdown admission
   before dispatch and returns the typed shutdown refusal.
3. `TransitRefusalReason` and its counters gain the shutdown reason.
4. The transit-owner log tier is transport-specific.

## 7. Work packages

1. **WP1 — propagate the lifecycle state.** Pass
   `group_lifecycle.admit_new_sessions_flag()` from `ssu2_enabled_setup`
   through the transit setup and composition into `TransitLiveOwner`; keep
   existing test constructors explicit.
2. **WP2 — refuse new builds after graceful.** Add the typed refusal reason
   and counter; check the flag in the build admission path; log
   `refusal_reason=shutting-down`; prove an accept before the signal and a
   refusal after it, with no active registration change. Verify an established
   tunnel's data forward still uses the existing retirement path and that hard
   cancellation still drops/refuses.
3. **WP3 — tier label.** Derive the log tier from
   `TransitIngressTransport`; update unit assertions and driver/checker
   fixtures only where they pin the old mislabel (NTCP2 fixtures keep
   `ntcp2-transit`).
4. **WP4 — end-to-end lifecycle test.** Exercise
   `ServiceLifecycleController::request_graceful` with a live composed owner
   (or the narrowest existing lifecycle/composition test) and assert a
   post-signal build is refused without cancelling the owner's token or
   dropping an established tunnel.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A post-signal build refusal is a normal counted outcome, not a
failure of the shutdown. A build accepted before the signal follows the
existing registration/lifetime rules.

**Cancellation.** Hard shutdown still cancels/drains through the existing
token path. A second signal still takes the hard path.

**Restart.** The lifecycle flag starts true on each process start; tests do
not persist it.

**Contention.** The pump remains the only inbound dispatcher; the owner reads
an atomic flag shared with the lifecycle controller, so no new lock or task is
introduced.

## 9. Compatibility and migration

No wire change and no config schema change. The refusal behaves as a
participation refusal for the peer; no new reply type is invented. Existing
NTCP2 log lines and evidence files keep their `tier=ntcp2-transit` marking;
only SSU2 ingress lines change tier. Existing closure records are not edited.

## 10. Required tests

- A build accepted while the flag is set; after the flag is cleared (and via
  `request_graceful`) the next build returns the shutdown refusal, logs
  `build_accepted=0`/`refusal_reason=shutting-down`, allocates no
  registration, and increments the shutdown refusal counter.
- An established tunnel's data path is not refused solely by the graceful
  flag; existing cancellation still stops it.
- Hard shutdown/cancel behavior is unchanged.
- Tier label maps: SSU2 → `ssu2-transit`; NTCP2 → `ntcp2-transit`;
  unspecified → neutral; `transport=` fields unchanged.
- Existing transit-owner, lifecycle, composition, and driver/checker
  self-tests pass; the NTCP2 transit evidence checker still accepts its
  fixture.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib transit_owner -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib transit_composition -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib service_lifecycle -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib transit_participation -- --test-threads=1
bash tests/integration/network-participation/run-transit-window.sh --self-test
bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test
cargo fmt --all --check
```

## 12. Documentation

Update the transit-owner and service-lifecycle module comments/docs to say
shutdown admission ends at the graceful signal while data drains by the
existing retirement semantics, and that tier names the ingress transport.
Update the tooling/trial docs only where log fields are described.

## 13. Acceptance criteria

The deterministic tests prove a post-graceful build is refused with the
shutdown reason and no registration, the shared lifecycle flag is wired
through the production setup, hard cancellation is unchanged, and the four
transit-owner logs carry transport-specific tiers. No production behavior
change exists beyond admission stop and log tier. The focused tests and both
shell self-tests pass.

## 14. Stop conditions

- The fix would require cancelling or corrupting established tunnels to stop
  new admission.
- The shutdown flag is not wired into the production composition (a test-only
  seam would not close the finding).
- A refusal is lost (silent skip) or attributed to the wrong reason.
- The tier change breaks NTCP2 evidence/checker fixtures or hides
  `transport=`.
- A historical closure record is edited.

## 15. Closure evidence required

A closure record naming the typed refusal, the flag wiring path, the log tier
mapping, exact focused test/command outputs, and an explicit statement that no
live run is claimed by this plan. If a live observation is used, it is
bounded and sanitized; it is not a transit capability claim.

## 16. Handoff notes

Plan 592's Medium and Low findings are authoritative. The lifecycle seam is
`service_lifecycle.rs:135`; the pump owns `group_lifecycle` and
`transit_owner`; the dispatch seam is `transit_owner.rs:1200/1248`; the log
lines are `transit_owner.rs:1051–1099`. Do not change `transport=` or the
NTCP2 checker's tier requirement. Plan 596 owns the classed dual-transport
install.
