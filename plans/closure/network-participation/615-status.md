# Plan 615 closure — direct exploratory DatabaseLookup and peer rotation

**Status: closed — `passed-direct-exploratory-database-lookup-and-peer-rotation`.** Capability. ADR 0052 (accepted 2026-12-18). The direct typed `DatabaseLookup` exists beside the reply-tunnel builder for `RouterInfo` and `Exploratory` only, when no inbound exploratory reply path exists and the selected peer has a live established session. Reply-tunnel use remains the default whenever any caller or provider path exists; `LeaseSet2`, `EncryptedLeaseSet2` and client lookups stay reply-tunnel-only; i2pd's type-2 exploratory downgrade is refused; direct replies are correlated and validated through the existing lookup engine and grant no reachability. Excluded candidates remain deduplicated and bounded at `LOOKUP_EXCLUDED_PEER_BUDGET = 256`. Deterministic and loopback proof only; no live public gate is claimed.

- Plan: `plans/implementation/network-participation/615-direct-exploratory-database-lookups-and-peer-rotation.md`
- ADR: `docs/adr/0052-direct-exploratory-database-lookup.md`
- Reconciles without rewriting: Plan 102's closed amendment (`plans/closure/netdb/102-amendment-status.md`) and Plan 513's closure (`plans/closure/network-participation/513-status.md`)
- Preserved authorities: Plan 514 closest-floodfill selection, Plan 509 version gate, Plan 526 role state, Plan 589 six-fact gate, Plan 604 classed install/ADR 0050 `R` gate, Plan 612 checked send, Plan 597 shutdown admission
- Commit: the commit that adds this record and the Plan 615 production, test and documentation changes. The commands below were run on that tree before the commit.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| ADR accepted and reconciled with Plan 102/513 without rewriting them | ADR 0052 records D1–D6: reply-tunnel default; narrow forward no-reply-path policy declared stricter than stock Java's established-session direct `RouterInfo` trigger; stock direct fields; narrow eligibility; bounded rotation; correlation/validation; guard update. Neither historical closure is edited |
| Direct stock wire shape exactly consumed | `crates/i2pr-netdb/src/databaselookup.rs`: `build_databaselookup_direct` emits `from=self`, `delivery_flag=false`, `reply_tunnel_id=None`, `ReplyEncryption::None` for `RouterInfo` type 2 and `Exploratory` type 3; `validate_direct_databaselookup` rejects a missing or non-self `from`, true delivery flag, reply tunnel id, non-`None` reply encryption, unsupported kinds and malformed excluded lists. Tests `direct_builder_emits_stock_shape_for_both_supported_kinds`, `direct_builder_rejects_leaseset2_kind`, `direct_builder_rejects_missing_self_and_empty_target`, `direct_builder_rejects_duplicate_excluded_peer`, `direct_validator_rejects_non_stock_fields` pass |
| Reply-tunnel default preserved and narrow eligibility | `crates/i2pr-daemon/src/netdb_seam.rs` and `netdb_participation.rs`: any caller or provider reply path keeps the existing outbound exploratory tunnel and reply path; direct mode is selected only for `RouterInfo`/`Exploratory` with no reply path, an eligible live established session and the existing target/version and validated-record constraints. LeaseSet2/client and no-session cases remain typed counted refusals; no new dial or socket is opened. `netdb_discovery_live` 32 passed and `netdb_discovery_boundary` 27 passed cover expansion, version gate and direct boundary |
| Bounded rotation and deduplicated exclusions | `crates/i2pr-netdb/src/lookup_engine.rs` and `lookup_id.rs`: one active lookup, existing total deadline, exact `256` excluded peers accepted, `257` typed refusal, failed/unanswered/cancelled attempts release and rotate only to an eligible candidate. `direct_mode_skips_ineligible_peers_and_rotates_with_dedup_exclusions`, `direct_builder_accepts_exact_budget_and_refuses_capacity_plus_one` and `lookup_peer_budget` 7 passed pin the budget and rotation |
| Direct replies correlated and validated; no reachability | The existing lookup engine validates a reply only for the active direct lookup's kind and target before any store change; stale, unsolicited, wrong-target, wrong-kind, malformed, post-cancel and post-shutdown replies are counted or ignored and record no reachability. `cancelled_direct_lookup_releases_state_and_ignores_later_store`, `direct_mode_requires_no_reply_path_and_stays_routerinfo_or_exploratory` and the boundary rules pass |
| Reply-tunnel, version, shutdown and direct-send guard retained | `crates/i2pr-daemon/tests/netdb_discovery_boundary.rs` pins the reply-tunnel path, Plan 514 selection, Plan 509 version gate, Plan 597 shutdown and the ADR-gated direct lookup; the guard reports stock direct fallback and an outbound-tunnel fallback. `direct_lookup_is_adr_gated_and_typed`, `the_guard_reports_a_stock_direct_fallback` and `the_guard_reports_a_direct_send_fallback_in_the_outbound_tunnel_path` pass |
| No new task, timer, socket, tunnel, dependency, config key or `unsafe` | Production changes are confined to the existing NetDB lookup engine/action/builder and daemon lookup seam/participation driver; existing timers, single-owner participation lock, dial worker and transport owners are reused. No wire shape, config schema, trial file or advertisement changes; `router.version` stays `0.9.62`, `caps=f` stays refused, support-surface advertisement stays zero |
| Documentation and closure | `docs/architecture/i2pr-netdb.md` and `docs/architecture/i2pr-daemon.md` describe the direct fields, reply-tunnel default, eligibility, rotation budget and correlation rule; `specs/CONFORMANCE.md` records only the tested deterministic subset. Plan 102, Plan 513, Plan 514, Plan 604, Plan 612 and all historical closures are untouched |

