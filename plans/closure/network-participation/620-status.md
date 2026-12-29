# Plan 620 closure — observe the LeaseSet2 validation rejection and key types

**Status: closed — `passed-observable-leaseset2-validation-rejection-and-key-types`.** Infrastructure (observability), corrective successor to blocked Plan 619. One bounded public-trial window on unchanged identity `2ec1012d` and the unchanged committed trial file: the Plan 589 gate opened at 09:37:31.543Z, both shipped indexer lookups were sent, and five in-budget `indexer leaseset2 validation rejected` lines recorded the typed rejection — four DSA-SHA1 (`algorithm=0`, `signing_type=0`) and one ECDSA-P256 (`algorithm=1`, `signing_type=1`), all `stage="unsupported-signing-algorithm"` with two encryption keys, mask 80 (X25519 and ML-KEM-768), `has_other_encryption_key_types=false`, `has_x25519=true`, `has_mlkem768=true`. Both LeaseSet2s therefore satisfy the X25519 encryption-key policy; the only observed validation blocker is the Ed25519-only signature verifier. The driver stopped at 09:40:36.810Z with `reason=typed-rejection-observed`; shutdown was clean at 09:50:44.830Z with 471 records, identity unchanged and TCP/UDP 17654 free. No page was retrieved and no interop pass is claimed. Plan 619's blocked closure is unchanged.

- Plan: `plans/implementation/network-participation/620-observe-leaseset2-validation-rejection-and-key-types.md`
- Predecessor: `plans/closure/network-participation/619-status.md` (blocked at `blocked-page-not-retrieved`; unchanged and not rewritten)
- Preserved: Plan 615 and ADR 0052, Plan 589's integration gate, Plan 591's dropped-tunnel retry, Plan 597's shutdown admission, Plan 587's fetch/addressbook/streaming path and checker, Plan 526's live-only `C`, ADR 0050's `R` gate, Plan 614 and Plan 618 closures, `router.version=0.9.62`, zero advertised `specs/support.toml` entries, `caps=f` refusal
- Evidence: no pass evidence file; `bash scripts/check-public-join-indexer-page-evidence.sh --self-test` exit 0; the sanitized observation is recorded in this closure. Raw log, overlay and seed stay uncommitted outside git.
- Driver: `run-indexer-620-driver.sh` under `/home/sugarwookie/.local/share/i2pr-public-trial/` stops on a retrieved page, the Plan 589 early stops, 480 seconds after the gate, or after both shipped destinations produce a typed rejection, then requests graceful shutdown.
- Identity: `2ec1012d`; `router.identity` mtime `2026-12-08 16:24:23.307307330 +0000` unchanged before and after
- Trial file: `docs/operations/public-trial/i2pr.toml` byte-identical before and after (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); the uncommitted overlay was copied byte-identically from the Plan 619 window (`cmp`) and kept floodfill, both `publish_bound_address` keys, `ssu2.advertise`, `caps=f`, SAM, I2CP, console, service tunnels and transit off
- Data directory: the public-trial directory on this workstation; `netdb store count at shutdown integration_store_count=471`
- Run directory: `run-indexer-620` under `/home/sugarwookie/.local/share/i2pr-public-trial/`; `window.log`, `window.clean.log`, `status.txt`, `rejections.txt`, the overlay and `indexer-seed-619.txt` are uncommitted artifacts outside git
- Commit: the commit that adds this record, the Plan 620 code/tests and the registry/roadmap updates. The live run used the working tree's built binary before that commit.

## What the run showed

One process ran with the uncommitted overlay and outside-git seed; no second router, hosted indexer, local fixture, loopback substitution or clearnet fetch was used. The process started at 09:36:23.260Z. The Plan 589 gate opened at 09:37:31.543Z.

### In-budget events (before the 09:40:36.810Z stop request)

