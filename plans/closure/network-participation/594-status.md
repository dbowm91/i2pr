# Plan 594 closure — the line meets the handoff floor without widening a contract

**Status: closed — `passed-the-line-meets-the-handoff-floor-without-widening-a-contract`.** Infrastructure. No socket was opened and no router process was started. `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` exits 0 on this tree with no crate-level allow and no flag change. A locally built published record refuses `caps=O`, so the classed builder cannot compose `caps=ON`. The routing pin's documentation now states the sticky behavior the Plan 591 closure relies on, and a test fails against a one-shot implementation. Nothing is advertised.

- Plan: `plans/implementation/network-participation/594-the-line-meets-the-handoff-floor-without-widening-a-contract.md`
- Command: `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`
- Caps authority: `LocalRouterInfoBuilder::validate_options` (`crates/i2pr-netdb/src/local.rs`)
- Pin owner: `DestinationRouting` (`crates/i2pr-client/src/routing.rs`)
- Commit: the commit that adds this record. The commands below were run on that tree before the commit.

## Requirement-to-evidence matrix

| Requirement | Evidence |
| --- | --- |
| The workspace command exits 0 | exit 0 on this tree; §Verification |
| No lint is silenced at crate level | `git diff` adds zero `#![allow(clippy::` lines |
| No flag is weakened | the command is the plan's exact command: `--workspace --all-targets --all-features`, `:allow` absent |
| `caps=O` is refused | `public_bandwidth_letter_builder_refuses_smuggled_capacity_letter`, on the classed builder **and** on the plain builder |
| The floodfill composition is untouched | `capacity_routerinfo_stays_inside_role_address_and_current_shaper_gates` still observes `caps="fN"` |
| `caps=f` is still refused | `public_bandwidth_letter_builder_refuses_smuggled_floodfill_flag` |
| The pin is documented as sticky | the `pinned_outbound_leases` field doc and `pin_outbound_lease`'s doc |
| The sticky test fails against a one-shot pin | the negative run below reports `left: 100, right: 200` |
| The line stays unadvertised | `specs/support.toml` unchanged; `check-plan-registry-drift.py` reports 0 advertised |

The item-scoped allows are exactly four, and each carries a written reason:

| Location | Lint | Reason |
| --- | --- | --- |
| `crates/i2pr-daemon/src/peer_pool_task.rs:218` | `too_many_arguments` | the spawn seam takes each subsystem's built handle plus the three policy facts the pool reads once |
| `crates/i2pr-daemon/src/router_i2np.rs:3205` | `too_many_arguments` | each argument is a distinct runtime authority the install reads |
| `crates/i2pr-daemon/src/router_i2np.rs:3284` | `too_many_arguments` | the hand-off mixes borrowed listener state with owned material |
| `crates/i2pr-daemon/src/ssu2_supervision.rs:625` | `large_enum_variant` | boxing the router variant would add an outer allocation to the one owner built at startup |

## Disposition of the 30 measured daemon locations

`197f59e4` reported 30 distinct source locations: 28 in the lib and 30 in the lib test, because `destination_streaming.rs:1311` and `router_i2np.rs:5331` are test-only. Every one is fixed, except the four above.

| Location | Lint | Disposition |
| --- | --- | --- |
| `config.rs:3488` | manual `!RangeInclusive::contains` | fixed to `!(MIN..=MAX).contains(&timeout)` |
| `config.rs:3991` | redundant closure | fixed to the function path |
| `destination_streaming.rs:362` | `let…else` → `?` | fixed |
| `destination_streaming.rs:405` | collapsible `if` | fixed as a `let`-chain |
| `destination_streaming.rs:1311` | `clone` on `Copy` `Lease2` | fixed to `*primary_lease` |
| `exploratory_build.rs:2188` | collapsible `if` | fixed as a `let`-chain |
| `exploratory_build.rs:2237` | collapsible `if` | fixed as a `let`-chain |
| `exploratory_driver.rs:682` | redundant guard | fixed to a literal enum pattern |
| `integration_snapshot.rs:31` | public `len` without `is_empty` | fixed by adding `is_empty` |
| `netdb_participation.rs:1948` | `let…else` → `?` | fixed |
| `peer_pool_task.rs:218` | 8 arguments / 7 | item-scoped allow |
| `router_i2np.rs:1031` | let-binding has unit value | fixed by dropping the binding |
| `router_i2np.rs:3205` | 8 arguments / 7 | item-scoped allow |
| `router_i2np.rs:3284` | 8 arguments / 7 | item-scoped allow |
| `router_i2np.rs:5331` | field assignment outside `Default::default()` | fixed with struct-update syntax |
| `service_product/provision.rs:285` (two fields) | needless borrow | fixed |
| `service_product/provision.rs:292` (two fields) | needless borrow | fixed |
| `service_product/provision.rs:467` | needless borrow | fixed |
| `service_product/provision.rs:522` | needless borrow | fixed |
| `service_product/provision.rs:572` | needless borrow | fixed |
| `service_product/provision.rs:575` | needless borrow | fixed |
| `service_product/provision.rs:679` | needless borrow | fixed |
| `ssu2_admission.rs:196` | needless borrow | fixed |
| `ssu2_bind.rs:196` | needless borrow | fixed |
| `ssu2_supervision.rs:625` | large enum variant | item-scoped allow |
| `trial_destination.rs:400` | collapsible `if` | fixed as a `let`-chain |
| `trial_destination.rs:690` | collapsible `if` | fixed as a `let`-chain |
| `trial_destination.rs:1339` | collapsible `if` | fixed as a `let`-chain |

