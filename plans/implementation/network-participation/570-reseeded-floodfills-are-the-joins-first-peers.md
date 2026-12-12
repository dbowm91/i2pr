# Plan 570 — reseeded floodfills are the join's first peers

**Status:** passed-reseeded-public-floodfills-are-dial-candidates (closed). See `plans/closure/network-participation/570-status.md`.
**Subsystem:** network-participation. **Classification:** infrastructure.
**Registered:** 2026-12-08.
**Depends on:** Plan 432 (SU3 reseed ingest), Plan 551 (anchor admission, reseed stays opt-in), Plan 557 (`ssu2.public_dial`).

## 1. Objective

A verified reseed bundle whose RouterInfos advertise floodfill, name production `netId` 2, publish `router.version` at least `0.9.62`, and carry a qualified SSU2 address on a globally routable unicast literal becomes the set the peer pool and the RouterInfo publisher will dial — and only when `ssu2.public_dial` is set.

This is the first step of a public client join. It does not contact the public network.

## 2. Why ready

The pieces exist and are closed. They are not composed into one candidate path.

- Plan 432 ingests a signed SU3 ZIP into the validated store. Its only networked proof is a loopback TLS fixture (`plans/closure/core-router-recovery/432-status.md`).
- Plan 551 keeps `[reseed] enabled` false and ships the anchor layout, not third-party certificates (`plans/closure/network-participation/551-status.md`).
- `fetch_online_reseed` (`crates/i2pr-daemon/src/lib.rs`) runs when reseed is enabled and a source has a URL. It does not consult `netdb.min_router_infos` (default 50) or `netdb.min_floodfill_advertisers` (default 5).
- `PeerPool::plan` prefers `select_version_gated_floodfills`, then any version-eligible peer (`crates/i2pr-daemon/src/peer_pool.rs`). The task dials each planned peer through `ensure_peer_session_for_record`, which reads the SSU2 address out of the validated record and calls `daemon_dial_target_for_profile` (`crates/i2pr-daemon/src/peer_pool_task.rs`, `crates/i2pr-daemon/src/service_product.rs`).
- `daemon_dial_target_for_profile` calls `Ssu2DialTarget::new_public` only for `controlled_loopback` with `public_dial` (`crates/i2pr-daemon/src/router_i2np.rs`). `new_public` accepts an address only when `is_globally_routable_unicast` does (`crates/i2pr-runtime/src/ssu2_runtime.rs`). The private-LAN profile is not widened (Plan 557).

Pinned i2pd 2.61.0 (`635b013a612ff47278ef02acf8580a28e10e26c5`) reseeds in `NetDb::Start` when the router count is below `reseed.threshold` (default 25) or the floodfill count is below `NETDB_MIN_FLOODFILLS` (5), then publishes to `GetClosestFloodfill`. Emissary's published embedding guide reseeds when the stored router set is empty and keeps a threshold of 25 (`https://eepnet.github.io/emissary/embedding-rust.html`). Emissary source is not an input: ADR 0028 (`docs/adr/0028-i2pcontrol-proposal-170-control-plane.md`) and ADR 0041 exclude it from reuse. Behavior cited here is from that public guide and from the I2P reseed dossier `specs/protocols/04-reseed-netdb.md`.

The I2NP specification's version table, current for API 0.9.68, lists `0.9.62` as the minimum peers will build tunnels through and the minimum floodfill peers will accept a DatabaseStore from. `CONTROLLED_ROUTER_VERSION` is already `"0.9.62"` (`crates/i2pr-netdb/src/local.rs`). This plan does not move it.

## 3. Current implementation evidence

| Fact | Where |
| --- | --- |
| Reseed ingest validates SU3, ZIP bounds, and each RouterInfo before insert | Plan 432; `crates/i2pr-daemon/src/bootstrap.rs` |
| Online fetch is opt-in and returns no bundle when disabled | `fetch_online_reseed` |
| Floodfill selection admits advertisers at or above the version floor | `select_version_gated_floodfills` |
| A globally routable literal is a dial target only with `public_dial` on the controlled-loopback profile | `daemon_dial_target_for_profile` |
| The peer pool already passes `public_dial` into the session helper | `peer_pool_task.rs` |

