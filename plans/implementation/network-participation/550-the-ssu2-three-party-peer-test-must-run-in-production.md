# Plan 550 — the SSU2 three-party peer test must run in production

## 1. Objective

Make the router run the **SSU2 in-band three-party peer test** in ordinary
operation, so that reachability corroboration class 1
(`AuthenticatedPeerObservedExternalAddress`) has a steady-state producer and the
floodfill role stops sampling a corroboration threshold it stands on.

The mechanism is already implemented, end to end, in the transport and runtime
crates. **The daemon constructs none of it**: `Ssu2PeerRelayService` appears
nowhere under `crates/i2pr-daemon/src/`. This plan is the wiring, plus the
recording that makes it evidence.

## 2. Why ready

Plan 549 measured the consequence of the class-1 gap: on `.20` the state sat at
exactly three supporting classes, the publication gate sampled "three or more,
now", and the role withdrew at every class boundary — `d2f2a567`'s reasons field
caught it as `reasons=[AddressUnqualified, ReachabilityUnconfirmed]`, which by
construction means `publication_material` returned `None` while the state was
`Reachable` eighteen milliseconds later
(`plans/diagnostics/2026-11-14-path-to-live-network.md` §3).

Class 1 refreshes today **only when a peer sends an SSU2 Address block**, and in
ordinary operation that happens only inside a handshake. The reference solves
this with the SSU2 peer test, whose messages carry the observed endpoint, and
which `i2pr-transport-ssu2::peer_test` already implements — including the
signature preimages, the freshness window, the result table and the bounded
table. Nothing here is new protocol.

A fourth class is the difference between a role that flaps and a role that
holds: with four classes one expiry leaves three, and `Reachable` survives.

## 3. Current implementation evidence

| Piece | Location | State |
| --- | --- | --- |
| `PeerTestBlock` msgs 1..=7, router hash on 2/4, signature rules, **observed `endpoint` field** | `crates/i2pr-transport-ssu2/src/block.rs:1021` | complete |
| `PeerTestTable`: `start`/`ingest`/`cancel`/`poll_expired`/`next_deadline_ms`/`test_state`; 8 global, 2 per peer, 10 s | `crates/i2pr-transport-ssu2/src/peer_test.rs:595` | complete |
| `PEER_TEST_RESULT_TABLE` and `peer_test_result(msg4, msg5, msg7)` | the same module, `:153`, `:209` | complete |
| `PeerTestOutcome::DirectReachabilityConfirmed { observed, … }` | the same module, `:223` | complete, **carries the observation** |
| Out-of-session build/parse for msgs 5–7, intro-key sealed and header-protected | the same module, `:446`, `:493` | complete |
| Signature verification, `PeerTestValidate` preimage, ±120 s freshness | the same module, `:335`, `:381`, `:418` | complete |
| Runtime coordination: `start_peer_test`, `on_peer_test`, `check_admission`, `register_signer`, `next_deadline_ms` | `crates/i2pr-runtime/src/ssu2_peer_relay.rs:259`, `:290`, `:227`, `:210` | complete |
| `Ssu2PeerRelayConfig { introducer_enabled }`, default false | the same file, `:79` | complete |
| **Daemon construction** | `crates/i2pr-daemon/src/` | **absent** |
| Inbound out-of-session `MessageType::PeerTest` dispatch to `on_peer_test` | the runtime datagram classifier | **to confirm and wire** |

Plan 521's I2NP peer test (message 231) is the router-level test and is
**untouched** by this plan; it proves a session round trip, not external
reachability through a third party.

## 4. Invariants

- **One owner.** `Ssu2PeerRelayService` is constructed exactly once, in the SSU2
  service closure, and reaches the daemon only through the existing handle.
  Two instances would run two peer tests against the same peers.
- **The observation is a distinct fact, and it uses the existing recorder.**
  `DirectReachabilityConfirmed { observed }` is recorded through
  `note_observed_external_address` — the same recorder an inbound Address block
  uses, with the same bound-versus-observed comparison. **No new signal kind,
  no new corroboration class, no change to the floor or the TTL.**