| Event | Evidence | Result |
| --- | --- | --- |
| exploratory tunnels installed | 4 in-budget installs | reached |
| post-baseline floodfills stored | 62 `new floodfill RouterInfo stored` | reached |
| shipped indexer lookups sent | 2: `a0ce38ce` at 09:37:35.484Z, `6e27989e` at 09:40:35.493Z | reached |
| typed LeaseSet2 validation rejections | 5 lines `indexer leaseset2 validation rejected`, all `stage="unsupported-signing-algorithm"` | reached |
| DSA-SHA1 destination (`i2p-projekt.i2p`, prefix `a0ce38ce`) | 4 rejections at 09:37:45.825Z, 09:37:51.543Z, 09:38:02.242Z and 09:38:27.108Z: `algorithm_present=true`, `algorithm=0`, `signing_type=0` | observed |
| ECDSA-P256 destination (`notbob.i2p`, prefix `6e27989e`) | 1 rejection at 09:40:35.874Z: `algorithm_present=true`, `algorithm=1`, `signing_type=1` | observed |
| encryption key summary on every rejection | `encryption_key_count=2`, `encryption_key_type_mask=80`, `has_other_encryption_key_types=false`, `has_x25519=true`, `has_mlkem768=true` | observed |
| classic LeaseSet match | 0 `indexer lookup matched a classic leaseset` | absent |
| page retrieved / Streaming SYN | 0 `indexer page retrieved`; no Streaming probe completion or SYN | absent |

The sanitized line carries no destination prefix, so the per-destination attribution is by declared signing type and the two shipped subscriptions: `i2p-projekt.i2p` is the DSA-SHA1 seed (`signing_type=0`) and `notbob.i2p` is the ECDSA-P256-SHA256 seed (`signing_type=1`). Mask 80 is `(1 << 4) | (1 << 6)`: one X25519 key (type 4) and one ML-KEM-768 hybrid key (type 6). The type-6 key is preferred by `LeaseSet2::usable_x25519_key`, and one of each type is accepted; `NoUsableX25519` was never the observed stage (`no_usable_x25519=0`).

### Sanitized observation fields

```text
reason=typed-rejection-observed
start=2026-12-21T09:36:23.260883045Z
gate_open=1
gate_opened=2026-12-21T09:37:31.543580274Z
stop_requested=2026-12-21T09:40:36.810344466Z
end=2026-12-21T09:50:44.830189666Z
elapsed_seconds=861
in_budget_lookups_sent=2
in_budget_tunnels_installed=4
in_budget_new_floodfills=62
in_budget_ls2_validation_rejected=5
in_budget_unsupported_signing=5
signing_types=0,1
algorithms=0,1
encryption_key_count=2
encryption_key_type_mask=80
has_other_encryption_key_types=false
has_x25519=true
has_mlkem768=true
no_usable_x25519=0
classic_leaseset=0
page_retrieved=0
shutdown_clean=1
identity_mtime_unchanged=1
port_free=1
```

The post-shutdown `status.txt` totals include drain traffic after the stop request: 9 rejection lines (4 DSA-SHA1 and 5 ECDSA-P256; 4 ECDSA lines arrived during drain), 100 exploratory lookups, 6 tunnel installs and 95 new floodfills. Those drain totals are excluded from the in-budget row above. At shutdown the log recorded `integration_store_count=471` and `router shutdown cleanly`; identity mtime was unchanged, TCP/UDP 17654 was free and no i2pr process remained. The clean log had 0 PEM/URL/panic markers and 0 ERROR-level lines (the case-insensitive `error=` hits are INFO fields on failed NTCP2 dial attempts).

## Interpretation and named successor decision

