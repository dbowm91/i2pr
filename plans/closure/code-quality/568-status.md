# Plan 568 — library idiom and panic hygiene

**Closure record.** The plan of record is
`plans/implementation/code-quality/568-library-idiom-and-panic-hygiene.md`.
This record is the authority on what the plan closed, what it did not, and on what the
evidence is.

## Status

Plan 568 is **closed**. The category-B production panics in the scoped library crates are
zero. Commit `3337d963` classified 97 production `.expect(` calls as A 79 / B 18 / C 4903.
`f1091831` converts those 18. The census is now A 79 / B 0 / C 4975, production 79.

## What the plan closed

- **WP1 — the census.** `plans/implementation/code-quality/568-panic-census.md` and
  `plans/implementation/code-quality/568-panic-census.py`. The script is not a CI count
  guard. Re-run it and revise the census when a call is added or removed.
- **WP7 — category B.** The 18 expects are gone from the production set.
  - `i2pr-client` `testing` stays a public module. `crates/i2pr-client/tests/plan166_trajectory.rs`
    and `crates/i2pr-daemon/tests/sam_stream.rs` link the library without `cfg(test)`, so
    gating the module would remove the fixture those tests call. `fixture_path`,
    `established_material`, `established_inbound`, and `established_outbound` return
    `FixtureError`. The receive-id `expect` stays: its low byte is the hop index, 1 or 2.
    A seed of `0xFF00_0000` returns `ZeroCreatorTunnelId`.
  - Publication request ids and reply tokens wrap to 1 after the type maximum. Zero stays
    reserved. A value still bound to a live attempt returns `RequestIdReuse` or
    `ReplyTokenReuse`.
  - A bundled-reply clove `push` that hits the 64-block cap returns
    `BundleError::PayloadSequence`. The empty-sequence DateTime `push` stays.
  - `DestinationConfig::from_service_shaping` returns the `DestinationConfigError` from
    `try_new`. The daemon projection `destination_config_for` and
    `destination_config_for_shaping` return that same error.
  - A streaming data packet whose stream id has no connection row returns
    `UnknownConnection`.
  - A zero receive id or a zero hash-prefix next id in `fixture_request_plaintext` returns
    `MultiRecordError::ShortRecord(ShortBuildError::ZeroTunnelId)`.
  - `ActiveLookup::new_with_reply_path` and `seed_active_with_reply_path_for_test` return
    `ReplyPathError::ZeroTunnelId`.
  - A missing Proposal tunnel field type returns
    `TunnelRequestError::BadOption(ContractError::UnknownLiteral)`.
- **WP8 for `i2pr-api`.** That crate already denies `clippy::expect_used` and
  `clippy::unwrap_used` outside tests. Its production count is zero. This pass does not
  add the deny to any other crate.

The earlier partial idiom work (typed decompression and transit-bandwidth errors, garlic
payload ownership, `PlaintextKind`, `Socks4aReplyCode`, `parse_ssu2_fields`, `FromStr` for
`ProfileTier`, `ProfileState`, and `SamVersion`) stays as recorded in the plan's Progress
section. This closure does not reopen it and does not claim the sweeps around it are done.

## Implementation commits

| Commit | What it is |
| --- | --- |
| `3337d963` | The classified census this conversion starts from: A 79 / B 18 / C 4903, production 97 |
| `f1091831` | The 18 category-B conversions, the regression tests, and the workspace call sites |

The census revision, this record, the registry row, and the roadmap state are the docs
commit that follows `f1091831`.

## Requirement-to-evidence matrix

| # | Requirement | Evidence |
| --- | --- | --- |
| 1 | No `String`-payload error in the scoped crates wraps a source error that callers cannot match | Partial, and recorded as such before this pass. The two named variants and several later typed errors landed. The wider `to_string()` / `format!("{error:?}")` sweep did not. |
| 2 | The nine sampled defects are fixed or carry a recorded reason they are not | Partial. The plan Progress section names what landed and what did not (`process_obep_records` was done; the larger clone audit, `bool_label`, and the stringified-error sweep were not). |
| 3 | Category-B panics in the scoped crates are zero | `568-panic-census.md` after `f1091831`: production 79, all `.expect(`, and each one is a former category-A site. B is 0. |
| 3b | Category A is stated at the site | The one-line invariant for each of the 79 is in the census. This pass copied that sentence onto the receive-id `expect` in `testing.rs`, which the conversion edited. It did not add a new sentence at every other site. Recorded under Limitations. |
| 4 | New `FromStr` / `Display` impls round-trip, and wire text is unchanged | Partial, from the earlier Progress commits. This pass adds `FixtureError`, `BundleError::PayloadSequence`, and `PublicationError::RequestIdReuse`. Existing variant `Display` strings are unchanged. No wire byte changes. |
| 5 | Crates that adopt the deny lint compile clean with ≤5 documented allows | `i2pr-api` already adopts the deny and has zero production calls. `cargo clippy --locked -p i2pr-api --no-deps -- -D warnings` exits 0. No other crate adopts the deny in this pass. |

## The before and after

| | `3337d963` | after `f1091831` |
| --- | ---: | ---: |
| A | 79 | 79 |
| B | 18 | 0 |
| C (`#[cfg(test)]`) | 3171 | 3236 |
| C (`tests/`) | 1732 | 1739 |
| C total | 4903 | 4975 |
| Production | 97 | 79 |

Per crate after the conversion, A / B / C / production:

