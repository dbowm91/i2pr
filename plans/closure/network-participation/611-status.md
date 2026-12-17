# Plan 611 closure — resolve the Charlie Bob selects and defer Msg 4 inside the transport lifetime

**Status: blocked — `blocked-integration-not-established`.** Capability. ADR 0050.
One bounded 30-minute store-independent gate run starting
2026-12-17T18:35:18.604343Z with identity `2ec1012d` held five of the six
facts and failed the inbound NTCP2 promotion floor: the identity loaded before
the baseline and stayed unchanged, the fresh cache baseline was 662 (floor
500), 6 exploratory tunnels were installed, 294 exploratory lookups were sent,
and the routing table grew from 47 to 66 (floor 40 plus five). Inbound NTCP2
promotions inside the budget were 0 against a floor of 5; one promotion at
19:12:41.806604Z fell inside the retirement allowance and is excluded. The
classed dual-transport record installed at 18:35:18.686872Z
(`branch=classed class_letter=N reachable=false`); no `R` was earned.

The Plan 611 path itself ran as composed: 3 in-budget
`three_party_peer_test_started` lines, 3 `three_party_peer_test_deferred`
lines (`reason=charlie_lookup`) and 3 `three_party_peer_test_resolved`
lines (`reason=charlie_record`), each resolved about 2.5 seconds after its
deferral. There were 0 `three_party_peer_test_outcome` lines, 0
`confirmed_external_installed` lines, 0 reachable-true installs and 0
Charlie-path refusals; the one refusal was the initial `no_third_peer` at
18:35:18.659054Z. One inbound SSU2 build was accepted (`3dc37d4e`,
18:53:40.226553Z) and 0 `unsolicited transit tunnel data forwarded` lines
appeared. The driver ended the gate at the budget with
`FAILED: integration-not-established` (exit 1), no hour started and no transit
window opened.

- Plan: `plans/implementation/network-participation/611-resolve-the-charlie-bob-selects-and-defer-msg4.md`
- ADR: `docs/adr/0050-peer-test-confirmed-public-reachability.md`
- Evidence: none. A pass file requires the six gate facts, a confirmed
  peer-test outcome, a `reachable=true` install and a post-gate accepted
  inbound NTCP2 build with one forwarded cell. The gate stopped at fact 6 and
  the peer test never produced an outcome.
- Driver: `tests/integration/network-participation/run-transit-window.sh` with
  `--integration-gate store-independent --gate-deadline 1800 --seconds 3600 --creator-public`
- Checker: `scripts/check-public-join-transit-ntcp2-evidence.sh`
- Identity: `2ec1012d`; `router.identity` mtime
  2026-12-08 16:24:23.307307330 +0000 unchanged at shutdown
- Data directory: the public-trial directory on this workstation, 662 fresh
  records at the baseline and 774 at clean shutdown
- Commit: the commit that adds this record and the Plan 611 source, test and
  documentation changes. The live run used that working tree before the commit.
- Run directory: `run-transit-611` under the public-trial data directory;
  the raw `window.log` is 1,454,376 bytes and 6,029 lines after ANSI
  stripping; the driver's `window.log.clean` stopped refreshing at the
  shutdown start with 4,486 lines.

## What the run showed

The baseline line is at 2026-12-17T18:35:18.604343Z:
`netdb baseline captured after cache reload and reseed post_load_cache_count=662`.
The process logged `netdb cache loaded from disk cache_loaded_count=662` at
18:35:18.597320Z and the identity line at 18:35:02.653104Z
(`router_prefix=2ec1012d`) before the baseline. The 30-minute budget ended
at 2026-12-17T19:05:18.604343Z.

