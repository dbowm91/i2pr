# Plan 608 — the locked JSON parser clears the advisory gate

**Status:** passed — `passed-locked-json-parser-clears-the-advisory-gate`. **Closure:** `plans/closure/workspace-foundation/608-status.md`.
**Subsystem:** workspace-foundation. **Classification:** infrastructure + security gate.
**Registered:** 2026-12-17.
**Depends on:** Plan 555 passed (`plans/closure/workspace-foundation/555-status.md`) — the routine floor's advisory gate was made green by real bumps with no `ignore`. Plan 487 passed (`plans/closure/core-router-recovery/487-status.md`) — the gate was last cleared by a lockfile-only bump plus one declared transitive security update, with advisory-set drift recorded. Plan 538's closure records the declared transitive-update precedent. The routine floor `cargo deny check advisories bans sources` is the authority.
**Posture:** Lockfile and advisory gate only. No production source, manifest, configuration, socket, listener, protocol behavior, or advertisement change. Nothing is advertised.

## 1. Objective

`cargo deny check advisories bans sources` exits 0 after `serde_json` in `Cargo.lock` moves from 1.0.151 to a `serde_json = "1.0"`-compatible release that carries the fixes for RUSTSEC-2026-0649, RUSTSEC-2026-0650, and RUSTSEC-2026-0659 (>= 1.0.157 clears all three). `deny.toml` keeps no advisory exception and no `ignore`, the banned-package set and source set stay green, `Cargo.toml` keeps `serde_json = { version = "1.0", default-features = false, features = ["std"] }`, MSRV 1.89 still checks, and the existing JSON consumers' tests pass.

## 2. Why ready

The failure was measured while verifying commit 1087424e on 2026-12-17. `cargo deny check advisories bans sources` exited 1 with `advisories FAILED, bans ok, sources ok`:

- RUSTSEC-2026-0649 — "Deserializing RawValue from Map skips JSON validation" — `serde_json v1.0.151`, solution "Upgrade to >=1.0.157 (try `cargo update -p serde_json`)".
- RUSTSEC-2026-0650 — "Parsing Value from untrusted input can overflow stack" — `serde_json v1.0.151`, solution "Upgrade to >=1.0.157".
- RUSTSEC-2026-0659 — "Deserialization of `bool` in a map key can produce non-UTF-8 error message" — `serde_json v1.0.151`, solution "Upgrade to >=1.0.156".

The lockfile on `778533d1` and on PR #59 both carry `serde_json 1.0.151`; the reconciliation did not change it. `cargo update -p serde_json --dry-run` resolves `serde_json v1.0.151 -> v1.0.157` ("Locking 1 package to latest compatible version") and reports 107 unchanged dependencies. The root manifest already accepts a 1.0-compatible patch/minor update, and both 1.95.0 and 1.89.0 toolchains are installed locally. No design or ADR decision is unresolved.

## 3. Current implementation evidence

- `Cargo.toml:79` — `serde_json = { version = "1.0", default-features = false, features = ["std"] }`.
- `Cargo.lock:2015` — `name = "serde_json"`, `version = "1.0.151"`, checksum `c841b55ecdae098c80dcae9cf767f6f8a0c2cdb3416bbef72181df4d0fe73f14`.
- `deny.toml` — no advisory exception or `ignore` entry; only `[graph] all-features = true` and `[advisories] version = 2`.
- `cargo deny check advisories bans sources` — exit 1, the three advisories above, `bans ok`, `sources ok`.
- `cargo update -p serde_json --dry-run` — exit 0, `Updating serde_json v1.0.151 -> v1.0.157`.
- `plans/closure/workspace-foundation/555-status.md` and `plans/closure/core-router-recovery/487-status.md` — prior green advisory-gate records and the declared transitive-update precedent.

## 4. Invariants

1. **The advisory gate is not weakened.** No `ignore`, exception, advisory allowance, or expiry is added to `deny.toml`; no guard script is changed; `cargo deny check advisories` remains in the routine floor and CI.
2. **Manifest requirements do not move.** The centralized `serde_json = "1.0"` requirement, `default-features = false`, and `features = ["std"]` stay as they are; no new dependency is added and no workspace version is duplicated.
3. **MSRV 1.89 remains satisfied.** `cargo +1.89 check --locked --workspace --all-targets` exits 0 after the lockfile update; the pinned toolchain stays 1.95.0.
4. **No behavior, wire, protocol, configuration, or advertisement change.** `serde_json` stays on 1.0; no public API use changes; `specs/support.toml`, `router.version`, RouterInfo, listeners, and capability claims are unchanged.
5. **`bans` and `sources` stay green.** The update comes from the single allowed registry; no wildcard entry is introduced.
6. **The change stays limited to the lockfile and its records.** No production source, test source, script, `deny.toml`, or `Cargo.toml` change.

## 5. Scope

### 5.1 In scope

- `cargo update -p serde_json` (or `--precise 1.0.157`) to move `serde_json` in `Cargo.lock` to a version that clears all three advisories.
- Verification with `cargo deny check advisories bans sources`, `cargo check` on 1.95.0 and 1.89, the affected JSON consumers' tests, and the closing record.

