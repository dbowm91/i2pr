//! LeaseSet2 validation, freshness policy, and bounded
//! in-memory store.
//!
//! `ValidatedLeaseSet2` is constructed only through
//! `ValidatedLeaseSet2::from_lease_set2`. The constructor enforces the
//! full validation checklist:
//!
//! ```text
//! signature valid
//! DatabaseStore key matches Destination hash
//! ordinary supported LS2 flags/policy
//! at least one usable X25519 encryption key
//! lease count nonzero and bounded
//! lease expirations sane and not all expired
//! published/expires fields checked with caller-supplied now
//! entry total size bounded
//! ```
//!
//! The store mirrors `RouterInfoStore`'s bounded record-count and
//! aggregate-byte accounting but is keyed by `DestinationHash` and
//! indexed independently of the RouterInfo store so one entry class
//! cannot starve the other.

use std::collections::BTreeMap;

use i2pr_crypto::{CryptoError, verify_lease_set2};
use i2pr_proto::{CryptoKeyType, Date32, Hash, LeaseSet2, MAX_COMMON_STRUCTURE_SIZE};
use thiserror::Error;

/// The NetDB-tracked SHA-256 hash of a Standard LeaseSet2.
///
/// The hash is derived from the canonical encoded Destination embedded
/// in the LS2 (the same hash used by the I2P NetDB as the LeaseSet2
/// key on the wire).
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DestinationHash(Hash);

impl DestinationHash {
    /// Constructs a `DestinationHash` from an already-derived
    /// destination hash.
    pub const fn from_hash(hash: Hash) -> Self {
        Self(hash)
    }

    /// Returns the underlying protocol hash.
    pub const fn as_hash(&self) -> &Hash {
        &self.0
    }

    /// Returns the raw 32-byte digest.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        self.0.as_bytes()
    }
}

impl core::fmt::Debug for DestinationHash {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("DestinationHash(..)")
    }
}

/// Errors produced by [`ValidatedLeaseSet2::from_lease_set2`].
#[derive(Debug, Error, Eq, PartialEq)]
pub enum LeaseSet2ValidationError {
    /// The LeaseSet2 exceeded the caller-supplied encoded length cap.
    #[error("leaseSet2 encoded length {actual} exceeds {maximum}-byte limit")]
    EncodedTooLarge {
        /// Actual encoded length.
        actual: usize,
        /// Maximum length accepted by the validator.
        maximum: usize,
    },
    /// The signature did not verify against the contained destination
    /// signing key and the retained signed bytes.
    #[error("leaseSet2 signature verification failed")]
    InvalidSignature,
    /// The expected destination hash did not match the contained
    /// destination.
    #[error("leaseSet2 destination hash mismatch")]
    DestinationMismatch,
    /// The LeaseSet2 carried no X25519 encryption key usable for
    /// ECIES-X25519-AEAD-Ratchet routing.
    #[error("leaseSet2 carries no usable X25519 encryption key")]
    NoUsableX25519,
    /// The LeaseSet2 carried a duplicate X25519 encryption key.
    #[error("leaseSet2 carries more than one X25519 encryption key")]
    DuplicateX25519,
    /// The unencrypted record requests blinded publication while type 5 is deferred.
    #[error(
        "blinded-on-publication LeaseSet2 is unsupported while EncryptedLeaseSet validation is deferred"
    )]
    BlindedPublicationDeferred,
    /// Offline signing delegation has expired.
    #[error("LeaseSet2 offline signing delegation is expired")]
    OfflineSignatureExpired,
    /// Every Lease2 in the LeaseSet2 was already expired relative to
    /// the supplied `now`.
    #[error("leaseSet2 carries no unexpired leases")]
    AllLeasesExpired,
    /// The LeaseSet2's `published` timestamp was further into the
    /// future than the tolerated clock skew.
    #[error("leaseSet2 published skew {skew_secs}s exceeds {max_skew_secs}s")]
    ExcessiveFuture {
        /// Future skew in seconds.
        skew_secs: u64,
        /// Maximum future skew accepted.
        max_skew_secs: u64,
    },
    /// The LeaseSet2's absolute expires timestamp fell in the past
    /// relative to the supplied `now`.
    #[error("leaseSet2 already expired at {expires_secs}s vs now {now_secs}s")]
    Expired {
        /// Expires timestamp.
        expires_secs: u32,
        /// Current local time.
        now_secs: u32,
    },
    /// The encoded LeaseSet2 length overflowed the validator's
    /// checked arithmetic.
    #[error("leaseSet2 length arithmetic overflow")]
    ArithmeticOverflow,
    /// The underlying cryptographic or protocol codec failed.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

/// Caller-supplied freshness policy for `LeaseSet2` validation.
/// Privacy-safe summary of the declared key types of one LeaseSet2.
///
/// The mask has bit `n` set when an encryption key with type code
/// `n` (0..16) is present. Key bytes are never retained or exposed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LeaseSet2KeySummary {
    /// Effective signature key type code: the offline transient key
    /// when an offline signature is present, otherwise the
    /// destination signing key.
    pub signing_type: u16,
    /// Number of encryption keys the LeaseSet2 carried.
    pub encryption_key_count: u32,
    /// Bit `n` is set when an encryption key of type `n` is present.
    pub encryption_key_type_mask: u16,
    /// True when an encryption key carried a type code of 16 or more.
    pub has_other_encryption_key_types: bool,
}

impl LeaseSet2KeySummary {
    /// Summarizes a decoded LeaseSet2 without inspecting key bytes.
    pub fn from_lease_set2(lease_set2: &LeaseSet2) -> Self {
        let signing_type = lease_set2.header().offline_signature().map_or_else(
            || lease_set2.destination().signing_key().key_type().code(),
            |offline| offline.transient_key().key_type().code(),
        );
        let encryption_keys = lease_set2.encryption_keys();
        let mut mask = 0_u16;
        let mut has_other = false;
        for key in encryption_keys {
            let code = key.key_type().code();
            if code < 16 {
                mask |= 1_u16 << code;
            } else {
                has_other = true;
            }
        }
        Self {
            signing_type,
            encryption_key_count: u32::try_from(encryption_keys.len()).unwrap_or(u32::MAX),
            encryption_key_type_mask: mask,
            has_other_encryption_key_types: has_other,
        }
    }

    /// Returns true when a type-4 X25519 encryption key is present.
    pub const fn has_x25519(self) -> bool {
        (self.encryption_key_type_mask & (1_u16 << 4)) != 0
    }

    /// Returns true when a type-6 ML-KEM-768 hybrid key is present.
    pub const fn has_mlkem768(self) -> bool {
        (self.encryption_key_type_mask & (1_u16 << 6)) != 0
    }
}

/// Privacy-safe failure stage of one LeaseSet2 validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeaseSet2RejectionStage {
    /// The encoded length exceeded the caller-supplied cap.
    EncodedTooLarge,
    /// The expected destination hash did not match the record.
    DestinationMismatch,
    /// Signature verification refused an unsupported signing algorithm.
    UnsupportedSignatureAlgorithm,
    /// The signature bytes did not verify.
    InvalidSignature,
    /// Blinded-on-publication is not admitted by the current policy.
    BlindedPublicationDeferred,
    /// Offline signing delegation was already expired.
    OfflineSignatureExpired,
    /// No usable X25519 encryption key is present.
    NoUsableX25519,
    /// More than one X25519 encryption key is present.
    DuplicateX25519,
    /// The publication timestamp exceeded the future-skew policy.
    ExcessiveFuture,
    /// The absolute expiry timestamp is in the past.
    Expired,
    /// Every lease in the record is already expired.
    AllLeasesExpired,
    /// Length arithmetic overflowed.
    ArithmeticOverflow,
    /// Another cryptographic or protocol error occurred.
    Crypto,
}

