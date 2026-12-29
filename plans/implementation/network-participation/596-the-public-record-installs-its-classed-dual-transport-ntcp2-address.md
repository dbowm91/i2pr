# Plan 596 — the public record installs its classed dual-transport NTCP2 address

**Status:** passed. Closure: `plans/closure/network-participation/596-status.md`. Corrective to Plan 592's High finding.
**Subsystem:** network-participation. **Classification:** infrastructure.
**Registered:** 2026-12-14.
**Depends on:** Plan 590 passed (the bandwidth letter builder and the
classed install path). Plan 592 is blocked and its closure is authoritative
for the refusal and for the classless record. Plan 594 passed (the caps
authority, including the refusal of `caps=O`). Plan 595 is in progress and
does not inherit this finding; it claims no letter and makes no production
change. Plan 597 is the separate shutdown-admission corrective.
**Posture:** Public I2P. One process on the trial data directory. No second
router.

## 1. Objective

The publication tick on the public trial posture — RFC1918 UDP bind, declared
globally routable `ssu2.external_ipv4`, public NTCP2 bind, and `[bandwidth]`
enabled — installs one signed dual-transport RouterInfo carrying the derived
capacity letter, the SSU2 address is accepted by
`is_qualified_ssu2_address`, the NTCP2 address is accepted by
`is_published_ntcp2_address`, and the log line names
`public_ntcp2_address_installed` with a classed branch. When any check
refuses, the line names the failing check and the branch it took; it does not
collapse six checks into `InvalidIdentity`.

## 2. Why ready

Plan 592's High finding established the failure and the missing attribution:
the publication tick logged `the public NTCP2 address could not be built
reason=InvalidIdentity` at startup and no `public_ntcp2_address_installed`
line appeared, while the classless record was still published. Plans 583, 584,
585, and 588 observed `public_ntcp2_address_installed` before Plan 590
replaced `attach_public_ntcp2_address` with the qualified dual builder in
commit `197f59e4`.

The static shape is now visible in the tree. `operator_bind_ssu2_option_entries`
(`crates/i2pr-daemon/src/router_i2np.rs:3332`) builds the declared-external
session address with `host`, `port`, `v=2`, `caps=B`, `s`, and `i`, with
no `mtu` (the Plan 575 closure records that caps choice). Plan 590's
`install_public_ntcp2_dual_record` now selects that SSU2 address as the base
and both the classed and classless builders call `is_qualified_ssu2_address`
(`crates/i2pr-netdb/src/local.rs:381` and `:408`), which requires `caps` to be
exactly `4` or `6` and requires a canonical `mtu` in `1280..=9000`
(`crates/i2pr-netdb/src/floodfill_role.rs:206` and `:253`). The existing unit
fixture in `router_i2np.rs` pre-qualifies its SSU2 address with `caps=4` and
`mtu=1280`, so it never exercised the live operator-bind shape. WP1 confirms
the exact refusing check with the live-shaped record before changing it.

## 3. Current implementation evidence

- `crates/i2pr-daemon/src/router_i2np.rs:3210` —
  `install_public_ntcp2_dual_record`: six checks map to
  `Ssu2ServiceError::InvalidIdentity` (base decode, identity hash,
  `controlled_router_options`, NTCP2 address, dual builder, final encode).
  The current log at `router_info_publication_task.rs:396` prints only the
  mapped reason.
- `crates/i2pr-netdb/src/local.rs:373` and `:399` — the classless and
  classed dual builders both require `is_qualified_ssu2_address(&ssu2)` and
  `is_published_ntcp2_address(&ntcp2)`; the classed builder additionally
  requires equal globally routable hosts and appends the class letter to the
  record options.
- `crates/i2pr-netdb/src/floodfill_role.rs:206`, `:253` — SSU2
  qualification requires canonical `host`/`port`/`mtu`/`v=2`/`caps`/`s`/`i`,
  `caps` exactly `4` for IPv4 or `6` for IPv6, and the exact option
  vocabulary.
- `crates/i2pr-daemon/src/router_i2np.rs:3332` and `:3382` — the live
  operator-bind identity writes the declared host with `caps=B` (`BC` only
  while the introducer role is live) and omits `mtu`.
- `crates/i2pr-daemon/src/router_i2np.rs:5802` and `:5827` — unit tests
  using a pre-qualified SSU2 fixture and a class-N governor; they pass but do
  not cover the live base shape or a failing-check attribution.
- `tests/integration/network-participation/run-transit-window.sh:635` —
  `CLASS_INSTALL=1` today means only that an install line exists before
  shutdown; it does not check that the classed branch ran or name the
  installed class.

## 4. Invariants

1. **The qualification rules do not move.** `is_qualified_ssu2_address` and
   `is_published_ntcp2_address` stay as strict as they are now. The fix
   produces a record the existing rules accept; it does not weaken a rule or
   exempt the trial profile.
