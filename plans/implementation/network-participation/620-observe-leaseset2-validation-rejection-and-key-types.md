# Plan 620 — observe the LeaseSet2 validation rejection and key types

**Status:** closed — `passed-observable-leaseset2-validation-rejection-and-key-types`. Closure: `plans/closure/network-participation/620-status.md`. Corrective successor to blocked Plan 619. **Predecessor:** Plan 619 (closed blocked at `blocked-page-not-retrieved`; closure `plans/closure/network-participation/619-status.md` is authoritative and is not rewritten). **Subsystem:** network-participation. **Classification:** infrastructure (observability; not a capability claim).
**Registered:** 2026-12-20.
**Depends on:** Plan 619's finalized closure (its source attribution of the missing validated streamable LeaseSet2). Plans 589/591/597, Plan 614, Plan 618, ADR 0050, ADR 0052, and ADR 0053 remain in force and unchanged. Plan 617 remains blocked at `blocked-page-not-retrieved`.
**Posture:** Public I2P. One process at a time on unchanged identity `2ec1012d` and unchanged committed `docs/operations/public-trial/i2pr.toml`; no second router, hosted indexer, local fixture, or clearnet fetch. The overlay and outside-git seed remain uncommitted; evidence is a sanitized observation.

## 1. Objective

Make the `ValidatedLeaseSet2::from_lease_set2` rejection stage and the LeaseSet2's declared signing and encryption key-type codes observable, typed, and privacy-safe on the tunnel-recovered lease lookup path; then use one bounded public-trial window to record the actual rejection stage and key types for the two shipped indexer destinations.

1. **Typed rejection summary.** Add a privacy-safe summary that names the validation stage and the declared destination signing type plus the present encryption key type codes, and return it on the LeaseSet2 ingest path instead of discarding the validation error.
2. **Bounded counters and log.** Surface the summary in the existing destination-tunnel counters and one sanitized log line, keeping the existing public `handle_database_store_lease_set2` behavior and every acceptance policy unchanged.
3. **One bounded public observation window.** Run the unchanged trial identity/config with the uncommitted overlay and outside-git seed; pass only when the clean log records at least one typed rejection with its signing and encryption key-type codes; otherwise close blocked naming the first missing observation.

## 2. Why ready

Plan 619's closure identifies the exact source owner and leaves the next question answerable by observation:

- `plans/closure/network-participation/619-status.md` records eight recovered `leaseset2` `DatabaseStore` responses, none accepted as a validated streamable LeaseSet2; `ValidatedLeaseSet2::from_lease_set2` -> `verify_lease_set2` -> `verify_signature` rejects every non-Ed25519 signing key, and `handle_database_store_lease_set2` maps every validation error to silent `Continue`.
- `crates/i2pr-crypto/src/lib.rs:471-508` accepts only `EdDsaSha512Ed25519` (`ROUTER_SIGNING_KEY_TYPE`); `crates/i2pr-crypto/src/lib.rs:559-575` verifies a LeaseSet2 with the destination or offline transient signing key.
- `crates/i2pr-netdb/src/lease_set2.rs:231-332` is the fail-closed validation sequence; `LeaseSet2ValidationError` already distinguishes encoded length, destination mismatch, signature, blinded publication, offline expiry, X25519 policy, freshness, and generic crypto errors.
- `crates/i2pr-netdb/src/lookup_engine.rs:993-1079` is the LeaseSet2 `DatabaseStore` handler and discards the validation error at `:1067-1070`.
- `crates/i2pr-daemon/src/netdb_seam.rs:540-595` maps the handler outcome into `LeaseSet2ResponseOutcome`; `crates/i2pr-daemon/src/destination_tunnels.rs:1407-1560` is the counter and log owner; `crates/i2pr-daemon/src/trial_destination.rs:900-1010` only reacts to `Completed`.
- `crates/i2pr-proto/src/common/keys.rs` already represents `SigningKeyType` (`DsaSha1` = 0, `EcdsaSha256P256` = 1, `EdDsaSha512Ed25519` = 7) and `CryptoKeyType` (`ElGamal` = 0, `X25519` = 4, `MlKem768X25519` = 6); `LeaseSet2EncryptionKey::key_type` exposes each key's type. `Destination::signing_key` and `LeaseSet2::destination` expose the signing type.
- The outside-git seed already decoded the two shipped destinations: `a0ce38ce` (`i2p-projekt.i2p`) is DSA-SHA1 with ElGamal; `6e27989e` (`notbob.i2p`) is ECDSA-P256 with ElGamal. Whether a recovered LS2 carries X25519 or ML-KEM keys is not yet observed and is exactly what this plan records.
- The existing trial driver, checker, gate, overlay, identity, and fetch path are preserved. No new protocol, destination path, checker, task, socket, dependency, configuration key, wire change, or `unsafe` code is needed.

