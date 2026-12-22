//! Protocol-specific cryptographic wrappers for i2pr identity and
//! ECIES tunnel-build operations.
//!
//! The generated identity uses I2P signature type 7 (Ed25519) and
//! encryption type 4 (X25519). Secret operations are deliberately
//! kept here rather than in `i2pr-proto`, whose key types remain
//! public structural representations. Randomness is supplied by the
//! caller and must implement [`rand_core::TryCryptoRng`].
//!
//! The crate also exposes the protocol-neutral HKDF-SHA256 helper
//! that the Milestone 5 ECIES-X25519 tunnel build cryptography uses
//! to derive per-hop keys, and the `red25519` module holding the
//! independent I2P Red25519 (signature type 11) composition used by
//! encrypted LeaseSet2 blinding. Red25519 is experimental and is not
//! advertised as a supported signing type by this router.

#![forbid(unsafe_code)]

use std::convert::TryInto;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use ed25519_dalek::Signer;
use i2pr_proto::{
    Certificate, CodecError, CryptoKeyType, Date, Hash, KeyAndCert, KeyCertificate, LeaseSet2,
    Mapping, MetaLeaseSet, PublicKey, ReplySecret, RouterAddress, RouterIdentity, RouterInfo,
    SignatureValue, SigningKeyType, SigningPublicKey,
};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use thiserror::Error;
use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret};
pub use zeroize::Zeroize;

/// Operating-system-backed randomness for explicit production injection.
pub use rand_core::OsRng;

/// The random-source seam that protocol key generation takes.
///
/// Re-exported so a downstream crypto-owning crate can inject a caller-supplied
/// CSPRNG without taking a direct `rand_core` dependency, which keeps the
/// dependency allowlist of the crates below this one unchanged.
pub use rand_core::TryCryptoRng;

/// The erase-on-drop buffer type, re-exported for the same reason as
/// [`TryCryptoRng`] above.
pub use zeroize::Zeroizing;

pub mod chacha;
pub mod ecies;
pub mod hkdf;
mod legacy_signature;
mod mlkem;
pub mod red25519;
pub mod red25519_deployed;

pub use chacha::{
    CHACHA20_BLOCK_LENGTH, CHACHA20_KEY_LENGTH, CHACHA20_NONCE_LENGTH, ChachaError,
    LAYER_INITIAL_BLOCK_COUNTER, LayerCipherKey, chacha20_xor_layer, chacha20_xor_layer_owned,
};
pub use ecies::{
    BOUND_NEW_SESSION_MIN_LENGTH, BoundNewSessionMessage, BoundNewSessionSender,
    ECIES_HYBRID_MLKEM768_PROTOCOL_NAME, ECIES_NOISE_PROTOCOL_NAME, EXISTING_SESSION_MIN_LENGTH,
    EciesEphemeralKeypair, EciesEphemeralRepresentative, EciesEphemeralSecret, EciesError,
    EciesTagSet, EciesTagSetEntry, ExistingSessionMessage, HYBRID_NEW_SESSION_CLASSIFY_MIN,
    HYBRID_NEW_SESSION_MIN_LENGTH, HYBRID_NEW_SESSION_REPLY_MIN_LENGTH,
    HybridBoundNewSessionMessage, HybridBoundNewSessionSender, HybridNewSessionReplyMessage,
    HybridNewSessionResponder, MAX_NEW_SESSION_CIPHERTEXT, NEW_SESSION_REPLY_MIN_LENGTH,
    NewSessionReplyMessage, NewSessionResponder, OpenedBoundNewSession,
    OpenedHybridBoundNewSession, OpenedHybridNewSessionReply, OpenedNewSessionReply,
    REPRESENTATIVE_LENGTH, SESSION_TAG_LENGTH, STATIC_PUBLIC_LENGTH, SealedHybridNewSessionReply,
    SealedNewSessionReply, decode_representative, hybrid_new_session_candidate,
    open_bound_new_session, open_bound_new_session_hybrid, open_existing_session,
    open_new_session_reply, open_new_session_reply_hybrid, seal_bound_new_session,
    seal_bound_new_session_hybrid, seal_existing_session, seal_new_session_reply,
    seal_new_session_reply_hybrid,
};
pub use hkdf::{HkdfError, MAX_HKDF_OUTPUT_LEN, hkdf_sha256_32, hkdf_sha256_extract_and_expand};
pub use mlkem::{
    MLKEM512_CIPHERTEXT_LEN, MLKEM512_ENCAP_KEY_LEN, MLKEM768_CIPHERTEXT_LEN,
    MLKEM768_ENCAP_KEY_LEN, MLKEM768_SHARED_SECRET_LEN, MlKem512DecapsulationKey, MlKem512Keypair,
    MlKem768DecapsulationKey, MlKem768Encapsulation, MlKem768Keypair, MlKemError,
    decapsulate_mlkem512, decapsulate_mlkem768, encapsulate_mlkem512, encapsulate_mlkem768,
    generate_mlkem512, generate_mlkem768,
};
pub use red25519::{
    ALPHA_HKDF_INFO, ALPHA_SALT_PERSONALIZATION, BLINDED_SIGNING_KEY_TYPE, BLINDING_DAY_LENGTH,
    BlindedPrivateScalar, BlindingDay, BlindingScalar, ED25519_SIGNING_KEY_TYPE, HASH_LENGTH,
    HSTAR_PREFIX, LookupSecret, MAX_LOOKUP_SECRET_LENGTH, MAX_MESSAGE_LENGTH, PRIVATE_SEED_LENGTH,
    PUBLIC_KEY_LENGTH, Red25519Error, Red25519PrivateScalar, Red25519PublicKey, Red25519Signature,
    SCALAR_LENGTH, SIGNING_NONCE_LENGTH, blind_private_key, blind_public_key, blinded_storage_key,
    convert_ed25519_private, derive_blinded_public_key, derive_public_key, generate_alpha,
    generate_private, sign, sign_with_nonce, verify, verify_blinded,
};

