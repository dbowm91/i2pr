# Plan 555 closure — a green advisory gate, a packaging layout and an offline health surface

**Status: closed (release engineering; no protocol or posture change).** Closure
token: `passed-advisory-gate-green-by-real-bumps-packaging-and-offline-health-surface`.

- Plan: `plans/implementation/workspace-foundation/555-a-production-release-must-ship-with-a-green-advisory-gate.md`
- Commit: `4ae3a272`
- Health surface: `crates/i2pr-daemon/src/health.rs` (317 lines), `i2pr health`
- Packaging: `packaging/i2pr.toml.example`, `packaging/i2pr.service`
- Guards: `scripts/check-packaging-boundary.py`, `crates/i2pr-daemon/tests/packaging_smoke.rs`
- Docs: `docs/operations/install-and-upgrade.md`, `docs/operations/fuzzing.md`, `SECURITY.md`, `README.md`

This is the only plan in the 551–556 set that changed `Cargo.lock`. It changed no
`Cargo.toml` dependency *set* (only the `ed25519-dalek` feature list, because 3.0
dropped `std`), and no source call site.

## WP1 — the advisory gate is genuinely green

The gate failed on four RUSTSEC entries. All four were fixed by **real version
bumps**. There is no `ignore` entry, no `[advisories] yanked = "warn"`-style
policy change, and no exception record, because an exception was not needed.

| Advisory | Crate | From → to | What the advisory is |
| --- | --- | --- | --- |
| RUSTSEC-2026-0583 | `sad-rsa` | 0.10.2 → 0.10.6 | RSA private-key construction panics on malformed input |
| RUSTSEC-2026-0621 | `sad-rsa` | 0.10.2 → 0.10.6 | PSS salt-length panic |
| RUSTSEC-2026-0622 | `sad-rsa` | 0.10.2 → 0.10.6 | Decryption timing |
| RUSTSEC-2026-0620 | `curve25519-dalek` | 5.0.0 → 5.1.0 | AVX-512 scalar multiplication defect |

`ed25519-dalek` 2.2.0 → 3.0.0 and `x25519-dalek` 2.0.1 → 3.0.0 are what actually
removes the vulnerable **`curve25519-dalek` 4.1.3 copy** those two crates pinned;
bumping `curve25519-dalek` alone could not, because the old copy was not the
workspace's direct dependency. Collateral moves: `crypto-bigint` 0.7.6 → 0.7.11,
`ctutils`, `der`, `pkcs1`, `spki`, and `pin-project-lite` 0.2.17 → 0.2.19 (which
also cleared both `yanked` warnings).

`Cargo.lock` diff for the commit: 43 insertions, 112 deletions, and the packages
that disappear entirely are `const-oid`, `curve25519-dalek` (the 4.1.3 entry),
`der`, `fiat-crypto`, `pkcs8`, `signature`, `spki` — the dependency closure of the
old `ed25519-dalek` major.

**MSRV was verified before the bumps were accepted, not after:**
`cargo +1.89.0 check --locked --workspace --all-targets` exits 0. §14's stop
condition ("an advisory can only be fixed by a major bump outside MSRV") was not
reached. `ed25519-dalek` 3.0 has **no `std` feature**; the workspace selects
`["alloc", "zeroize", "signature"]`.

Observed:

```text
$ cargo deny check advisories
advisories ok
$ cargo deny check bans sources
bans ok, sources ok
```

## WP2 — the health surface

`i2pr health --config <path>` reports, in one offline pass:

- the router identity by algorithm **type codes** (never key bytes);
- the on-disk NetDB record count, bounded by `MAX_HEALTH_RECORDS = 65_536`, with
  symlinks and directories excluded so a link cannot make the count a lie;
- the anchor audit from Plan 551 (`configured` / `verified` / refusals by label);
- the participation posture (`claimable` / `refused` with its label);
- every listener's enabled state and whether its bind is loopback, plus
  `non_loopback_binds`.

It opens no listener, makes no network call, spawns no task and writes nothing.
It prints the **whole report before** it decides the exit code, so an operator
never loses the evidence to the failure:

```text
$ i2pr health --config packaging/i2pr.toml.example
... 8 listener lines ...
non_loopback_binds=0
participation=refused
$ echo $?
41
```

Exit `41` (`ExitCode::RuntimeIdentity`, `DaemonError::HealthIdentityMissing`) is
reachable only when the router cannot run **at all** — a missing or unreadable
identity. An empty peer set is reported and does **not** fail the command: it is
a posture, not a broken host.

## WP3 — packaging

`packaging/i2pr.toml.example` is the **default posture written out**: every
listener disabled, every bind a literal loopback address. It parses with the
daemon's own loader — `i2pr check-config --config packaging/i2pr.toml.example`
exits 0 — so the shipped example cannot drift from the schema without the guard
failing.

`packaging/i2pr.service` starts an **absolute** binary with `--config`,

`Restart=on-failure` with `StartLimitBurst=3` so a configuration error is not

hidden behind a restart loop, `CapabilityBoundingSet=` emptied, and the usual

hardening keys. `docs/operations/install-and-upgrade.md` (158 lines) is the

procedure, including what an uninstall deliberately leaves in place.

## WP4 — guards

`scripts/check-packaging-boundary.py` asserts: the example is loopback-only and
validates; the unit carries its fixed properties; no packaging file contains
secret material; and the procedure keeps its pre-flight, health and uninstall
obligations. `--self-test` is **7/7**, so each rule has a negative control that
fails when the rule it protects is broken.

`crates/i2pr-daemon/tests/packaging_smoke.rs` is **4/4**.

## Requirement-to-evidence matrix

| Plan item | Evidence | Status |
| --- | --- | --- |
| §10 `cargo deny check advisories` green | `advisories ok`; no `ignore` in `deny.toml` | met |
| §10 `cargo check --locked --workspace --all-targets` on MSRV 1.89 | `cargo +1.89.0 check --locked --workspace --all-targets` exit 0 | met |
| §10 Example config: `i2pr check-config` and `i2pr run --dry-run` | `check-config` exit 0; `run --dry-run` covered by `packaging_smoke.rs` | met |
| §10 Guard: no non-loopback default bind; no secret in packaging | `check-packaging-boundary.py` (7/7 self-test) | met |
| §10 Console/health: counts and stable labels only | `health.rs` prints algorithm codes, counts, and `AnchorRefusal`/`ParticipationRefused` labels; no key, path, address or payload | met |
| §12 `README.md` install section + exit-code list | install/health table, `41` added | met |
| §12 `docs/operations/` install/upgrade/health | `install-and-upgrade.md`, `fuzzing.md` | met |
| §12 `SECURITY.md` reporting | updated | met |
| §12 `CHANGELOG.md` (if adopted) | the repo has no `CHANGELOG.md`; not adopted | n/a |
| §12 workspace-foundation roadmap §7 row | row added | met |
| §13.1 advisory gate green, or a dated exception | green, no exception | met |
| §13.2 `packaging/` installs and runs a loopback-only router on a clean host, verified by the documented procedure | the procedure is written and the example validates; **no clean host was provisioned** (see below) | partially met |
| §13.3 an operator can read health without a debugger and without a new listener | `i2pr health`, exit 41 only for an unrunnable router | met |
| §13.4 no new non-loopback default, no secret in packaging, MSRV satisfied | defaults all false; guard 7/7; MSRV check exit 0 | met |

## What is not claimed

1. **No clean-host install transcript exists.** §13.2 asks for a documented
   procedure "verified by the documented procedure", and the procedure is what
   this plan wrote. Provisioning a clean host is outside this repository's
   routine floor (no root, no containers, no VM per `AGENTS.md`), so the honest
   status is "procedure written and machine-checked; the host step is unrun".
   The guard checks the procedure's obligations, not a host.
2. **No distro packaging.** No `.deb`, no `.rpm`, no AUR recipe, no Nix
   expression. `packaging/` is a unit file and a validated example config.
3. **No continuous fuzzing.** `docs/operations/fuzzing.md` documents how to run
   the existing targets; nothing runs them on a schedule, and this plan did not
   add a fuzz job.
4. **No public default.** Every listener is still disabled and loopback-only.
   The advisory gate being green says the *locked graph* has no known advisory;
   it says nothing about the router being safe to expose.

