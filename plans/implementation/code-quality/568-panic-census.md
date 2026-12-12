# Plan 568 — classified panic census

Date: 2026-12-08. The extractor reads the working tree.

Before this conversion, commit `3337d963` classified 97 production calls as A 79 / B 18 / C 4903. This file records the tree after `f1091831`: A 79 / B 0 / C 4975 / production 79. The conversion returns typed errors, or wraps a publication counter to 1, and does not change a `Display` string a test or evidence lane matches.

## Method

Extractor: `plans/implementation/code-quality/568-panic-census.py`.

```text
python3 plans/implementation/code-quality/568-panic-census.py --self-test
python3 plans/implementation/code-quality/568-panic-census.py --summary-only
python3 plans/implementation/code-quality/568-panic-census.py --production-only
```

The script is not a count guard. A later edit that adds or removes a call does not fail CI; re-run the script and revise this file.

What it counts: `.expect(`, `.expect_err(`, `.unwrap(`, `.unwrap_err(`. It skips comments, string literals, and `unwrap_or` / `expect_err` lookalikes that are not those four calls.

What is production: the call is compiled into the library. A `#[cfg(...)]` item is test-only only when the cfg is false for every production build (`test` set false, every other atom treated as true). `#[cfg(any(test, feature = "x"))]` stays in the production set. `crates/<crate>/tests/**/*.rs` is test-only. A `pub mod` with no `#[cfg(test)]` is production even when its name is `testing` or it builds fixtures.

Checked against the plan's earlier whole-tree count for these crates (netdb 35, client 27, tunnel 25, proto 5, i2pcontrol 4, service-tunnels 2, api 0). Commit `3337d963` had 97 production calls, all `.expect(`. This tree has 79 production calls, still all `.expect(`. Production `.unwrap(`, `.expect_err(`, and `.unwrap_err(` are zero. The 18 calls removed from the production set are the category-B conversions below.

Classification of the 79 that remain, read at the call:

- **A** — the `Err`/`None` arm cannot run because a check in the same function, a private field updated only by those checks, or a constant that satisfies the callee's predicates makes it impossible. The one-line invariant is listed below.
- **B** — external bytes, config, a caller-supplied argument, or a `Result` the function does not discharge can reach the panic. An unclear site is B.
- **C** — not compiled into the library (`#[cfg(test)]` or `tests/`).

`i2pr-transport`, `i2pr-transport-ntcp2`, and `i2pr-transport-ssu2` are named in the plan scope and are not in this census.

## Per-crate counts

| Crate | A | B | C (`#[cfg(test)]`) | C (`tests/`) | C total | Production |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| i2pr-netdb | 31 | 0 | 583 | 418 | 1001 | 31 |
| i2pr-client | 15 | 0 | 413 | 1121 | 1534 | 15 |
| i2pr-tunnel | 23 | 0 | 1018 | 12 | 1030 | 23 |
| i2pr-api | 0 | 0 | 452 | 24 | 476 | 0 |
| i2pr-i2pcontrol | 3 | 0 | 18 | 66 | 84 | 3 |
| i2pr-service-tunnels | 2 | 0 | 332 | 0 | 332 | 2 |
| i2pr-proto | 5 | 0 | 420 | 98 | 518 | 5 |
| **Total** | **79** | **0** | **3236** | **1739** | **4975** | **79** |

79 + 4975 = 5054 calls. The 72 calls added to C are the test `expect` / `expect_err` / `unwrap` / `unwrap_err` the conversions moved onto test callers, plus the new regression tests. Commit `3337d963` was 97 production and 4903 C.

## Category B

Zero. The 18 calls from commit `3337d963` were converted as follows. `crates/i2pr-client/src/testing.rs` stays in the library: `crates/i2pr-client/tests/plan166_trajectory.rs` and `crates/i2pr-daemon/tests/sam_stream.rs` link that library without `cfg(test)`, so gating the module would remove the fixture those tests call. The helpers return `Result`, and the test callers `expect`.