### 5.2 Out of scope

- Any `serde_json` API migration, feature change, manifest requirement relocation, or major/minor upgrade.
- Any advisory exception, `ignore`, or new security policy.
- Production behavior, runtime, transport, protocol, config, or advertisement change.
- A live I2P router run or any network gate.

### 5.3 Explicitly refused

- Editing `deny.toml` to suppress an advisory.
- Adding `|| true` or removing the advisory step from the floor or CI.
- Changing a version requirement in a crate manifest instead of the single lockfile update.
- Presenting a green build with an ignored advisory as a pass.

## 6. Required production changes

None. `Cargo.lock` is the only implementation change.

## 7. Work packages

1. **WP1 — reproduce and triage.** Confirm the three advisories against `serde_json 1.0.151` in `Cargo.lock`, confirm `deny.toml` has no exception, and confirm `cargo update -p serde_json --dry-run` selects 1.0.157 only.
2. **WP2 — lockfile update.** Run `cargo update -p serde_json` (record the resulting version and checksum) and confirm `git diff -- Cargo.lock` is the single package change.
3. **WP3 — verify.** Run `cargo deny check advisories bans sources`; `cargo check --locked --workspace --all-targets`; `cargo +1.89 check --locked --workspace --all-targets`; the affected JSON-consumer tests; `cargo fmt --all --check`; `git diff --check`.
4. **WP4 — close.** Write the closure record, update the 608 rows in `plans/registry.md` and `plans/subsystems/workspace-foundation-roadmap.md` from registered to passed, and record the exact commands and outcomes.

## 8. Failure, cancellation, restart and contention semantics

No task, socket, timer, or runtime state is involved. The lockfile update is a single repository write; a failed or interrupted update leaves the working tree either unchanged or with the lockfile diff recorded by `git status`. No concurrent writer is expected. There is no cancellation path.

## 9. Compatibility and migration

`serde_json` 1.0.157 is semver-compatible with the existing `1.0` requirement. No API change is expected; the existing JSON consumer tests are the compatibility check. MSRV 1.89 is checked explicitly.

## 10. Required tests

- `cargo update -p serde_json` and `git diff -- Cargo.lock` shows only `serde_json` changed.
- `cargo deny check advisories bans sources` exits 0.
- `cargo check --locked --workspace --all-targets` exits 0.
- `cargo +1.89 check --locked --workspace --all-targets` exits 0.
- `cargo test --locked -p i2pr-i2pcontrol -p i2pr-app-manager-proto -p i2pr-addressbook -p i2pr-console --all-targets -- --test-threads=1` exits 0.
- `cargo fmt --all --check` exits 0.
- `git diff --check` exits 0.

## 11. Verification commands

```text
cargo update -p serde_json
cargo deny check advisories bans sources
cargo check --locked --workspace --all-targets
cargo +1.89 check --locked --workspace --all-targets
cargo test --locked -p i2pr-i2pcontrol -p i2pr-app-manager-proto -p i2pr-addressbook -p i2pr-console --all-targets -- --test-threads=1
cargo fmt --all --check
git diff --check
```

## 12. Documentation

Closure record: the 608 status record in `plans/closure/workspace-foundation/` (written at closure). Update the 608 rows in `plans/registry.md` and `plans/subsystems/workspace-foundation-roadmap.md`. No architecture or support-inventory change; `specs/support.toml` stays unchanged.

## 13. Acceptance criteria

1. `cargo deny check advisories bans sources` exits 0 with `advisories` green.
2. `Cargo.lock` shows only the `serde_json` version/checksum update (and no other package).
3. `Cargo.toml` and `deny.toml` are unchanged; no advisory exception exists.
4. `cargo check --locked --workspace --all-targets` and `cargo +1.89 check --locked --workspace --all-targets` exit 0.
5. The affected JSON-consumer tests and `cargo fmt --all --check` exit 0.
6. No behavior, configuration, capability, or advertisement change is claimed.

## 14. Stop conditions

- `cargo deny` remains red after a `1.0`-compatible bump.
- The update requires a `Cargo.toml` requirement change or crosses a semver boundary.
- MSRV 1.89 fails.
- Any affected test fails or an API change would be required.
- Any temptation to add an `ignore` or weaken the gate — stop and report instead.

## 15. Closure evidence required

- The exact `cargo update` command and the resulting `serde_json` version and checksum.
- The full `cargo deny check advisories bans sources` outcome (advisories/bans/sources).
- The lockfile diff confined to `serde_json`.
- Confirmation `Cargo.toml` and `deny.toml` are unchanged.
- `cargo check` on 1.95.0 and 1.89 outcomes, affected tests, `cargo fmt --all --check`, and `git diff --check`.
- Roadmap and registry rows updated to `passed` after closure.

## 16. Handoff notes

No live router, listener, or network test is part of this plan. It unblocks the routine floor's advisory gate before the public-trial qualification runs. Plan 555's closure remains authoritative for the previous green gate; this plan records only the new advisory-set drift and its lockfile remediation.