What is unproven: a RouterInfo that arrived through the reseed ingest, rather than a hand-built test record, is the peer those two selectors name, and a floodfill that publishes only NTCP2 is counted as skipped.

## 4. Invariants

1. **Reseed stays off by default.** ADR 0042 D1 (flip `[ssu2] enabled` and `[reseed] enabled` together, with shipped anchors) is a successor that does not exist. This plan does not implement it.
2. **`public_dial` does not bind, publish, or advertise.** Plan 557's four permissions stay separate. `router.version` stays `0.9.62`. The inventory gains no `advertised = true`.
3. **The private-LAN profile is not widened.** A globally routable literal stays a `NotPublicUnicast` / profile refusal under `private_lan_qualification`.
4. **One dial constructor.** Production dials of a stored RouterInfo go through `daemon_dial_target_for_profile`. A new constructor is a stop condition.
5. **The address dialed is the address inside the validated record.** An out-of-band endpoint may not replace it on this path.
6. **NTCP2-only peers are skipped, not failed.** Plan 553's production posture is SSU2-only. Plan 435 owns NTCP2.
7. **No public socket.** Tests construct targets and count refusals. They do not dial the literals they use.
8. **No third-party trust material.** The fixture signs with a test anchor, as Plan 432 and Plan 551 do.

## 5. Scope

### 5.1 In scope

- A sparsity decision in front of `fetch_online_reseed`: when reseed is enabled, fetch only when the validated router count is below `netdb.min_router_infos` or the floodfill-advertiser count is below `netdb.min_floodfill_advertisers`. A disabled reseed still makes no network call.
- A fixture SU3 bundle: at least one floodfill with a qualified SSU2 address on a globally routable unicast literal, `caps` containing `f`, `netId` 2, `router.version` `0.9.62`; one floodfill whose only address is NTCP2; one record below the version floor; one record with `netId` other than 2.
- Proof that after ingest the first record is the publication target and the peer-pool candidate, the NTCP2-only record is a counted skip, and the other two never become candidates.
- Proof that `ensure_peer_session_for_record` builds `Ssu2DialTarget::new_public` for that record when `public_dial` is true, and returns the existing profile refusal when it is false, without opening a socket.
- A guard with one inverted probe per rule.

### 5.2 Out of scope

- Any live HTTPS fetch, including the public reseed servers. Plan 571 owns the authorized session.
- Publishing this router's own address (Plan 572) and `caps=f` (Plans 493, 494, 560).
- Flipping `[ssu2] enabled`, `[reseed] enabled`, or `[netdb] exploration_enabled` (ADR 0042 D1 and D2).
- Changing `min_router_infos` from 50 to i2pd's 25. The existing key is the threshold. The difference is recorded, not "fixed".
- Exploratory-tunnel publication fallback. i2pd's `RouterContext::Publish` sends through exploratory tunnels when it has no direct session. This router's publisher already dials a direct session under its own timeout (`crates/i2pr-daemon/src/router_info_publication.rs`). Tunnel-carried publication stays with Plan 433.
- Plan 548. That plan is the isolated-lab case where nobody advertises `f`. A public reseed is the case where floodfills do. Plan 561's `lab_peers` stays the lab fallback.
- ML-KEM. Emissary's published configuration enables it. This tree does not.

### 5.3 Explicitly refused

- A reseed URL list baked into the binary.
- Treating a documentation prefix (`192.0.2.0/24`, `198.51.100.0/24`, `203.0.113.0/24`, `2001:db8::/32`) as globally routable. `is_globally_routable_unicast` already refuses those ranges. The fixture uses a literal that predicate accepts, and still does not dial it.
- Dialing the fixture address to "see what happens".

## 6. Required production changes

1. **Sparsity gate** on the online-reseed call, using the two existing NetDB thresholds. Counters: `reseed_skipped_sufficient`, `reseed_attempted_sparse_routers`, `reseed_attempted_sparse_floodfills`. A store that is over both thresholds does not fetch.
2. **Skip counter** for a floodfill advertiser with no qualified SSU2 address (`skipped_no_ssu2`), distinct from a profile refusal (`ControlledProfile`).
3. **No new configuration key.** `public_dial`, the reseed sources, and the two NetDB thresholds are the authorities.
4. If a production dial of a stored record still calls `Ssu2DialTarget::new` directly, move that call to `daemon_dial_target_for_profile`. Do not add a fourth constructor.