| Crate | A | B | C | Production |
| --- | ---: | ---: | ---: | ---: |
| i2pr-netdb | 31 | 0 | 1001 | 31 |
| i2pr-client | 15 | 0 | 1534 | 15 |
| i2pr-tunnel | 23 | 0 | 1030 | 23 |
| i2pr-api | 0 | 0 | 476 | 0 |
| i2pr-i2pcontrol | 3 | 0 | 84 | 3 |
| i2pr-service-tunnels | 2 | 0 | 332 | 2 |
| i2pr-proto | 5 | 0 | 518 | 5 |

C grew by 72 because the converted helpers' test callers now `expect`, and the new
regression tests add `expect`, `expect_err`, `unwrap`, and `unwrap_err`. Those calls are
category C.

## Verification

Local, this worktree. Not a CI receipt.

```text
python3 plans/implementation/code-quality/568-panic-census.py --summary-only
  production 79, test_only 4975, total 5054
cargo test --locked -p i2pr-netdb --lib -- --test-threads=1
  319 passed; 0 failed; 0 ignored
cargo test --locked -p i2pr-client --lib -- --test-threads=1
  153 passed; 0 failed; 0 ignored
cargo test --locked -p i2pr-tunnel --lib -- --test-threads=1
  401 passed; 0 failed; 0 ignored
cargo test --locked -p i2pr-i2pcontrol --lib -- --test-threads=1
  22 passed; 0 failed; 0 ignored
cargo clippy --locked -p i2pr-api --no-deps -- -D warnings
  exit 0
cargo test --locked -p i2pr-daemon --lib plan292_shaping_options_have_real_effect -- --test-threads=1
  1 passed
cargo test --locked -p i2pr-daemon --lib cancel_free_lease_set2_lookup_state -- --test-threads=1
  1 passed
cargo test --locked -p i2pr-client --test plan166_trajectory --no-run
  compiled
cargo test --locked -p i2pr-daemon --test sam_stream --no-run
  compiled
cargo test --locked -p i2pr-daemon --test netdb_integration --no-run
  compiled
python3 scripts/check-plan-registry-drift.py
  exit 0 (390 plan rows; support surfaces 144: 0 advertised, 135 not advertised, 9 unmarked)
cargo fmt --all
  applied before the test runs
```

The full workspace floor was not re-run. Plan 567's in-progress daemon split was left
untouched and is not part of `f1091831`.

## Migration and compatibility

Workspace-internal signatures now return `Result`:

- `DestinationConfig::from_service_shaping`
- `ServiceTunnelManager::destination_config_for` and `destination_config_for_shaping`
- `fixture_path`, `established_material`, `established_inbound`, `established_outbound`
- `ActiveLookup::new_with_reply_path` and `seed_active_with_reply_path_for_test`

`PublicationError` gains `RequestIdReuse`. `BundleError` gains `PayloadSequence`.
`FixtureError` is new. Call sites in this workspace were updated. No SAM, I2CP, I2PControl,
or tunnel wire byte changes. No config default moves. Nothing is advertised.

## Security and contention

No secret type, log line, or capability claim changes. A publication counter that wraps
mints 1, which is the first live id, and refuses that id while an earlier attempt still
holds it. The coordinator advances the counter only after that check. The wrap does not
allocate, does not take a new lock, and does not change the reply-token wire rule that 0
means no reply.

## Documentation

`568-panic-census.md` is the after-conversion census. The plan Progress section points
here. `plans/registry.md` and `plans/subsystems/code-quality-roadmap.md` §4, §7, and §12
mark 568 closed. No skill, `AGENTS.md`, or `README.md` copy of this state was added.
Predecessor closure records are unchanged, including the sentences in
`plans/closure/code-quality/569-status.md` that say 568 was still open.

## Limitations

- The WP2 stringified-error sweep is not done.
- `i2pr-transport`, `i2pr-transport-ntcp2`, and `i2pr-transport-ssu2` are still outside
  the census.
- Category A remains 79 production expects. The deny lint was not added to netdb (31),
  client (15), tunnel (23), proto (5), i2pcontrol (3), or service-tunnels (2). The three
  crates at or under five allows were left without a new allow list.
- The one-line category-A invariant lives in the census. It is not newly written beside
  every remaining `expect`.
- The sampled clone audit and `bool_label` stay as the plan Progress section left them.
- `plan166_trajectory`, `sam_stream`, and `netdb_integration` were compiled and not
  executed in this pass.
- No successor plan is registered for the remainder above.

## Findings by severity

### None — nothing blocks the category-B conversion

### Low — recorded, not fixed

- Category A is stated in the census rather than beside every remaining `expect`.
- The integration tests that call the new `Result` helpers were compiled with `--no-run`
  and not executed.
- `testing.rs` could not be moved to `#[cfg(test)]` without breaking the two integration
  tests that link the library without that cfg. The helpers return `Result` instead.

## Roadmap disposition

568 is **closed**. The unblock audit found no plan that names 568 as a hard dependency.
Closing it unblocks nothing. 567 stays open. The code-quality program is not complete:
its completion definition still requires 567.

## Handoff notes

- Do not gate `pub mod testing` on `cfg(test)` unless `plan166_trajectory` and `sam_stream`
  move to a test-only crate. They link the production library.
- A publication wrap to 1 is the NetDB choice. Do not mint 0. Reply token 0 means no
  reply, and request id 0 is the unknown-request sentinel.
- Do not rewrite 562, 564, 566, or 569 to say 568 is closed. This record and the registry
  row are the correction.
