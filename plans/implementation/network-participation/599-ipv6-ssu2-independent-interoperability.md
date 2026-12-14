# Plan 599 — IPv6 SSU2 independent interoperability

**Status:** registered. Awaits an IPv6-capable lab lane host; no public IPv6
addressability claim.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-14.
**Depends on:** Plan 161 passed (SSU2 direct IPv4 interop; IPv6 structure
passed, `ssu2_ipv6_interop` retained as infrastructure-limited debt). The
SSU2 independent lane and exact-pinned i2pd 2.61.0
(`635b013a612ff47278ef02acf8580a28e10e26c5`) are available. Plan 490/520
closed the IPv6 address family qualification structures. Plan 599 is the
explicit debt owner named in the roadmap's Transports row.
**Posture:** Independent lab interop against the pinned i2pd reference. No
public I2P IPv6 claim.

## 1. Objective

Run one independent SSU2 session over IPv6 between i2pr and exact-pinned
i2pd 2.61.0, authenticate the session, and exchange one bounded I2NP message
(or a RouterInfo-kind lookup answered on that session) with no IPv4 fallback.
Record sanitized evidence in the lane's existing format, closing the
`ssu2_ipv6_interop` debt at the independent-interoperability level without
claiming public IPv6 addressability.

## 2. Why ready

The SSU2 runtime and codec have IPv6 structure (Plan 161 closure:
`ssu2_ipv6_structure = passed`, `ssu2_ipv6_interop =
infrastructure-limited-debt`; Plan 154 allowed independent IPv6 interop to
remain debt when hosted infrastructure lacked it). The tree already supports
IPv6 bind/address qualification, IPv6 family caps, and dual-family socket
testing. The independent SSU2 lane already runs the pinned i2pd reference
over IPv4 and its runner/config are source-controlled. The remaining gap is
an IPv6 lab run and the evidence rule that a missing IPv6 environment fails
closed rather than silently reuses IPv4.

This plan does not require a public IPv6 uplink or a second i2pr router: the
independently implemented pinned i2pd process is the peer, on IPv6 loopback or
an authorized IPv6 lab link. If the environment has no usable IPv6 loopback or
mapped IPv6 socket, the plan records that environment limit and does not claim
pass.

## 3. Current implementation evidence

- `plans/closure/ssu2/161-status.md` — records
  `ssu2_ipv6_structure = passed` and `ssu2_ipv6_interop =
  infrastructure-limited-debt`.
- `docs/architecture/` SSU2 deep-dive and `plans/subsystems/ssu2-roadmap.md`
  — IPv6 structure and socket separation exist; IPv4 interop is proven.
- `tests/integration/ssu2/run-independent.sh` and
  `crates/i2pr-runtime/tests/ssu2_independent.rs` — the existing
  ignore-gated independent lane and checker pattern.
- `crates/i2pr-transport-ssu2/src/` — IPv6 address parsing/qualification
  and family caps exist; `crates/i2pr-runtime/src/` has separate v4/v6 socket
  slots and bound-family handling (Plans 522/525).
- No plan-of-record existed for the IPv6 debt before this registration.

## 4. Invariants

1. **Independent implementation, no self-composed substitution.** The peer
   is exact-pinned i2pd 2.61.0; i2pr-to-i2pr loopback is not this plan's
   evidence.
2. **Actual IPv6 on the wire.** The session and the I2NP exchange use IPv6
   endpoints/sockets; IPv4 is disabled or refused as fallback, and the
   evidence records the address family. A run whose only session is IPv4 is
   not a pass.
3. **Fail closed on missing environment.** An explicit run without IPv6
   capability fails; routine CI may skip the ignored test but does not print a
   pass or fabricate a peer.
4. **No advertisement or default change.** `router.version` stays
   `0.9.62`; defaults stay off; no public IPv6 claim, no announcement, no
   reference-router patch; `Cargo.toml`/`Cargo.lock` unchanged.
5. **Sanitized evidence only.** Counts, family indicators, prefixes/hashes;
   no keys, raw RouterInfo, payload, or unredacted endpoints.

## 5. Scope

### 5.1 In scope

- Extend or add the ignore-gated independent SSU2 IPv6 lane invocation using
  the pinned i2pd build and an IPv6 loopback/lab configuration; verify the
  runner does not silently fall back to IPv4.
- Deterministic socket/address tests needed to make the lane's IPv6 assertion
  exact (family of bound socket, family of dialed peer, family of session).
- A sanitized evidence file and checker/self-test following the existing
  independent-lane evidence rules, with negative controls for IPv4-only and
  missing-environment runs.