| Gate fact (section 4.1) | Value | Result |
| --- | --- | --- |
| 1. identity loaded before baseline and file not replaced | `router_prefix=2ec1012d` at 18:35:02.653104Z; `router.identity` mtime unchanged at shutdown | held |
| 2. `post_load_cache_count` at least 500 | 662 at 18:35:18.604343Z (`cache_loaded_count=662` at 18:35:18.597320Z) | held |
| 3. exploratory tunnel installs at least 3 | 6 inside the budget; first at 18:35:48.874937Z, last at 18:55:48.473670Z | held |
| 4. exploratory DatabaseLookup sent at least 60 | 294 inside the budget; first at 18:35:50.560470Z, 60th at 18:44:35.252946Z, last at 19:05:16.640795Z | held |
| 5. routing table at least +5 over the first post-baseline tick, first tick at least 40 | first tick 47 at 18:35:18.639875Z; +5 reached at 18:39:18.625627Z (52); maximum and last in-budget tick 66 (first at 18:59:18.626419Z, last at 19:04:18.626574Z; growth +19) | held |
| 6. inbound NTCP2 link promotions at least 5 | 0 inside the budget; 1 after the budget at 19:12:41.806604Z during the retirement allowance, excluded | failed (0 < 5) |

The publication tick installed the classed dual-transport record at
18:35:18.686872Z:
`transition=public_ntcp2_address_installed branch=classed class_letter=N reachable=false`.
No `confirmed_external_installed` line and no reachable-true install was
logged. The six-fact gate therefore failed on fact 6, before any post-gate hour
could start.

### The Plan 611 deferred path

| Event | In budget | Post-signal (excluded) |
| --- | --- | --- |
| `three_party_peer_test_started role=alice address=declared_external` | 3: 18:36:20.194752Z, 18:46:20.375544Z, 18:56:21.887847Z | 1: 19:06:23.663638Z |
| `three_party_peer_test_deferred reason=charlie_lookup` | 3: 18:36:20.391224Z, 18:46:20.640974Z, 18:56:22.141344Z | 1: 19:06:23.891059Z |
| `three_party_peer_test_resolved reason=charlie_record` | 3: 18:36:22.903927Z, 18:46:21.653470Z, 18:56:23.903540Z | 1: 19:06:25.403335Z |
| `three_party_peer_test_outcome` | 0 | 0 |

The one `three_party_peer_test_refused` line was
`reason=no_third_peer role=alice` at 18:35:18.659054Z, before the first
start. No `no_charlie_record`, `charlie_lookup_timeout`,
`charlie_lookup_capacity` or `charlie_signature` refusal was logged. The
requested-resolution queue and the deferred table therefore admitted all three
attempts, the bounded lookup returned a validated Charlie record each time, and
the shared completion path was reached each time; it still produced no terminal
peer-test outcome and no class-3 confirmation.

The single accepted transit build was
`unsolicited transit build accepted tier=ssu2-transit direction=inbound transport=ssu2 build_accepted=1 peer_hash_prefix=3dc37d4e`
at 18:53:40.226553Z. Across the log there were 0
`unsolicited transit tunnel data forwarded` lines.

### Shutdown and excluded events

The driver discovered the budget had expired after 19:05:18.604343Z and sent
the stop at 19:05:21.727474Z:
`graceful shutdown: existing connections may close for up to 10 minutes; a second signal stops now allowance_secs=600 transport_sessions=12`.
The allowance elapsed at 19:15:21.988724Z
(`transport_sessions=5 elapsed_secs=600`), the store recorded
`integration_store_count=774` at 19:15:21.991024Z, and the process logged
`router shutdown cleanly`. TCP and UDP 17654 were free afterwards, no router
process remained, and the identity file mtime was unchanged. The driver printed
`FAILED: integration-not-established` and exited 1.

All facts after the 19:05:18.604343Z budget, and after the 19:05:21.727474Z
graceful-shutdown marker, are excluded: the fourth peer-test start, deferral
and resolution (19:06:23.663638Z to 19:06:25.403335Z), the single inbound
NTCP2 promotion (19:12:41.806604Z), and the 600-second drain's additional
events. The in-budget counts above were recomputed from the raw log after ANSI
stripping against the log's own timestamps and the baseline's 30-minute cap;
the driver's echo at 19:02 (lookups 241) was an earlier intermediate value.
The final raw log contains 6,029 lines after ANSI stripping; the clean file
stopped updating when the stop began, so the shutdown facts were read from the
raw log.

## Why the gate stopped

