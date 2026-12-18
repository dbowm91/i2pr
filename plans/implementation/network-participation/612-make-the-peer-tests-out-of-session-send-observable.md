# Plan 612 — make the peer test's out-of-session send observable and dialable

**Status:** blocked — `blocked-integration-not-established`. **Closure:** `plans/closure/network-participation/612-status.md`.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-17.
**Depends on:** Plan 611 is blocked at `blocked-integration-not-established`, and its closure is authoritative for the 2026-12-17 run. Plan 513 passed (the live NetDB discovery spine), Plan 550's closure records the production three-party peer test, Plan 604's blocked closure and the 595/602/603 closures are not edited, and ADR 0050 is the forward authority for the reachability letter `R`. Plans 574 and 576 passed; Plans 598–601 await their external prerequisites; Plans 435, 493 and 494 keep their recorded blockers.
**Posture:** Public I2P. One process at a time on the public-trial data directory; no second router, reference router, or fixture.

## 1. Objective

On the unchanged public-trial identity `2ec1012d`, finish the Plan 611 flow
so a resolved Msg 4 cannot report a completion that never reached the wire.
After the signed Msg 4's Charlie record is validated, choose an SSU2
`RouterAddress` whose address family matches a bound peer-test socket,
accept the runtime's out-of-session send result as the only condition for
logging `resolved` and counting completion, and count a typed refusal when
the runtime cannot stage or send the datagram. A failed send must never be
reported as a resolved exchange, and a target family this router cannot bind
must never be selected. Then run one bounded live gate on the **unchanged**
six-fact gate and 30-minute budget: pass only with the six facts, a confirmed
peer-test outcome and `R` transition, and one post-gate forwarded cell, or
close blocked naming the first missing fact and source-attributed owner. No
wire-format change, no unvalidated record acceptance, no lowered threshold,
no second router, no seeded store and no advertisement.

## 2. Why ready

Plan 611's live run on 2026-12-17 deferred and resolved all three in-budget
peer tests after validated Charlie records arrived, but produced 0 outcomes,
0 `confirmed_external_installed` lines and no `R`. The tree already has
the pieces the correction needs:

1. **The deferred path is proven to reach completion.** Three
   `three_party_peer_test_deferred reason=charlie_lookup` lines were followed
   about 2.5 seconds later by three
   `three_party_peer_test_resolved reason=charlie_record` lines, using the
   requested-resolution queue (`MAX_REQUESTED_RESOLUTIONS = 8`), the
   existing RouterInfo-kind lookup and the live validated store. The missing
   step is after resolution, not in the lookup.
2. **The completion helper discards the send result.**
   `complete_msg4` calls
   `service.send_peer_test_out_of_session(target, &intro, block6)` and
   ignores its `Result` at
   `crates/i2pr-daemon/src/peer_test_three_party.rs:1229`, then increments
   the completion bookkeeping and lets the caller remove the pending entry.
   `send_peer_test_out_of_session` returns a typed error for a refused
   shutdown, a non-peer-test block, an invalid target or a full staging queue
   (`crates/i2pr-runtime/src/ssu2_runtime.rs:9895-9936`), so a refusal there
   is invisible and still reads as `resolved`.
3. **The target selection ignores the bound family.**
   `resolve_target` (`peer_test_three_party.rs:1368-1398`) returns the
   first SSU2 `RouterAddress` with a parseable host, port and intro key.
   `Ssu2RouterAddress::family()` already reports IPv4/IPv6
   (`crates/i2pr-transport-ssu2/src/address.rs:716`) and
   `Ssu2RuntimeService::bound_peer_test_endpoint(family)` reports whether a
   socket family is bound (`ssu2_runtime.rs:9971`, backing
   `bound_endpoint` at `:3808`). The public trial binds IPv4 only, so a
   Charlie record that lists an IPv6 SSU2 address first selects a target the
   IPv4 socket cannot reach; `send_to` fails on family mismatch.
