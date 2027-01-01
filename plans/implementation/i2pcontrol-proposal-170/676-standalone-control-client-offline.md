# Plan 676: standalone control client offline foundation

Status: active; infrastructure/invariant only. Independent of the router
console and daemon; base f995bf1e. The canonical API 1 contract and Proposal
170 read-only vocabulary are stable interfaces.

## Scope and stop boundary

Add an unpublished, runtime-neutral library with fixed literal endpoint
intent (explicit CA HTTPS or independently opted-in literal loopback HTTP),
bounded API 1 authentication and read-only request/reply state machine.
No actual transport, certificate handling, pinning, worker/cache, console
wiring, mutation, service activation, live network/stock donor qualification,
or advertised support. No Python subprocess dependency.

One in-flight request, checked monotonic IDs, strict duplicate-free JSON,
bounds and no peer error text. Clear credentials on drop and token on abort;
only explicit invalid/expired token yields one reauthentication/read replay.
The future transport owns an operation-wide deadline; no clock in this crate.

## Evidence and handoff

Synthetic endpoint negatives, wire/auth shape, canonical read mapping,
wrong IDs, duplicate keys, bounds, explicit token retry and abort, secret
reflection, and ambiguity rejection. Run
`cargo test --locked -p i2pr-i2pcontrol-client --all-targets`, the routine
floor in AGENTS, and existing runtime/dependency/console guards. Record
actual results, do not relabel the offline unit tests as an interop pass.
Keep open until test evidence is reviewed; future transport requires exact
preparse 16 KiB head cap and 1 MiB body cap, explicit CA validation/no
fallback, reject unsupported pin intent, no transport retry, and separate
bounded async owner/projection qualification. See the client deep dive.

## Declared successor dependency evidence renewal

The original native run for draft #117 (53140661189) failed the exact
Plan 555 workspace manifest pin in the Ubuntu and macOS Quality jobs. That
tripwire remains exact. Adding this offline member intentionally changes one
root member line and one 11-line Cargo-generated local package stanza, and no
existing dependency/version/feature/checksum/lock edge. Reversing those two
additions reconstructs the byte-identical approved predecessor manifest
(SHA-256 `9117920e67e406588c46dead6c90df56ca2d0956593fe86fac3179bc93d2932d`)
and lock
(`8c578475d037da8c5b01d27a9aa813225a83a592ec4c7af61363cd96df25df59`).
The exact extended root pins are respectively
`09af48f7fa4528740a2e635ca54b762ff5a67f566008fc3d502de87741faf8a2` and
`abb9e3d625d668ed2be41b8c89ebb7222bf065b70ce8a7aa466d68182cb2b896`.

Ten raw manifest/lock tripwires renew the exact approved bytes. The complete
transitive source-guard DAG adds one digest-only path (Plan 539). All 30
existing path-specific guard-reference digests were checked against their
predecessor bytes before replacement. Reversing the hash/diagnostic/comment
edits reproduced all 11 complete original guard files; original behavior
and inverted probes are unchanged. No test lane, router, support, or policy
change. This is a scoped evidence renewal, not permission to rehash arbitrary
future dependency changes.

| Guard (under crates/i2pr-daemon/tests/) | Renewed path-specific guard references |
| --- | --- |
| floodfill_statistic_accounting_boundary.rs | none |
| routing_table_population_lock_boundary.rs | floodfill_statistic_accounting_boundary.rs |
| netdb_prune_walk_boundary.rs | floodfill_statistic_accounting_boundary.rs, routing_table_population_lock_boundary.rs |
| floodfill_selection_visibility_boundary.rs | floodfill_statistic_accounting_boundary.rs, netdb_prune_walk_boundary.rs, routing_table_population_lock_boundary.rs |
| netdb_retention_posture_boundary.rs | floodfill_selection_visibility_boundary.rs, floodfill_statistic_accounting_boundary.rs, netdb_prune_walk_boundary.rs, routing_table_population_lock_boundary.rs |
| participation_release_boundary.rs | floodfill_selection_visibility_boundary.rs, floodfill_statistic_accounting_boundary.rs, netdb_prune_walk_boundary.rs, netdb_retention_posture_boundary.rs, routing_table_population_lock_boundary.rs |
| router_info_export_boundary.rs | netdb_retention_posture_boundary.rs, participation_release_boundary.rs |
| peer_pool_fallback_boundary.rs | floodfill_selection_visibility_boundary.rs, floodfill_statistic_accounting_boundary.rs, netdb_prune_walk_boundary.rs, netdb_retention_posture_boundary.rs, participation_release_boundary.rs, router_info_export_boundary.rs, routing_table_population_lock_boundary.rs |
| publication_bound_address_boundary.rs | peer_pool_fallback_boundary.rs, router_info_export_boundary.rs |
| ssu2_only_reachability_boundary.rs | peer_pool_fallback_boundary.rs, publication_bound_address_boundary.rs, router_info_export_boundary.rs |
| lab_store_exchange_boundary.rs | publication_bound_address_boundary.rs |

The independent Plan 555 dependency-posture guard gains one positive witness
and 14 concrete, in-memory negative controls: unrelated workspace dependency,
version or feature edits; missing/duplicated member; unrelated lock package,
version or local edge changes; missing/duplicate stanza; candidate manifest
publication, dependency, feature or requirement changes. The existing
dependency-name, patched-version and advisory-suppression rules remain
unchanged. All must run on the renewed exact tree before owner review.

Local pinned Rust 1.95 direct static harnesses, using the locked sha2 0.10.9
artifact and the genuine workspace root, passed all 203 tests across the 11
renewed guards and the dependency-posture guard (17 tests, including the
positive witness and all 14 new real mutations). Full Cargo/native quality
remains a separate gate; direct compilation does not claim full workspace CI.
