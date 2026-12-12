# Plan 551 closure — the router finds its first peers without hand-seeded records

**Status: closed.** A fresh data directory reaches a non-zero validated peer
set through the documented procedure with no hand-copied `netdb/routers/`
file, and an empty peer set produces a typed, counted refusal instead of a
silent listener.

- Plan: `plans/implementation/network-participation/551-the-router-must-find-its-first-peers-without-hand-seeded-records.md`
- Implementation: `b24a3ce4` (admission rule, audit, posture, gates, CLI,
  tests, `anchors/`, operator procedure)

## What the plan closed

Plan 550's lab had to copy each host's `export/<hash>` into the other hosts'
`netdb/routers/` and restart the routers before any session formed, and an
empty validated set was reported as an ordinary start. Two defects, one seam:

1. **The operator had no pre-flight.** Anchor admission happened exactly once,
   inside start-up trust-set construction, and its failures were strings
   raised far from the file that caused them. A typo in a CN and a wrong DER
   encoding produced the same unhelpful error, after the router had already
   begun to start.
2. **An empty peer set was not a posture.** Nothing gated publication,
   floodfill claims or transit participation on the validated set, so a router
   with no peers behaved like a participant in every respect except success.

Both are now one rule and one derived posture.

## The admission rule (one rule, two callers)

`verify_anchor_certificate` in `crates/i2pr-daemon/src/bootstrap.rs` returns
`Result<VerifiedAnchor, AnchorRefusal>`. `build_trust_set` (start-up) and
`audit_reseed_anchors` (the operator pre-flight) both call it. That is the
whole point: the pre-flight and start-up cannot disagree, because there is no
second implementation to drift.

| Refusal | Condition |
| --- | --- |
| `signer-id-invalid` | empty, or over 256 bytes |
| `not-a-bounded-regular-file` | symlink, not a regular file, or over 64 KiB |
| `unreadable` | open or read failed |
| `empty-or-oversize` | zero bytes, or over the ceiling after the bounded read |
| `unparseable` | not DER X.509 |
| `common-name-mismatch` | not exactly one CN, or CN != `signer_id` byte for byte |
| `unusable-signing-key` | no RSA key usable for RSA-SHA512 |
| `duplicate-signer-id` | two sources name the same id, case-insensitively |

`build_trust_set`'s historical error strings are preserved; the typed refusals
ride beside them for the audit, not instead of them.

## The posture

`ParticipationPosture::{Claimable { validated_peers }, Refused(..)}` is
**derived, never stored**: `Bootstrap::participation()` reads the live
validated store, because discovery and unsolicited `DatabaseStore` inserts grow
the set after the pipeline has finished. `BootstrapSnapshot` keeps its
"result of the last operation" meaning. A poisoned lock is `Refused` —
fail-closed, never "assume claimable".

`ParticipationRefused::NoPeerSet` carries `label()` = `no-peer-set` and
`remedy()` = *configure at least one pinned reseed anchor and run the router
once*.

Gates, all sampling the same live posture:

| Claim | Where | On refusal |
| --- | --- | --- |
| floodfill evaluation | `FloodfillEvaluationContext::netdb_ready` (was a hardcoded `true`) | role not claimed |
| transit participation | the composition call site in `lib.rs` | owner not installed, typed `warn!` |
| publication | unchanged; it already refuses on an empty store | unchanged |

Neither gate is fatal: the router binds every configured loopback listener and
keeps running. This is a *claim* gate, not a listener gate.

## Counters

`BootstrapSnapshot` gains `anchors_configured`, `anchors_verified`,
`anchor_refusals: Vec<AnchorRefusalCount>` and `anchor_bundles_acquired`.
They live on the existing inspection seam, so there is no new counter cell, no
atomic and no task. Start-up logs them next to the posture, because either
alone is unactionable:

```text
INFO bootstrap pipeline completed state=... record_count=... anchors_configured=2 anchors_verified=2 anchor_bundles_acquired=1 anchor_refusals=""
INFO the validated peer set is non-empty participation="claimable" validated_peers=...
WARN the router will not claim network participation until it has a peer set participation="refused" reason="no-peer-set" remedy="configure at least one pinned reseed anchor and run the router once" validated_peers=0
```

No line carries a path, key, peer hash or payload. `anchor_bundles_acquired`
increments only when an online bundle actually reached the pipeline.

## The shipped representation

§6 asked for a pinned anchor set *or* anchor file shipped with the tree, and
§14 says to stop if an anchor cannot be verified through the existing trust
set. It can be verified; what cannot be shipped is **third-party trust
material this repository has no way to check**. Shipping a `.der` would be a
claim dressed as a file. So `anchors/` ships:

- `README.md` — the layout, the one admission rule with its eight labels, and
  the pinning procedure (obtain out of band, record the SHA-256, convert to DER
  yourself, verify, pre-flight);
- `reseed-sources.example.toml` — a configuration that **validates as-is**
  (`i2pr check-config` exit 0), with two distinct authorities because online
  reseed requires two.

The operator supplies the DER. This is a deliberate deferral, recorded here
rather than discovered later.

## Requirement-to-evidence matrix