impl LeaseSet2RejectionStage {
    /// Returns a stable lowercase token for sanitized logs.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EncodedTooLarge => "encoded-too-large",
            Self::DestinationMismatch => "destination-mismatch",
            Self::UnsupportedSignatureAlgorithm => "unsupported-signing-algorithm",
            Self::InvalidSignature => "invalid-signature",
            Self::BlindedPublicationDeferred => "blinded-publication-deferred",
            Self::OfflineSignatureExpired => "offline-signature-expired",
            Self::NoUsableX25519 => "no-usable-x25519",
            Self::DuplicateX25519 => "duplicate-x25519",
            Self::ExcessiveFuture => "excessive-future",
            Self::Expired => "expired",
            Self::AllLeasesExpired => "all-leases-expired",
            Self::ArithmeticOverflow => "arithmetic-overflow",
            Self::Crypto => "crypto",
        }
    }
}

/// Privacy-safe summary of one rejected LeaseSet2.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LeaseSet2Rejection {
    /// Validation stage that refused the record.
    pub stage: LeaseSet2RejectionStage,
    /// Numeric algorithm code carried by an unsupported
    /// signature-algorithm error.
    pub algorithm: Option<u16>,
    /// Declared key-type summary observed before refusal.
    pub keys: LeaseSet2KeySummary,
}

impl LeaseSet2Rejection {
    /// Classifies a validation error without exposing payload, key,
    /// signature, or destination bytes.
    pub fn from_error(lease_set2: &LeaseSet2, error: &LeaseSet2ValidationError) -> Self {
        let keys = LeaseSet2KeySummary::from_lease_set2(lease_set2);
        let (stage, algorithm) = match error {
            LeaseSet2ValidationError::EncodedTooLarge { .. } => {
                (LeaseSet2RejectionStage::EncodedTooLarge, None)
            }
            LeaseSet2ValidationError::DestinationMismatch => {
                (LeaseSet2RejectionStage::DestinationMismatch, None)
            }
            LeaseSet2ValidationError::InvalidSignature => {
                (LeaseSet2RejectionStage::InvalidSignature, None)
            }
            LeaseSet2ValidationError::BlindedPublicationDeferred => {
                (LeaseSet2RejectionStage::BlindedPublicationDeferred, None)
            }
            LeaseSet2ValidationError::OfflineSignatureExpired => {
                (LeaseSet2RejectionStage::OfflineSignatureExpired, None)
            }
            LeaseSet2ValidationError::NoUsableX25519 => {
                (LeaseSet2RejectionStage::NoUsableX25519, None)
            }
            LeaseSet2ValidationError::DuplicateX25519 => {
                (LeaseSet2RejectionStage::DuplicateX25519, None)
            }
            LeaseSet2ValidationError::ExcessiveFuture { .. } => {
                (LeaseSet2RejectionStage::ExcessiveFuture, None)
            }
            LeaseSet2ValidationError::Expired { .. } => (LeaseSet2RejectionStage::Expired, None),
            LeaseSet2ValidationError::AllLeasesExpired => {
                (LeaseSet2RejectionStage::AllLeasesExpired, None)
            }
            LeaseSet2ValidationError::ArithmeticOverflow => {
                (LeaseSet2RejectionStage::ArithmeticOverflow, None)
            }
            LeaseSet2ValidationError::Crypto(CryptoError::UnsupportedAlgorithm {
                algorithm,
                context,
            }) if *context == "signature verification" => (
                LeaseSet2RejectionStage::UnsupportedSignatureAlgorithm,
                Some(*algorithm),
            ),
            LeaseSet2ValidationError::Crypto(_) => (LeaseSet2RejectionStage::Crypto, None),
        };
        Self {
            stage,
            algorithm,
            keys,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LeaseSet2ValidationPolicy {
    /// Maximum future skew tolerated between the local clock and the
    /// published timestamp when accepting a LeaseSet2.
    pub max_future_skew_seconds: u64,
    /// Maximum encoded length for a single LeaseSet2 in bytes.
    pub max_encoded_len: usize,
    /// Accept a `BLINDED_ON_PUBLICATION` flag word.
    ///
    /// The inner record of a validated type-5 envelope
    /// carries this flag routinely (the destination genuinely
    /// publishes blinded — verified against stock i2pd 2.61.0,
    /// whose consumer imposes no such restriction). The flag stays
    /// rejected by default so an unencrypted record arriving over
    /// the wire with blinded-publication semantics keeps failing
    /// closed; only the ELS2-inner path opts in, after the
    /// envelope blinding was authenticated and the inner signature
    /// verified.
    pub allow_blinded_on_publication: bool,
}

impl Default for LeaseSet2ValidationPolicy {
    fn default() -> Self {
        Self {
            max_future_skew_seconds: 60 * 60,
            max_encoded_len: MAX_COMMON_STRUCTURE_SIZE,
            allow_blinded_on_publication: false,
        }
    }
}

impl LeaseSet2ValidationPolicy {
    /// Constructs a custom policy.
    pub const fn new(max_future_skew_seconds: u64, max_encoded_len: usize) -> Self {
        Self {
            max_future_skew_seconds,
            max_encoded_len,
            allow_blinded_on_publication: false,
        }
    }
}

/// Caller-supplied validation context.
///
/// `now_seconds` is the current local time as an I2P seconds-since-epoch
/// timestamp. The validator never reads the wall clock itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LeaseSet2ValidationContext {
    /// Current local time as I2P seconds since epoch.
    pub now_seconds: u32,
    /// Validation policy.
    pub policy: LeaseSet2ValidationPolicy,
}

impl LeaseSet2ValidationContext {
    /// Creates a context with the default policy.
    pub const fn new(now_seconds: u32) -> Self {
        Self {
            now_seconds,
            policy: LeaseSet2ValidationPolicy {
                max_future_skew_seconds: 60 * 60,
                max_encoded_len: MAX_COMMON_STRUCTURE_SIZE,
                allow_blinded_on_publication: false,
            },
        }
    }

    /// Creates a context with a custom policy.
    pub const fn with_policy(now_seconds: u32, policy: LeaseSet2ValidationPolicy) -> Self {
        Self {
            now_seconds,
            policy,
        }
    }
}

/// A `LeaseSet2` that has passed every validation gate.
///
/// The type is constructed only through
/// [`ValidatedLeaseSet2::from_lease_set2`] so no caller can bypass
/// cryptographic or temporal validation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidatedLeaseSet2 {
    key: DestinationHash,
    lease_set2: LeaseSet2,
    encoded_len: usize,
}

/// Record flags that prohibit ordinary NetDB disclosure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeaseSetDisclosureBlock {
    Unpublished,
    BlindedPublicationDeferred,
}