/// The generated I2P signature algorithm: EdDSA over Ed25519 (type 7).
pub const ROUTER_SIGNING_KEY_TYPE: SigningKeyType = SigningKeyType::EdDsaSha512Ed25519;
/// The generated I2P router encryption algorithm: X25519 (type 4).
pub const ROUTER_CRYPTO_KEY_TYPE: CryptoKeyType = CryptoKeyType::X25519;
/// The raw private-key length for both selected algorithms.
pub const PRIVATE_KEY_LENGTH: usize = 32;
/// The fixed Ed25519 signature length.
pub const SIGNATURE_LENGTH: usize = 64;
/// The common-structure key-area padding for the selected key certificate.
pub const IDENTITY_PADDING_LENGTH: usize = 384 - PRIVATE_KEY_LENGTH - PRIVATE_KEY_LENGTH;

/// The raw X25519 key length used by NTCP2 transport keys.
pub const X25519_KEY_LENGTH: usize = 32;

/// Errors returned by the protocol-specific cryptographic wrappers.
#[derive(Debug, Error, Eq, PartialEq)]
pub enum CryptoError {
    /// The injected cryptographic random source failed.
    #[error("cryptographic randomness unavailable")]
    RandomnessUnavailable,
    /// A key or signature algorithm was outside this concrete wrapper's scope.
    #[error("unsupported cryptographic algorithm {algorithm} for {context}")]
    UnsupportedAlgorithm {
        /// Numeric protocol algorithm identifier.
        algorithm: u16,
        /// Static operation category.
        context: &'static str,
    },
    /// A public or private key had an invalid representation.
    #[error("invalid {context} key material")]
    InvalidKey {
        /// Static key category.
        context: &'static str,
    },
    /// X25519 produced the invalid all-zero shared secret.
    #[error("invalid all-zero X25519 shared secret")]
    AllZeroSharedSecret,
    /// A signature did not verify against the supplied message and key.
    #[error("signature verification failed")]
    InvalidSignature,
    /// NetDB one-shot reply encryption or authentication failed.
    #[error("NetDB ECIES reply operation failed")]
    NetDbReplyAeadFailed,
    /// A structural protocol type could not be constructed.
    #[error("protocol structure rejected: {0}")]
    Protocol(#[from] i2pr_proto::CodecError),
}

/// A private X25519 key owner for transport static or ephemeral use.
///
/// The wrapper is intentionally semantic-free at this lower boundary so the
/// storage crate can persist transport static material without depending on
/// the NTCP2 protocol crate. Callers in the NTCP2 crate wrap it in the
/// protocol-specific state owner appropriate to the handshake role.
#[derive(Zeroize)]
#[zeroize(drop)]
pub struct X25519PrivateKey([u8; X25519_KEY_LENGTH]);

impl X25519PrivateKey {
    /// Loads a raw X25519 private key without exposing it through formatting.
    pub const fn from_bytes(bytes: [u8; X25519_KEY_LENGTH]) -> Self {
        Self(bytes)
    }

    /// Generates a private key from an injected cryptographic random source.
    pub fn generate<R: TryCryptoRng + ?Sized>(rng: &mut R) -> Result<Self, CryptoError> {
        let mut bytes = Zeroizing::new([0_u8; X25519_KEY_LENGTH]);
        rng.try_fill_bytes(&mut *bytes)
            .map_err(|_| CryptoError::RandomnessUnavailable)?;
        Ok(Self::from_bytes(*bytes))
    }

    /// Borrows the raw private key for explicit persistence or protocol use.
    pub const fn secret_bytes(&self) -> &[u8; X25519_KEY_LENGTH] {
        &self.0
    }

    /// Returns the raw little-endian X25519 public key bytes.
    pub fn public_bytes(&self) -> [u8; X25519_KEY_LENGTH] {
        let secret = StaticSecret::from(self.0);
        X25519PublicKey::from(&secret).to_bytes()
    }

    /// Returns the public key in the common-structure representation.
    pub fn public_key(&self) -> Result<PublicKey, CryptoError> {
        PublicKey::new(ROUTER_CRYPTO_KEY_TYPE, self.public_bytes().to_vec())
            .map_err(CryptoError::Protocol)
    }

    /// Computes a checked X25519 shared secret with a peer public key.
    pub fn diffie_hellman(
        &self,
        peer: &[u8; X25519_KEY_LENGTH],
    ) -> Result<X25519SharedSecret, CryptoError> {
        let secret = StaticSecret::from(self.0);
        let peer = X25519PublicKey::from(*peer);
        let shared = secret.diffie_hellman(&peer);
        if shared.as_bytes().iter().all(|byte| *byte == 0) {
            return Err(CryptoError::AllZeroSharedSecret);
        }
        Ok(X25519SharedSecret::from_bytes(*shared.as_bytes()))
    }
}

/// A zeroizing X25519 shared-secret owner.
#[derive(Zeroize)]
#[zeroize(drop)]
pub struct X25519SharedSecret([u8; X25519_KEY_LENGTH]);

impl X25519SharedSecret {
    /// Constructs a shared-secret owner for deterministic protocol tests.
    pub const fn from_bytes(bytes: [u8; X25519_KEY_LENGTH]) -> Self {
        Self(bytes)
    }