## Verification

Local, this working tree, 2026-12-20. No CI claim. The plan's §11 block was run except that `lookup_peer_budget` is an `i2pr-netdb` test target, not an `i2pr-daemon` target (the plan's line named the wrong package); the corrected command is below and passed. No live router process, public window or socket was opened by this plan; deterministic and loopback tests are the evidence.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo test --locked -p i2pr-netdb --all-targets` | exit 0, 10 targets, 461 passed, 0 failed |
| `cargo test --locked -p i2pr-netdb --lib databaselookup -- --test-threads=1` | exit 0, 10 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib netdb_seam -- --test-threads=1` | exit 0, 19 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib netdb_participation -- --test-threads=1` | exit 0, 45 passed, 0 failed |
| `cargo test --locked -p i2pr-netdb --test lookup_peer_budget -- --test-threads=1` | exit 0, 7 passed, 0 failed (corrected package; plan §11 named `i2pr-daemon`) |
| `cargo test --locked -p i2pr-daemon --test netdb_discovery_live -- --test-threads=1` | exit 0, 32 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test netdb_discovery_boundary -- --test-threads=1` | exit 0, 27 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test lookup_target_version_boundary -- --test-threads=1` | exit 0, 12 passed, 0 failed |
| `bash scripts/check-m12-floodfill-boundaries.sh` | exit 0, passed (`M12 floodfill boundaries passed`) |
| `bash scripts/check-runtime-boundaries.sh` | exit 0, 12 NetDB rules, 7 transport rules, Tokio manifest rule ok |
| `bash scripts/check-dependency-direction.sh` | exit 0, `dependency direction: ok` |
| `cargo clippy --locked -p i2pr-netdb -p i2pr-daemon --all-targets --all-features -- -D warnings` | exit 0 |

## Sanitized direct-lookup evidence

Deterministic tests record counts, typed refusal reasons, booleans and fixed labels only; no raw router hash, host address, payload or key is written. The direct builder tests cover both `RouterInfo` and `Exploratory`, the rejection of `LeaseSet2`, missing self, wrong delivery flag, reply-tunnel id and reply encryption; the engine tests cover the absent reply-path predicate, reply-path default, ineligible peers, exact `256` and `257`, rotation, duplicate exclusions, stale/wrong-target/wrong-kind replies and cancellation; the boundary tests accept only the ADR-gated direct lookup and still reject an outbound-tunnel fallback and a direct LeaseSet/client send. No live public gate was opened for Plan 615: deterministic and loopback evidence is this plan's evidence, and Plan 617 owns the later public trial. The identity and committed trial file are unchanged; support-surface advertisement stays zero; `router.version` stays `0.9.62`.

## What this plan does not claim

No stock-peer direct-lookup interoperability, traffic, or live public success is claimed. Reply-tunnel use remains the default; direct mode never pre-empts an available path, never serves LeaseSet2/client lookups, never creates a reply path or a new dial/socket, and never grants reachability or a peer-test result. Plan 102's amendment closure and Plan 513's closure remain historical records; the ADR reconciles the forward policy without rewriting either. Plan 614, Plan 616 and Plan 613 remain separate; none was absorbed.