4. **A failed socket send is silent for a peer-test datagram.** The pump
   sends at `ssu2_runtime.rs:10243` and its failure branch logs or records
   an observer event only when `!send.message_ids.is_empty()`
   (`:10302`). A peer-test control datagram carries no I2NP message ids, so
   a failed `send_to` changes no counter and emits no line. That means the
   live log cannot distinguish `resolved` with a failed send from Charlie's
   silence, which is why the family/send cause is plausible but unconfirmed.
5. **No protocol change is needed.** The seven-message exchange, preimage,
   signatures, Msg 4 verification, ingestion, requested queue and transport
   `10-second` lifetime stay unchanged; the work is target selection and
   observable send outcome inside the existing driver and pump tick.

## 3. Current implementation evidence

- `plans/closure/network-participation/611-status.md` — five of six gate
  facts held, 0 inbound promotions below 5, 3 deferrals and 3 resolutions,
  0 outcomes, 1 accepted SSU2 build and 0 forwarded cells, clean shutdown
  with 774 records.
- `crates/i2pr-daemon/src/peer_test_three_party.rs` — `resolve_target`
  (`:1368`), `complete_msg4` (`:1146`, discarded send at `:1229`),
  `answer_observation` (`:1026`), `drive_once` (`:311`), the
  requested queue and `pending_charlie` (`:157-173`, `:1080-1136`).
- `crates/i2pr-runtime/src/ssu2_runtime.rs` — `send_peer_test_out_of_session`
  (`:9895`), the shutdown refusal (`:9904`), the target check (`:9910`),
  the staging call (`:9928`), the pump send (`:10243`), and the
  message-id-gated failure branch (`:10296-10302`).
- `crates/i2pr-transport-ssu2/src/address.rs` — `Ssu2RouterAddress::host`,
  `port`, `intro_key` and `family` (`:704-718`), and
  `Ssu2Endpoint::family` (`:467`).
- `crates/i2pr-daemon/src/ssu2_pump.rs` — the existing group tick and
  three-party drive (`:810-850`); `ssu2_enabled_setup.rs` — the
  discovery spine handoff (`:470`).
- `crates/i2pr-transport-ssu2/src/peer_test.rs` — `PEER_TEST_TIMEOUT_MS`
  and the peer-test table's own lifetime.
- Tests: `crates/i2pr-daemon/tests/ssu2_three_party_peer_test.rs`,
  `ssu2_three_party_peer_test_mesh.rs`,
  `ssu2_three_party_peer_test_boundary.rs`, and the daemon's
  `peer_test_three_party` unit tests.

## 4. Invariants

1. **The gate is not lowered.** The six facts, floors 500/3/60/5 and table
   40+5, the 30-minute budget, the 10-minute exploration-idle stop and the
   one-hour post-gate window stay exactly as Plan 604 defined them. No
   threshold is reduced and no budget is extended.
2. **Only validated records are accepted.** The peer test resolves Charlie's
   key only from the live `Bootstrap` validated store; the lookup answer is
   inserted only through the existing lookup-engine validation and
   `store_mut`; the Msg 4 signature is verified under the resolved Charlie
   key before ingestion.
3. **One resolution at a time, bounded.** The spine keeps at most one active
   RouterInfo-kind lookup and a requested-resolution queue bounded at
   `MAX_REQUESTED_RESOLUTIONS = 8`; the driver keeps one pending Msg 4 per
   live nonce, bounded by `THREE_PARTY_MAX_LIVE`; a full queue or table
   refuses with a typed counted reason and expires on the existing clock.
4. **The transport lifetime owns the exchange.** A deferred Msg 4 is
   re-ingested only before the transport peer-test entry's
   `PEER_TEST_TIMEOUT_MS` expires; the driver adds no timer, no task, no
   socket and no second table.
5. **No second router and no fabricated peer.** Helpers come only from the
   router's own public sessions and validated NetDB records. No second
   router, reference router, loopback fixture, hand-seeded record or fake
   peer is introduced; the committed trial file stays unchanged.
