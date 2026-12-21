# Plan 621 — verify legacy LeaseSet2 signatures (DSA-SHA1 and ECDSA-P256)

**Status:** registered (2026-12-21). **Subsystem:** network-participation. **Classification:** capability (verification-only interoperability; no capability advertisement). **Registered:** 2026-12-21.
**Predecessor:** Plan 620's passed closure (`plans/closure/network-participation/620-status.md`), whose named successor is this verification-only legacy-signature plan. **Depends on:** Plan 620's closure, ADR 0004 (legacy algorithms are verification/decode-only), ADR 0005 as amended by ADR 0054 (reviewed `dsa`/`p256`/`sha1` dependencies), Plan 619's blocked closure (unchanged, not rewritten).
**Posture:** Public I2P. One bounded public-trial window after the deterministic implementation, on the unchanged identity `2ec1012d` and the unchanged committed `docs/operations/public-trial/i2pr.toml`; the overlay and outside-git seed remain uncommitted. No second router, hosted indexer, loopback substitution, or clearnet fetch.

## 1. Objective

Add verification-only DSA-SHA1 (signing type 0) and ECDSA-SHA256-P256 (signing type 1) signature verification to `i2pr-crypto::verify_signature`, with the reviewed `dsa` 0.7, `p256` 0.14 and `sha1` 0.11 dependencies (ADR 0054), preserving the Ed25519 default, generation policy, validation order, and every existing rejection. Then use one bounded public-trial window to observe whether the two shipped indexer LeaseSet2s pass signature verification and proceed to the X25519 policy and freshness stages, and whether an indexer page is retrieved; otherwise close blocked naming the first remaining stage or the first missing observation.

1. **Reviewed legacy verification.** Accept DSA-SHA1 and ECDSA-P256 in `verify_signature` by declared public-key/signature type. Keys and signatures are big-endian; verification uses the fixed I2P DSA 1024/160 parameters and SHA-1, or NIST P-256 and SHA-256. No generation, signing, or other legacy type is added.
2. **Deterministic tests and unchanged rejections.** Prove valid legacy vectors verify, mutated messages/signatures fail, declared type mismatches fail as invalid signatures, unsupported types 2-6 still return `UnsupportedAlgorithm`, and `ValidatedLeaseSet2::from_lease_set2` reaches its existing later stages (X25519 policy, freshness) for validly signed legacy records.
3. **One bounded public observation window.** Run the unchanged trial identity/config with an uncommitted overlay and an outside-git seed; pass only when the clean log records either a retrieved indexer page or a typed rejection stage other than `unsupported-signing-algorithm`, and record the exact outcome without claiming a page that was not retrieved.

## 2. Why ready

Plan 620's closure identifies the exact source owner and the encryption-key posture:

- `plans/closure/network-participation/620-status.md` records five in-budget typed rejections: four DSA-SHA1 (`algorithm=0 signing_type=0`) and one ECDSA-P256 (`algorithm=1 signing_type=1`), all `stage="unsupported-signing-algorithm"` with two encryption keys and type mask 80 (X25519 + ML-KEM-768), `has_other_encryption_key_types=false`, `has_x25519=true`, `has_mlkem768=true`, `no_usable_x25519=0`, `classic_leaseset=0`, `page_retrieved=0`.
- `crates/i2pr-crypto/src/lib.rs:471-508` accepts only `EdDsaSha512Ed25519`; `crates/i2pr-crypto/src/lib.rs:559-575` verifies a LeaseSet2 with the destination or offline transient signing key.
- `crates/i2pr-proto/src/common/keys.rs` already types `SigningKeyType` with `DsaSha1` (0, public key 128, signature 40), `EcdsaSha256P256` (1, public key 64, signature 64) and enforces the lengths in `SigningPublicKey::new` and `SignatureValue::new`.
- `crates/i2pr-netdb/src/lease_set2.rs:231-332` is the fail-closed validation sequence: encoded length, destination hash, expected key, signature, blinded publication, offline expiry, X25519 policy, freshness. `verify_lease_set2` is the only signature step, so a legacy verifier reaches the existing X25519 policy and freshness stages with no reordering.
- The I2P specification (common-structures) gives DSA-SHA1 128-byte public keys and 40-byte signatures, ECDSA-SHA256-P256 64-byte public keys and 64-byte signatures, and big-endian encoding except EdDSA/RedDSA.
- Pinned i2pd 2.61.0 `libi2pd/Crypto.cpp` and `libi2pd/Signature.cpp` and pinned Java I2P 2.13.0 `net.i2p.crypto.CryptoConstants` and `DSAEngine` agree on the fixed DSA `p`, `q`, `g` and on 40-byte `r||s` with SHA-1; the fixed parameters are 1024/160 and `y` is the 128-byte public key. RFC 6979 Appendix A.2.5 supplies the NIST P-256 public key and SHA-256 `r||s` vector for the message "sample".
- `cargo info` and a local fetch resolve `dsa` 0.7.0 (Apache-2.0 OR MIT, MSRV 1.85), `p256` 0.14.0 (Apache-2.0 OR MIT, MSRV 1.85), `sha1` 0.11.0 (MIT OR Apache-2.0, MSRV 1.85), with `ecdsa` 0.17.1, `elliptic-curve` 0.14.3, `primeorder` 0.14.0, `crypto-bigint` 0.7.x, `rfc6979` 0.6.0, `signature` 3.0.0, `der` 0.8.3, `digest` 0.11.3 and `sha2` 0.11.x either already in `Cargo.lock` or newly resolved; none has a RustSec advisory. ADR 0054 records the review.
- `crates/i2pr-crypto/src/lib.rs` API: `dsa::Components::from_components(p, q, g)`, `dsa::VerifyingKey::from_components(components, y)`, `dsa::Signature::from_components(r, s)`, `p256::ecdsa::VerifyingKey::from_sec1_bytes`, `p256::ecdsa::Signature::from_slice`, and `signature::hazmat::PrehashVerifier::verify_prehash` on both verifying keys.
- The existing trial driver, checker, Plan 589 gate, overlay, identity, and fetch path are preserved. No new protocol, destination path, checker, task, socket, configuration key, wire change, or `unsafe` code is needed.

## 3. Current implementation evidence

- `crates/i2pr-crypto/src/lib.rs`: `CryptoError` :110-140; `verify_signature` :471-508; `verify_router_info` :511-517; `verify_lease_set2` :559-575; `verify_meta_lease_set` :578-599; existing Ed25519 tests :655-730.
- `crates/i2pr-proto/src/common/keys.rs`: `SigningKeyType` :6-86; `SigningPublicKey::new` :205-213; `SignatureValue::new` :245-253.
- `crates/i2pr-netdb/src/lease_set2.rs`: validation sequence :396-485; `LeaseSet2Rejection::from_error` :250-300; legacy rejection tests :1255-1360.
- `crates/i2pr-daemon/tests/destination_tunnel_unit.rs`: `legacy_dsa_ls2` helper :253-280; `legacy_dsa_leaseset2_rejection_is_typed_and_counted` :607-640.
- `crates/i2pr-netdb/src/router_info.rs`: `verify_signature` mapping :250-280 (legacy RouterInfo verification follows the same dispatch).
- `crates/i2pr-crypto/Cargo.toml`, workspace `Cargo.toml` `[workspace.dependencies]`, `docs/architecture/i2pr-crypto.md`, `docs/architecture/dependency-graph.md`.
- Outside-git artifacts: `/home/sugarwookie/.local/share/i2pr-public-trial/run-indexer-620/` (`window.log`, `window.clean.log`, `status.txt`, `i2pr-overlay.toml`), `run-indexer-620-driver.sh`, and `indexer-seed-619.txt`; the overlay and seed are read-only inputs and remain uncommitted.

## 4. Invariants

