# Plan 593 — hybrid ML-KEM-768 ratchet and LeaseSet

**Status:** ready.
**Subsystem:** destination-streaming. **Classification:** capability.
**Registered:** 2026-12-12.
**Depends on:** Plan 126 passed (`Noise_IKelg2+hs2_25519_ChaChaPoly_SHA256`, type-4 New Session). Plan 134 stays the local streaming authority and is not reopened.
**Posture:** Proposal 169 hybrid only. FIPS 203 ML-KEM, not Kyber. One hybrid variant: ML-KEM-768 (encryption type 6) beside type-4 X25519. No public network. Nothing advertised.

## 1. Objective

A destination can open and accept an ECIES session that mixes X25519 with ML-KEM-768, against unmodified pinned i2pd 2.61.0 and Java I2P 2.13.0, while a type-4 peer still completes the classical handshake.

## 2. Why ready

Those routers ship hybrid ratchet by default (i2pd 2.58, Java 2.11). Their usual LeaseSet lists type 6 and type 4, so today's `usable_x25519_key` still connects and never exercises the hybrid. A LeaseSet that lists only type 6 is `X25519NotFound`. The static key on the LeaseSet stays 32 bytes; the ML-KEM encapsulation key is ephemeral inside New Session. Router and destination key certificates stay type 4 (`allowed_in_identity` already refuses types 5–7). That split is the spec, and the type codes already decode in `crates/i2pr-proto/src/common/keys.rs`.

## 3. Current implementation evidence

`crates/i2pr-crypto/src/ecies.rs` implements the two-section type-4 New Session and New Session Reply, protocol name `Noise_IKelg2+hs2_25519_ChaChaPoly_SHA256`. `LeaseSet2::usable_x25519_key` counts only type 4. The workspace has `x25519-dalek` and no ML-KEM crate. Plan 197's SSU2 `pq` parser is unrelated and is not evidence for this handshake.

## 4. Invariants

1. **Identity encryption type stays 4.** Types 5–7 are LeaseSet session types. `allowed_in_identity` does not grow.
2. **Type 4 still completes.** A LeaseSet with only type 4, and a New Session shorter than the hybrid minimum, uses the existing machine. The 31 frozen type-4 vectors stay byte-identical.
3. **One hybrid on a destination.** Type 6 plus type 4. Not 5 and 6 together, not ElGamal plus hybrid. The spec does not require those combinations.
4. **The KEM secret is mixed, then the payload key.** Protocol name `Noise_IKhfselg2_25519+MLKEM768_ChaChaPoly_SHA256`. New Session sections are encap key, static X25519, payload. New Session Reply sections are ciphertext, empty static section, payload.
5. **No advertisement.** `specs/support.toml` gains an experimental, `advertised = false` row only in the closure, after the pinned sessions pass. Registration does not edit it.
6. **Secrets.** Decap keys and KEM shared secrets are zeroized and have no `Debug`. `i2pr-crypto` wraps the KEM crate. Client and proto crates do not call it.

## 5. Scope

### 5.1 In scope

- Workspace dependency on RustCrypto `ml-kem` (FIPS 203 ML-KEM-768), narrow features, `cargo deny` clean, `unsafe` review recorded in the closure. Not a Kyber crate, not OpenSSL, not a copy of Emissary.
- `i2pr-crypto` wrapper: keygen, encaps, decaps for ML-KEM-768. Sizes: encap key 1184, ciphertext 1088, shared secret 32.
- Hybrid New Session and New Session Reply in `ecies.rs`, including the length check the spec uses to tell the messages apart (hybrid message 1 is `1296+payload`, payload at least a 7-byte DateTime).
- LeaseSet publish order type 6 then type 4, same 32-byte X25519 static key allowed for both. Selection prefers type 6 when present and falls back to type 4. A type-6-only LeaseSet is usable.
- Hybrid New Session carries DateTime and the local LeaseSet. The streaming clove waits for the first Existing Session message. Classical 0-RTT is unchanged.
- Controlled sessions with pinned i2pd 2.61.0 and Java I2P 2.13.0: one type-6-only peer, one `6,4` peer, one type-4 peer. Loopback or the existing controlled lane. Missing environment on an explicit run fails. Ordinary `cargo test` does not require the routers.

### 5.2 Out of scope

- ML-KEM-512 and ML-KEM-1024 ratchet (types 5 and 7). NTCP2 and SSU2 hybrid (Plans 594 and 595).
- ML-DSA signatures. Noise N tunnel builds and NetDB.
- Public I2P, a second router we start on the public network, and Plans 574, 587, and 592.
- Editing `router.version` or publishing a new support capability as advertised.