impl ValidatedLeaseSet2 {
    /// Validates a `LeaseSet2` and returns the wrapped record on
    /// success. The `expected_key` argument is optional; when supplied
    /// it must equal the derived `DestinationHash` or validation fails
    /// with `LeaseSet2ValidationError::DestinationMismatch`.
    ///
    /// Validation order is the fail-closed sequence: length → key derivation → expected-key check → signature
    /// verification → crypto policy → freshness policy → wrap.
    pub fn from_lease_set2(
        lease_set2: LeaseSet2,
        expected_key: Option<DestinationHash>,
        context: LeaseSet2ValidationContext,
    ) -> Result<Self, LeaseSet2ValidationError> {
        let signed_len = lease_set2.signed_bytes().len();
        let signature_len = lease_set2.signature().as_bytes().len();
        let encoded_len = signed_len
            .checked_add(signature_len)
            .ok_or(LeaseSet2ValidationError::ArithmeticOverflow)?;
        if encoded_len > context.policy.max_encoded_len {
            return Err(LeaseSet2ValidationError::EncodedTooLarge {
                actual: encoded_len,
                maximum: context.policy.max_encoded_len,
            });
        }

        let key = match lease_set2.key_hash() {
            Ok(hash) => DestinationHash::from_hash(hash),
            Err(error) => {
                return Err(LeaseSet2ValidationError::Crypto(CryptoError::Protocol(
                    error,
                )));
            }
        };
        if let Some(expected) = expected_key
            && expected != key
        {
            return Err(LeaseSet2ValidationError::DestinationMismatch);
        }

        if let Err(error) = verify_lease_set2(&lease_set2) {
            return Err(match error {
                CryptoError::InvalidSignature => LeaseSet2ValidationError::InvalidSignature,
                other => LeaseSet2ValidationError::Crypto(other),
            });
        }

        if lease_set2.header().flags().is_blinded_on_publication()
            && !context.policy.allow_blinded_on_publication
        {
            return Err(LeaseSet2ValidationError::BlindedPublicationDeferred);
        }
        if lease_set2
            .header()
            .offline_signature()
            .is_some_and(|offline| offline.expires_seconds() <= context.now_seconds)
        {
            return Err(LeaseSet2ValidationError::OfflineSignatureExpired);
        }

        // Crypto policy: at least one usable X25519 encryption key.
        match lease_set2.usable_x25519_key() {
            Ok(_) => {}
            Err(error) => {
                return Err(match error {
                    i2pr_proto::LeaseSet2KeySelectionError::NoKeys
                    | i2pr_proto::LeaseSet2KeySelectionError::X25519NotFound => {
                        LeaseSet2ValidationError::NoUsableX25519
                    }
                    i2pr_proto::LeaseSet2KeySelectionError::DuplicateX25519
                    | i2pr_proto::LeaseSet2KeySelectionError::DuplicateMlKem768 => {
                        LeaseSet2ValidationError::DuplicateX25519
                    }
                });
            }
        }

        // Freshness: published not too far in the future, expires not
        // already in the past, at least one lease unexpired.
        let now_secs = context.now_seconds;
        let published_secs = lease_set2.published_seconds();
        if published_secs > now_secs {
            let skew_secs = u64::from(published_secs.saturating_sub(now_secs));
            if skew_secs > context.policy.max_future_skew_seconds {
                return Err(LeaseSet2ValidationError::ExcessiveFuture {
                    skew_secs,
                    max_skew_secs: context.policy.max_future_skew_seconds,
                });
            }
        }
        let expires_secs = lease_set2.expires_seconds();
        if expires_secs <= now_secs {
            return Err(LeaseSet2ValidationError::Expired {
                expires_secs,
                now_secs,
            });
        }
        let any_unexpired = lease_set2
            .leases()
            .iter()
            .any(|lease| lease.end_date().as_seconds() > now_secs);
        if !any_unexpired {
            return Err(LeaseSet2ValidationError::AllLeasesExpired);
        }

        Ok(Self {
            key,
            lease_set2,
            encoded_len,
        })
    }

    /// Returns the canonical destination hash.
    pub const fn key(&self) -> DestinationHash {
        self.key
    }

    /// Borrows the underlying `LeaseSet2`.
    pub const fn lease_set2(&self) -> &LeaseSet2 {
        &self.lease_set2
    }

    /// Returns the encoded length that contributed to store accounting.
    pub const fn encoded_len(&self) -> usize {
        self.encoded_len
    }

    /// Returns the published timestamp in seconds.
    pub fn published_seconds(&self) -> u32 {
        self.lease_set2.published_seconds()
    }

    /// Returns the encoded LeaseSet2 bytes used to represent the
    /// record on the wire or in a persistent cache.
    pub fn encoded(&self, maximum: usize) -> Result<Vec<u8>, i2pr_proto::CodecError> {
        self.lease_set2.encode_to_vec(maximum)
    }

    /// Returns the typed encryption keys carried by the wrapped
    /// `LeaseSet2`. The accessor stays
    /// narrow: callers never receive the wrapped record and cannot
    /// bypass the validation gate, but they can read the public
    /// encryption-key sections the LS2 publishes.
    pub fn encryption_keys(&self) -> &[i2pr_proto::LeaseSet2EncryptionKey] {
        self.lease_set2.encryption_keys()
    }
    pub fn is_unpublished(&self) -> bool {
        self.lease_set2.header().flags().is_unpublished()
    }
    pub fn disclosure_block(&self) -> Option<LeaseSetDisclosureBlock> {
        let flags = self.lease_set2.header().flags();
        if flags.is_unpublished() {
            Some(LeaseSetDisclosureBlock::Unpublished)
        } else if flags.is_blinded_on_publication() {
            Some(LeaseSetDisclosureBlock::BlindedPublicationDeferred)
        } else {
            None
        }
    }
}

/// Configuration for [`LeaseSet2Store::with_config`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LeaseSet2StoreConfig {
    /// Maximum number of records retained by the store.
    pub max_records: usize,
    /// Maximum total encoded bytes retained by the store.
    pub max_total_encoded_bytes: usize,
}

impl Default for LeaseSet2StoreConfig {
    fn default() -> Self {
        Self {
            max_records: 4_096,
            max_total_encoded_bytes: 4 * 1024 * 1024,
        }
    }
}

impl LeaseSet2StoreConfig {
    /// Constructs a custom configuration.
    pub const fn new(max_records: usize, max_total_encoded_bytes: usize) -> Self {
        Self {
            max_records,
            max_total_encoded_bytes,
        }
    }
}

/// Privacy-safe aggregate statistics returned by the LeaseSet2 store.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub struct LeaseSet2StoreStats {
    /// Number of records currently retained.
    pub record_count: usize,
    /// Total encoded bytes currently retained.
    pub total_encoded_bytes: usize,
    /// Configured record ceiling.
    pub max_records: usize,
    /// Configured byte ceiling.
    pub max_total_encoded_bytes: usize,
}

/// Outcome of a [`LeaseSet2Store::insert`] call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeaseSet2InsertOutcome {
    /// The record was inserted as a new entry.
    Inserted,
    /// A byte-identical record was already present; the insert is a
    /// no-op.
    Idempotent,
    /// An older record for the same DestinationHash was replaced by a
    /// strictly newer published record.
    Replaced,
    /// A record with the same DestinationHash and publication timestamp
    /// but different bytes was rejected; the existing record is
    /// preserved.
    Conflict,
    /// A strictly older record for the same DestinationHash was rejected.
    StaleReplacement,
    /// The store is at capacity; the candidate was rejected without
    /// mutating existing state.
    CapacityExceeded,
}

/// A bounded in-memory store of validated LeaseSet2 records.
///
/// The store accepts only [`ValidatedLeaseSet2`] values; callers
/// cannot insert an unchecked record; an `insert_unchecked` bypass is
/// forbidden.
#[derive(Debug)]
pub struct LeaseSet2Store {
    records: BTreeMap<DestinationHash, ValidatedLeaseSet2>,
    total_encoded_bytes: usize,
    config: LeaseSet2StoreConfig,
}

impl Default for LeaseSet2Store {
    fn default() -> Self {
        Self::with_config(LeaseSet2StoreConfig::default())
    }
}

impl LeaseSet2Store {
    /// Constructs a store with a custom configuration.
    pub fn with_config(config: LeaseSet2StoreConfig) -> Self {
        Self {
            records: BTreeMap::new(),
            total_encoded_bytes: 0,
            config,
        }
    }