6. **No wire or advertisement change.** No SSU2 block, message, preimage or
   signature changes. No configuration key is added; `ssu2.peer_test`
   remains the single opt-in. No `caps=f`, no advertisement, and
   `router.version` stays `0.9.62`; `R` remains governed solely by
   ADR 0050's fresh class-3 confirmation of the exact published external
   endpoint plus the derived bandwidth class (`caps=RN`, never `R` alone).
7. **Privacy, bounds and dependency direction.** Logs, counters and evidence
   carry counts, stable typed reasons, booleans and 8-character prefixes
   only; no raw RouterInfo, host, key, nonce, endpoint or payload. No new
   dependency, `unsafe` code, unbounded queue, listener, task or timer is
   added. The daemon still owns the runtime call; the runtime never learns
   the NetDB.
8. **A send is observable.** An out-of-session peer-test block is counted
   as sent only after the runtime accepted it for transmission; a refused
   staging or failed socket send is a typed counted refusal, never
   `resolved` and never a completion. Target selection must use an SSU2
   address whose family has a bound peer-test socket, and must skip rather
   than send to any address family this router cannot use.

## 5. Scope

### 5.1 In scope

- **WP1 — family-matched target selection.** In
  `peer_test_three_party.rs`, select the Charlie/Alice out-of-session
  target from an SSU2 `RouterAddress` whose `family()` has a bound
  peer-test endpoint (`bound_peer_test_endpoint`), skip addresses with a
  mismatched or unbound family, and count a typed refusal when none matches
  (`refused_charlie_target` / stable `no_dialable_target` reason). Use
  the same selection in `complete_msg4` and `answer_observation`.
- **WP2 — observable send result.** In `complete_msg4`, check
  `send_peer_test_out_of_session`; only a successful return counts the
  completion and logs `three_party_peer_test_resolved`; on error count a
  typed `refused_charlie_send` and log a stable
  `three_party_peer_test_refused reason=charlie_send` with no raw values.
  In `ssu2_runtime.rs`, validate that the target family has a bound
  endpoint before staging (typed error), preserve the existing staging
  refusals, and make the pump's failed `send_to` observable for a
  peer-test datagram by counting and logging a stable reason without
  requiring I2NP `message_ids`. The driver's completion bookkeeping and
  pending cleanup must reflect the accepted send, not merely the verified
  Msg 4.
- **WP3 — post-signal honesty.** Once the runtime refuses an out-of-session
  send because shutdown was requested, the driver counts that refusal and
  does not log `resolved` or count completion. No new shutdown task,
  timer or polling loop is added; use the existing runtime refusal and the
  existing tick. Post-signal lines stay excluded from gate evidence.
- **WP4 — deterministic tests, guards, docs and one live gate.** Unit
  tests for both address families, mixed-family records, missing bound
  families, refused staging/send, shutdown refusal, pending cleanup and
  unchanged direct known-Charlie path; mesh tests for the same-family
  Charlie; inverted-probe boundary guards for target selection, send-result
  handling and pump failure observability; architecture updates; and one
  bounded live gate on identity `2ec1012d` with the unchanged gate,
  budget and trial file.

### 5.2 Out of scope

- Changing the seven-message peer-test exchange, preimage, signatures,
  role gates or the transport `10-second` lifetime.
- Replacing the discovery spine, its validation rules or the Plan 611
  requested queue; changing lookup selection.
- Changing ADR 0050's evidence gate, the bandwidth class, `caps=f`,
  `router.version`, the loopback `fR` lane or any support-inventory
  advertisement.
- Lowering any gate threshold, extending the budget, seeding fresh records,
  adding a second router or fixture, or claiming transit forwarding or an
  eepsite stream without their own observed lines.
- Editing historical closure records, Plan 611's closure, or Plans 598–601's
  external prerequisites.

## 6. Production changes

### 6.1 `crates/i2pr-daemon/src/peer_test_three_party.rs`

