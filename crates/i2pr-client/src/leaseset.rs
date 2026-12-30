//! Local Standard LeaseSet2 construction, signing, and lifecycle.
//!
//! This module owns the client-side LeaseSet2 path. The destination
//! signing private key never leaves `i2pr-client`: it builds the
//! canonical unsigned LeaseSet2, signs the `0x03 || signed_bytes`
//! preimage with the destination key, and then self-validates the finalized
//! record through the same `i2pr-netdb` validation used for received entries.
//!
//! Preserves this path for router-owned destinations and adds a
//! parallel client-owned lifecycle that never signs locally: the validated
//! `Standard LeaseSet2` and matching inbound-decryption capability arrive
//! from the I2CP client; the lifecycle only stores them, requests a refresh
//! when leases approach expiry, and refuses to synthesize a replacement.

use core::fmt;

use i2pr_netdb::{
    DestinationHash, LeaseSet2ValidationContext, LeaseSet2ValidationError, ValidatedLeaseSet2,
};
use i2pr_proto::{
    CodecError, CryptoKeyType, Date32, Hash, LEASE_SET2_SIGNATURE_DOMAIN_BYTE, Lease2, LeaseSet2,
    LeaseSet2BuildError, LeaseSet2EncryptionKey, LeaseSet2Flags, LeaseSet2Header,
    LeaseSet2HeaderError, LeaseSet2KeySelectionError, Mapping, SignatureValue,
};

use crate::config::DestinationConfig;
use crate::identity::{
    DESTINATION_LS2_CRYPTO_TYPE, DestinationIdentity, DestinationIdentityError, DestinationPublic,
};
use crate::pool::InboundLeaseSource;

/// Signature domain byte prepended to the LeaseSet2 signature preimage.
pub const LEASE_SET2_SIGNATURE_DOMAIN: u8 = LEASE_SET2_SIGNATURE_DOMAIN_BYTE;

/// A finalized, signed, self-validated local LeaseSet2 together with the
/// non-secret metadata used to decide when it must be replaced.
#[derive(Debug)]
pub struct LocalLeaseSet {
    validated: ValidatedLeaseSet2,
    published_seconds: u32,
    leases: Vec<InboundLeaseSource>,
}

impl LocalLeaseSet {
    /// Borrows the validated LeaseSet2.
    pub const fn validated(&self) -> &ValidatedLeaseSet2 {
        &self.validated
    }

    /// Borrows the signed LeaseSet2 record.
    pub const fn lease_set2(&self) -> &LeaseSet2 {
        self.validated.lease_set2()
    }

    /// Returns the NetDB destination key this LeaseSet2 is stored under.
    pub const fn key(&self) -> DestinationHash {
        self.validated.key()
    }

    /// Returns the `published` timestamp in seconds.
    pub const fn published_seconds(&self) -> u32 {
        self.published_seconds
    }

    /// Returns the record's absolute expiry in seconds.
    pub fn expires_seconds(&self) -> u32 {
        self.validated.lease_set2().expires_seconds()
    }

    /// Returns the pool sources that produced the advertised leases.
    pub fn lease_sources(&self) -> &[InboundLeaseSource] {
        &self.leases
    }

    /// Returns the earliest advertised lease end date in seconds.
    pub fn earliest_lease_expiry_seconds(&self) -> u64 {
        self.leases
            .iter()
            .map(InboundLeaseSource::advertised_expires_seconds)
            .min()
            .unwrap_or(0)
    }
}

/// Reason a local LeaseSet2 must be (re)generated.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeaseSetRotationCause {
    /// The destination has no LeaseSet2 yet and the first usable inbound set
    /// is available.
    InitialGeneration,
    /// The usable inbound tunnel set changed.
    TunnelSetChanged,
    /// The usable inbound tunnel set changed while the earliest advertised
    /// lease was inside the configured rotation margin: the margin-driven
    /// rotation, where the pool's replenishment replaced the tunnel whose
    /// advertised lease was about to die.
    ///
    /// The margin is the rotation **deadline**, not a second
    /// regeneration trigger. A replacement is signed only when the pool's
    /// usable tunnel set actually changed.
    ApproachingExpiry,
}

/// Reason a client-owned destination must request a fresh LeaseSet2 from
/// the I2CP client instead of synthesizing one locally.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClientRefreshCause {
    /// No client-signed LeaseSet2 has been installed yet; the destination
    /// is ready to publish as soon as the client supplies one.
    InitialGeneration,
    /// The previously installed client LeaseSet2 is approaching the
    /// configured rotation margin and must be replaced before its leases
    /// expire.
    ApproachingExpiry,
}

/// Outcome of evaluating the local LeaseSet2 lifecycle against the current
/// usable inbound tunnel set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeaseSetDecision {
    /// The destination has no usable inbound tunnels and is therefore not
    /// publishable. Any previously generated LeaseSet2 must not be treated as
    /// healthy.
    NotPublishable,
    /// The destination is stopping; no new LeaseSet2 may be generated.
    Stopping,
    /// The current LeaseSet2 remains valid; do not regenerate.
    Retain,
    /// A replacement LeaseSet2 is required for the stated reason.
    Regenerate(LeaseSetRotationCause),
    /// The client-owned destination needs a fresh LeaseSet2 from the
    /// I2CP client (router never signs a replacement).
    RequestClientRefresh(ClientRefreshCause),
}

/// Typed LeaseSet2 rotation outcome for the daemon to project
/// into an I2CP `RequestVariableLeaseSet` material. The router never
/// signs the result; the daemon transmits the request to the client and
/// the client supplies the signed Standard LeaseSet2 in return.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LeaseRequest {
    /// Destination identity hash the lease request is bound to.
    pub destination_hash: Hash,
    /// Deterministic ordered lease set the client should include in
    /// its next Standard LeaseSet2. Sourced from the real inbound
    /// tunnel pool, never synthesized.
    pub leases: Vec<LeaseRequestLease>,
    /// Reason the lease set must be refreshed.
    pub cause: ClientRefreshCause,
}

/// One lease entry inside a [`LeaseRequest`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LeaseRequestLease {
    /// Inbound gateway router hash.
    pub gateway: Hash,
    /// Tunnel identifier the gateway must accept delivery on.
    pub tunnel_id: u32,
    /// Absolute lease end-date in seconds.
    pub end_date_seconds: u32,
}

impl From<&InboundLeaseSource> for LeaseRequestLease {
    fn from(source: &InboundLeaseSource) -> Self {
        let end_date_seconds =
            u32::try_from(source.advertised_expires_seconds()).unwrap_or(u32::MAX);
        Self {
            gateway: source.gateway(),
            tunnel_id: source.gateway_receive_tunnel_id(),
            end_date_seconds,
        }
    }
}

