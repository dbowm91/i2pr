# Plan 552 closure — the reachability snapshot names the class that lapsed

**Status: closed.** The snapshot carries the corroboration class set, the
publication refusal and the withdrawal line name what was present and what was
missing, and the reachability model is unchanged.

- Plan: `plans/implementation/ssu2/552-the-reachability-snapshot-must-name-the-class-that-lapsed.md`
- Commit: implementation, lane and records land together in the closure commit.
- Depends on: Plan 550 (closed). Does not reopen Plan 549.

## What the plan closed

Plan 550 measured nineteen floodfill withdrawals in ninety-five minutes and
could not name the class behind them. The tracker already computed a five-slot
class vector and threw it away: `ReachabilitySnapshot` carried
`corroboration: usize` and the withdrawal printed a categorical reason pair.
Two causes with opposite remedies — a peer test that stopped arriving versus a
validated path that expired — were indistinguishable.

`ReachabilitySnapshot` now carries `supporting_classes: ReachabilityClassMask`,
a five-bit set whose `count()` **is** `corroboration`. One
`supporting_class_mask` pass computes both, so the fields cannot disagree and
there is no second producer. The publication refusal
(`transition="publication_material_refused"`), the reachability transition
report and the daemon's floodfill-withdrawal line print
`supporting_class_set` and `missing_classes` beside the existing count.
`missing_classes` names absence, not a defect: class 0 counts only under the
explicit-bind opt-in, class 1 needs a peer to report our address, and class 4
never supports a claim.

The transition report's dedupe key changed from `(state, count)` to
`(state, class set)`. A class that lapses while another arrives changes the
cause without changing the count; the old key reported nothing in exactly that
case.

## Requirement-to-evidence matrix

| §4 invariant / §13 criterion | Where it is enforced |
| --- | --- |
| the model does not change: five kinds, classes 0..=4, floors 2/1, same TTL | guard `model_vocabulary_and_floors_are_pinned` (exhaustive signal match, no wildcard arm; floors and 30-minute TTL asserted) |
| one observation records exactly one class; no second recorder | guard maps each of the five signals to exactly one class; no recorder was edited |
| the daemon records no reachability signal of its own | the withdrawal line reads `reachability_evidence()`; `crates/i2pr-daemon/src/lib.rs` names no signal, recorder, policy or state |
| no configuration key, task or timer | no config field added; `reachability_evidence` already existed and is a lock-and-copy |
| counts and stable class labels only | `Display` emits `local-configured-bind`, `authenticated-peer-observed-address`, `validated-path`, `peer-test-result`, `relay-firewalled-signal`; the lane asserts the captured line carries no endpoint |
| a missing slot is a gap, never a fabricated zero | no signals ⇒ `EMPTY`; `missing()` is the complement of the present set |
| a withdrawal reports present and missing classes | lane `publication_refusal_names_the_lapsed_class` (live loopback service, mask `local-configured-bind,peer-test-result`, missing contains `validated-path`) |
| the count and the set cannot disagree | `snapshot_mask_is_the_count_and_names_the_set`; the lane asserts `supporting_classes=2` against the two-element set |
| an equal count with a different set is distinguishable | `equal_counts_with_different_sets_are_distinguishable` |
| Plan 521's and 550's guards stay byte-identical | `peer_test_role_boundary` 32/32, `ssu2_three_party_peer_test` 4/4, `ssu2_reachability_contradiction_boundary` 23/23, `ssu2_peer_test_verdict_boundary` 23/23 — none edited |

## Exact verification commands and outcomes

All `--locked`, `--test-threads=1`, shared `CARGO_TARGET_DIR`:

| Command | Result |
| --- | --- |
| `cargo test -p i2pr-transport --lib reachability` | 20 passed, 0 failed (36 filtered) |
| `cargo test -p i2pr-daemon --test reachability_class_lapse` | 1 passed |
| `cargo test -p i2pr-runtime --test ssu2_peer_relay` | 7 passed |
| `cargo test -p i2pr-daemon --test ssu2_three_party_peer_test` | 4 passed |
| `cargo test -p i2pr-daemon --test peer_test_role_boundary` | 32 passed |
| `cargo test -p i2pr-daemon --test ssu2_reachability_contradiction_boundary` | 23 passed |
| `cargo test -p i2pr-daemon --test ssu2_peer_test_verdict_boundary` | 23 passed |
| `cargo check --locked -p i2pr-transport -p i2pr-runtime -p i2pr-daemon --all-targets` | clean |

## Constructors enumerated (WP1)

Every literal of the public struct was updated in the same change, so a missed
one is a compile error rather than a silent default:

- `crates/i2pr-transport/src/reachability.rs` — the one producer, `snapshot()`.
- `crates/i2pr-runtime/src/ssu2_runtime.rs` — the poisoned-state fallback, the
  introducer-only firewalled form, and the direct form (which now carries the
  mask from the same snapshot it already read).
- `crates/i2pr-transport/src/network_status.rs`,
  `crates/i2pr-transport-ssu2/src/publication.rs` (two helpers),
  `crates/i2pr-transport-ssu2/tests/peer_relay.rs`,
  `crates/i2pr-runtime/tests/ssu2_peer_relay.rs` — test fixtures.

## What changed on the wire, on disk, in configuration

Nothing. No codec, block, option, message, address form, configuration key or
default changed. `router.version` stays `0.9.62`; the inventory's advertised
count stays zero; `Cargo.toml` and `Cargo.lock` are unchanged.

## What is not claimed

This plan does **not** fix the role flap. It makes the next diagnosis possible
from a single line, which is what Plan 549's durable-role work needs. No
public-network claim, no stock-peer qualification, no advertisement.
