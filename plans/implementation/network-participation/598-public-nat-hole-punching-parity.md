# Plan 598 — public NAT hole-punching parity

**Status:** registered. Awaits an operator-authorized firewalled public host
and Plan 574's join record.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-14.
**Depends on:** Plans 523–526 (SSU2 introducer form, acquisition, publication
and role), 529–537 (observed-address corroboration, bound-address evidence,
the relay requester/target roles, the introduced session and tunnel), and 550
(the production three-party peer test) passed in controlled/private-LAN lanes.
Plan 574 is registered; Plan 577 is blocked at `peer-test-not-confirmed`.
Plan 572 is blocked. The current trial host is port-forwarded and is not a
firewalled host. No second i2pr router may be started.
**Posture:** Public I2P with an operator-supplied firewalled public host.

## 1. Objective

On one authorized public run from a firewalled host, this router reaches a
public peer through an introducer: the authenticated SSU2 session is
established via the specification's RelayIntro/hole-punch path, not by
inbound port forwarding, and the evidence records that the session was
introduced without publishing a direct host. The run covers the router's own
firewalled posture (introducer-only publication, relay-tag request, RelayIntro
answer, hole punch, and a live data-phase message) and records the first
failing owner if it stops.

## 2. Why ready

The mechanisms exist and were proven in controlled lanes: Plan 525 publishes
the validated introducer set in the specification's introducer-only form;
Plan 524 asks a peer for a relay tag; Plans 531–534 route a peer to an
introducer, answer RelayIntro, establish the session, and build a tunnel
toward the peer reached through the relay; Plan 550 runs the production
three-party peer test. Plan 574's closure/registration owns the public join,
and Plan 577 owns confirmed peer-test reachability. What is absent is the
public, firewalled evidence: the roadmap's Transports row still names the
dial scope and the firewalled public half, and Plan 574 §5.2 explicitly says
this router must reach Java I2P/i2pd hole-punching parity in a later plan.

The 2026-12-14 review found no plan-of-record for that parity; this plan is
the registered owner. The public trial host has TCP/UDP 17654 forwarded and
therefore cannot produce a firewalled result; an authorized firewalled host
or an operator-controlled unforwarded binding is a hard environment
precondition. No production change is authorized in advance; a source defect
found by the authorized run is fixed inside this plan with a deterministic
regression.

## 3. Current implementation evidence

- `crates/i2pr-runtime/src/ssu2_peer_relay.rs` — `on_hole_punch` and the
  relay requester/target machinery; Plan 531 §3.3 recorded the seam and
  Plan 531's closure wired the producer and route.
- `crates/i2pr-daemon/src/relay_requester.rs`,
  `crates/i2pr-daemon/src/relay_target.rs`, and
  `crates/i2pr-daemon/src/ssu2_relay_roles.rs` — production role owners;
  Plans 524/531–537 passed their controlled lanes.
- `crates/i2pr-daemon/src/relay_session_peer.rs` — the establishment
  observation consumed by the exploratory driver (Plan 532–534).
- `crates/i2pr-runtime/src/ssu2_runtime.rs` —
  `introducer_publication_material` and the reachability floor; a
  non-Reachable router publishes the introducer-only form.
- `plans/closure/network-participation/577-status.md` — the public
  peer-test path never installed `confirmed_external`; this plan does not
  claim Plan 577's outcome or repeat its run as a peer-test replacement.
- `plans/implementation/network-participation/574-demonstrate-the-router-joined-the-public-network.md`
  §5.2 — names hole punching as a later plan.

## 4. Invariants

1. **Introduced, not port-forwarded.** The successful session must be
   established through RelayIntro/hole-punch exchange with a public
   introducer; a direct inbound connection to a forwarded port is not this
   plan's evidence. The evidence records whether the host was firewalled and
   which path established the session.
2. **No fabricated direct host.** The firewalled router publishes the
   introducer-only form or withholds a direct host; `publish_bound_address`
   stays false and no LAN/loopback host is published. `record_has_publishable_direct_address`
   must not be bypassed.
3. **No new advertisement.** The router does not advertise `C`/`R`/`f`;
   `router.version` stays `0.9.62`; any capability letter is behind the
   existing opt-in/gates and tested subset. Nothing is advertised by this plan.
4. **One process, one peer family.** No second i2pr router is launched. The
   introducer and target peers are routers already on the public network.
5. **Bounded attempt and sanitized evidence.** One authorized run with an
   attempt budget; only counts, 8-character peer prefixes, and booleans reach
   evidence. No raw RouterInfo, address, key, or payload.
6. **Fail closed on missing environment.** A missing firewalled host or
   missing public egress fails the run; no loopback/RFC1918 substitution and no
   early-success skip.

## 5. Scope

### 5.1 In scope

- An ignore-gated public lane for a firewalled host (config: SSU2 enabled with
  public bind/dial, external host withheld or peer-test-declared, introducer
  request/relay roles as required by the tested posture, no port forwarding).