- **Observed rejection stage.** Every in-budget rejection is `stage="unsupported-signing-algorithm"` with `algorithm_present=true`. The numeric algorithm code equals the destination signing key type: 0 for DSA-SHA1 and 1 for ECDSA-P256-SHA256. `ValidatedLeaseSet2::from_lease_set2` verifies the signature before the X25519 policy and freshness checks, and `verify_signature` in `crates/i2pr-crypto/src/lib.rs` accepts only EdDSA-SHA512-Ed25519 (type 7), so both records stop at signature verification.
- **Encryption keys are not the blocker.** Both records declare `encryption_key_count=2`, `encryption_key_type_mask=80` = X25519 (type 4) + ML-KEM-768 hybrid (type 6), with `has_x25519=true` and `has_mlkem768=true`. `LeaseSet2::usable_x25519_key` accepts one type-4 and one type-6 key (preferring type 6), so the X25519 policy is satisfiable once signature verification accepts the record's signing key. Adding legacy ElGamal decryption would not address the observed rejection.
- **Named successor.** A successor plan for **verification-only** legacy LeaseSet2 signature verification — DSA-SHA1 (signing type 0) and ECDSA-P256-SHA256 (signing type 1) — with a reviewed crypto-dependency decision for `p256`, `dsa` and `sha1` (ADR 0005), keeping the validation order, Ed25519 default and every acceptance policy unchanged, and adding no signing, generation, publication, destination selection, wire or configuration change. This plan does not add that crypto.
- **Limits of the observation.** Only the first failing validation stage and the declared key types are observed. The observation does not prove that destination key-hash matching, encoded length, blind flag, offline expiry, freshness or lease expiry would pass after signature verification; those later stages were never reached and need the successor's bounded public window. No page, Streaming SYN, HTTP status, classed install or advertises claim follows from this observation.

## Requirement-to-evidence matrix

| Requirement | Evidence | Result |
| --- | --- | --- |
| Privacy-safe rejection summary and key summary | `LeaseSet2KeySummary` (signing type, encryption-key count, 16-bit type mask, other-type boolean, `has_x25519`, `has_mlkem768`), `LeaseSet2RejectionStage` with lowercase `as_str`, and `LeaseSet2Rejection::from_error` in `crates/i2pr-netdb/src/lease_set2.rs`; `cargo test --locked -p i2pr-netdb --lib lease_set2 -- --test-threads=1` 18 passed; `cargo test --locked -p i2pr-netdb --lib -- --test-threads=1` 345 passed | passed |
| Additive observed ingest outcome; compatibility wrapper unchanged | `LeaseSet2IngestOutcome` and `handle_database_store_lease_set2_observed` in `crates/i2pr-netdb/src/lookup_engine.rs`, with `handle_database_store_lease_set2` delegating and mapping rejection to `Continue`; re-exported in `crates/i2pr-netdb/src/lib.rs`; `lookup_engine` slice 24 passed; source-boundary guard `lookup_target_version_boundary` 12 passed with rule 3 anchored on the observed handler and the wrapper's delegation | passed |
| Seam, daemon counters and one sanitized log line | `LeaseSet2ResponseOutcome::Rejected` and the observed-handler mapping in `crates/i2pr-daemon/src/netdb_seam.rs`; `LeaseStoreIngestOutcome::Rejected`, `ls2_records_validation_rejected`, `ls2_records_unsupported_signing` and `ls2_records_no_usable_x25519` plus `indexer leaseset2 validation rejected` in `crates/i2pr-daemon/src/destination_tunnels.rs`; `trial_destination` and `service_product` matches updated so no phase advances; `netdb_seam` slice 19 passed, `destination_tunnels` slice 6 passed, `trial_destination` slice 13 passed, `destination_tunnel_unit` 55 passed; live window recorded the sanitized fields above | passed |
| Deterministic tests for classification, seam, counters and log fields | `destination_tunnel_unit` adds legacy DSA-SHA1 and ECDSA-P256 typed-rejection tests and counter assertions; `lease_set2` adds legacy destination/LS2, ElGamal-only DSA rejection, and X25519/ML-KEM-768 mask tests; `lookup_engine` adds the observed-outcome wrapper-compatibility test; `cargo test --locked -p i2pr-netdb --all-targets -- --test-threads=1` all suites passed; `netdb_tunnel_unit` 22 passed; `netdb_integration` 40 passed | passed |
| Bounded public observation window | `run-indexer-620`: one process, unchanged identity and committed trial file, uncommitted overlay byte-identical to the 619 overlay; gate opened 09:37:31.543Z; 5 in-budget typed rejections for both signing types; `page_retrieved=0`; driver reason `typed-rejection-observed`; clean shutdown; identity mtime unchanged; ports free | passed |
| Closure and handoff | This record, registry and roadmap updates, and the named successor decision above; no checker or gate weakened (`lookup_target_version_boundary` rule 3 extended to the observed handler and wrapper delegation, with its inverted probe still firing) | passed |

