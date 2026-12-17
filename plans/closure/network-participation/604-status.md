# Plan 604 closure — a starting peer test, the Charlie Bob selects, and the reachability letter the test earns

**Status: blocked — `blocked-peer-test-not-confirmed`.** Capability. ADR 0050.
The six-fact gate held on identity `2ec1012d` at 2026-12-17T13:06:43.787852Z
(after 1759 seconds of the 30-minute budget), but the three-party peer test
never confirmed: all ten starts in the process ended with no
`three_party_peer_test_outcome`, no `confirmed_external_installed`, and no
`public_ntcp2_address_installed reachable=true`. The first missing event is
Alice's Msg 4 signer lookup: Bob named a Charlie with no validated record in
the live Bootstrap store (`reason=no_charlie_record`), and the tree has no
bounded path from that Msg 4 to a RouterInfo lookup. No `R` was installed.
The driver crashed after the gate on a fixture bug; the fixture is repaired
in this plan and the hour was observed manually on the same process, with
0 forwarded cells.

- Plan: `plans/implementation/network-participation/604-peer-test-confirmation-and-reachable-capability.md`
- ADR: `docs/adr/0050-peer-test-confirmed-public-reachability.md`
- Evidence: none. A pass file requires the six gate facts, a post-gate
  accepted inbound NTCP2 build with one forwarded cell, and the sanitized
  `three_party_peer_test_started`, `three_party_peer_test_outcome`,
  `confirmed_external_installed` and `public_ntcp2_address_installed
  reachable=true` lines. The gate held; the peer test never confirmed and
  no cell was forwarded.
- Driver: `tests/integration/network-participation/run-transit-window.sh`
  with `--integration-gate store-independent --gate-deadline 1800 --seconds
  3600 --creator-public`
- Checker: `scripts/check-public-join-transit-ntcp2-evidence.sh`
- Identity: `2ec1012d`; `router.identity` mtime
  2026-12-08 16:24:23.307307330 +0000 was unchanged at shutdown
- Data directory: the public-trial directory on this workstation, 529
  fresh records at the baseline and 662 at clean shutdown
- Implementation commit: `1087424e` (the reconciliation commit carrying the
  Plan 604 source changes and ADR 0050)
- In-plan driver repair commit: `d182de24`
- Run directory: `run-transit-604` under the public-trial data directory;
  `window.log.clean` is 6,063 lines, `window.postgate.log.clean` is 20,996
  lines, and the raw `window.log` is 5,105,315 bytes

## What the run showed

The baseline line is at 2026-12-17T12:37:24.676051Z:
`netdb baseline captured after cache reload and reseed post_load_cache_count=529`.
The process logged `netdb cache loaded from disk cache_loaded_count=529` at
2026-12-17T12:37:24.669189Z and the identity line at
2026-12-17T12:37:09.876322Z (`router_prefix=2ec1012d`) before the baseline.
The 30-minute budget ended at 2026-12-17T13:07:24.676051Z.

| Gate fact (Plan §4.1) | Value | Result |
| --- | --- | --- |
| 1. identity loaded before baseline and file not replaced | `router_prefix=2ec1012d` at 12:37:09.876322Z; `router.identity` mtime unchanged at shutdown | held |
| 2. `post_load_cache_count` at least 500 | 529 at 12:37:24.676051Z (`cache_loaded_count=529` at 12:37:24.669189Z) | held |
| 3. exploratory tunnel installs at least 3 | 6 inside the budget; first at 12:37:30.250025Z, last at 12:57:30.606839Z | held |
| 4. exploratory DatabaseLookup sent at least 60 | 524 inside the budget; first at 12:37:30.711833Z, 60th at 12:42:28.462140Z, last at 13:07:23.553379Z | held |
| 5. routing table at least +5 over first post-baseline tick, first tick at least 40 | first tick 47 at 12:37:24.710791Z; +5 reached at 12:39:24.705635Z (53); maximum in budget 74 at 13:01:25.954375Z; last in-budget tick 74 at 13:06:26.077625Z (growth +27) | held |
| 6. inbound NTCP2 link promotions at least 5 | 5 inside the budget: 12:38:47.695445Z (`354668a1`), 12:52:24.310646Z (`d08196fa`), 12:53:41.850966Z (`3e403c9b`), 12:56:04.296208Z (`1ae97aec`), 13:06:43.787852Z (`54289a9c`) | held |