| Former site | Conversion |
| --- | --- |
| `crates/i2pr-client/src/testing.rs` (9) | `fixture_path`, `established_material`, `established_inbound`, and `established_outbound` return `FixtureError`. The receive-id `expect` stays: its low byte is `index` (1 or 2). A seed of `0xFF00_0000` now returns `ZeroCreatorTunnelId`. |
| `crates/i2pr-netdb/src/publication.rs:304` and `:309` | Request ids and reply tokens wrap to 1 after the type maximum. Zero stays reserved (a reply token of 0 asks for no reply; request id 0 is the unknown-request sentinel). A value still bound to a live attempt returns `RequestIdReuse` or `ReplyTokenReuse`. |
| `crates/i2pr-client/src/bundle.rs` clove `push` | A clove `push` that hits the 64-block cap returns `BundleError::PayloadSequence`. The empty-sequence DateTime `push` stays at `bundle.rs:133`. |
| `crates/i2pr-client/src/config.rs:205` | `from_service_shaping` returns the `DestinationConfigError` from `try_new`. |
| `crates/i2pr-client/src/streaming/manager.rs:1113` | A stream id whose connection row is absent returns `UnknownConnection`. |
| `crates/i2pr-tunnel/src/multirecord.rs:1633` and `:1634` | A zero receive id or a zero hash-prefix next id returns `MultiRecordError::ShortRecord(ShortBuildError::ZeroTunnelId)`. |
| `crates/i2pr-netdb/src/lookup_engine.rs:219` | `new_with_reply_path` and `seed_active_with_reply_path_for_test` return `ReplyPathError::ZeroTunnelId`. |
| `crates/i2pr-i2pcontrol/src/tunnel_request.rs:566` | A missing Proposal field type returns `TunnelRequestError::BadOption(ContractError::UnknownLiteral)`. |

## Category B inventory at `3337d963`

| Site | Expression | Why it is B |
| --- | --- | --- |
| `crates/i2pr-netdb/src/lookup_engine.rs:219` | `ReplyPath::new(reply_gateway, reply_tunnel_id).expect("non-zero tunnel id")` | `new_with_reply_path` is compiled in (`#[doc(hidden)]`, not `#[cfg(test)]`) and takes the tunnel id from the caller. `ReplyPath::new` rejects 0. |
| `crates/i2pr-netdb/src/publication.rs:304` | `self.next_request_id.checked_add(1).expect("request id overflow")` | `next_request_id` is a `u64` that starts at 1 and increments on every `begin_attempt`. Nothing in the function stops it at `u64::MAX`. |
| `crates/i2pr-netdb/src/publication.rs:309` | `self.next_reply_token.checked_add(1).expect("reply token overflow")` | `next_reply_token` is a `u32` minted the same way. `MAX_PUBLICATION_ATTEMPTS` caps concurrent attempts, not the counter. |
| `crates/i2pr-client/src/bundle.rs:133` | `.expect("bounded cloves fit the payload sequence")` | `push` fails at `MAX_ECIES_PAYLOAD_BLOCKS` (64). The function rejects `cloves.len() > max_cloves` only. `max_cloves` is a caller `u8`, so 64 cloves pass the check and the 64th `push` panics. The datetime push on the line above is A (the sequence is empty). |
| `crates/i2pr-client/src/config.rs:205` | `.expect("service shaping ceilings sit inside destination ceilings")` | `from_service_shaping` is public. `try_new` rejects 0, quantities above 8, backup above 3, and variance outside `-2..=2`. The function does not apply those ceilings before `expect`. |
| `crates/i2pr-client/src/streaming/manager.rs:1113` | `.expect("connection exists")` | Entered whenever `ports_match` is missing, including when `connections.get` is `None`. The following arm returns `UnknownConnection` for that absence, and the input is a received streaming packet. |
| `crates/i2pr-client/src/testing.rs:91` | `TunnelId::new(0x0100_0000_u32.wrapping_add(seed as u32)).expect("nonzero creator tunnel id")` | `seed == 0xFF00_0000` wraps the sum to 0, and `TunnelId::new` rejects 0. |
| `crates/i2pr-client/src/testing.rs:108` | `path.validate().expect("fixture path is valid")` | `validate` is a `Result`. A seed that makes the creator id 0, or any other validation failure, panics. |
| `crates/i2pr-client/src/testing.rs:111` | `machine.prepare(&mut rng).expect("prepare")` | `prepare` is a `Result` with no local proof that this path accepts. |
| `crates/i2pr-client/src/testing.rs:112` | `machine.deliver_action(message).expect("deliver action")` | Same trajectory: the `Result` is not discharged locally. |
| `crates/i2pr-client/src/testing.rs:113` | `machine.mark_dispatched().expect("dispatch")` | Same. |
| `crates/i2pr-client/src/testing.rs:115` | `machine.last_payload().expect("prepared payload")` | `last_payload` is `Option`. Absence panics. |
| `crates/i2pr-client/src/testing.rs:125` | `.expect("deterministic hop processing")` | `MessageHopProcessor::process_hop` returns `Result`. |
| `crates/i2pr-client/src/testing.rs:132` | `.expect("build reply")` | `handle_event` returns `Result`. |
| `crates/i2pr-client/src/testing.rs:139` | `.expect("established material")` | `take_established_material` returns `Option`. |
| `crates/i2pr-tunnel/src/multirecord.rs:1633` | `TunnelId::new(receive_tunnel).expect("id")` | `receive_tunnel` is `u32::from_be_bytes` of a `[u8; 4]` argument. Zero is rejected and not checked here. |
| `crates/i2pr-tunnel/src/multirecord.rs:1634` | `TunnelId::new(next_tunnel).expect("id")` | `next_tunnel` is the first four bytes of `next_router`. Those bytes can be zero (`fixture_hash` fills them from the seed). |
| `crates/i2pr-i2pcontrol/src/tunnel_request.rs:566` | `.expect("Proposal field type was checked")` | `proposal_tunnel_value_type(key)` is `None` when `key` is absent from `PROPOSAL_TUNNEL_MANAGER_FIELDS`. `canonical_option` also accepts a Pascal-case fallback over `TUNNEL_OPTIONS`. The key is a TunnelManager request field. |