- **The daemon writes no reachability of its own.** The runtime records; the
  daemon hands it a typed outcome and an endpoint that the exchange produced.
- **A contradiction still vetoes publication.** `AddressMismatch` and
  `FirewalledLikely` reach the contradiction recorder; `Inconclusive` and
  `Rejected` are **neutral** and never move the state.
- **Charlie is never guessed.** The third peer comes from the validated NetDB
  and must already hold a live session; the plan never dials an address it
  inferred, and never reuses Bob as Charlie.
- **Admission bounds hold.** An out-of-session datagram passes
  `check_admission` **before** parsing; parse is bounded and single-block; the
  table is 8 global and 2 per peer.
- **Signers come from validated records.** A `PeerTestValidate` signature is
  verified against a key registered from a **validated RouterInfo**, never from
  the message that carries it.
- **No new infrastructure.** No listener, no socket, no new task: the driver
  rides the SSU2 loop and the maintenance pass that already exist.
- **Nothing advertised.** No new operator key (the existing `ssu2.peer_test`
  gates it), `router.version` stays `0.9.62`, the inventory stays
  `advertised = false`, and `Cargo.toml`/`Cargo.lock` stay byte-identical.
- **Predecessors are not rewritten.** Plan 521's guard
  (`crates/i2pr-daemon/tests/peer_test_role_boundary.rs`, 32 rules) and Plans
  544–549's lanes, guards and closure records stay byte-identical.

## 5. Scope

### 5.1 In scope

1. Construct `Ssu2PeerRelayService` in the daemon's SSU2 closure with
   `introducer_enabled: false`, and publish its counts-only snapshot.
2. Route inbound **out-of-session** `MessageType::PeerTest` datagrams through
   `check_admission` → `parse_out_of_session_peer_test` → `on_peer_test`.
3. Register peer signers from validated RouterInfos, bounded.
4. Drive `start_peer_test` on a bounded cadence, gated by the **existing**
   `ssu2.peer_test` opt-in, with Charlie selected from the validated NetDB.
5. Map outcomes: `DirectReachabilityConfirmed { observed }` →
   `note_observed_external_address(observed)` **and** the typed peer-test
   outcome; `AddressMismatch`/`FirewalledLikely` → the contradiction recorder;
   `Inconclusive`/`Rejected` → counted, neutral.
6. `poll_expired` on the maintenance pass, with the table's own deadline in the
   scheduler wake computation.
7. Lane, guard, negative controls, documentation, inventory, floor.
8. The measurement: the role holds across two observation TTLs.

### 5.2 Out of scope, with the owner named

- **The relay requester** (NAT traversal, G7 in the diagnostic). The same
  service holds it (`start_relay_request`, `on_relay_response`), but wiring it
  is its own plan: it changes how the router *initiates* sessions, not how it
  *proves* reachability.
- **Retiring Plan 521's I2NP peer test.** Recorded in §7.2 as a deliberate
  deferral with a named follow-up question.
- Public-network admission, stock-peer qualification (Plan 493), NAT6, and any
  advertisement decision.

## 6. Required production changes

### 6.1 The service is constructed once, in the SSU2 closure

The daemon builds `Ssu2PeerRelayService::new(Ssu2PeerRelayConfig {
introducer_enabled: false })` beside the SSU2 service and holds it in the same
handle. The introducer stays behind `ssu2.introducer_service`, so this plan does
not widen it.

### 6.2 The inbound path dispatches the message type

The runtime's datagram classifier already decodes `MessageType::PeerTest`; the
change is to route that class to `on_peer_test` after admission, and to count a
drop when admission refuses. No new parser: `parse_out_of_session_peer_test`
already does deprotection, exact decode, version/network/type checks, AEAD open
and single-block validation.

### 6.3 The driver, and the two facts it records

On the existing maintenance pass, when the table has room and the cadence is
due, `start_peer_test` produces the outbound messages; the service stages them
through the runtime's existing outbound datagram path. On completion the daemon
hands the outcome to the runtime, which records **both** facts of a successful
exchange: the round trip (class 3, through `note_peer_test_outcome`) and the
peer's report of where it sees this router (class 1, through
`note_observed_external_address`).