- Add a family argument to the out-of-session route selection (or a small
  helper used by `resolve_target`) so an SSU2 `RouterAddress` is chosen
  only when its `family()` has a bound peer-test endpoint through
  `Ssu2RuntimeService::bound_peer_test_endpoint`. Skip mismatched family
  addresses and count a typed refusal when no candidate matches; never log
  the address or hash.
- Use the matching family for Alice's Msg 6 (the entry's tested endpoint
  family) and for Charlie's Msgs 5/7 (the observed source family). Keep
  the helper read-only over the validated store and never hold the NetDB
  lock across a runtime call.
- In `complete_msg4`, replace the discarded send result with a checked
  result: a runtime refusal or send failure increments
  `refused_charlie_send`, logs `three_party_peer_test_refused` with
  `reason=charlie_send` and `role=alice`, and does not log
  `three_party_peer_test_resolved`, count completion or report success.
  Only an accepted send completes and removes `PendingCharlie`.
- `answer_observation` keeps its existing counted refusal on a failed
  send, using the family-matched target.
- Keep the existing queue, pending table and counters bounded; add only
  counters, never a timer, task or socket.

### 6.2 `crates/i2pr-runtime/src/ssu2_runtime.rs`

- In `send_peer_test_out_of_session`, reject a target whose family has no
  bound peer-test endpoint with the existing typed target error before
  staging; keep the shutdown refusal and all existing staging limits
  unchanged.
- In the pump's send path, ensure a failed `socket.send_to` for a
  peer-test control datagram is counted and logged with a stable reason
  even though its `message_ids` is empty. Do not add a payload, a peer
  identity or a per-datagram log for a non-peer-test datagram.
- No new task, timer, socket, dependency or `unsafe` code; the existing
  pump tick and staging queue remain the only cadence and bound.

### 6.3 Tests, guards and docs

- Update `peer_test_three_party` unit tests, the mesh test, the runtime
  peer-test tests and the boundary guard (new rules for family selection,
  checked send result and observable pump failure, with inverted probes).
- Update `docs/architecture/i2pr-daemon.md` and, where they describe the
  out-of-session send, `docs/architecture/i2pr-runtime.md`; do not mirror
  plan state outside `plans/`.
- No new script or command, so `docs/architecture/tooling.md` and
  `docs/operations/public-trial/README.md` stay unchanged unless a new
  sanitized fact is added.

## 7. Failure, cancellation and restart

- **Failure.** A target with no matching bound family, a refused staging
  call, a failed socket send or a shutdown refusal is a typed counted
  refusal; no `resolved` line, completion count or false external-endpoint
  install. A pending Msg 4 still expires with the transport entry and
  counts `refused_charlie_lookup_timeout`.
- **Cancellation.** The transport table's lifetime and the runtime's
  shutdown refusal end the exchange; the existing driver tick processes no
  new exchange after its token is cancelled. The service's retirement
  allowance is not extended, and any post-signal line stays excluded.
- **Restart.** The identity and data directory are reused; a restart is a
  new run with its own baseline. The identity file is never replaced, and
  a changed identity fails preflight closed.
- **Contention.** One router process at a time; TCP and UDP 17654 are free
  before launch. One RouterInfo-kind resolution runs at a time; a requested
  Charlie resolution may run beside an exploration; a full requested queue
  or full pending table refuses with a typed reason; the driver never
  blocks, sleeps or queues without bound.

## 8. Compatibility and migration

- No SSU2 peer-test block, message, preimage, signature or wire type
  changes; the seven-message exchange remains wire-compatible with the
  existing codec and pinned references.
- No configuration schema change; the committed trial file stays unchanged
  and `ssu2.peer_test` remains the single opt-in. The uncommitted overlay
  stays routing table, exploration, bandwidth and participation only.
- No new dependency; `Cargo.toml` and `Cargo.lock` are unchanged.
- The ordinary public RouterInfo still gains `R` only under ADR 0050's
  evidence gate (a fresh class-3 confirmation of the exact published
  external endpoint plus the derived bandwidth class) and loses it on
  withdrawal; no stock reader or codec changes.