The first missing gate fact is fact 6: inbound NTCP2 promotions inside the
budget were 0 below floor 5. The record was published classed with
`class_letter=N reachable=false`, the store and lookups were healthy, and one
further inbound promotion arrived during the retirement allowance and is
excluded. No local admission defect is proven for inbound NTCP2 promotion;
the source-attributed owner is external public-peer inbound dial demand inside
the budget (the same prerequisite recorded for Plans 602 and 603). The reachability
letter `R` remains governed by ADR 0050 and was not earned.

Independently, Plan 611's own evidence requires a confirmed three-party
outcome and a `reachable=true` install, and both are missing after three
in-budget resolutions with 0 outcomes. The source shows a concrete
send-observability gap, recorded as the High finding below and handed to
Plan 612: `complete_msg4` discards
`service.send_peer_test_out_of_session(...)` at
`crates/i2pr-daemon/src/peer_test_three_party.rs:1229`, so a refused or failed
staging still lets the driver log `resolved`; `resolve_target` at
`peer_test_three_party.rs:1368-1398` returns the first parsed SSU2
`RouterAddress` without matching the address family of a bound peer-test
socket, while the trial binds IPv4 only; and the runtime's pump logs a failed
`socket.send_to` only when `send.message_ids` is non-empty
(`crates/i2pr-runtime/src/ssu2_runtime.rs:10243` and :10302), which a
peer-test control datagram never carries. A family mismatch or a send failure
would therefore be invisible and would still leave 0 outcomes. That cause is
plausible but unconfirmed: no log line distinguishes a failed send from
Charlie's silence.

## Requirement-to-evidence matrix

| Requirement | Result |
| --- | --- |
| WP1 bounded requested-resolution queue (`MAX_REQUESTED_RESOLUTIONS = 8`), dedupe, requested-first priority, one resolution at a time, cleanup once | Implemented in this commit; `netdb_participation` 45/45, `netdb_discovery_live` 25/25 and `netdb_discovery_boundary` 25/25 passed; the live run logged 3 `charlie_record` resolutions from deferred requests and no capacity refusal. Priority over exploration and beside an in-flight exploration are deterministic-test evidence, not live lines |
| WP2 deferred signed Msg 4 inside the transport lifetime, validated signer, verify before ingest, shared completion | Implemented in this commit; `peer_test_three_party` 6/6, mesh 4/4, boundary 15/15 and `ssu2_three_party_peer_test` 6/6 passed. Live: 3 deferred, 3 resolved, 0 Charlie-path refusals, but 0 outcomes; no live completion confirmation or `R` |
| WP3 requested target started ahead of the exploration-in-flight gate; discovery spine passed into the pump and driver | Implemented and covered by the discovery and mesh tests; live lines show requested resolutions ran while the router explored, but the sanitized log does not order them against a specific in-flight exploration |
| WP4 one bounded live gate on the unchanged six facts, 30-minute budget and committed trial file | Run executed on identity `2ec1012d`; five of six facts held, inbound promotions 0 below 5, 0 outcomes, 0 forwarded cells; driver ended `FAILED: integration-not-established`; plan closes blocked |
| Gate not lowered | Six facts, floors 500/3/60/5 and table 40+5, 30-minute budget, 10-minute exploration-idle stop and one-hour post-gate window unchanged; no threshold reduced and no budget extended |
| Only validated records accepted | `validated_signer` reads only the live `Bootstrap` validated store; lookup ingestion uses the existing lookup-engine validation; Msg 4 signature is verified before ingestion. Live resolutions occurred only after a validated record appeared; no unvalidated record accepted |
| One identity, one process, one transport lifetime | Identity `2ec1012d` at 18:35:02.653104Z, mtime unchanged; one process ran; no second router, reference router, fixture or hand-seeded peer; deferred entries bounded by `THREE_PARTY_MAX_LIVE` and by `PEER_TEST_TIMEOUT_MS`; no new timer, task, socket, dependency or `unsafe` code |
| No wire, configuration or advertisement change | No SSU2 block, message, preimage or signature change; no new config key; `ssu2.peer_test` remains the single opt-in; the committed trial file is unchanged; `router.version` stays `0.9.62`; `caps=f` refused; no `R`, `caps=RN` or advertised surface |
| Bounded, sanitized output | Logs, counters and evidence carry counts, stable typed reasons, booleans and 8-character prefixes only; no raw RouterInfo, host, key, nonce, endpoint or payload is recorded |
| Documentation and handoff | `docs/architecture/i2pr-daemon.md` describes the requested queue, prioritized discovery cycle and peer-test deferral; no script, command or sanitized README fact changed, so `docs/architecture/tooling.md` and `docs/operations/public-trial/README.md` are unchanged |

