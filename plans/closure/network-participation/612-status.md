# Plan 612 closure — make the peer test's out-of-session send observable and dialable

**Status: blocked — `blocked-integration-not-established`.** Capability. ADR 0050.
One bounded 30-minute store-independent gate run starting
2026-12-18T01:08:57.399098Z with identity `2ec1012d` held five of the six
facts and failed the inbound NTCP2 promotion floor: the identity loaded before
the baseline and stayed unchanged, the fresh cache baseline was 774 (floor
500), 6 exploratory tunnels were installed, the driver counted 479
exploratory lookups, and the routing table grew from 51 to 79 (floor 40 plus
five). Inbound NTCP2 promotions inside the budget were 0 against a floor of
5, and none arrived after the budget. The classed dual-transport record
installed at 01:08:57.489583Z (`branch=classed class_letter=N
reachable=false`); no `R` was earned.

The Plan 612 path itself ran as composed and its send path is observable:
3 in-budget `three_party_peer_test_started` lines, 3
`three_party_peer_test_deferred` lines (`reason=charlie_lookup`) and 3
`three_party_peer_test_resolved` lines (`reason=charlie_record`), each
resolved 1.5–4.4 seconds after its deferral. The resolved lines now fire only
after the runtime accepted the out-of-session Msg 6 send; 0
`three_party_peer_test_refused reason=charlie_send` lines and 0
`udp_peer_test_send_failed` lines appeared, so all three marked sends were
accepted. There were still 0 `three_party_peer_test_outcome` lines, 0
`confirmed_external_installed` lines, 0 reachable-true installs and 0
`unsolicited transit tunnel data forwarded` lines. The only in-budget
`three_party_peer_test_refused` line was the initial `reason=no_third_peer`
at 01:08:57.449589Z, before the first start. The driver ended the gate at
the budget with `FAILED: integration-not-established` (exit 1), no hour
started and no transit window opened.

- Plan: `plans/implementation/network-participation/612-make-the-peer-tests-out-of-session-send-observable.md`
- ADR: `docs/adr/0050-peer-test-confirmed-public-reachability.md`
- Evidence: none. A pass file requires the six gate facts, a confirmed
  peer-test outcome, a `reachable=true` install and a post-gate accepted
  inbound NTCP2 build with one forwarded cell. The gate stopped at fact 6 and
  the peer test never produced an outcome.
- Driver: `tests/integration/network-participation/run-transit-window.sh` with
  `--integration-gate store-independent --gate-deadline 1800 --seconds 3600 --creator-public`
- Checker: `scripts/check-public-join-transit-ntcp2-evidence.sh`
- Identity: `2ec1012d`; `router.identity` mtime
  2026-12-08 16:24:23.307307330 +0000 unchanged at shutdown (digest prefix
  `e948b7d0`)
- Data directory: the public-trial directory on this workstation, 774 fresh
  records at the baseline and 887 at clean shutdown
- Commit: the commit that adds this record and the Plan 612 source, test and
  documentation changes. The live run used that working tree before the
  commit.
- Run directory: `run-transit-612` under the public-trial data directory;
  the raw `window.log` is 1,484,729 bytes, and `window.log.clean` is
  772,247 bytes and 4,820 lines and stopped refreshing at the shutdown
  start.

## What the run showed

The baseline line is at 2026-12-18T01:08:57.399098Z:
`netdb baseline captured after cache reload and reseed post_load_cache_count=774`.
The process logged `netdb cache loaded from disk cache_loaded_count=774` at
01:08:57.392083Z and the identity line at 01:08:40.351914Z
(`router_prefix=2ec1012d`) before the baseline. The 30-minute budget ended
at 2026-12-18T01:38:57.399098Z.

