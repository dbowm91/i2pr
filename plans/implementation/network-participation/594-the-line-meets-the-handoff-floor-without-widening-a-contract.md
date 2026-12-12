# Plan 594 — the line meets the handoff floor without widening a contract

**Status:** passed. Closure: `plans/closure/network-participation/594-status.md`. Corrective successor to the tree Plans 590 and 591 left at `197f59e4`.
**Subsystem:** network-participation. **Classification:** infrastructure.
**Registered:** 2026-12-12. The 2026-12-12 audit of `197f59e4` found the gaps this plan closes.
**Depends on:** Plan 590 passed, Plan 591 passed, Plan 587 ready with its implementation in the tree. Plan 588 stays blocked and is not touched. Plan 593 is independent: it corrects records and evidence, this plan corrects the tree, and either may run first. No live run is a dependency.
**Posture:** No network. No socket is opened, no process is started, and no public peer is contacted. Nothing is advertised.

## 1. Objective

1. `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` exits 0 on this line's tree, with no crate-level allow added and no flag weakened.
2. A locally built published record cannot carry a bandwidth or transport capability letter the builder did not derive. `caps=O` is refused, so the classed builder cannot compose `caps=ON`.
3. The routing pin's documentation states the behavior the 591 closure relies on — a pin serves every send until it expires, leaves the installed LeaseSet2, or the remote is forgotten — and a test fails if the pin becomes one-shot.

Objective 2 is the only production behavior change, and it narrows what the tree accepts. Objective 3 changes comments and adds a test; it does not change behavior.

## 2. Why ready

The audit of `197f59e4` measured three things.

**The floor does not pass.** The command stops first on two `doc_lazy_continuation` lints outside this line's crates: `crates/i2pr-service-tunnels/src/irc/client_filter.rs:18` and `crates/i2pr-transport-ssu2/src/publication.rs:30`. Each is a lone `//!.` or `//!;` line after a wrapped sentence. Because both crates sit upstream of the daemon, the daemon's own lints are only reachable through `--no-deps`.

**The daemon's own lints.** `cargo clippy --locked -p i2pr-daemon --all-targets --all-features --no-deps -- -D warnings` reports 30 distinct source locations — the compiler summarises them as 28 errors in the lib and 30 in the lib test. Eight were introduced by this line: five at `197f59e4` and three at `484768c3` (Plan 587's implementation). The other 22 predate this line. `i2pr-client` and `i2pr-netdb` are clippy-clean under the same command.

**Two latent contract gaps.** `LocalRouterInfoBuilder::validate_options` refuses `f, B, K, L, M, N, P, R, S, U, X` (`crates/i2pr-netdb/src/local.rs:753-767`). `O` is missing, and `O` is a bandwidth tier letter. `build_with_published_dual_transport_bandwidth_class` validates the caller's options first, then appends `class.as_capability()` to whatever `caps` holds (`local.rs:421-423`). So `caps=O` passes validation and the builder emits `caps=ON` — two bandwidth letters on one record, one of them a class the router's own governor never issued. The existing test covers `f` only (`local.rs:1794-1810`).

`crates/i2pr-client/src/routing.rs:425-427` describes `pinned_outbound_leases` as "One-shot outbound lease pins" that set "the next composed send", and `pin_outbound_lease` repeats "the next outbound compose" (`routing.rs:449`). `select_lease` returns a live pin and removes it only when expired (`routing.rs:659-667`); `register_resolved_remote` removes it when the pinned tunnel is no longer in the installed LeaseSet2 (`routing.rs:611-631`); `forget_remote` removes it (`routing.rs:694-697`). The 591 closure describes the sticky behavior, so the comments are wrong and the code is right.

## 3. Current implementation evidence

The 30 daemon locations, by file, with the commit that introduced each:

| Location | Lint | Origin |
| --- | --- | --- |
| `config.rs:3488` | manual `!RangeInclusive::contains` | `484768c3` |
| `config.rs:3991` | redundant closure | pre-existing |
| `destination_streaming.rs:362` | `let…else` → `?` | `484768c3` |
| `destination_streaming.rs:405` | collapsible `if` | `197f59e4` |
| `destination_streaming.rs:1311` | `clone` on `Copy` `Lease2` | `197f59e4` |
| `exploratory_build.rs:2188`, `:2237` | collapsible `if` | pre-existing |
| `exploratory_driver.rs:682` | redundant guard | pre-existing |
| `integration_snapshot.rs:31` | public `len` without `is_empty` | `197f59e4` |
| `netdb_participation.rs:1948` | `let…else` → `?` | `197f59e4` |
| `peer_pool_task.rs:218` | 8 arguments / 7 | pre-existing |
| `router_i2np.rs:1031` | let-binding has unit value | pre-existing |
| `router_i2np.rs:3205` | 8 arguments / 7 | `197f59e4` |
| `router_i2np.rs:3284` | 8 arguments / 7 | pre-existing |
| `router_i2np.rs:5331` | field assignment outside `Default::default()` | pre-existing |
| `service_product/provision.rs:285` (×2), `:292` (×2), `:467`, `:522`, `:572`, `:575`, `:679` | needless borrow | pre-existing |
| `ssu2_admission.rs:196`, `ssu2_bind.rs:196` | needless borrow | pre-existing |
| `ssu2_supervision.rs:625` | large enum variant (1216 bytes) | pre-existing |
| `trial_destination.rs:400`, `:690` | collapsible `if` | pre-existing |
| `trial_destination.rs:1339` | collapsible `if` | `484768c3` |

The two upstream doc sites are the reason the workspace command cannot reach any of this. The count above is a measurement of `197f59e4`, not an acceptance target: fixing the upstream blockers may surface more lints in crates that were never linted, and the acceptance is the command's exit status.

## 4. Invariants

1. **No lint is silenced.** No crate-level allow is added, `:allow` is not appended to the command, and `-D warnings`, `--all-targets`, and `--all-features` stay as they are. An item-scoped allow is permitted only for `too_many_arguments` and `large_enum_variant`, only with a one-line written reason, and only because this tree already carries exactly that remedy for those two lints (`crates/i2pr-tunnel/src/transit.rs:1041`, `crates/i2pr-transport-ssu2/src/block.rs:1361` and `:1760`, and the `too_many_arguments` sites in `i2pr-runtime`). Every other lint is fixed.
2. **Behavior changes in exactly one place.** Adding `O` to the forbidden set is the only production behavior change. No wire change, no configuration key, no dependency, no task, no timer, no new public method.
3. **The capacity derivation stays the only source of a bandwidth letter.** The classed builder still appends the letter `CapacityEligibility` issued. This plan closes the hole that let a caller contribute a second one.
4. **The floodfill composition is untouched.** `build_floodfill_with_capacity` composes `f` with a class and its test asserts `caps="fN"` (`crates/i2pr-daemon/src/floodfill.rs:3230`). It is a different builder, it is not routed through `validate_options`, and it must stay green.
5. **The routing pin stays sticky.** Only its documentation changes. The code is not made one-shot, and the three clearing conditions are not narrowed.
6. **No status token changes.** 590 and 591 stay `passed`, 587 and 592 stay `ready`, 588 stays `blocked-no-unsolicited-build`.
7. **Nothing is advertised.** `specs/support.toml` keeps zero advertised entries, `caps=f` stays refused, `router.version` stays `0.9.62`, and the committed trial file is unchanged.

## 5. Scope

### 5.1 In scope

- The 30 daemon lint locations and anything further the workspace command surfaces.
- The two upstream `doc_lazy_continuation` sites, as punctuation joins in doc comments.
- The `O` hole in `validate_options`, and tests for a smuggled capacity letter on both the plain and the classed builder.
- Two pin doc comments and one test that pins the sticky behavior.
- A closure record with the command, its exit status, and the disposition of every location.

### 5.2 Out of scope

- Refactoring `service_product/provision.rs`, `ssu2_supervision.rs`, or `peer_pool_task.rs` beyond what the lint needs.
- Plans 587 and 592. Neither window is run.
- Plan 593's records and evidence work.
- Any change to `specs/`, the trial file, or the evidence files.