1. **Verification only.** No signing, key generation, identity/RouterInfo generation, or legacy algorithm policy change. ADR 0004's generated identity stays Ed25519 (type 7) + X25519 (type 4). No ElGamal decryption, Red25519/ELS2 change, or ML-KEM change.
2. **Validation order preserved.** `ValidatedLeaseSet2::from_lease_set2` keeps encoded length, destination hash, expected key, signature, blinded flag, offline expiry, X25519 policy, freshness. A valid legacy signature moves a record to the existing later stages; it does not bypass any of them.
3. **Unsupported stays unsupported.** Types 2-6 (P-384, P-521, RSA) and unknown types return `CryptoError::UnsupportedAlgorithm { algorithm, context: "signature verification" }` with the numeric code, so `LeaseSet2Rejection::from_error` still classifies them as `unsupported-signing-algorithm`. RedDSA type 11 keeps its separate `red25519` path.
4. **Typed failures.** A signature whose declared type differs from the public key's declared type returns `CryptoError::InvalidSignature`. Wrong key/signature lengths (already prevented by constructors) return `InvalidKey` or `InvalidSignature`, never a panic. Verification performs no allocation beyond the reviewed crates' bounded key construction; no unbounded input is copied.
5. **No new authority.** No wire, config, task, timer, socket, or `unsafe` change. `router.version` stays `0.9.62`; `specs/support.toml` advertised entries stay zero; `caps=f` stays refused; SAM/I2CP/console/service tunnels/transit stay off in the trial overlay; floodfill stays off locally.
6. **Public observation only.** The window uses the unchanged committed trial file, the unchanged identity `2ec1012d`, and the uncommitted overlay/seed; one process at a time; no local indexer, hosted fixture, second router, loopback substitution, or clearnet fetch. The observation is not an advertisement.

## 5. Scope

### 5.1 In scope

- `docs/adr/0054-legacy-signature-verification-dependencies.md` (crypto dependency review).
- Workspace `Cargo.toml` `[workspace.dependencies]` and `crates/i2pr-crypto/Cargo.toml`: add `dsa` 0.7, `p256` 0.14 (`ecdsa` feature), `sha1` 0.11 with default features off.
- `crates/i2pr-crypto/src/legacy_signature.rs` (new module): fixed I2P DSA parameters, `verify_dsa_sha1`, `verify_ecdsa_p256`, and the big-endian key/signature parsing with typed errors.
- `crates/i2pr-crypto/src/lib.rs`: `mod legacy_signature`; dispatch `verify_signature` by `SigningKeyType`; unit and vector tests.
- `crates/i2pr-crypto/Cargo.lock` via `cargo update`/build (committed lockfile).
- `crates/i2pr-netdb/src/lease_set2.rs`: update the two legacy rejection tests to the new stage and unsupported test type; add valid DSA/P-256 validation-stage tests.
- `crates/i2pr-daemon/tests/destination_tunnel_unit.rs`: update the legacy DSA rejection test to the new stage/counters; add a positive legacy-verification ingest test.
- `docs/architecture/i2pr-crypto.md` and `docs/architecture/dependency-graph.md`: dependency table and purpose updates.
- Deterministic tests and vectors; one bounded public observation window (outside-git driver and artifacts), sanitized observation, and closure.
- Registry/roadmap/docs updates and a focused commit.

### 5.2 Out of scope

- ECDSA P-384/P-521 (types 2/3) and RSA (types 4-6) verification; RedDSA type 11 changes; ElGamal/AES+SessionTag; ML-KEM or ECIES changes.
- Any signing or key generation with legacy algorithms; changing the generated identity policy or RouterInfo publication signing.
- Selecting or subscribing to a different public destination; changing `docs/operations/public-trial/i2pr.toml`, `scripts/check-public-join-indexer-page-evidence.sh`, the Plan 589 gate, Plan 591 retry, Plan 597 shutdown, or Plan 614/618 records.
- Advertising a support entry, README support claim, or any capability/version/RouterInfo statement beyond the tested subset.
- A Streaming SYN, HTTP status claim, or interop claim not observed in the window.