| Gate fact (unchanged Plan 604 section 4.1 gate) | Value | Result |
| --- | --- | --- |
| 1. identity loaded before baseline and file not replaced | `router_prefix=2ec1012d` at 01:08:40.351914Z; `router.identity` mtime unchanged at shutdown | held |
| 2. `post_load_cache_count` at least 500 | 774 at 01:08:57.399098Z (`cache_loaded_count=774` at 01:08:57.392083Z) | held |
| 3. exploratory tunnel installs at least 3 | 6 inside the budget; first at 01:09:02.973750Z, last at 01:29:04.942564Z | held |
| 4. exploratory DatabaseLookup sent at least 60 | 479 by the driver's cutoff; first at 01:09:03.437257Z, 60th at 01:13:57.423409Z, last at 01:38:57.423539Z | held |
| 5. routing table at least +5 over first post-baseline tick, first tick at least 40 | first tick 51 at 01:08:57.436609Z; +5 reached at 01:11:57.485518Z (57); maximum and last 79 (last at 01:38:57.423229Z; growth +28) | held |
| 6. inbound NTCP2 link promotions at least 5 | 0 inside the budget; 0 in the whole process | failed (0 < 5) |

The driver compares whole-second timestamps, so the tick and lookup at
01:38:57.423Z fall on its 01:38:57Z budget boundary and are counted. A
strict millisecond cutoff at 01:38:57.399098Z would exclude that final
lookup (478, still at least 60) and that final tick (the table was already
79 at 01:37:59.833229Z). The gate holds either way.

The publication tick installed the classed dual-transport record at
01:08:57.489583Z:
`transition=public_ntcp2_address_installed branch=classed class_letter=N reachable=false`.
No `confirmed_external_installed` line and no reachable-true install was
logged. The reachability state moved twice: from `None` to
`ObservedUnconfirmed` at 01:08:57.494857Z with `supporting_classes=1`
(`local-configured-bind`), then from `ObservedUnconfirmed` to
`CandidateReachable` at 01:19:01.158263Z with `supporting_classes=2`
(`local-configured-bind,validated-path`). In both, `peer-test-result`
stayed in the missing classes along with
`authenticated-peer-observed-address` and `relay-firewalled-signal`. The
move came from the validated path, not from a peer-test result, so the
six-fact gate failed on fact 6 before any post-gate hour could start.

### The Plan 612 deferred and checked-send path

| Event | In budget | Post-signal (excluded) |
| --- | --- | --- |
| `three_party_peer_test_started role=alice address=declared_external` | 3: 01:09:57.487796Z, 01:19:58.532174Z, 01:29:58.991319Z | 1: 01:39:59.492015Z |
| `three_party_peer_test_deferred reason=charlie_lookup` | 3: 01:09:58.559365Z, 01:20:00.448629Z, 01:29:59.196092Z | 1: 01:39:59.813857Z |
| `three_party_peer_test_resolved reason=charlie_record` | 3: 01:10:00.798699Z, 01:20:01.956171Z, 01:30:03.583827Z | 0 |
| `three_party_peer_test_outcome` | 0 | 0 |

The three accepted out-of-session sends were accepted by the runtime: no
`three_party_peer_test_refused` line carries `reason=charlie_send`, and no
`udp_peer_test_send_failed` or `peer_test_send_failures` line appeared,
yet 0 `three_party_peer_test_outcome` lines followed. The one in-budget
`three_party_peer_test_refused` line was `reason=no_third_peer` at
01:08:57.449589Z, before the first start; no `no_charlie_record`,
`charlie_lookup_capacity`, `charlie_signature` or `no_dialable_target`
refusal appeared in budget. The requested-resolution queue and the deferred
table therefore admitted all three attempts, returned a validated Charlie
record each time, and the checked send path accepted each Msg 6, still
producing no terminal peer-test outcome and no class-3 confirmation.

During the post-signal retirement allowance the router started a fourth
exchange at 01:39:59.492015Z, deferred its Msg 4 at 01:39:59.813857Z and
refused the helper lookup at 01:40:09.437317Z with typed
`reason=charlie_lookup_timeout role=alice`, the bounded transport-lifetime
refusal. All three lines are after the budget and after the graceful-shutdown
marker and are excluded from gate evidence. The clean file stopped
refreshing when the stop began, so these post-signal lines and the shutdown
facts were read from the raw log after ANSI stripping, matched only on typed
transition lines.