The publication tick installed the classed dual-transport record at
2026-12-17T12:37:24.756500Z:
`transition=public_ntcp2_address_installed branch=classed class_letter=N reachable=false`.
Two refreshes installed the same record without `R` at 13:16:25.930146Z
and 13:55:34.946961Z, also `branch=classed class_letter=N
reachable=false`. The six-fact gate therefore held in the 30-minute budget,
with the classed dual-transport NTCP2 address installed; the reachability
letter `R` was never added.

### The peer test, builds and forwarding

At 12:38:24.961639Z the driver logged `three_party_peer_test_started
role=alice address=declared_external`, so the declared-external endpoint
path now starts. The Msg 4 handler then refused the Bob-selected Charlie:
`transition=three_party_peer_test_refused reason=no_charlie_record role=alice`
at 12:38:25.211531Z (and again at 12:48:27.961300Z and at 12:58:29.573314Z
through 12:58:29.573790Z, five refusals for that start). The process logged
3 starts inside the budget, 10 starts in the whole process, 19 refusals in
the whole process (18 `no_charlie_record` and 1 `no_third_peer`), 0
`three_party_peer_test_outcome`, 0 `confirmed_external_installed`, and 0
`public_ntcp2_address_installed ... reachable=true`.

Inside the budget there were 5 accepted inbound transit builds:
12:38:47.817900Z (`354668a1`), 12:52:24.353496Z (`d08196fa`),
12:56:04.339747Z (`1ae97aec`), 12:59:33.991191Z (`369bfa9e`), and
13:06:43.897831Z (`54289a9c`). A sixth was accepted in the post-gate hour
at 13:56:59.216717Z (`534b9c2f`). Across the whole process there were
**0** `unsolicited transit tunnel data forwarded` lines.

### Driver crash, repair and manual post-gate hour

Immediately after printing `gate reached after 1759 seconds; the hour starts
now`, the driver crashed:
`tests/integration/network-participation/run-transit-window.sh: line 277: $2:
unbound variable`. The hour loop called `accept_lineno` and
`forward_lineno` without their required gate and peer arguments. The router
process (PID 685931) was left running; a bounded watcher monitored the same
single process through the hour and signalled it at 2026-12-17T14:06:53Z.
The post-gate hour on that process showed:

- 3 further inbound NTCP2 promotions: 13:49:19.412055Z (`ed18ba7b`),
  13:56:59.214012Z (`534b9c2f`), and 13:57:04.693991Z (`0b9a68ec`),
  making 8 in the whole process;
- 2 accepted builds after the gate line: 13:06:43.897831Z (`54289a9c`)
  and 13:56:59.216717Z (`534b9c2f`);
- 0 `unsolicited transit tunnel data forwarded` lines;
- 6 peer-test starts (13:08:30, 13:18:31, 13:28:31, 13:38:31, 13:48:31,
  13:58:31), 8 `no_charlie_record` refusals, 0 outcomes, 0
  `confirmed_external_installed`, and no reachable-true install.

The driver crash was an active-workstream fixture defect, repaired in this
plan by commit `d182de24`: the hour uses an explicit `gate_line` passed to
a shared `window_forward_creator` helper that calls `accept_lineno`,
`creator_prefix` and `forward_lineno` with their required arguments, and an
`EXIT` trap stops the child router if the driver exits unexpectedly. The
self-test covers the hour helper's pass, accept-without-forward,
forward-on-another-peer and pre-gate-accept cases. No production source
changed after the focused suite; `bash -n` and both self-tests passed after
the repair.

SIGTERM went out at 2026-12-17T14:06:53.758371Z:
`graceful shutdown: existing connections may close for up to 10 minutes; a
second signal stops now allowance_secs=600 transport_sessions=12`. The
allowance elapsed at 14:16:54.233353Z (`elapsed_secs=600
transport_sessions=6`), the store recorded
`integration_store_count=662` at 14:16:54.234608Z, and the process logged
`router shutdown cleanly`. TCP and UDP 17654 were free afterwards, no
router process remained, and the identity file mtime was unchanged. A
peer-test start at 14:08:32.816467Z occurred during the graceful-shutdown
drain and is excluded.

## Why the gate stopped

Fact 6 held, so the integration gate itself opened. The next required
evidence is a complete three-party exchange, and it stopped at Alice's Msg 4
signer lookup. `validated_signer`
(`crates/i2pr-daemon/src/peer_test_three_party.rs:1163-1170`) locks the live
`Bootstrap` store and calls `bootstrap.store().get(&RouterHash::from_bytes(...))`;
Bob's Msg 4 named a Charlie the store does not hold, so the handler logged
`reason=no_charlie_record` and returned without binding a Charlie or sending
Msg 6. The tree has no bounded RouterInfo resolution or deferred-Msg 4 path
for that case. Plan 604's other source changes are proven: the declared
external endpoint started the test (`address=declared_external`), the
classed dual record carried its bandwidth letter, and the reachability
machinery is present but has no fresh confirmation to mint `R` from. The
missing prerequisite is a bounded way to resolve the Bob-selected Charlie's
validated `RouterInfo`; a successor plan (Plan 611) is registered for it.

