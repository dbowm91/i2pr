# 568 — Library idiom and panic hygiene

Status: closed (`plans/closure/code-quality/568-status.md`)

## Objective

Fix the sampled idiom defects in the library crates and classify every production panic so
that fallible paths return typed errors and invariant panics are explicit.

## Why ready

Each defect has a file and line; the crates have focused test suites; no wire or interface
change is required. No dependency on other plans.

## Current implementation evidence

Sampled defects:

| Site | Defect |
| --- | --- |
| `i2pr-netdb/src/store_message.rs:30` | `UnsolicitedStoreError::Decompression(String)` built with `format!("{error:?}")` at `:90,92`; callers can only `matches!(_)` |
| `i2pr-tunnel/src/transit.rs:263` | `TransitBandwidthParseError::BuildOptions(String)` from `error.to_string()` at `:176,206`; a typed `Mapping(#[from] CodecError)` sibling exists |
| `i2pr-tunnel/src/transit.rs:1469` | `process_obep_records` clones the record and its payload per arm and assigns a dead `last_action` discarded with `let _ =` |
| `i2pr-client/src/session.rs:877` | `decode_decrypted_payload` returns `Ok(clove.clone())`; encoders clone the clove at `:892,910` |
| `i2pr-netdb/src/floodfill_role.rs:200` | three validators repeat a ~40-line host/port/mtu/version/key prologue; only the final `caps` match differs |
| `i2pr-tunnel/src/short_record.rs:821` | `plaintext_size(is_reply: bool)` and `classify_plaintext_kind() -> Result<bool, _>` where an enum belongs |
| `i2pr-service-tunnels/src/socks5/socks4a.rs:74` | `build_socks4a_reply(granted: bool)` while the crate already owns a typed outcome |
| `i2pr-netdb/src/profile_store.rs:496` | hand-rolled `parse_record` plus bespoke `parse_tier/parse_state/parse_bool/bool_label` |
| `i2pr-api/src/sam/version.rs:41` | `SamVersion::render()` duplicates `Display` at `:46`; parsing is a free function with no `FromStr` |

Production panic surface outside `#[cfg(test)]`: 469 `.expect(` and 24 `.unwrap()`.
By crate: daemon 173, transport 64, transport-ssu2 55, netdb 35, runtime 29, client 27,
tunnel 25, testkit 11, transport-ntcp2 11, app-fixture 8, proto 5, i2pcontrol 4, others ≤2.

## Invariants that must not regress

- No wire change; codecs keep exact-consumption behaviour and typed errors.
- Public API changes are additive or semver-safe within the workspace; no capability claim moves.
- An `expect` may only remain where a local invariant makes failure impossible, and the invariant
  is stated next to it in one line.
- No `anyhow` in library crates; no swallowed codec result.

## Scope

In: `i2pr-netdb`, `i2pr-client`, `i2pr-tunnel`, `i2pr-api`, `i2pr-i2pcontrol`,
`i2pr-service-tunnels`, `i2pr-proto`, and the panic census in `i2pr-transport*`.

Out: daemon and runtime (567 and existing owners), test code, and any behaviour change to a
protocol state machine.

## Required production changes

Typed errors, enums, `FromStr`/`Display` impls, by-value flow, and panic reclassification.

## Work packages

1. **Panic census.** Classify every production `expect`/`unwrap` in the scoped crates:
   (A) impossible by a local length/invariant check, (B) reachable from external bytes/config,
   (C) test-only. Produce counts per crate and file. Category B is the work; category A gets a
   one-line invariant statement; category C is excluded.
2. **Type the stringified errors.** Fix the two named variants and sweep the scoped crates for
   `to_string()`/`format!("{:?}")` inside error constructors; convert to `#[from]` or a typed
   variant. Add one `matches!` test per converted variant.
3. **Remove avoidable clones and dead state.** `process_obep_records` destructures by value and
   drops `last_action`; the garlic-clove encoders take ownership; audit the scoped crates for
   clones of buffers larger than 64 bytes where a borrow fits.
4. **Replace boolean parameters and returns.** `PlaintextKind`, the SOCKS4a reply code, and any
   further `bool` parameter found in the scoped crates.
5. **One validation prologue.** Extract `parse_ssu2_fields` in `floodfill_role.rs`; the three
   validators keep only their `caps` decision.
6. **Use the standard traits.** `FromStr` for `SamVersion`, `ProfileTier`, `ProfileState`;
   `Display` replaces `render()` and `bool_label`; keep the wire text byte-identical.
7. **Convert category-B panics** in `i2pr-netdb`, `i2pr-client`, `i2pr-tunnel`, `i2pr-api`,
   `i2pr-i2pcontrol`, `i2pr-service-tunnels`, `i2pr-proto` to `?` with typed errors.
8. **Enforce where the count reaches zero.** Add `#![deny(clippy::expect_used, clippy::unwrap_used)]`
   to a crate's `lib.rs` only when its category-A remainder is zero or carries ≤5 documented
   `#[allow]`s; otherwise record the remaining count and why.

## Progress (2026-12-08)

Recorded by Plan 569 from the audit of the committed work (`af45d892`, 14 files); this
section does not move the plan's status.

- **WP2 is partial.** `UnsolicitedStoreError::Decompression` now carries
  `DecompressionError` through `#[from]`, with a new `DecompressedTooLarge { size, ceiling }`
  variant; `rejects_empty_compressed_payload_with_typed_source` covers it.
  `TransitBandwidthParseError::BuildOptions` now carries `#[from] ShortBuildError`; the wider
  `to_string()`/`format!("{error:?}")` sweep is not done.