`crates/i2pr-client/src/testing.rs:60` is not in this table. The receive id's low byte is `index` (`1` or `2`), so it cannot be zero. That call is A.

## Category A sites

Each line is the invariant that belongs next to the `expect`. WP7 leaves these in place once that sentence is at the site. Several sites already carry it.

### Fixed-width slices after a length check

The slice length equals the array length, so `try_into` cannot fail.

| Site | Invariant |
| --- | --- |
| `crates/i2pr-netdb/src/els2.rs:338` | `derived.len()` was just required to equal `ELS2_LAYER_KEY_MATERIAL_LENGTH` (44), and `derived[..CHACHA20_KEY_LENGTH]` is 32 bytes. |
| `crates/i2pr-netdb/src/els2.rs:652` | `outer_ciphertext.len()` was just required to be at least `ELS2_SALT_LENGTH + 1`, and `ELS2_SALT_LENGTH` is 32. |
| `crates/i2pr-netdb/src/els2.rs:720` | The inner ciphertext length was just required to be at least `ELS2_SALT_LENGTH + 1`. |
| `crates/i2pr-netdb/src/els2_auth.rs:505` | `okm.len()` was just required to equal `ELS2_AUTH_OKM_LENGTH` (52), and the key prefix is 32 bytes. |
| `crates/i2pr-client/src/datagram.rs:563` | `bytes.len() >= 34` was just required, so `bytes[..32]` has length 32. |
| `crates/i2pr-proto/src/common/els2.rs:478` | `EncryptedLeaseSet2` rejects an outer ciphertext shorter than `ENCRYPTED_LEASE_SET2_MIN_OUTER_CIPHERTEXT_LENGTH` (33) at construction, and the salt prefix is 32 bytes. |

### UTF-8 retained from `&str`

| Site | Invariant |
| --- | --- |
| `crates/i2pr-netdb/src/els2_auth.rs:929` | `ClientName::new` copies `name.as_bytes()` of a `&str` and stores that length, and the length was already capped at 64. |

### `Option` / `checked_*` proved in the same function