If the fixture already passes against the current dial helper, the production diff is the sparsity gate, the skip counter, and the tests. Do not rewrite the helper to make the fixture pass.

## 7. Work packages

1. **WP1 — fixture bundle.** Test anchor, SU3 ZIP, the four records in §5.1. Offline. No network.
2. **WP2 — ingest and select.** The floodfill with a qualified public SSU2 address is the unique publication target and the unique peer-pool candidate. The below-floor and wrong-`netId` records are absent from both sets.
3. **WP3 — dial target, no socket.** `public_dial = true` yields `new_public` for that record's own endpoint. `public_dial = false` yields the profile refusal. The private-LAN profile yields the profile refusal for the same literal.
4. **WP4 — NTCP2-only skip.** Counted, and the candidate set is unchanged.
5. **WP5 — sparsity.** Below either threshold, the fetch function is invoked. At or above both, it is not. Disabled reseed never invokes it.
6. **WP6 — guard and inverted probes.**
7. **WP7 — closure record.** No support-inventory advertisement change.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A bad bundle entry is dropped by the existing ingest. A sparse fetch that fails leaves the store as it was and counts the failure. It does not retry inside the same call.

**Cancellation.** The fetch keeps the existing cancellation of the bootstrap path. The sparsity decision is synchronous and holds no lock across I/O.

**Restart.** The store is whatever bootstrap loaded. The sparsity decision is recomputed. Nothing in this plan is cached as a bool.

**Contention.** Selection reads the store under the existing bootstrap lock and releases it before any dial, which is the peer-pool task's current rule. This plan's tests do not dial.

## 9. Compatibility and migration

No wire change. No default change. Existing loopback and private-LAN dials keep their constructors. A configuration that sets `public_dial` without `ssu2.enabled`, or on the private-LAN profile, is still a parse error (Plan 557).

## 10. Required tests

- The four-record bundle: one selected floodfill, one NTCP2-only skip, two non-candidates.
- `public_dial` true builds `new_public` and does not connect.
- `public_dial` false and `private_lan_qualification` both refuse that literal.
- Sparsity: under each threshold the fetch is requested; over both it is not; disabled reseed performs no fetch.
- A documentation-range literal is still `NotPublicUnicast`.
- `router.version` of the local builder is unchanged.

## 11. Exact verification commands

```text
cargo test --locked -p i2pr-daemon --lib bootstrap -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib peer_pool -- --test-threads=1
cargo test --locked -p i2pr-runtime --lib ssu2_runtime -- --test-threads=1
```

Plus the new fixture test and guard by the names they land under, and the routine floor in `AGENTS.md` before handoff. No `--ignored` run. No public host.

## 12. Documentation updates

- This plan's closure record.
- `plans/registry.md` and the network-participation roadmap row.
- One paragraph in `specs/protocols/04-reseed-netdb.md` stating the sparsity rule and that public reseed URLs are operator configuration. No new support surface. If a surface is added, `advertised = false`.

## 13. Acceptance criteria and stop conditions

**Acceptance.** WP1–WP6 pass. Defaults are byte-identical for a config that omits the new behavior's keys. No socket to a non-loopback address was opened by the tests.

**Stop** when:

- making the fixture pass requires weakening `is_globally_routable_unicast`, `is_qualified_ssu2_address`, or the version floor;
- the only way to name a candidate is a hand-inserted record that bypasses reseed ingest;
- a test dials a globally routable literal.

Register the stop as a finding. Do not open a second plan inside this one.

## 14. Closure evidence required

`plans/closure/network-participation/570-status.md`: requirement-to-evidence matrix, commands and outcomes, the confirmation that no default moved and no `advertised = true` appeared, and the unblock note for Plan 571.

## 15. Handoff notes

Plan 571 is the first plan allowed to open a session to a public floodfill, and only under its environment gate. Plan 572 publishes this router's address and waits on Plan 549 as well. Plan 433 remains the multihop application gate. Plan 435 remains NTCP2.