The post-gate hour would also have stopped at `no-tunnel-data` (0 forwarded
cells) independent of `no_charlie_record`. Transit forwarding remains
unproven: six accepted builds produced no forwarded cell. That is a second
missing later fact, not the first failed acceptance condition of the
gate-plus-hour evidence.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| WP1 declared-external endpoint ownership and typed refusal observability | Implemented in `1087424e`; runtime, transport, daemon driver and inspection tests passed; live log starts with `address=declared_external` and refuses with typed `no_charlie_record` |
| WP2 Bob-chosen Charlie with optional-Charlie table state | Implemented in `1087424e`; three-router and divergent-helper tests passed; live Msg 4 read the Bob-selected Charlie hash, found no validated record, and refused with `no_charlie_record` |
| WP3 evidence-gated `R` builder, single mint site, withdrawal and guard | Implemented in `1087424e`; netdb, runtime, publication-task and guard tests passed; live installs were `class_letter=N reachable=false` because no class-3 confirmation existed |
| WP4 verification and one bounded live gate | Focused suite 22/22 exit 0; preflight passed; one 30-minute store-independent gate ran; all six facts held; peer test never confirmed, so the plan closes blocked |
| Gate not lowered | Six facts, floors 500/3/60/5 and table 40+5, 30-minute budget, 10-minute exploration-idle stop and one-hour post-gate window unchanged; no threshold reduced and no budget extended |
| One identity, one process at a time, no second router | Identity `2ec1012d` loaded before baseline and mtime unchanged; one process ran; no second router, reference router, loopback fixture or fabricated peer |
| `R` earned, never configured, and never alone | `R` never appeared; live installs were `class_letter=N reachable=false`; `validate_options` still rejects caller `R`; `f` and `fR` lanes unchanged |
| Bounded and sanitized output | Counts, times, stable reason labels, booleans and 8-character prefixes only; no raw RouterInfo, host, key, nonce, endpoint or payload |
| No advertisement or capability change | Committed trial file unchanged; exploration, routing table, bandwidth and participation only in the uncommitted overlay; `router.version` stays `0.9.62`; no `caps=f`; support inventory advertised count stays zero |
| In-plan fixture repair | `d182de24`: transparent hour helper, child cleanup trap, and self-tests; no production source changed after the focused suite |
| Blocked disposition with source-attributed stop | `blocked-peer-test-not-confirmed`; first missing event is the Bob-selected Charlie's validated record; owner `peer_test_three_party.rs` Msg 4 handler; successor Plan 611; no pass evidence file claimed |

## Verification