| Site | Invariant |
| --- | --- |
| `crates/i2pr-netdb/src/lease_set.rs:171` | `next` was just rejected when `None`, so it is `Some`. |
| `crates/i2pr-netdb/src/lease_set.rs:181` | Same: the `checked_add` result was just rejected when `None`. |
| `crates/i2pr-netdb/src/lease_set.rs:287` | Same, on the meta LeaseSet replace path. |
| `crates/i2pr-netdb/src/lease_set.rs:297` | Same, on the meta LeaseSet insert path. |
| `crates/i2pr-netdb/src/lease_set2.rs:513` | The preceding `checked_add(extra)` succeeded, and `(total - old) + new` equals that sum. |
| `crates/i2pr-netdb/src/lease_set2.rs:531` | The same `checked_add(encoded_len)` just returned `Some` within the ceiling. |
| `crates/i2pr-netdb/src/els2.rs:1793` | The preceding `checked_add(extra)` succeeded, and `(total - old) + new` equals that sum. |
| `crates/i2pr-netdb/src/els2.rs:1811` | The same `checked_add(encoded_len)` just returned `Some` within the ceiling. |
| `crates/i2pr-netdb/src/store.rs:193` | The preceding `checked_add(extra)` succeeded, and `(total - old) + new` equals that sum. |
| `crates/i2pr-netdb/src/store.rs:224` | The same `checked_add(encoded_len)` just returned `Some` within the ceiling. |
| `crates/i2pr-netdb/src/server_store.rs:186` | `next_bytes` was just rejected when `None`, and nothing assigns it before the `expect`. |
| `crates/i2pr-client/src/bundle.rs:133` | The sequence is empty and the block cap is 64, so the first `push` cannot hit the cap. |
| `crates/i2pr-tunnel/src/data.rs:315` | The previous statement returned when `fragments.len() != 1`. |
| `crates/i2pr-tunnel/src/pool.rs:800` | `best.expect` is the right operand of `best.is_none() \|\|`, so it runs only when `best` is `Some`. |
| `crates/i2pr-tunnel/src/data_plane_registry.rs:264` | `outbound.insert(slot, role)` just ran and nothing removes `slot` before the `get`. |
| `crates/i2pr-tunnel/src/data_plane_registry.rs:322` | `inbound.insert(local_receive, role)` just ran and nothing removes that key before the `get`. |
| `crates/i2pr-service-tunnels/src/http/parser.rs:303` | `raw_name.is_empty()` already returned, so `chars().next()` is `Some`. |
| `crates/i2pr-service-tunnels/src/http/parser.rs:377` | The loop runs only when `content_length_values.len() > 1`, so `iter.next()` is `Some`. |

### Private byte-total and floodfill-count invariant

`total_encoded_bytes` / `total_bytes` starts at 0 and is adjusted only in these functions, by the encoded length of a record the map still holds. The floodfill advertiser count is adjusted only when a retained record's floodfill bit flips, and it stays at most the record count.

| Site | Invariant |
| --- | --- |
| `crates/i2pr-netdb/src/els2.rs:1789` | `total_encoded_bytes` is the sum of stored lengths, so it is at least the record being replaced. |
| `crates/i2pr-netdb/src/els2.rs:1833` | Same sum, for the record just removed from the map. |
| `crates/i2pr-netdb/src/lease_set.rs:202` | Same sum, for the classic LeaseSet just removed. |
| `crates/i2pr-netdb/src/lease_set.rs:306` | Same sum, for the meta LeaseSet just removed. |
| `crates/i2pr-netdb/src/lease_set2.rs:509` | Same sum, for the LeaseSet2 being replaced. |
| `crates/i2pr-netdb/src/lease_set2.rs:554` | Same sum, for the LeaseSet2 just removed. |
| `crates/i2pr-netdb/src/store.rs:189` | Same sum, for the RouterInfo being replaced. |
| `crates/i2pr-netdb/src/store.rs:255` | Same sum, for the RouterInfo just removed. |
| `crates/i2pr-netdb/src/store.rs:294` | The advertiser count is at most the record count, which fits in `usize`, so `checked_add(1)` succeeds. |
| `crates/i2pr-netdb/src/store.rs:299` | A subtract runs only for a record whose floodfill bit was previously counted. |
| `crates/i2pr-netdb/src/server_store.rs:619` | `size` came from `sizes` (or is 0), and `total_bytes` is the sum of that map. |

### Lookup state coupling

