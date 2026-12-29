# Plan 614 closure — publish truthful SSU2 capabilities in dual-transport records

**Status: closed — `passed-publish-truthful-ssu2-capabilities-in-dual-transport-records`.** Capability. Deterministic implementation of the stock `4`/`6`/`B`/`C` SSU2 address alphabet, runtime-authored `B` eligibility, Plan 526's live-only `C`, typed stale-letter refusals and a stock-aware Plan 495 predicate. No new live window was opened: Plan 618's passed closure (ADR 0053) satisfies the corrective prerequisite formerly blocked on Plan 613, whose historical closed-blocked closure remains unchanged, and Plan 526's closure remains the `C` authority. The committed trial file and identity `2ec1012d` are unchanged, `specs/support.toml` advertises zero entries, `router.version` stays `0.9.62` and no advertisement is raised.

- Plan: `plans/implementation/network-participation/614-publish-truthful-ssu2-capabilities-in-dual-transport-records.md`
- Corrective prerequisite satisfied: `plans/closure/network-participation/618-status.md` (passed) and `docs/adr/0053-fresh-peer-test-confirmation-supersedes-older-contradictions.md`
- Historical prerequisite (unchanged, not rewritten): `plans/closure/network-participation/613-status.md` (blocked at `blocked-integration-not-established`) and `docs/adr/0051-stock-compatible-three-party-peer-test.md`
- `C` authority (unchanged): `plans/closure/network-participation/526-status.md`
- Preserved authorities: Plan 604's classed install and ADR 0050 `R` gate (`docs/adr/0050-peer-test-confirmed-public-reachability.md`), Plan 612's checked out-of-session send, Plan 589's six-fact gate, Plan 591's retry and Plan 597's shutdown admission
- Changed production owners: `crates/i2pr-netdb/src/floodfill_role.rs`, `crates/i2pr-netdb/src/local.rs`, `crates/i2pr-runtime/src/ssu2_runtime.rs`, `crates/i2pr-runtime/src/lib.rs`, `crates/i2pr-daemon/src/router_i2np.rs`, `crates/i2pr-daemon/src/router_info_publication_task.rs`, `crates/i2pr-daemon/src/self_publication.rs`, `crates/i2pr-daemon/src/ssu2_bind.rs`
- Changed tests and scripts: `crates/i2pr-daemon/tests/ssu2_introducer_advertisement.rs`, `ssu2_introducer_advertisement_boundary.rs`, `ssu2_introducer_publication_boundary.rs`, `ssu2_introducer_address.rs`, `router_info_publication_address.rs`, `router_info_publication_address_boundary.rs`, `scripts/plan495-peer-eligibility.py`, `scripts/check-router-readiness-contract.py`
- Changed documentation: `docs/architecture/i2pr-netdb.md`, `i2pr-runtime.md`, `i2pr-daemon.md`, `i2pr-transport-ssu2.md`, `specs/CONFORMANCE.md`, `specs/QUALIFICATION-GATES.md`, `specs/protocols/09-ssu2.md`, this record, `plans/registry.md` and `plans/subsystems/network-participation-roadmap.md`
- Commit: the focused commit that adds this record and the Plan 614 implementation, test, script, documentation and planning updates. The unrelated `crates/i2pr-daemon/src/trial_destination.rs` clippy hygiene fix is committed separately, and the pre-existing `ssu2_peer_test_verdict_boundary` guard drift left by Plan 618's `active_firewalled_verdict()` helper is fixed in its own test-only commit.

## What changed