/// A finalized client-supplied, validated Standard LeaseSet2 paired with
/// the non-secret metadata used to decide when it must be refreshed.
#[derive(Clone, Debug)]
pub struct ClientOwnedLeaseSet {
    validated: ValidatedLeaseSet2,
    leases: Vec<InboundLeaseSource>,
}

impl ClientOwnedLeaseSet {
    /// Borrows the validated LeaseSet2.
    pub const fn validated(&self) -> &ValidatedLeaseSet2 {
        &self.validated
    }

    /// Borrows the signed LeaseSet2 record.
    pub const fn lease_set2(&self) -> &LeaseSet2 {
        self.validated.lease_set2()
    }

    /// Returns the NetDB destination key this LeaseSet2 is stored under.
    pub const fn key(&self) -> DestinationHash {
        self.validated.key()
    }

    /// Returns the `published` timestamp in seconds.
    pub fn published_seconds(&self) -> u32 {
        self.validated.published_seconds()
    }

    /// Returns the record's absolute expiry timestamp in seconds.
    pub fn expires_seconds(&self) -> u32 {
        self.validated.lease_set2().expires_seconds()
    }

    /// Returns the pool sources that produced the advertised leases.
    pub fn lease_sources(&self) -> &[InboundLeaseSource] {
        &self.leases
    }

    /// Returns the earliest advertised lease end date in seconds.
    pub fn earliest_lease_expiry_seconds(&self) -> u64 {
        self.leases
            .iter()
            .map(InboundLeaseSource::advertised_expires_seconds)
            .min()
            .unwrap_or(0)
    }
}

/// Bounded local LeaseSet2 lifecycle owner.
///
/// The lifecycle never reads a wall clock: callers supply a deterministic
/// `now_seconds`.
///
/// Preserves the router-owned refresh path and adds the
/// `install_external` plus `evaluate_client_refresh` entry points for
/// client-owned destinations. Both share the same `Retain` /
/// `NotPublishable` / `Stopping` semantics; only the regeneration
/// branches differ.
#[derive(Debug)]
pub struct LeaseSetLifecycle {
    config: DestinationConfig,
    current: Option<LocalLeaseSet>,
    client_current: Option<ClientOwnedLeaseSet>,
    last_published_seconds: Option<u32>,
    generations: u32,
    client_generations: u32,
    publication_pending: bool,
    client_refresh_pending: bool,
    stopping: bool,
}

impl LeaseSetLifecycle {
    /// Constructs an empty lifecycle for the supplied destination policy.
    pub const fn new(config: DestinationConfig) -> Self {
        Self {
            config,
            current: None,
            client_current: None,
            last_published_seconds: None,
            generations: 0,
            client_generations: 0,
            publication_pending: false,
            client_refresh_pending: false,
            stopping: false,
        }
    }

    /// Borrows the current router-owned LeaseSet2, when one has been
    /// generated.
    pub const fn current(&self) -> Option<&LocalLeaseSet> {
        self.current.as_ref()
    }

    /// Borrows the current client-owned LeaseSet2, when one has been
    /// installed through [`Self::install_external`].
    pub const fn client_current(&self) -> Option<&ClientOwnedLeaseSet> {
        self.client_current.as_ref()
    }

    /// Number of router-owned LeaseSet2 versions generated so far.
    pub const fn generations(&self) -> u32 {
        self.generations
    }

    /// Number of client-owned LeaseSet2 installations so far.
    pub const fn client_generations(&self) -> u32 {
        self.client_generations
    }

    /// Whether a router-owned publication has been requested and not
    /// yet acknowledged. The network composition layer clears this flag.
    pub const fn publication_pending(&self) -> bool {
        self.publication_pending
    }

    /// Whether a client-owned LeaseSet2 refresh has been requested and
    /// not yet fulfilled by the I2CP client. The daemon
    /// emits an I2CP `RequestVariableLeaseSet` action when this is
    /// set; the request is cleared once the client supplies a fresh
    /// Standard LeaseSet2.
    pub const fn client_refresh_pending(&self) -> bool {
        self.client_refresh_pending
    }

    /// Pops and clears the pending client-refresh request. Returns the
    /// lease material the daemon should ship to the client.
    pub fn take_client_refresh_request(
        &mut self,
        destination_hash: Hash,
        leases: Vec<LeaseRequestLease>,
    ) -> Option<LeaseRequest> {
        if !self.client_refresh_pending {
            return None;
        }
        self.client_refresh_pending = false;
        let cause = self
            .client_current
            .as_ref()
            .map(|_| ClientRefreshCause::ApproachingExpiry)
            .unwrap_or(ClientRefreshCause::InitialGeneration);
        Some(LeaseRequest {
            destination_hash,
            leases,
            cause,
        })
    }

    /// Marks the pending router-owned publication acknowledged.
    pub fn acknowledge_publication(&mut self) {
        self.publication_pending = false;
    }

    /// Marks the pending client-owned refresh acknowledged.
    pub fn acknowledge_client_refresh(&mut self) {
        self.client_refresh_pending = false;
    }

    /// Marks the lifecycle as stopping. No further LeaseSet2 is
    /// generated and every retained record is dropped so a stale
    /// lease set can never be advertised as healthy.
    pub fn begin_stopping(&mut self) {
        self.stopping = true;
        self.publication_pending = false;
        self.client_refresh_pending = false;
        self.current = None;
        self.client_current = None;
    }

    /// Whether the lifecycle is stopping.
    pub const fn is_stopping(&self) -> bool {
        self.stopping
    }