## 3. Current implementation evidence

- `crates/i2pr-netdb/src/lease_set2.rs`: `LeaseSet2ValidationError` :45-140; validation sequence :231-332; `usable_x25519_key` :283-297; `LeaseSet2KeySelectionError` and `LeaseSet2EncryptionKey::key_type` in `crates/i2pr-proto/src/common/lease2.rs:158-210`.
- `crates/i2pr-netdb/src/lookup_engine.rs`: `ResponseOutcome` :888-900; `handle_database_store_lease_set2` :993-1079; the error-discarding arm is :1067-1070.
- `crates/i2pr-daemon/src/netdb_seam.rs`: `LeaseSet2ResponseOutcome` :52-63; response/store ingest mappings :540-595.
- `crates/i2pr-daemon/src/destination_tunnels.rs`: `DestinationTunnelCounters` :249-330; `LeaseStoreIngestOutcome` :397-430; `ingest_tunnel_lease_store` :1407-1560.
- `crates/i2pr-daemon/src/trial_destination.rs`: `finish_lease_ingest`/`finish_probe_ingest` :977-1003; recovered store logging :920-945.
- `scripts/check-public-join-indexer-page-evidence.sh`: existing pass checker; its `--self-test` is unchanged.
- Outside-git artifacts: `/home/sugarwookie/.local/share/i2pr-public-trial/run-indexer-619/` (`window.log`, `window.clean.log`, `i2pr-overlay.toml`, `status.txt`), `run-indexer-619-driver.sh`, and `indexer-seed-619.txt`; these are read-only inputs for the observation window and remain uncommitted.

## 4. Invariants

1. **No acceptance change.** `ValidatedLeaseSet2::from_lease_set2` keeps the same validation order and rejects every currently rejected record. No legacy signature verification, ElGamal decryption, X25519 policy relaxation, new destination selection, or standalone LeaseSet2 acceptance is added.
2. **Existing handler compatibility.** `handle_database_store_lease_set2` keeps its public signature and returns `Ok(ResponseOutcome::Continue)` on a validation rejection, so existing callers and tests that pin `Continue` remain green. The new observed function is additive.
3. **Privacy-safe summary only.** The rejection summary carries a static stage token, numeric algorithm/key-type codes, numeric counts, a bounded key-type bitmask, and one boolean. It never carries a destination prefix, hash, host, URL, key bytes, signature bytes, payload, or raw error string.
4. **Bounded.** The summary is fixed-size; the key-type scan is linear over the already-bounded decoded LeaseSet2 key list and allocates nothing; counters saturate; one rejection emits at most one log line per recovered store.
5. **No new authority.** No wire, config, task, timer, socket, dependency, crypto primitive, or `unsafe` change. `router.version` stays `0.9.62`; `specs/support.toml` advertised entries stay zero; `caps=f` stays refused; SAM/I2CP/console/service tunnels/transit stay off in the trial overlay; floodfill stays off locally.
6. **Public observation only.** The window uses the unchanged committed trial file, the unchanged identity `2ec1012d`, and the uncommitted overlay/seed; one process at a time; no local indexer, hosted fixture, second router, loopback substitution, or clearnet fetch. The observation is not a page-retrieval or interop pass.

## 5. Scope

### 5.1 In scope

- `crates/i2pr-netdb/src/lease_set2.rs`: `LeaseSet2KeySummary`, `LeaseSet2RejectionStage`, `LeaseSet2Rejection`, and its classification from `LeaseSet2ValidationError`.
- `crates/i2pr-netdb/src/lookup_engine.rs`: `LeaseSet2IngestOutcome` and `handle_database_store_lease_set2_observed`, with the existing handler delegating to it.
- `crates/i2pr-netdb/src/lib.rs`: re-export the additive types and function.
- `crates/i2pr-daemon/src/netdb_seam.rs`: `LeaseSet2ResponseOutcome::Rejected` and mapping in the two LeaseSet2 response/store ingest helpers.
- `crates/i2pr-daemon/src/destination_tunnels.rs`: `LeaseStoreIngestOutcome::Rejected`, bounded counters, and one sanitized log line.
- `crates/i2pr-daemon/src/trial_destination.rs` and `crates/i2pr-daemon/src/service_product.rs`: match the new outcome without changing phase or completing a lookup.
- Deterministic tests for the classification, key-type summary, observed handler, counters, seam mapping, and existing compatibility.
- One bounded public observation window (outside-git driver and artifacts), sanitized observation, and closure.
- Registry/roadmap/docs updates and a focused commit.

### 5.2 Out of scope

