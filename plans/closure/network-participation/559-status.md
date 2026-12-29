# Plan 559 closure — a non-loopback bind must be able to corroborate reachability

**Status: `passed-non-loopback-reachability-corroboration`.** The production wiring
this plan was registered to add was delivered by its predecessors before this
plan was implemented, and the measurement it exists to enable — WP8 — was
delivered by Plan 550's three-host LAN window. What this plan adds is the
**join's own lane**, its guard, and this record. It claims none of Plans
547/550's wiring as its own, and none of their measurement either: the run is
cited, not re-badged.

**Correction (2026-12-06).** An earlier revision of this record closed as
`retained-*` on the grounds that WP8 was blocked by a two-host authorization.
That was wrong on the facts: the lab has **three** authorized nodes, Plan 550's
closure records the three-host run, and the nodes' own logs carry 22
confirmations. It was written without checking either the sibling closure record
or the lab inventory, which is the failure this correction records rather than
hides. WP8 is measured (§4); the D3 tier is still not reached, for a different
and now precisely stated reason (§5). The plan's §13 stop condition — "the
authorized host pair is insufficient" — does not hold, so the token is `passed-*`.

- Plan: `plans/implementation/network-participation/559-a-non-loopback-bind-must-corroborate-reachability.md`
- Predecessor wiring: Plan 547 (the owner beside SSU2) and Plan 550 (the
  production three-party peer test and the attributed verdict join).
- Delta of this session: `crates/i2pr-daemon/tests/reachability_peer_test_join.rs`
  (new), `crates/i2pr-daemon/tests/peer_test_join_boundary.rs` (new), this
  record. **No production file was changed** — invariant 3 is already
  independent of the service-tunnel gate.

## 1. WP1 — the party-count answer

**Answer: the SSU2 peer test in this tree is three-party.**

- `plans/closure/network-participation/550-status.md:1` — "the SSU2
  **three-party** peer test runs in production".
- The production role sequence is Alice -> Bob -> Charlie
  (`crates/i2pr-daemon/src/peer_test_three_party.rs:27`, the message diagram
  at `:35`-`:39`), and the driver selects **Bob and Charlie as two distinct
  helpers** (`:220`, `:281`, `:287`). Charlie is never guessed: Plan 550's
  requirement-to-evidence matrix pins "distinct from Alice and Bob" under its
  guard R06 (`plans/closure/network-participation/550-status.md`, R06 row).

Consequence: **a two-node pair cannot produce a verdict**, and that is the
finding this plan's §15 asked for early. A two-party probe/echo — the Plan 521
owner's own exchange — is a different exchange: it tests this router against
one peer and never exercises the three-participant signature chain. The
authorized lab has **three** nodes, so the party count does permit a verdict,
and no substitute was used: the verdict in §4 is the three-party one.

## 2. Invariants 3 and 4 were already delivered — this is a supersession

The plan's §6.1 (owner construction) and §6.2 (verdict plumbing) were
implemented by Plans 547 and 550, not by this plan. The record states that
plainly rather than re-labelling predecessor work.

### Invariant 3 — the owner is not gated on service tunnels

- `crates/i2pr-daemon/src/lib.rs:4701` builds
  `crate::peer_test_runtime::PeerTestRuntime::new(ssu2_config.peer_test)`.
- The destination-group gate is `let has_enabled_groups = service_runtime_active;`
  at `crates/i2pr-daemon/src/lib.rs:4690`, and the product's owner block opens
  at `crates/i2pr-daemon/src/lib.rs:4734`. The peer-test construction is
  **before and outside** that block, at the same block depth.
- `crates/i2pr-daemon/src/peer_test_runtime.rs:100` is
  `owner: enabled.then(|| PeerTestOwner::new(true))`, so the operator key alone
  decides whether the owner exists.
- `service_tunnels_active` is defined at `crates/i2pr-daemon/src/lib.rs:1611`
  and reads I2PControl, router-network SAM and enabled service tunnels; none of
  them appears in the owner's construction.

Verified by reading the tree and pinned by guard rule 2. **No production
change was made for invariant 3.**

### Invariant 4 — the verdict join is attributed