    /// Evaluates whether a replacement LeaseSet2 is required.
    ///
    /// A replacement is generated **only when the pool's usable inbound
    /// tunnel set changed**. Re-signing an unchanged lease set cannot
    /// extend the record: the advertised lease still dies at the same
    /// second, so the floodfill stores a record that is no better than the
    /// one it replaces while the `published` timestamp keeps advancing.
    /// (Live qualification) measured the cost of that rule
    /// in the product: five publications inside 21 s, none of which
    /// advanced the oldest advertised lease, followed by a hard
    /// `LeaseAlreadyExpired` rejection once `published` reached the lease
    /// end — which propagated as a service-fatal error and tore down the
    /// `ssu2-router` service mid-stream.
    ///
    /// The approaching-expiry margin therefore no longer triggers a
    /// regeneration of its own. It is the **deadline** the pool's
    /// replenishment works against: the margin-aware replenishment
    /// replaces the tunnel whose advertised lease is inside the window
    /// while that tunnel is still alive, the changed tunnel set is what
    /// this evaluation observes, and the rotation follows.
    pub fn evaluate(&self, leases: &[InboundLeaseSource], now_seconds: u64) -> LeaseSetDecision {
        if self.stopping {
            return LeaseSetDecision::Stopping;
        }
        if leases.len() < usize::from(self.config.minimum_usable_inbound()) {
            return LeaseSetDecision::NotPublishable;
        }
        let Some(current) = self.current.as_ref() else {
            return LeaseSetDecision::Regenerate(LeaseSetRotationCause::InitialGeneration);
        };
        if current.leases.as_slice() != leases {
            // The usable inbound set changed: this is the rotation. A
            // change that lands inside the rotation window is the
            // margin-driven rotation — the replacement the pool built for
            // the approaching expiry. Any other change is an ordinary
            // tunnel set change (a tunnel failed or was withdrawn).
            let rotation_margin = u64::from(self.config.lease_rotation_margin_seconds());
            if current
                .earliest_lease_expiry_seconds()
                .saturating_sub(rotation_margin)
                <= now_seconds
            {
                return LeaseSetDecision::Regenerate(LeaseSetRotationCause::ApproachingExpiry);
            }
            return LeaseSetDecision::Regenerate(LeaseSetRotationCause::TunnelSetChanged);
        }
        LeaseSetDecision::Retain
    }

    /// Evaluates whether the client-owned destination needs to ask the
    /// I2CP client for a fresh Standard LeaseSet2. The router never
    /// signs a replacement; it only signals the refresh cause through
    /// [`LeaseSetDecision::RequestClientRefresh`].
    pub fn evaluate_client_refresh(
        &self,
        leases: &[InboundLeaseSource],
        now_seconds: u64,
    ) -> LeaseSetDecision {
        if self.stopping {
            return LeaseSetDecision::Stopping;
        }
        if leases.len() < usize::from(self.config.minimum_usable_inbound()) {
            return LeaseSetDecision::NotPublishable;
        }
        let Some(current) = self.client_current.as_ref() else {
            return LeaseSetDecision::RequestClientRefresh(ClientRefreshCause::InitialGeneration);
        };
        let rotation_margin = u64::from(self.config.lease_rotation_margin_seconds());
        if current
            .earliest_lease_expiry_seconds()
            .saturating_sub(rotation_margin)
            <= now_seconds
        {
            return LeaseSetDecision::RequestClientRefresh(ClientRefreshCause::ApproachingExpiry);
        }
        LeaseSetDecision::Retain
    }

    /// Evaluates and, when required, generates a replacement LeaseSet2.
    ///
    /// Returns the decision that was acted upon. A `NotPublishable` decision
    /// clears any retained record.
    pub fn refresh(
        &mut self,
        identity: &DestinationIdentity,
        leases: &[InboundLeaseSource],
        now_seconds: u64,
    ) -> Result<LeaseSetDecision, LeaseSetError> {
        let decision = self.evaluate(leases, now_seconds);
        match decision {
            LeaseSetDecision::Stopping => {}
            LeaseSetDecision::NotPublishable => {
                self.current = None;
                self.publication_pending = false;
            }
            LeaseSetDecision::Retain => {}
            LeaseSetDecision::Regenerate(_) => {
                let generated = self.generate(identity, leases, now_seconds)?;
                self.current = Some(generated);
                self.publication_pending = true;
                self.generations = self.generations.saturating_add(1);
            }
            // The router-owned refresh path never produces a
            // client-owned refresh decision.
            LeaseSetDecision::RequestClientRefresh(_) => {}
        }
        Ok(decision)
    }

    /// Refreshes a client-owned lifecycle: never signs a replacement,
    /// only records whether the next I2CP-supplied LeaseSet2 should be
    /// requested. The decision must be paired with a daemon
    /// action; the router does not synthesize replacement material.
    pub fn refresh_client(
        &mut self,
        leases: &[InboundLeaseSource],
        now_seconds: u64,
    ) -> LeaseSetDecision {
        let decision = self.evaluate_client_refresh(leases, now_seconds);
        match decision {
            LeaseSetDecision::Stopping => {}
            LeaseSetDecision::NotPublishable => {
                self.client_current = None;
                self.client_refresh_pending = false;
            }
            LeaseSetDecision::Retain => {}
            LeaseSetDecision::RequestClientRefresh(_) => {
                self.client_refresh_pending = true;
            }
            // The client-owned refresh path never produces a
            // router-owned regeneration decision.
            LeaseSetDecision::Regenerate(_) => {}
        }
        decision
    }

