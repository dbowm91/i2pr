# Plan 603 closure — a fresh gate on the grown classed store before the transit window

**Status: blocked — `blocked-integration-not-established`.** Capability. ADR 0049.
One bounded 30-minute store-independent gate run starting 2026-12-14T23:20:35Z
with identity `2ec1012d` held five of the six facts and failed the inbound
NTCP2 promotion floor: the identity loaded before the baseline and stayed
unchanged, the fresh cache baseline was 802 (floor 500), 6 exploratory tunnels
were installed, 387 exploratory lookups were sent, and the routing table grew
from 55 to 75 (floor 40 plus five). Inbound NTCP2 promotions inside the budget
were 0 against a floor of 5. The classed dual-transport record installed at
23:20:35Z (`branch=classed class_letter=N`) and its publication was accepted
and acknowledged, so the Plan 602 publication-race fix held on the fresh
store. The driver stopped at the budget with
`FAILED: integration-not-established` (exit 1), no hour started, and no transit
window opened. No local source defect was proven; the missing prerequisite is
external public-peer inbound NTCP2 dial demand inside the 30-minute budget.
No successor or identical replay is registered.

- Plan: `plans/implementation/network-participation/603-a-fresh-gate-on-the-grown-classed-store.md`
- ADR: `docs/adr/0049-ntcp2-preferred-participation.md`
- Evidence: none. A pass file requires the six gate facts plus a post-gate
  `build_accepted=1` with `tunnel_data_forwarded=1` on an inbound NTCP2 build.
  No gate held and no hour ran.
- Driver: `tests/integration/network-participation/run-transit-window.sh` with
  `--integration-gate store-independent --gate-deadline 1800 --seconds 3600 --creator-public`
- Checker: `scripts/check-public-join-transit-ntcp2-evidence.sh`
- Identity: `2ec1012d`; `router.identity` mtime 2026-12-08 16:24:23.307307330 +0000 unchanged at shutdown
- Data directory: the public-trial directory on this workstation, 802 fresh records at the baseline and 908 at clean shutdown
- Commit: the commit that adds this record. The run used the working tree's Plan 602 production fix, driver, and checker before that commit.
- Run directory: `run-transit-603` under the public-trial data directory; the
  raw `window.log` is 1,408,204 bytes and 5,862 lines after ANSI stripping.

## What the run showed

The baseline line is at 2026-12-14T23:20:35.114387Z:
`netdb baseline captured after cache reload and reseed post_load_cache_count=802`.
The 30-minute budget ended at 2026-12-14T23:50:35.114387Z. The process logged
`netdb cache loaded from disk cache_loaded_count=802` at
2026-12-14T23:20:35.107271Z, and the identity line at
2026-12-14T23:20:23.257997Z named `router_prefix=2ec1012d` before the
baseline. Plan 602's clean shutdown persisted 795; the later clean 587c and
574 runs left 802 records in the store, which is the fresh count this start
loaded. No warm-up start was needed.

| Gate fact (section 4.1) | Value | Result |
| --- | --- | --- |
| 1. identity loaded before baseline and file not replaced | `router_prefix=2ec1012d` at 23:20:23.257997Z; `router.identity` mtime unchanged at shutdown | held |
| 2. `post_load_cache_count` at least 500 | 802 at 23:20:35.114387Z (`cache_loaded_count=802` at 23:20:35.107271Z) | held |
| 3. exploratory tunnel installs at least 3 | 6 inside the budget; first at 23:20:49.274495Z, last in-budget at 23:40:49.481123Z | held |
| 4. exploratory DatabaseLookup sent at least 60 | 387 inside the budget; first at 23:20:50.154693Z, 60th at 23:24:57.404287Z, last in-budget at 23:50:34.154999Z | held |
| 5. routing table at least +5 over first post-baseline tick, first tick at least 40 | first tick 55 at 23:20:35.153229Z; maximum in budget 75, first reached at 23:48:35.221552Z and last in-budget tick at 23:49:35.139520Z (growth +20); first tick at or above 60 was 62 at 23:23:35.862554Z | held |
| 6. inbound NTCP2 link promotions at least 5 | 0 inside the budget and 0 in the whole log | failed (0 < 5) |