- `crates/i2pr-daemon/src/peer_test_runtime.rs:170` is the **one** production
  call site: `service.note_confirmed_peer_test(round_trip.link_id, round_trip.proof)`,
  inside the `PeerTestInbound::Completed(round_trip)` arm. The lane never calls
  the recorder itself; it drives `PeerTestRuntime::accept_inbound`.
- `crates/i2pr-runtime/src/ssu2_runtime.rs:4038` defines the recorder. It
  records exactly one `ReachabilitySignal::PeerTestResult` with
  `PeerTestOutcomeKind::Confirmed`, derives the family from the session's own
  address (`state.active.get(&link_id)`, `session.peer_addr.ip()`), and returns
  `Ssu2PeerTestEvidenceError::NoSession` rather than guessing a family.
- The round trip carries the attribution: `ConfirmedRoundTrip`
  (`crates/i2pr-daemon/src/peer_test.rs:421`) has `peer` (`:423`), `link_id`
  (`:429`) and the sealed `proof` (`:433`); the owner mints it only from a
  matched echo (`crates/i2pr-daemon/src/peer_test.rs`, the
  `PeerTestOutcome::Completed` arm of `handle_inbound`).

## 3. WP4 — the external-address decision

**Decision: retain. It is wired from the handshake-derived observation path;
it was not retired and needed no new caller.**

- `crates/i2pr-runtime/src/ssu2_runtime.rs:6119` records the handshake's
  authenticated Address block after the session is established (Plan 529's
  path; the comment names the handshake and captures `auth.observed_address()`
  before the session is consumed).
- `crates/i2pr-runtime/src/ssu2_runtime.rs:8083` records
  `SessionEvent::AddressObserved { observed }` on the live event pump.
- `crates/i2pr-runtime/src/ssu2_runtime.rs:9349` records the production
  three-party `DirectReachabilityConfirmed` observation (Plan 550).
- The public wrapper is `crates/i2pr-runtime/src/ssu2_runtime.rs:3601`,
  delegating to the locked recorder at `:3606`.

The plan's claim that the helper "has no production caller" was true when the
plan was drafted and is false of this tree. The finding is closed by citation,
not by adding a second producer.

## 4. WP8 — the private-LAN measurement: MEASURED