- Legacy DSA-SHA1 or ECDSA-P256 signature verification, any new crypto dependency, ADR/crypto review, ElGamal/AES+SessionTag, Red25519/ELS2, ML-KEM, or any change to `ValidatedLeaseSet2`.
- Selecting or subscribing to a different public destination; changing `docs/operations/public-trial/i2pr.toml`, `scripts/check-public-join-indexer-page-evidence.sh`, the Plan 589 gate, Plan 591 retry, Plan 597 shutdown, or Plan 614/618 records.
- Page retrieval, Streaming SYN, HTTP status, or any support/advertisement claim.

### 5.3 Explicitly refused

- Turning the observation into a `page_retrieved=1` claim; counting loopback, local, or replay evidence as a public result; hosting an indexer; fetching over clearnet; adding a second router; weakening any checker or gate; logging full destinations, hashes, URLs, keys, signatures, or raw payloads; editing Plan 619's closure; re-running unchanged Plan 619 without the new typed observation; adding new crypto before the observation names the required algorithm.

## 6. Required production changes

Only the additive observability surface in `i2pr-netdb` and `i2pr-daemon` listed in §5.1, plus focused tests and docs. No wire/config/task/socket/dependency/`unsafe` change.

## 7. Work packages

1. **WP1 — typed rejection summary and key summary.** In `lease_set2.rs`, add a fixed-size key summary (signing type, encryption key count, a 16-bit mask for encryption key type codes 0-15, and an "other type code" boolean), a coercion-safe rejection stage enum, and the mapping from `LeaseSet2ValidationError` to the summary. Map `CryptoError::UnsupportedAlgorithm` to an unsupported-signature stage carrying the numeric algorithm; keep other crypto errors in a generic crypto stage. Add unit tests for DSA-SHA1, ECDSA-P256, and mismatched signature failure, and a key summary test with ElGamal-only and X25519/ML-KEM-768 keys.
2. **WP2 — observed ingest outcome.** In `lookup_engine.rs`, add `LeaseSet2IngestOutcome` (`Response` or `Rejected`) and `handle_database_store_lease_set2_observed`, return the rejection summary on validation failure while leaving the lookup active, and keep `handle_database_store_lease_set2` as a wrapper returning `Continue`. Re-export both.
3. **WP3 — seam and daemon counters/log.** Add `LeaseSet2ResponseOutcome::Rejected`; use the observed handler in `ingest_lease_set2_response`/`ingest_lease_set2_store`; in `ingest_tunnel_lease_store` add `LeaseStoreIngestOutcome::Rejected` and counters `ls2_records_validation_rejected`, `ls2_records_unsupported_signing`, `ls2_records_no_usable_x25519` (preserving `ls2_records_signature_rejected` for unsupported/invalid signature stages), and emit the sanitized line `indexer leaseset2 validation rejected` with stage, algorithm, signing_type, encryption key count, key-type mask, and other-type boolean. Update trial/probe handlers so no phase advances and no probe completes.
4. **WP4 — deterministic tests.** Prove: observed outcome is `Rejected` for a legacy-signed LS2 and the wrapper still returns `Continue`; the lookup stays active and never emits a SYN or completes; DSA-SHA1 yields algorithm 0, ECDSA-P256 yields algorithm 1; key mask distinguishes ElGamal-only (bit 0) from X25519 (bit 4)/ML-KEM-768 (bit 6); the daemon counters increment exactly once and the log line contains only the sanitized fields; seam maps the rejection; existing destination-tunnel, trial-destination, netdb, and checker tests remain green.
5. **WP5 — bounded public observation window.** Build the binary; verify overlay/seed outside git and identity mtime; ensure port 17654 is free; start one process on the unchanged config with the uncommitted overlay; wait for the Plan 589 gate; run the outside-git 620 driver that stops on a retrieved page, a Plan 589 early stop, 480 seconds after the gate, or after both shipped destinations produce a validation-rejection observation; request graceful shutdown; sanitize the log; write `observation.txt` with counts, stage, signing type, algorithm, key-type mask, page_retrieved, and shutdown; verify identity mtime and ports.
6. **WP6 — closure and handoff.** Write `plans/closure/network-participation/620-status.md` with the requirement matrix, exact commands/results, sanitized observation, interpretation (especially whether X25519/ML-KEM keys are present), limitations, and the explicit next step: a successor plan for verification-only legacy signature support if the X25519 policy is satisfiable, or a separate explicit legacy-encryption/modern-destination decision if it is not. Update the registry, roadmap, and any affected architecture note; commit the code/tests/docs/closure with the outside-git observation referenced only by its sanitized counts.

## 8. Failure, cancellation, restart, and contention semantics

One process at a time; no second process on the same data directory; port 17654 free before and after. The bounded driver stops at a page, a Plan 589 early stop, 480 seconds after the gate, or after the observation; SIGTERM graceful shutdown follows the existing allowance. A failed or absent observation closes the plan blocked naming the first missing line/field and the exact source owner, not by replaying unchanged inputs. If the observation shows no X25519/ML-KEM encryption key, the closure records that fact and does not add legacy signature verification as if it would be sufficient. Cancellation follows Plan 597's shutdown admission. No raw log, overlay, seed, or identity is committed.