    /// Atomically validates, stores, and stages publication for a
    /// client-supplied Standard LeaseSet2.
    ///
    /// The supplied record is validated through
    /// [`ValidatedLeaseSet2::from_lease_set2`] against the destination
    /// hash and the supplied lease set. Validation succeeds only when:
    ///
    /// - the structural decoder accepted the bytes;
    /// - the LeaseSet2 is a supported `type 3` Standard LeaseSet2;
    /// - the signature verifies against the contained destination's
    ///   signing public key;
    /// - every advertised lease belongs to the supplied
    ///   [`InboundLeaseSource`] set;
    /// - no lease is expired, lives longer than the configured
    ///   rotation horizon, or duplicates another lease in the same
    ///   record;
    /// - the encryption public key matches the supplied decryption
    ///   capability's public key.
    ///
    /// On success the validated record is installed as the current
    /// client-owned lease set and the publication lifecycle is reset;
    /// on failure no state is mutated.
    pub fn install_external(
        &mut self,
        destination: &DestinationPublic,
        lease_set2: LeaseSet2,
        leases: &[InboundLeaseSource],
        decryption_capability_static_public: &[u8; i2pr_crypto::X25519_KEY_LENGTH],
        now_seconds: u64,
    ) -> Result<(), LeaseSetError> {
        if self.stopping {
            return Err(LeaseSetError::InstallWhileStopping);
        }
        if leases.len() < usize::from(self.config.minimum_usable_inbound()) {
            return Err(LeaseSetError::NoUsableInboundTunnels);
        }
        let published_seconds = lease_set2.published_seconds();
        let expires_seconds = lease_set2.expires_seconds();
        let now_32 = u32::try_from(now_seconds).map_err(|_| LeaseSetError::TimestampOverflow)?;
        if expires_seconds <= now_32 {
            return Err(LeaseSetError::ExpiredLeaseSet2 {
                expires_seconds,
                now_seconds: now_32,
            });
        }
        let advertised = lease_set2.leases();
        if advertised.is_empty() {
            return Err(LeaseSetError::LeaseSet2MissingLeases);
        }
        // Every advertised lease must be one we currently own; foreign
        // or unknown leases are refused.
        let mut matched: Vec<InboundLeaseSource> = Vec::with_capacity(advertised.len());
        for lease in advertised {
            if lease.end_date().as_seconds() <= published_seconds {
                return Err(LeaseSetError::ExpiredLeaseSet2Lease {
                    lease_end_seconds: lease.end_date().as_seconds(),
                    published_seconds,
                });
            }
            if lease.end_date().as_seconds() > expires_seconds {
                return Err(LeaseSetError::LeaseOutlivesExpiration {
                    lease_end_seconds: lease.end_date().as_seconds(),
                    expires_seconds,
                });
            }
            let source = leases
                .iter()
                .find(|source| {
                    source.gateway() == lease.tunnel_gateway()
                        && source.gateway_receive_tunnel_id() == lease.tunnel_id()
                })
                .copied()
                .ok_or(LeaseSetError::ForeignLease {
                    gateway: lease.tunnel_gateway(),
                    tunnel_id: lease.tunnel_id(),
                })?;
            if matched
                .iter()
                .any(|existing| existing.slot() == source.slot())
            {
                return Err(LeaseSetError::DuplicateLease {
                    gateway: source.gateway(),
                    tunnel_id: source.gateway_receive_tunnel_id(),
                });
            }
            matched.push(source);
        }
        // Type 4 and type 6 both use the destination's X25519 static
        // key. The current capability owns one static secret, so every
        // supported advertised key must match it, not only the preferred one.
        lease_set2
            .usable_x25519_key()
            .map_err(map_key_selection_error)?;
        for key in lease_set2.encryption_keys() {
            match key.key_type() {
                CryptoKeyType::X25519 | CryptoKeyType::MlKem768X25519 => {
                    if key.as_bytes() != decryption_capability_static_public {
                        return Err(LeaseSetError::DecryptionKeyMismatch);
                    }
                }
                other => {
                    return Err(LeaseSetError::UnsupportedEncryptionKeyType {
                        key_type: other.code(),
                    });
                }
            }
        }
        // Validate against the contained destination hash.
        let expected_key = destination.id().as_netdb_key();
        let context = LeaseSet2ValidationContext::new(now_32);
        let validated =
            ValidatedLeaseSet2::from_lease_set2(lease_set2, Some(expected_key), context)
                .map_err(LeaseSetError::SelfValidation)?;
        self.client_current = Some(ClientOwnedLeaseSet {
            validated,
            leases: matched,
        });
        self.client_generations = self.client_generations.saturating_add(1);
        self.client_refresh_pending = false;
        Ok(())
    }

    /// Releases the client-owned lease set without touching the
    /// router-owned one. Idempotent.
    pub fn release_client(&mut self) {
        self.client_current = None;
        self.client_refresh_pending = false;
    }

    fn generate(
        &mut self,
        identity: &DestinationIdentity,
        leases: &[InboundLeaseSource],
        now_seconds: u64,
    ) -> Result<LocalLeaseSet, LeaseSetError> {
        if leases.is_empty() {
            return Err(LeaseSetError::NoUsableInboundTunnels);
        }
        let now = u32::try_from(now_seconds).map_err(|_| LeaseSetError::TimestampOverflow)?;
        // `Published` has one-second resolution, so a replacement
        // generated inside the same second must still advance or NetDB
        // replacement would be refused.
        let published = match self.last_published_seconds {
            Some(previous) if previous >= now => previous
                .checked_add(1)
                .ok_or(LeaseSetError::TimestampOverflow)?,
            _ => now,
        };
        let signed = build_signed_lease_set2(identity, leases, published)?;
        let expected = identity.id().as_netdb_key();
        let context = LeaseSet2ValidationContext::new(now);
        let validated = ValidatedLeaseSet2::from_lease_set2(signed, Some(expected), context)?;
        self.last_published_seconds = Some(published);
        Ok(LocalLeaseSet {
            validated,
            published_seconds: published,
            leases: leases.to_vec(),
        })
    }
}

fn ls2_publication_encryption_keys(
    identity: &DestinationIdentity,
    hybrid: bool,
) -> Result<Vec<LeaseSet2EncryptionKey>, LeaseSetError> {
    let static_public = identity.static_public_bytes().to_vec();
    if hybrid {
        // Publish ML-KEM-768 (type 6) then classical X25519 (type 4).
        // Both entries are the destination's existing 32-byte static
        // public key. The identity certificate stays type 4.
        Ok(vec![
            LeaseSet2EncryptionKey::new(CryptoKeyType::MlKem768X25519, static_public.clone())
                .map_err(|_| LeaseSetError::EmptyEncryptionKey)?,
            LeaseSet2EncryptionKey::new(DESTINATION_LS2_CRYPTO_TYPE, static_public)
                .map_err(|_| LeaseSetError::EmptyEncryptionKey)?,
        ])
    } else {
        Ok(vec![
            LeaseSet2EncryptionKey::new(DESTINATION_LS2_CRYPTO_TYPE, static_public)
                .map_err(|_| LeaseSetError::EmptyEncryptionKey)?,
        ])
    }
}