2. **The published dual record is qualified on both transports.** Its SSU2
   address has one canonical host/port/mtu/v/caps/s/i, the family letter only,
   and keys bound to the router identity; its NTCP2 address has host, port,
   `v=2`, `s`, and `i` naming the declared external host and the bound
   NTCP2 listen port.
3. **The declared host and bind rules do not move.** The external IPv4 must be
   globally routable unicast, the bind port non-privileged, the NTCP2 host the
   external address rather than the LAN bind, and no `publish_bound_address`
   or advertisement setting is flipped. `router.version` stays `0.9.62`.
4. **No false letter and no `caps=f`.** The capacity letter is appended only
   when `CapacityEligibility::issue` admits the healthy governor and share,
   and it is the exact letter that gate derives. `caps=f` stays refused.
   A classless record stays classless when the governor is disabled or the
   class is absent.
5. **A refusal names its check and branch.** Every refusal from the install
   path carries a bounded, sanitized reason token naming the failing check
   (and the branch, `classed` or `classless`), with no key, full hash, host,
   or payload in the log. A refusal must never be presented as `InvalidIdentity`.
6. **The observation is real.** A `public_ntcp2_class_install=1` evidence
   field requires an observed `public_ntcp2_address_installed` line with the
   classed branch and the installed letter. An install line alone is not a
   classed observation.
7. **Internal seeded caps change is explicit.** The operator-bind session
   record's `caps=B` is an internal choice recorded by Plan 575. If the fix
   makes the installed dual record's SSU2 address carry the family letter and
   `mtu` (as Plan 520 D8 requires of a published address), that is intended
   and documented; peer-test and relay runtime behaviour and their gates are
   unchanged, and no capability is advertised beyond the existing profile.

## 5. Scope

### 5.1 In scope

- Typed failing-check attribution in `install_public_ntcp2_dual_record`,
  including the branch (`classed`/`classless`) and a stable reason token for
  each check.
- The smallest production fix that gives the public dual record a qualified
  SSU2 address derived from the declared-external base (host, bound port,
  family letter, `mtu`, static and intro keys), preserving the declared-host
  identity and the runtime install gate.
- Deterministic tests using an operator-bind declared-external base record
  (not only a pre-qualified fixture), both branches, the class letter, the
  absence of `caps=f`, the `router.version` pin, the global-host rule, and
  every refusal path's distinct reason.
- The install transition line carrying the branch and installed class when
  present; the driver/checker reading that line so a classed observation is
  not inferred from a classless install.
- One bounded live observation on the trial data directory with the bandwidth
  overlay enabled, stopped cleanly after the first publication tick or a
  10-minute deadline, recorded as a sanitized evidence file and accepted by a
  checker self-test.

### 5.2 Out of scope

- Shutdown admission policy and the tier label (Plan 597).
- Plan 595's store-independent gate and 60-minute transit window.
- Plan 587's indexer stream fetch.
- Publishing a bound address, enabling `ssu2.advertise`, or changing
  `router.version`.
- Any change to `is_qualified_ssu2_address`, `is_published_ntcp2_address`,
  or the netdb store selection rules.

### 5.3 Explicitly refused

- Weakening or bypassing a netdb qualification check to make the trial pass.
- Logging a full router hash, host, key, or payload in a diagnostic.
- Claiming a bandwidth letter without the observed classed install line.
- Starting a second router or contacting a reference router as a peer test.
- Editing Plan 592's closure record or the Plan 590/575 records.

## 6. Required production changes

1. `install_public_ntcp2_dual_record` returns or logs distinct failing checks
   instead of mapping them all to `InvalidIdentity`.
2. The public dual record uses a netdb-qualified SSU2 address built from the
   base record's declared-external host, bound endpoint, and keys (with the
   family capability and `SSU2_DEFAULT_MTU`, or the base's valid MTU), or the
   operator-bind session address itself is qualified at its single source if
   WP1 shows that is the cleaner seam; one owner is chosen, not two copies of
   the rule.
3. The publication transition log includes `branch=classed|classless` and,
   when classed, the class letter; no secret value is added.

## 7. Work packages

1. **WP1 — reproduce and name the refusal.** Add a deterministic test that
   builds the public trial's operator-bind declared-external record and feeds
   it to `install_public_ntcp2_dual_record`. Confirm which check refuses
   (the leading static cause is `is_qualified_ssu2_address` rejecting `caps=B`
   and missing `mtu`). Add the typed reasons and branch field, and assert a
   distinct reason for each failing check.
2. **WP2 — qualify the public dual record.** Implement the chosen single-source
   fix so the classed and classless builders accept the live-shaped base,
   preserving host/port/keys and the install gate. Add tests asserting
   `is_qualified_ssu2_address` on the installed SSU2 address,
   `is_published_ntcp2_address` on the NTCP2 address, the derived class
   letter on the router options, no `caps=f`, and `router.version=0.9.62`.
   Cover loopback/RFC1918 host refusal, missing-base refusal, and disabled
   governor.