1. **NetDB local stock-aware qualifier.** `floodfill_role.rs` adds a private strict `LocalSsu2Capabilities` parser and keeps the direct, role-bearing and introducer-only rules exclusive. The direct rule accepts a host and port with an optional family digit (must cover the host family when present), optional `B` and no `C`; the role-bearing rule requires `C` with optional `B` and optional family in any unique order; the introducer-only rule forbids host/port, requires a family letter and accepts optional `B`, never `C`. Empty caps, duplicate known letters, unknown bytes (local strictness), `f`, `R`, class letters and family/host mismatch are typed refusals; stock `BC`, Java `B4`/`B6`, family-optional `B`/`C`/`BC` and any unique order are accepted. Remote `Ssu2Capabilities::parse` is unchanged and stays stock-permissive. `local.rs` qualifies a published dual SSU2 address by the union of the direct and role rules; the three published builders and their documentation use that qualification without relaxing the exclusive local forms.
2. **Runtime-authored `B` and Plan 526 `C` seam.** `Ssu2LiveCapabilities` exposes `capability_string` and `introducer_capability_string`. `live_capabilities(family)` reports `peer_test` only when the runtime is running (not shut down), the existing `peer_test` configuration is enabled and a usable bound socket exists for that family (non-unspecified IP, non-zero port); it reports `introducer_role` only from the existing live introducer role. There is no new configuration key, compile-time constant or remote-peer claim. Direct publication composes `4`/`4B`/`4C`/`4BC` and `6`/`6B`/`6C`/`6BC`; observed stock material emits absent caps, `B`, `C` or `BC`; introducer-only material emits `4`/`4B`/`6`/`6B` and never `C`.
3. **Install gate and typed counters.** The runtime install gate applies strict local caps validation and hostless/unpublished family-bound checks in addition to the stock-permissive transport parse. A stale `C` is refused as `StaleIntroducerRole` before a stale `B` as `StalePeerTestCapability`; both retain priority over form/locality checks. The gate never rewrites a refused record, and the per-cycle owner/daemon composition recomputes caps from current live state rather than grandfathering a previous record. `SelfPublicationCounters`/`SelfPublicationCounterSnapshot` add `withheld_stale_peer_test` and `withheld_stale_introducer_role` (mapped from the runtime refusal reasons) alongside the runtime snapshot fields `install_refused_stale_peer_test` and `install_refused_stale_introducer_role`.
4. **Daemon composition.** `router_i2np.rs` builds published dual-transport SSU2 caps only through the runtime seam; the operator-bind published-host path follows the same seam and the unpublished base emits only the bind family digit. The daemon never reads `peer_test` or `introducer_service` directly to manufacture `B` or `C`. `router_info_publication_task.rs` and `ssu2_bind.rs` pass the runtime's live capabilities at composition/bind time. Full coverage is pinned by the existing readiness-contract and boundary checks.
5. **Plan 495 peer eligibility.** `scripts/plan495-peer-eligibility.py` uses the strict stock caps parser and family coverage for all three peer predicates. Stock `B`/`C`/`BC`/`B4`/`B6` and i2pr `4B`/`6B`/`4BC`/`6BC` in any unique order are handled, `C`-bearing rows remain skipped for reachability, `B`-less and below-floor rows remain unsatisfied and malformed/duplicate/family-mismatched caps are refused. The `0.9.62` floor, the profile-drift check and the selection verdict are unchanged.
6. **Documentation and specs.** Architecture deep-dives, conformance, qualification gates (new §49) and the SSU2 protocol note document the truthful capability rule, the stock shapes, the stale refusals and the unchanged `R`/class gate; the lab profile table and support inventory are unchanged.

## Sanitized composition and refusal lines

Observed deterministic key=value facts from the Plan 614 test assertions. Values contain only counts, typed reasons, booleans, names and short fixed capability strings; no raw hashes, host addresses, payloads or keys.