## 7. Design decisions

### 7.1 Class 1 from a peer test is not double counting

The two records are different facts about different things: "a three-party
exchange completed" is a statement about the **path**, and "a peer reports
seeing me at this endpoint" is a statement about the **address**. The reference
does both from the same exchange. The guard pins that the endpoint travels
through `note_observed_external_address` — the Address-block recorder — so a
reviewer can see it is the same measurement, not a fresh leniency.

### 7.2 Plan 521's I2NP test stays, for now

Retiring it would be a behavioural removal whose justification is "the other
test subsumes it", and this plan cannot yet show that: the I2NP test completes
against a **single** peer, the SSU2 one needs a third party the network may not
have. Keeping both means a router with one peer can still corroborate class 3.
The follow-up question is named in the handoff notes, not answered here.

### 7.3 No new configuration key

`ssu2.peer_test` already exists, is off by default, and is refused unless the
SSU2 service runs. It gates this mechanism too. A second key would let an
operator enable half a protocol.

### 7.4 The gate is not to be relaxed

The alternative fix — tolerate an instantaneous dip inside
`publication_material` — is **rejected**. The gate's conservatism is deliberate:
publication must not outlive the evidence it rests on. The reference supplies
the fourth class; taking the class away from the model instead would be the
same class of change Plan 521's guard exists to prevent.

## 8. Work packages

| WP | Deliverable |
| --- | --- |
| WP1 | The service constructed once in the SSU2 closure; snapshot published; signer registration from validated records |
| WP2 | Inbound out-of-session admission and dispatch; drop counts; no new parser |
| WP3 | The driver on the maintenance pass; outcome mapping for all five outcomes; scheduler deadline |
| WP4 | The lane: a real three-peer exchange over UDP produces class 1 and class 3, contradiction vetoes, inconclusive is neutral |
| WP5 | The guard: §4, one inverted probe per rule; Plan 521's guard byte-identical |
| WP6 | Negative controls, each firing its own rule, tree restored byte-identically |
| WP7 | Documentation, inventory surface (`advertised = false`), the 78-step floor |
| WP8 | The measurement: the role holds across two observation TTLs on `.20` |

## 9. Failure, cancellation, restart and contention

- An `Inconclusive` result is **not** a failure: a network without a third peer
  must be able to say so and change nothing.
- A test that expires is polled out and counted; the next attempt waits for the
  cadence, never a retry storm.
- Cancellation is the service's; the driver holds no task of its own.
- Shutdown refuses a new test rather than recording one.
- Admission refuses an unauthenticated flood before any crypto or table work.
- A refused or malformed out-of-session datagram is counted by category and
  never logs a payload, a hash, a nonce or an endpoint.

## 10. Compatibility and migration

No wire change: msgs 1–7 and the out-of-session codecs already exist. No new
operator key, no default moves, `router.version` unchanged, inventory
unadvertised, both manifests byte-identical. The only behavioural change is that
a router with `ssu2.peer_test = true` now also runs the three-party test — which
is what the key was always supposed to mean.

## 11. Required tests

### 11.1 The lane

Three runtime instances over real loopback UDP: Alice starts a test against Bob,
Bob relays to Charlie, the exchange completes, and Alice records **both**
classes; a control arm with no third peer records **neither** and stays where it
was; a contradicting Charlie drives the contradiction recorder and the
publication gate refuses.

### 11.2 The guard

Every §4 invariant with an inverted probe: a second service instance; a
daemon-side signal write; a shortcut recorder instead of
`note_observed_external_address`; a changed floor or class map; Charlie taken
from an unvalidated source; a parse before admission; a signer taken from the
carrying message; a new listener or task; an advertised surface; a moved
predecessor.

## 12. Exact verification commands