    /// Borrows the shared secret for one protocol KDF operation.
    pub const fn as_bytes(&self) -> &[u8; X25519_KEY_LENGTH] {
        &self.0
    }
}

/// Semantic alias used by the persistence layer for an NTCP2 static key.
pub type TransportStaticKey = X25519PrivateKey;

/// A private Ed25519 signing seed.
///
/// This type intentionally has no `Debug`, `Display`, `Clone`, or serde
/// implementations. The only byte accessor is explicitly named for private
/// storage code and borrows the secret for the shortest practical lifetime.
#[derive(Zeroize)]
#[zeroize(drop)]
pub struct SigningPrivateKey([u8; PRIVATE_KEY_LENGTH]);

impl SigningPrivateKey {
    /// Loads a raw 32-byte Ed25519 seed.
    pub const fn from_bytes(bytes: [u8; PRIVATE_KEY_LENGTH]) -> Self {
        Self(bytes)
    }

    /// Borrows the raw seed for explicit private-format storage.
    pub const fn secret_bytes(&self) -> &[u8; PRIVATE_KEY_LENGTH] {
        &self.0
    }

    /// Derives the public Ed25519 key in the protocol representation.
    pub fn public_key(&self) -> Result<SigningPublicKey, CryptoError> {
        let key = ed25519_dalek::SigningKey::from_bytes(&self.0);
        SigningPublicKey::new(
            ROUTER_SIGNING_KEY_TYPE,
            key.verifying_key().to_bytes().to_vec(),
        )
        .map_err(CryptoError::Protocol)
    }

    /// Signs exactly the supplied message bytes using Ed25519.
    pub fn sign(&self, message: &[u8]) -> Result<SignatureValue, CryptoError> {
        let key = ed25519_dalek::SigningKey::from_bytes(&self.0);
        let signature = key.sign(message);
        SignatureValue::new(ROUTER_SIGNING_KEY_TYPE, signature.to_bytes().to_vec())
            .map_err(CryptoError::Protocol)
    }
}

/// A private X25519 static secret.
///
/// Like [`SigningPrivateKey`], this type does not reveal itself through
/// formatting, cloning, or serialization.
#[derive(Zeroize)]
#[zeroize(drop)]
pub struct EncryptionPrivateKey([u8; PRIVATE_KEY_LENGTH]);

impl EncryptionPrivateKey {
    /// Loads a raw 32-byte X25519 secret.
    pub const fn from_bytes(bytes: [u8; PRIVATE_KEY_LENGTH]) -> Self {
        Self(bytes)
    }

    /// Borrows the raw secret for explicit private-format storage.
    pub const fn secret_bytes(&self) -> &[u8; PRIVATE_KEY_LENGTH] {
        &self.0
    }

    /// Derives the little-endian X25519 public key in the protocol representation.
    pub fn public_key(&self) -> Result<PublicKey, CryptoError> {
        let secret = StaticSecret::from(self.0);
        let public = X25519PublicKey::from(&secret);
        PublicKey::new(ROUTER_CRYPTO_KEY_TYPE, public.to_bytes().to_vec())
            .map_err(CryptoError::Protocol)
    }
}

/// A complete generated router identity and its private key material.
///
/// The public [`RouterIdentity`] can be borrowed freely. Private material is
/// kept in separate non-cloneable, zeroizing wrappers and is never included in
/// a derived debug representation because this bundle intentionally has none.
pub struct RouterIdentityBundle {
    identity: RouterIdentity,
    signing_key: SigningPrivateKey,
    encryption_key: EncryptionPrivateKey,
}

impl RouterIdentityBundle {
    /// Generates a new identity from an injected cryptographic random source.
    pub fn generate<R: TryCryptoRng + ?Sized>(rng: &mut R) -> Result<Self, CryptoError> {
        let mut signing = Zeroizing::new([0_u8; PRIVATE_KEY_LENGTH]);
        let mut encryption = Zeroizing::new([0_u8; PRIVATE_KEY_LENGTH]);
        if rng.try_fill_bytes(&mut *signing).is_err()
            || rng.try_fill_bytes(&mut *encryption).is_err()
        {
            return Err(CryptoError::RandomnessUnavailable);
        }
        Self::from_zeroizing_bytes(signing, encryption, rng)
    }

    /// Reconstructs an identity from explicit private key bytes.
    pub fn from_private_bytes<R: TryCryptoRng + ?Sized>(
        signing: [u8; PRIVATE_KEY_LENGTH],
        encryption: [u8; PRIVATE_KEY_LENGTH],
        rng: &mut R,
    ) -> Result<Self, CryptoError> {
        Self::from_zeroizing_bytes(Zeroizing::new(signing), Zeroizing::new(encryption), rng)
    }

    /// Reconstructs an identity from explicit private key bytes and an exact
    /// padding buffer. Used by the storage layer to round-trip the persisted
    /// identity bytes (including the random padding) so peer signature
    /// verification remains stable across process restarts.
    pub fn from_private_bytes_with_padding(
        signing: [u8; PRIVATE_KEY_LENGTH],
        encryption: [u8; PRIVATE_KEY_LENGTH],
        padding: Zeroizing<Vec<u8>>,
    ) -> Result<Self, CryptoError> {
        let signing_key = SigningPrivateKey::from_bytes(signing);
        let encryption_key = EncryptionPrivateKey::from_bytes(encryption);
        let identity = build_router_identity_with_padding(&signing_key, &encryption_key, padding)?;
        Ok(Self {
            identity,
            signing_key,
            encryption_key,
        })
    }

