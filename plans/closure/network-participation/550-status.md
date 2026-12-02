# Plan 550 closure — the SSU2 three-party peer test runs in production

**Status: closed.** The production three-party peer test is implemented, guarded
and measured. The measurement met two of §14's three acceptance facts and
refuted the third; the residual is named below and is **not** class 1's absence.

- Plan: `plans/implementation/network-participation/550-the-ssu2-three-party-peer-test-must-run-in-production.md`
- Commits: `d00ccab6` (implementation, lane, mesh, guard, docs, inventory),
  `39005a6f` (arm64 rebuild trigger), `f99379d9` (clippy `needless_borrow`)
- Measured artifact: CI run `46925975611` from `39005a6f`,
  `i2pr-linux-aarch64.tar.gz` sha256 `eaef8001ab6471a71b1d7f9c8f9b5bfac32d932131ad7d5649ff036a044d3bd6`,
  binary sha256 `0a9ac0a83e8b4ba64e19e25c3ab0b4cefed8828642bf8748347da6352bfae8d5`

## What the plan closed

Class 1 (`AuthenticatedPeerObservedExternalAddress`) had no steady-state
producer: it refreshed only inside a handshake, so a stable session fell to the
corroboration floor and the publication gate withdrew the floodfill role at
every observation-TTL boundary. The plan's claim was that the SSU2 in-band
three-party peer test — already implemented end to end in the transport and
coordinated in the runtime, but constructed by no daemon — is that producer.

It is. The daemon owns a `ThreePartyPeerTest` driver on its **existing** group
tick, holding only `&Ssu2RuntimeService`; the runtime owns the bounded inbox,
the out-of-session admission, the deadline and the two existing recorders. A
completed exchange records the round trip as class 3 and the peer's report of
where it sees this router as class 1, in that order, through
`record_peer_test_outcome_locked` and
`note_observed_external_address_locked`. Contradictions reach the
contradiction recorder; `Inconclusive` and `Rejected` record nothing. No signal
kind, class, floor, TTL, wire message, operator key, dependency or advertisement
changed; `router.version` is still `0.9.62` and the inventory's advertised
count is still zero.

## Implementation commits

| Commit | What it carries |
| --- | --- |
| `d00ccab6` | runtime production API, inbox, dispatch, recorders; daemon driver and wiring; recording lane, three-router loopback mesh, ten-rule guard; docs, inventory surface, registry and roadmap rows |
| `39005a6f` | the arm64 rebuild trigger for the measurement |
| `f99379d9` | `clippy::needless_borrow` in the verification seam — no behaviour change |

## Requirement-to-evidence matrix

| §4 invariant | Where it is enforced |
| --- | --- |
| one owner | guard R01 (`Ssu2PeerRelayService::new` exactly once, in the runtime); the driver holds no table |
| the observation is a distinct fact, existing recorder | guard R02 (class-3 then class-1, in that order; five signals, classes 0..=4, floor 2 unchanged) |
| the daemon writes no reachability | guard R03 (no signal, recorder, state or policy named in the driver) |
| a contradiction still vetoes | lane `a_contradicting_observation_is_the_firewalled_fact`; guard R05 (five typed outcomes, neutral arm is a no-op) |
| Charlie is never guessed | guard R06 (distinct from Alice and Bob; target and key from validated records) |
| admission bounds hold | guard R07 (`check_admission` before the parser); runtime codecs are the existing bounded ones |
| signers come from validated records | guard R08 (exactly one signer parameter flowing to the single-key verifier); lane `a_helper_verifies_the_requester_before_attesting` |
| no new infrastructure | guard R09 (no task, socket, timer or `async fn`; one `drive` call from the existing loop) |
| nothing advertised | guard R10 (no advertised peer-test surface, no new dependency edge, one `peer_test` switch per config struct) |
| predecessors are not rewritten | `peer_test_role_boundary` still passes 32/32 unmodified |

## Focused verification