- Plan 611's closure, Plan 604's closure and all historical closures are
  untouched; Plan 612 is the forward successor. Support inventory
  advertised count stays zero; no surface is promoted.

## 9. Required tests

- **Family selection:** an IPv4-bound service selects an IPv4 SSU2 address
  when a record lists IPv6 first; an IPv6-bound service does the converse;
  a record with only a mismatched family is skipped and counted; a record
  with no SSU2 address, missing host/port/intro or unparseable bytes still
  refuses; the direct known-Charlie path is unchanged.
- **Send observability:** `complete_msg4` logs `resolved` and counts
  completion only on an accepted send; a runtime `Err` (staging full,
  shutdown, invalid target, missing bound family) counts
  `refused_charlie_send`, logs the stable refusal and does not log
  `resolved`; `answer_observation` keeps a counted refusal; the pump
  counts/logs a failed `send_to` for a peer-test datagram with empty
  `message_ids`; no raw hash, endpoint, host, key or payload is logged.
- **Shutdown:** a send refused by shutdown does not report completion;
  pending entries expire on the existing timer clock; no new task or timer
  exists; the gate excludes post-signal lines.
- **Mesh:** a same-family Charlie record completes the exchange and records
  the confirmed outcome; the no-record, divergent-helper and three-router
  cases remain green.
- **Boundary/guard:** the new queue/table bounds hold; one lookup engine;
  signer lookup reads only the live validated store; no new timer, task,
  socket, dependency or `unsafe` code; no wire change; every inverted
  probe fails closed.
- **Live gate:** the unchanged six facts, a fresh class-3 confirmation and
  `R` transition, and one post-gate forwarded cell, or a blocked closure
  with the first missing fact and source owner.

## 10. Verification commands

```text
cargo fmt --all --check
cargo test --locked -p i2pr-daemon --lib peer_test_three_party -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib netdb_participation -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib i2pcontrol_inspection -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_mesh -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_three_party_peer_test_boundary -- --test-threads=1
cargo test --locked -p i2pr-daemon --test netdb_discovery_live -- --test-threads=1
cargo test --locked -p i2pr-daemon --test netdb_discovery_boundary -- --test-threads=1
cargo test --locked -p i2pr-transport-ssu2 --lib peer_test -- --test-threads=1
cargo test --locked -p i2pr-runtime --lib peer_test -- --test-threads=1
cargo test --locked -p i2pr-netdb --lib local -- --test-threads=1
bash scripts/check-m12-floodfill-boundaries.sh
bash tests/integration/network-participation/run-transit-window.sh --self-test
bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test
python3 scripts/check-global-plan-number-uniqueness.py
python3 scripts/check-adr-number-uniqueness.py
python3 scripts/check-plan-registry-drift.py
python3 scripts/check-doc-paths.py
python3 scripts/check-comment-hygiene.py
python3 -m unittest discover -s tests/planning -p 'test_*.py'
```

Live gate, one process after the focused checks and preflight:

```text
cargo build --locked -p i2pr-daemon --bin i2pr
bash tests/integration/network-participation/run-transit-window.sh \
  --binary target/debug/i2pr \
  --data-dir /home/sugarwookie/.local/share/i2pr-public-trial \
  --trial docs/operations/public-trial/i2pr.toml \
  --run-dir /home/sugarwookie/.local/share/i2pr-public-trial/run-transit-612 \
  --integration-gate store-independent \
  --gate-deadline 1800 --seconds 3600 --creator-public
```

The trial file stays unchanged; the driver derives the same uncommitted
overlay. The command is not run while another router process exists, and
TCP/UDP 17654 must be free before it starts.

## 11. Documentation

- Update this plan on closure, `plans/registry.md`,
  `plans/subsystems/network-participation-roadmap.md`, and add
  `plans/closure/network-participation/612-status.md`.
- Update `docs/architecture/i2pr-daemon.md` and
  `docs/architecture/i2pr-runtime.md` where they describe the peer-test
  composition and the out-of-session send; do not mirror plan status.