```text
direct_composition ipv4 peer_test=false role=false caps=4
direct_composition ipv4 peer_test=true role=false caps=4B
direct_composition ipv4 peer_test=false role=true caps=4C
direct_composition ipv4 peer_test=true role=true caps=4BC
direct_composition ipv6 peer_test=false role=false caps=6
direct_composition ipv6 peer_test=true role=false caps=6B
direct_composition ipv6 peer_test=false role=true caps=6C
direct_composition ipv6 peer_test=true role=true caps=6BC
direct_composition unknown_family caps=none
introducer_only ipv4 caps=4 peer_test=false never_c=true supports_relay=false
introducer_only ipv4 caps=4B peer_test=true never_c=true supports_relay=false
introducer_only ipv6 caps=6 peer_test=false never_c=true supports_relay=false
introducer_only ipv6 caps=6B peer_test=true never_c=true supports_relay=false
observed_stock_caps none=absent peer_only=B role_only=C both=BC
operator_bind_published caps_none=4 caps_peer_only=4B caps_role_only=4C caps_both=4BC
operator_bind_unpublished caps_ipv4=4 caps_ipv6=6 both_live_never_manufactures_b_or_c=true
dual_record_classless caps_none=4 caps_peer_only=4B caps_role_only=4C caps_both=4BC
dual_record_classed class_letter=N reachable=false ssu2_caps=4BC info_caps=N contains_R=false
netdb_direct accepted_examples=4,6,4B,6B,B,B4,46,46B,B46 refused_examples=empty,BB,4B4,4f,f,R,4R,4N,4X,4B6C4,family_mismatch
netdb_role accepted_examples=C,BC,CB,4C,4BC,46C,46BC,B4C,C4B refused_examples=empty,B,4,4B,6,4C4,BCB,4CB4,4CR,4Cf,CC,family_mismatch
netdb_introducer accepted_examples=4,6,46,64,B4,4B,B6,6B,46B,B64 refused_examples=empty,B,4C,BC,4BC,C,44,46B4,4B6B,4f,R4,N4,4R,Bf,4X
netdb_forms_exclusive direct_or_role_or_introducer=true
install_gate_stale intent=stale_b4b reason=StalePeerTestCapability stale_peer_test_count=1 stale_role_count=0
install_gate_stale intent=stale_c4c reason=StaleIntroducerRole stale_peer_test_count=1 stale_role_count=1
install_gate_stale intent=stale_bc4bc reason=StaleIntroducerRole stale_peer_test_count=1 stale_role_count=2
install_gate_priority stale_role_over_stale_peer_test=true
install_gate_live_peer intent=4b_live accepted=true
install_gate_live_peer intent=4bc_without_role reason=StaleIntroducerRole role_present=true
install_gate_live_both intent=4bc accepted=true
install_gate_live_both intent=6bc accepted=true
install_gate_peer_test off_unbound=no_peer_test
install_gate_peer_test unspecified=no_peer_test zero_port=no_peer_test unknown_family=no_peer_test
install_gate_after_shutdown reason=Closed stale_peer_test_delta=0
install_gate_invalid count=8 caps=4R,4f,4N,4O,4X,44,empty,6 reason=InvalidPublication stale_peer_test_delta=0 stale_role_delta=0
install_gate_absent_caps accepted=true
install_gate_any_order caps=CB4 accepted=true
install_gate_hostless caps=4C reason=InvalidPublication
install_gate_unpublished family=v6_on_v4 reason=InvalidPublication
install_gate_unpublished family=v6_on_v6 accepted=true wrong_port=InvalidPublication
advertised_peer_test off caps=4 on caps=4B both caps=4BC
advertised_role stale_role_caps=4C reason=StaleIntroducerRole count=1 stale_peer_test_count=0
advertised_role stale_peer_caps=4B reason=StalePeerTestCapability count=1
advertised_role live_peer_caps=4B accepted=true live_peer_role_caps=4BC reason=StaleIntroducerRole role_count=1 stale_peer_test_delta=0
introducer_only_live_role caps=4_or_6 contains_C=false
plan495_self_test negatives=15 probe_controls=true result=self-test_ok
plan495_profile_drift valid=true violations=0
plan495_stock_peer_test_caps accepted=B,BC,B4,4B,4BC,CB4,C4B,B6,6B,6BC,CB6,BC6
plan495_b_less_stock_caps unsatisfied=C,4,6,46
plan495_floor 0.9.61_4B=unsatisfied floor=0.9.62
plan495_c_bearing_reachability unsatisfied=C,BC,4C,4BC,CB4,6BC,46C
plan495_malformed_caps refused=empty,BB,4B4,B6B,4X,4f,4R,4_space,RN,N
b_before_plan613_negative_control live_window_replayed=false withheld_when=peer_test_off,unbound,unspecified,port_zero,shutdown;stale_b_refused=true
```

**`B`-before-613 negative control.** The pre-Plan-618 state cannot be replayed without rewriting historical closure records, and Plan 614 opens no live window. Plan 618's passed closure is the sole authority that satisfied the corrective prerequisite; the executable negative controls above prove that `B` is withheld or refused whenever the runtime peer test is not live and eligible (default-off, unbound family, unspecified address, zero port, shutdown, or a stale `B` record), and the daemon never manufactures `B` from configuration. No historical closure or ADR is edited.

## Requirement-to-evidence matrix