    /// Inserts a validated record and returns the outcome.
    ///
    /// Replacement semantics: a newer `published`
    /// replaces an older one; equal published + identical bytes is
    /// idempotent; equal published + different bytes is a conflict;
    /// older is `StaleReplacement`.
    pub fn insert(&mut self, validated: ValidatedLeaseSet2) -> LeaseSet2InsertOutcome {
        let key = validated.key();
        let encoded_len = validated.encoded_len();

        if let Some(existing) = self.records.get(&key) {
            let existing_published = existing.published_seconds();
            let incoming_published = validated.published_seconds();
            if incoming_published < existing_published {
                return LeaseSet2InsertOutcome::StaleReplacement;
            }
            if incoming_published == existing_published {
                if same_record_bytes(existing, &validated) {
                    return LeaseSet2InsertOutcome::Idempotent;
                }
                return LeaseSet2InsertOutcome::Conflict;
            }
            // incoming > existing; replacement path.
            if encoded_len > existing.encoded_len() {
                let extra = encoded_len - existing.encoded_len();
                if self
                    .total_encoded_bytes
                    .checked_add(extra)
                    .is_none_or(|total| total > self.config.max_total_encoded_bytes)
                {
                    return LeaseSet2InsertOutcome::CapacityExceeded;
                }
            }
            self.total_encoded_bytes = self
                .total_encoded_bytes
                .checked_sub(existing.encoded_len())
                .expect("accounting underflow on replace");
            self.total_encoded_bytes = self
                .total_encoded_bytes
                .checked_add(encoded_len)
                .expect("accounting overflow on replace");
            self.records.insert(key, validated);
            return LeaseSet2InsertOutcome::Replaced;
        }

        if self.records.len() >= self.config.max_records {
            return LeaseSet2InsertOutcome::CapacityExceeded;
        }
        if self
            .total_encoded_bytes
            .checked_add(encoded_len)
            .is_none_or(|total| total > self.config.max_total_encoded_bytes)
        {
            return LeaseSet2InsertOutcome::CapacityExceeded;
        }
        self.total_encoded_bytes = self
            .total_encoded_bytes
            .checked_add(encoded_len)
            .expect("accounting overflow on insert");
        self.records.insert(key, validated);
        LeaseSet2InsertOutcome::Inserted
    }

    /// Returns the record for the supplied key, if any.
    pub fn get(&self, key: &DestinationHash) -> Option<&ValidatedLeaseSet2> {
        self.records.get(key)
    }

    /// Returns whether the store currently retains a record for the
    /// supplied key.
    pub fn contains(&self, key: &DestinationHash) -> bool {
        self.records.contains_key(key)
    }

    /// Removes the record for the supplied key.
    pub fn remove(&mut self, key: &DestinationHash) -> bool {
        match self.records.remove(key) {
            Some(removed) => {
                self.total_encoded_bytes = self
                    .total_encoded_bytes
                    .checked_sub(removed.encoded_len())
                    .expect("accounting underflow on remove");
                true
            }
            None => false,
        }
    }

    /// Returns the number of records currently retained.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Returns whether the store is empty.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Returns the aggregate encoded byte count.
    pub fn encoded_bytes(&self) -> usize {
        self.total_encoded_bytes
    }

    /// Returns the store configuration.
    pub fn config(&self) -> LeaseSet2StoreConfig {
        self.config
    }

    /// Returns a privacy-safe aggregate snapshot.
    pub fn stats(&self) -> LeaseSet2StoreStats {
        LeaseSet2StoreStats {
            record_count: self.records.len(),
            total_encoded_bytes: self.total_encoded_bytes,
            max_records: self.config.max_records,
            max_total_encoded_bytes: self.config.max_total_encoded_bytes,
        }
    }

    /// Iterates records in canonical DestinationHash order.
    pub fn iter(&self) -> impl Iterator<Item = (&DestinationHash, &ValidatedLeaseSet2)> {
        self.records.iter()
    }
}

fn same_record_bytes(left: &ValidatedLeaseSet2, right: &ValidatedLeaseSet2) -> bool {
    left.lease_set2().signed_bytes() == right.lease_set2().signed_bytes()
        && left.lease_set2().signature().as_bytes() == right.lease_set2().signature().as_bytes()
}

// Suppress the unused CryptoKeyType import until the re-export cycle
// tightens.
#[allow(dead_code)]
const _CRYPTO_KEY_TYPE_DOC: CryptoKeyType = CryptoKeyType::X25519;
#[allow(dead_code)]
const _DATE32_DOC: Date32 = Date32::from_seconds(0);

#[cfg(test)]
mod tests {
    use super::*;
    use i2pr_crypto::{ROUTER_SIGNING_KEY_TYPE, RouterIdentityBundle};
    use i2pr_proto::{
        Certificate, CryptoKeyType, Date32, Destination, Hash, KeyAndCert, KeyCertificate, Lease2,
        LeaseSet2, LeaseSet2EncryptionKey, LeaseSet2Flags, LeaseSet2Header, Mapping,
        OfflineSignature, PublicKey, SignatureValue, SigningKeyType, SigningPublicKey,
    };
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    fn bundle(seed: u64) -> RouterIdentityBundle {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        RouterIdentityBundle::generate(&mut rng).expect("deterministic test identity")
    }

    fn dummy_pub() -> Vec<u8> {
        vec![0x55; 32]
    }

    fn destination_for(signer: &RouterIdentityBundle) -> Destination {
        Destination::new(signer.identity().key_and_cert().clone()).expect("destination")
    }

    fn build_ls2(
        signer: &RouterIdentityBundle,
        published_seconds: u32,
        expires_offset_seconds: u16,
        leases: Vec<Lease2>,
    ) -> LeaseSet2 {
        let destination = destination_for(signer);
        let header = LeaseSet2Header::new(
            destination,
            published_seconds,
            expires_offset_seconds,
            LeaseSet2Flags::from_raw(0),
        )
        .expect("header");
        let options = Mapping::empty();
        let encryption_keys = vec![
            LeaseSet2EncryptionKey::new(CryptoKeyType::X25519, dummy_pub())
                .expect("encryption key"),
        ];
        let placeholder =
            SignatureValue::new(ROUTER_SIGNING_KEY_TYPE, vec![0_u8; 64]).expect("placeholder");
        let unsigned = LeaseSet2::new(header, options, encryption_keys, leases, placeholder)
            .expect("unsigned ls2");
        let preimage = unsigned.signature_preimage();
        let signature = signer.signing_key().sign(&preimage).expect("sign");
        LeaseSet2::new(
            unsigned.header().clone(),
            unsigned.options().clone(),
            unsigned.encryption_keys().to_vec(),
            unsigned.leases().to_vec(),
            signature,
        )
        .expect("ls2")
    }

    fn validate(b: &RouterIdentityBundle, published_seconds: u32) -> ValidatedLeaseSet2 {
        let leases = vec![Lease2::new(
            Hash::from_bytes([0x11; 32]),
            7,
            Date32::from_seconds(published_seconds + 600),
        )];
        let ls2 = build_ls2(b, published_seconds, 3600, leases);
        ValidatedLeaseSet2::from_lease_set2(
            ls2,
            None,
            LeaseSet2ValidationContext::new(published_seconds),
        )
        .expect("validate")
    }

    fn key_for(signer: &RouterIdentityBundle) -> DestinationHash {
        DestinationHash::from_hash(destination_for(signer).hash().expect("hash"))
    }