### Builds and forwarding

Two unsolicited transit builds were accepted inside the budget: an inbound
NTCP2 build at 01:14:09.981917Z (`peer_hash_prefix=036983aa`) and an
inbound SSU2 build at 01:19:47.345757Z (`peer_hash_prefix=27648296`).
Across the whole log there were **0**
`unsolicited transit tunnel data forwarded` lines, so transit forwarding
remains unproven.

### Shutdown and excluded events

The driver discovered the budget had expired after 01:38:57.399098Z and sent
the stop at 01:39:05.442591Z:
`graceful shutdown: existing connections may close for up to 10 minutes; a second signal stops now allowance_secs=600 transport_sessions=12`.
The allowance elapsed at 01:49:08.735530Z (`transport_sessions=5
elapsed_secs=603`), the store recorded `integration_store_count=887` at
01:49:08.759445Z, and the process logged `runtime.service.stopped` at
01:49:08.748114Z and `router shutdown cleanly`. TCP and UDP 17654 were free
afterwards, no router process remained, and the identity file mtime and
digest prefix were unchanged.

All facts after the 01:38:57.399098Z budget, and all facts after the
01:39:05.442591Z graceful-shutdown marker, are excluded: the fourth
peer-test start and deferral (01:39:59.492015Z, 01:39:59.813857Z), the
`charlie_lookup_timeout` refusal at 01:40:09.437317Z, and the 600-second
drain's additional events.

## Why the gate stopped

The first missing gate fact is fact 6: inbound NTCP2 promotions inside the
budget were 0 below floor 5. No local admission defect is proven for inbound
NTCP2 promotion; the source-attributed owner is external public-peer inbound
dial demand inside the budget, the same prerequisite recorded for Plans 602,
603 and 611. The reachability letter `R` remains governed by ADR 0050 and
was not earned.

Independently, the peer test still produced 0 outcomes after three
runtime-accepted out-of-session Msg 6 sends. Plan 612's own defect is fixed
and observed live: the resolved lines fire only after an accepted send,
there were 0 `charlie_send` refusals and 0 send failures, and the family
matched target selection and checked send result are covered by the
deterministic suite. The remaining 0 outcomes and missing `R` are not
explained by any proven source defect; the cause is unconfirmed. A replay of
Plan 612 unchanged is refused; a successor would need its own scope and
evidence and is not registered by this closure.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| WP1 family-matched out-of-session target selection | Implemented and covered by `resolve_target_selects_the_bound_family_from_mixed_addresses`, `dialable_target_counts_every_missing_target`, `dialable_target_refuses_unusable_records`, boundary rule R15 and its inverted probe. Live: 3 in-budget starts `role=alice address=declared_external`, no `no_dialable_target` refusal |
| WP2 observable send result and pump failure | Implemented and covered by `msg6_refusal_is_counted_and_not_a_completion`, `refused_completed_send_keeps_the_pending_lookup`, boundary rule R16 and its inverted probe, and the runtime peer-test tests (unbound target family refused, bound family staged, shutdown refusal, full staging queue, pump failure without message ids). Live: 3 `resolved` lines only after accepted Msg 6 sends, 0 `charlie_send` refusals, 0 send failures; mesh same-family direct path pins 0 new refusal counters |
| WP3 post-signal honesty | Implemented and covered by the shutdown-refusal tests; the driver counts a refused send and never logs `resolved`. Live: the fourth exchange during the retirement allowance was refused `charlie_lookup_timeout` at 01:40:09.437317Z and excluded; no `resolved` line was logged for it; no new task or timer exists |
| WP4 deterministic tests, guards, docs and one live gate | Focused suite passed; managed-app floor passed; boundary rules R15–R17 with inverted probes and the mesh direct path passed; both architecture docs updated; one 30-minute store-independent gate ran, held five of six facts, and closed blocked |
| Gate not lowered | Six facts, floors 500/3/60/5 and table 40+5, 30-minute budget, 10-minute exploration-idle stop and one-hour post-gate window unchanged; no threshold reduced and no budget extended |
| Only validated records accepted | `validated_signer` reads only the live `Bootstrap` validated store; lookup ingestion uses the existing lookup-engine validation; Msg 4 signature is verified before ingestion; the three resolutions followed validated Charlie records and no unvalidated record was accepted |
| One identity, one process, one transport lifetime | Identity `2ec1012d` loaded before baseline with mtime and digest prefix unchanged; one process ran; no second router, reference router, fixture or hand-seeded peer; pending Msg 4s bounded by `THREE_PARTY_MAX_LIVE` and the transport entry's `PEER_TEST_TIMEOUT_MS`; no new timer, task, socket, dependency or `unsafe` code |
| No wire, configuration or advertisement change | No SSU2 block, message, preimage or signature change; no new config key; `ssu2.peer_test` remains the single opt-in; the committed trial file is unchanged; `router.version` stays `0.9.62`; `caps=f` refused; no `R`, `caps=RN` or advertised surface |
| Bounded, sanitized output | Logs, counters and evidence carry counts, stable typed reasons, booleans and 8-character prefixes only; no raw RouterInfo, host, key, nonce, endpoint or payload is recorded |
| Documentation and handoff | `docs/architecture/i2pr-daemon.md` records family-matched selection, checked/counted send refusal and accepted-send completion; `docs/architecture/i2pr-runtime.md` records pre-staging bound-family refusal and marked pump failure without message ids. No new script, command or sanitized README fact, so `docs/architecture/tooling.md` and `docs/operations/public-trial/README.md` are unchanged |
| Blocked disposition with source-attributed stop | `blocked-integration-not-established`; first missing gate fact is inbound NTCP2 promotions, owned by external public-peer inbound dial demand; 0 outcomes after 3 accepted sends has no proven source cause; no successor registered; no pass evidence file claimed |