- One authorized lab run and a closure that either passes with IPv6 evidence
  or records the environment limit as debt (not as pass).

### 5.2 Out of scope

- Public IPv6 addressability, IPv6 publication/advertisement on the public
  network, or IPv6 transit/floodfill qualification.
- NTCP2 IPv6, PQ/IPv6 combinations, or SSU2 v3/v4.
- Any local network/namespace/root topology or reference-router patch.

### 5.3 Explicitly refused

- Reusing the IPv4 lane's evidence as IPv6 evidence.
- A missing-env early success or an unlabeled skip.
- Claiming public IPv6 reachability or changing a support `advertised`
  flag without tested evidence.

## 6. Required production changes

None expected for the wire protocol; a source defect found in the IPv6
address/bind/dial path is fixed inside this plan with a deterministic
regression and rerun once. No new crypto or wire format is added.

## 7. Work packages

1. **WP1 — environment probe and lane config.** Add an explicit IPv6
   availability check and lane configuration for the pinned i2pd peer on
   `::1`/authorized IPv6 lab addresses; make absence fail closed.
2. **WP2 — runner/test.** Adapt the independent lane to assert IPv6 endpoint,
   socket, and session family, perform one RouterInfo-kind lookup or bounded
   I2NP exchange, and refuse IPv4 fallback.
3. **WP3 — evidence checker.** Sanitized fields (tier, reference version/commit,
   family=ipv6, session_authenticated, i2np_exchange, ipv4_fallback=0,
   router_version=0.9.62, advertised=0) and self-test negative controls.
4. **WP4 — one authorized run and closure.** Run the lane, record pass or the
   named environment limit, and update the roadmap/support debt wording only
   for what was observed.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** Missing IPv6 environment, handshake failure, or an IPv4-only
session is a named failure/blocked outcome; the lane does not fall back to
IPv4 and call it passed.

**Cancellation.** The lane has a bounded deadline and shuts down both
processes cleanly.

**Restart.** One bounded attempt; a source fix gets a deterministic
regression and one rerun.

**Contention.** Ports are dedicated to the lane; no public I2P traffic is
used.

## 9. Compatibility and migration

No wire, config schema, or default change. IPv4 lanes and loopback tests keep
their behavior. Support inventory wording changes only if IPv6 independent
interop actually passes, and never raises `advertised` above tested
evidence.

## 10. Required tests

- IPv6 address/bind/dial tests proving the runtime selects the IPv6 socket
  and refuses an IPv4-only peer in the IPv6 lane.
- Lane negative controls: missing IPv6 fails closed; IPv4-only log rejected;
  reference version mismatch rejected.
- Deterministic evidence checker self-test passes.

## 11. Verification commands

```text
cargo test --locked -p i2pr-transport-ssu2 --all-targets
cargo test --locked -p i2pr-runtime --lib -- --test-threads=1
bash scripts/check-ssu2-vectors.sh
cargo test --locked -p i2pr-runtime --test ssu2_independent -- --ignored --exact --test-threads=1
```

The exact lane script is the IPv6 independent runner added by this plan; the
ignored test fails closed without the pinned i2pd and IPv6 environment.

## 12. Documentation

Update the SSU2 roadmap and architecture deep-dive to distinguish IPv6
structure, independent IPv6 interop, and public IPv6 addressability; update
the evidence lane documentation and support inventory only after the run.

## 13. Acceptance criteria

Pinned i2pd 2.61.0 and i2pr establish an authenticated SSU2 session over IPv6
and exchange one bounded I2NP message/lookup answer, with
`ipv4_fallback=0` and sanitized evidence accepted by the checker; or a
blocked closure naming the environment limit with no pass claimed. All
focused deterministic tests and the checker self-test pass.

## 14. Stop conditions

- The lane silently uses IPv4 or self-composed i2pr.
- Missing IPv6 environment is treated as a pass or an unlabeled skip.
- A reference-router patch, root/namespace/VM topology, or public IPv6
  advertisement is required.
- The reference pin would change without a new plan.

## 15. Closure evidence required

The sanitized lane evidence file (or blocked environment record), the checker
self-test output, focused test outputs, and a closure naming the exact
observed family and reference pin.

## 16. Handoff notes

Plan 161's closure is the debt authority; the existing IPv4 independent lane
is the pattern to mirror. Keep public IPv6 addressability out of scope and
never relabel an IPv4 result. The four deferred support surfaces and the
public trial line are not this plan's subject.