### 5.3 Explicitly refused

- Turning the observation into a `page_retrieved=1` claim; counting loopback, local, or replay evidence as a public result; hosting an indexer; fetching over clearnet; adding a second router; weakening any checker or gate; logging full destinations, hashes, URLs, keys, signatures, or raw payloads; editing Plan 619's or Plan 620's closure; adding new crypto beyond ADR 0054; changing validation order or X25519 policy to make a record pass.

## 6. Required production changes

`i2pr-crypto` verification dispatch and the new `legacy_signature` module; workspace and crate dependency entries; lockfile; focused tests; architecture docs. No wire, config, runtime, daemon logic, or log-format change.

## 7. Work packages

1. **WP1 — ADR and dependency review.** Land ADR 0054; add `dsa = { version = "0.7", default-features = false }`, `p256 = { version = "0.14", default-features = false, features = ["ecdsa"] }`, `sha1 = { version = "0.11", default-features = false }` to `[workspace.dependencies]` and `crates/i2pr-crypto/Cargo.toml`. Run `cargo deny check advisories bans sources` and record the resolved lock family. Update `docs/architecture/dependency-graph.md` (`i2pr-crypto` row) and `docs/architecture/i2pr-crypto.md`.
2. **WP2 — legacy verification module.** Add `crates/i2pr-crypto/src/legacy_signature.rs`: the I2P fixed DSA `p`, `q`, `g` constants (from pinned i2pd 2.61.0 and Java I2P 2.13.0), `verify_dsa_sha1(public_key, message, signature)` (SHA-1 prehash via `sha1::Sha1`, `Components::from_components`, `VerifyingKey::from_components`, `Signature::from_components`, `verify_prehash`), and `verify_ecdsa_p256(public_key, message, signature)` (0x04-prefixed SEC1 point, SHA-256 prehash via workspace `sha2`, `Signature::from_slice`, `verify_prehash`). Return `InvalidKey` for malformed keys, `InvalidSignature` for malformed/zero components or failed verification, and `UnsupportedAlgorithm` only from the dispatcher. In `lib.rs`, `verify_signature` matches the public key type: Ed25519 keeps its exact existing path, types 0 and 1 require the same declared signature type and call the module, and every other type returns `UnsupportedAlgorithm` with the key type's numeric code.
3. **WP3 — deterministic tests and vectors.** In `i2pr-crypto`, embed: the RFC 6979 A.2.5 P-256 public key and the SHA-256 "sample" signature (64-byte `r||s`) proving valid verification and rejecting a mutated message/signature; an independently generated DSA-SHA1 vector under the I2P fixed parameters (public `y`, a fixed message, 40-byte `r||s` generated by an external DSA implementation—OpenSSL or Python cryptography—not by this crate), proving valid verification, rejecting a mutated message/signature, rejecting a zero `r` or `s`, and rejecting a signature with mismatched declared type. Prove a type-2 (P-384) key still returns `UnsupportedAlgorithm { algorithm: 2, .. }`, an unknown type returns its numeric code, and all existing Ed25519 tests remain green. In `i2pr-netdb`, update `legacy_dsa_leaseset2_is_rejected_with_elgamal_key_summary` and `legacy_ecdsa_leaseset2_reports_present_key_type_bits` to the new `InvalidSignature` stage (the zero signatures are now malformed rather than unsupported) while keeping the key summary assertions, add a P-384 unsupported-stage test (algorithm 2), and add tests where a valid DSA and a valid P-256 signature over the record preimage reach `NoUsableX25519` with ElGamal-only keys and `Ok` with X25519 + ML-KEM-768 keys and fresh times. In `i2pr-daemon`, update `legacy_dsa_leaseset2_rejection_is_typed_and_counted` to `ls2_records_signature_rejected` and `ls2_records_unsupported_signing=0`, and add a valid legacy-signature ingest test. Verify `lookup_target_version_boundary.rs` rule 3 still passes (the validation call site is unchanged).
4. **WP4 — architecture docs.** Record the new dependencies, verification-only role, fixed DSA group, and the unsupported types in `docs/architecture/i2pr-crypto.md`; update the `i2pr-crypto` row in `docs/architecture/dependency-graph.md`.
5. **WP5 — bounded public observation window.** Build `target/debug/i2pr`; verify the overlay/seed outside git and the identity mtime; confirm TCP/UDP 17654 free; start one process on the unchanged config with the uncommitted overlay; wait for the Plan 589 gate; run an outside-git 621 driver that stops on a retrieved indexer page, a Plan 589 early stop, 480 seconds after the gate, or a typed rejection whose stage is no longer `unsupported-signing-algorithm`; request graceful shutdown; sanitize the log; record counts of the gate, lookups, new floodfills, typed rejection stages (with numeric algorithm and signing type), `no_usable_x25519`, `expired`, `classic_leaseset`, `page_retrieved`, shutdown, identity mtime, and ports.
6. **WP6 — closure and handoff.** Write `plans/closure/network-participation/621-status.md` with the requirement matrix, exact commands/results, sanitized observation, interpretation (did signature verification pass, did the record reach X25519/freshness, did a page follow), limitations, and the next named step. Update `plans/registry.md`, `plans/subsystems/network-participation-roadmap.md` (§7 row; §4/§8 narrative at closure), and commit code/tests/docs/closure with the outside-git observation referenced only by sanitized counts.