- **WP3 is partial.** `EciesPayload::into_blocks` (`crates/i2pr-proto/src/ecies_payload.rs`)
  lets `decode_decrypted_payload` consume the payload without cloning;
  `encode_garlic_clove_payload` and `encode_new_session_payload` take `GarlicCloveBlock` by
  value. `process_obep_records` and the larger clone audit are not done.
- **WP4 and WP6 are partial.** `ProfileTier` and `ProfileState` gained
  `UnknownProfileLabel`, `Display` and `FromStr`; `profile_store.rs` parses through them.
  `SamVersion` gained `core::str::FromStr` and lost `render()`; `from_str_matches_display`
  covers the round-trip. `bool_label`/`parse_bool` stay because the wire text is `0`/`1`,
  not `true`/`false`.
- **WP4 progress.** `PlaintextKind` replaces bool returns/params on `plaintext_size` and
  `classify_plaintext_kind`; `Socks4aReplyCode` replaces `build_socks4a_reply(granted: bool)`.
- **WP5 is partial.** `floodfill_role.rs` has `parse_ssu2_fields`,
  `has_ssu2_option_vocabulary` and `parse_ssu2_introducer_fields`; the validators call them
  instead of repeating the prologue.
- **WP3 progress.** `process_obep_records` drops the dead `last_action` accumulator and moves
  fragments/deliveries by value where the reassembler allows.
- **WP2 progress.** Additional typed errors in `i2pr-tunnel` (`TransitDataFatalError`),
  `i2pr-proto` (deflate I/O), and `i2pr-client` (pool register / inbound dispatch codec)
  (`8efc10c4`). `ShortRegistrarError::Construction` carries `ShortBuildConstructionError`
  instead of a stringified payload.
- **WP1 complete.** Classified census: `plans/implementation/code-quality/568-panic-census.md`
  (extractor `568-panic-census.py`). Scoped production calls: 97, all `.expect(`.
  Counts: A 79, B 18, C 4903 (3171 under `#[cfg(test)]`, 1732 under `tests/`).
  Per crate A/B/C: netdb 31/3/993, client 15/12/1472, tunnel 23/2/1028, api 0/0/476,
  i2pcontrol 3/1/84, service-tunnels 2/0/332, proto 5/0/518.
  `i2pr-transport*` is still outside this census. Category B was not converted in this pass.
- **WP8 partial.** `i2pr-api` adopts `#![cfg_attr(not(test), deny(clippy::expect_used, clippy::unwrap_used))]`;
  other crates keep documented Category A counts rather than a noisy allow list.
- **Remaining at the time of that note:** WP2 stringified-error sweep, WP7 (the 18 category-B sites), WP8 for the
  crates that still have an A remainder, and the `i2pr-transport*` census.

## Closure (2026-12-08)

`f1091831` converts the 18 category-B expects. The census is now A 79 / B 0 / C 4975,
production 79. The authority for what closed and what remains is
`plans/closure/code-quality/568-status.md`. The stringified-error sweep, the
`i2pr-transport*` census, and deny lints above the five-allow threshold stay recorded
there.

## Failure, cancellation, restart, contention

Each crate is independent. A typed-error conversion that changes a `Display` string used by a
test or evidence lane is a regression; keep the text and change only the variant payload.

## Compatibility and migration

Error enums gain typed payloads; call sites that only matched `_` keep compiling. New
`FromStr` impls are additive. `render()` removal is workspace-internal; search all call sites
before deleting it.

## Required tests

- Per-crate unit tests plus the existing integration suites that exercise the touched paths.
- New tests: one per typed error variant; `FromStr`/`Display` round-trips; the `PlaintextKind`
  and SOCKS4a outcome arms; a mutation that proves a converted panic now returns an error.
- `cargo clippy` with the new denies in the crates that adopt them.

## Exact verification commands

```text
cargo test --locked -p i2pr-netdb --all-targets
cargo test --locked -p i2pr-client --all-targets
cargo test --locked -p i2pr-tunnel --all-targets
cargo test --locked -p i2pr-api --all-targets
cargo test --locked -p i2pr-i2pcontrol --all-targets
cargo test --locked -p i2pr-service-tunnels --all-targets
cargo test --locked -p i2pr-proto --all-targets
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked -p i2pr-daemon --test netdb_integration -- --test-threads=1
```

Plus the routine floor.

## Documentation updates

Crate rustdoc where a public signature changes; `CONTRIBUTING.md` panic rule (one line);
this plan's closure record with the census and the converted counts.

## Acceptance criteria

1. No `String`-payload error in the scoped crates wraps a source error that callers cannot match.
2. The nine sampled defects are fixed or carry a recorded reason they are not.
3. Category-B panics in the scoped crates are zero; category A is stated at the site.
4. New `FromStr`/`Display` impls round-trip, and wire text is unchanged.
5. Crates that adopt the deny lint compile clean with ≤5 documented allows each.

## Stop conditions

Stop a conversion if the only way to keep the wire or log text is to stringify again; record it
as category A with the invariant instead of forcing a typed error that loses information.

## Closure evidence required

The panic census before and after; the typed-error diff; the conversion tests; the clone audit;
the crate test runs; the commit range.

## Handoff notes

Fix errors before panics: a converted error often removes the `expect` above it. Keep the
panic census reproducible with the script used in WP1, and do not add a count guard that fails
on unrelated churn.