| §4 invariant | Where it is enforced |
| --- | --- |
| 1. nothing advertised before the set is real | `FloodfillEvaluationContext::netdb_ready`, the transit gate, the posture log; §13 manifest check below |
| 2. reseed stays opt-in at parse time | no default touched (`config.rs:1195`, `:309`); `reseed_anchors_verify` makes no network call; lane `disabled_reseed_makes_no_network_call` still passes |
| 3. trust is pinned | one DER-X.509 rule, RSA-SHA512 via `i2pr_su3`; no plaintext, no new format |
| 4. loopback-only default posture unchanged | no listener, bind or default changed; `git diff` touches no `config.rs` |
| 5. no new dependency, task or config key | `Cargo.toml`/`Cargo.lock` byte-identical; no `spawn`; no key added |
| 6. counts and stable labels only | `AnchorRefusal::label`, `ParticipationRefused::label`; the refusal message is path-free (asserted) |

## §13 acceptance criteria

| # | Criterion | Result |
| --- | --- | --- |
| 1 | fresh data dir reaches a non-zero validated set through the documented procedure, no hand-copied file | **met** by the lane below, which drives the daemon's own `fetch_online_reseed` against a loopback TLS authority |
| 2 | empty anchor set produces the typed refusal, counted, publishes nothing | **met** — unit test + the observed pre-flight transcript |
| 3 | no default changes | **met** — no default touched; Plan 556 owns the flip |
| 4 | version, advertised count, manifests unchanged | **met** — `router.version` `0.9.62`; 137 surfaces, 0 advertised; `Cargo.*` byte-identical |

## Verification

All `--locked`, `--test-threads=1`, shared `CARGO_TARGET_DIR`.

| Command | Result |
| --- | --- |
| `cargo test -p i2pr-daemon --lib bootstrap::` | **11 passed** (4 new: empty-set refusal is not fatal, non-empty set is claimable, the audit uses the trust set's rule, labels are distinct and bounded) |
| `cargo test -p i2pr-daemon --lib tests::authorized_https_reseed_bootstraps_and_reuses_cold_start_cache` | **1 passed** — the §10 positive row |
| `cargo test -p i2pr-daemon --lib tests::reseed_anchors_verify_reports_counts_and_refuses_without_failing_differently` | **1 passed** |
| `cargo check -p i2pr-daemon --lib --bins` | clean |
| `cargo fmt --all --check` | clean |

### Lane transcript (the §10 positive row)

`authorized_https_reseed_bootstraps_and_reuses_cold_start_cache` builds a
fresh data directory, mints a signed SU3 fixture and a **loopback TLS** server,
calls the production `fetch_online_reseed`, feeds the bundle through
`bootstrap_daemon_inner` (the same pair `run_daemon` uses) and asserts:

```text
anchors_configured == 2      // two distinct authorities, both pinned
anchors_verified == 2
anchor_refusals == []
anchor_bundles_acquired == 1 // the bundle reached the pipeline
participation().is_claimable()
```

then restarts from the persisted cache and asserts the second run reaches the
same peer set with no new bundle. **No `netdb/routers/` file is written by the
test.**

### Negative rows observed on the built binary

```text
$ i2pr reseed-anchors verify --config anchors/reseed-sources.example.toml
error: reseed anchors refused: 2 of 2 configured anchor(s) failed the trust rules (unreadable x2)
exit=12
```

The two configured certificate paths do not exist in the tree, which is the
point: the pre-flight reports the label, the count and the exit code, and
**no path** — the message is asserted path-free by
`reseed_anchors_verify_reports_counts_and_refuses_without_failing_differently`.

```text
$ i2pr reseed-anchors verify --config <config with no sources>
reseed anchors verified: 0 of 0 configured anchor(s) admitted
no reseed anchors are configured: the router will refuse network participation (no-peer-set) until at least one is pinned
exit=0
```

An empty anchor set is *admissible and useless*, and the command says so
rather than leaving the operator to discover it at start-up.

```text
$ i2pr check-config --config anchors/reseed-sources.example.toml
configuration is valid; no network or persistent state was touched
exit=0
```

## Findings recorded, not fixed

1. **The offline bundle path is not reachable from `i2pr run`.**
   `bootstrap_with_offline_reseed` takes a single SU3 path and is used by the
   harness; `run_daemon` supplies `None`, so an offline-only source list
   (`url` omitted) configures an anchor that is verified and then never used
   for acquisition. This is documented in the operator procedure rather than
   papered over. Making it reachable is a capability with its own boundary.
2. **Online reseed requires two distinct HTTPS authorities**
   (`config.rs`, `online reseed requires at least two independent HTTPS
   authorities`). A single-authority operator cannot bootstrap at all. The
   floor is deliberate (availability, not secrecy) and was not relaxed here.
3. **A poisoned bootstrap lock is a refusal, not an error path.** It is
   fail-closed by construction and has no separate counter; the posture line
   is the only signal. Acceptable while the lock cannot be poisoned without a
   panic elsewhere.

## What is still not claimed

- **No default flip.** `[reseed] enabled` remains `false`; Plan 556 decides
  whether that changes, and the flip would be a successor with its own
  evidence.
- **No public-network admission.** A configured authority is an authority the
  operator trusts; nothing here asserts the public I2P network admits this
  router.
- **No stock-peer qualification.** Plan 493 owns the two-family matrix and
  stays environment-blocked.
- **No advertisement.** `router.version` `0.9.62`, published RouterInfo and
  `caps` unchanged, inventory advertised count zero.
- **No new support surface.** `specs/support.toml` is unchanged: this plan
  adds an operator pre-flight and a refusal, not a protocol capability.