## Verification

Local, this working tree, 2026-12-21. No CI claim. The live run used the built `target/debug/i2pr` binary from the working tree before the closure commit.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | exit 0 |
| `cargo check --locked --workspace --all-targets` | exit 0 |
| `cargo build --locked -p i2pr-app-fixture -p i2pr-apphost -p i2pr-appd -p i2pr-appctl` | exit 0 |
| Linux static fixture: `cargo rustc --locked -p i2pr-app-fixture --bin i2pr-app-fixture -- -C target-feature=+crt-static`; copy to `target/debug/i2pr-app-fixture-secured`; rebuild `i2pr-app-fixture` | exit 0 |
| `cargo test --locked -p i2pr-netdb --lib -- --test-threads=1` | 345 passed, 0 failed |
| `cargo test --locked -p i2pr-netdb --all-targets -- --test-threads=1` | all suites passed (the lib suite above plus 8 test binaries: 31, 25, 18, 13, 8, 7, 6 and 6 passed) |
| `cargo test --locked -p i2pr-netdb --lib lease_set2 -- --test-threads=1` | 18 passed, 0 failed |
| `cargo test --locked -p i2pr-netdb --lib lookup_engine -- --test-threads=1` | 24 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib destination_tunnels -- --test-threads=1` | 6 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib netdb_seam -- --test-threads=1` | 19 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1` | 13 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test destination_tunnel_unit -- --test-threads=1` | 55 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test netdb_tunnel_unit -- --test-threads=1` | 22 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test netdb_integration -- --test-threads=1` | 40 passed, 0 failed |
| `cargo test --locked -p i2pr-daemon --test lookup_target_version_boundary -- --test-threads=1` | 12 passed, 0 failed |
| `cargo test --locked --workspace --all-targets -- --test-threads=1` | exit 0; 323 suites passed, 0 failed (after building `target/debug/i2pr-app-fixture-secured` with the Linux static-fixture workflow) |
| `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` | exit 0 |
| `RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps` | exit 0 |
| `cargo test --locked --workspace --doc` | exit 0, 0 doctests |
| `bash scripts/check-public-join-indexer-page-evidence.sh --self-test` | exit 0 |
| Full AGENTS.md checker floor (dependency direction, runtime/console boundaries, planning/doc/skill/comment/managed-app/evidence checkers, `check-workflow-validity.py`, vector/fixture manifest checks, `cargo deny check advisories bans sources`) | all 67 commands passed |
| bounded public-trial run (`run-indexer-620`) | `reason=typed-rejection-observed`, `elapsed_seconds=861`, `shutdown_clean=1`, `page_retrieved=0`, `gate_open=1`, `classic_leaseset=0`; in budget 2 lookups, 4 tunnel installs, 62 new floodfills and 5 typed rejections (4 DSA-SHA1, 1 ECDSA-P256); `signing_types=0,1`, `algorithms=0,1`, `encryption_key_count=2`, `encryption_key_type_mask=80`, `has_x25519=true`, `has_mlkem768=true`, `no_usable_x25519=0` |
| post-run checks | identity mtime unchanged; TCP/UDP 17654 free; no i2pr process; `git diff --exit-code -- docs/operations/public-trial/i2pr.toml` clean (md5 `bff0042fc4d0279adf85fd9cf1e7374b`); clean log 0 PEM/URL/panic markers and 0 ERROR-level lines |

## What this plan does not claim

No page was retrieved; no validated streamable LeaseSet2 was accepted; no Streaming SYN was sent; no HTTP 200 hosts page was observed; no classed dual-transport record, no `R`, and no `B`/`C` capability was earned. This plan publishes no capability letter, grants no `R`, keeps `router.version=0.9.62`, leaves `specs/support.toml` advertised entries at zero, keeps `caps=f` refused, and does not change any acceptance policy. Plans 613, 614, 615, 616, 617, 618 and 619 closures and the accepted ADRs are not rewritten. A retry is not authorized as an unchanged replay: the next bounded step is the named verification-only legacy-signature successor with a reviewed crypto-dependency decision.
