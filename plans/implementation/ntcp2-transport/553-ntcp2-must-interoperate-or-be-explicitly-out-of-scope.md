# 553 — NTCP2 must interoperate or be explicitly out of scope

**Status: closed** (2026-12-05; decision + guard, no production change). **Subsystem:** ntcp2-transport.
Closure: `plans/closure/ntcp2-transport/553-status.md`
(`decided-ssu2-only-production-posture`).
**Classification:** capability decision + bounded corrective.

Long-term references: `specs/CONFORMANCE.md` (§ evidence tiers, NTCP2 rows),
`specs/support.toml`, `GUARDRAILS.md`. Related ADRs: ADR 0026.

Depends on: the retained/stopped NTCP2 chain — Plans 410–424 (stopped), 446/455/457
(blocked), 456/459/460 (passed at controlled scope). No hard dependency is open, because
this plan's first deliverable is a **decision**, not another attempt.

## 1. Objective

Either the router's NTCP2 implementation interoperates with the pinned reference at the
scope the evidence rules require, or the tree records an **explicit SSU2-only production
posture** — and in that case the router never publishes an NTCP2 address and never
advertises the transport.

## 2. Why ready

The chain is stopped, not open: every later attempt needs a *new* scope, and the planning
rules forbid re-running unchanged inputs. Two facts make a decision possible now: the
controlled-scope passes (456/459/460) establish that the owner lifecycle and a controlled
initiator path work, and the conformance table still scores both directions as
`pending` (`specs/CONFORMANCE.md:3113-3114`, "family duplicate", "optional"). The gap is
therefore precisely "no normal-scope stock interop", which is decidable.

## 3. Current implementation evidence

- `[ntcp2] enabled` defaults **false** (`crates/i2pr-daemon/src/config.rs:1086`).
- Plan 101 refused every NTCP2 activation outside the explicit private-LAN qualification
  profile (`specs/CONFORMANCE.md:1031-1041`).
- The retained development result is localized at the noise-authenticated stage
  (`plans/closure/ntcp2-transport/099-status.md`). **WP1 re-reads that record and Plan
  101's before any attempt**; this plan does not restate their findings as assumptions.
- The stopped rows record the boundaries: 410–424 (stopped), 446 (isolated normal-daemon
  control not established), 455/457 (stock-to-i2pr and dual-family continuity blocked).

## 4. Invariants that must not regress

1. **No reference is patched or vendored**, and the pins stay frozen: i2pd `2.61.0`
   (`635b013a…`), Java I2P `2.13.0` (`9134f808…`).
2. **No public-network routine traffic**, no root, no namespaces, no containers.
3. **Environment-gated tests are `#[ignore]`-gated** and **fail** when their environment is
   missing — never silently pass (`|| true`, `continue-on-error` and filename filtering
   stay forbidden).
4. **No advertisement without evidence**: an NTCP2 address appears in a published
   RouterInfo only if the evidence supports it; otherwise it never appears.
5. **Raw reference logs are never evidence**; only sanitized counts and hashes do.
6. The SSU2 product path is not modified to make an NTCP2 lane green.

## 5. Scope

**In:** a decision audit from the closure records; an offline, source-locked localization
of the failure point against the pinned i2pd; **one** controlled attempt within a stated
budget if the audit identifies a *new* mechanism; and the resulting record — either an
interop pass or the explicit posture.

**Out:** extending the stopped chain with another diagnostic plan; a new harness; patching
the reference; any advertisement change; Java qualification (a separate blocked lane).

## 6. Required production changes

Either **none** (the posture decision is a documentation change), or the specific production
fix the audit localizes — which must be named before WP3 begins. A fix that changes the
NTCP2 wire, the Noise transcript, or the address format requires an ADR first.

## 7. Work packages (ordered)

1. **WP1 — decision audit (offline).** Re-read 099, 101, 424, 446, 455 closures and the
   conformance rows. Produce a table: what was proven, what was not, and which mechanism is
   still unattributed.
2. **WP2 — source-locked localization.** Against the pinned i2pd tree, identify the exact
   peer-side condition that fails. If WP1+WP2 do not identify a **new** mechanism, stop at
   the boundary and go to WP4.
3. **WP3 — one controlled attempt.** Only if WP2 names a new mechanism. State the attempt
   budget up front (one), the narrow success oracle, and the first-failure owner. Sanitized
   evidence only.
4. **WP4 — record the decision.** Either the interop result, or the SSU2-only posture with
   its consequences (no NTCP2 address, no advertisement, conformance rows updated).
5. **WP5 — guard.** Assert the posture: with NTCP2 unqualified, no production path emits an
   NTCP2 address and no support row for it is advertised.

## 8. Failure, cancellation, restart, contention

The audit and localization are offline and cannot fail closed on the network. WP3 is
single-shot; a failure ends the attempt and produces WP4, not a retry. Cancellation leaves
no partial production state because the default posture is unchanged until WP4.

## 9. Compatibility and migration

An SSU2-only posture removes nothing that is currently advertised (nothing is). If
interoperability is established, the change is additive and gated on evidence; `router.version`
stays `0.9.62` either way. No configuration default changes.

## 10. Required tests

- Guard: no NTCP2 address is emitted while the transport is unqualified.
- Guard: the conformance rows and the posture agree (no `passed` token without a closure).
- If WP3 runs: the environment-gated lane with `--ignored --exact` and a missing-env
  failure row.

## 11. Exact verification commands

```text
cargo test --locked -p i2pr-daemon --test ntcp2_private_lan_qualification -- --test-threads=1
cargo test --locked -p i2pr-transport-ntcp2 --all-targets
bash scripts/check-ntcp2-vectors.sh
bash scripts/check-ntcp2-interoperability.sh
cargo fmt --all --check
```

## 12. Documentation updates

`specs/CONFORMANCE.md` (the decision and the posture), `specs/support.toml` (status and
notes, advertised = false unless evidenced), `docs/operations/ntcp2-private-lan-qualification.md`
only if the procedure changes, and the ntcp2-transport roadmap §7 row.

## 13. Acceptance criteria

1. A written decision exists, derived from the closure records and (if attempted) executed
   evidence — not from prose.
2. Either stock interop is established at a stated scope, or the tree states SSU2-only for
   production and the guard proves no NTCP2 address can be published.
3. No reference is patched; pins are unchanged; no forbidden lane construct is introduced.
4. Nothing is advertised.

## 14. Stop conditions

Stop after WP2 if no new mechanism is identified; stop after WP3's single attempt if it
fails. Both stops produce WP4 — they do not authorize another plan in the same chain.

## 15. Closure evidence required

The audit table, the localization with the pinned source's file and line, the attempt
transcript if any (sanitized), the posture decision, and the guard's negative controls.

## 16. Handoff notes

This is the plan that ends the chain's ambiguity. Do not reopen 410–424; do not spend a
second attempt on unchanged inputs; do not describe SSU2-only as a limitation if it is the
recorded, tested posture — describe it as the posture, with its consequences.