    #[test]
    fn offline_ed25519_delegation_is_verified_and_expiry_is_enforced() {
        let owner = bundle(440);
        let transient = bundle(441);
        let destination = destination_for(&owner);
        let transient_key = transient.identity().signing_key().clone();
        let delegation_stub = OfflineSignature::new(
            5_000,
            transient_key.clone(),
            SignatureValue::new(ROUTER_SIGNING_KEY_TYPE, vec![0; 64]).unwrap(),
        )
        .unwrap();
        let delegation = owner
            .signing_key()
            .sign(&delegation_stub.signed_bytes())
            .unwrap();
        let offline = OfflineSignature::new(5_000, transient_key, delegation).unwrap();
        let header = LeaseSet2Header::new_with_offline_signature(
            destination,
            1_000,
            3_600,
            LeaseSet2Flags::from_raw(i2pr_proto::flags::OFFLINE_SIGNATURE),
            Some(offline),
        )
        .unwrap();
        let options = Mapping::empty();
        let keys = vec![LeaseSet2EncryptionKey::new(CryptoKeyType::X25519, dummy_pub()).unwrap()];
        let leases = vec![Lease2::new(
            Hash::from_bytes([0x77; 32]),
            7,
            Date32::from_seconds(2_000),
        )];
        let stub = SignatureValue::new(ROUTER_SIGNING_KEY_TYPE, vec![0; 64]).unwrap();
        let unsigned = LeaseSet2::new(
            header.clone(),
            options.clone(),
            keys.clone(),
            leases.clone(),
            stub,
        )
        .unwrap();
        let signed = transient
            .signing_key()
            .sign(&unsigned.signature_preimage())
            .unwrap();
        let record = LeaseSet2::new(header, options, keys, leases, signed).unwrap();
        assert!(
            ValidatedLeaseSet2::from_lease_set2(
                record.clone(),
                None,
                LeaseSet2ValidationContext::new(1_000)
            )
            .is_ok()
        );
        assert_eq!(
            ValidatedLeaseSet2::from_lease_set2(
                record,
                None,
                LeaseSet2ValidationContext::new(5_100)
            )
            .unwrap_err(),
            LeaseSet2ValidationError::OfflineSignatureExpired
        );
    }

    #[test]
    fn server_store_requires_main_namespace_and_never_refloods_replica() {
        use crate::{
            ClientNamespaceId, InboundProvenance, NetDbNamespace, ProvenanceEligibility, RecordId,
            RecordProvenance, ServerInsertOutcome, ServerNetDb, ServerNetDbConfig, StorePurpose,
            ValidatedNetDbRecord,
        };
        let signer = bundle(550);
        let record = validate(&signer, 1_000);
        let id = RecordId::new(3, *record.key().as_hash());
        let mut store = ServerNetDb::default();
        assert_eq!(
            store
                .insert(
                    ValidatedNetDbRecord::LeaseSet2(record.clone()),
                    RecordProvenance {
                        namespace: NetDbNamespace::MainRouter,
                        inbound: InboundProvenance::AuthenticatedDirectPeer,
                        purpose: StorePurpose::PublishedStore,
                        observed_at_ms: 1_000_000,
                    },
                )
                .unwrap(),
            ServerInsertOutcome::Inserted
        );
        assert!(
            store
                .lease_set2_for_answer(record.key(), 1_000_001, 60_000)
                .unwrap()
                .is_some()
        );
        assert_eq!(
            store.may_replicate(&id, 1_000_001, 60_000),
            ProvenanceEligibility::Allowed
        );

        let mut isolated = ServerNetDb::default();
        assert_eq!(
            isolated.insert(
                ValidatedNetDbRecord::LeaseSet2(record.clone()),
                RecordProvenance {
                    namespace: NetDbNamespace::Client(ClientNamespaceId::new(4)),
                    inbound: InboundProvenance::ClientTunnel,
                    purpose: StorePurpose::LookupResponse,
                    observed_at_ms: 1_000_000,
                },
            ),
            Err(ProvenanceEligibility::WrongNamespace)
        );
        assert_eq!(isolated.record_count(), 0);

        let mut capped = ServerNetDb::with_config(ServerNetDbConfig {
            max_records: 0,
            max_total_bytes: 1_000_000,
        });
        assert_eq!(
            capped
                .insert(
                    ValidatedNetDbRecord::LeaseSet2(record.clone()),
                    RecordProvenance {
                        namespace: NetDbNamespace::MainRouter,
                        inbound: InboundProvenance::AuthenticatedDirectPeer,
                        purpose: StorePurpose::PublishedStore,
                        observed_at_ms: 1_000_000,
                    },
                )
                .unwrap(),
            ServerInsertOutcome::CapacityExceeded
        );
        assert_eq!(capped.record_count(), 0);

        let replica = validate(&signer, 1_000);
        let mut replica_store = ServerNetDb::default();
        replica_store
            .insert(
                ValidatedNetDbRecord::LeaseSet2(replica.clone()),
                RecordProvenance {
                    namespace: NetDbNamespace::MainRouter,
                    inbound: InboundProvenance::AuthenticatedDirectPeer,
                    purpose: StorePurpose::FloodReplica,
                    observed_at_ms: 1_000_000,
                },
            )
            .unwrap();
        assert!(
            replica_store
                .lease_set2_for_answer(replica.key(), 1_000_001, 60_000)
                .unwrap()
                .is_some()
        );
        assert_eq!(
            replica_store.may_replicate(&id, 1_000_001, 60_000),
            ProvenanceEligibility::ReplicaCannotReflood
        );
    }

    #[test]
    fn first_insert_returns_inserted_and_updates_accounting() {
        let signer = bundle(0x400);
        let mut store = LeaseSet2Store::default();
        let validated = validate(&signer, 1_000);
        let key = validated.key();
        let bytes = validated.encoded_len();
        assert_eq!(store.insert(validated), LeaseSet2InsertOutcome::Inserted);
        assert_eq!(store.len(), 1);
        assert_eq!(store.encoded_bytes(), bytes);
        assert!(store.contains(&key));
        assert_eq!(store.stats().record_count, 1);
        assert_eq!(store.stats().total_encoded_bytes, bytes);
    }