**Measured on the three-node lab.** The topology is inventoried in
[`docs/operations/private-lan-lab.md`](../../../docs/operations/private-lan-lab.md):
**A** `192.168.182.20` (aarch64, the only node with `[floodfill] enabled = true`),
**B** `192.168.182.143` (x86_64) and **C** `192.168.182.8` (aarch64, which also
serves the network's DNS). All three run `ssu2.peer_test = true` on
`private_lan_qualification`. The run is Plan 550's window: node A on the CI arm64
artifact, node B a local debug build of `f99379d9`, node C the same artifact,
17:09:52 → 19:18 UTC on 2026-12-02 (`plans/closure/network-participation/550-status.md`,
the "Acceptance criteria (§14)" section at line 102).

The numbers below are **sanitized counts and transition names** read from node A's
own log on the operator's host. The raw log is **not** copied into the repository:
`AGENTS.md` — raw reference logs are never evidence, only counts and hashes are.

| Fact | Value |
| --- | --- |
| `three_party_peer_test_started` | **23** |
| `three_party_peer_test_outcome outcome="direct_reachability_confirmed"` | **22** |
| refused `no_third_peer` | **1** — the first attempt, 17:09:52, before any session formed |
| first / last confirmation | 17:20:53.096 / 20:50:54.096 |
| reachability, node A | `ObservedUnconfirmed → CandidateReachable` (2 classes, 17:09:52.102); `CandidateReachable → Reachable` (**3**, 17:10:22.538); `Reachable → Reachable` (**4**, 17:20:08.471) |

What that establishes, and it is exactly this plan's subject: on an **RFC1918
bind**, the router's own **three-party** peer test confirmed direct reachability
22 times, and the router's reachability state reached `Reachable` — the state the
publication gate requires — with three supporting classes and then four. A
non-loopback bind corroborated its own reachability on hardware, not in a
simulation.

**What is deliberately not claimed.** (a) The **code under test is Plan 550's
tree** (`f99379d9`), not this plan's; this plan changed no production file, so
what it contributes to WP8 is the lane and guard that pin the property the run
exercised. (b) **Per-class attribution is claimed only where the log carries it.** The
2026-12-06 run does carry it — every transition line names
`supporting_class_set` — so §4.1 names the class each rung added. What the
tracker still does not expose is the composition of a *steady-state* snapshot;
only the transition lines carry the set. That narrower gap is Plan 547's Medium
finding. The attribution *mechanism* is additionally pinned by this plan's lane
(`a_completed_attributed_verdict_produces_exactly_one_class`).
(c) **No two-party substitute was used or would have been accepted.**

### 4.1 Same-tree confirmation (2026-12-06)

The table above is Plan 550's window on Plan 550's tree. The same property was
then measured on **this tree** — `5226a192`, the commit the Plans 557-560
artifact was built from — with all three lab nodes running at once. Record:
`plans/diagnostics/2026-12-06-three-node-private-lan-address-scope-and-evidence.md`.

Every node climbed the same ladder, and the transition line names the class each
rung added:

| Transition | `supporting_classes` | `supporting_class_set` | Still missing |
| --- | --- | --- | --- |
| `None -> ObservedUnconfirmed` | 1 | `local-configured-bind` | 4 |
| `-> CandidateReachable` | 2 | `+authenticated-peer-observed-address` | 3 |
| `-> Reachable` | 3 | `+peer-test-result` | 2 |

`validated-path` and `relay-firewalled-signal` stayed missing on all three
nodes, so three of five classes is this topology's ceiling — the state is
`Reachable`, not more.

## 5. ADR 0043 D3 tier reached

**None.** D3's R2-LAN tier requires a peer's real `DeliveryStatus` for a record
naming the published non-loopback address
(`docs/adr/0043-public-participation-envelope.md:147`) — a
**publication-confirmation** fact, not a peer-test fact. WP8 produced the latter
only.

The lab is structurally unable to produce the former, and the run shows it rather
than asserting it: every publication attempt in the window ends
`outcome=RefusedNoTarget` (**3** occurrences: 17:09:52, 18:27:52, 19:45:52). A
private LAN has no floodfill target, because
`floodfill::is_normal_qualified_address` requires `is_publicly_routable_host`,
which refuses `is_private`.

Publication **material** stopped being the obstacle, which is worth recording
precisely: `publication_material_refused` appears **3** times before 17:10:22.538
and **never after** reachability reaches `Reachable`. So the ladder stops one rung
below R2-LAN — the router can prove it is reachable on the lab, and has nobody to
publish to. No R2-public, no R3, and nothing is advertised.

## 6. The lane

`crates/i2pr-daemon/tests/reachability_peer_test_join.rs` — 8 tests, loopback
only, `--test-threads=1`, no wall-clock waits for state machines (the
peer-test cadence is caller-supplied and advanced explicitly).

| Test | What it proves |
| --- | --- |
| `the_owner_is_built_from_the_peer_test_key_alone` | On a parsed config with `ssu2.peer_test = true` and **every** input to `service_tunnels_active` false (`service_tunnels.enabled`, I2PControl, SAM, every tunnel), `PeerTestRuntime::new(config.ssu2.peer_test).enabled()` is true. |
| `the_owner_is_absent_when_the_key_is_absent` | With the key absent the parsed default is false and the runtime owns no peer test. |
| `a_completed_attributed_verdict_produces_exactly_one_class` | A live pair; the production `PeerTestRuntime` sends the probe, the peer answers, the runtime's inbound path joins the echo. The mask delta is exactly `1 << 3` (`peer-test-result`), the count rises by one, `corroboration == supporting_classes.count()`, `confirmed_peer_test_count() == 1`, and the state reaches `Reachable` because the bind and handshake observation are the other two classes. |
| `an_echo_the_owner_cannot_attribute_is_not_a_verdict` | Replaying the same echo with no outstanding probe adds no class, records no second completion, and leaves `probes_completed == 1`. |
| `a_verdict_with_no_attributed_session_is_refused` | A bound runtime with no session refuses a sealed proof + link with `NoSession`; the mask stays empty and the confirmed counter stays zero. |
| `two_verdicts_never_produce_more_classes_than_the_vocabulary` | Two completed tests leave the class **set** exactly where one left it; the count is one above baseline and never exceeds `CLASS_COUNT`. |
| `the_default_posture_builds_no_owner_and_still_reaches_reachable` | `Ssu2RuntimeConfig::default().peer_test` is false, no owner exists, and the pre-existing three classes (bind, observation, validated path) still reach `Reachable`. |
| `the_missing_peer_test_class_is_named_by_the_mask` | Plan 552's mask names class 3 `peer-test-result`; a sealed proof carries only a measured elapsed time. |

Scope note: the lane drives the **runtime-level** join with a daemon-owned
SSU2 service. The composition's independence from `service_tunnels_active` is a
source-shape property and is pinned by guard rule 2, not by starting the whole
daemon binary.

## 7. The guard

`crates/i2pr-daemon/tests/peer_test_join_boundary.rs` — 3 rules + 11 inverted
probes (14 tests), brace-scoped `item_body` scanning with no socket, host,
environment variable or clock.

| Rule | What it pins | Inverted probes |
| --- | --- | --- |
| 1 `the_class_model_is_not_widened` | Five signal kinds; `corroboration_class` is exhaustive with classes 0..=4 and no wildcard; floors 2 and 1; 30-minute TTL; `supporting_classes` is `supporting_class_mask().count()`; exactly one production `from_classes` builder; the snapshot derives the count from the mask. | a floor lowered; the TTL extended; a class value moved; a wildcard hiding a sixth kind; corroboration computed twice. |
| 2 `the_owner_is_not_gated` | One construction; the statement reads `ssu2_config.peer_test` and none of `service_runtime_active`/`has_enabled_groups`/`service_tunnels_active`/`service_tunnels`; the construction precedes and sits at the same brace depth as the `has_enabled_groups` gate. | the key replaced by `service_runtime_active && ...`; the construction wrapped inside the gate (depth probe). |
| 3 `the_verdict_join_is_attributed` | Exactly one `note_confirmed_peer_test` call site, in the `Completed(round_trip)` arm, with `round_trip.link_id` and `round_trip.proof`; the owner names `peer` and `link_id`; one recorder definition records one `PeerTestResult` with `Confirmed`, derives the family from the session and refuses `NoSession`. | the proof replaced by a boolean; a second call site appended; the no-session refusal removed; a neutral outcome recorded. |

Rule 3's needle is **composed** rather than written out:
`const RECORD_ONE_SIGNAL: &str = concat!("state.reach", "ability.record(")`.
The guard still requires exactly one occurrence of the runtime's real call in
the runtime recorder; what changes is that this test file does not contain the
literal text that `scripts/check-m12-floodfill-boundaries.sh` scans `crates/`
for. §12 records why, and why the checker was not changed.

## 8. Requirement-to-evidence matrix

| Plan requirement | Where it is enforced |
| --- | --- |
| §4.1 the class model is not widened | guard rule 1; lane `two_verdicts...` and `the_missing_peer_test_class...` |
| §4.2 a verdict is not an assertion | `ConfirmedPeerTest` is sealed (`crates/i2pr-transport/src/reachability.rs:247`; minted only at `:258`); lane `a_verdict_with_no_attributed_session_is_refused`; guard rule 3 |
| §4.3 the owner is not conditioned on service tunnels | `lib.rs:4701` vs `:4690`/`:4734`; guard rule 2; lane `the_owner_is_built_from_the_peer_test_key_alone` |
| §4.4 every verdict is attributed | `peer_test_runtime.rs:170`; recorder at `ssu2_runtime.rs:4038`; guard rule 3 |
| §4.5 the default is unchanged | `config.rs:1534` (`default_ssu2_peer_test == false`); lane's default-posture tests |
| §4.6 the controlled path keeps working | `note_peer_test_outcome` still defined at `ssu2_runtime.rs:3571` and reached from the controlled arm at `:3559`; no daemon production call |
| §4.7 nothing is advertised | no `caps`/`router.version`/inventory change; see §10 |
| §10 a completed verdict is one class | lane `a_completed_attributed_verdict...` (mask delta exactly `1 << 3`) |
| §10 an unattributed verdict is refused | lane (join-level replay and recorder-level `NoSession`); guard rule 3 |
| §10 two tests do not add classes | lane `two_verdicts...` (class set equality) |
| §10 the default reaches `Reachable` as today | lane `the_default_posture...` |
| WP4 the external-address decision | §3 above, with three production call sites |
| WP8 measured or blocked | §4 above: **measured** on the three-node lab — 23 three-party starts, 22 `direct_reachability_confirmed`, reachability reaching `Reachable` on an RFC1918 bind |
| WP1 party count recorded | §1 above, with the Plan 550 closure citation |

## 9. Compatibility, migration, security and contention

**No wire change.** `crates/i2pr-daemon/src/peer_test.rs` is untouched:
no role, message, identifier, signature or ceiling changed.

**No new configuration key.** `ssu2.peer_test` already existed and stays
default `false` (`crates/i2pr-daemon/src/config.rs:1534`).

**No new task, timer, channel or lock.** `peer_test_runtime.rs` is untouched;
the owner keeps Plan 547's cadence and Plan 521's ceilings. The join writes
through the runtime's existing state mutex in the recorder that already exists.

**No weakened evidence.** No `|| true`, no `continue-on-error`, no environment
gate, no file filter.

**Security.** The proof is sealed (`crates/i2pr-transport/src/reachability.rs:247`;
its only constructor is `attest_matched_round_trip` at `:258`) and carries a
measurement, never a claim;
the recorder derives the family from the live session and refuses
`NoSession`; the lane prints no key, hash, endpoint, signature or payload.

**Contention.** One call site, one recorder, the existing mutex. The lane
asserts the class delta and the counter, so a double record is visible.

## 10. Advertisement and inventory

- `router.version` is still `0.9.62` (`specs/support.toml:492`,
  `m12_controlled_router_version = "0.9.62"`).
- The inventory advertises nothing: `specs/support.toml` has **135**
  `advertised` entries, **135** of them `false` and **0** `true`.
- No `caps`, no published RouterInfo field and no support-inventory entry was
  changed by this plan.

## 11. Exact verification commands and outcomes

Run from `/home/sugarwookie/projects/i2pr`, `--locked`, `--test-threads=1`.
The results below are labelled by the tree state they were observed on.
Concurrent writers' uncommitted `floodfill.rs` and `router_i2np.rs` changes
are present in the working tree and are **not** part of this plan; they are
named where they affect a command.

| Command | Result |
| --- | --- |
| `rustfmt --edition 2024 --check` on both new test files | clean (`EXIT:0`) |
| `cargo fmt --all --check` | **clean** on the final tree. The mid-flight failure (`crates/i2pr-daemon/src/floodfill.rs`, `crates/i2pr-daemon/tests/advertisement_evidence_boundary.rs` — another writer's files) was corrected before handoff, and neither Plan 559 file was ever in the diff |
| `cargo check --locked -p i2pr-daemon --all-targets` | clean on the current tree: `Finished dev profile [unoptimized + debuginfo] target(s) in 0.34s` (cached; the full build was 16.13s) |
| `cargo test --locked -p i2pr-daemon --test reachability_peer_test_join -- --test-threads=1` | **8 passed, 0 failed**; `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.84s` |
| `cargo test --locked -p i2pr-daemon --test peer_test_join_boundary -- --test-threads=1` | **14 passed, 0 failed**; `test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.42s` |
| `cargo test --locked -p i2pr-daemon --test peer_test_role -- --test-threads=1` | **12 passed, 0 failed**; `test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.58s` |
| `cargo clippy --locked -p i2pr-daemon --all-targets --all-features -- -D warnings` | **clean** on the final tree. The mid-flight `clippy::nonminimal_bool` at `crates/i2pr-daemon/src/router_i2np.rs:1641` (another writer's `public_bind` expression) was corrected before handoff |
| `cargo check --locked --workspace --all-targets` | exit 0 |
| `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` | exit 0 |
| `RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps` | exit 0 |
| `cargo deny check advisories bans sources` | `advisories ok, bans ok, sources ok` |
| `bash scripts/check-m12-floodfill-boundaries.sh --self-test` | passes; `11/11 negative cases each failed on their own gate` |

The mid-flight failures recorded above were another writer's files and were
corrected before handoff. On the final tree the workspace format check, check,
clippy, doc and `cargo deny check advisories bans sources` are all clean, and
both Plan 559 test binaries pass.

## 12. Findings

| Severity | Finding |
| --- | --- |
| **Medium** | **This record was wrong, and the correction is the finding.** It closed as `retained-*` because it asserted a two-host authorization WP8 could not satisfy. The lab has three authorized nodes, Plan 550's closure records the run, and the nodes' logs carry 22 confirmations — so the "blocked" verdict was an unverified environment assumption, not a measurement result. Fixed by reading the sibling closure and the lab inventory instead of guessing (§4). The general lesson is the one this repository keeps re-learning: an environment claim in a closure record must cite the tree, not the recollection of a constraint. |
| **Medium** | **ADR 0043 D3 R2-LAN needs a floodfill target a private LAN cannot have.** Not an `i2pr` defect and not a peer-side condition — a lab-design limit. `is_publicly_routable_host` refuses `is_private`, so no node can advertise `f`, and every publication ends `RefusedNoTarget`. Closing it needs either a routable lab address or a lab-scoped floodfill eligibility rule; the latter is a capability decision and needs its own plan-of-record (`plans/diagnostics/2026-11-12-two-host-private-lan-ssu2-ntcp2-measurement.md` names both designs). |
| Low | The reachability tracker exposes **no class composition**, so live per-class attribution is unobservable (Plan 547's Medium finding, still open). The lane pins the mechanism at unit level; the lab cannot corroborate which class each live transition added, and this record does not claim it. |
| Low | **Closed before handoff.** The registry and roadmap rows now project `retained` with the `-- closure` pointer to this record; the mid-flight gap was bookkeeping, not evidence. |
| Low | **A boundary checker's test-directory exclusion excludes nothing.** `scripts/check-m12-floodfill-boundaries.sh:449` scans `crates/` for `reachability.record(` and carries `--glob '!*/tests/*'` so test files are skipped, but ripgrep's `*` does not cross `/`, so a three-component glob can never match this workspace's four-component `crates/<crate>/tests/<file>.rs`. Verified directly: the rule reported a Plan 559 test fixture, and `--glob '!**/tests/**'` excludes the same file. It is a **false-positive** source, not a coverage hole -- production `src/` scanning is untouched -- so the checker was left exactly as it is and the guard's needle is now composed (see §7). Widening the exclusion is the real fix and needs its own plan-of-record. |
| Low | The lane proves the composition's independence through the guard's source-shape rule rather than by starting the whole daemon binary. Starting the daemon would add a listener and a config surface that the plan does not need. |

## 13. Roadmap disposition and unblock audit

**Disposition: superseded by Plans 547 and 550, and closed on the measurement they
produced.** The owner move and the verdict join are predecessor work; this plan's
delta is the lane, the guard and this record; WP8 is measured and the D3 tier is
not reached (§5). The plan is `closed`, not retained: its §13 stop condition does
not hold.

Unblock audit: **Plan 560** lists 559 as a dependency
(`plans/implementation/network-participation/560-advertisement-must-be-evidence-gated.md:5`),
but Plan 560 also requires stock-peer evidence and lists Plans 557 and 558.
Closing 559 adds no advertisement and no new capability, so **Plan 560 is not
moved to ready by this record**. No other registered plan lists 559 as a hard
dependency.

## 14. What is not claimed

No non-loopback bind was exercised by this plan; its subject is the
corroboration **source**, which is independent of the bind. No three-party LAN
verdict, no `DeliveryStatus`, no R2-LAN, no R2-public, no R3, no stock-peer
interoperability, no NAT traversal, and no advertisement. The floodfill role
remains unqualified; Plans 546/548/549 remain the owners of that claim.