| Requirement | Evidence | Result |
| --- | --- | --- |
| Corrective prerequisite satisfied; no `B` before live eligibility; Plan 613/526 closures preserved | Plan 618 passed closure and ADR 0053 linked; Plan 613 blocked closure and ADR 0051 untouched; runtime `live_capabilities_require_enabled_usable_bound_family_and_running_runtime` and `install_gate_refuses_stale_b_and_c_with_typed_counters` cover disabled/unbound/default-off/unspecified/port-zero/shutdown/stale-`B` controls; Plan 526 stale-`C` tests remain green | passed |
| Stock alphabet and exclusive local rules; remote parser permissive; no `f`/`R`/class in SSU2 caps | NetDB `direct_ssu2_qualifier_accepts_stock_shapes_and_refuses_invalid_caps`, `relay_role_ssu2_qualifier_is_c_only_and_family_covered_any_order` and `introducer_only_ssu2_qualifier_requires_family_optional_b_and_no_c` pass; `i2pr-transport-ssu2` all-targets passes with its unchanged any-order/unknown-tolerant/duplicate-refusing parse tests; `R` stays classed-only | passed |
| Truthful dual-transport composition `4/4B/4C/4BC` and `6/6B/6C/6BC` plus stock observed `B`/`C`/`BC` | Runtime `capability_string_covers_the_stock_alphabet_and_unknown_family`, `direct_publication_material_composes_truthful_caps_and_role_flag`, `observed_publication_material_uses_stock_optional_caps_from_live_seam`, `introducer_publication_material_composes_optional_b_and_never_c`; daemon `public_dual_record_composes_truthful_caps_from_live_seam`; advertisement `the_published_capability_adds_b_only_while_peer_test_is_live` and `the_published_capability_carries_the_role_letter_only_while_the_role_is_live` | passed |
| Unconditional `B` removed from operator-bind base; unpublished base carries family only | Daemon `operator_bind_caps_follow_live_seam_and_never_manufacture_b_or_c` covers NONE/peer-only/role-only/both published caps and IPv4/IPv6 unpublished family-only output; daemon boundary guard `the_guard_reports_an_owner_that_...`/`the_guard_accepts_a_truthful_family_capability_composition` and `router_info_publication_address_boundary` pass; readiness-contract pins pass | passed |
| Stale `B`/`C` typed refusal, counters, priority, no record rewrite; invalid local caps refused | Runtime `install_gate_refuses_stale_b_and_c_with_typed_counters` and `install_gate_enforces_local_stock_caps_and_hostless_family`; advertisement `the_install_gate_refuses_a_stale_role_letter` and `the_install_gate_accepts_b_only_while_peer_test_is_live`; self-publication counters and snapshot pins in readiness-contract; `ssu2_introducer_advertisement_boundary` and `ssu2_introducer_publication_boundary` pass | passed |
| Plan 526 `C` live-only/direct-only; introducer-only never `C` | `ssu2_introducer_advertisement` (`the_install_gate_accepts_a_role_letter_while_the_role_is_live`, `the_router_publishes_the_role_bearing_record_and_counts_it`, `the_introducer_only_form_never_carries_the_role_letter`, `the_netdb_third_rule_is_exact`, `the_third_builder_signs_the_role_bearing_address_and_the_first_two_refuse`) and boundary suites pass | passed |
| Plan 604 classed install/`R`, Plan 612 checked send, Plan 589/591/597 preserved | `router_i2np` suite passes (47 passed, 1 ignored) including `public_dual_record_live_shaped_base_installs_classed`, `..._installs_classless`, `..._withdraws_r_when_the_proof_is_gone`, `..._refusals_name_their_check_and_branch`; `router_info_publication_address` (8 passed), `ssu2_three_party_peer_test` (6 passed), `reachability_peer_test_join` (8 passed), `ssu2_peer_test_verdict` (10 passed) | passed |
| Plan 495 predicate/self-tests stock-aware; floor and verdict unchanged | `python3 scripts/plan495-peer-eligibility.py --self-test` reports `self-test ok (15 predicate negatives, purity probes, evidence and hygiene controls, profile-drift control)`; `--profile-drift` reports valid true, violations `[]`; floor remains `0.9.62` | passed |
| No new machinery/advertisement; unchanged identity/trial file/version; docs and planning updated | No dependency, Cargo.lock, config key, task, timer, socket, crypto primitive or `unsafe` changes; `router.version` stays `0.9.62`; `caps=f` stays refused; support advertised entries stay zero; committed trial file and identity `2ec1012d` unchanged; architecture/spec/registry/roadmap updated; historical closures untouched | passed |

## Verification