The publication tick installed the classed dual-transport record at
2026-12-14T23:20:35.202052Z:
`transition=public_ntcp2_address_installed branch=classed class_letter=N`.
RouterInfo publication at 2026-12-14T23:20:47.102166Z was accepted by floodfill
`2a33b6d9` (`targets=3 accepted=1`) and acknowledged at
2026-12-14T23:20:47.102209Z with `request_id=2`. The record therefore carried
the classed dual-transport NTCP2 address and reached the network; the Plan 602
publication-start fix held on this fresh start.

Across the whole log, 115 `NTCP2 authenticated outbound link promoted` lines
appeared and zero inbound promotion lines appeared. Outbound links are not
inbound and are excluded. No `build_accepted` transit line and no
`ShortTunnelBuild` line was logged. After the signal, the drain added 143
post-budget exploratory lookups and two exploratory tunnel installs at
23:50:49.882227Z and 23:50:50.010588Z; all are excluded by section 8 because
they occur after the budget and the graceful-shutdown marker.

SIGTERM went out after the budget at 2026-12-14T23:50:38.453474Z:
`graceful shutdown: existing connections may close for up to 10 minutes; a second signal stops now allowance_secs=600 transport_sessions=6`.
The store recorded `integration_store_count=908` at
2026-12-15T00:00:39.868802Z and the process logged `router shutdown cleanly`.
TCP and UDP 17654 were free afterwards, no router process remained, and the
identity file mtime was unchanged. The driver printed
`FAILED: integration-not-established` (exit 1). No hour started and no transit
window ran.

## Why the gate stopped

Fact 6 is the only failed fact. The local producer-side path did not fail on
this run: the unchanged identity loaded before the baseline, the fresh loader
accepted 802 records above the cache floor, exploration installed 6 tunnels
and sent 387 lookups, the routing table grew from 55 to 75, and the classed
dual-transport record installed and was accepted and acknowledged. The
inbound floor depends on public peers choosing to dial this router and complete
inbound NTCP2 links. Plan 602c had admitted one in-budget inbound link carrying
113 authenticated inbound TunnelData messages (and a post-signal link), so the
local inbound admission path is live; Plan 592's 2026-12-12 run saw 13 inbound
promotions on the same identity and posture. In this run, no inbound NTCP2
promotion line appeared in the 30-minute budget or anywhere in the log, while
115 outbound NTCP2 links were promoted. No local publication, listener, or
admission defect was observed. A second router, reference router, loopback
fixture, forged peer, or lower threshold is forbidden by section 5.2 and
section 14. The missing owner is therefore external public-peer inbound dial
demand within the budget, not a local producer; an unchanged replay has no
new causal delta and is refused by section 5.3.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| WP1 preflight of the fresh store and carriers | Preflight found identity `2ec1012d` unchanged, ports free, no live router, committed trial file unchanged, and the fresh baseline 802 (floor 500), so no warm-up was needed; all three carrier tests and both self-tests passed |
| WP2 one fresh store-independent gate on the unchanged identity | `run-transit-603` ran one process with the derived overlay and the unchanged six facts; 5 held and fact 6 failed 0 < 5; the driver stopped at the budget with `integration-not-established`; no hour ran |
| WP3 closure | Blocked closure records the six facts, their times, the source-attributed external dial-demand prerequisite, and the stop; no evidence file is claimed |
| Gate not lowered | Six facts, floors 500/3/60/5 and table 40+5, 30-minute budget, 10-minute exploration-idle stop, and one-hour post-gate window unchanged; no threshold reduced and no budget extended |
| Only fresh validated records count | Baseline 802 came from the production loader; no hand-seeding or freshness weakening; the 908-record shutdown store is a precondition, not a gate fact |
| One identity, one process at a time, no second router | Identity `2ec1012d` loaded before baseline and file mtime unchanged; one process for the window; no second router, reference router, or fixture dialer |
| Inbound promotions are real | Zero inbound NTCP2 promotions in budget or whole log; 143 post-budget lookups, two post-signal tunnel installs, and 115 outbound promotions excluded |
| Bounded and sanitized | Stopped at the budget, clean shutdown at 00:00:39Z, ports free, no live router; closure carries counts, times, 8-character prefixes, and booleans only |
| No advertisement or capability change | Committed trial file unchanged; exploration, routing table, bandwidth, and participation only in the uncommitted overlay; both `publish_bound_address` keys and `ssu2.advertise` stay false; `router.version` stays `0.9.62`; no `caps=f` |
| Blocked disposition with source-attributed stop | `blocked-integration-not-established`; missing prerequisite is external public-peer inbound NTCP2 dial demand inside the 30-minute budget; no local source defect proven and no identical replay or successor registered |