    /// Reconstructs an identity while consuming zeroizing temporary owners.
    /// The compatibility-preserving private wrapper constructors copy the
    /// fixed-size arrays, after which the temporary owners are dropped and
    /// wiped.
    pub fn from_zeroizing_bytes<R: TryCryptoRng + ?Sized>(
        signing: Zeroizing<[u8; PRIVATE_KEY_LENGTH]>,
        encryption: Zeroizing<[u8; PRIVATE_KEY_LENGTH]>,
        rng: &mut R,
    ) -> Result<Self, CryptoError> {
        let signing_key = SigningPrivateKey::from_bytes(*signing);
        let encryption_key = EncryptionPrivateKey::from_bytes(*encryption);
        let identity = build_router_identity(&signing_key, &encryption_key, rng)?;
        Ok(Self {
            identity,
            signing_key,
            encryption_key,
        })
    }

    /// Returns the public RouterIdentity.
    pub const fn identity(&self) -> &RouterIdentity {
        &self.identity
    }

    /// Derives a domain-separated key from the router's persisted signing
    /// seed, entirely inside a closure.
    ///
    /// **Closure-based on purpose, not a getter.** The signing seed is the
    /// root of every router identity credential. A `signing_seed()` accessor
    /// would return an owned `&[u8; 32]` that any caller could copy into a
    /// struct, a log, a test assertion, or a snapshot that outlives the
    /// derivation it was taken for. This form bounds the exposure to a single
    /// expression: `bundle.with_signing_seed(|seed| derive(seed))`.
    ///
    /// `R` is unconstrained on purpose — the closure's return value is
    /// whatever the caller's derivation produces, so nothing about the seed
    /// escapes in the type either.
    pub fn with_signing_seed<R>(&self, use_seed: impl FnOnce(&[u8; PRIVATE_KEY_LENGTH]) -> R) -> R {
        use_seed(self.signing_key.secret_bytes())
    }

    /// Returns the private signing wrapper for signing or private storage.
    pub const fn signing_key(&self) -> &SigningPrivateKey {
        &self.signing_key
    }

    /// Returns the private encryption wrapper for private storage.
    pub const fn encryption_key(&self) -> &EncryptionPrivateKey {
        &self.encryption_key
    }

    /// Signs a canonical RouterInfo signed region and returns its full record.
    ///
    /// A zero signature is used only as a temporary structural placeholder so
    /// `i2pr-proto` can construct the exact unsigned region. The final record
    /// is rebuilt from the same semantic fields after signing that retained
    /// byte slice.
    pub fn sign_router_info(
        &self,
        published: Date,
        addresses: Vec<RouterAddress>,
        peers: Vec<Hash>,
        options: Mapping,
    ) -> Result<RouterInfo, CryptoError> {
        let placeholder =
            SignatureValue::new(ROUTER_SIGNING_KEY_TYPE, vec![0_u8; SIGNATURE_LENGTH])?;
        let unsigned = RouterInfo::new(
            self.identity.clone(),
            published,
            addresses.clone(),
            peers.clone(),
            options.clone(),
            placeholder,
        )?;
        let signature = self.signing_key.sign(unsigned.signed_bytes())?;
        RouterInfo::new(
            self.identity.clone(),
            published,
            addresses,
            peers,
            options,
            signature,
        )
        .map_err(CryptoError::Protocol)
    }
}

fn build_router_identity<R: TryCryptoRng + ?Sized>(
    signing_key: &SigningPrivateKey,
    encryption_key: &EncryptionPrivateKey,
    rng: &mut R,
) -> Result<RouterIdentity, CryptoError> {
    let public_key = encryption_key.public_key()?;
    let signing_public_key = signing_key.public_key()?;
    let certificate = Certificate::Key(KeyCertificate::for_types(
        ROUTER_SIGNING_KEY_TYPE,
        ROUTER_CRYPTO_KEY_TYPE,
    )?);
    let mut padding = vec![0_u8; IDENTITY_PADDING_LENGTH];
    rng.try_fill_bytes(&mut padding)
        .map_err(|_| CryptoError::RandomnessUnavailable)?;
    let keys = KeyAndCert::new(public_key, signing_public_key, padding, certificate)?;
    RouterIdentity::new(keys).map_err(CryptoError::Protocol)
}

fn build_router_identity_with_padding(
    signing_key: &SigningPrivateKey,
    encryption_key: &EncryptionPrivateKey,
    padding: Zeroizing<Vec<u8>>,
) -> Result<RouterIdentity, CryptoError> {
    if padding.len() != IDENTITY_PADDING_LENGTH {
        return Err(CryptoError::Protocol(CodecError::Truncated {
            offset: 0,
            needed: IDENTITY_PADDING_LENGTH,
            remaining: padding.len(),
        }));
    }
    let public_key = encryption_key.public_key()?;
    let signing_public_key = signing_key.public_key()?;
    let certificate = Certificate::Key(KeyCertificate::for_types(
        ROUTER_SIGNING_KEY_TYPE,
        ROUTER_CRYPTO_KEY_TYPE,
    )?);
    let keys = KeyAndCert::new(
        public_key,
        signing_public_key,
        padding.to_vec(),
        certificate,
    )?;
    RouterIdentity::new(keys).map_err(CryptoError::Protocol)
}

/// Verifies a signature against an explicitly supplied message region.
///
/// Ed25519 is the generated algorithm. DSA-SHA1 and ECDSA-SHA256-P256 are
/// accepted for verification only when the signature's declared type matches
/// the public key's declared type; every other type is unsupported.
pub fn verify_signature(
    public_key: &SigningPublicKey,
    message: &[u8],
    signature: &SignatureValue,
) -> Result<(), CryptoError> {
    if public_key.key_type() != ROUTER_SIGNING_KEY_TYPE {
        return match public_key.key_type() {
            SigningKeyType::DsaSha1 | SigningKeyType::EcdsaSha256P256 => {
                if signature.key_type() != public_key.key_type() {
                    return Err(CryptoError::InvalidSignature);
                }
                legacy_signature::verify_legacy_signature(
                    public_key.key_type(),
                    public_key.as_bytes(),
                    message,
                    signature.as_bytes(),
                )
            }
            other => Err(CryptoError::UnsupportedAlgorithm {
                algorithm: other.code(),
                context: "signature verification",
            }),
        };
    }
    if signature.key_type() != ROUTER_SIGNING_KEY_TYPE {
        return Err(CryptoError::InvalidSignature);
    }
    verify_ed25519_signature(public_key, message, signature)
}

fn verify_ed25519_signature(
    public_key: &SigningPublicKey,
    message: &[u8],
    signature: &SignatureValue,
) -> Result<(), CryptoError> {
    let public_bytes: [u8; PRIVATE_KEY_LENGTH] =
        public_key
            .as_bytes()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey {
                context: "signing public",
            })?;
    let public = ed25519_dalek::VerifyingKey::from_bytes(&public_bytes).map_err(|_| {
        CryptoError::InvalidKey {
            context: "signing public",
        }
    })?;
    let signature_bytes: [u8; SIGNATURE_LENGTH] = signature
        .as_bytes()
        .try_into()
        .map_err(|_| CryptoError::InvalidSignature)?;
    let signature = ed25519_dalek::Signature::from_bytes(&signature_bytes);
    public
        .verify_strict(message, &signature)
        .map_err(|_| CryptoError::InvalidSignature)
}

