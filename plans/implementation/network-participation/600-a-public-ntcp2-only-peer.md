# Plan 600 — a public NTCP2-only peer

**Status:** registered. Awaits a live public router that publishes only NTCP2
(or a recorded blocked scan result).
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-14.
**Depends on:** Plan 580 passed (public NTCP2 peers are dial candidates),
Plan 582 passed (either-transport answer), Plan 583 passed (NTCP2-first
participant delivery), Plan 585 passed (exploratory first hop on NTCP2), and
Plan 570 passed (the SSU2 pool's `skipped_no_ssu2` counter). Plan 574 is
registered. Plan 577 is blocked on peer-test-not-confirmed and is not a
dependency unless the run needs a confirmed address. No second i2pr router.
**Posture:** Public I2P. The peer is a router already on the network.

## 1. Objective

Show, and repair if needed, that a peer whose validated RouterInfo publishes
only NTCP2 (no qualified SSU2 address) is usable by this router: selected as
an NTCP2 dial candidate, authenticated on an inbound/outbound NTCP2 session,
and used for one participant I2NP exchange (and, where the run reaches it,
an exploratory first hop). The SSU2 pool continues to count such a peer as
`skipped_no_ssu2`, which is a counted skip rather than a failure or a
fabricated SSU2 endpoint.

## 2. Why ready

Plans 580/582/583/585 proved NTCP2 selection, authentication, participant
delivery, and an exploratory first hop on peers that also published SSU2.
The 2026-12-09 live runs recorded `ntcp2_only_routers=0`; Plan 583's closure
explicitly says an NTCP2-only router is not a pass condition. Plan 570/583
notes the SSU2 pool still counts an NTCP2-only router as
`skipped_no_ssu2`. The review of 2026-12-14 found no plan-of-record for
proving (or bounding) this peer-mix case; this plan is the owner.

## 3. Current implementation evidence

- `crates/i2pr-daemon/src/peer_pool.rs` and
  `crates/i2pr-daemon/src/netdb_participation.rs` — SSU2 pool admission
  counts `skipped_no_ssu2` for a record without a qualified SSU2 address;
  the NTCP2 candidate/delivery path is separate and Plan 580/583 already
  dials qualified NTCP2 addresses.
- `crates/i2pr-daemon/src/ntcp2_activation.rs` and the NTCP2 delivery
  registry — public NTCP2 dial/selection and delivery preference exist.
- `plans/closure/network-participation/583-status.md` and
  `585-status.md` — manual 2026-12-09 runs; both peers also published SSU2;
  `ntcp2_only_routers=0`.
- `plans/closure/network-participation/570-status.md` — the skip is counted
  rather than treated as a profile error.
- The exploratory peer-selection/module may assume SSU2 for some paths;
  WP1's deterministic NTCP2-only fixture is the first check of that.

## 4. Invariants

1. **No fabricated peer.** The live evidence names a real public router whose
   validated RouterInfo has only NTCP2; no fixture record is presented as a
   live peer and no second i2pr router is started.
2. **No SSU2 address is invented or required.** The SSU2 pool's
   `skipped_no_ssu2` skip stays counted; a missing SSU2 address must not be
   coerced into a fake endpoint or treated as a protocol failure.
3. **NTCP2 remains opt-in and non-advertised.** The trial profile's
   `public_dial`/public NTCP2 posture is unchanged; defaults stay off;
   `router.version` stays `0.9.62`; no support advertisement.
4. **Bounded, sanitized evidence.** One bounded run; only counts and
   8-character prefixes; no raw RouterInfo, host, key, or payload.
5. **Zero candidates is a recorded result.** If the reseed bundle contains
   no NTCP2-only peer, the plan records a blocked closure with the scan count
   and does not pass.

## 5. Scope

### 5.1 In scope

- A deterministic offline fixture with an NTCP2-only validated RouterInfo
  proving selection, participant delivery routing, and exploratory
  peer-selection behavior, with a regression if a path still requires SSU2
  where NTCP2 should suffice.
- A bounded live run over the trial data directory that scans the reseeded
  validated store for NTCP2-only peers, counts them, and on finding one
  establishes an authenticated NTCP2 session and records one participant
  I2NP exchange (and exploratory hop if observed).
- Sanitized evidence file/checker self-test and a closure naming the result.
- Any necessary source fix inside this plan, with deterministic regression,
  if the deterministic fixture or live run localizes a defect.

### 5.2 Out of scope

- Changing the SSU2 pool to treat NTCP2-only peers as SSU2 candidates.
- Plan 587's indexer fetch, Plan 595's transit window, and Plan 577's
  peer-test confirmation.
- Advertising NTCP2 or changing any default/support row.

### 5.3 Explicitly refused

- Fabricating or injecting an NTCP2-only peer into live evidence.
- Starting i2pd/Java I2P or a second i2pr router as the peer.
- Dropping the `skipped_no_ssu2` counter or hiding the skip.
- Relabeling a dual-transport peer as NTCP2-only.

## 6. Required production changes

None authorized in advance. If the deterministic NTCP2-only fixture or the
authorized live run shows a selection/delivery path refusing solely because
the peer lacks SSU2, fix that path inside this plan with a regression that
does not open a public socket; do not weaken a qualification or advertisement
gate.

## 7. Work packages

1. **WP1 — deterministic NTCP2-only fixture.** Build/validate an NTCP2-only
   RouterInfo fixture and drive candidate selection, NTCP2 dial target
   admission, participant delivery, and exploratory peer selection through
   the production seams; fix any SSU2-only assumption.
2. **WP2 — one bounded live run.** Count NTCP2-only peers in the reseeded
   validated store; if present, establish one session and record the
   participant I2NP exchange (and exploratory result if any); if absent,
   stop blocked with the count.
3. **WP3 — checker and closure.** Sanitized evidence checker with negative
   controls (dual-transport peer rejected as NTCP2-only, missing session,
   missing I2NP) and closure.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** No NTCP2-only candidate in the live store is a recorded blocked
outcome, not a pass. A refused dial/session is a named outcome with the
first failing owner. Attempts stay bounded to the plan's single authorized
run (plus one source-fix rerun).

**Cancellation.** The run has a bounded deadline and stops cleanly; lines
after shutdown do not count.

**Restart.** One process per run, same trial data directory; no identity
replacement.

**Contention.** No second router/app and no public socket in deterministic
tests.

## 9. Compatibility and migration

No wire or config schema change; NTCP2 and SSU2 defaults stay off and
non-advertised. The SSU2 skip counter and existing peer-mix accounting stay
unchanged unless a source fix corrects an NTCP2-only refusal and is covered
by tests.

## 10. Required tests

- Deterministic NTCP2-only fixture: selected as NTCP2 candidate and delivered
  to, while the SSU2 pool records `skipped_no_ssu2`; a dual-transport peer
  is not counted as NTCP2-only.
- Evidence checker self-test negative controls.
- Live run fails closed without the trial environment.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib peer_pool -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib netdb_participation -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib ntcp2 -- --test-threads=1
cargo test --locked -p i2pr-daemon --test public_join_reseed_boundary
```

The live lane is the bounded public run on the trial data directory.

## 12. Documentation

Document the NTCP2-only peer-mix result and the `skipped_no_ssu2` accounting
in the public-trial README/roadmap. Keep support inventory unchanged; no
advertisement is added.

## 13. Acceptance criteria

Either a sanitized live evidence file shows an NTCP2-only public peer
(8-character prefix), authenticated NTCP2 session, and one participant I2NP
exchange (and exploratory hop if reached), with the SSU2 skip count preserved;
or a blocked closure records the scanned store counts and names
`no-ntcp2-only-peer`. Deterministic fixture tests and checker self-test pass.

## 14. Stop conditions

- The live run would need a fabricated peer, a second router, or a port
  forwarding change to manufacture an NTCP2-only peer.
- A fix would weaken an admission/qualification gate or advertise NTCP2.
- The live attempt budget is exhausted or the environment is absent.

## 15. Closure evidence required

The sanitized evidence or blocked scan record, deterministic test/checker
outputs, and a closure naming the observed or absent NTCP2-only peer count and
the first failing owner if any.

## 16. Handoff notes

Plan 583's closure explicitly excludes NTCP2-only peers from its pass; Plan
570 owns the `skipped_no_ssu2` counter. Keep NTCP2 candidate admission and
SSU2 pool skip distinct. Plan 599 owns IPv6, Plan 598 hole punching.