## 8. Failure, cancellation, restart, and contention semantics

One process at a time; no second process on the same data directory; port 17654 free before and after. The bounded driver stops at a retrieved page, a Plan 589 early stop, 480 seconds after the gate, or a typed rejection with a stage other than `unsupported-signing-algorithm`; SIGTERM graceful shutdown follows the existing allowance. A failed or absent observation closes the plan blocked naming the first missing line/field and the exact source owner (for example, the X25519 policy or freshness stage), not by replaying unchanged inputs. If the window shows a rejection at `invalid-signature`, that is a verification-content defect to diagnose before any further window. Cancellation follows Plan 597's shutdown admission. No raw log, overlay, seed, or identity is committed.

## 9. Compatibility and migration

Additive Rust behavior only: previously rejected legacy signatures now verify; previously unsupported types 2-6 remain `UnsupportedAlgorithm`; Ed25519 behavior, public API signatures, wire formats, configuration, and the committed trial file are unchanged. No existing counter, log stage token, or status token is removed or renamed; `unsupported-signing-algorithm` still exists for types 2-6 and unknown types. The new dependency versions are workspace-centralized and recorded in the lockfile; `cargo deny` advisories/bans/sources stay green.

## 10. Required tests

- `cargo test --locked -p i2pr-crypto --all-targets`
- `cargo test --locked -p i2pr-crypto --lib signature -- --test-threads=1`
- `cargo test --locked -p i2pr-netdb --lib lease_set2 -- --test-threads=1`
- `cargo test --locked -p i2pr-netdb --all-targets`
- `cargo test --locked -p i2pr-daemon --test destination_tunnel_unit -- --test-threads=1`
- `cargo test --locked -p i2pr-daemon --test lookup_target_version_boundary -- --test-threads=1`
- `cargo test --locked -p i2pr-netdb --lib router_info -- --test-threads=1`
- `cargo deny check advisories bans sources`
- `bash scripts/check-public-join-indexer-page-evidence.sh --self-test`
- Routine floor per `AGENTS.md` (fmt, workspace check, sibling fixture/apphost/appd/appctl build with static fixture variant, workspace tests with `--test-threads=1`, clippy, doc, doctest, all listed checkers).

## 11. Verification commands

