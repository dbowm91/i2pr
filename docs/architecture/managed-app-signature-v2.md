# Managed-app signature migration (candidate)

This is a format and policy foundation, not a cryptographic verifier or a
package-store migration. No V2 package can be installed or launched by the
current V1 owner. It changes neither I2P wire signatures nor sandbox grants.

## Existing authority

The V1 package builder and verifier use fixed `publisher.ed25519` and
`signature.ed25519` entries (32/64 bytes), with the
`I2PR-APP-PACKAGE-V1\\0` transcript over length-framed raw manifest and
inventory plus the public key. The publisher ID is SHA-256 of the raw key.
A signature proves possession of that key, not trust. Archive admission
(`i2pr-app-package`) verifies exact bytes and materializes an immutable
staged package; installed-package verification repeats the signature and
payload checks against its receipt. Package-store paths and receipts bind
the publisher ID, app ID, version and artifact digest. The installed reader
does not yet have a V2 metadata classifier.

`i2pr-app-state` schema 1 stores sorted SHA-256 trusted-publisher IDs,
selected package identities, grants and generations. The same ID names
private app-data directories. `i2pr-appctl` modifies that local policy,
`i2pr-appd::PersistentLaunchCatalog` re-resolves the selected package at
launch, and the manager creates the principal and capabilities. A publisher
fingerprint upgrade is therefore a durable namespace and trust migration,
not a dependency bump. V1 state must not be silently converted, discarded,
or reinterpreted using a different algorithm.

## V2 candidate signature contract