## Verification

Local, this working tree, 2026-12-17. Not CI. The focused Plan section 11
suite was run before the live gate and again after the router stopped with the
final tree (including the late boundary probe additions); the live run used the
same binary. The workspace floor was not run for this plan (Low finding).

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo check --locked -p i2pr-daemon --lib` / `--all-targets` | exit 0 (earlier in the segment) |
| `cargo test --locked -p i2pr-daemon --lib netdb_participation -- --test-threads=1` | exit 0, 45 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib peer_test_three_party -- --test-threads=1` | exit 0, 6 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib i2pcontrol_inspection -- --test-threads=1` | exit 0, 30 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test -- --test-threads=1` | exit 0, 6 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_mesh -- --test-threads=1` | exit 0, 4 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_boundary -- --test-threads=1` | exit 0, 15 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test netdb_discovery_live -- --test-threads=1` | exit 0, 25 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test netdb_discovery_boundary -- --test-threads=1` | exit 0, 25 passed, 0 failed |
| `cargo test --locked -p i2pr-transport-ssu2 --lib peer_test -- --test-threads=1` | exit 0, 17 passed, 0 failed |
| `cargo test --locked -p i2pr-netdb --lib local -- --test-threads=1` | exit 0, 33 passed, 0 failed |
| `bash scripts/check-m12-floodfill-boundaries.sh` | exit 0, passed |
| `bash tests/integration/network-participation/run-transit-window.sh --self-test` | exit 0, `self-test: ok` |
| `bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test` | exit 0, self-test ok |
| `cargo build --locked -p i2pr-daemon --bin i2pr` | exit 0 before the live launch |
| live gate command (section 11, `run-transit-611`) | exit 1, `FAILED: integration-not-established` |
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
- Plan 604's closure and other historical records are untouched; Plan 611's
  successor is Plan 612.

## Security and contention

- One router process at a time on the public-trial data directory; the run
  bound TCP and UDP 17654, and both were free after shutdown.
- The requested queue is bounded at `MAX_REQUESTED_RESOLUTIONS = 8`; at most
  one RouterInfo-kind resolution runs at a time; a requested target may run
  beside an exploration because the spine keeps separate lookup state machines;
  pending Msg 4s are bounded by `THREE_PARTY_MAX_LIVE`, one per nonce, and
  expire with the transport entry's `PEER_TEST_TIMEOUT_MS`.
- No new task, timer, listener, socket, dependency or `unsafe` code; the
  driver's existing tick and the transport entry's deadline are the only
  cadence.
- No secret or raw peer material is logged: counters, stable reasons, booleans
  and 8-character prefixes only; the closure records no host, key, nonce,
  endpoint or payload.
- Only validated `RouterInfo` records and verified signatures feed the
  exchange; the deferred path never accepts a message-supplied signer or an
  unvalidated record.
- Post-signal peer-test activity occurred during the retirement allowance and
  is excluded; it is recorded below as a Low finding and handed to Plan 612's
  send-result check.

## Documentation and operational evidence

- `docs/architecture/i2pr-daemon.md`: updated with Plan 611's bounded requested
  queue, prioritized discovery cycle and deferred Msg 4 composition.
- `docs/architecture/tooling.md` and `docs/operations/public-trial/README.md`:
  unchanged, because no new script, command or sanitized README fact was added.
- Run artifacts (`run-transit-611`, its overlay and logs) stay uncommitted;
  the committed trial file is unchanged.
- No new ADR: ADR 0050's `R` gate and ADR 0049's NTCP2-first participation
  remain unchanged; the RouterInfo-kind lookup is Plan 513's closed contract.

## Known limitations

