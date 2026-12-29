# 555 — a production release must ship with a green advisory gate

**Status: closed** (2026-12-05; implementation `4ae3a272`). **Subsystem:** workspace-foundation.
Closure: `plans/closure/workspace-foundation/555-status.md`
(`passed-advisory-gate-green-by-real-bumps-packaging-and-offline-health-surface`).
**Classification:** infrastructure + polish, with one security gate.

Long-term references: `GUARDRAILS.md` (Secrets/dependencies), `AGENTS.md` (routine floor),
`specs/CONFORMANCE.md`. Related ADRs: none required for packaging; a dependency bump follows
the existing review rule.

Depends on: nothing open. Plan 365's CI-validity guard and Plan 372's tooling-inventory
guard are closed and stay untouched.

## 1. Objective

The routine floor's **advisory gate is green** (or carries a dated, owned exception), a
**documented artifact installs a loopback-only router**, and an operator can read the
router's health **without a debugger or a network listener**.

## 2. Why ready

All three gaps are measured, not assumed: the floor's advisory step fails today, no
packaging directory exists, and no metrics surface exists. Nothing here needs a protocol
decision, and none of it depends on the blocked external lanes.

## 3. Current implementation evidence

- `cargo deny check advisories` fails on the final Plan 550 floor with RUSTSEC-2026-0620,
  -0583, -0621 and -0622 against `ring`/`rsa` paths; `bans` and `sources` pass and
  `Cargo.toml`/`Cargo.lock` are byte-identical
  (`plans/closure/network-participation/550-status.md`).
- No `packaging/`, `deploy/` or `contrib/` directory exists; there is no `SECURITY.md`
  and no `CHANGELOG.md`.
- No Prometheus or `/metrics` surface exists in `crates/`, `docs/` or `specs/`. The
  console is read-only and loopback-only (`docs/architecture/overview.md` §6).
- `fuzz/` exists with 26 targets; nothing in the tree states that they run continuously.

## 4. Invariants that must not regress

1. **The advisory gate is not weakened.** No `ignore` without a dated, owned, expiring
   entry; no removal of the check; no `|| true`.
2. **No listener is added**, and no existing listener gains a non-loopback default.
3. **No root, no namespaces, no containers** as a routine install requirement.
4. **No dependency is added or upgraded without the existing review** (purpose, transitive
   impact, `unsafe`, features, license); workspace versions stay centralized.
5. **MSRV 1.89 remains satisfied** for the locked graph (`cargo check --locked --workspace
   --all-targets` must pass on it); the pinned toolchain is 1.95.0.
6. **No secret is written into packaging files**; example configs carry no key material.

## 5. Scope

**In:** advisory triage and a compatible bump (or a dated exception); a `packaging/`
directory with a service unit, an example config and install/upgrade instructions that bind
loopback only; an operator health surface over the **existing** inspection seam or the
read-only console; a fuzz-run policy statement.

**Out:** public-network defaults, a network metrics endpoint, container images, distro
packaging, and any capability/advertisement change.

## 6. Required production changes

| Change | Owner | Note |
| --- | --- | --- |
| Advisory triage + bump or exception | workspace manifests | Within MSRV |
| `packaging/` unit + example config + docs | docs + packaging | Loopback-only |
| Health surface | daemon/console | Existing seam; no new socket |
| Fuzz policy | docs | States what runs, or that it does not |

## 7. Work packages (ordered)

1. **WP1 — triage.** One table: advisory, crate, path, fixed-in version, whether the fix is
   reachable under MSRV 1.89.
2. **WP2 — resolve or except.** Bump what can be bumped; for what cannot, add a dated
   exception with an owner, a reason, and an expiry, and **do not claim the gate is green**.
3. **WP3 — packaging.** A service unit and example config that pass `check-config`, an
   install/upgrade procedure, and an uninstall that removes no key material silently.
4. **WP4 — health surface.** Prefer an operator subcommand over the inspection seam; if the
   console is used, keep its read-only principal and add no external connection.
5. **WP5 — guards.** Advisory step remains in the floor; a default-bind assertion; a
   packaging smoke test that the example config validates.

## 8. Failure, cancellation, restart, contention

Packaging is static. The health surface is read-only and must not hold a lock across an
await or add a task. A service unit that cannot start must fail visibly: no restart loop
that hides a config error.

## 9. Compatibility and migration

A dependency bump within MSRV is a normal update; an exception is a recorded risk, not a
silent one. The service unit introduces no new default. Manifests may change — this is the
one plan in this set that legitimately can change `Cargo.lock` — so the handoff must state
exactly what changed and why.

## 10. Required tests

- `cargo deny check advisories` (green, or the exception recorded and the claim narrowed).
- `cargo check --locked --workspace --all-targets` on MSRV 1.89.
- Example config: `i2pr check-config` and `i2pr run --dry-run`.
- Guard: no non-loopback default bind; packaging files contain no secret.
- Console/health: the surface reports counts and stable labels only.

## 11. Exact verification commands

```text
cargo deny check advisories
cargo deny check bans sources
cargo check --locked --workspace --all-targets
cargo test --locked -p i2pr-daemon --test console_loopback -- --test-threads=1
python3 scripts/check-tooling-inventory.py
python3 scripts/check-config-secret-hygiene.sh
cargo fmt --all --check
```

## 12. Documentation updates

`README.md` (install section), `docs/operations/` (install/upgrade/health),
`SECURITY.md` (reporting), `CHANGELOG.md` (if adopted), and the workspace-foundation
roadmap §7 row.

## 13. Acceptance criteria

1. The advisory gate is green, or the exception is dated, owned, expiring, and the plan
   explicitly does not claim green.
2. `packaging/` installs and runs a **loopback-only** router on a clean host, verified by
   the documented procedure.
3. An operator can read the router's health without a debugger and without a new listener.
4. No new non-loopback default, no secret in packaging, MSRV still satisfied.

## 14. Stop conditions

Stop if an advisory can only be fixed by a major bump outside MSRV: record the exception
and hand the bump to its own plan rather than forcing an unsupported toolchain.

## 15. Closure evidence required

The advisory table, the exact lock diff, the install transcript, the health-surface output,
the guards' negative controls, and a statement of what is not claimed (public defaults,
distro packaging, continuous fuzzing if it does not run).

## 16. Handoff notes

This plan may change `Cargo.lock`; every other plan in this set must not. Do not convert a
failing advisory into an ignore without an expiry. Do not add a metrics listener to satisfy
"observability" — the console's read-only principal is the boundary.