/// Builds and signs a canonical Standard LeaseSet2 for the supplied
/// destination and inbound lease sources.
///
/// The advertised expiry offset is derived from the latest advertised lease so
/// the record never outlives the destination's own tunnels.
pub fn build_signed_lease_set2(
    identity: &DestinationIdentity,
    leases: &[InboundLeaseSource],
    published_seconds: u32,
) -> Result<LeaseSet2, LeaseSetError> {
    if leases.is_empty() {
        return Err(LeaseSetError::NoUsableInboundTunnels);
    }
    let mut lease2 = Vec::with_capacity(leases.len());
    let mut latest_expiry = published_seconds;
    for source in leases {
        let end = u32::try_from(source.advertised_expires_seconds())
            .map_err(|_| LeaseSetError::TimestampOverflow)?;
        if end <= published_seconds {
            return Err(LeaseSetError::LeaseAlreadyExpired {
                published_seconds,
                lease_end_seconds: end,
            });
        }
        if source.advertised_expires_seconds() > source.tunnel_expires_seconds() {
            return Err(LeaseSetError::LeaseOutlivesTunnel {
                lease_end_seconds: source.advertised_expires_seconds(),
                tunnel_end_seconds: source.tunnel_expires_seconds(),
            });
        }
        latest_expiry = latest_expiry.max(end);
        lease2.push(Lease2::new(
            source.gateway(),
            source.gateway_receive_tunnel_id(),
            Date32::from_seconds(end),
        ));
    }
    let offset = u16::try_from(latest_expiry.saturating_sub(published_seconds))
        .map_err(|_| LeaseSetError::ExpirationOffsetOverflow)?;
    let encryption_keys = ls2_publication_encryption_keys(identity, true)?;
    let placeholder = SignatureValue::new(
        i2pr_crypto::ROUTER_SIGNING_KEY_TYPE,
        vec![0_u8; i2pr_crypto::SIGNATURE_LENGTH],
    )?;
    let header = LeaseSet2Header::new(
        identity.destination().clone(),
        published_seconds,
        offset,
        LeaseSet2Flags::from_raw(0),
    )?;
    let unsigned = LeaseSet2::new(
        header,
        Mapping::empty(),
        encryption_keys.clone(),
        lease2.clone(),
        placeholder,
    )?;
    let signature = identity.sign(&unsigned.signature_preimage())?;
    let header = LeaseSet2Header::new(
        identity.destination().clone(),
        published_seconds,
        offset,
        LeaseSet2Flags::from_raw(0),
    )?;
    Ok(LeaseSet2::new(
        header,
        Mapping::empty(),
        encryption_keys,
        lease2,
        signature,
    )?)
}

/// Builds and signs a classical (X25519-only) LeaseSet2 for deterministic
/// tests that exercise legacy single-cell garlic trajectories.
pub fn build_signed_lease_set2_classical(
    identity: &DestinationIdentity,
    leases: &[InboundLeaseSource],
    published_seconds: u32,
) -> Result<LeaseSet2, LeaseSetError> {
    if leases.is_empty() {
        return Err(LeaseSetError::NoUsableInboundTunnels);
    }
    let mut lease2 = Vec::with_capacity(leases.len());
    let mut latest_expiry = published_seconds;
    for source in leases {
        let end = u32::try_from(source.advertised_expires_seconds())
            .map_err(|_| LeaseSetError::TimestampOverflow)?;
        if end <= published_seconds {
            return Err(LeaseSetError::LeaseAlreadyExpired {
                published_seconds,
                lease_end_seconds: end,
            });
        }
        if source.advertised_expires_seconds() > source.tunnel_expires_seconds() {
            return Err(LeaseSetError::LeaseOutlivesTunnel {
                lease_end_seconds: source.advertised_expires_seconds(),
                tunnel_end_seconds: source.tunnel_expires_seconds(),
            });
        }
        latest_expiry = latest_expiry.max(end);
        lease2.push(Lease2::new(
            source.gateway(),
            source.gateway_receive_tunnel_id(),
            Date32::from_seconds(end),
        ));
    }
    let offset = u16::try_from(latest_expiry.saturating_sub(published_seconds))
        .map_err(|_| LeaseSetError::ExpirationOffsetOverflow)?;
    let encryption_keys = ls2_publication_encryption_keys(identity, false)?;
    let placeholder = SignatureValue::new(
        i2pr_crypto::ROUTER_SIGNING_KEY_TYPE,
        vec![0_u8; i2pr_crypto::SIGNATURE_LENGTH],
    )?;
    let header = LeaseSet2Header::new(
        identity.destination().clone(),
        published_seconds,
        offset,
        LeaseSet2Flags::from_raw(0),
    )?;
    let unsigned = LeaseSet2::new(
        header,
        Mapping::empty(),
        encryption_keys.clone(),
        lease2.clone(),
        placeholder,
    )?;
    let signature = identity.sign(&unsigned.signature_preimage())?;
    let header = LeaseSet2Header::new(
        identity.destination().clone(),
        published_seconds,
        offset,
        LeaseSet2Flags::from_raw(0),
    )?;
    Ok(LeaseSet2::new(
        header,
        Mapping::empty(),
        encryption_keys,
        lease2,
        signature,
    )?)
}