## Verification

Local, this working tree, 2026-12-14/15. Not CI. The workspace floor in
`AGENTS.md` was not run for this plan. No production Rust source changed in
Plan 603; the carrier tests cover Plan 602's fix. The live gate used the
committed trial file plus the overlay generated in `run-transit-603`
(routing table, exploration, bandwidth at 131072 B/s each way and share 100,
participation) and `--integration-gate store-independent` on the same data
directory.

| Command | Result |
| --- | --- |
| `cargo test --locked -p i2pr-netdb-persist --lib cache_loader -- --test-threads=1` | exit 0, 4 passed |
| `cargo test --locked -p i2pr-daemon --lib router_info_publication_task -- --test-threads=1` | exit 0, 1 passed |
| `cargo test --locked -p i2pr-daemon --test ntcp2_composed_publication_withhold -- --test-threads=1` | exit 0, 2 passed |
| `bash tests/integration/network-participation/run-transit-window.sh --self-test` | exit 0, `self-test: ok` |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` | exit 0, `public-join-transit-ntcp2 evidence: self-test ok` |
| `tests/integration/network-participation/run-transit-window.sh --binary ... --data-dir ... --trial docs/operations/public-trial/i2pr.toml --run-dir ... --integration-gate store-independent --gate-deadline 1800 --seconds 3600 --creator-public` | `FAILED: integration-not-established`, exit 1 |

The run's facts and times are read from the timestamped `window.log` after ANSI
stripping; the in-budget count stops at the baseline's own 30-minute horizon.

## Unblock audit

Plan 603 closes blocked at `blocked-integration-not-established`; it is not a
pass and claims no full integration gate, no unsolicited inbound NTCP2 transit
build, no accepted transit tunnel, no forwarded cell, and no transit-window
bandwidth claim. Historical Plan 592 (`blocked-exploration-slow`), Plan 595
(`blocked-integration-not-established`), Plan 602
(`blocked-integration-not-established`), and Plan 587 (`blocked-not-integrating`)
closures are unchanged. No successor is registered: the only failed fact is the
external inbound promotion floor, the local publication/install/inbound path is
proven and unchanged, and another identical window is refused by section 5.3
and the no-replay planning policy. A future plan needs a new source-grounded
causal delta or an external environment change, not a lowered gate. Plan 574
passed; Plan 577 stays blocked at `peer-test-not-confirmed`; Plans 598–601
await their external prerequisites; Plans 435, 493, and 494 keep their recorded
blockers.

## What this plan does not claim

No unsolicited inbound NTCP2 transit build, no accepted transit tunnel, no
forwarded cell, no transit-window bandwidth claim, no advertisement, and no
second router. The classed install and acknowledged publication are
preconditions and Plan 596/602 facts, not gate facts; the 908-record shutdown
store is a precondition for any future separate fresh start, not a gate fact.
Cache freshness, publication timing, all six gate thresholds, and the
30-minute budget are unchanged. No `caps=f`, no advertised surface, and
`router.version` remains `0.9.62`.