### 5.3 Explicitly refused

- Vendoring Emissary, i2pd, or Java sources.
- Putting type 6 in the destination key certificate.
- Replacing the type-4 vectors or relaxing their tags to make a hybrid test pass.
- A Kyber round-3 implementation presented as FIPS 203.

## 6. Required production changes

`Cargo.toml` / `Cargo.lock` gain the reviewed `ml-kem` crate. `i2pr-crypto` gains the wrapper and the hybrid transcript. `crates/i2pr-proto/src/common/lease2.rs` gains selection that prefers type 6. The client session classifier tries hybrid when the message is long enough, then type 4 if the tag fails, for a destination that published both. Local LeaseSet construction publishes 6 then 4.

## 7. Work packages

1. **WP1 — the wrapper.** ML-KEM-768 only, zeroize, no `Debug`, dependency review.
2. **WP2 — the transcript.** Three-section New Session and New Session Reply, hybrid protocol name, `MixKey` of the 32-byte KEM secret. Type-4 path untouched.
3. **WP3 — the LeaseSet.** Publish 6,4. Select 6, else 4. Type-6-only succeeds.
4. **WP4 — the classifier and the clove.** Length distinguishes hybrid from type 4. Streaming payload is not inside the hybrid New Session.
5. **WP5 — the pinned sessions.** i2pd and Java, three LeaseSet shapes, fail-closed when the explicit run has no router.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** A bad hybrid tag on a long message falls back to type 4 only when the destination published type 4. A type-6-only destination fails closed. A KEM decaps failure is a session failure, not a retry with a different algorithm in the same message.

**Cancellation.** Dropping the session zeroizes the decap key. No half-open hybrid session is reused.

**Restart.** The static X25519 is the destination's existing key. No new identity file format.

**Contention.** One New Session, one algorithm attempt at a time. The fallback is a second decrypt of the same bytes, not a second send.

## 9. Compatibility and migration

Peers that ignore unknown LeaseSet keys keep using type 4. Peers that prefer type 6 use the hybrid. Existing destinations gain a type-6 key on the next LeaseSet publish without a new destination. `MAX_NEW_SESSION_CIPHERTEXT` (65507) still bounds the message. The hybrid message fragments across 1024-byte tunnel messages; that is why the streaming clove is deferred, not because the codec cannot carry it.

## 10. Required tests

- Type-4 frozen vectors unchanged.
- Hybrid New Session and New Session Reply round-trip against the local implementation, encap key and ciphertext lengths 1184 and 1088.
- A message under the hybrid minimum does not enter the KEM path.
- A type-6-only LeaseSet selects type 6. A `6,4` LeaseSet prefers 6. A type-4 LeaseSet still selects 4. Two type-4 keys still fail as `DuplicateX25519`.
- Identity certificates still reject types 5–7.
- Explicit pinned i2pd and Java runs: type-6-only completes, `6,4` completes as hybrid, type-4 completes as classical. A missing binary fails that run.

## 11. Verification commands

```text
cargo test --locked -p i2pr-crypto --lib ecies -- --test-threads=1
cargo test --locked -p i2pr-proto --lib lease2 -- --test-threads=1
cargo test --locked -p i2pr-client --lib session -- --test-threads=1
cargo deny check advisories bans sources
```

The pinned-router commands are the existing controlled destination lane, invoked with the plan's env and `--ignored --exact` where the test is ignored. Name the exact test in the closure. Do not add `|| true`.

## 12. Documentation

Closure records the dependency review (`ml-kem` version, license, transitive `unsafe`). `specs/support.toml` experimental row only in that closure, `advertised = false`. No README capability claim.

## 13. Acceptance criteria

WP1–WP4 tests pass, and both pinned routers complete the three LeaseSet shapes. Support inventory stays unadvertised.

## 14. Stop conditions

- The type-4 vectors change.
- A public router is dialed to close the plan.
- The pin moves to pick up a newer Java or i2pd.
- ML-KEM-512 or 1024 is added "while here."
- Emissary sources are copied in.

## 15. Closure evidence required

Requirement-to-test matrix, the `cargo deny` result, the dependency review, and sanitized session results for the six pinned cases (two routers, three shapes): algorithm chosen, success or typed failure. No raw logs, no RouterInfo secrets.

## 16. Handoff notes

Plans 594 and 595 consume this wrapper and stay blocked until this plan passes. They do not each add a KEM crate. Java 2.14.1's NTCP2 fixes are not this plan.