/// Typed local LeaseSet2 construction failures.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LeaseSetError {
    /// No usable inbound tunnel is available, so no lease can be advertised.
    #[error("destination has no usable inbound tunnels")]
    NoUsableInboundTunnels,
    /// A supplied lease had already expired relative to the published time.
    #[error("lease end {lease_end_seconds} is not after published {published_seconds}")]
    LeaseAlreadyExpired {
        /// The record's published timestamp.
        published_seconds: u32,
        /// The rejected lease end date.
        lease_end_seconds: u32,
    },
    /// A supplied lease would outlive its tunnel.
    #[error("lease end {lease_end_seconds} outlives tunnel end {tunnel_end_seconds}")]
    LeaseOutlivesTunnel {
        /// The rejected lease end date.
        lease_end_seconds: u64,
        /// The tunnel's real usability deadline.
        tunnel_end_seconds: u64,
    },
    /// A timestamp did not fit the LeaseSet2 32-bit second field.
    #[error("lease set timestamp does not fit the 32-bit seconds field")]
    TimestampOverflow,
    /// The derived expiration offset did not fit the 16-bit field.
    #[error("lease set expiration offset does not fit the 16-bit field")]
    ExpirationOffsetOverflow,
    /// The destination static X25519 public key was empty.
    #[error("destination static encryption key was empty")]
    EmptyEncryptionKey,
    /// The LeaseSet2 header rejected the published/expires pair.
    #[error("lease set header rejected: {0}")]
    Header(#[from] LeaseSet2HeaderError),
    /// The LeaseSet2 structure was rejected.
    #[error("lease set structure rejected: {0}")]
    Build(#[from] LeaseSet2BuildError),
    /// A common-structure codec rejected the record.
    #[error("lease set codec rejected: {0}")]
    Codec(#[from] CodecError),
    /// The destination signing operation failed.
    #[error("destination signing failed: {0}")]
    Identity(#[from] DestinationIdentityError),
    /// The finalized record failed the same validation used for received
    /// LeaseSet2 entries.
    #[error("local lease set failed self-validation: {0}")]
    SelfValidation(#[from] LeaseSet2ValidationError),
    /// The destination lifecycle is stopping; no further install is
    /// accepted.
    #[error("cannot install LeaseSet2 while destination is stopping")]
    InstallWhileStopping,
    /// The supplied Standard LeaseSet2 has no usable inbound leases.
    #[error("client-supplied LeaseSet2 carries no leases")]
    LeaseSet2MissingLeases,
    /// A lease inside the supplied Standard LeaseSet2 has expired
    /// relative to the record's published timestamp.
    #[error("LeaseSet2 lease end {lease_end_seconds} is not after published {published_seconds}")]
    ExpiredLeaseSet2Lease {
        /// The lease end date inside the record.
        lease_end_seconds: u32,
        /// The record's published timestamp.
        published_seconds: u32,
    },
    /// A lease inside the supplied Standard LeaseSet2 outlives the
    /// record's `expires` field.
    #[error("LeaseSet2 lease end {lease_end_seconds} outlives record expires {expires_seconds}")]
    LeaseOutlivesExpiration {
        /// The lease end date.
        lease_end_seconds: u32,
        /// The record's absolute expires timestamp.
        expires_seconds: u32,
    },
    /// A lease inside the supplied Standard LeaseSet2 is foreign to
    /// the destination's inbound pool.
    #[error(
        "LeaseSet2 advertised lease not owned by destination runtime (gateway {gateway:?}, tunnel {tunnel_id})"
    )]
    ForeignLease {
        /// Foreign gateway router hash.
        gateway: Hash,
        /// Foreign tunnel identifier.
        tunnel_id: u32,
    },
    /// Two leases inside the supplied Standard LeaseSet2 advertise
    /// the same (gateway, tunnel id).
    #[error("LeaseSet2 advertises duplicate lease (gateway {gateway:?}, tunnel {tunnel_id})")]
    DuplicateLease {
        /// Duplicate gateway router hash.
        gateway: Hash,
        /// Duplicate tunnel identifier.
        tunnel_id: u32,
    },
    /// The supplied Standard LeaseSet2 carries an unsupported
    /// encryption public-key type. M9 only accepts X25519 / type 4.
    #[error("LeaseSet2 encryption key type {key_type} is unsupported by M9")]
    UnsupportedEncryptionKeyType {
        /// Numeric encryption key type code.
        key_type: u16,
    },
    /// The supplied Standard LeaseSet2's encryption public key does not
    /// match the supplied inbound decryption capability's public key.
    #[error("LeaseSet2 encryption public key does not match supplied decryption capability")]
    DecryptionKeyMismatch,
    /// The supplied Standard LeaseSet2 has already expired relative to
    /// the supplied deterministic clock.
    #[error("LeaseSet2 already expired at {expires_seconds} vs now {now_seconds}")]
    ExpiredLeaseSet2 {
        /// The record's absolute expires timestamp.
        expires_seconds: u32,
        /// Current deterministic clock reading.
        now_seconds: u32,
    },
}

/// Non-secret summary of the local LeaseSet2 state, suitable for a handle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LeaseSetSummary {
    /// Whether a signed, self-validated LeaseSet2 is currently held.
    pub present: bool,
    /// Number of advertised leases in the current record.
    pub lease_count: usize,
    /// The current record's published timestamp.
    pub published_seconds: Option<u32>,
    /// The current record's absolute expiry.
    pub expires_seconds: Option<u32>,
    /// Number of generated versions.
    pub generations: u32,
    /// Whether a publication is pending.
    pub publication_pending: bool,
}

impl LeaseSetSummary {
    pub(crate) fn from_lifecycle(
        lifecycle: &LeaseSetLifecycle,
        ownership: crate::identity::DestinationOwnership,
    ) -> Self {
        match ownership {
            crate::identity::DestinationOwnership::RouterOwned => match lifecycle.current() {
                Some(current) => Self {
                    present: true,
                    lease_count: current.lease_sources().len(),
                    published_seconds: Some(current.published_seconds()),
                    expires_seconds: Some(current.expires_seconds()),
                    generations: lifecycle.generations(),
                    publication_pending: lifecycle.publication_pending(),
                },
                None => Self {
                    present: false,
                    lease_count: 0,
                    published_seconds: None,
                    expires_seconds: None,
                    generations: lifecycle.generations(),
                    publication_pending: lifecycle.publication_pending(),
                },
            },
            crate::identity::DestinationOwnership::ClientOwned => {
                match lifecycle.client_current() {
                    Some(current) => Self {
                        present: true,
                        lease_count: current.lease_sources().len(),
                        published_seconds: Some(current.published_seconds()),
                        expires_seconds: Some(current.expires_seconds()),
                        generations: lifecycle.client_generations(),
                        publication_pending: lifecycle.client_refresh_pending(),
                    },
                    None => Self {
                        present: false,
                        lease_count: 0,
                        published_seconds: None,
                        expires_seconds: None,
                        generations: lifecycle.client_generations(),
                        publication_pending: lifecycle.client_refresh_pending(),
                    },
                }
            }
        }
    }
}

impl fmt::Display for LeaseSetSummary {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "lease-set present={} leases={} generations={}",
            self.present, self.lease_count, self.generations
        )
    }
}

/// Returns the SHA-256 hash of the encoded LeaseSet2 record, for diagnostics.
pub fn encoded_hash(record: &LeaseSet2) -> Result<Hash, CodecError> {
    let encoded = record.encode_to_vec(i2pr_proto::MAX_LEASE_SET2_BYTES)?;
    Ok(i2pr_crypto::sha256(&encoded))
}

