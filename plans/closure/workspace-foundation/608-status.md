# Plan 608 closure — the locked JSON parser clears the advisory gate

**Status: passed (lockfile-only advisory-gate repair; no production source, manifest, or posture change).**
Closure token: `passed-locked-json-parser-clears-the-advisory-gate`.

- Plan: `plans/implementation/workspace-foundation/608-the-locked-json-parser-clears-the-advisory-gate.md`
- Implementation commit: `Cargo.lock` update (this closure commit)
- Registration commit: `b9dd624c`
- Date: 2026-12-17

## Result

`cargo deny check advisories bans sources` is green. `Cargo.lock` moves one
package only: `serde_json` 1.0.151 → 1.0.157. No `Cargo.toml`, `deny.toml`, or
source file changed, and no advisory `ignore`, exception, or guard change was
introduced. The three 2026 advisories on `serde_json 1.0.151` are cleared by
the `1.0`-compatible patch update. MSRV 1.89 still checks the workspace.

## Lockfile diff

```diff
 [[package]]
 name = "serde_json"
-version = "1.0.151"
+version = "1.0.157"
 source = "registry+https://github.com/rust-lang/crates.io-index"
-checksum = "c841b55ecdae098c80dcae9cf767f6f8a0c2cdb3416bbef72181df4d0fe73f14"
+checksum = "debc07d7854b58dfc9e9b75c1ed833dbc8fa7e5a1458fc0c7e33d217567eb9cc"
```

`git diff --stat` after the update: `Cargo.lock | 4 ++--`, one file changed,
2 insertions and 2 deletions. `Cargo.toml` and `deny.toml` are unchanged.

## Commands and outcomes

| Command | Outcome |
| --- | --- |
| `cargo update -p serde_json` | exit 0; `Updating serde_json v1.0.151 -> v1.0.157`; 107 unchanged dependencies |
| `cargo deny check advisories bans sources` | exit 0; `advisories ok, bans ok, sources ok` (duplicate-crate warnings only) |
| `cargo check --locked --workspace --all-targets` | exit 0 |
| `cargo +1.89 check --locked --workspace --all-targets` | exit 0 |
| `cargo test --locked -p i2pr-i2pcontrol -p i2pr-app-manager-proto -p i2pr-addressbook -p i2pr-console --all-targets -- --test-threads=1` | exit 0 |
| `cargo fmt --all --check` | exit 0 |
| `git diff --check` | exit 0 |
| `python3 scripts/check-global-plan-number-uniqueness.py` | pass |
| `python3 scripts/check-plan-registry-drift.py` | pass |
| `python3 scripts/check-doc-paths.py` | pass |

## Invariants held

1. `deny.toml` has no `ignore`, exception, or advisory allowance; the routine
   floor and CI advisory step are unchanged.
2. `Cargo.toml` keeps `serde_json = { version = "1.0", default-features = false, features = ["std"] }`;
   no dependency was added or moved.
3. MSRV 1.89 passes `cargo +1.89 check --locked --workspace --all-targets`.
4. No behavior, wire, protocol, configuration, listener, RouterInfo, capability,
   or advertisement change; `specs/support.toml`, `specs/CONFORMANCE.md`, and
   `router.version` are unchanged.
5. `bans` and `sources` remain green from the allowed registry.

## Handoff

This clears the routine floor's advisory gate before the public-trial router
qualification runs. It makes no live-network or protocol-support claim. Plan
555's closure remains authoritative for the previous green gate; Plan 487's
closure remains the lockfile-only bump precedent.
