# Plan 602 closure — a loaded cache and inbound NTCP2 links before the transit window

**Status: blocked — `blocked-integration-not-established`.** Capability. ADR 0049.
One bounded 30-minute store-independent gate run on 2026-12-14 with identity
`2ec1012d` held five of the six facts and failed the inbound NTCP2 promotion
floor: the identity loaded before the baseline and stayed unchanged, the fresh
cache baseline was 692 (floor 500), 8 exploratory tunnels were installed, 423
exploratory lookups were sent, and the routing table grew from 54 to 76 (floor
40 plus five). Inbound NTCP2 promotions inside the budget were 1 (peer
`52b917cf` at 21:32:14Z) against a floor of 5; a second inbound link was
promoted at 21:54:12Z inside the retirement allowance after graceful shutdown
began and is not counted. The driver stopped at the budget with
`integration-not-established`, no hour started, and no transit window opened.
WP1 attributed the Plan 595 zero cache load to the documented 24-hour
`DEFAULT_MAX_AGE` freshness rule and pinned it with a deterministic loader
test. WP2 proved a real publication-race defect: the first publication tick
could run before the composed NTCP2 endpoint was ready, publish an SSU2-only
record, and never install the classed dual-transport NTCP2 address. The fix
waits a bounded 30 seconds for the composed endpoint, keeps the base
operator-bind record, and installs the classed record deterministically; the
602c run logged the classed install and admitted a real inbound link that
carried 113 authenticated inward TunnelData messages. With that defect fixed,
the remaining missing prerequisite is external peer dial demand inside the
30-minute gate budget; the local inbound admission path is live and no second
router or fixture dialer may be substituted. Plan 603 is the registered
successor on the now-795-record fresh store with the same gate and no lowered
threshold. Nothing is advertised.