fn map_key_selection_error(error: LeaseSet2KeySelectionError) -> LeaseSetError {
    match error {
        LeaseSet2KeySelectionError::NoKeys => {
            LeaseSetError::UnsupportedEncryptionKeyType { key_type: 0 }
        }
        LeaseSet2KeySelectionError::DuplicateX25519
        | LeaseSet2KeySelectionError::DuplicateMlKem768 => {
            LeaseSetError::UnsupportedEncryptionKeyType { key_type: 4 }
        }
        LeaseSet2KeySelectionError::X25519NotFound => {
            LeaseSetError::UnsupportedEncryptionKeyType { key_type: 0 }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DestinationConfig;
    use crate::identity::DestinationIdentity;
    use crate::pool::DestinationTunnelPool;
    use crate::testing::{established_inbound, established_outbound};
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    fn identity(seed: u64) -> DestinationIdentity {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        DestinationIdentity::generate(&mut rng).expect("identity")
    }

    fn pool_with_inbound(seeds: &[u64], now: u64) -> DestinationTunnelPool {
        let mut pool = DestinationTunnelPool::new(DestinationConfig::balanced()).expect("pool");
        for seed in seeds {
            pool.register_inbound(
                established_inbound(*seed).expect("established material"),
                now,
            )
            .expect("inbound");
        }
        pool.register_outbound(
            established_outbound(9_000).expect("established material"),
            now,
        )
        .expect("outbound");
        pool
    }

    #[test]
    fn first_usable_inbound_set_generates_and_self_validates_ls2() {
        let identity = identity(101);
        let pool = pool_with_inbound(&[1], 1_000);
        let leases = pool.inbound_lease_sources(1_000);
        let mut lifecycle = LeaseSetLifecycle::new(DestinationConfig::balanced());
        let decision = lifecycle
            .refresh(&identity, &leases, 1_000)
            .expect("refresh");
        assert_eq!(
            decision,
            LeaseSetDecision::Regenerate(LeaseSetRotationCause::InitialGeneration)
        );
        let current = lifecycle.current().expect("record");
        assert_eq!(current.key(), identity.id().as_netdb_key());
        assert_eq!(current.lease_set2().leases().len(), 1);
        assert_eq!(
            current.lease_set2().leases()[0].tunnel_gateway(),
            leases[0].gateway()
        );
        assert_eq!(
            current.lease_set2().leases()[0].tunnel_id(),
            leases[0].gateway_receive_tunnel_id()
        );
        let key = current
            .lease_set2()
            .usable_x25519_key()
            .expect("x25519 key");
        assert_eq!(key.as_bytes(), &identity.static_public_bytes()[..]);
        assert_eq!(key.key_type().code(), 6);
        i2pr_crypto::verify_lease_set2(current.lease_set2()).expect("signature verifies");
        assert!(lifecycle.publication_pending());
    }

    #[test]
    fn plan223_ls2_remains_ecies_while_destination_is_legacy() {
        // Generated Destination is ElGamal/type-0/256 while
        // Standard LS2 (DatabaseStore type 3) stays exactly one
        // X25519/type-4/32 key sourced from the static secret, never from
        // the Destination field.
        let identity = identity(223);
        assert_eq!(
            identity.destination().public_key().key_type(),
            crate::identity::DESTINATION_IDENTITY_LEGACY_CRYPTO_TYPE
        );
        assert_eq!(identity.destination().public_key().as_bytes().len(), 256);
        let pool = pool_with_inbound(&[7], 2_000);
        let leases = pool.inbound_lease_sources(2_000);
        let signed = build_signed_lease_set2(&identity, &leases, 2_000).expect("ls2");
        assert_eq!(i2pr_proto::LEASE_SET2_DATABASE_STORE_TYPE, 0x03);
        assert_eq!(signed.encryption_keys().len(), 2);
        assert_eq!(signed.encryption_keys()[0].key_type().code(), 6);
        assert_eq!(
            signed.encryption_keys()[1].key_type(),
            crate::identity::DESTINATION_LS2_CRYPTO_TYPE
        );
        assert_eq!(signed.encryption_keys()[1].key_type().code(), 4);
        assert_eq!(
            signed.encryption_keys()[0].as_bytes(),
            &identity.static_public_bytes()[..]
        );
        assert_eq!(
            signed.encryption_keys()[1].as_bytes(),
            &identity.static_public_bytes()[..]
        );
        assert_eq!(
            signed
                .usable_x25519_key()
                .expect("hybrid preferred")
                .key_type()
                .code(),
            6
        );
        i2pr_crypto::verify_lease_set2(&signed).expect("signature verifies");
    }

    #[test]
    fn same_state_does_not_regenerate() {
        let identity = identity(102);
        let pool = pool_with_inbound(&[2], 1_000);
        let leases = pool.inbound_lease_sources(1_000);
        let mut lifecycle = LeaseSetLifecycle::new(DestinationConfig::balanced());
        lifecycle
            .refresh(&identity, &leases, 1_000)
            .expect("initial");
        for _ in 0..8 {
            assert_eq!(
                lifecycle
                    .refresh(&identity, &leases, 1_001)
                    .expect("refresh"),
                LeaseSetDecision::Retain
            );
        }
        assert_eq!(lifecycle.generations(), 1);
    }

    #[test]
    fn replacement_has_monotonic_published_time() {
        let identity = identity(103);
        let first_pool = pool_with_inbound(&[3], 1_000);
        let second_pool = pool_with_inbound(&[4], 1_000);
        let mut lifecycle = LeaseSetLifecycle::new(DestinationConfig::balanced());
        lifecycle
            .refresh(&identity, &first_pool.inbound_lease_sources(1_000), 1_000)
            .expect("initial");
        let first_published = lifecycle.current().expect("record").published_seconds();
        // Same second, changed tunnel set: `published` must still advance.
        let decision = lifecycle
            .refresh(&identity, &second_pool.inbound_lease_sources(1_000), 1_000)
            .expect("replacement");
        assert_eq!(
            decision,
            LeaseSetDecision::Regenerate(LeaseSetRotationCause::TunnelSetChanged)
        );
        let second_published = lifecycle.current().expect("record").published_seconds();
        assert!(second_published > first_published);
        assert_eq!(lifecycle.generations(), 2);
    }

    #[test]
    fn approaching_expiry_does_not_resign_an_unchanged_lease_set() {
        // Regression. The approaching-expiry margin is the
        // rotation *deadline*, not a second regeneration trigger: a
        // replacement is signed only when the pool's usable tunnel set
        // actually changed. Re-signing the same expiring lease set
        // cannot extend the record, and the live qualification measured
        // the cost: five publications inside 21 s that advanced
        // `published` without advancing the oldest advertised lease,
        // followed by a hard `LeaseAlreadyExpired` rejection once
        // `published` reached the lease end.
        let identity = identity(104);
        let pool = pool_with_inbound(&[5], 0);
        let leases = pool.inbound_lease_sources(0);
        let mut lifecycle = LeaseSetLifecycle::new(DestinationConfig::balanced());
        lifecycle.refresh(&identity, &leases, 0).expect("initial");
        let earliest = lifecycle
            .current()
            .expect("record")
            .earliest_lease_expiry_seconds();
        let margin = u64::from(DestinationConfig::balanced().lease_rotation_margin_seconds());
        assert_eq!(
            lifecycle.evaluate(&leases, earliest - margin - 1),
            LeaseSetDecision::Retain
        );
        assert_eq!(
            lifecycle.evaluate(&leases, earliest - margin),
            LeaseSetDecision::Retain,
            "an unchanged lease set is retained inside the rotation window"
        );
        assert_eq!(
            lifecycle.evaluate(&leases, earliest),
            LeaseSetDecision::Retain,
            "an unchanged lease set is retained past the rotation window"
        );
        assert_eq!(
            lifecycle.generations(),
            1,
            "the retained record is not re-signed"
        );
    }

    #[test]
    fn the_pool_replacement_inside_the_rotation_window_is_the_margin_rotation() {
        // The margin-driven rotation is the *changed* tunnel
        // set that lands inside the rotation window — the replacement the
        // pool built for the approaching expiry.
        let identity = identity(124);
        let first = pool_with_inbound(&[5], 0);
        let first_leases = first.inbound_lease_sources(0);
        let mut lifecycle = LeaseSetLifecycle::new(DestinationConfig::balanced());
        lifecycle
            .refresh(&identity, &first_leases, 0)
            .expect("initial");
        let earliest = lifecycle
            .current()
            .expect("record")
            .earliest_lease_expiry_seconds();
        let margin = u64::from(DestinationConfig::balanced().lease_rotation_margin_seconds());
        let inside = earliest - margin + 1;

        // A replacement tunnel arrives while the rotation window is open.
        let mut second = pool_with_inbound(&[6], inside);
        second
            .register_inbound(
                established_inbound(5).expect("established material"),
                inside,
            )
            .expect("second inbound");
        let second_leases = second.inbound_lease_sources(inside);
        assert_ne!(first_leases, second_leases, "the tunnel set changed");
        assert_eq!(
            lifecycle.evaluate(&second_leases, inside),
            LeaseSetDecision::Regenerate(LeaseSetRotationCause::ApproachingExpiry)
        );
        let decision = lifecycle
            .refresh(&identity, &second_leases, inside)
            .expect("margin rotation");
        assert_eq!(
            decision,
            LeaseSetDecision::Regenerate(LeaseSetRotationCause::ApproachingExpiry)
        );
        let current = lifecycle.current().expect("record");
        assert!(
            current.published_seconds() > 0,
            "the replacement advances `published`"
        );
        assert!(
            current.earliest_lease_expiry_seconds() > earliest,
            "the replacement advances the oldest advertised lease"
        );
    }

    #[test]
    fn a_rotation_never_signs_a_record_whose_lease_cannot_outlive_published() {
        // Regression: the live qualification's fatal error
        // was `lease end N is not after published N`. A rotation that
        // carries a lease which cannot outlive the record's own
        // `published` timestamp is rejected by the builder, and the
        // rejection used to propagate as a service-fatal error. The
        // lifecycle must not sign such a record in the first place.
        let identity = identity(125);
        let pool = pool_with_inbound(&[5], 0);
        let leases = pool.inbound_lease_sources(0);
        let mut lifecycle = LeaseSetLifecycle::new(DestinationConfig::balanced());
        lifecycle.refresh(&identity, &leases, 0).expect("initial");
        let earliest = lifecycle
            .current()
            .expect("record")
            .earliest_lease_expiry_seconds();
        // A lease set whose only lease ends exactly at the prospective
        // `published` second cannot be signed.
        let expiring = vec![InboundLeaseSource::from_parts(
            i2pr_tunnel::pool::TunnelSlot::from_raw(1),
            Hash::from_bytes([7u8; 32]),
            11,
            earliest,
            earliest,
        )];
        let error = lifecycle
            .refresh(&identity, &expiring, earliest)
            .expect_err("the builder rejects the record");
        assert!(
            matches!(error, LeaseSetError::LeaseAlreadyExpired { .. }),
            "the builder rejects a lease that cannot outlive `published`"
        );
    }

    #[test]
    fn zero_usable_inbound_tunnels_is_not_publishable() {
        let identity = identity(105);
        let mut lifecycle = LeaseSetLifecycle::new(DestinationConfig::balanced());
        assert_eq!(
            lifecycle.refresh(&identity, &[], 1_000).expect("refresh"),
            LeaseSetDecision::NotPublishable
        );
        assert!(lifecycle.current().is_none());
        let pool = pool_with_inbound(&[6], 1_000);
        lifecycle
            .refresh(&identity, &pool.inbound_lease_sources(1_000), 1_000)
            .expect("initial");
        assert!(lifecycle.current().is_some());
        // Losing every tunnel clears the retained record; a stale lease set is
        // never advertised as healthy.
        assert_eq!(
            lifecycle.refresh(&identity, &[], 1_100).expect("refresh"),
            LeaseSetDecision::NotPublishable
        );
        assert!(lifecycle.current().is_none());
        assert!(!lifecycle.publication_pending());
    }

    #[test]
    fn stopping_lifecycle_never_generates() {
        let identity = identity(106);
        let pool = pool_with_inbound(&[7], 1_000);
        let leases = pool.inbound_lease_sources(1_000);
        let mut lifecycle = LeaseSetLifecycle::new(DestinationConfig::balanced());
        lifecycle
            .refresh(&identity, &leases, 1_000)
            .expect("initial");
        lifecycle.begin_stopping();
        assert!(lifecycle.current().is_none());
        assert_eq!(
            lifecycle.refresh(&identity, &leases, 1_001).expect("stop"),
            LeaseSetDecision::Stopping
        );
        assert!(lifecycle.current().is_none());
        assert_eq!(lifecycle.generations(), 1);
    }

    #[test]
    fn expired_lease_is_rejected_by_the_builder() {
        let identity = identity(107);
        let pool = pool_with_inbound(&[8], 0);
        let leases = pool.inbound_lease_sources(0);
        let end = u32::try_from(leases[0].advertised_expires_seconds()).expect("fits");
        let error = build_signed_lease_set2(&identity, &leases, end).expect_err("rejected");
        assert!(matches!(error, LeaseSetError::LeaseAlreadyExpired { .. }));
    }

    #[test]
    fn signature_preimage_uses_the_lease_set2_domain_byte() {
        let identity = identity(108);
        let pool = pool_with_inbound(&[9], 1_000);
        let record = build_signed_lease_set2(&identity, &pool.inbound_lease_sources(1_000), 1_000)
            .expect("record");
        let preimage = record.signature_preimage();
        assert_eq!(preimage[0], LEASE_SET2_SIGNATURE_DOMAIN);
        assert_eq!(&preimage[1..], record.signed_bytes());
        assert!(encoded_hash(&record).is_ok());
    }

    #[test]
    fn foreign_key_expectation_is_rejected_by_self_validation() {
        let local = identity(109);
        let other = identity(110);
        let pool = pool_with_inbound(&[10], 1_000);
        let record = build_signed_lease_set2(&local, &pool.inbound_lease_sources(1_000), 1_000)
            .expect("record");
        let error = ValidatedLeaseSet2::from_lease_set2(
            record,
            Some(other.id().as_netdb_key()),
            LeaseSet2ValidationContext::new(1_000),
        )
        .expect_err("mismatch");
        assert!(matches!(
            error,
            LeaseSet2ValidationError::DestinationMismatch
        ));
    }
}