All with `--test-threads=1` and `CARGO_TARGET_DIR` shared, `--locked`:

| Command | Result |
| --- | --- |
| `cargo test -p i2pr-daemon --test ssu2_three_party_peer_test` | 4 passed |
| `cargo test -p i2pr-daemon --test ssu2_three_party_peer_test_mesh` | 1 passed (three routers, loopback UDP, ~0.6 s) |
| `cargo test -p i2pr-daemon --test ssu2_three_party_peer_test_boundary` | 11 passed (10 rules, 10 inverted probes, tree pass) |
| `cargo test -p i2pr-daemon --test peer_test_role_boundary` | 32 passed |
| `cargo test -p i2pr-runtime --test ssu2_peer_relay` / `ssu2_controlled_peer_test` / `ssu2_local` | 7 / 3 / 19 passed |
| `cargo test -p i2pr-transport-ssu2 --all-targets` | 243 passed |
| `cargo fmt --all --check` | clean |
| `cargo clippy -p i2pr-runtime -p i2pr-daemon --all-targets --all-features -- -D warnings` | clean |
| `RUSTDOCFLAGS='-D warnings' cargo doc -p i2pr-runtime -p i2pr-daemon --no-deps` | clean |

The 74-step routine floor (the 72 standard steps plus this plan's three lanes
and Plan 521's guard) on `d00ccab6^`…`d00ccab6`:

| Run | Result |
| --- | --- |
| first | 72 passed, 2 failed — step 4 (`cargo test --workspace --all-targets`) and step 70 (`cargo deny check advisories`) |
| second (after the review fixes) | 71 passed, 3 failed — step 4, step 5 (clippy `needless_borrow`), step 70 |
| **final** (`f99379d9` + this record) | **73 passed, 1 failed — step 70 only** |

**Step 70 is pre-existing and time-dependent.** `cargo deny check advisories`
reports RUSTSEC-2026-0620, -0583, -0621 and -0622 against `ring`/`rsa` paths;
`bans` and `sources` pass, and `Cargo.toml`/`Cargo.lock` are byte-identical
across all three commits (`git diff --exit-code -- Cargo.toml Cargo.lock`
clean), so this plan neither introduced nor could fix it.

**Step 4 was load-flaky in the first two runs, not a regression.** Three different
`app_runtime_qualification` tests failed across the two runs
(`a_real_fixture_reaches_i2cp_over_the_private_gateway`,
`persisted_autostarts_reach_sam_and_i2cp_again_after_manager_restart`,
`an_oversized_frame_is_refused_rather_than_truncated`), and the first two pass
in isolation on the same tree (7.08 s and 40.18 s) after the mandated sibling and
static-fixture build. Plan 550 touches no app-runtime code. **Step 5 is fixed in
`f99379d9`**, and the final run above is that tree: step 4 and step 5 both pass
with the same `--test-threads=1` floor.

## Acceptance criteria (§14)

The measurement ran on the three-host LAN with `ssu2.peer_test = true` on the
floodfill host: **A** `192.168.182.20` (aarch64, floodfill, CI artifact above),
**B** `192.168.182.143` (x86_64, local debug build of `f99379d9`, sha256
`0ca2b77691b696927d0962ff352fe22644914f0bdf5f48f8e5d76d3d837ea3da`), **C**
`192.168.182.8` (aarch64, same artifact). Window: 17:09:52 → 19:18 UTC.

| §14 fact | Verdict | Evidence |
| --- | --- | --- |
| records `DirectReachabilityConfirmed` with an observed endpoint | **met** | 13 attempts, **12 confirmed** (`outcome="direct_reachability_confirmed"`), 0 mismatched, 0 inconclusive, 1 refused `no_third_peer` at 17:09:52 before sessions formed. First confirmation 17:20:53, 0.75 s after the attempt started. |
| the supporting class count reaches **four** | **met** | 17:20:08 `from=Some(Reachable) to=Reachable supporting_classes=4`. |
| `role="Active"` holds across **two** observation TTLs with no withdrawal | **not met** | active 17:10:52; first withdrawal 17:39:52 — **29 min**, one TTL — then **19 withdrawals and 20 activations** in the following 95 minutes, each re-activating ~30 s later. |
| if it withdraws, name the class that lapsed and why | **partly** | The reason set is `[AddressUnqualified, ReachabilityUnconfirmed]` on **all 19** withdrawals. That pair is what `evaluate_normal_eligibility` emits when `readiness.material` is `None` — both arms are false together only when the runtime produced **no** publication material on the evaluating tick. Which *class* lapsed cannot be named from the tree: the reachability tracker exposes no class composition, which is Plan 547's Medium finding and remains open. It is demonstrably **not** class 1's absence. |

### Why the failed fact is not Plan 550's defect

Class 1 *was* refreshed throughout: a confirmed exchange every 10 minutes for the
whole window (12 of them), and the class count reached four. The withdrawal
mechanism is on the publication-material path: the role controller re-evaluates
against a material that is `None` and reports the **stored** categorical reasons
(`status.reasons`, replayed per withdrawal by `plans/closure/network-participation/549-status.md`'s
reporting change), while `publication_material` logged its own refusal sample
only **3** times (last at 17:10:22). So the flap is a sampling/liveness property of
the gate, exactly the blocker Plan 547 recorded as High and assigned to the
reachability-observability item — not the class-1 producer this plan added.

**Honest limitation of that attribution:** without class composition in the
snapshot, "the material was absent" is inferred from the reason pair plus the
sample count, not observed. A successor that reports the composition would
settle it.

## Invariant review

Every §4 invariant is pinned by a rule with a probe that makes the rule fail on
purpose; the guard reads the workspace at test time and was verified to fail
closed on all ten mutations. Two deliberate design decisions:

1. **R10 pins structure, not bytes.** It does **not** digest `Cargo.toml` or
   `Cargo.lock`, and (after review) does not pin `router.version` either. Those
   are one-off claims checked by diff at handoff; a guard that pinned them would
   fail on the next unrelated dependency bump or version promotion, which
   teaches the next author to edit the guard instead of reading it.
2. **R02/R06 pin exact source snippets, including indentation.** They fail
   closed, but they are rustfmt-brittle: a legitimate reformat of those lines
   requires updating the pin. Recorded as a nit rather than fixed, because the
   risk is a maintenance annoyance and not a false pass.

## Failure, cancellation, restart and contention review

- An `Inconclusive` outcome is not a failure and records nothing; the lane and
  the guard both pin the neutral arm.
- A test that expires is polled out by **one** central sweep, counted in the
  existing `expirations` counter, and released. The sweep polls the peer-test
  table **alone** (`poll_expired_peer_tests`) so a nonce expired by
  `requester`/`introducer`/`target` cannot end a live exchange; the other
  tables keep their own poll.
- Cancellation is the service's; the driver holds no task. Shutdown refuses a
  new test rather than recording one.
- Admission refuses an unauthenticated flood before any crypto or table work, in
  both peer-test postures.
- Refusals and drops are counted by category, and no log line carries a peer
  hash, nonce, endpoint, key or payload.

## Migration and compatibility review

No wire change: msgs 1–7 and the out-of-session codecs already existed. No new
operator key (the existing `ssu2.peer_test` gates it, off by default), no
default moved, `router.version` unchanged, inventory unadvertised, both
manifests unchanged (`git diff --exit-code -- Cargo.toml Cargo.lock` clean
across the three commits). The only behavioural change is that a router with
`ssu2.peer_test = true` now also runs the three-party test — what the key was
always supposed to mean.

## Security review

- No secret is logged, serialized or cloned: the daemon signs, the runtime
  verifies with exactly one caller-supplied key, and `Ssu2IdentityMaterial` has
  no signing key.
- A helper **verifies before it attests**: Msg 2 carries Alice's signature and
  Msg 3 is Charlie's signed statement about where it sees Alice, so the request
  is checked against Alice's validated-record key first, and a request that does
  not verify produces no answer (`verify_peer_test_carrier`, reason key
  `signature-rejected`). This was a review finding and is now a lane test.
- `LiveTest` no longer derives `Debug`: it names three peers, a nonce and an
  endpoint. The driver's own `Debug` reports lengths.
- Charlie's target and every signing key come from validated `RouterInfo`
  records; the NetDB mutex is released before any runtime call.

## Limitations

- **The sustained floodfill role remains blocked** on the publication-material
  path (above), with the class attribution unobservable. Owner: the ssu2
  roadmap's reachability-observability item, as recorded by Plan 547's Medium
  finding. Not re-registered as a new plan number at the user's direction.
- **The measurement's artifact is `39005a6f`, not `f99379d9`.** The delta is
  one `&block` → `block` in a call that already had the reference;
  `git diff 39005a6f f99379d9` shows nothing else in `crates/`. Stated rather
  than glossed: the arm64 artifact was not rebuilt for a clippy-only change.
- **The lab NetDB had to be re-seeded out of band.** The persisted peer records
  were from 2026-11-13 and were not loaded as valid, so `examined=0` and no
  session formed until each host's `<data_dir>/export/<hash>` (Plan 544's path)
  was copied into the other two hosts' `netdb/routers/` and the routers were
  restarted. That is the documented out-of-band channel, used as designed, but it
  means the measurement began from a hand-seeded topology.