- No confirmed three-party peer-test outcome, no confirmed external address,
  no `R` / `caps=RN`, no accepted transit tunnel with forwarded data, no
  transit-window bandwidth claim and no eepsite stream (including `notbob.i2p`).
- The cause of the 0 outcomes is not proven: the logs cannot distinguish a
  failed out-of-session send from Charlie's silence. Plan 612 owns the causal
  correction and the next bounded gate.
- The full workspace floor was not run for this plan; focused Plan section 11
  commands, self-tests and planning checks are the local evidence. CI was not
  run.
- The driver's clean log stops refreshing when the stop starts; shutdown facts
  were read from the raw log after ANSI stripping, and all post-budget and
  post-signal events are excluded.

## Findings

- **High — the resolved Msg 4 can complete without an observable Msg 6 send.**
  Three in-budget deferrals resolved after validated Charlie records and were
  logged `three_party_peer_test_resolved`, yet 0 outcomes followed.
  `complete_msg4` discards `send_peer_test_out_of_session`'s result
  (`crates/i2pr-daemon/src/peer_test_three_party.rs:1229`);
  `resolve_target` (`:1368-1398`) takes the first SSU2 address without
  matching the bound socket's family, while the trial binds IPv4 only; and the
  pump's send-failure branch logs only for non-empty `message_ids`
  (`crates/i2pr-runtime/src/ssu2_runtime.rs:10243`, `:10302`), which a
  peer-test control datagram has none of. Owner: the three-party driver and
  the runtime out-of-session send path. Successor: Plan 612.
- **High — inbound NTCP2 promotions were 0 inside the budget (floor 5).** The
  six-fact gate stopped on fact 6; the one promotion at 19:12:41.806604Z
  arrived in the retirement allowance and is excluded. No local admission
  defect is proven; the source-attributed owner is external public-peer
  inbound dial demand inside the budget. Successor Plan 612 reruns the
  unchanged gate after the send fix.
- **Medium — transit forwarding remains unproven.** One inbound SSU2 build was
  accepted (`3dc37d4e`, 18:53:40.226553Z) and produced no
  `unsolicited transit tunnel data forwarded` line. No local forwarding defect
  is attributed: no tunnel-data event arrived to forward.
- **Low — peer-test activity continued after the graceful-shutdown marker.**
  The fourth start, deferral and resolution (19:06:23.663638Z,
  19:06:23.891059Z, 19:06:25.403335Z) ran during the 600-second retirement
  allowance; the gate excludes them. The unchecked completion result is the
  same source gap as the High finding, and Plan 612's send-result check will
  count the refusal instead of logging `resolved` when the runtime refuses
  the send.
- **Low — the full workspace floor was not run for this plan.** The focused
  section 11 suite, self-tests and planning checks were run locally; the
  handoff floor remains the routine requirement for the tree.
- **Low — no live evidence that a requested target displaces an
  exploration-named peer.** Priority is covered by deterministic tests; the
  sanitized live log does not order a requested start against an in-flight
  exploration.

## Unblock audit

Plan 611 closes blocked at `blocked-integration-not-established`; it is not a
pass and claims no complete peer-test confirmation, no confirmed external
address, no `R`, no accepted transit tunnel with forwarded data, no
transit-window bandwidth claim and no eepsite stream. Its successor Plan 612
is registered in the same subsystem immediately, under the same six-fact gate,
30-minute budget, committed trial file and ADR 0050, for the out-of-session
send-observability defect (the causal correction required before any unchanged
replay). Plan 604's closure, Plan 595/602/603 closures, and Plans 598–601's
external prerequisites are unchanged. Plans 435, 493 and 494 keep their
recorded blockers. No existing plan listed Plan 611 as a hard or interface
dependency that becomes dependency-ready on this blocked result; Plan 611's own
blocked closure does not unblock any plan.

## What this plan does not claim

No complete three-party peer-test confirmation, no confirmed external
address, no `R` publication, no `caps=RN`, no accepted transit tunnel with
forwarded data, no transit-window bandwidth claim, no eepsite stream and no
`notbob.i2p` retrieval, no advertisement, and no second router. The gate,
floors, budget, trial file and ADR 0050 are unchanged. No `caps=f` was set
and `router.version` remains `0.9.62`.