- No new ADR: ADR 0050's public `R` gate and ADR 0049's NTCP2-first
  participation remain unchanged; the RouterInfo-kind lookup is Plan 513's
  closed contract.
- Do not edit Plan 611's closure, Plan 604's closure or any historical
  closure record.

## 12. Acceptance criteria

- A mixed-family Charlie record selects a matching bound family; a record
  with no matching bound family is a typed counted refusal and sends
  nothing; both Alice's Msg 6 and Charlie's Msgs 5/7 use the same rule.
- A refused staging or failed socket send is counted and logged with a
  stable reason; `resolved` and completion count only on an accepted send;
  the pump's failed peer-test send is observable without I2NP `message_ids`.
- No new timer, task, socket, dependency, `unsafe` code, configuration
  key or wire change is added; the direct known-Charlie path is unchanged;
  the committed trial file is unchanged.
- Existing and new unit, mesh, runtime, boundary and guard tests pass; the
  focused suite and planning checks exit 0.
- One bounded live gate on identity `2ec1012d` uses the unchanged
  thresholds: either the six facts hold with a confirmed peer-test outcome,
  a `reachable=true` install and one post-gate forwarded cell, or a
  blocked closure records the first missing fact, the counted refusal lines
  and the source-attributed owner. No second router, lowered threshold,
  hand-seeded store, post-signal counted fact or advertisement; ports free
  afterwards and identity unchanged.

## 13. Stop conditions

- A deterministic test cannot pass without accepting an unvalidated record,
  lowering the reachability or signature gate, widening lookup selection,
  selecting a mismatched family, or dropping the bounded queue.
- A test passes only by ignoring the send result, fabricating message ids
  for a peer-test datagram, or treating a post-signal line as in budget.
- The runtime cannot make a failed peer-test send observable without a new
  task, timer, socket, dependency or `unsafe` code.
- The live gate can hold only by lowering a floor, extending the budget,
  seeding records, counting outbound, post-shutdown or fixture events.
- The peer test confirms an address other than the published external
  endpoint, or the evidence gate accepts a stale, contradictory or
  class-3-missing snapshot.
- `R` would appear from configuration, from a loopback/private-LAN
  fixture, without a bandwidth class, or with `f` or another capability
  letter.
- The identity file changes, ports are busy, another router process exists,
  or a historical closure/ADR would need rewriting.

## 14. Closure evidence required

- `plans/closure/network-participation/612-status.md` with the
  requirement-to-evidence matrix, exact commands and outcomes,
  local-versus-CI truth, invariant/security/migration review, and the live
  facts with times (or the blocked stop).
- If the live gate holds, a sanitized evidence file accepted by
  `scripts/check-public-join-transit-ntcp2-evidence.sh` with
  `integration_gate_kind=store-independent`, the six gate facts, a
  confirmed peer-test outcome, `confirmed_external_installed`, a
  reachable-true install and one post-gate forwarded cell; the closure also
  records the sanitized start, deferral, resolution, accepted-send and
  refusal lines with counts and 8-character prefixes only.
- Deterministic test results for family selection, send observability,
  shutdown refusal, mesh, runtime and boundary guards; planning checks and
  the workspace floor if run.
- Updated registry and roadmap and affected docs; no historical closure
  edited; no new advertised support surface; identity unchanged, ports
  free, no live router.

## 15. Handoff notes

- Implement WP1–WP3 before any live launch; an unchanged replay of Plan
  611 without the family match and the checked send result is refused.
- Keep the transport's `PEER_TEST_TIMEOUT_MS` authoritative; do not
  extend its lifetime to make a send or lookup fit.
- Do not change the six-fact gate, the 30-minute budget, ADR 0050, the
  bandwidth class, `caps=f`, `router.version` or the committed trial
  file.
- Keep the pending Msg 4, requested target and signer cache bounded and
  free of raw peer values in logs; no new task or timer.
- The live command writes a new `run-transit-612` directory; keep run
  artifacts and the overlay uncommitted.