The plan's row for `:679` sits among the `fresh_message_id` borrows, but that line is `reselect_inbound_with_session_terminal(&candidates, self.ssu2_handle)`. The count and the line number were right; the neighbouring rows suggested a different expression. The borrow fixed is the one clippy named.

## The upstream blockers and what they hid

Two `doc_lazy_continuation` lints stopped the workspace command before it reached any other crate: `crates/i2pr-service-tunnels/src/irc/client_filter.rs:18` (a lone `//!.`) and `crates/i2pr-transport-ssu2/src/publication.rs:30` (a lone `//!;`). Both are punctuation joins in doc comments and change no behavior.

With those joined, the workspace command reached 14 further locations that no prior run had compiled to completion. Each is fixed, none is silenced:

| Location | Lint | Disposition |
| --- | --- | --- |
| `i2pr-runtime/src/ssu2_runtime.rs:12181` | field reassign with `Default` | fixed with struct-update syntax |
| `i2pr-runtime/src/ssu2_runtime.rs:12287` | the same | fixed |
| `i2pr-runtime/src/ssu2_runtime.rs:12397` | the same | fixed |
| `i2pr-runtime/src/ssu2_runtime.rs:12468` | the same | fixed |
| `i2pr-runtime/src/ssu2_runtime.rs:12531` | the same | fixed |
| `i2pr-daemon/tests/ntcp2_published_host_boundary.rs:51` | `as_ref` does nothing | fixed |
| `i2pr-daemon/tests/peer_test_address_under_test.rs:88` | field reassign with `Default` | fixed |
| `i2pr-daemon/tests/service_tunnel_irc_client_product.rs:48` | unused import | removed |
| `i2pr-daemon/tests/service_tunnel_socks5_product.rs:50` | unused import | removed |
| `i2pr-daemon/tests/service_tunnel_http_product.rs:39` | unused import | removed |
| `i2pr-daemon/tests/router_info_publication_off_loop_boundary.rs:215` | useless conversion | fixed |
| `i2pr-daemon/tests/ssu2_reachability_contradiction_boundary.rs:41` | dead constant | removed |
| `i2pr-daemon/tests/ntcp2_composed_publication_withhold.rs:177` | collapsible `if` | fixed as a `let`-chain |
| `i2pr-daemon/tests/ntcp2_composed_publication_withhold.rs:178` | collapsible `if` | fixed by the same rewrite |

Two of those removals are not mechanical renames of a lint: an unused import and an unused constant are dead code, and deleting them changes no behavior. They are test-only items in targets the workspace command had never finished compiling.

## The caps hole

`validate_options` refused `f, B, K, L, M, N, P, R, S, U, X` (`crates/i2pr-netdb/src/local.rs:753-767`). `O` is a bandwidth tier letter and was missing. The classed builder validates the caller's options first and then appends `class.as_capability()`, so `caps=O` became `caps=ON` — two bandwidth letters on one record, one of them a tier the router's own governor never issued.

`O` now joins the set. The test asserts `InvalidMapping { context: "caps" }` on the classed builder and on the plain builder, because `validate_options` is shared. The classed builder still appends the one letter `CapacityEligibility` issued, and the floodfill composition `build_floodfill_with_capacity` does not go through `validate_options`, so `caps="fN"` is unchanged.

`validate_options` is a **local-builder** authority: it refuses a record this router builds. It does not reject a peer's RouterInfo, so no peer becomes unreachable. The only production caller of the classed builder passes options without `caps` (`crates/i2pr-daemon/src/router_i2np.rs:3264`), so no shipped path changes behavior. An out-of-tree caller that passed `caps=O` now gets `InvalidMapping`; that is the intended direction.