3. **WP3 — observation contract and tooling.** Make the driver/checker treat
   `public_ntcp2_class_install=1` only for a classed install line before
   shutdown, and keep the existing negative controls (letter without install,
   classless install, post-shutdown install). Update the self-tests and
   documentation.
4. **WP4 — bounded live observation.** On the trial data directory, with the
   bandwidth overlay enabled and no transit requirement, run one process until
   the publication tick logs the classed dual install or the 10-minute
   deadline, stop cleanly, and record the sanitized evidence in
   `docs/operations/public-trial/`. Ports free afterwards, identity untouched.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A refused install logs the exact check and branch; a refused
check is not retried by widening the rule. A missing install by the deadline
is a failed/blocked observation with the last logged refusal, not a pass.

**Cancellation.** The bounded run stops cleanly; a line logged after the
shutdown marker does not count.

**Restart.** The run uses the existing trial data directory and identity; a
second start is a new run with its own observation. The identity file is not
replaced.

**Contention.** The publication task is the only installer of this record; the
runtime install gate stays the only place that binds the record to the live
endpoint and keys.

## 9. Compatibility and migration

No wire format change to SSU2 or NTCP2. The published RouterInfo is the
existing signed record with a qualified SSU2 address and the derived class
letter on the router options. A peer that previously saw the classless record
sees the same hosts and keys with the letter added. No config schema change;
the trial config remains unchanged and defaults stay off. No new dependency.

## 10. Required tests

- An operator-bind declared-external base record (RFC1918 bind, global
  declared IPv4, `caps=B`, no `mtu`) installs successfully on both the
  classed and classless branches, with a class-N governor and with none.
- `is_qualified_ssu2_address` and `is_published_ntcp2_address` return true
  for the installed dual record; `caps=f` is refused; `router.version` is
  `0.9.62`; the class letter is present exactly when the eligibility gate
  derives one.
- Each refusal check has a distinct sanitized reason; the branch is logged;
  no secret appears in the formatted log.
- Driver self-test: classed install sets `public_ntcp2_class_install=1`;
  classless install does not; late/post-shutdown install does not.
- Checker self-test: accepts the observed classed fixture; rejects a letter
  without an observed classed install; rejects a classless install presented
  as classed.
- The bounded live observation produces the sanitized evidence file and
  deterministic re-check passes.

## 11. Verification commands

```text
cargo test --locked -p i2pr-netdb --lib public_bandwidth_letter -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib public_bandwidth_letter -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib router_i2np -- --test-threads=1
bash tests/integration/network-participation/run-transit-window.sh --self-test
bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test
cargo fmt --all --check
```

The live command starts the trial configuration with the bandwidth overlay and
stops after the first publication tick or ten minutes; it is not the Plan 595
gate/hour run.

## 12. Documentation

Update `docs/architecture/tooling.md` and the public-trial README with the
classed-install observation fields and the refusal/check attribution. Note the
Plan 575 session-record caps change if the operator-bind source is changed.
Do not change any closure record.

## 13. Acceptance criteria

A classed dual-transport install observed on the public trial posture:
`transition=public_ntcp2_address_installed`, `branch=classed`,
`public_ntcp2_class_install=1`, the class letter matching
`CapacityEligibility` for the configured rates and share (N for the trial's
131072 B/s and 100%), no `caps=f`, `router.version=0.9.62`, both
qualification predicates true, and a clean shutdown. A classless run remains
accepted as classless and never carries a letter. All deterministic tests and
both self-tests pass.

## 14. Stop conditions

- A qualification rule has to be weakened or an address fabricated to install.
- A refusal check cannot be distinguished without logging a secret or an
  unbounded value.
- The classed record would carry `caps=f`, a loopback/RFC1918 host, or a
  version beyond `0.9.62`.
- A second router is started or the plan edits a historical closure record.
- The live observation is continued past its deadline to force a pass.

## 15. Closure evidence required

The sanitized classed-install evidence file with the section 13 fields, the
focused test outputs, both driver/checker self-test outputs, and a closure
record naming the failing check reproduction, the single-source fix, and the
exact observed log line. If the live observation does not install by its
deadline, the closure is blocked with the named checked refusal and the
attempt count.

## 16. Handoff notes

Plan 592's High finding is the authority for the failure. The live base is
`operator_bind_ssu2_option_entries`' declared-external form; the dual builder
is `crates/i2pr-netdb/src/local.rs:373/399`; the install entry point is
`crates/i2pr-daemon/src/router_i2np.rs:3210`; the publication caller is
`router_info_publication_task.rs:396`. Plan 597 owns shutdown admission and
the tier label; do not fold them into this plan. A classed proof is only the
observed install line, never the derived letter alone.