```text
cargo test --locked -p i2pr-transport-ssu2 --all-targets
cargo test --locked -p i2pr-runtime --test ssu2_local -- --test-threads=1
cargo test --locked -p i2pr-daemon --test <lane> -- --test-threads=1
cargo test --locked -p i2pr-daemon --test <guard> -- --test-threads=1
cargo test --locked -p i2pr-daemon --test peer_test_role_boundary -- --test-threads=1
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
```

plus the full routine floor with this plan's two steps appended, and
`bash scripts/check-m12-floodfill-boundaries.sh --self-test`.

## 13. Documentation updates

`specs/protocols/09-ssu2.md` (the peer-test section: the in-band test now runs in
production, and what it does to corroboration), `specs/CONFORMANCE.md`,
`specs/QUALIFICATION-GATES.md` (a new gate section), `docs/architecture/i2pr-runtime.md`
and `docs/architecture/i2pr-daemon.md`, `specs/support.toml` (one surface,
`advertised = false`), `plans/registry.md` and the network-participation roadmap.

## 14. Acceptance criteria and stop conditions

Accepted when, on the three-host LAN with `ssu2.peer_test = true`, the floodfill
host records `DirectReachabilityConfirmed` with an observed endpoint, its
supporting class count reaches **four**, and `role="Active"` holds across **two**
observation TTLs with no withdrawal — or, if it withdraws, the record names
which class lapsed and why, with the gate's own sample line as the evidence.

**Stops** if the change needs the daemon to write a reachability signal, needs
the corroboration model changed (a floor, a class, a TTL), needs a new operator
key for the peer test, needs Charlie inferred rather than selected from a
validated record, or needs Plan 521's guard weakened.

## 15. Closure evidence required

Commits; the floor table; lane and guard rows; negative controls with the
restoration proof; the requirement-to-evidence matrix; the invariant, failure,
migration and security reviews; limitations and findings by severity; roadmap
disposition; the unblock audit.

## 16. Handoff notes

- **The observation and the result are different facts.** Do not collapse them
  into one record to save a line; that is the double-count this repository's
  class design forbids.
- **Charlie is the hard part in a small lab.** A two-peer network cannot run
  this test, and that is a legitimate `Inconclusive`, not a reason to dial an
  address nobody published.
- **The open question this plan defers:** once the three-party test runs
  reliably, does Plan 521's I2NP peer test still earn its traffic? Decide with
  evidence from a run where both are enabled, not by argument.
- **Before measuring**, confirm the gate's refusal line
  (`publication_material_refused`) is present in the deployed build — Plan 549
  §14 depends on it and the artifact carrying it was never deployed as of
  2026-11-17.

## 17. Amendment log

### 17.1 — 2026-11-17, registration

Registered from Plan 549's measured finding and the live-network diagnostic
(`plans/diagnostics/2026-11-14-path-to-live-network.md` §3, §6). The scoping
that made this a wiring plan rather than a protocol plan: the transport module
implements the three-party test end to end — block codec with the observed
endpoint, bounded table, signature preimages, freshness, result table,
out-of-session build/parse — and the runtime implements the coordination
(`Ssu2PeerRelayService`), while the daemon constructs neither. The gap is
construction, dispatch and recording, not protocol.

The alternative fork (relaxing the publication gate to tolerate an
instantaneous dip) is **rejected** in §7.4: the gate's conservatism is
deliberate, and the model is not the place to absorb a missing producer.

### 17.2 — 2026-12-02, implementation findings that correct §3 and §6

Four statements in §3 and §6 do not survive contact with the tree. They are
recorded here rather than edited in place, because §3 is the evidence that
existed at registration and this log is additive.

1. **The service is already constructed, exactly once.** `Ssu2PeerRelayService`
   is built by `Ssu2RuntimeService::new_with_bandwidth`
   (`crates/i2pr-runtime/src/ssu2_runtime.rs:2193`) and held as
   `shared.peer_relay`. "The daemon constructs none of it" is true of the
   **driver**, not of the table: the table exists, rides the runtime's own
   scheduler, and has **no production caller**. §4's one-owner invariant now
   means the daemon must not build a second instance; it drives the runtime's.