### 5.3 Explicitly refused

- A crate-level `#![allow(clippy::…)]` to make the command green.
- Dropping `--all-features`, `--all-targets`, or `-D warnings`.
- Marking a test `#[ignore]` or deleting an assertion to clear a lint.
- Making the pin one-shot so the comment becomes true.
- Adding `O` to the classed builder's own check while leaving `validate_options` open, which would fix one caller and leave the plain builders accepting it.
- Touching the floodfill composition to make a shared helper tidy.

## 6. Required production changes

1. **`crates/i2pr-netdb/src/local.rs`:** `O` joins the forbidden set in `validate_options` (`:753-767`). One array element. The doc comment above it already says the authority forbids "bandwidth tiering, or unreviewed transport capability letters", which is the rule the element makes true.
2. **`crates/i2pr-client/src/routing.rs`:** the field doc at `:425-427` and the `pin_outbound_lease` doc at `:449` state that the pin is sticky, that it is set by a stream lease replacement, and that it is cleared when the pinned tunnel leaves the installed LeaseSet2, when the lease expires, or by `forget_remote`.
3. **The 30 daemon locations and the two doc sites.** Mechanical fixes wherever the lint has a single correct rewrite. Item-scoped allows only under §4 invariant 1.

No other production file changes.

## 7. Work packages

1. **WP1 — the upstream blockers.** Join the punctuation on `client_filter.rs:18` and `publication.rs:30`. Re-run the workspace command and record what it reaches next.
2. **WP2 — the daemon's mechanical lints.** The 22 `needless_borrow`, `collapsible_if`, `redundant_closure`, `redundant_guard`, `let…else`, `manual_contains`, `clone_on_copy`, `unit_binding`, and `field_reassign_with_default` sites. Each rewrite is the compiler's own suggestion; no surrounding code is reorganized.
3. **WP3 — the three structural lints.** `integration_snapshot.rs:31` gains `is_empty` next to `len`. The three `too_many_arguments` sites and the one `large_enum_variant` site take the item-scoped remedy under §4 invariant 1, or a params struct where the arguments are already cohesive. Record which was chosen and why.
4. **WP4 — the caps hole.** Add `O`; add `public_bandwidth_letter_builder_refuses_smuggled_capacity_letter` beside the existing `f` test, asserting `InvalidMapping { context: "caps" }` for `caps=O`; assert on a plain builder too, because `validate_options` is shared. Keep `public_bandwidth_letter_builder_carries_class_on_public_host` unchanged.
5. **WP5 — the pin comments and their test.** Correct both comments; add `a_pinned_lease_serves_every_send_until_it_leaves_the_lease_set`, which pins a lease, selects twice, and asserts the same tunnel id both times. Add or keep the expiry and LeaseSet-loss cases. The test pins behavior; it is not evidence of a behavior fix.
6. **WP6 — the floor and the closure.** Run the verification block in §11. Write `plans/closure/network-participation/594-status.md`.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** The command exits non-zero at a named location: that location is the finding, and the plan does not close until the command exits 0. A fix that changes a test's expectation is a defect in the fix, not a reason to update the test. If the workspace command surfaces a crate whose `--all-features` combination does not compile at all, that is a separate defect: record it, stop, and register a plan — do not drop the flag.

**Cancellation.** None. Nothing runs, so there is nothing to cancel.

**Restart.** None. There is no process.

**Contention.** The two upstream doc comments belong to `i2pr-service-tunnels` and `i2pr-transport-ssu2`. If a concurrent lane changes either file, rebase and re-verify; do not merge blind, because a dropped join is exactly the lint this plan exists to clear.

## 9. Compatibility and migration

No wire change and no configuration change. `validate_options` is a local-builder authority: it refuses a record **this router builds**, and it does not reject a peer's accepted RouterInfo, so no peer becomes unreachable. The only production caller of the classed builder passes options with no `caps` (`crates/i2pr-daemon/src/router_i2np.rs:3264`), so no shipped path changes behavior. An out-of-tree caller that passed `caps=O` now gets `InvalidMapping` instead of a record that advertised a class the governor did not issue; that is the intended direction. The evidence files and the trial file are untouched.