- Deterministic regression coverage for the exchange on the controlled mesh
  (requester/target/introducer roles, RelayIntro/HolePunch correlation,
  session authentication, and session close).
- A sanitized evidence checker with self-test and negative controls (direct
  port-forward evidence rejected, loopback/RFC1918 rejected, missing
  firewalled verdict rejected).
- A closure that records either the introduced session/data-phase result or
  the named stop.

### 5.2 Out of scope

- Changing the public trial host's port forwarding to fake a firewall.
- Plan 577's confirmed-external-host run and Plan 572's R2-public run.
- NTCP2, SAM/I2CP/service tunnels, outproxy, and multi-hop client traffic.
- Declaring hole punching generally supported or advertising any capability.

### 5.3 Explicitly refused

- A direct inbound session to a forwarded address presented as hole punching.
- Starting i2pd/Java I2P or a second i2pr router to create the peer.
- Publishing a LAN/loopback address or flipping an advertisement default.
- Editing Plan 577/574 closure records or silently merging their claims.

## 6. Required production changes

None authorized in advance. If the authorized run localizes a source defect
in the introducer/relay/hole-punch path, fix it inside this plan with a
deterministic regression that opens no public socket, then rerun the single
authorized attempt once. Do not weaken correlation, reachability, or
admission checks.

## 7. Work packages

1. **WP1 — preconditions and lane config.** Document and assert the
   firewalled-host precondition, public egress, introducer-capable public
   peers, and the no-port-forwarding rule before any socket.
2. **WP2 — deterministic coverage.** Re-run the controlled relay/hole-punch
   tests relevant to the selected public roles and add any missing regression
   for the exact failure boundary; verify no second router and no inbound bind.
3. **WP3 — one authorized public run.** One bounded attempt; collect only
   sanitized counts and prefixes; stop on the first failure owner with a named
   outcome.
4. **WP4 — checker and closure.** Implement the evidence checker with
   self-test and negative controls; write the closure with the observed path
   or the named stop.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** Missing firewall/egress environment fails before traffic. A
missing introducer-capable peer, refused relay, failed hole punch, or
unauthenticated session is a named result, not a retry loop. A single
source-fix rerun is allowed only when a deterministic regression proves the
fix.

**Cancellation.** The run has a declared deadline and stops cleanly; a line
after shutdown does not count.

**Restart.** One process per run; a restart needs a new authorization and its
own preconditions.

**Contention.** The trial data directory/identity is not replaced; no second
i2pr process runs.

## 9. Compatibility and migration

No wire or config schema change in advance; any fix preserves existing
introducer/relay formats and the `router.version` / advertisement posture.
Historical closure records remain unchanged.

## 10. Required tests

- Deterministic relay requester/target/introducer exchange with a
  hole-punch-induced session and one data-phase message, including negative
  correlation cases.
- Evidence checker self-test: accepts the firewalled introduced fixture;
  rejects direct port-forward, loopback/RFC1918, missing firewalled verdict,
  and missing authenticated session.
- The live lane fails closed when its environment is absent.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib relay -- --test-threads=1
cargo test --locked -p i2pr-runtime --test ssu2_peer_relay -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib ssu2_introducer -- --test-threads=1
cargo test --locked -p i2pr-daemon --test ssu2_introducer_request_boundary
bash scripts/check-ssu2-vectors.sh
```

The live command is the authorized firewalled-host lane, not routine CI.

## 12. Documentation

Document the firewalled-host precondition, the public hole-punch lane, and
its sanitized fields in `docs/operations/` and the roadmap; state clearly
that a port-forwarded host cannot produce this evidence. Update the roadmap
Transports row after closure only for what was observed.

## 13. Acceptance criteria

A sanitized evidence file shows a firewalled host, introducer/hole-punch
exchange, an authenticated SSU2 session established without a direct published
host, and one data-phase I2NP exchange; or a blocked closure naming the first
failing owner with the preconditions met. No advertisement, no second router,
no direct-host fabrication, and all deterministic tests/checker self-tests
pass.

## 14. Stop conditions

- No authorized firewalled host/precondition exists: stop before traffic and
  record blocked.
- The run requires port forwarding, a second router, a public advertisement,
  or a direct-host fabrication.
- A fix would weaken correlation/reachability/admission or edit a historical
  closure.
- The attempt budget is exhausted.

## 15. Closure evidence required

The sanitized evidence file/checker output, deterministic test outputs, the
precondition record, and a closure naming the exact stop or the introduced
session result with counts/prefixes only.

## 16. Handoff notes

The closed controlled mechanisms are in Plans 523–537 and 550; Plan 574 owns
the public join and Plan 577 owns confirmed peer-test reachability. The trial
host's forwarded ports mean this plan needs a distinct operator-authorized
firewalled host. Do not reuse a direct session as hole-punch evidence.