2. **The runtime holds no signing key.** `Ssu2IdentityMaterial` carries the
   router hash, the static secret, the intro key and the RouterInfo, and
   nothing else — so the runtime cannot construct a message that carries this
   router's signature. The daemon holds `RouterIdentityBundle` at the
   composition site (`crates/i2pr-daemon/src/lib.rs:2814`) and signs; the
   runtime receives the signature bytes and the verifying peer's public key.
   This mirrors the existing relay precedent
   `on_relay_request_for_target(..., requester_signer, ...)`, where the
   daemon resolves the signer and the runtime enforces every protocol gate.

3. **`start_peer_test` does not emit messages.** It inserts a table entry and
   returns (`crates/i2pr-transport-ssu2/src/peer_test.rs:637`), and `ingest`
   returns an outcome rather than an action. §6.3's "start_peer_test produces
   the outbound messages" is therefore wrong: the caller orchestrates all
   seven messages from the table's states, exactly as the controlled driver
   does.

4. **The signature preimage excludes the message number**
   (`crates/i2pr-transport-ssu2/src/peer_test.rs:335`). Msgs 1 and 2 share a
   preimage, and so do Msgs 3 and 4. That is why Bob forwards Alice's and
   Charlie's signatures verbatim and needs no key of his own — a fact §3 does
   not state and on which the orchestration depends.

Consequences for the work packages: WP1 constructs the **driver** once, beside
the SSU2 handle, rather than a second service; WP2's dispatch surfaces the
authenticated block to the daemon, because the runtime does not interpret
roles; WP3's outcome recording stays in the runtime, so the daemon still writes
no reachability of its own.

### 17.3 — 2026-12-03, two production defects found by the over-UDP lane

WP4's "three runtime instances over real loopback UDP" was built, and it is what
found both of these. Neither was reachable from a lane that hand-cranked
datagrams: both need a message to arrive, be refused, and be understood as a
refusal.

1. **The table had two clocks.** `start_peer_test` stamps `created_ms` and
   `deadline_ms` from `Ssu2RuntimeService::now_ms` — the service's own
   monotonic domain — while `ingest_peer_test_block` took the caller's
   `now_ms` and compared it with that deadline. The daemon's tick passes
   wall-clock milliseconds since the Unix epoch, so **every** production test
   compared a 10 s deadline with 1.7e12 and was expired the instant it was
   created. The failure is silent by construction: `Expired` is a legal
   outcome, and the caller is expected to read it as "the test aged out". The
   fix is that the table has **one** clock: `ingest_peer_test_block` reads
   `self.now_ms()` and no longer takes `now_ms` at all, so a caller cannot
   put the two domains back out of step. `now_secs` stays a parameter because
   freshness is a wall-clock question by specification.

2. **The nonce was released by the table, not by the role.** The transport marks
   Bob's test `Completed` on Msg 3 and Charlie's on Msg 6, each with an
   `Inconclusive` outcome (`crates/i2pr-transport-ssu2/src/peer_test.rs:919`
   and `:932`). Releasing the local nonce on any terminal outcome therefore
   made **Bob's Msg 4 and Charlie's Msgs 5 and 7 unstunnable**, because
   `queue_peer_test_block` and `send_peer_test_out_of_session` refuse a nonce
   this router does not own: the exchange stopped dead at Bob with
   `wrong-transport`. The transport is right and the bookkeeping was wrong — a
   terminal table outcome is not the end of the router's **work**. The runtime
   now exposes `release_peer_test`, and the driver releases the nonce when its
   role is actually finished: Alice on a terminal outcome, Bob after Msg 4 is
   staged, Charlie after both answers are on the wire. Table expiry remains the
   backstop.

Both defects were invisible to the recording lane for the same reason: it drove
Alice only, and Alice's two ingest steps both return `None`, so neither the
clock comparison nor the release-on-outcome path was exercised.

Two smaller findings, recorded so they are not re-litigated:

- **A helper does not "record nothing".** A helper's own corroboration can be
  1 before the exchange, from the handshake's Address block (Plan 527), which
  is a legitimate class-1 record about the helper. What the exchange must not do
  is give a helper the **second** class. The lane asserts `corroboration < 2`
  on both helpers rather than `== 0`.