/// Verifies the exact signed byte region retained by a RouterInfo.
pub fn verify_router_info(info: &RouterInfo) -> Result<(), CryptoError> {
    verify_signature(
        info.router_identity().signing_key(),
        info.signed_bytes(),
        info.signature(),
    )
}

/// Re-dates and re-signs an encoded RouterInfo with the router's own key.
///
/// The signed region is re-encoded with the fresh publication date
/// and signed again, so the record's **content** -- its addresses, its peers
/// and its options -- is preserved exactly: only the date and the signature
/// change. The result is decoded and verified before it is returned, so a
/// caller never publishes a record this function could not prove.
///
/// The router's **hash** does not change. A RouterInfo's key is derived from
/// the router identity, not from the signed bytes
/// (`crates/i2pr-netdb/src/router_info.rs:249`), so a re-dated record is the
/// same router to the network.
pub fn resign_router_info_with_published(
    bundle: &RouterIdentityBundle,
    encoded: &[u8],
    published: Date,
) -> Result<Vec<u8>, CryptoError> {
    let info = RouterInfo::decode(encoded, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)?;
    let signed = info.signed_bytes_with_published(published)?;
    let signature = bundle.signing_key().sign(&signed)?;
    let mut assembled = signed;
    assembled.extend_from_slice(signature.as_bytes());
    let verified = RouterInfo::decode(&assembled, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)?;
    verify_router_info(&verified)?;
    if verified.published() != published {
        return Err(CryptoError::InvalidSignature);
    }
    Ok(assembled)
}

/// Verifies the signature on a Standard LeaseSet2.
///
/// The signature preimage is the exact byte region retained by the
/// LeaseSet2 plus the single signature-domain byte
/// (`i2pr_proto::LEASE_SET2_SIGNATURE_DOMAIN_BYTE`). The destination
/// signing key embedded in the LS2 header is the verification key.
///
/// Re-encoding the LS2 with different options bytes will not produce a
/// valid signature because the retained signed bytes are taken from the
/// wire form, not from a re-decoded/re-encoded view.
pub fn verify_lease_set2(lease_set2: &LeaseSet2) -> Result<(), CryptoError> {
    let preimage = lease_set2.signature_preimage();
    if let Some(offline) = lease_set2.header().offline_signature() {
        verify_signature(
            lease_set2.destination().signing_key(),
            &offline.signed_bytes(),
            offline.signature(),
        )?;
        verify_signature(offline.transient_key(), &preimage, lease_set2.signature())
    } else {
        verify_signature(
            lease_set2.destination().signing_key(),
            &preimage,
            lease_set2.signature(),
        )
    }
}

/// Verifies a MetaLeaseSet signature over `0x07 || signed_bytes` and any offline delegation.
pub fn verify_meta_lease_set(value: &MetaLeaseSet) -> Result<(), CryptoError> {
    let preimage = value.signature_preimage();
    if let Some(offline) = value.header().offline_signature() {
        verify_signature(
            value.header().destination().signing_key(),
            &offline.signed_bytes(),
            offline.signature(),
        )?;
        verify_signature(offline.transient_key(), &preimage, value.signature())
    } else {
        verify_signature(
            value.header().destination().signing_key(),
            &preimage,
            value.signature(),
        )
    }
}

/// Computes a SHA-256 digest as the protocol's fixed-size hash type.
pub fn sha256(input: &[u8]) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update(input);
    Hash::from_bytes(hasher.finalize().into())
}