- **Helper-side counters are not logged.** `relays`/`answers` exist and the
  loopback lane asserts them, but no production log line reports them, so the LAN
  evidence for B and C is A's confirmed outcome rather than B's and C's counters.
- **The floor's single remaining failure is not this plan's** (step 70, the
  RUSTSEC advisory set, with the lock file unchanged).

## Findings by severity

### High — the floodfill role still does not hold

19 withdrawals in 95 minutes after one clean 29-minute activation, all with
`[AddressUnqualified, ReachabilityUnconfirmed]`, each re-activating ~30 s later.
The pair is the signature of `publication_material` returning `None` on the
evaluating tick. Class 1 is not the cause. Named here so the next plan starts
from the measurement rather than from the plan's hope.

### Medium — the reachability snapshot still has no class composition

Plan 547 raised it; this measurement needed it and could not answer the question
"which class lapsed". The withdrawal line can therefore only name an aggregate
reason set, and a stored one at that.

### Medium — the withdrawal line replays stored reasons

`status.reasons` is the last evaluation's set, so a withdrawal can report a
cause from before the material recovered. Useful for categories, not for timing.

### Low — R02/R06 whitespace brittleness

Recorded above under the invariant review.

### Low — a full signer cache is now counted, but still silent per peer

`register_signer` increments `refused_signer` when the cache is full or a record
is missing. That is enough for an operator to see the condition; it cannot name
which peer, by design.

## Roadmap disposition

`plans/subsystems/network-participation-roadmap.md` row 550 is **closed** with
this record. The residual sits on the roadmap's existing reachability-observability
entry; no new plan number was minted.

## Unblock audit

- Plan 548 (publication target bootstrap) is **unaffected**: it is about finding a
  floodfill to publish *to*, and this plan is about the class the floodfill needs
  to *serve*. The measurement shows the serving side now produces its class; the
  target side was never exercised (no publication cycle reached a target).
- Plan 549's path re-validation is **confirmed working in the same window**: class
  2 stayed available long enough for the count to reach four and for the state to
  remain `Reachable` in the reporter's view throughout.
- Plan 521's I2NP peer test **still runs** (26 completions in the window) and its
  guard is unmodified. §16's deferred question — whether it still earns its
  traffic now that the in-band test works — is answered negatively in one respect:
  its 5-minute cadence did not prevent the withdrawal, so it is not what holds the
  role.