## Verification

Local, this working tree, 2026-12-18. Not CI. The focused Plan section 10
suite was run before the live gate and again after the router stopped on the
same final tree; the live run used the final production tree. The full
workspace floor was not run for this plan (Low finding).

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 (re-run after the live gate) |
| managed-app pre-test floor: `cargo build --locked -p i2pr-app-fixture -p i2pr-apphost -p i2pr-appd` | exit 0 (earlier in this plan, before the live gate) |
| `cargo rustc --locked -p i2pr-app-fixture --bin i2pr-app-fixture -- -C target-feature=+crt-static` | exit 0 |
| `cp target/debug/i2pr-app-fixture target/debug/i2pr-app-fixture-secured` | exit 0 |
| `cargo build --locked -p i2pr-app-fixture --bin i2pr-app-fixture` | exit 0 |
| `cargo test --locked -p i2pr-daemon --lib peer_test_three_party -- --test-threads=1` | exit 0, 11 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib netdb_participation -- --test-threads=1` | exit 0, 45 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib i2pcontrol_inspection -- --test-threads=1` | exit 0, 30 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test -- --test-threads=1` | exit 0, 6 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_mesh -- --test-threads=1` | exit 0, 4 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_boundary -- --test-threads=1` | exit 0, 18 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test netdb_discovery_live -- --test-threads=1` | exit 0, 25 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test netdb_discovery_boundary -- --test-threads=1` | exit 0, 25 passed, 0 failed |
| `cargo test --locked -p i2pr-transport-ssu2 --lib peer_test -- --test-threads=1` | exit 0, 17 passed, 0 failed |
| `cargo test --locked -p i2pr-runtime --lib peer_test -- --test-threads=1` | exit 0, 15 passed, 0 failed (5 new tests) |
| `cargo test --locked -p i2pr-netdb --lib local -- --test-threads=1` | exit 0, 33 passed, 0 failed |
| `cargo build --locked -p i2pr-daemon --bin i2pr` | exit 0 before the live launch |
| live gate command (section 10, `run-transit-612`) | exit 1, `FAILED: integration-not-established` |
| `bash scripts/check-m12-floodfill-boundaries.sh` | exit 0, passed |
| `bash tests/integration/network-participation/run-transit-window.sh --self-test` | exit 0, `self-test: ok` |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` | exit 0, self-test ok |
| `python3 scripts/check-global-plan-number-uniqueness.py` | exit 0, passed |
| `python3 scripts/check-adr-number-uniqueness.py` | exit 0, passed |
| `python3 scripts/check-plan-registry-drift.py` | exit 0, `ok (444 plan rows; support surfaces 144: 0 advertised, 135 not advertised, 9 unmarked)` |
| `python3 scripts/check-doc-paths.py` | exit 0, every documented path exists |
| `python3 scripts/check-comment-hygiene.py` | exit 0, clean |
| `python3 -m unittest discover -s tests/planning -p 'test_*.py'` | exit 0, 64 tests OK |
| `git diff --check` | exit 0 |