Local, this working tree, 2026-12-17. Not CI. The workspace floor in
`AGENTS.md` was not run for this plan; the focused Plan §11 suite was run
before the live gate and the fixture repair was checked after it. The live
gate used the committed trial file plus the overlay generated in
`run-transit-604` (routing table, exploration, bandwidth at 131072 B/s each
way and share 100, participation) and `--integration-gate store-independent`
on the same data directory.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo test --locked -p i2pr-transport-ssu2 --lib peer_test -- --test-threads=1` | exit 0, 17 passed, 0 failed |
| `cargo test --locked -p i2pr-transport --lib reachability -- --test-threads=1` | exit 0, 20 passed, 0 failed |
| `cargo test --locked -p i2pr-runtime --lib peer_test -- --test-threads=1` | exit 0, 10 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib peer_test_three_party -- --test-threads=1` | exit 0, 1 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib i2pcontrol_inspection -- --test-threads=1` | exit 0, 30 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib router_i2np -- --test-threads=1` | exit 0, 45 passed, 1 ignored, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib router_info_publication_task -- --test-threads=1` | exit 0, 2 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test peer_test_address_under_test -- --test-threads=1` | exit 0, 2 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test -- --test-threads=1` | exit 0, 6 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_mesh -- --test-threads=1` | exit 0, 3 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_boundary -- --test-threads=1` | exit 0, 11 passed, 0 failed |
| `cargo test --locked -p i2pr-netdb --lib local -- --test-threads=1` | exit 0, 33 passed, 0 failed |
| `bash scripts/check-m12-floodfill-boundaries.sh` | exit 0, passed |
| `bash tests/integration/network-participation/run-transit-window.sh --self-test` | exit 0, `self-test: ok` |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` | exit 0, self-test ok |
| `python3 scripts/check-global-plan-number-uniqueness.py` | exit 0, passed |
| `python3 scripts/check-adr-number-uniqueness.py` | exit 0, passed |
| `python3 scripts/check-plan-registry-drift.py` | exit 0, ok (442 plan rows; 0 advertised support surfaces) |
| `python3 scripts/check-doc-paths.py` | exit 0, every documented path exists |
| `python3 scripts/check-comment-hygiene.py` | exit 0, clean |
| `python3 -m unittest discover -s tests/planning -p 'test_*.py'` | exit 0, 64 tests OK |
| `target/debug/i2pr reseed-anchors verify --config docs/operations/public-trial/i2pr.toml` | exit 0, 16 of 16 anchors admitted |
| `target/debug/i2pr check-config --config docs/operations/public-trial/i2pr.toml` | exit 0, valid, no state touched |
| `cargo build --locked -p i2pr-daemon --bin i2pr` | exit 0 |
| `bash tests/integration/network-participation/run-transit-window.sh --binary target/debug/i2pr --data-dir /home/sugarwookie/.local/share/i2pr-public-trial --trial docs/operations/public-trial/i2pr.toml --run-dir /home/sugarwookie/.local/share/i2pr-public-trial/run-transit-604 --integration-gate store-independent --gate-deadline 1800 --seconds 3600 --creator-public` | gate held at 1759 seconds; driver crashed on `$2: unbound variable`; exit non-zero |
| `bash -n tests/integration/network-participation/run-transit-window.sh` | exit 0 |
| `bash tests/integration/network-participation/run-transit-window.sh --self-test` (after repair) | exit 0, `self-test: ok` |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` (after repair) | exit 0, self-test ok |

The run's facts and times are read from the timestamped sanitized logs after
ANSI stripping; in-budget counts stop at the baseline's 30-minute horizon.
The post-gate hour facts come from the same process watched to 14:06:53Z,
with the shutdown allowance excluded.

## Unblock audit

Plan 604 closes blocked at `blocked-peer-test-not-confirmed`; it is not a
pass and claims no complete peer-test confirmation, no `R`, no accepted
transit tunnel, no forwarded cell, no transit-window bandwidth claim, and no
eepsite stream. Plan 611 is registered as the successor for a bounded
RouterInfo resolution of the Bob-selected Charlie (the first missing fact);
it must also preserve the unchanged gate and not claim forwarding or
streaming. The driver repair is committed in Plan 604 rather than a separate
plan because it was an active-workstream fixture defect. Plans 603, 602, 595,
592, 587 and 577 closures are unchanged; Plans 598–601 keep their external
prerequisites; Plans 435, 493 and 494 keep their recorded blockers. No
existing plan listed Plan 604 as a hard or interface dependency in a way
that becomes dependency-ready on this blocked result.

## Findings

- **High — the Bob-selected Charlie has no bounded resolution path.**
  Alice receives Bob's signed Msg 4 naming a Charlie absent from the
  validated store and immediately refuses `no_charlie_record`
  (`peer_test_three_party.rs:704-712`, `1163-1170`). The discovery spine
  already owns RouterInfo-kind lookups, but nothing enqueues a peer-test
  target for it and the driver does not defer the Msg 4. Successor: Plan
  611.
- **Medium — transit forwarding is still unproven.** Six accepted inbound
  transit builds produced zero `unsolicited transit tunnel data forwarded`
  lines; the post-gate hour has no forwarded cell. No local forwarding defect
  is attributed: no data arrived to forward.
- **Low — the Plan 604 driver left the live child orphaned on failure.**
  Fixed in `d182de24` with an `EXIT` trap and hour-helper self-tests.
- **Low — the full workspace floor was not run for this plan.** The focused
  Plan §11 suite passed; the workspace floor remains the routine handoff
  requirement for the tree.
- **Low — the reachability evidence gate and `R` withdrawal are exercised
  only by deterministic tests in this closure.** No live confirmation has
  reached the gate, so no live `caps=RN` transition has been observed.

## What this plan does not claim

No complete three-party peer-test confirmation, no confirmed external
address, no `R` publication, no `caps=RN`, no accepted transit tunnel
with forwarded data, no transit-window bandwidth claim, no eepsite stream,
no advertisement, and no second router. The classed install and three
refreshes are preconditions; the 662-record shutdown store is a precondition
for a future fresh start, not a gate fact. Cache freshness, publication
timing, all six gate thresholds, and the 30-minute budget are unchanged. No
`caps=f`, no advertised support surface, and `router.version` remains
`0.9.62`.