```text
cargo test --locked -p i2pr-crypto --all-targets
cargo test --locked -p i2pr-netdb --all-targets
cargo test --locked -p i2pr-daemon --test destination_tunnel_unit -- --test-threads=1
cargo deny check advisories bans sources
bash scripts/check-public-join-indexer-page-evidence.sh --self-test
```

Live run: unchanged `docs/operations/public-trial/i2pr.toml` plus the uncommitted overlay under `/home/sugarwookie/.local/share/i2pr-public-trial/` enabling exploration, the trial destination, and the two shipped subscriptions with the outside-git seed; one `target/debug/i2pr run --config <overlay>`; bounded driver stops on page, early stop, 480 seconds after the gate, or a typed rejection stage other than `unsupported-signing-algorithm`; sanitize; verify identity and ports.

## 12. Documentation

Update `plans/registry.md`, `plans/subsystems/network-participation-roadmap.md` (§7 row; §4/§8 narrative at closure), `docs/architecture/i2pr-crypto.md`, `docs/architecture/dependency-graph.md`, and ADR 0054. No advertisement, support-inventory, README support, or operator-trial config change.

## 13. Acceptance criteria

1. Workspace and `i2pr-crypto` dependencies match ADR 0054; `cargo deny check advisories bans sources` is green; no local primitive or `unsafe` code is added.
2. `verify_signature` verifies the DSA-SHA1 and ECDSA-P256 vectors, rejects mutations, type mismatches, and zero/malformed components with typed errors, keeps Ed25519 behavior, and returns `UnsupportedAlgorithm` with the numeric code for types 2-6 and unknown types.
3. `ValidatedLeaseSet2::from_lease_set2` keeps its validation order: valid legacy-signed records reach the existing X25519 policy and freshness stages; invalid signatures still return `InvalidSignature`; unsupported types still return `UnsupportedAlgorithm`.
4. Deterministic tests and the full routine floor are green; no checker or gate is weakened.
5. The bounded public window uses identity `2ec1012d` and the unchanged trial file; the Plan 589 gate opens; the clean log records either a retrieved page or a typed rejection stage other than `unsupported-signing-algorithm`; shutdown is clean; identity mtime is unchanged; ports are free.
6. The closure records the exact observed stages/fields and interprets whether signature verification passed, whether X25519/freshness passed, and whether a page followed, naming the next bounded step. If no new typed observation, close blocked at `blocked-observation-not-observed` with the exact source owner.

## 14. Stop conditions

A page is retrieved and treated as a validation pass without checking the streaming/probe path; a local, loopback, second-router, hosted-indexer, or clearnet substitution; changed committed trial file; new task/timer/socket or wire change; weakened checker/gate; raw log/destination/hash/URL/key/signature committed; `caps=f` or `router.version` change; `specs/support.toml` promotion; adding signing/generation or types 2-6 without a new ADR; orphan process.

## 15. Closure evidence required

`plans/closure/network-participation/621-status.md` with commits, requirement-to-evidence matrix, local/CI labels, exact commands and outcomes, sanitized observation fields (`gate_open`, `ls2_validation_rejected`, `stages`, `algorithms`, `signing_types`, `no_usable_x25519`, `expired`, `page_retrieved`, `shutdown`), identity/ports, limitations (no claim beyond the observed page/record), registry/roadmap updates, and the named successor decision.

## 16. Handoff notes

Owner: `crates/i2pr-crypto/src/lib.rs` and new `crates/i2pr-crypto/src/legacy_signature.rs`; test updates in `crates/i2pr-netdb/src/lease_set2.rs` and `crates/i2pr-daemon/tests/destination_tunnel_unit.rs`. Use the existing `CryptoError` variants; do not add a new logging facility or change daemon log lines. Do not modify `scripts/check-public-join-indexer-page-evidence.sh`, the Plan 589 gate, or Plan 619/620 closures. Reuse the Plan 620 overlay and outside-git seed from `run-indexer-620/`; create a fresh `run-indexer-621/` directory and driver; never commit them. Any signing/generation, P-384/P-521/RSA, or advertisement request is a new plan with a new ADR.