## The pin

`pinned_outbound_leases` served every send until the pin expired, its tunnel left the installed LeaseSet2, or `forget_remote` cleared it:

- `select_lease` returns a live pin without removing it (`routing.rs:659-667`);
- `register_resolved_remote` removes the pin when the pinned tunnel is not in the new record (`routing.rs:611-631`);
- `forget_remote` removes it (`routing.rs:694-697`).

The field doc called the pins "one-shot" and said a replacement "sets the next composed send"; `pin_outbound_lease` repeated "the next outbound compose". Both now state the sticky behavior and the three clearing conditions. The code did not change.

`a_pinned_lease_serves_every_send_until_it_leaves_the_lease_set` builds a validated LeaseSet2 with tunnel 100 usable and tunnel 200 inside the safety margin, so an unpinned selection can only return 100. It pins 200 and selects twice, then advances the clock to the pin's own expiry, installs a record without the pinned tunnel, and drops the remote. The negative run below made `select_lease` remove the pin on first use: the test failed at the second selection with `left: 100, right: 200`. The test pins behavior; it is not evidence of a behavior fix.

## Verification

Local, this working tree, 2026-12-12. Not CI. No router process was started and no socket was opened. The workspace test suite in `AGENTS.md` was not run for this plan; the plan's own §11 block is the acceptance surface, and the focused tests below are its members.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` | exit 0 |
| `cargo test --locked -p i2pr-netdb --lib public_bandwidth_letter -- --test-threads=1` | exit 0, 5 passed |
| `cargo test --locked -p i2pr-client --lib routing::tests:: -- --test-threads=1` | exit 0, 4 passed |
| `cargo test --locked -p i2pr-client --lib stream_tunnel_retry -- --test-threads=1` | exit 0, 4 passed |
| `cargo test --locked -p i2pr-daemon --lib capacity_routerinfo_stays_inside_role_address_and_current_shaper_gates -- --test-threads=1` | exit 0, 1 passed |
| `cargo test --locked -p i2pr-daemon --lib integration_snapshot -- --test-threads=1` | exit 0, 3 passed |
| `cargo test --locked -p i2pr-daemon --lib public_bandwidth_letter -- --test-threads=1` | exit 0, 2 passed |
| `cargo test --locked -p i2pr-daemon --lib indexer_page -- --test-threads=1` | exit 0, 6 passed |
| `python3 scripts/check-comment-hygiene.py` | exit 0, clean |
| `python3 scripts/check-doc-paths.py` | exit 0 |
| `python3 scripts/check-tooling-inventory.py` | exit 0 |
| `python3 scripts/check-global-plan-number-uniqueness.py` | exit 0 |
| `python3 scripts/check-plan-registry-drift.py` | exit 0, 425 plan rows; 0 advertised |

The negative probe for the pin is a separate run of the same test with the pin removed on first use; it reported `assertion left == right failed: left: 100, right: 200` at the second pinned selection, and the change was reverted before the run above.

## Compatibility

No wire change and no configuration change. `validate_options` refuses a record this router builds and does not reject a peer's. The classed builder's signature and the class derivation are unchanged. The pin's behavior is unchanged; only its documentation and one test changed. The item-scoped allows change no behavior. `specs/support.toml`, the committed trial file, and the evidence files are untouched.

## Unblock audit

Nothing here changes a status token. Plans 590 and 591 stay `passed`. Plans 587 and 592 stay `ready`. Plan 588 stays `blocked-no-unsolicited-build`. Plan 593 is independent and corrects records rather than the tree. Plan 435 stays blocked and Plan 577 stays blocked at `peer-test-not-confirmed`. Nothing is advertised.

## What this plan does not claim

No peer was contacted and no record was published. The caps refusal is a local-builder authority, not a network-wide guarantee. The pin's sticky behavior is proven in process, not on a live stream. The item-scoped allows are silence for exactly two lints at exactly four sites, and nothing else.

## Findings

None at critical or high. Low: the plan's 30-location table names the line and the lint correctly for every row, but its `:679` row sits among the `fresh_message_id` borrows while the expression at that line is the inbound terminal reselection. Two: the plan expected the upstream joins to surface further lints; they surfaced 14, all in test targets, and five of them in `i2pr-runtime`'s own tests. Three: `peer_pool_task.rs:218` and the two `router_i2np.rs` seams remain at 8 arguments by item-scoped allow, which is the remedy the tree already uses and which this plan's invariant 1 permits.