- **The driver takes `&Ssu2RuntimeService`, not `&Ssu2DaemonHandle`.** It
  only ever read `handle.service()`, so the narrower parameter is strictly
  less authority — it cannot reach the delivery or publication seams — and it is
  what makes the three-router lane possible without a test-only constructor.

### 17.4 — 2026-12-03, WP4/WP5/WP7 landed; the shape of each deliverable

Recorded at the point the code, the two lanes, the guard, the inventory and the
documentation are on disk and green, with §14's measurement still outstanding.
It corrects two more statements in §6 and §11 that the implementation did not
follow, and it records one decision that is deliberately a weaker pin than the
plan implies.

**WP4's lane is two files, not one.** §11.1 asked for three runtime instances
over real loopback UDP in a single lane. That lane exists
(`crates/i2pr-daemon/tests/ssu2_three_party_peer_test_mesh.rs`: three
`Ssu2RuntimeService` instances on reserved loopback ports, three `Bootstrap`
NetDBs seeded with `ValidatedRouterInfo`, tree-shaped dials, and a pump that
does what the daemon's maintenance tick does), and it completes in about half a
second. Beside it sits a **recording** lane
(`crates/i2pr-daemon/tests/ssu2_three_party_peer_test.rs`) that drives the
runtime's recording API directly and is the arm the guard's §4 invariants are
stated against: Msg 4 alone records nothing and leaves the test `Unknown` with
zero corroboration; Msgs 4/5/7 produce `DirectReachabilityConfirmed` with
corroboration exactly 2 and `CandidateReachable`; a contradicting Charlie
produces `AddressMismatch` with corroboration 0 and never `Reachable`; and the
gate off refuses every production call with `NotPermitted`. Splitting the two
matters because the mesh lane proves **plumbing** (that real datagrams move
through real code) and the recording lane proves **policy** (that the two facts
are recorded in the right order from the right outcome); a single lane that did
both would fail for a plumbing reason and be read as a policy regression.

**WP5's guard pins behaviour, not bytes.** §11.2's list is satisfied by ten rules
in `crates/i2pr-daemon/tests/ssu2_three_party_peer_test_boundary.rs`, one per §4
invariant, each with its own inverted probe (a mutation that the rule must
report), plus `tree_satisfies_every_rule` over the real tree. One rule is
deliberately **not** what the plan's prose suggests: R10 does not pin SHA-256
digests of `crates/i2pr-daemon/Cargo.toml` and
`crates/i2pr-runtime/Cargo.toml`. §10's "both manifests byte-identical" is a
statement about **this** change, and a digest pin would make the next unrelated
dependency bump break Plan 550's guard — at which point the pressure is to update
the constant rather than to think. R10 instead pins what must stay true for
ever: neither manifest declares a new `peer_test`-named dependency, the daemon
does not declare `i2pr-transport-ssu2` (it reaches the transport through runtime
re-exports), the runtime does not declare `i2pr-daemon`, the declared router
version is still `0.9.62`, neither config struct grew a second `peer_test`
field, and no inventory surface whose id mentions the peer test is advertised.
The byte-identity claim itself stays where it can be checked cheaply and will not
rot: `git diff --exit-code -- Cargo.toml Cargo.lock` in the handoff.

**WP7's inventory surface is `ssu2.three-party-peer-test-production`**, with
`advertised = false`, and `specs/support.toml`'s `ssu2.path-revalidation` note
gained one additive sentence naming Plan 550 as the landed producer of class 1.
The advertised-surface count is unchanged at zero.

**WP8 is not done, and that is why this plan has no closure record.** §14 asks
for the three-host LAN measurement: `ssu2.peer_test = true` on the floodfill
host, a recorded `DirectReachabilityConfirmed`, a supporting class count of
four, and `role="Active"` holding across two observation TTLs. Both lab hosts
are aarch64 and the development host is x86_64, so a measurement requires an
aarch64 artifact built from the commit under test; the lane for that is
`.github/workflows/build-i2pr-arm64.yml`, whose artifact is pinned to the commit
it was built from. Registering the measurement as outstanding rather than
inferring it from the loopback lane is the point: the loopback lane's result is
**two** supporting classes and `CandidateReachable`, which is by construction one
class short of the publication gate. A loopback exchange cannot stand in for the
LAN measurement, and saying so here is cheaper than discovering it in a closure
review.

### 17.5 — 2026-12-02, WP8 measured; what the LAN actually said

This entry **supersedes §17.4's closing paragraph** ("WP8 is not done, and that
is why this plan has no closure record"): the measurement was taken, and the
closure record now exists.

The measurement ran on the three-host LAN with `ssu2.peer_test = true` on the
floodfill host, over two hours and eight minutes. The closure record
(`plans/closure/network-participation/550-status.md`) carries the full
requirement-to-evidence matrix; this entry records only what the plan itself
got wrong.

**Two of §14's three facts were met.** The floodfill host recorded 12
`DirectReachabilityConfirmed` outcomes from 13 attempts (the 13th refused with
`no_third_peer` before sessions had formed), first at 17:20:53 — 0.75 s after
the attempt started — and its supporting class count reached **four** at
17:20:08. Every attempt after the first completed within about a second of the
600-second cadence firing, so the composition is not fragile in the small: it
is a working production path.

**The third fact was refuted, and not for the reason §14 anticipated.** The role
was active from 17:10:52 and withdrew at 17:39:52 — one observation TTL — then
withdrew and re-activated **19 times** in the following 95 minutes, each time
re-activating about 30 s later. Every withdrawal carries
`reasons=[AddressUnqualified, ReachabilityUnconfirmed]`. That pair is what
`evaluate_normal_eligibility` produces when `readiness.material` is `None`:
both arms are false together only when the runtime produced **no** publication
material on that tick, which is not a statement about any one class.

So §14's escape clause — name the class that lapsed and why — is only half
satisfiable from this tree. The mechanism is nameable; the class is not,
because the reachability tracker exposes no class composition. That is Plan
547's Medium finding, and it is the reason this plan is closed with the residual
still open rather than re-scoped into new work: the missing thing is an
observability surface, not another producer.

**What the measurement does establish about this plan's own claim.** Class 1 is
no longer the missing producer. A confirmed exchange refreshed it every ten
minutes for the whole window, the count reached four, and the class-3 round trip
refreshed alongside it. Before this plan, the same host withdrew at the TTL
boundary because no exchange existed to refresh either fact. The flap that
remains is on the publication-material path and reproduces with the peer test
running perfectly.

**Two review findings changed the code before the measurement.** Both came from
an independent review of the diff and neither was visible to the lanes as
written:

1. **Charlie attested before it verified.** The Msg 2 arm bound the role, signed
   Msg 3 and queued it, and only then registered Alice's signing key — so a
   helper would sign a statement about where it sees Alice on a request it had
   never authenticated. The fix is `Ssu2RuntimeService::verify_peer_test_carrier`
   plus a reorder: resolve Alice's key from her validated record, verify the
   carried signature, and only then bind, sign and queue. No validated record
   means no answer, which leaves Alice's test to expire as `Inconclusive` — the
   honest outcome for an unverifiable request, and the reference's own
   behaviour. The lane gained `a_helper_verifies_the_requester_before_attesting`.
2. **R10 pinned `router.version`.** §4 says the version stays `0.9.62`, but a
   guard on that constant fails on the next legitimate promotion, which trains
   the next author to edit the guard. The pin was removed — the version claim is
   checked once by diff, like the manifest bytes it sits beside — and
   `specs/CONFORMANCE.md` now says so explicitly.

Three smaller changes came from the same review: `LiveTest` no longer derives
`Debug` (it names three peers, a nonce and an endpoint), a full signer cache is
counted in `refused_signer` instead of returning silently, and the central
expiry sweep now polls the peer-test table **alone**
(`poll_expired_peer_tests`) so a nonce expired by another table cannot end a
live exchange — the same class of defect as §17.3's second finding, found by
review rather than by a lane.