| Site | Invariant |
| --- | --- |
| `crates/i2pr-netdb/src/lookup_engine.rs:287` | `active_request_id()` is called only from `active_lookup` while `active` is `Some`, and every `active = Some` in this file is paired with `active_request_id = Some` first. |
| `crates/i2pr-netdb/src/lookup_engine.rs:454` | Every `AdvanceOutcome::Terminal` arm in `advance_attempt` stores `self.active` immediately before returning, and `handle_start_outcome` is the only consumer. |

### Constants that satisfy the callee

| Site | Invariant |
| --- | --- |
| `crates/i2pr-netdb/src/lookup_policy.rs:65` | The six default constants pass every predicate in `LookupPolicy::new` (non-zero, peer budget ≤ candidates, suggested limit ≤ 128 and ≤ 256, total deadline ≥ per-attempt). |
| `crates/i2pr-netdb/src/publication.rs:514` | `default_policy` passes those same six constants to `LookupPolicy::new`. |
| `crates/i2pr-client/src/config.rs:139` | `balanced` literals sit inside `DestinationConfig::try_new` (targets 2, minimum 1, concurrency 2, failure 8, pending 64 and 128 KiB, margins 60/120, lifetime 600). |
| `crates/i2pr-client/src/config.rs:163` | `service_compatibility_profile` uses the same literals with hop length 3, and hop length is not a `try_new` failure. |
| `crates/i2pr-client/src/config.rs:589` | `RegistryConfig::try_new(4, 1024)` is within 16 destinations and 4096 queued commands. |
| `crates/i2pr-client/src/routing.rs:351` | `try_new(64, 32, 60, 64)` is within 256 lookups, 64 pending, margin 600, and 256 remotes. |
| `crates/i2pr-client/src/session.rs:117` | `try_new(8, 8, 8, 600)` is within 64 peers, 64 handshakes, 32 tag lookahead, and idle `1..=1800`. |
| `crates/i2pr-client/src/streaming/config.rs:304` | `balanced` literals sit inside every `StreamingConfig::try_new` ceiling (windows ≤ 128, unacked 128, retransmit 8, timeouts non-zero, delayed ACK 750 ≤ 60_000). |
| `crates/i2pr-client/src/streaming/config.rs:331` | `interactive` uses the same timeouts with windows 16, unacked 32, and delayed ACK 100. |
| `crates/i2pr-client/src/streaming/testing.rs:17` | `try_new(4, 2, 2, 4, 4, 4, 8, 4, 5_000, 30_000, 5_000, 750, 2, 30_000)` sits inside those same ceilings. |
| `crates/i2pr-client/src/streaming/manager.rs:2288` | `FLAG_DELAY_REQUESTED` is `0x0040` and `StreamingFlags::new` rejects only `FLAG_RESERVED_MASK` (`0xF000`). |
| `crates/i2pr-client/src/streaming/manager.rs:2292` | `StreamingFlags::new(0)` clears no reserved bit. |
| `crates/i2pr-tunnel/src/config.rs:60` | `DEFAULT_EXPLORATORY_SECONDS` is 600, and `TunnelLifetime::from_seconds` accepts `1..=1800`. |
| `crates/i2pr-tunnel/src/established.rs:588` | `TunnelId::new` rejects only 0, and the argument is `u32::MAX`. |
| `crates/i2pr-tunnel/src/pool.rs:268` | `TunnelId::new` rejects only 0, and the argument is `u32::MAX`. |
| `crates/i2pr-tunnel/src/roles.rs:1214` | `TunnelId::new` rejects only 0, and the argument is the literal `1`. |
| `crates/i2pr-client/src/testing.rs:102` | The receive id is `0x0010_0000` plus a multiple of `0x100` plus `index`, and `index` is 1 or 2, so the low byte cannot be 0. |
| `crates/i2pr-proto/src/i2cp_data_body.rs:374` | `n` was capped at `MAX_I2CP_DATA_BODY_PAYLOAD` (61440), so `23 + n` fits in `u32`. |
| `crates/i2pr-proto/src/i2cp_data_body.rs:376` | That same cap is below `u16::MAX`, so `u16::try_from(n)` succeeds. |
| `crates/i2pr-proto/src/i2cp_data_body.rs:397` | `n ≤ 61440`, so `u32::try_from(n)` succeeds. |

### Types whose constructors already enforce the predicate