Local, this Linux workstation, working tree on 2026-12-20. No CI claim. These are deterministic unit, boundary and loopback-fixture tests; none opens the public network or a new live window. Commands were run after the Plan 614 production, script and documentation edits and before this closure record was written.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo test --locked -p i2pr-transport-ssu2 --all-targets` | exit 0; all binaries passed |
| `cargo test --locked -p i2pr-netdb --all-targets` | exit 0; all binaries passed |
| `cargo test --locked -p i2pr-runtime --lib ssu2_runtime -- --test-threads=1` | exit 0; 55 passed, 0 failed, 106 filtered |
| `cargo test --locked -p i2pr-daemon --lib router_i2np -- --test-threads=1` | exit 0; 47 passed, 0 failed, 1 ignored, 1107 filtered |
| `cargo test --locked -p i2pr-daemon --test ssu2_introducer_address -- --test-threads=1` | exit 0; 11 passed (malformed-form fixture updated so stock `B` is accepted and relay `C` is refused on the introducer-only form) |
| `cargo test --locked -p i2pr-daemon --test ssu2_introducer_advertisement -- --test-threads=1` | exit 0; 17 passed |
| `cargo test --locked -p i2pr-daemon --test ssu2_introducer_advertisement_boundary -- --test-threads=1` | exit 0; 27 passed |
| `cargo test --locked -p i2pr-daemon --test ssu2_introducer_publication -- --test-threads=1` | exit 0; 10 passed |
| `cargo test --locked -p i2pr-daemon --test ssu2_introducer_publication_boundary -- --test-threads=1` | exit 0; 35 passed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test -- --test-threads=1` | exit 0; 6 passed |
| `cargo test --locked -p i2pr-daemon --test reachability_peer_test_join -- --test-threads=1` | exit 0; 8 passed |
| `cargo test --locked -p i2pr-daemon --test ssu2_peer_test_verdict -- --test-threads=1` | exit 0; 10 passed |
| `cargo test --locked -p i2pr-daemon --test router_info_publication_address -- --test-threads=1` | exit 0; 8 passed |
| `cargo test --locked -p i2pr-daemon --test router_info_publication_address_boundary -- --test-threads=1` | exit 0; 32 passed |
| `python3 scripts/plan495-peer-eligibility.py --self-test` | exit 0; `self-test ok (15 predicate negatives, purity probes, evidence and hygiene controls, profile-drift control)` |
| `python3 scripts/plan495-peer-eligibility.py --profile-drift` | exit 0; valid true, violations `[]` |
| `python3 scripts/check-router-readiness-contract.py` | exit 0; `router-readiness contract checks passed` |
| `python3 scripts/check-router-readiness-contract.py --self-test` | exit 0; `router-readiness contract self-test passed` |
| `bash scripts/check-ssu2-vectors.sh` | exit 0; manifest complete and hashes match |
| `bash scripts/check-m12-floodfill-boundaries.sh` | exit 0; `M12 floodfill boundaries passed` |
| `bash scripts/check-runtime-boundaries.sh` | exit 0; `runtime boundary checks passed` (8 approved Tokio holders) |
| `bash scripts/check-dependency-direction.sh` | exit 0; `dependency direction: ok` |
| `cargo test --locked --workspace --all-targets -- --test-threads=1` | exit 0; all workspace test binaries passed (including the corrected `ssu2_introducer_address` and `ssu2_peer_test_verdict_boundary` fixtures) |
| `cargo clippy --locked -p i2pr-transport-ssu2 -p i2pr-netdb -p i2pr-runtime -p i2pr-daemon --all-targets --all-features -- -D warnings` | exit 0 |
| `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` | exit 0 |
| `RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps` | exit 0 |
| `cargo test --locked --workspace --doc` | exit 0 |

## Invariant, security and migration review

- **No widened machinery or advertisement.** No new dependency, `Cargo.lock` change, configuration key, task, timer, socket, crypto primitive or `unsafe` code. `router.version` stays `0.9.62`, `caps=f` remains refused, `specs/support.toml` keeps zero advertised entries and nothing is published beyond the runtime-authored stock SSU2 family/`B`/`C` caps.
- **Truthful capability ownership.** `B` is never derived from configuration opt-in, a remote peer's claim, a compile-time assumption, a previous process or an on-disk RouterInfo. `C` remains Plan 526's live role and is never added to the introducer-only form. The install gate refuses stale claims before publication and a refused record never replaces the installed one.
- **Migration.** Existing `4`/`6`/`4C`/`6C` records remain valid; stock `B`/`C`/`BC`/`B4`/`B6` and i2pr composites are accepted under the matching exclusive rule in any unique order; no family-first requirement is imposed locally. Unconditional-`B` records are not grandfathered: they are refused or recomposed without `B` until the runtime seam reports live eligibility.
- **Shutdown and cancellation.** Shutdown closes the seam and the gate returns `Closed` without incrementing stale counters; no post-shutdown install path was added. The existing Plan 597 admission rule is unchanged.
- **No live claim.** Plan 614 opens no public window, touches no live data directory, seeds no store, starts no second router and does not edit any historical closure or accepted ADR. The identity prefix `2ec1012d`, its unchanged mtime, the byte-identical committed trial file and free TCP/UDP 17654 are checked independently after this closure.

## What this plan does not claim

Plan 614 makes no new live-network claim, no transit-forward claim, no indexer-page claim and no support advertisement. Plan 618 remains the live public integration/peer-test evidence for the prerequisite; Plan 619 remains blocked at `blocked-page-not-retrieved` for the separate legacy LeaseSet2 validation gap. Plans 613's historical closure and all other historical closures remain untouched.