/// Computes the hash of a canonical RouterIdentity encoding.
pub fn router_identity_hash(identity: &RouterIdentity) -> Result<Hash, CryptoError> {
    identity.hash().map_err(CryptoError::Protocol)
}

/// Compares two public or integrity values without early exit on equal-length bytes.
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len() && bool::from(left.ct_eq(right))
}

/// Seals one bounded-by-caller NetDB reply using supplied-key ECIES.
///
/// This deliberately narrow primitive uses ChaCha20-Poly1305, all-zero nonce, and the single
/// supplied 8-byte session tag as associated data. The key and tag are borrowed from zeroizing,
/// redacted protocol secret owners and are never installed into an Existing Session.
pub fn seal_netdb_ecies_reply(
    reply_key: &ReplySecret<32>,
    reply_tag: &ReplySecret<8>,
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(reply_key.as_bytes()));
    cipher
        .encrypt(
            &Nonce::from([0; 12]),
            Payload {
                msg: plaintext,
                aad: reply_tag.as_bytes(),
            },
        )
        .map_err(|_| CryptoError::NetDbReplyAeadFailed)
}

/// Opens a NetDB supplied-key ECIES reply; exposed for bounded protocol verification/tests.
pub fn open_netdb_ecies_reply(
    reply_key: &ReplySecret<32>,
    reply_tag: &ReplySecret<8>,
    ciphertext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(reply_key.as_bytes()));
    cipher
        .decrypt(
            &Nonce::from([0; 12]),
            Payload {
                msg: ciphertext,
                aad: reply_tag.as_bytes(),
            },
        )
        .map_err(|_| CryptoError::NetDbReplyAeadFailed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    fn bundle(seed: u64) -> RouterIdentityBundle {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        RouterIdentityBundle::generate(&mut rng).expect("deterministic test identity")
    }

    #[test]
    fn deterministic_generation_is_reproducible_only_with_injected_rng() {
        let left = bundle(7);
        let right = bundle(7);
        assert_eq!(left.identity(), right.identity());
        assert_eq!(
            left.signing_key().secret_bytes(),
            right.signing_key().secret_bytes()
        );
        assert_eq!(
            left.encryption_key().secret_bytes(),
            right.encryption_key().secret_bytes()
        );
        assert_eq!(
            left.identity().public_key().key_type(),
            ROUTER_CRYPTO_KEY_TYPE
        );
        assert_eq!(
            left.identity().signing_key().key_type(),
            ROUTER_SIGNING_KEY_TYPE
        );
    }

    #[test]
    fn signature_vectors_reject_message_signature_and_key_mutations() {
        let signer = bundle(11);
        let other = bundle(12);
        let message = b"the exact signed region";
        let signature = signer.signing_key().sign(message).expect("sign");
        verify_signature(signer.identity().signing_key(), message, &signature).expect("verify");

        let mut changed_message = message.to_vec();
        changed_message[0] ^= 1;
        assert_eq!(
            verify_signature(
                signer.identity().signing_key(),
                &changed_message,
                &signature
            ),
            Err(CryptoError::InvalidSignature)
        );

        let mut changed_signature = signature.as_bytes().to_vec();
        changed_signature[0] ^= 1;
        let changed_signature =
            SignatureValue::new(ROUTER_SIGNING_KEY_TYPE, changed_signature).expect("signature");
        assert_eq!(
            verify_signature(signer.identity().signing_key(), message, &changed_signature),
            Err(CryptoError::InvalidSignature)
        );
        assert_eq!(
            verify_signature(other.identity().signing_key(), message, &signature),
            Err(CryptoError::InvalidSignature)
        );
    }

    const DSA_VECTOR_PUBLIC: [u8; 128] = [
        0x3e, 0x4f, 0xa5, 0xa4, 0x25, 0x74, 0xa9, 0x4a, 0x2c, 0x13, 0x0c, 0x5f, 0x37, 0x3a, 0x31,
        0xdc, 0xe4, 0x66, 0xf3, 0x76, 0x69, 0xe9, 0x9a, 0xba, 0x33, 0xfa, 0xf1, 0x47, 0x31, 0x82,
        0x9b, 0x78, 0x4b, 0x43, 0xc6, 0x2c, 0xdf, 0xb0, 0xef, 0x9e, 0x0e, 0x5e, 0x2d, 0xb8, 0xa2,
        0xea, 0xc0, 0x85, 0xb5, 0x10, 0x76, 0x72, 0x74, 0x54, 0xb5, 0xf6, 0xfb, 0x74, 0x76, 0xa5,
        0xe5, 0x7f, 0xba, 0x7a, 0xd3, 0x05, 0x3b, 0x36, 0x5e, 0xbf, 0xba, 0x62, 0xe2, 0x54, 0xf3,
        0xbb, 0x77, 0xc7, 0x44, 0x59, 0xcc, 0xc5, 0x90, 0x06, 0xfd, 0xff, 0xd3, 0x85, 0xc1, 0x1a,
        0x32, 0x85, 0xc1, 0xb1, 0x4d, 0xc9, 0xf7, 0x8e, 0x72, 0x08, 0xd5, 0x68, 0x92, 0xec, 0xff,
        0x44, 0x16, 0x5a, 0x15, 0x6a, 0xbc, 0x8a, 0xc2, 0x51, 0x5d, 0xf3, 0x7b, 0x9e, 0x7f, 0xe4,
        0xb8, 0xe1, 0x2a, 0xc7, 0x1b, 0x45, 0x68, 0x55,
    ];
    const DSA_VECTOR_SIGNATURE: [u8; 40] = [
        0x7b, 0x7f, 0x68, 0x24, 0x4f, 0xba, 0xc2, 0x2f, 0x5d, 0x0e, 0x05, 0x15, 0xde, 0x6f, 0x94,
        0x85, 0xbb, 0x71, 0xb9, 0xe9, 0x24, 0xc8, 0xc2, 0xbe, 0xe9, 0x6d, 0x97, 0x59, 0x38, 0x12,
        0xf2, 0xb2, 0xaf, 0x38, 0x8c, 0x35, 0x76, 0xc4, 0xdf, 0x68,
    ];
    const DSA_VECTOR_MESSAGE: &[u8] = b"i2pr legacy dsa-sha1 lease set2 verification vector";
    const P256_VECTOR_PUBLIC: [u8; 64] = [
        0x60, 0xfe, 0xd4, 0xba, 0x25, 0x5a, 0x9d, 0x31, 0xc9, 0x61, 0xeb, 0x74, 0xc6, 0x35, 0x6d,
        0x68, 0xc0, 0x49, 0xb8, 0x92, 0x3b, 0x61, 0xfa, 0x6c, 0xe6, 0x69, 0x62, 0x2e, 0x60, 0xf2,
        0x9f, 0xb6, 0x79, 0x03, 0xfe, 0x10, 0x08, 0xb8, 0xbc, 0x99, 0xa4, 0x1a, 0xe9, 0xe9, 0x56,
        0x28, 0xbc, 0x64, 0xf2, 0xf1, 0xb2, 0x0c, 0x2d, 0x7e, 0x9f, 0x51, 0x77, 0xa3, 0xc2, 0x94,
        0xd4, 0x46, 0x22, 0x99,
    ];
    const P256_VECTOR_SIGNATURE: [u8; 64] = [
        0xef, 0xd4, 0x8b, 0x2a, 0xac, 0xb6, 0xa8, 0xfd, 0x11, 0x40, 0xdd, 0x9c, 0xd4, 0x5e, 0x81,
        0xd6, 0x9d, 0x2c, 0x87, 0x7b, 0x56, 0xaa, 0xf9, 0x91, 0xc3, 0x4d, 0x0e, 0xa8, 0x4e, 0xaf,
        0x37, 0x16, 0xf7, 0xcb, 0x1c, 0x94, 0x2d, 0x65, 0x7c, 0x41, 0xd4, 0x36, 0xc7, 0xa1, 0xb6,
        0xe2, 0x9f, 0x65, 0xf3, 0xe9, 0x00, 0xdb, 0xb9, 0xaf, 0xf4, 0x06, 0x4d, 0xc4, 0xab, 0x2f,
        0x84, 0x3a, 0xcd, 0xa8,
    ];
    const P256_OTHER_PUBLIC: [u8; 64] = [
        0x6b, 0x17, 0xd1, 0xf2, 0xe1, 0x2c, 0x42, 0x47, 0xf8, 0xbc, 0xe6, 0xe5, 0x63, 0xa4, 0x40,
        0xf2, 0x77, 0x03, 0x7d, 0x81, 0x2d, 0xeb, 0x33, 0xa0, 0xf4, 0xa1, 0x39, 0x45, 0xd8, 0x98,
        0xc2, 0x96, 0x4f, 0xe3, 0x42, 0xe2, 0xfe, 0x1a, 0x7f, 0x9b, 0x8e, 0xe7, 0xeb, 0x4a, 0x7c,
        0x0f, 0x9e, 0x16, 0x2b, 0xce, 0x33, 0x57, 0x6b, 0x31, 0x5e, 0xce, 0xcb, 0xb6, 0x40, 0x68,
        0x37, 0xbf, 0x51, 0xf5,
    ];

    #[test]
    fn legacy_dsa_sha1_vector_verifies_and_rejects_mutations() {
        let public = SigningPublicKey::new(SigningKeyType::DsaSha1, DSA_VECTOR_PUBLIC.to_vec())
            .expect("dsa public");
        let signature = SignatureValue::new(SigningKeyType::DsaSha1, DSA_VECTOR_SIGNATURE.to_vec())
            .expect("dsa signature");
        verify_signature(&public, DSA_VECTOR_MESSAGE, &signature).expect("dsa vector verifies");

        let mut message = DSA_VECTOR_MESSAGE.to_vec();
        message[0] ^= 1;
        assert_eq!(
            verify_signature(&public, &message, &signature),
            Err(CryptoError::InvalidSignature)
        );

        let mut changed = DSA_VECTOR_SIGNATURE;
        changed[0] ^= 1;
        let changed =
            SignatureValue::new(SigningKeyType::DsaSha1, changed.to_vec()).expect("changed");
        assert_eq!(
            verify_signature(&public, DSA_VECTOR_MESSAGE, &changed),
            Err(CryptoError::InvalidSignature)
        );

        let zero = SignatureValue::new(SigningKeyType::DsaSha1, vec![0_u8; 40]).expect("zero");
        assert_eq!(
            verify_signature(&public, DSA_VECTOR_MESSAGE, &zero),
            Err(CryptoError::InvalidSignature)
        );

        let wrong_type = SignatureValue::new(
            SigningKeyType::EcdsaSha256P256,
            P256_VECTOR_SIGNATURE.to_vec(),
        )
        .expect("p256 signature");
        assert_eq!(
            verify_signature(&public, DSA_VECTOR_MESSAGE, &wrong_type),
            Err(CryptoError::InvalidSignature)
        );
    }

    #[test]
    fn legacy_ecdsa_p256_vector_verifies_and_rejects_mutations() {
        let public =
            SigningPublicKey::new(SigningKeyType::EcdsaSha256P256, P256_VECTOR_PUBLIC.to_vec())
                .expect("p256 public");
        let signature = SignatureValue::new(
            SigningKeyType::EcdsaSha256P256,
            P256_VECTOR_SIGNATURE.to_vec(),
        )
        .expect("p256 signature");
        verify_signature(&public, b"sample", &signature).expect("p256 vector verifies");

        let mut changed = P256_VECTOR_SIGNATURE;
        changed[63] ^= 1;
        let changed = SignatureValue::new(SigningKeyType::EcdsaSha256P256, changed.to_vec())
            .expect("changed");
        assert_eq!(
            verify_signature(&public, b"sample", &changed),
            Err(CryptoError::InvalidSignature)
        );
        assert_eq!(
            verify_signature(&public, b"sampld", &signature),
            Err(CryptoError::InvalidSignature)
        );

        let zero =
            SignatureValue::new(SigningKeyType::EcdsaSha256P256, vec![0_u8; 64]).expect("zero");
        assert_eq!(
            verify_signature(&public, b"sample", &zero),
            Err(CryptoError::InvalidSignature)
        );

        let other =
            SigningPublicKey::new(SigningKeyType::EcdsaSha256P256, P256_OTHER_PUBLIC.to_vec())
                .expect("other public");
        assert_eq!(
            verify_signature(&other, b"sample", &signature),
            Err(CryptoError::InvalidSignature)
        );

        let wrong_type =
            SignatureValue::new(SigningKeyType::DsaSha1, DSA_VECTOR_SIGNATURE.to_vec())
                .expect("dsa signature");
        assert_eq!(
            verify_signature(&public, b"sample", &wrong_type),
            Err(CryptoError::InvalidSignature)
        );
    }

    #[test]
    fn unsupported_signing_types_keep_their_numeric_code() {
        let p384 = SigningPublicKey::new(SigningKeyType::EcdsaSha384P384, vec![0x11; 96])
            .expect("p384 public");
        let signature =
            SignatureValue::new(SigningKeyType::EcdsaSha384P384, vec![0x22; 96]).expect("sig");
        assert_eq!(
            verify_signature(&p384, b"sample", &signature),
            Err(CryptoError::UnsupportedAlgorithm {
                algorithm: 2,
                context: "signature verification",
            })
        );

        let rsa = SigningPublicKey::new(SigningKeyType::RsaSha2562048, vec![0x11; 256])
            .expect("rsa public");
        let signature =
            SignatureValue::new(SigningKeyType::RsaSha2562048, vec![0x22; 256]).expect("sig");
        assert_eq!(
            verify_signature(&rsa, b"sample", &signature),
            Err(CryptoError::UnsupportedAlgorithm {
                algorithm: 4,
                context: "signature verification",
            })
        );
    }

    #[test]
    fn hash_and_constant_time_helpers_are_stable() {
        assert_eq!(sha256(b"abc"), Hash::digest(b"abc"));
        assert!(constant_time_eq(b"same", b"same"));
        assert!(!constant_time_eq(b"same", b"different"));
        assert!(!constant_time_eq(b"same", b"same\0"));
    }

    #[test]
    fn x25519_rejects_an_all_zero_shared_secret() {
        let key = X25519PrivateKey::from_bytes([7_u8; X25519_KEY_LENGTH]);
        assert!(matches!(
            key.diffie_hellman(&[0_u8; X25519_KEY_LENGTH]),
            Err(CryptoError::AllZeroSharedSecret)
        ));
    }

    #[test]
    fn router_info_signing_uses_retained_signed_bytes() {
        let signer = bundle(13);
        let info = signer
            .sign_router_info(
                Date::from_millis(1),
                Vec::new(),
                Vec::new(),
                Mapping::empty(),
            )
            .expect("router info");
        verify_router_info(&info).expect("router info verifies");
        let encoded = info
            .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .expect("encode");
        let decoded =
            RouterInfo::decode(&encoded, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE).expect("decode");
        verify_router_info(&decoded).expect("reloaded router info verifies");
        assert_eq!(decoded.signed_bytes(), info.signed_bytes());
    }

    #[test]
    fn netdb_ecies_reply_uses_supplied_tag_as_associated_data() {
        let key = ReplySecret::from_bytes([0x44; 32]);
        let tag = ReplySecret::from_bytes([0x55; 8]);
        let plaintext = b"bounded reply body";
        let ciphertext = seal_netdb_ecies_reply(&key, &tag, plaintext).unwrap();
        let vector_hex: String = ciphertext
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            vector_hex,
            "020153562b11f72eda24a124e90beb51768b7ea527df1984e2abf2b35913e9c29ad9"
        );
        assert_eq!(
            open_netdb_ecies_reply(&key, &tag, &ciphertext).unwrap(),
            plaintext
        );
        let wrong_tag = ReplySecret::from_bytes([0x56; 8]);
        assert_eq!(
            open_netdb_ecies_reply(&key, &wrong_tag, &ciphertext),
            Err(CryptoError::NetDbReplyAeadFailed)
        );
        let wrong_key = ReplySecret::from_bytes([0x45; 32]);
        assert_eq!(
            open_netdb_ecies_reply(&wrong_key, &tag, &ciphertext),
            Err(CryptoError::NetDbReplyAeadFailed)
        );
        assert!(!format!("{key:?}{tag:?}").contains("444444"));
    }
}