- Plan: `plans/implementation/network-participation/602-loaded-cache-and-inbound-ntcp2-links-before-the-transit-window.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Evidence: none. A pass file requires the six gate facts plus a post-gate
  `build_accepted=1` with `tunnel_data_forwarded=1` on an inbound NTCP2 build.
  No gate held and no hour ran.
- Driver: `tests/integration/network-participation/run-transit-window.sh` with
  `--integration-gate store-independent --gate-deadline 1800 --seconds 3600 --creator-public`
- Checker: `scripts/check-public-join-transit-ntcp2-evidence.sh`
- Identity: `2ec1012d`; `router.identity` mtime 2026-12-08 16:24:23.307307330 +0000 unchanged at shutdown
- Data directory: the public-trial directory on this workstation, 692 fresh records at the baseline and 795 at clean shutdown
- Commit: the commit that adds this record. The run used the working tree's production fixes, driver, and checker before that commit.

## What the run showed

The baseline line is at 2026-12-14T21:17:21.923812Z:
`netdb baseline captured after cache reload and reseed post_load_cache_count=692`.
The 30-minute budget ended at 2026-12-14T21:47:21.923812Z.

| Gate fact (section 4.1) | Value | Result |
| --- | --- | --- |
| 1. identity loaded before baseline and file not replaced | `router_prefix=2ec1012d` at 21:17:10.236383Z; `router.identity` mtime unchanged at shutdown | held |
| 2. `post_load_cache_count` at least 500 | 692 at 21:17:21.923812Z (`cache_loaded_count=692` at 21:17:21.916753Z) | held |
| 3. exploratory tunnel installs at least 3 | 8 inside the budget; first at 21:17:24.329008Z, last in-budget at 21:38:53.816492Z | held |
| 4. exploratory DatabaseLookup sent at least 60 | 423 inside the budget; first at 21:17:24.712345Z, 60th at 21:22:42.834330Z, last in-budget at 21:47:21.712934Z | held |
| 5. routing table at least +5 over first post-baseline tick, first tick at least 40 | first tick 54 at 21:17:21.961854Z; maximum in budget 76 at 21:39:21.948051Z (growth +22) | held |
| 6. inbound NTCP2 link promotions at least 5 | 1 inside the budget at 21:32:14.827768Z, peer `52b917cf` | failed (1 < 5) |

The publication tick installed the classed dual-transport record at
21:17:22.010045Z:
`transition=public_ntcp2_address_installed branch=classed class_letter=N`.
The record was accepted by floodfill `2a33b6d9` at 21:17:32.734251Z
(`targets=3 accepted=1`), and the retries at 21:17:35Z, 21:17:39Z, 21:17:50Z,
and 21:17:54Z accepted 3, 3, 1, and 3 targets; the retry loop then logged
`RefusedNoTarget` at 21:17:56Z. The 23 new floodfills stored after the
baseline did not change the six-fact gate's routing-table growth test.

The single in-budget inbound link was promoted at 21:32:14.827768Z and carried
113 authenticated inbound `TunnelData` messages (ingress events; the count includes the link's messages across the run) through shutdown. No inbound
NTCP2 handshake rejection, listener saturation, or admission refusal was logged
in the run; `max_active_links` stayed at its default 128. A second real inbound
NTCP2 link, peer `2abe7d03`, was promoted at 21:54:12.548343Z, after the first
graceful-shutdown marker at 21:47:28.040737Z. Its two `ShortTunnelBuild`
messages were refused with `refusal_reason=shutting-down` at 21:54:14Z and
21:54:56Z. The second promotion and both builds are excluded by section 8.

SIGTERM went out after the budget at 21:47:28.040737Z:
`graceful shutdown: existing connections may close for up to 10 minutes; a second signal stops now allowance_secs=600 transport_sessions=6`.
The allowance elapsed at 21:57:28.04Z; the store recorded
`integration_store_count=795` at 21:57:28.043559Z and the process logged
`router shutdown cleanly`. TCP and UDP 17654 were free afterwards and the
identity file mtime was unchanged. The driver printed
`FAILED: integration-not-established` (exit 1). No hour started and no transit
window ran.

## WP1 — cache-load attribution

The zero load in Plan 595 was the documented 24-hour `DEFAULT_MAX_AGE`
freshness rule, not a loader defect. `RouterInfo` validation in
`crates/i2pr-netdb/src/router_info.rs` rejects a record older than `max_age`;
the cache loader in `crates/i2pr-netdb-persist/src/cache_loader.rs` validates
every persisted entry at the current time and counts only accepted records as
inserted. The deterministic test
`cache_loader_counts_fresh_inserted_and_stale_invalid` in
`crates/i2pr-netdb-persist/src/cache_loader.rs` writes one fresh and one stale
signed record, runs the loader, and asserts `entries_inspected=2`,
`inserted=1`, `invalid=1`, the fresh state is `Inserted`, the stale state is
`Invalid` with the age message, and only the fresh record is stored. Expected
freshness expiry is not a source defect under section 6, so the 24-hour rule and
the loader were not weakened.

A bounded sequence of clean, separate fresh starts persisted new valid records
as the precondition only, never as gate evidence. All used identity
`2ec1012d`, one process at a time, and left ports free:

| Bounded start | Window (UTC) | Loaded at baseline | Store at clean shutdown |
| --- | --- | --- | --- |
| `run-warmup-602` | 19:11:01Z–19:51:19Z | 311 | 479 |
| `run-warmup-602b` | 19:54:03Z–20:09:15Z | 479 | 548 |
| `run-transit-602` (earlier gate attempt) | 20:09:44Z–20:49:58Z | 548 | 645 |
| `run-transit-602b-aborted` (rebuilt after WP2 fix) | 21:02:16Z–21:16:56Z | 645 | 692 |
| `run-transit-602c` (this gate run) | 21:17:10Z–21:57:28Z | 692 | 795 |

`run-transit-602` loaded 548 (above the cache floor) and failed the gate with
zero inbound promotions because it logged no classed NTCP2 install; its clean
shutdown persisted 645. `run-transit-602b-aborted` loaded 645, was stopped for
the WP2 rebuild after 247 seconds, and persisted 692. None of these counts is a
gate fact; the 692 baseline in the final run is the loader's own accepted count.

## WP2 — inbound-promotion attribution and source fix

The first failing owner was found in `crates/i2pr-daemon/src/router_info_publication_task.rs`.
The SSU2 service starts the publication task before the NTCP2 service binds and
the first publication check runs immediately. In `run-transit-602` the first
tick found no composed NTCP2 endpoint and published an SSU2-only record at
20:10:08.855429Z; no `public_ntcp2_address_installed` line was logged, the
record never carried a publishable NTCP2 address, and the run saw 0 inbound
NTCP2 promotions. The same race cannot happen in the fixed tree:

- `PUBLIC_NTCP2_ENDPOINT_WAIT_MS = 30_000` bounds how long `run_router_info_publication_task`
  waits for the composed NTCP2 endpoint when a public classed install is
  expected; after the wait it publishes without NTCP2 rather than stalling an
  optional service indefinitely.
- `base_router_info` preserves the operator-bind declared-external SSU2 base
  across the self-publication refresh instead of reading a possibly replaced
  installed record, and the inspection publication now uses the refreshed
  `local_record`.
- The deterministic test `delayed_ntcp2_endpoint_still_installs_the_classed_record`
  in `crates/i2pr-daemon/src/router_info_publication_task.rs` holds the composed
  endpoint back, advances the publication tick, and asserts the classed
  dual-transport record is installed with the public NTCP2 address and class
  letter.

With the rebuilt binary, 602c installed the classed record at 21:17:22.010045Z
and admitted a real inbound NTCP2 link from peer `52b917cf` at 21:32:14.827768Z.
That link forwarded 113 authenticated inbound TunnelData messages; the second
link from `2abe7d03` arrived only after the graceful-shutdown marker. The local
inbound path, listener, publication, and admission owners therefore work. The
remaining gap to the floor of 5 is the public peers' choice to dial this router
in the 30-minute budget: 602c saw 1 in-budget inbound promotion and one
post-signal promotion, while Plan 592's 2026-12-12 run saw 13 on the same
identity and posture. Local code cannot manufacture the other links; a second
router, a loopback fixture, or an artificial dialer is forbidden by section 5.2
and would not be a public peer. Plan 603 carries the fresh gate onto the
795-record fresh store with the same six facts and no lowered threshold.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| WP1 deterministic freshness and loader test | `cache_loader_counts_fresh_inserted_and_stale_invalid` passes: fresh inserted, stale invalid with age message, report counts accepted entries |
| WP1 zero load is documented freshness, not a loader defect | `DEFAULT_MAX_AGE` 24 hours and loader validation unchanged; no stale exemption or hand-seeding |
| WP2 source attribution and regression | publication-race defect found in `run-transit-602`; bounded endpoint wait and `base_router_info` fix; `delayed_ntcp2_endpoint_still_installs_the_classed_record` passes; 602c logs classed install |
| WP2 inbound path probe without a second router | one in-budget inbound promotion (`52b917cf`, 113 TunnelData messages), no inbound refusal or listener saturation, and one post-signal promotion (`2abe7d03`) excluded |
| WP3 bounded warm-up precondition | sequential clean starts 311→479→548→645→692, identity unchanged, ports free before each; not gate evidence |
| WP4 store-independent window on the unchanged identity | 602c baseline 692; facts 1–5 held, fact 6 failed 1 < 5; driver stopped at budget with `integration-not-established` |
| Gate not lowered | same six facts, floors 500/3/60/5 and table 40+5, 30-minute budget, 10-minute idle stop, and one-hour window after a held gate; no threshold reduced |
| Only fresh validated records count | baseline 692 came from the production loader; identity file unchanged; no hand-seeded records |
| One identity, one process at a time, no second router | identity `2ec1012d` loaded before baseline and unchanged; one process per run; no second router or reference router started |
| Inbound promotions are real | counted only peer-dialed authenticated NTCP2 links before shutdown; outbound, loopback, and post-signal lines excluded; second link excluded |
| Bounded and sanitized | run stopped at its budget, clean shutdown at 21:57:28.043559Z, TCP and UDP 17654 free, identity mtime unchanged; evidence is counts/prefixes/booleans only |
| No advertisement or capability change | committed trial file unchanged; exploration, routing table, bandwidth, and participation only in the uncommitted overlay; both `publish_bound_address` keys and `ssu2.advertise` false; `router.version` stays `0.9.62`; no `caps=f` |
| Blocked disposition with source-attributed stop | `blocked-integration-not-established`; missing prerequisite is external public peer inbound NTCP2 dial demand inside 30 minutes after the local publication race was fixed |
| Successor registered | Plan 603 registered for one fresh gate on the 795-record fresh store with the same gate and no lowered threshold |

## Verification

Local, this working tree, 2026-12-14. Not CI. The workspace floor in
`AGENTS.md` was not run for this plan. The live gate used the committed trial
file plus an uncommitted overlay (routing table, exploration, bandwidth at
131072 B/s each way and share 100, participation) and
`--integration-gate store-independent` on the same data directory.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo test --locked -p i2pr-netdb-persist --lib cache_loader -- --test-threads=1` | exit 0, 4 passed |
| `cargo test --locked -p i2pr-daemon --lib router_info_publication_task -- --test-threads=1` | exit 0, 1 passed |
| `cargo test --locked -p i2pr-daemon --lib router_i2np -- --test-threads=1` | exit 0, 44 passed, 1 ignored |
| `cargo test --locked -p i2pr-daemon --test ntcp2_composed_publication_withhold -- --test-threads=1` | exit 0, 2 passed |
| `cargo test --locked -p i2pr-daemon --test router_info_publication_refresh_boundary -- --test-threads=1` | exit 0, 20 passed |
| `cargo test --locked -p i2pr-daemon --test router_info_publication_off_loop_boundary -- --test-threads=1` | exit 0, 21 passed |
| `bash tests/integration/network-participation/run-transit-window.sh --self-test` | exit 0, `self-test: ok` |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` | exit 0, `self-test: ok` |
| Lane driver run `run-transit-window.sh ... --integration-gate store-independent` | `FAILED: integration-not-established`, exit 1 |

The run's raw log is 6,496 lines before color stripping; the in-budget facts
and gate times above are computed from the log's own ISO-8601 timestamps with
the first post-load baseline timestamp as the closed 30-minute budget start.
The second inbound promotion and its refused builds occur after the graceful
shutdown line and are excluded.

## Unblock audit

Plan 602 closes blocked at `blocked-integration-not-established`; it is not a
pass and claims no transit capability, no inbound NTCP2 transit build, no
forwarded cell, and no bandwidth letter. Historical Plan 592 (`blocked-exploration-slow`)
and Plan 595 (`blocked-integration-not-established`) closures are unchanged.
Plan 603 is the registered successor to this blocked closure. Plan 587 stays
ready; Plan 574 stays registered; Plan 577 stays blocked at
`peer-test-not-confirmed`; Plans 598–601 stay registered at their external
prerequisites. Plans 435, 493, and 494 keep their recorded blockers.

## What this plan does not claim

No post-gate inbound NTCP2 transit build, no accepted transit tunnel, no
forwarded cell, no bandwidth-letter claim for this gate, no advertisement, and
no second router. The single in-budget inbound promotion and the post-signal
promotion are link-level facts, not transit builds; the two ShortTunnelBuild
messages were refused during graceful shutdown. The 795-record shutdown store
is a precondition for Plan 603, not a gate fact, and the cache freshness rule
and all six gate thresholds are unchanged.