| Site | Invariant |
| --- | --- |
| `crates/i2pr-client/src/encrypted_leaseset.rs:539` | `BlindingIdentity::new` accepts only sigtypes 7 and 11, the blinded argument is the constant 11, and both public keys are 32 bytes, which is `EncryptedServiceAddress::new`'s acceptance set. |
| `crates/i2pr-client/src/registry.rs:719` | `assemble_router_owned` is the only constructor of `DestinationOwnership::RouterOwned`, it stores `Some(identity)`, and nothing later assigns `identity` or `ownership`. |
| `crates/i2pr-proto/src/common/mapping.rs:192` | `from_entries` rejects a body over `MAX_MAPPING_BODY_SIZE`, and `decode_from` only builds a `Mapping` from a body already capped at that size. Entries are not mutated afterward. |
| `crates/i2pr-i2pcontrol/src/conformance.rs:81` | `ContractInventory` is a struct of `usize` fields, and `serde_json::to_value` does not fail on that shape. |
| `crates/i2pr-i2pcontrol/src/proposal_leaseset_mode.rs:351` | The match arms are exactly the ten strings in `PROPOSAL_ENCRYPT_LEASE_SET_VALUES`, so `find` returns `Some`. |
| `crates/i2pr-i2pcontrol/src/proposal_leaseset_mode.rs:708` | `LegacyAes` is produced only from `EncryptLeaseSetMode`, so `resolved` is `Some` and `spelling` is `Some`. `None` maps to `Ordinary`. |

### Slot indexes and AES lengths

| Site | Invariant |
| --- | --- |
| `crates/i2pr-tunnel/src/multirecord.rs:195` | `index` is in `0..count`, `count` is set only by `assign_record_slots` to a value ≤ 8, and `SlotIndex::new` accepts `0..=7`. |
| `crates/i2pr-tunnel/src/multirecord.rs:224` | Same bound on `index` in `slot_assignments`. |
| `crates/i2pr-tunnel/src/multirecord.rs:917` | `index` iterates `0..record_count()`, and that count is ≤ 8. |
| `crates/i2pr-tunnel/src/multirecord.rs:1283` | `slot_index` is the sole match index into a payload `decode_short_tunnel_build_payload` already limited to 1..=8 records. |
| `crates/i2pr-tunnel/src/multirecord.rs:1312` | `index` enumerates that same decoded slot vector. |
| `crates/i2pr-tunnel/src/multirecord.rs:1498` | `assign_record_slots(3, Outbound)` returns `Ok` only after inserting real hops 0, 1, and 2. |
| `crates/i2pr-tunnel/src/multirecord.rs:1507` | Same assignment includes real hop 1. |
| `crates/i2pr-tunnel/src/multirecord.rs:1516` | Same assignment includes real hop 2. |
| `crates/i2pr-tunnel/src/multirecord.rs:1529` | `index` iterates `0..record_count()` and that count is ≤ 8. |
| `crates/i2pr-tunnel/src/short.rs:1172` | `process_reply` pushes one result per context it was given, `complete_build` is its only caller, and `rebuild_prepared_context` keeps `hop_index`. |
| `crates/i2pr-tunnel/src/layer.rs:66` | `key` is `&[u8; 32]`, which is the AES-256 key length `new_from_slice` requires. |
| `crates/i2pr-tunnel/src/layer.rs:79` | Same 32-byte key on the decrypt path. |
| `crates/i2pr-tunnel/src/layer.rs:99` | The buffer is `TUNNEL_PAYLOAD_LEN` (1008), which is a multiple of the AES block, and `NoPadding` accepts that length. |
| `crates/i2pr-tunnel/src/layer.rs:116` | Same 1008-byte multiple of the AES block on decrypt. |
| `crates/i2pr-tunnel/src/conformance_fixtures.rs:208` | The key is `&[u8; 32]`, the nonce comes from `ValidatedRecordSlot` (12 bytes), and ChaCha20-Poly1305 encrypt does not fail for those lengths. |

## WP8 note

`i2pr-api` has no production `expect` or `unwrap`. Its `lib.rs` already denies both outside tests. The other crates still have an A remainder above a five-allow deny (netdb 31, client 15, tunnel 23) or at the threshold (proto 5, i2pcontrol 3, service-tunnels 2). This census does not add those denies. Category B is zero.