## Migration and compatibility

- No SSU2 peer-test block, message, preimage, signature or wire type changed;
  the seven-message exchange stays wire-compatible with the existing codec.
- No configuration schema change: the committed trial file is unchanged and
  `ssu2.peer_test` remains the single opt-in. The uncommitted overlay stays
  routing table, exploration, bandwidth and participation only.
- No dependency change: `Cargo.toml` and `Cargo.lock` are unchanged.
- The ordinary public RouterInfo still gains `R` only under ADR 0050's fresh
  class-3 confirmation of the exact published external endpoint plus the
  derived bandwidth class; the live install carried `class_letter=N
  reachable=false`, so no `R` or `caps=RN` was published.
- Plan 611's closure, Plan 604's closure and all other historical records
  are untouched; this closure is Plan 612's authoritative record. Support
  inventory advertised count stays zero; no surface is promoted.

## Security and contention

- One router process at a time on the public-trial data directory; the run
  bound TCP and UDP 17654, and both were free after shutdown.
- The requested queue is bounded at `MAX_REQUESTED_RESOLUTIONS = 8`; at most
  one RouterInfo-kind resolution runs at a time; a requested target may run
  beside an exploration because the spine keeps separate lookup state
  machines; pending Msg 4s are bounded by `THREE_PARTY_MAX_LIVE`, one per
  nonce, and expire with the transport entry's `PEER_TEST_TIMEOUT_MS`.
- No new task, timer, listener, socket, dependency or `unsafe` code; the
  driver's existing tick and the transport entry's deadline are the only
  cadence.
- No secret or raw peer material is logged: counters, stable reasons,
  booleans and 8-character prefixes only; the closure records no host, key,
  nonce, endpoint or payload.
- Only validated `RouterInfo` records and verified signatures feed the
  exchange; the deferred path never accepts a message-supplied signer or an
  unvalidated record.
- Post-signal peer-test activity occurred during the retirement allowance and
  is excluded; it is recorded below as a Low finding.

## Documentation and operational evidence

- `docs/architecture/i2pr-daemon.md`: updated with Plan 612's family-matched
  target selection, checked and counted send refusal, accepted-send
  completion and pending-entry retention.
- `docs/architecture/i2pr-runtime.md`: updated with pre-staging bound-family
  refusal and marked pump failure counting/logging without requiring I2NP
  message ids; non-peer-test datagrams are unchanged.
- `docs/architecture/tooling.md` and `docs/operations/public-trial/README.md`:
  unchanged, because no new script, command or sanitized README fact was added.
- Run artifacts (`run-transit-612`, its overlay and logs) stay uncommitted;
  the committed trial file is unchanged.
- No new ADR: ADR 0050's `R` gate and ADR 0049's NTCP2-first participation
  remain unchanged; the RouterInfo-kind lookup is Plan 513's closed contract.

## Known limitations

- No confirmed three-party peer-test outcome, no confirmed external address,
  no `R` / `caps=RN`, no accepted transit tunnel with forwarded data, no
  transit-window bandwidth claim and no eepsite stream (including
  `notbob.i2p`).