## 9. Compatibility and migration

Additive Rust APIs only; existing `handle_database_store_lease_set2` and `ResponseOutcome` behavior are unchanged; no wire/config compatibility change; the committed trial file is unchanged; no existing counter is removed or renumbered. The new counters are diagnostic-only; no acceptance decision reads them.

## 10. Required tests

- `cargo test --locked -p i2pr-netdb --lib lease_set2 -- --test-threads=1`
- `cargo test --locked -p i2pr-netdb --lib lookup_engine -- --test-threads=1`
- `cargo test --locked -p i2pr-netdb --all-targets`
- `cargo test --locked -p i2pr-daemon --lib destination_tunnels -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --lib netdb_seam -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --test destination_tunnel_unit -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --test netdb_tunnel_unit -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --test netdb_integration -- --test-threads=1`
- `bash scripts/check-public-join-indexer-page-evidence.sh --self-test`
- Routine floor per `AGENTS.md` (fmt, workspace check, sibling fixture/apphost/appd/appctl build, workspace tests, clippy, doc, doctest, all listed checkers, cargo-deny).

## 11. Verification commands

```text
cargo test --locked -p i2pr-netdb --all-targets
cargo test --locked -p i2pr-daemon --lib destination_tunnels -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib netdb_seam -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib trial_destination -- --test-threads=1
bash scripts/check-public-join-indexer-page-evidence.sh --self-test
```

Live run: unchanged `docs/operations/public-trial/i2pr.toml` plus the uncommitted overlay under `/home/sugarwookie/.local/share/i2pr-public-trial/` enabling exploration, the trial destination, and the two shipped subscriptions with the outside-git seed; one `target/debug/i2pr run --config <overlay>`; bounded driver stops on page, early stop, 480 seconds after the gate, or the typed observation; sanitize; verify identity and ports.

## 12. Documentation

Update `plans/registry.md`, `plans/subsystems/network-participation-roadmap.md` (§7 row; §4/§8 narrative at closure), and the relevant architecture note if it describes the LeaseSet2 validation outcome. No advertisement, support-inventory, README support, or operator-trial config change.

## 13. Acceptance criteria

1. Source tests prove the typed rejection summary, key-type mask, observed handler, compatibility wrapper, seam mapping, counters, and sanitized log fields; no new dependency or `unsafe` code.
2. The full routine floor is green; `check-public-join-indexer-page-evidence.sh --self-test` is green; no checker or gate is weakened.
3. The bounded public window uses identity `2ec1012d` and the unchanged trial file; one process; the Plan 589 gate opens; at least one `indexer leaseset2 validation rejected` line records a static stage, numeric algorithm, signing type, and encryption key-type mask; `page_retrieved=0` and no Streaming SYN is sent; the shutdown is clean; identity mtime is unchanged; ports are free.
4. The closure records the exact observed codes and interprets whether a usable X25519/ML-KEM encryption key is present, naming the next bounded step. If the public window produces no typed rejection, the plan closes blocked at `blocked-observation-not-observed` with the exact source owner rather than replaying.

## 14. Stop conditions

No live typed rejection; a page is retrieved and the observation is mistaken for a validation pass; loopback/local/clearnet substitution; hosted/local indexer; second router; changed committed trial file; new task/timer/socket/dependency/crypto primitive; weakened checker/gate; raw log/destination/hash/URL/key committed; `caps=f` or `router.version` change; `specs/support.toml` promotion; orphan process.

## 15. Closure evidence required

`plans/closure/network-participation/620-status.md` with commits, requirement-to-evidence matrix, local/CI labels, exact commands and outcomes, sanitized observation fields (`gate_open`, `ls2_validation_rejected`, `unsupported_signing`, `signing_types`, `encryption_key_type_mask`, `other_encryption_key_types`, `no_usable_x25519`, `page_retrieved`, `shutdown`), identity/ports, limitations (no page/interop claim), registry/roadmap updates, and the named successor decision.

## 16. Handoff notes

Owner: `crates/i2pr-netdb/src/lease_set2.rs` and `crates/i2pr-netdb/src/lookup_engine.rs`; daemon wiring in `crates/i2pr-daemon/src/{netdb_seam,destination_tunnels,trial_destination}.rs` and `service_product.rs` if its outcome match is exhaustive. Reuse `DestinationTunnelCounters` and the existing `tracing::info!` style; do not add a new logging facility. Do not touch `scripts/check-public-join-indexer-page-evidence.sh`, the Plan 589 gate, or Plan 619's closure. The successor plan for legacy verification must add a reviewed dependency/ADR and stay verification-only; do not add it in this plan.
