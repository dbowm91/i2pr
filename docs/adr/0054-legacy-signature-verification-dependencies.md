# ADR 0054: Legacy LeaseSet2 signature verification dependencies

- Status: Accepted
- Date: 2026-12-21

## Context

Plan 620's bounded public-trial window recovered the real indexer LeaseSet2s and
showed that both shipped destinations are refused only at signature verification:
four DSA-SHA1 records (`signing_type=0`) and one ECDSA-P256 record
(`signing_type=1`), all `stage="unsupported-signing-algorithm"` with two
encryption keys whose type mask is 80 (X25519 and ML-KEM-768).
`i2pr-crypto::verify_signature` accepts only Ed25519 (signature type 7), so
every legacy-signed LeaseSet2, RouterInfo, or MetaLeaseSet fails before the
X25519 encryption-key policy can be evaluated.

The I2P common-structures specification defines DSA-SHA1 (type 0) with a 128-byte
public key and a 40-byte signature, and ECDSA-SHA256-P256 (type 1) with a 64-byte
public key and a 64-byte signature; all key types are big-endian except EdDSA and
RedDSA. DSA-SHA1 uses fixed 1024-bit `p`, 160-bit `q` and 1024-bit `g`.
Pinned i2pd 2.61.0 (`libi2pd/Crypto.cpp`, `libi2pd/Signature.cpp`) and pinned
Java I2P 2.13.0 (`net.i2p.crypto.CryptoConstants`, `DSAEngine`) agree on those
fixed parameters: `y` is the 128-byte public key, and a signature is the two
20-byte big-endian values `r || s`. ECDSA-SHA256-P256 uses the standard
NIST P-256 curve, SHA-256, and a 64-byte `r || s` signature.

Verification-only support needs reviewed DSA, P-256 and SHA-1 providers. ADR 0005
requires a dependency review for each new cryptographic library, and its review
triggers explicitly name "a requirement to support legacy or hybrid algorithms".
ADR 0004 permits legacy algorithms only as verification/decode-only scope, never as
generation fallbacks. No legacy verification capability may be advertised.

## Decision

`i2pr-crypto` adds these direct dependencies with default features disabled and
workspace-centralized versions:

| Crate | Pinned Cargo range | Role | Enabled features |
| --- | --- | --- | --- |
| `dsa` | 0.7 | DSA verification key construction and prehash verification with the fixed I2P 1024/160 parameters | none (no `pkcs8`, no `hazmat`, no `getrandom`) |
| `p256` | 0.14 | NIST P-256 ECDSA verification key construction and prehash verification | `ecdsa` only (pulls `arithmetic`, `ecdsa-core`, `sha256`) |
| `sha1` | 0.11 | SHA-1 message digest for DSA-SHA1 | none (`alloc` and `oid` stay off) |

Only verification surfaces are used: `dsa::Components::from_components` plus
`dsa::VerifyingKey::from_components` and `PrehashVerifier::verify_prehash` for
DSA, and `p256::ecdsa::VerifyingKey::from_sec1_bytes` plus
`PrehashVerifier::verify_prehash` for P-256. The SHA-256 prehash for P-256 is
computed with the workspace's existing `sha2` 0.10; the SHA-1 prehash is computed
with `sha1` 0.11. No signing, key generation, PKCS#8, PEM, DER, or randomness
feature is enabled.

The lock family resolves to `dsa` 0.7.0, `p256` 0.14.0, `sha1` 0.11.0,
`ecdsa` 0.17.1, `elliptic-curve` 0.14.3, `primeorder` 0.14.0,
`primefield` 0.14.0, `rfc6979` 0.6.0, `crypto-primes` 0.7.2,
`crypto-bigint` 0.7.x, `sec1` 0.8.1, `ff` 0.14.0, `group` 0.14.0,
`hmac` 0.13.0, `sha2` 0.11.x, `signature` 3.0.0, `der` 0.8.3,
`digest` 0.11.3, `hybrid-array` 0.4.x, `ctutils` 0.4.x, `cmov` 0.5.x,
`cpubits` 0.1.x and `crypto-common` 0.2.2. Every crate is pure Rust
(`#![forbid(unsafe_code)]` in `i2pr-crypto` continues to hold), is
`Apache-2.0 OR MIT` or `MIT OR Apache-2.0`, declares MSRV 1.85-1.87 (below the
workspace's 1.89), is on crates.io only, and has no entry in the RustSec advisory
database. `cargo deny check advisories bans sources` stays green; the two
`sha2` versions, two `rand_core` versions and two `hmac` versions are
warn-level `multiple-versions` duplicates and are not denied.

Policy limits recorded with the selection:

- Verification is limited to the fixed I2P DSA 1024/160 group and to NIST P-256.
  No other DSA group is accepted; no local field, scalar, curve, or digest
  primitive is written.
- Supported verification types are 0 (DSA-SHA1), 1 (ECDSA-SHA256-P256) and the
  existing 7 (EdDSA-SHA512-Ed25519). Types 2-6 (P-384, P-521, RSA-2048/3072/4096)
  remain `UnsupportedAlgorithm`; RedDSA type 11 keeps its separate `red25519`
  composition and is not routed through this table.
- Key and signature lengths follow the protocol key type. A declared signature type
  that differs from the public key's declared type is an invalid signature, not an
  unsupported algorithm.
- No generation, signing, or identity/RouterInfo/RouterIdentity algorithm is added;
  ADR 0004's generated-identity policy is unchanged.
- No wire format, configuration key, RouterInfo publication,
  `specs/support.toml` advertised entry, `router.version`, or `caps` change.
  The new algorithms are verification/decode-only and are not advertised.

## Consequences

`verify_signature` can verify legacy-signed LeaseSet2, RouterInfo and MetaLeaseSet
records, so `ValidatedLeaseSet2::from_lease_set2` proceeds to its existing
blinded-flag, offline-expiry, X25519 policy and freshness stages for those records.
A record with no usable X25519 encryption key still fails at the X25519 policy
stage; a stale record still fails freshness.

The workspace dependency graph gains two curve/arithmetic families and their
transitive crates. `docs/architecture/dependency-graph.md` and
`docs/architecture/i2pr-crypto.md` record them.

No support is advertised. Any live claim for legacy signing stays owned by the
bounded public-trial plan that observes it.

## Review triggers

Review on a major-version update of `dsa`, `p256`, `sha1` or their
`ecdsa`/`elliptic-curve`/`crypto-bigint`/`rfc6979` transitives; enabling
any additional feature (especially `hazmat`, `pkcs8`, `getrandom`, or
signing); adding P-384, P-521 or RSA verification; a RustSec advisory or a
`cargo deny` failure; an MSRV change; or any request to generate or sign with a
legacy algorithm, which additionally requires revisiting ADR 0004.