- The cause of the 0 outcomes is not proven: the live log now shows the
  runtime accepted all three sends (no `charlie_send` refusal; resolved
  logged only on an accepted send) yet no outcome followed.
- Inbound NTCP2 promotions were 0 in the whole process; the missing
  prerequisite is external public-peer inbound NTCP2 dial demand.
- The full workspace floor was not run for this plan; focused Plan section 10
  commands, managed-app floor, self-tests and planning checks are the local
  evidence. CI was not run.
- The clean log stops refreshing when the stop starts; shutdown and
  post-signal facts were read from the raw log after ANSI stripping, and all
  post-budget and post-signal events are excluded.
- The driver's budget cutoff is whole-second: a strict millisecond cutoff
  would exclude the final lookup at 01:38:57.423539Z (478 vs 479); both are
  above 60 and the table is 79 either way.

## Findings

- **High — inbound NTCP2 promotions were 0 inside the budget (floor 5).**
  The six-fact gate stopped on fact 6. No local admission defect is proven;
  the source-attributed owner is external public-peer inbound dial demand
  inside the budget. The gate is not replayed unchanged.
- **High — no peer-test outcome or `R` followed accepted Msg 6 sends.**
  The live log shows all three in-budget exchanges deferred on
  `charlie_lookup`, received validated Charlie records, and logged
  `resolved reason=charlie_record` only after an accepted out-of-session
  Msg 6 send (0 `charlie_send` refusals, 0 send failures); still 0
  `three_party_peer_test_outcome`, 0 `confirmed_external_installed` and no
  `R`. Plan 612's send-observability defect is fixed and observed live; the
  remaining outcome gap has no proven source cause. A separate successor
  would be needed if pursued; Plan 612 is not replayed unchanged.
- **Medium — transit forwarding remains unproven.** Two accepted inbound
  builds inside the budget (NTCP2 `036983aa` at 01:14:09.981917Z; SSU2
  `27648296` at 01:19:47.345757Z) produced 0 `unsolicited transit tunnel
  data forwarded` lines. No local forwarding defect is attributed: no
  tunnel-data event arrived to forward.
- **Low — a fourth peer test ran during the retirement allowance.** It
  started at 01:39:59.492015Z, deferred at 01:39:59.813857Z and refused
  `charlie_lookup_timeout` at 01:40:09.437317Z; the gate excludes it.
  The refusal is the existing bounded transport-lifetime timeout, typed and
  counted.
- **Low — the full workspace floor was not run for this plan.** Focused
  section 10 commands, managed-app floor, self-tests and planning checks are
  the local evidence.
- **Low — the driver's cutoff uses whole-second timestamps.** A strict
  millisecond cutoff would exclude the final lookup (478 vs 479) and final
  tick; both above their floors; no effect on the gate.

## Unblock audit

Plan 612 closes blocked at `blocked-integration-not-established`; it is not
a pass and claims no complete peer-test confirmation, no confirmed external
address, no `R`, no accepted transit tunnel with forwarded data, no
transit-window bandwidth claim and no eepsite stream. No registered plan
lists Plan 612 as a hard or interface dependency that becomes
dependency-ready on this blocked result: Plans 593–597 are passed; Plans
598–601 keep their external prerequisites; Plans 611 and 604 keep their
recorded closures; Plans 435, 493 and 494 keep their blockers. The Plan 612
send-observability defect is fixed and observed live; the still-missing
peer-test outcome and the recurring inbound NTCP2 promotion shortfall are
recorded with their precise unresolved gaps rather than given an unchanged
successor plan. No corrective successor is registered by this closure.

## What this plan does not claim

No complete three-party peer-test confirmation, no confirmed external
address, no `R` publication, no `caps=RN`, no accepted transit tunnel with
forwarded data, no transit-window bandwidth claim, no eepsite stream, no
`notbob.i2p` retrieval, no advertisement and no second router. The gate,
floors, budget, trial file and ADR 0050 are unchanged. No `caps=f` was set
and `router.version` remains `0.9.62`.