## 10. Required tests

- `cargo test --locked -p i2pr-netdb --lib public_bandwidth_letter` covers the class-carry test, the loopback refusal, the `f` refusal, and the new `O` refusal on both builders.
- `cargo test --locked -p i2pr-client --lib routing::tests::` covers the sticky pin, the expiry clear, and the LeaseSet-loss clear. The filter matches the module path, so it selects the new test and cannot pass on zero tests.
- `cargo test --locked -p i2pr-daemon --lib capacity_routerinfo_stays_inside_role_address_and_current_shaper_gates` still observes `caps="fN"`.
- `cargo test --locked -p i2pr-daemon --lib integration_snapshot`, `public_bandwidth_letter`, and `indexer_page` still pass: `integration_snapshot.rs` gains a method, the classed builder gains a refusal, and the 587 implementation is where three of the lints sit.

No test is added to the `#[ignore]` set and no assertion is removed.

## 11. Verification commands

```text
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked -p i2pr-netdb --lib public_bandwidth_letter -- --test-threads=1
cargo test --locked -p i2pr-client --lib routing::tests:: -- --test-threads=1
cargo test --locked -p i2pr-client --lib stream_tunnel_retry -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib capacity_routerinfo_stays_inside_role_address_and_current_shaper_gates -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib integration_snapshot -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib public_bandwidth_letter -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib indexer_page -- --test-threads=1
python3 scripts/check-comment-hygiene.py
python3 scripts/check-plan-registry-drift.py
python3 scripts/check-doc-paths.py
```

The first clippy line is the acceptance command. It is not run with `--no-deps`; every workspace member is linted.

## 12. Documentation

The two doc-comment joins are the documentation fix for the upstream lints. §12 records the item-scoped allows and their reasons so the next audit does not read them as silence. `docs/architecture/` is unchanged: no boundary, no dependency, and no runtime rule moves. No tooling inventory row is added, because no script is added.

## 13. Acceptance criteria

- `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` exits 0, with no crate-level allow and no flag change.
- `git diff` contains no `#![allow(clippy::` addition in any workspace crate.
- `caps=O` is refused by `validate_options`, asserted through both a plain and the classed builder; `caps="fN"` from the floodfill composition is unchanged; `caps=f` is still refused.
- `routing.rs` no longer describes the pin as one-shot or as setting only the next send; the sticky test fails against a one-shot implementation.
- `cargo fmt --all --check`, `check-comment-hygiene.py`, `check-plan-registry-drift.py`, and `check-doc-paths.py` exit 0.
- 590 and 591 stay `passed`, 587 and 592 stay `ready`, 588 stays blocked, and `specs/support.toml` still has zero advertised entries.

## 14. Stop conditions

- A lint can only be cleared by a crate-level allow, a flag change, or an ignored test.
- `--all-features` surfaces a crate that does not compile, which is a separate defect.
- The caps fix requires a change to the classed builder's signature or to the class derivation.
- The pin has to become one-shot to match its comment.
- The floodfill `fN` composition or the 590/591 evidence inputs change.
- A status token is changed without executed evidence.

## 15. Closure evidence required

`plans/closure/network-participation/594-status.md` records the exact clippy command and its exit status, the 30 measured locations with each one's disposition (fixed or item-scoped allow, and the reason), the two upstream sites, the caps tests and what they assert, the sticky-pin test and what it would catch, the commands in §11 with their results, and a statement that no lint was weakened. If the workspace command reaches further lints after the upstream fixes, the record lists them and their disposition too.

## 16. Handoff notes

The caps authority is `crates/i2pr-netdb/src/local.rs` — `validate_options` and `build_with_published_dual_transport_bandwidth_class`. The class owner is Plan 590; do not move the derivation. The pin owner is `crates/i2pr-client/src/routing.rs`; the 591 closure is the record of the sticky behavior, so the comments follow the code. The upstream doc sites belong to other subsystems and are fixed as punctuation only. Do not run 587 or 592 here, and do not reclassify a lint as an accepted baseline.