Use pure ML-DSA from [FIPS 204](https://csrc.nist.gov/pubs/fips/204/final),
with the exact context bytes `I2PR-APP-PACKAGE-V2`. The operator-selected
profile is mandatory; ML-DSA-87 is the preferred high-assurance/control
profile, and ML-DSA-65 is an explicit ordinary profile consistent with
[NIST's recommended default parameter set](https://csrc.nist.gov/projects/crypto-transitions/timelines).
Neither is selected by inspecting untrusted package bytes. There is no
algorithm negotiation, ML-DSA-44, Ed25519 alternative, or fallback here.
The candidate uses FIPS 204 final sizes, not draft Dilithium sizes:

| Candidate profile ID | Algorithm | Public key bytes | Signature bytes |
| --- | --- | ---: | ---: |
| 1 | ML-DSA-65 | 1952 | 3309 |
| 2 | ML-DSA-87 | 2592 | 4627 |

The proposed metadata entry `signature-envelope.v2` contains, in order:

- 12-byte magic `I2PRAPP-SIG\\0`;
- big-endian u16 format version 2 and u16 local profile ID;
- big-endian u32 public-key length and u32 signature length;
- exact raw public key and exact raw signature, no trailing bytes.

The maximum envelope is 7243 bytes. An unverified decoder requires a trusted
expected profile and publisher fingerprint, rejects alternative versions,
algorithm IDs, lengths and trailing data, and borrows the exact bytes. It
does not validate ML-DSA key encoding or signatures; it cannot produce
`VerifiedPackage`, an installed receipt, or a launch decision. The emitted
envelope is likewise only framing.

V2 publisher fingerprints are SHA-384 of
`I2PR-APP-PUBLISHER-V2\\0`, format version (u16 BE), profile (u16 BE),
public-key length (u32 BE), and full public key. They are separately typed
48-byte values, not the existing 64-hex-character publisher ID. The signed
message is `I2PR-APP-PACKAGE-V2\\0`, the exact envelope header, public key,
48-byte fingerprint, u32 BE manifest length and raw manifest, then u32 BE
inventory length and raw inventory. The signature itself is excluded.
The candidate bounds both metadata inputs by the existing package limits
and rejects empty input. It does not define or validate a V2 manifest
semantic schema; a later package verifier must do so under the signed
version and confirm that its publisher field is the same typed identity.
The reviewed shared signature provider must verify pure ML-DSA over these
exact message and context bytes; do not swap in prehash mode or a local
implementation, or claim FIPS validation merely from an algorithm label.

## Shared-provider compatibility gate

The unpublished [eggnet-sign foundation at 2e126d26](https://github.com/eggstack/eggserve/tree/2e126d265e925126f35dbd4187ea263acf4814ee/crates/eggnet-sign)
is not a byte-compatible V2 verifier. Its explicit algorithm policy and final
raw key/signature lengths match these profiles, but its `Context::frame`
prepends the `eggnet-sign\0` frame schema, algorithm, application version,
domain and message length, and signs that message using pure ML-DSA with an
**empty FIPS 204 provider context**. The current candidate instead requires
the exact transcript above and the **nonempty FIPS 204 context**
`I2PR-APP-PACKAGE-V2`. Passing the candidate transcript as an eggnet-sign
application message changes both inputs. Matching key and signature sizes
does not make the two constructions interchangeable.

The size contracts also differ. eggnet-sign caps its application message at
1 MiB; the current V2 transcript may be 1,116,804 bytes for ML-DSA-87
(65,536-byte manifest plus 1,048,576-byte inventory and framing/key/pin).
Do not silently shrink either candidate bound or truncate the message.
The legacy eggnet-sign Ed25519 migration policy verifies only its own framed
records, not existing raw V1 package transcripts.

The preferred V2 adapter is an explicitly supported, bounded pure ML-DSA
nonempty-context operation in the shared provider, without extra framing,
using the exact validated algorithm, expected pin, transcript bytes and
context. Its message bound must accommodate the existing maximum transcript.
The pinned aws-lc-rs 1.19.0 public
[`PqdsaKeyPair::sign`](https://docs.rs/crate/aws-lc-rs/1.19.0/source/src/pqdsa/key_pair.rs)
and [verification interface](https://docs.rs/crate/aws-lc-rs/1.19.0/source/src/pqdsa/signature.rs)
do not expose a context parameter; the implementation passes
`No_EVP_PKEY_CTX_consumer`. Its digest verification explicitly rejects the
ML-DSA case. Await a reviewed upstream-supported operation and qualification;
neither locally emulating FIPS 204 context/prehash nor using a raw digest
as a substitute is a migration path.

Before any admitted or published format is frozen, separately review the
common-contract alternative. Since this V2 candidate is unaccepted and has
no external consumers, explicitly revising its candidate contract and golden
fixtures is possible, rather than preserving an incompatible provisional
choice solely for its own sake. The reviewed replacement must be the only
accepted transcript construction for its version, and must never implicitly
accept provisional V2 signatures. If either format is published or admitted
before replacement, use a distinct admitted version, publisher namespace
and policy. Two constructions must not share a version and pin policy.

One candidate would use the exact existing shared application frame, with an
assigned package-specific context/domain/version, over the full canonical
record after a reviewed provider-bound increase. Another could use an
explicitly typed, domain-bound SHA-512 digest of the entire length-framed
canonical package record as the shared-frame application message, provided
the digest algorithm and canonical encoding are committed by the version
and domain. This fits the existing message bound. Such a construction is
pure ML-DSA signing an application digest in an explicit frame, not the
FIPS 204 HashML-DSA algorithm or the V2 contextual operation specified
above. Neither alternative is selected or implemented in this lane. Compare
exact independent vectors for the two provider contracts, digest/canonical
record tampering, bounds and cross-construction rejection before choosing
the common contract. Preserve the existing raw V1 verifier.

The next isolated provider rehearsal must use a released, pinned shared
provider with independent nonempty-context ML-DSA-65 and -87 vectors and
positive and negative controls for empty/wrong context, wrong algorithm,
wrong pin, changed header/key/manifest/inventory/signature, and exact
maximum-size metadata. It must also prove rejection of the alternate
eggnet-sign application-framed message, and no fallback to V1/Ed25519.
The rehearsal remains separate from production package admission and trust.
No current shared-provider capability, signature validity or installation
claim follows from this format qualification.

## Migration and rollback gates

Before enabling V2 admission, coordinate the shared signature provider and
carry the same profile/version/publisher pin through the package builder,
archive parser, installed-package verification, receipts, local trust
state, appctl, appd launch catalog and principal. Verify exact signed
manifest/inventory, payload bytes, and the required profile identically on
install and re-open; reject mixed V1/V2 entries or malformed/unsupported V2,
never retry under V1. Keep the signed artifact digest and grants independent
of the signature proof; the existing Secured sandbox and capability policy
must not be bypassed.

Design explicit versioned durable trust policy before enabling any new
algorithm. Legacy V1 packages may be identified and verified in an explicit
legacy profile for migration or operator recovery; that is not authority
to launch newly accepted legacy artifacts after a PQ-required policy. A
new publisher key, even from the same person, must not inherit trust,
grants, data-directory ownership or autostart by name or by presenting a
legacy signature. Require explicit local authorization for the new typed
pin and application identity, transactional migration receipts, and restart
tests for partial failure. Retain original legacy state read-only until
operator-authorized migration and recovery are qualified. The policy must
persist a profile floor and anti-rollback rule across restart and reject a
lower-profile, stale or mixed artifact after promotion; exact version and
artifact-selection checks alone are not a cross-key rollback fence. Do not
automatically transfer private app data or permissions. Older binaries
must fail closed on the future new schema; no automatic downgrade path.

This lane does not generate/rotate keys, create or accept a V2 package,
change the legacy V1 path, or implement a durable migration/rollback
mechanism. Those are subsequent independently qualified steps.