    #[test]
    fn byte_identical_reinsert_is_idempotent() {
        let signer = bundle(0x401);
        let mut store = LeaseSet2Store::default();
        let validated = validate(&signer, 1_000);
        store.insert(validated.clone());
        let outcome = store.insert(validated);
        assert_eq!(outcome, LeaseSet2InsertOutcome::Idempotent);
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn newer_published_replaces_existing() {
        let signer = bundle(0x402);
        let mut store = LeaseSet2Store::default();
        store.insert(validate(&signer, 1_000));
        store.insert(validate(&signer, 1_500));
        assert_eq!(store.len(), 1);
        let record = store.get(&key_for(&signer)).expect("present");
        assert_eq!(record.published_seconds(), 1_500);
    }

    #[test]
    fn older_published_replacement_rejected_as_stale() {
        let signer = bundle(0x403);
        let mut store = LeaseSet2Store::default();
        store.insert(validate(&signer, 1_500));
        let outcome = store.insert(validate(&signer, 1_000));
        assert_eq!(outcome, LeaseSet2InsertOutcome::StaleReplacement);
        assert_eq!(store.len(), 1);
        assert_eq!(
            store.get(&key_for(&signer)).unwrap().published_seconds(),
            1_500
        );
    }

    #[test]
    fn wrong_database_store_key_rejected() {
        let signer = bundle(0x404);
        let other = bundle(0x405);
        let validated = validate(&signer, 1_000);
        let bogus = DestinationHash::from_hash(
            *crate::router_info::router_hash(other.identity())
                .expect("hash")
                .as_hash(),
        );
        let error = ValidatedLeaseSet2::from_lease_set2(
            validated.lease_set2().clone(),
            Some(bogus),
            LeaseSet2ValidationContext::new(1_000),
        )
        .unwrap_err();
        assert_eq!(error, LeaseSet2ValidationError::DestinationMismatch);
    }

    #[test]
    fn invalid_signature_rejected() {
        let signer = bundle(0x406);
        let validated = validate(&signer, 1_000);
        let ls2 = validated.lease_set2().clone();
        let bad =
            SignatureValue::new(ROUTER_SIGNING_KEY_TYPE, vec![0xab; 64]).expect("bad signature");
        let ls2 = LeaseSet2::new(
            ls2.header().clone(),
            ls2.options().clone(),
            ls2.encryption_keys().to_vec(),
            ls2.leases().to_vec(),
            bad,
        )
        .expect("ls2");
        let error =
            ValidatedLeaseSet2::from_lease_set2(ls2, None, LeaseSet2ValidationContext::new(1_000))
                .unwrap_err();
        assert!(matches!(error, LeaseSet2ValidationError::InvalidSignature));
    }

    #[test]
    fn blinded_on_publication_rejected_by_default_and_allowed_by_policy() {
        // The inner record of a validated type-5 envelope
        // routinely carries BLINDED_ON_PUBLICATION (verified against
        // stock i2pd 2.61.0). The unencrypted path must keep failing
        // closed; only an explicit opt-in admits it.
        let signer = bundle(0x409);
        let leases = vec![Lease2::new(
            Hash::from_bytes([0x23; 32]),
            7,
            Date32::from_seconds(1_600),
        )];
        let destination = destination_for(&signer);
        let header = LeaseSet2Header::new(
            destination,
            1_000,
            3_600,
            LeaseSet2Flags::from_raw(i2pr_proto::flags::BLINDED_ON_PUBLICATION),
        )
        .expect("header");
        let options = Mapping::empty();
        let encryption_keys = vec![
            LeaseSet2EncryptionKey::new(CryptoKeyType::X25519, dummy_pub())
                .expect("encryption key"),
        ];
        let placeholder =
            SignatureValue::new(ROUTER_SIGNING_KEY_TYPE, vec![0_u8; 64]).expect("placeholder");
        let unsigned = LeaseSet2::new(header, options, encryption_keys, leases, placeholder)
            .expect("unsigned ls2");
        let preimage = unsigned.signature_preimage();
        let signature = signer.signing_key().sign(&preimage).expect("sign");
        let ls2 = LeaseSet2::new(
            unsigned.header().clone(),
            unsigned.options().clone(),
            unsigned.encryption_keys().to_vec(),
            unsigned.leases().to_vec(),
            signature,
        )
        .expect("ls2");
        let error = ValidatedLeaseSet2::from_lease_set2(
            ls2.clone(),
            None,
            LeaseSet2ValidationContext::new(1_000),
        )
        .unwrap_err();
        assert_eq!(error, LeaseSet2ValidationError::BlindedPublicationDeferred);
        let allowed = ValidatedLeaseSet2::from_lease_set2(
            ls2,
            None,
            LeaseSet2ValidationContext::with_policy(
                1_000,
                LeaseSet2ValidationPolicy {
                    allow_blinded_on_publication: true,
                    ..Default::default()
                },
            ),
        )
        .expect("blinded flag admitted by explicit policy");
        assert!(
            allowed
                .lease_set2()
                .header()
                .flags()
                .is_blinded_on_publication()
        );
    }

    #[test]
    fn expired_ls2_rejected() {
        let signer = bundle(0x407);
        let validated = build_ls2(
            &signer,
            0,
            600,
            vec![Lease2::new(
                Hash::from_bytes([0x22; 32]),
                7,
                Date32::from_seconds(60),
            )],
        );
        let error = ValidatedLeaseSet2::from_lease_set2(
            validated,
            None,
            LeaseSet2ValidationContext::new(60 * 60),
        )
        .unwrap_err();
        assert!(matches!(error, LeaseSet2ValidationError::Expired { .. }));
    }

    #[test]
    fn all_leases_expired_rejected() {
        let signer = bundle(0x408);
        let validated = build_ls2(
            &signer,
            0,
            60_000,
            vec![Lease2::new(
                Hash::from_bytes([0x22; 32]),
                7,
                Date32::from_seconds(10),
            )],
        );
        let error = ValidatedLeaseSet2::from_lease_set2(
            validated,
            None,
            LeaseSet2ValidationContext::new(60),
        )
        .unwrap_err();
        assert!(matches!(error, LeaseSet2ValidationError::AllLeasesExpired));
    }

    #[test]
    fn duplicate_is_idempotent() {
        let signer = bundle(0x409);
        let mut store = LeaseSet2Store::default();
        let v = validate(&signer, 1_000);
        store.insert(v.clone());
        assert_eq!(store.insert(v), LeaseSet2InsertOutcome::Idempotent);
    }

    #[test]
    fn record_count_quota_rejects_extra_inserts() {
        let signer = bundle(0x40a);
        let mut store = LeaseSet2Store::with_config(LeaseSet2StoreConfig::new(1, usize::MAX));
        store.insert(validate(&signer, 1_000));
        let other = bundle(0x40b);
        let outcome = store.insert(validate(&other, 1_000));
        assert_eq!(outcome, LeaseSet2InsertOutcome::CapacityExceeded);
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn remove_releases_accounting() {
        let signer = bundle(0x40c);
        let mut store = LeaseSet2Store::default();
        let validated = validate(&signer, 1_000);
        let key = validated.key();
        let bytes = validated.encoded_len();
        store.insert(validated);
        assert_eq!(store.encoded_bytes(), bytes);
        assert!(store.remove(&key));
        assert_eq!(store.encoded_bytes(), 0);
        assert!(store.is_empty());
    }

    fn legacy_destination(signing_type: SigningKeyType) -> Destination {
        let (certificate, signing_bytes, padding) = match signing_type {
            SigningKeyType::DsaSha1 => (Certificate::Null, vec![0x11; 128], Vec::new()),
            SigningKeyType::EcdsaSha256P256 => (
                Certificate::Key(
                    KeyCertificate::for_types(
                        SigningKeyType::EcdsaSha256P256,
                        CryptoKeyType::ElGamal,
                    )
                    .expect("key certificate"),
                ),
                vec![0x22; 64],
                vec![0x00; 64],
            ),
            SigningKeyType::EcdsaSha384P384 => (
                Certificate::Key(
                    KeyCertificate::for_types(
                        SigningKeyType::EcdsaSha384P384,
                        CryptoKeyType::ElGamal,
                    )
                    .expect("key certificate"),
                ),
                vec![0x22; 96],
                vec![0x00; 32],
            ),
            other => panic!("unexpected legacy signing type {other:?}"),
        };
        let public_key =
            PublicKey::new(CryptoKeyType::ElGamal, vec![0x33; 256]).expect("public key");
        let signing_key = SigningPublicKey::new(signing_type, signing_bytes).expect("signing key");
        let key_and_cert =
            KeyAndCert::new(public_key, signing_key, padding, certificate).expect("key and cert");
        Destination::new(key_and_cert).expect("destination")
    }

    fn legacy_ls2(
        signing_type: SigningKeyType,
        encryption_keys: Vec<LeaseSet2EncryptionKey>,
    ) -> LeaseSet2 {
        let destination = legacy_destination(signing_type);
        let header = LeaseSet2Header::new(destination, 1_000, 3_600, LeaseSet2Flags::from_raw(0))
            .expect("header");
        let signature_len = signing_type.signature_len().expect("signature length");
        let signature =
            SignatureValue::new(signing_type, vec![0_u8; signature_len]).expect("signature");
        let leases = vec![Lease2::new(
            Hash::from_bytes([0x44; 32]),
            7,
            Date32::from_seconds(4_600),
        )];
        LeaseSet2::new(header, Mapping::empty(), encryption_keys, leases, signature)
            .expect("legacy ls2")
    }

    #[test]
    fn legacy_dsa_leaseset2_zero_signature_is_invalid() {
        let destination =
            legacy_signed_destination(SigningKeyType::DsaSha1, LEGACY_DSA_PUBLIC.to_vec());
        let ls2 = legacy_signed_ls2(
            SigningKeyType::DsaSha1,
            destination,
            vec![
                LeaseSet2EncryptionKey::new(CryptoKeyType::ElGamal, vec![0x55; 256])
                    .expect("encryption key"),
            ],
            vec![0_u8; 40],
        );
        let error = ValidatedLeaseSet2::from_lease_set2(
            ls2.clone(),
            None,
            LeaseSet2ValidationContext::new(1_000),
        )
        .expect_err("zero signature does not verify");
        assert!(matches!(error, LeaseSet2ValidationError::InvalidSignature));
        let rejection = LeaseSet2Rejection::from_error(&ls2, &error);
        assert_eq!(rejection.stage, LeaseSet2RejectionStage::InvalidSignature);
        assert_eq!(rejection.algorithm, None);
        assert_eq!(rejection.keys.signing_type, 0);
        assert_eq!(rejection.keys.encryption_key_count, 1);
        assert_eq!(rejection.keys.encryption_key_type_mask, 1 << 0);
        assert!(!rejection.keys.has_x25519());
        assert!(!rejection.keys.has_mlkem768());
        assert!(!rejection.keys.has_other_encryption_key_types);
    }

    #[test]
    fn legacy_ecdsa_leaseset2_zero_signature_reports_key_type_bits() {
        let destination =
            legacy_signed_destination(SigningKeyType::EcdsaSha256P256, LEGACY_P256_PUBLIC.to_vec());
        let ls2 = legacy_signed_ls2(
            SigningKeyType::EcdsaSha256P256,
            destination,
            vec![
                LeaseSet2EncryptionKey::new(CryptoKeyType::X25519, vec![0x66; 32])
                    .expect("x25519 key"),
                LeaseSet2EncryptionKey::new(CryptoKeyType::MlKem768X25519, vec![0x77; 32])
                    .expect("mlkem768 key"),
                LeaseSet2EncryptionKey::new(CryptoKeyType::Unknown(20), vec![0x88; 32])
                    .expect("unknown key"),
            ],
            vec![0_u8; 64],
        );
        let error = ValidatedLeaseSet2::from_lease_set2(
            ls2.clone(),
            None,
            LeaseSet2ValidationContext::new(1_000),
        )
        .expect_err("zero signature does not verify");
        assert!(matches!(error, LeaseSet2ValidationError::InvalidSignature));
        let rejection = LeaseSet2Rejection::from_error(&ls2, &error);
        assert_eq!(rejection.stage, LeaseSet2RejectionStage::InvalidSignature);
        assert_eq!(rejection.algorithm, None);
        assert_eq!(rejection.keys.signing_type, 1);
        assert_eq!(rejection.keys.encryption_key_count, 3);
        assert_eq!(rejection.keys.encryption_key_type_mask, (1 << 4) | (1 << 6));
        assert!(rejection.keys.has_x25519());
        assert!(rejection.keys.has_mlkem768());
        assert!(rejection.keys.has_other_encryption_key_types);
    }

    #[test]
    fn legacy_ecdsa_p384_leaseset2_is_still_unsupported() {
        let ls2 = legacy_ls2(
            SigningKeyType::EcdsaSha384P384,
            vec![
                LeaseSet2EncryptionKey::new(CryptoKeyType::ElGamal, vec![0x55; 256])
                    .expect("encryption key"),
            ],
        );
        let error = ValidatedLeaseSet2::from_lease_set2(
            ls2.clone(),
            None,
            LeaseSet2ValidationContext::new(1_000),
        )
        .expect_err("P-384 verification is not supported");
        let rejection = LeaseSet2Rejection::from_error(&ls2, &error);
        assert_eq!(
            rejection.stage,
            LeaseSet2RejectionStage::UnsupportedSignatureAlgorithm
        );
        assert_eq!(rejection.algorithm, Some(2));
        assert_eq!(rejection.keys.signing_type, 2);
        assert_eq!(rejection.keys.encryption_key_count, 1);
        assert_eq!(rejection.keys.encryption_key_type_mask, 1);
    }

    const LEGACY_DSA_PUBLIC: [u8; 128] = [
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
    const LEGACY_DSA_KEY_HASH: [u8; 32] = [
        0x5e, 0x56, 0x43, 0x1f, 0x16, 0x2e, 0xbc, 0x51, 0xb5, 0x1f, 0x11, 0xc0, 0x2a, 0x35, 0x9c,
        0xd3, 0x24, 0xdb, 0x68, 0x23, 0xdc, 0xf2, 0x2f, 0x51, 0xb0, 0xb9, 0x53, 0xe5, 0x42, 0x9c,
        0x20, 0xde,
    ];
    const LEGACY_DSA_ELGAMAL_SIGNATURE: [u8; 40] = [
        0x05, 0x25, 0x15, 0x70, 0x47, 0xe0, 0x5d, 0xf8, 0x39, 0x1a, 0xd3, 0xc3, 0x12, 0x69, 0x5b,
        0x85, 0xc5, 0x12, 0xc4, 0x86, 0x1c, 0xbd, 0x0e, 0x61, 0x38, 0xe2, 0xa9, 0x96, 0x68, 0x89,
        0x9c, 0x73, 0x15, 0x69, 0x8d, 0x8d, 0x0c, 0xaf, 0x60, 0xff,
    ];
    const LEGACY_DSA_X25519_SIGNATURE: [u8; 40] = [
        0x6d, 0x3d, 0x2c, 0x27, 0x1b, 0x31, 0xae, 0xc8, 0xb7, 0x22, 0xe2, 0x30, 0xb7, 0x8b, 0xb9,
        0xec, 0xfa, 0x14, 0x85, 0x1c, 0x21, 0x7e, 0x4b, 0x02, 0x6c, 0xfb, 0xb3, 0x5d, 0xc2, 0x69,
        0xad, 0xfb, 0x76, 0x05, 0x39, 0x7a, 0x0c, 0x7f, 0xe3, 0x16,
    ];
    const LEGACY_P256_PUBLIC: [u8; 64] = [
        0x60, 0xfe, 0xd4, 0xba, 0x25, 0x5a, 0x9d, 0x31, 0xc9, 0x61, 0xeb, 0x74, 0xc6, 0x35, 0x6d,
        0x68, 0xc0, 0x49, 0xb8, 0x92, 0x3b, 0x61, 0xfa, 0x6c, 0xe6, 0x69, 0x62, 0x2e, 0x60, 0xf2,
        0x9f, 0xb6, 0x79, 0x03, 0xfe, 0x10, 0x08, 0xb8, 0xbc, 0x99, 0xa4, 0x1a, 0xe9, 0xe9, 0x56,
        0x28, 0xbc, 0x64, 0xf2, 0xf1, 0xb2, 0x0c, 0x2d, 0x7e, 0x9f, 0x51, 0x77, 0xa3, 0xc2, 0x94,
        0xd4, 0x46, 0x22, 0x99,
    ];
    const LEGACY_P256_KEY_HASH: [u8; 32] = [
        0x89, 0x8f, 0x9b, 0xcc, 0x3f, 0x2e, 0xbf, 0x0a, 0x44, 0x99, 0xec, 0xaa, 0x10, 0x2c, 0x9c,
        0x6c, 0x5a, 0x1d, 0x7a, 0x84, 0x08, 0x70, 0x68, 0x17, 0x2e, 0xc8, 0xe6, 0x5b, 0x89, 0x95,
        0x71, 0x31,
    ];
    const LEGACY_P256_ELGAMAL_SIGNATURE: [u8; 64] = [
        0x15, 0x51, 0x17, 0x63, 0xa8, 0xbf, 0x4a, 0x0a, 0xc1, 0x2b, 0x18, 0xb2, 0x78, 0x46, 0xa2,
        0x5e, 0xc9, 0x51, 0x1c, 0x7c, 0x83, 0xe6, 0x28, 0xbe, 0x7d, 0x31, 0x5c, 0x56, 0xb0, 0xad,
        0xc2, 0xda, 0x60, 0x46, 0x4b, 0xf4, 0x31, 0xa6, 0x06, 0xbe, 0x21, 0xac, 0x9e, 0x3c, 0xc3,
        0x5b, 0xff, 0xaf, 0x28, 0xef, 0x80, 0x84, 0xfb, 0x75, 0xc4, 0x8e, 0xcb, 0xbf, 0x2d, 0x0c,
        0x1d, 0xdc, 0x02, 0x6f,
    ];
    const LEGACY_P256_X25519_SIGNATURE: [u8; 64] = [
        0xbb, 0xa1, 0x69, 0x6c, 0xc1, 0x15, 0xb6, 0x8c, 0x19, 0xee, 0x46, 0x9e, 0xd3, 0x7f, 0x61,
        0x2a, 0xeb, 0xc9, 0x94, 0xbe, 0x51, 0x4b, 0x85, 0xf4, 0xc0, 0xc0, 0x34, 0x60, 0x00, 0x31,
        0x09, 0xd1, 0x01, 0xea, 0xdf, 0x1e, 0xd7, 0x90, 0xfd, 0x72, 0x01, 0x48, 0x62, 0x16, 0x46,
        0x6f, 0x23, 0xf4, 0xab, 0x3c, 0x58, 0x81, 0xb2, 0x34, 0x9f, 0x6d, 0x44, 0x9f, 0x24, 0x2b,
        0xad, 0x36, 0x64, 0xe3,
    ];

    fn legacy_signed_destination(
        signing_type: SigningKeyType,
        signing_bytes: Vec<u8>,
    ) -> Destination {
        let (certificate, padding) = match signing_type {
            SigningKeyType::DsaSha1 => (Certificate::Null, Vec::new()),
            SigningKeyType::EcdsaSha256P256 => (
                Certificate::Key(
                    KeyCertificate::for_types(
                        SigningKeyType::EcdsaSha256P256,
                        CryptoKeyType::ElGamal,
                    )
                    .expect("key certificate"),
                ),
                vec![0x00; 64],
            ),
            other => panic!("unexpected legacy signing type {other:?}"),
        };
        let public_key =
            PublicKey::new(CryptoKeyType::ElGamal, vec![0x33; 256]).expect("public key");
        let signing_key = SigningPublicKey::new(signing_type, signing_bytes).expect("signing key");
        let key_and_cert =
            KeyAndCert::new(public_key, signing_key, padding, certificate).expect("key and cert");
        Destination::new(key_and_cert).expect("destination")
    }

    fn legacy_signed_ls2(
        signing_type: SigningKeyType,
        destination: Destination,
        encryption_keys: Vec<LeaseSet2EncryptionKey>,
        signature: Vec<u8>,
    ) -> LeaseSet2 {
        let header = LeaseSet2Header::new(destination, 1_000, 3_600, LeaseSet2Flags::from_raw(0))
            .expect("header");
        let signature = SignatureValue::new(signing_type, signature).expect("signature");
        let leases = vec![Lease2::new(
            Hash::from_bytes([0x44; 32]),
            7,
            Date32::from_seconds(4_600),
        )];
        LeaseSet2::new(header, Mapping::empty(), encryption_keys, leases, signature)
            .expect("legacy signed ls2")
    }

    fn legacy_elgamal_only_encryption_keys() -> Vec<LeaseSet2EncryptionKey> {
        vec![
            LeaseSet2EncryptionKey::new(CryptoKeyType::ElGamal, vec![0x55; 256])
                .expect("encryption key"),
        ]
    }

    fn legacy_x25519_and_mlkem_encryption_keys() -> Vec<LeaseSet2EncryptionKey> {
        vec![
            LeaseSet2EncryptionKey::new(CryptoKeyType::X25519, vec![0x66; 32]).expect("x25519 key"),
            LeaseSet2EncryptionKey::new(CryptoKeyType::MlKem768X25519, vec![0x77; 32])
                .expect("mlkem768 key"),
        ]
    }

    #[test]
    fn valid_dsa_leaseset2_signature_reaches_x25519_policy_and_validates() {
        let destination =
            legacy_signed_destination(SigningKeyType::DsaSha1, LEGACY_DSA_PUBLIC.to_vec());
        let elgamal_only = legacy_signed_ls2(
            SigningKeyType::DsaSha1,
            destination.clone(),
            legacy_elgamal_only_encryption_keys(),
            LEGACY_DSA_ELGAMAL_SIGNATURE.to_vec(),
        );
        let error = ValidatedLeaseSet2::from_lease_set2(
            elgamal_only.clone(),
            None,
            LeaseSet2ValidationContext::new(1_000),
        )
        .expect_err("no usable X25519 encryption key");
        assert_eq!(error, LeaseSet2ValidationError::NoUsableX25519);
        let rejection = LeaseSet2Rejection::from_error(&elgamal_only, &error);
        assert_eq!(rejection.stage, LeaseSet2RejectionStage::NoUsableX25519);
        assert_eq!(rejection.algorithm, None);
        assert_eq!(rejection.keys.signing_type, 0);
        assert_eq!(rejection.keys.encryption_key_type_mask, 1 << 0);

        let x25519 = legacy_signed_ls2(
            SigningKeyType::DsaSha1,
            destination,
            legacy_x25519_and_mlkem_encryption_keys(),
            LEGACY_DSA_X25519_SIGNATURE.to_vec(),
        );
        let validated = ValidatedLeaseSet2::from_lease_set2(
            x25519,
            None,
            LeaseSet2ValidationContext::new(1_000),
        )
        .expect("valid DSA-signed LeaseSet2");
        assert_eq!(
            validated.key(),
            DestinationHash::from_hash(Hash::from_bytes(LEGACY_DSA_KEY_HASH))
        );
    }

    #[test]
    fn valid_ecdsa_leaseset2_signature_reaches_x25519_policy_and_validates() {
        let destination =
            legacy_signed_destination(SigningKeyType::EcdsaSha256P256, LEGACY_P256_PUBLIC.to_vec());
        let elgamal_only = legacy_signed_ls2(
            SigningKeyType::EcdsaSha256P256,
            destination.clone(),
            legacy_elgamal_only_encryption_keys(),
            LEGACY_P256_ELGAMAL_SIGNATURE.to_vec(),
        );
        let error = ValidatedLeaseSet2::from_lease_set2(
            elgamal_only.clone(),
            None,
            LeaseSet2ValidationContext::new(1_000),
        )
        .expect_err("no usable X25519 encryption key");
        assert_eq!(error, LeaseSet2ValidationError::NoUsableX25519);
        let rejection = LeaseSet2Rejection::from_error(&elgamal_only, &error);
        assert_eq!(rejection.stage, LeaseSet2RejectionStage::NoUsableX25519);
        assert_eq!(rejection.algorithm, None);
        assert_eq!(rejection.keys.signing_type, 1);

        let x25519 = legacy_signed_ls2(
            SigningKeyType::EcdsaSha256P256,
            destination,
            legacy_x25519_and_mlkem_encryption_keys(),
            LEGACY_P256_X25519_SIGNATURE.to_vec(),
        );
        let validated = ValidatedLeaseSet2::from_lease_set2(
            x25519,
            None,
            LeaseSet2ValidationContext::new(1_000),
        )
        .expect("valid ECDSA-signed LeaseSet2");
        assert_eq!(
            validated.key(),
            DestinationHash::from_hash(Hash::from_bytes(LEGACY_P256_KEY_HASH))
        );
    }
}