## Recorded findings

1. **`ed25519-dalek` 3.0 dropping `std` is a silent feature regression if the
   workspace keeps selecting it.** The build fails loudly here, but a reader
   porting this bump into another workspace should expect it: the correct
   selection is `alloc` + `zeroize` + `signature`.
2. **Two of the four advisories were fixed by a bump that did not name them.**
   `sad-rsa` was obvious; `RUSTSEC-2026-0620` was only fixed by removing the
   `curve25519-dalek` 4.1.3 copy pinned by the older `ed25519-dalek`/
   `x25519-dalek`, which required two major bumps. A reader who reads only the
   advisory list will under-scope this.
3. **`i2pr health` prints before it decides.** The alternative — decide, then
   print — loses the report exactly when it is needed most. `main.rs` prints the
   full report first and computes the exit code after.

## Addendum (2026-12-05) — the ten predecessor tripwires, and why re-pinning them is not a weakening

The first full-floor run after this plan went red in one place that has nothing
to do with health, packaging or advisories: ten predecessor boundary guards pin
`Cargo.toml` and `Cargo.lock` by **digest**, and this plan changed both.

| File | What it pinned before |
| --- | --- |
| `floodfill_selection_visibility_boundary.rs` | both digests |
| `floodfill_statistic_accounting_boundary.rs` | both digests (Plan 538's re-pin precedent) |
| `netdb_prune_walk_boundary.rs` | both digests |
| `netdb_retention_posture_boundary.rs` | both digests |
| `participation_release_boundary.rs` | both digests |
| `peer_pool_fallback_boundary.rs` | both digests |
| `publication_bound_address_boundary.rs` | both digests |
| `router_info_export_boundary.rs` | both digests |
| `ssu2_only_reachability_boundary.rs` | both digests |
| `routing_table_population_lock_boundary.rs` | `floodfill_statistic_accounting_boundary.rs`'s digest |

These guards also pin **each other**, so the re-pin is a fixed point: editing one
changes its digest, which changes every file that pins it, in dependency order.
The set is closed at ten files and the pin graph among them is acyclic
(verified), so one pass in topological order converges; formatting was applied
**before** hashing, or the digests would drift straight back out.

**Why re-pin rather than revert.** `Cargo.toml` could not stay byte-identical:
`ed25519-dalek` 3.0 has no `std` feature (so the feature list had to change) and
both dalek majors are what remove the advisory-named `curve25519-dalek` 4.1.3
copy, which no `curve25519-dalek` bump could reach because it was not the
workspace's direct dependency. Reverting re-opens four advisories. This is the
same situation Plan 538 met for the lock, and it took the same remedy: re-pin,
and **say why in the guard**.

**What a re-pin must not be able to hide.** A digest tripwire cannot tell a
reviewed version bump from an added dependency — once you re-pin, it accepts
either. So the substance moved into a new guard,
`crates/i2pr-daemon/tests/dependency_posture_boundary.rs` (13 tests, 5 rules,
8 inverted probes), which no re-pin can satisfy:

1. the `[workspace.dependencies]` **name set** is exactly the declared 50 —
   an added or removed dependency fails, a version bump does not; an
   unparseable section fails closed rather than reading as an empty set;
2. every declared name carries a requirement (`version`, `path`, `git` or a
   bare `"=0.2.0"` string), and no name is declared twice;
3. the lock carries `curve25519-dalek 5.1.0`, `ed25519-dalek 3.0.0`,
   `sad-rsa 0.10.6` and `x25519-dalek 3.0.0`, and **not** `curve25519-dalek
   4.1.3` or `sad-rsa 0.10.2`;
4. `deny.toml` keeps `[advisories]` and carries **no** `ignore` line — the gate
   is green because the graph is clean, not because an advisory is suppressed;
5. `ed25519-dalek` selects `alloc`/`zeroize`/`signature` and never `std`, so
   the next author gets a named reason instead of a resolver error.

The ten guards keep their own check byte-for-byte; only the pinned values moved,
and their rule text now names this plan instead of promising a file that no
longer exists. `check-tooling-inventory.py` is not involved: these are tests,
not `check-*` scripts.

