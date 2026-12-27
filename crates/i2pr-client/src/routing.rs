//! §G: destination routing composition.
//!
//! The routing module composes the LS2 lookup surface, the
//! Destination runtime, the ECIES Garlic session
//! layer, and the tunnel data plane into an end-to-end
//! outbound send path. The path executes the canonical I2P routing
//! sequence without skipping the OBEP tunnel delivery and without
//! falling back to a direct client shortcut:
//!
//! ```text
//! application payload
//!  -> I2NP Data message
//!  -> ECIES Garlic Clove (LOCAL/NEW SESSION) + optional bundled LS2
//!  -> outbound destination tunnel
//!  -> OBEP TUNNEL delivery to selected Lease2 (gateway, tunnel id)
//!  -> typed router-delivery boundary (Phase G)
//!  -> remote IBGW / inbound tunnel / endpoint (consumed by tests)
//! ```
//!
//! The router-delivery boundary in Phase G emits one
//! [`OutboundDeliveryPlan`] per send; the receiver consumes the plan
//! through the tunnel data plane (the test fixture drives
//! it via `LocalInboundEndpointRole::process`).
//!
//! The module owns no runtime state itself: the local destination
//! runtime owns the destination's identity, session manager, and
//! pool, while the routing layer composes them. The router-side
//! LeaseSet2 cache lives in [`i2pr_netdb::LeaseSet2Store`] and is
//! threaded through every send so the selector only sees validated
//! records.

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;

use i2pr_netdb::{
    DestinationHash, LeaseSet2Store, LookupAction, LookupId, LookupKind, ReplyPath,
    ReplyPathProvider, ValidatedLeaseSet2, handle_database_store_lease_set2,
    router_hash_from_destination,
};
use i2pr_proto::{
    CodecError, Date, DeferredPayload, GarlicCloveBlock, GarlicDelivery, Hash, I2npBody,
    I2npMessage, LeaseSet2, MAX_I2NP_PAYLOAD_SIZE, OpaqueMessageBody, TunnelDataMessage,
    encode_destination_data_envelope,
};
use i2pr_tunnel::{
    DeliveryInstruction, EciesX25519BuildCryptography, EstablishedTunnel, LayerKeys,
    OBGWRouterDelivery, OutboundGatewayRole, TunnelId, TunnelLifetime, TunnelPayloadHeader,
    TunnelRoleError,
};
use rand_core::{CryptoRng, RngCore, TryRngCore};

use crate::bundle::{BundleError, ReplyBundling, encode_bundled_reply_payload};
use crate::identity::DestinationId;
use crate::lease_selection::{
    LeaseSelectionError, LeaseSelectionPolicy, LeaseSelector, SelectedLease,
};
use crate::session::{
    EciesOutboundMessage, EciesPayloadError, EciesSessionManager, PlannedOutboundForm,
    decode_decrypted_payload, encode_new_session_payload,
};

/// Hard ceiling on the number of distinct remote destinations the
/// routing layer keeps an outstanding lookup for at any moment.
pub const MAX_CONCURRENT_REMOTE_LOOKUPS: usize = 256;
/// Hard ceiling on the number of pending outbound payloads per local
/// destination while waiting for the LeaseSet2 resolution.
pub const MAX_PENDING_OUTBOUND_PER_REMOTE: usize = 64;
/// Hard ceiling on the number of bytes the router-side LS2 cache
/// will retain for a single local destination lookup context.
pub const MAX_ROUTER_SIDE_LS2_BYTES_PER_REMOTE: usize = 16 * 1024;
/// Hard ceiling on the number of validated remote LeaseSet2 records
/// the routing layer retains in its per-destination active-remote
/// cache.
pub const MAX_ACTIVE_REMOTES: usize = 256;

/// Typed outcome of a send composition.
#[derive(Debug)]
pub enum SendError {
    /// The supplied destination identity failed to seal its static
    /// public key into the LS2 encryption-key binding.
    NoRemoteStaticPublicKey,
    /// The remote LeaseSet2 is not yet resolved; the caller must
    /// retry after the LeaseSet2 lookup completes.
    LeaseSet2LookupPending,
    /// The remote LeaseSet2 lookup failed terminally.
    LeaseSet2LookupFailed,
    /// The selector could not find a usable lease in the resolved
    /// LeaseSet2.
    NoUsableLease(LeaseSelectionError),
    /// The ECIES session manager rejected the payload.
    Session(EciesSessionError),
    /// The Garlic payload codec rejected the composed clove sequence.
    Payload(EciesPayloadError),
    /// The I2NP codec rejected the inner Data message.
    DataCodec(CodecError),
    /// The outbound tunnel role reported a data-plane failure.
    TunnelRole(TunnelRoleError),
    /// The destination is stopping or stopped.
    DestinationStopping,
    /// The local destination's tunnel pool has no usable outbound
    /// tunnel registered.
    NoOutboundTunnel,
    /// A fresh bound New Session must bundle the local
    /// destination's current Standard LeaseSet2 so the receiver can
    /// bind and route back; the request carried none.
    MissingBundledLeaseSet2,
}

impl core::fmt::Display for SendError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoRemoteStaticPublicKey => {
                formatter.write_str("remote destination has no usable X25519 static public key")
            }
            Self::LeaseSet2LookupPending => {
                formatter.write_str("remote LeaseSet2 lookup is still pending")
            }
            Self::LeaseSet2LookupFailed => {
                formatter.write_str("remote LeaseSet2 lookup terminated without a result")
            }
            Self::NoUsableLease(error) => write!(formatter, "no usable lease: {error}"),
            Self::Session(error) => write!(formatter, "ECIES session: {error}"),
            Self::Payload(error) => write!(formatter, "ECIES payload: {error}"),
            Self::DataCodec(error) => write!(formatter, "I2NP codec: {error}"),
            Self::TunnelRole(error) => write!(formatter, "tunnel role: {error}"),
            Self::DestinationStopping => formatter.write_str("local destination is stopping"),
            Self::NoOutboundTunnel => {
                formatter.write_str("local destination has no usable outbound tunnel")
            }
            Self::MissingBundledLeaseSet2 => formatter.write_str(
                "fresh bound New Session requires the local destination's bundled LeaseSet2",
            ),
        }
    }
}

impl std::error::Error for SendError {}

/// Outcome of a successful send composition.
///
/// The plan carries three distinct byte sources so tests and
/// diagnostic surfaces can verify the production contract:
///
/// - `inner_envelope_bytes` — the standard-encoded I2NP `Data`
///   envelope the local creator emitted, retained for diagnostic
///   comparison only.
/// - `encrypted_message` — the ECIES-protected payload bytes
///   produced by [`EciesSessionManager`] (New Session or Existing).
/// - `garlic_i2np_bytes` — the standard-encoded I2NP `Garlic`
///   message that wraps the encrypted envelope; the bytes the
///   outbound tunnel data plane actually carries.
#[derive(Debug)]
pub struct OutboundDeliveryPlan {
    /// Selected lease metadata the routing layer bound to the send.
    pub selected_lease: SelectedLease,
    /// Standard-encoded inner I2NP envelope the local creator emitted.
    ///
    /// This is the pre-encryption application carrier. It is retained
    /// for diagnostic comparison only; the tunnel data plane must
    /// never observe these bytes in plaintext.
    pub inner_envelope_bytes: Vec<u8>,
    /// Encrypted Garlic outbound message (New Session or Existing).
    pub encrypted_message: EncryptedOutbound,
    /// Standard-encoded I2NP `Garlic` message bytes the outbound
    /// tunnel role actually carries.
    ///
    /// Owns this invariant: the tunnel data plane and the
    /// local endpoint must observe this carrier, not the plaintext
    /// `inner_envelope_bytes`.
    pub garlic_i2np_bytes: Vec<u8>,
    /// Outbound tunnel cell(s) the runtime must dispatch through the
    /// transport adapter.
    pub cells: Vec<OBGWRouterDelivery>,
}

/// One encrypted outbound payload. The routing layer exposes the raw
/// cryptographic envelope so the local receiver can drive the
/// matching decryption path against its own EciesSessionManager.
/// Extends the surface with the New Session Reply form so
/// `OutboundDeliveryPlan` diagnostics expose exactly which
/// destination ECIES form was emitted.
#[derive(Debug)]
pub enum EncryptedOutbound {
    /// A bound New Session handshake message; the session manager
    /// retains the reply window internally. A fresh bound New
    /// Session always bundles the local destination's current
    /// Standard LeaseSet2.
    NewSession {
        /// Encoded bound New Session message bytes.
        message: Vec<u8>,
    },
    /// A New Session Reply sealed from the retained
    /// responder context; the paired session is promoted on both
    /// sides when the peer accepts it.
    NewSessionReply {
        /// Encoded New Session Reply message bytes.
        message: Vec<u8>,
    },
    /// An Existing Session message; no pending state.
    Existing {
        /// Encoded Existing Session message bytes.
        message: Vec<u8>,
    },
}

impl EncryptedOutbound {
    /// Returns the encoded message bytes.
    pub fn message_bytes(&self) -> &[u8] {
        match self {
            Self::NewSession { message }
            | Self::NewSessionReply { message }
            | Self::Existing { message } => message,
        }
    }

    /// Diagnostic name of the emitted destination ECIES form,
    /// derived from the typed variant (never from a magic first
    /// byte).
    pub const fn form_name(&self) -> &'static str {
        match self {
            Self::NewSession { .. } => "new-session",
            Self::NewSessionReply { .. } => "new-session-reply",
            Self::Existing { .. } => "existing-session",
        }
    }
}

/// Typed recipient-side failure from the ECIES session manager.
#[derive(Debug)]
pub enum EciesSessionError {
    /// No installed session and the pending-handshake capacity was
    /// reached.
    PendingHandshakeCapacity {
        /// Configured maximum.
        maximum: u16,
    },
    /// The supplied pending handshake could not be matched against
    /// the local session state.
    NoSession,
    /// The wrapped ECIES primitive returned a typed error.
    Protocol(&'static str),
}

impl core::fmt::Display for EciesSessionError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::PendingHandshakeCapacity { maximum } => write!(
                formatter,
                "ECIES pending-handshake capacity {maximum} exhausted"
            ),
            Self::NoSession => formatter.write_str("no session for remote destination"),
            Self::Protocol(message) => write!(formatter, "ECIES session protocol: {message}"),
        }
    }
}

impl std::error::Error for EciesSessionError {}

/// Router-side outbound destination tunnel handle. The handle is the
/// caller-facing view of the local creator's outbound tunnel role;
/// it owns the secret material exclusively and never lets the
/// routing layer clone it.
#[derive(Debug)]
pub struct DestinationOutboundRole {
    role: OutboundGatewayRole,
    expires_at_ms: u64,
}

impl DestinationOutboundRole {
    /// Wraps an established outbound tunnel in a fresh role.
    pub fn new(established: EstablishedTunnel, expires_at_ms: u64) -> Self {
        Self {
            role: OutboundGatewayRole::new(established, expires_at_ms),
            expires_at_ms,
        }
    }

    /// Wraps an already-constructed outbound gateway role by move
    /// (the daemon-owned build coordinator owns the
    /// installed role; moving it here preserves the exclusive
    /// secret-material ownership invariant — the role is never
    /// cloned).
    pub fn from_role(role: OutboundGatewayRole, expires_at_ms: u64) -> Self {
        Self {
            role,
            expires_at_ms,
        }
    }

    /// Returns the underlying role.
    pub const fn role(&self) -> &OutboundGatewayRole {
        &self.role
    }

    /// Returns the configured role expiration.
    pub const fn expires_at_ms(&self) -> u64 {
        self.expires_at_ms
    }
}

/// Router-side destination routing configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DestinationRoutingConfig {
    /// Hard ceiling on the number of distinct remote destinations
    /// the routing layer keeps outstanding lookups for at any moment.
    max_concurrent_remote_lookups: u16,
    /// Hard ceiling on the number of pending outbound payloads per
    /// local destination while waiting for the LeaseSet2 resolution.
    max_pending_outbound_per_remote: u16,
    /// Lease safety margin used when selecting leases.
    lease_safety_margin_seconds: u32,
    /// Hard ceiling on the active-remote validated-LeaseSet2 cache
    ///.
    max_active_remotes: u16,
}

impl DestinationRoutingConfig {
    /// Constructs a routing configuration, enforcing every ceiling.
    pub const fn try_new(
        max_concurrent_remote_lookups: u16,
        max_pending_outbound_per_remote: u16,
        lease_safety_margin_seconds: u32,
        max_active_remotes: u16,
    ) -> Result<Self, DestinationRoutingError> {
        if (max_concurrent_remote_lookups as usize) > MAX_CONCURRENT_REMOTE_LOOKUPS {
            return Err(DestinationRoutingError::RemoteLookupBudgetExceeded);
        }
        if (max_pending_outbound_per_remote as usize) > MAX_PENDING_OUTBOUND_PER_REMOTE {
            return Err(DestinationRoutingError::PendingOutboundBudgetExceeded);
        }
        if lease_safety_margin_seconds > 600 {
            return Err(DestinationRoutingError::InvalidLeaseSafetyMargin);
        }
        if max_active_remotes == 0 {
            return Err(DestinationRoutingError::ZeroActiveRemotes);
        }
        if (max_active_remotes as usize) > MAX_ACTIVE_REMOTES {
            return Err(DestinationRoutingError::ActiveRemoteBudgetExceeded);
        }
        Ok(Self {
            max_concurrent_remote_lookups,
            max_pending_outbound_per_remote,
            lease_safety_margin_seconds,
            max_active_remotes,
        })
    }

    /// Returns a balanced experimental default.
    pub fn balanced() -> Self {
        Self::try_new(64, 32, 60, 64).expect("balanced routing config is within every ceiling")
    }

    /// Returns the concurrent-lookup ceiling.
    pub const fn max_concurrent_remote_lookups(&self) -> u16 {
        self.max_concurrent_remote_lookups
    }

    /// Returns the pending-outbound ceiling.
    pub const fn max_pending_outbound_per_remote(&self) -> u16 {
        self.max_pending_outbound_per_remote
    }

    /// Returns the lease safety margin in seconds.
    pub const fn lease_safety_margin_seconds(&self) -> u32 {
        self.lease_safety_margin_seconds
    }

    /// Returns the active-remote cache ceiling.
    pub const fn max_active_remotes(&self) -> u16 {
        self.max_active_remotes
    }
}

/// Typed routing configuration failures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DestinationRoutingError {
    /// The concurrent-lookup ceiling exceeded the local bound.
    RemoteLookupBudgetExceeded,
    /// The pending-outbound ceiling exceeded the local bound.
    PendingOutboundBudgetExceeded,
    /// The lease safety margin exceeded the local bound.
    InvalidLeaseSafetyMargin,
    /// The active-remote ceiling was zero.
    ZeroActiveRemotes,
    /// The active-remote ceiling exceeded the local bound.
    ActiveRemoteBudgetExceeded,
}

impl core::fmt::Display for DestinationRoutingError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::RemoteLookupBudgetExceeded => {
                formatter.write_str("remote lookup budget exceeded")
            }
            Self::PendingOutboundBudgetExceeded => {
                formatter.write_str("pending outbound budget exceeded")
            }
            Self::InvalidLeaseSafetyMargin => formatter.write_str("invalid lease safety margin"),
            Self::ZeroActiveRemotes => formatter.write_str("active-remote ceiling must be nonzero"),
            Self::ActiveRemoteBudgetExceeded => {
                formatter.write_str("active-remote budget exceeded")
            }
        }
    }
}

impl std::error::Error for DestinationRoutingError {}

/// Bounded router-side destination routing state. The state owns
/// the LeaseSet2 lookup state machine, the LS2 cache, the active
/// remote destinations the local creator has resolved, and the
/// pending handshake records for in-flight New Session replies.
pub struct DestinationRouting {
    config: DestinationRoutingConfig,
    selector: LeaseSelector,
    /// Router-side LeaseSet2 lookup state machine.
    lookup: RouterInfoLookupShim,
    /// Bounded LS2 cache the routing layer reads from.
    lease_set2_store: LeaseSet2Store,
    /// Active remote destinations keyed by the destination hash the
    /// local creator is currently communicating with.
    active_remotes: BTreeMap<DestinationHash, RemoteState>,
    /// Outbound lease pins keyed by remote destination hash.
    ///
    /// A stream that loses its tunnel pins the replacement lease, and the
    /// pin then serves every send to that destination until it expires,
    /// leaves the installed LeaseSet2, or [`Self::forget_remote`] clears it.
    pinned_outbound_leases: RefCell<BTreeMap<DestinationHash, SelectedLease>>,
}

struct RemoteState {
    validated: ValidatedLeaseSet2,
    static_public: [u8; 32],
    hybrid: bool,
}

impl DestinationRouting {
    /// Constructs a new routing state machine with the supplied
    /// configuration and an empty LeaseSet2 cache.
    pub fn new(config: DestinationRoutingConfig) -> Self {
        Self {
            config,
            selector: LeaseSelector::new(),
            lookup: RouterInfoLookupShim::new(),
            lease_set2_store: LeaseSet2Store::default(),
            active_remotes: BTreeMap::new(),
            pinned_outbound_leases: RefCell::new(BTreeMap::new()),
        }
    }

    /// Pins the lease every outbound compose for `remote` uses until the
    /// pin expires, its tunnel leaves the installed LeaseSet2, or
    /// [`Self::forget_remote`] clears it.
    pub fn pin_outbound_lease(&self, remote: DestinationHash, lease: SelectedLease) {
        self.pinned_outbound_leases
            .borrow_mut()
            .insert(remote, lease);
    }

    /// Returns the pinned outbound lease for `remote`, when one exists.
    pub fn outbound_lease_pin(&self, remote: DestinationHash) -> Option<SelectedLease> {
        self.pinned_outbound_leases.borrow().get(&remote).copied()
    }

    /// Clears the pinned outbound lease for `remote`.
    pub fn clear_outbound_lease_pin(&self, remote: DestinationHash) {
        self.pinned_outbound_leases.borrow_mut().remove(&remote);
    }

    /// Returns the routing configuration.
    pub const fn config(&self) -> DestinationRoutingConfig {
        self.config
    }

    /// Returns the LeaseSet2 cache for callers that need to drive
    /// external publication or to inspect inserted records.
    pub const fn lease_set2_store(&self) -> &LeaseSet2Store {
        &self.lease_set2_store
    }

    /// Returns a mutable reference to the LeaseSet2 cache for
    /// callers that ingest unsolicited DatabaseStore messages
    /// outside the lookup state machine.
    pub fn lease_set2_store_mut(&mut self) -> &mut LeaseSet2Store {
        &mut self.lease_set2_store
    }

    /// Returns the active remote destination count.
    pub fn active_remote_count(&self) -> usize {
        self.active_remotes.len()
    }

    /// Resolves a remote Destination through the router-side LeaseSet2
    /// store. The lookup drives the router's existing NetDB
    /// composition; the runtime adapter is expected to dispatch the
    /// returned [`LookupAction`] through its outbound delivery
    /// adapter and feed the response back via
    /// [`Self::ingest_lookup_response`].
    pub fn begin_remote_lookup(
        &mut self,
        request_id: u64,
        target: DestinationHash,
    ) -> LookupAction {
        let lookup_id = LookupId::new(
            request_id,
            LookupKind::LeaseSet2,
            router_hash_from_destination(target),
        );
        self.lookup.start(lookup_id)
    }

    /// Ingests a LeaseSet2 `DatabaseStoreMessage` response and
    /// updates the active remotes cache on success.
    pub fn ingest_lookup_response(
        &mut self,
        lookup_id: LookupId,
        store_message: &i2pr_proto::DatabaseStoreMessage,
        now_seconds: u32,
    ) -> Result<LookupIngestOutcome, LookupIngestError> {
        if lookup_id.kind() != LookupKind::LeaseSet2 {
            return Err(LookupIngestError::WrongKind);
        }
        let context = i2pr_netdb::LeaseSet2ValidationContext::new(now_seconds);
        let outcome = handle_database_store_lease_set2(
            &mut self.lookup.inner,
            &mut self.lease_set2_store,
            lookup_id,
            store_message,
            context,
        )
        .map_err(LookupIngestError::Engine)?;
        match outcome {
            i2pr_netdb::ResponseOutcome::Completed(result) => match *result {
                i2pr_netdb::LookupResult::LeaseSet2Success {
                    lookup_id: id,
                    lease_set2,
                } => {
                    let destination_hash = lease_set2.key();
                    let static_public = static_public_from_ls2(lease_set2.lease_set2())?;
                    if !self.active_remotes.contains_key(&destination_hash)
                        && self.active_remotes.len() >= self.config.max_active_remotes as usize
                    {
                        return Err(LookupIngestError::ActiveRemoteCapacity {
                            maximum: self.config.max_active_remotes,
                        });
                    }
                    let hybrid = lease_set2
                        .lease_set2()
                        .usable_x25519_key()
                        .ok()
                        .is_some_and(|key| key.key_type().code() == 6);
                    self.active_remotes.insert(
                        destination_hash,
                        RemoteState {
                            validated: *lease_set2,
                            static_public,
                            hybrid,
                        },
                    );
                    Ok(LookupIngestOutcome::Success {
                        lookup_id: id,
                        destination_hash,
                    })
                }
                other => Err(LookupIngestError::WrongResult(Box::new(other))),
            },
            i2pr_netdb::ResponseOutcome::Continue => Ok(LookupIngestOutcome::Continue),
            i2pr_netdb::ResponseOutcome::Ignored => Ok(LookupIngestOutcome::Ignored),
        }
    }

    /// Records a typed delivery outcome for the active LeaseSet2
    /// lookup and advances the router-side state machine.
    pub fn lookup_delivery_outcome(
        &mut self,
        lookup_id: LookupId,
        outcome: i2pr_netdb::DeliveryOutcome,
    ) -> Result<(), LookupIngestError> {
        i2pr_netdb::handle_delivery_outcome(&mut self.lookup.inner, lookup_id, outcome)
            .map(|_| ())
            .map_err(LookupIngestError::Engine)
    }

    /// Cancels an active LeaseSet2 lookup.
    pub fn cancel_remote_lookup(&mut self) {
        let _ = self.lookup.inner.cancel();
    }

    /// Explicit typed handoff between the router-side
    /// NetDB store and the per-destination active-remote cache:
    /// installs one already-validated LeaseSet2 into **both** without
    /// re-validating or reparsing raw bytes.
    ///
    /// The reverse-routing composition calls this after an inbound
    /// bound New Session carries a validated sender LeaseSet2, so the
    /// next reply selects a non-expired sender lease and downstream
    /// sender-identity resolution can consult the store.
    pub fn install_remote_lease_set2(
        &mut self,
        validated: ValidatedLeaseSet2,
    ) -> Result<DestinationHash, LookupIngestError> {
        let destination_hash = validated.key();
        if !self.active_remotes.contains_key(&destination_hash)
            && self.active_remotes.len() >= self.config.max_active_remotes as usize
        {
            return Err(LookupIngestError::ActiveRemoteCapacity {
                maximum: self.config.max_active_remotes,
            });
        }
        let _ = self.lease_set2_store.insert(validated.clone());
        self.register_resolved_remote(validated)
    }

    /// Registers a remote destination by inserting the validated
    /// LeaseSet2 and its derived static X25519 public key into the
    /// active-remotes cache. The router-side LS2 store is updated
    /// alongside the cache so subsequent calls to
    /// [`Self::select_lease`] and [`Self::remote_static_public_key`]
    /// succeed without driving the lookup state machine.
    ///
    /// Callers that complete a LeaseSet2 lookup through the
    /// canonical [`Self::ingest_lookup_response`] path should use
    /// that helper. This method is also the §4 typed
    /// handoff for reverse routing: after an inbound bound New
    /// Session carries a validated sender LeaseSet2, the runtime
    /// installs that exact record here — no raw reparse and no
    /// re-validation under the local destination hash — so the next
    /// reply selects a non-expired sender lease.
    pub fn register_resolved_remote(
        &mut self,
        validated: ValidatedLeaseSet2,
    ) -> Result<DestinationHash, LookupIngestError> {
        let destination_hash = validated.key();
        let pinned_tunnel_left = {
            let pinned = self
                .pinned_outbound_leases
                .borrow()
                .get(&destination_hash)
                .copied();
            pinned.is_some_and(|pinned| {
                !validated
                    .lease_set2()
                    .leases()
                    .iter()
                    .any(|lease| lease.tunnel_id() == pinned.tunnel_id)
            })
        };
        if pinned_tunnel_left {
            self.pinned_outbound_leases
                .borrow_mut()
                .remove(&destination_hash);
        }
        let static_public = static_public_from_ls2(validated.lease_set2())?;
        if !self.active_remotes.contains_key(&destination_hash)
            && self.active_remotes.len() >= self.config.max_active_remotes as usize
        {
            return Err(LookupIngestError::ActiveRemoteCapacity {
                maximum: self.config.max_active_remotes,
            });
        }
        let hybrid = validated
            .lease_set2()
            .usable_x25519_key()
            .ok()
            .is_some_and(|key| key.key_type().code() == 6);
        self.active_remotes.insert(
            destination_hash,
            RemoteState {
                validated,
                static_public,
                hybrid,
            },
        );
        Ok(destination_hash)
    }

    /// Selects a lease for the supplied remote destination hash and
    /// returns the resolved lease metadata.
    pub fn select_lease<R: RngCore + ?Sized>(
        &self,
        remote: DestinationHash,
        now_seconds: u32,
        rng: &mut R,
    ) -> Result<SelectedLease, SendError> {
        let pinned = self.pinned_outbound_leases.borrow().get(&remote).copied();
        if let Some(pinned) = pinned {
            if pinned.lease_expiration_seconds > now_seconds {
                return Ok(pinned);
            }
            self.pinned_outbound_leases.borrow_mut().remove(&remote);
        }
        let state = self
            .active_remotes
            .get(&remote)
            .ok_or(SendError::LeaseSet2LookupPending)?;
        let policy = LeaseSelectionPolicy::try_new(
            remote.as_hash().copy(),
            self.config.lease_safety_margin_seconds,
        )
        .map_err(SendError::NoUsableLease)?;
        let usable = self.config.lease_safety_margin_seconds;
        let _ = usable;
        self.selector
            .select_with_rng(state.validated.lease_set2(), &policy, now_seconds, rng)
            .map_err(SendError::NoUsableLease)
    }

    /// Returns the static X25519 public key for a previously
    /// resolved remote destination.
    /// Whether the resolved remote LeaseSet selected ML-KEM-768.
    pub fn remote_prefers_hybrid(&self, remote: DestinationHash) -> bool {
        self.active_remotes
            .get(&remote)
            .is_some_and(|state| state.hybrid)
    }

    pub fn remote_static_public_key(&self, remote: DestinationHash) -> Result<[u8; 32], SendError> {
        self.active_remotes
            .get(&remote)
            .map(|state| state.static_public)
            .ok_or(SendError::LeaseSet2LookupPending)
    }

    /// Drops a remote destination entry; the caller may invoke this
    /// when a destination shuts down or when a refresh lookup has
    /// invalidated the previous record.
    pub fn forget_remote(&mut self, remote: DestinationHash) -> bool {
        self.pinned_outbound_leases.borrow_mut().remove(&remote);
        self.active_remotes.remove(&remote).is_some()
    }
}

struct RouterInfoLookupShim {
    #[allow(dead_code)]
    inner: i2pr_netdb::RouterInfoLookup,
}

impl Default for RouterInfoLookupShim {
    fn default() -> Self {
        Self::new()
    }
}

impl RouterInfoLookupShim {
    fn new() -> Self {
        // The LeaseSet2 lookup state machine only needs floodfill
        // selection; the policy defaults are bounded and stable.
        Self {
            inner: i2pr_netdb::RouterInfoLookup::new(i2pr_netdb::LookupPolicy::default()),
        }
    }

    fn start(&mut self, lookup_id: LookupId) -> LookupAction {
        // Uses an empty placeholder RouterInfo store; the
        // routing layer drives floodfill selection off the
        // daemon-side store, not its own.
        let store = i2pr_netdb::RouterInfoStore::default();
        let routing_key = lookup_id.target();
        let outcome = self.inner.start(&store, lookup_id, &routing_key);
        match outcome {
            i2pr_netdb::StartOutcome::PendingAttempt(action) => action,
            i2pr_netdb::StartOutcome::NeedsReplyPath(action) => action,
            i2pr_netdb::StartOutcome::Terminal(result) => {
                let final_state = match *result {
                    i2pr_netdb::LookupResult::Failure { final_state, .. } => final_state,
                    _ => i2pr_netdb::LookupFinalState::Success,
                };
                LookupAction::Complete {
                    lookup_id,
                    outcome: i2pr_netdb::LookupOutcome::new(
                        lookup_id.kind(),
                        lookup_id.target(),
                        final_state,
                        0,
                        0,
                    ),
                }
            }
        }
    }
}

/// Outcome of ingesting a LeaseSet2 lookup response.
#[derive(Clone, Debug)]
pub enum LookupIngestOutcome {
    /// The lookup produced a validated LeaseSet2 and the routing
    /// layer cached the record.
    Success {
        /// The completed lookup identity.
        lookup_id: LookupId,
        /// Resolved destination hash.
        destination_hash: DestinationHash,
    },
    /// The state machine kept the lookup alive and awaits another
    /// attempt.
    Continue,
    /// The state machine was already terminal; the response was
    /// ignored.
    Ignored,
}

/// Typed lookup ingestion failures.
#[derive(Debug)]
pub enum LookupIngestError {
    /// The supplied lookup kind did not match the active LeaseSet2
    /// lookup.
    WrongKind,
    /// The lookup state machine returned an error.
    Engine(i2pr_netdb::LookupEngineError),
    /// The lookup state machine produced a non-LeaseSet2 success
    /// variant; that is unreachable for a LeaseSet2 lookup but the
    /// helper fails closed.
    WrongResult(Box<i2pr_netdb::LookupResult>),
    /// The LeaseSet2 carried no usable X25519 key.
    NoStaticPublicKey,
    /// The active-remote validated-LeaseSet2 cache is full.
    ActiveRemoteCapacity {
        /// Configured maximum.
        maximum: u16,
    },
}

impl core::fmt::Display for LookupIngestError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::WrongKind => formatter.write_str("lookup kind is not LeaseSet2"),
            Self::Engine(error) => write!(formatter, "lookup engine: {error}"),
            Self::WrongResult(_) => formatter.write_str("unexpected lookup result variant"),
            Self::NoStaticPublicKey => formatter.write_str("LeaseSet2 has no static public key"),
            Self::ActiveRemoteCapacity { maximum } => {
                write!(formatter, "active-remote capacity {maximum} exhausted")
            }
        }
    }
}

impl std::error::Error for LookupIngestError {}

/// Extracts the ECIES-X25519 static public key from a validated
/// LeaseSet2. The selector rejects records that do not advertise an
/// X25519 key.
fn static_public_from_ls2(ls2: &LeaseSet2) -> Result<[u8; 32], LookupIngestError> {
    let key = ls2
        .usable_x25519_key()
        .map_err(|_| LookupIngestError::NoStaticPublicKey)?;
    let mut out = [0_u8; 32];
    let bytes = key.as_bytes();
    if bytes.len() != 32 {
        return Err(LookupIngestError::NoStaticPublicKey);
    }
    out.copy_from_slice(bytes);
    Ok(out)
}

// ---- Phase D / Phase E / Phase F / Phase G composition ----

/// One queued outbound payload the routing layer is composing. The
/// queue owns the I2NP Data envelope and the optional bundled
/// LeaseSet2 DatabaseStore payload that the New Session will carry
/// alongside the application data.
#[derive(Debug)]
pub struct OutboundRequest {
    pub(crate) inner_envelope: I2npMessage,
    pub(crate) bundled_lease_set2: Option<LeaseSet2>,
}

impl OutboundRequest {
    /// Builds a request from a `DestinationPayload`, wrapping the
    /// application bytes in an i2pd-compatible I2NP `Data` envelope
    /// (type 20, 9-byte NTCP2/SSU2 short-transport header) whose
    /// body is the I2CP-style Data wire shape i2pd's
    /// `ClientDestination::HandleDataMessage` parses
    /// (`/tmp/i2pd-src/libi2pd/Destination.cpp:1192-1236`).
    ///
    /// `from_port` and `to_port` are preserved verbatim in the
    /// i2pd-style I2CP Data header (i2pd's `CreateDataMessage` writes
    /// them into the gzip `MTIME` field). The streaming adapter
    /// passes the negotiated local/remote Streaming port tuple here;
    /// the M6 destination test driver passes `0, 0` because
    /// `STYLE=RAW` SAM sessions do not expose the ports.
    ///
    /// `protocol_byte` selects the i2pd I2CP protocol constant
    /// (`PROTOCOL_TYPE_STREAMING` / `PROTOCOL_TYPE_RAW` / etc.).
    /// The default for the Streaming adapter is
    /// `PROTOCOL_TYPE_STREAMING`; the M6 destination test driver
    /// uses `PROTOCOL_TYPE_RAW` so i2pd's `STYLE=RAW` SAM bridge
    /// observes the inbound datagram as `RAW RECEIVED SIZE=N` and
    /// does not require an ElGamal/DSA sender identity.
    ///
    /// Owns this switch: i2pd parses a 9-byte
    /// short-transport header inside ECIES-X25519 Garlic cloves and
    /// the I2CP-style Data header + gzip-no-compression-wrapped
    /// payload inside the `Data` body. The previous 16-byte standard
    /// I2NP envelope + raw application payload produced
    /// "Data message length ... exceeds buffer length ..." failures
    /// on the receiver.
    ///
    /// The request may optionally bundle a [`LeaseSet2`]
    /// DatabaseStore clove the New Session will carry.
    pub fn new(
        protocol_byte: u8,
        from_port: u16,
        to_port: u16,
        payload: &[u8],
        now_ms: u64,
        bundled_lease_set2: Option<LeaseSet2>,
    ) -> Result<Self, SendError> {
        if payload.is_empty() {
            return Err(SendError::DataCodec(CodecError::InvalidFieldValue {
                offset: 0,
                context: "application payload body",
            }));
        }
        let expiration_seconds = u32::try_from(now_ms / 1000).unwrap_or(u32::MAX);
        let inner_envelope = encode_destination_data_envelope(
            from_port,
            to_port,
            protocol_byte,
            0,
            expiration_seconds,
            payload,
        )
        .map_err(map_i2cp_data_body_encode_error)?;
        Ok(Self {
            inner_envelope,
            bundled_lease_set2,
        })
    }

    /// Returns the encoded I2NP envelope the routing layer will
    /// encrypt and tunnel.
    pub fn inner_envelope(&self) -> &I2npMessage {
        &self.inner_envelope
    }

    /// Returns the bundled LeaseSet2 DatabaseStore payload, if any.
    pub fn bundled_lease_set2(&self) -> Option<&LeaseSet2> {
        self.bundled_lease_set2.as_ref()
    }
}

/// Compose an outbound Garlic delivery plan.
///
/// The composer produces the canonical I2P destination-routing
/// sequence without skipping the Garlic carrier or short-circuiting
/// the tunnel id. The composer's contract:
///
/// 1. Selects a lease through the routing state machine.
/// 2. Standard-encodes the inner I2NP `Data` envelope the local
///    creator emits.
/// 3. Queries [`EciesSessionManager::planned_outbound_form`] and
///    builds the matching Garlic payload sequence:
///    - a fresh bound New Session carries the DateTime block, the
///      application Data clove, **and** a DatabaseStore clove with
///      the local destination's current signed Standard LeaseSet2
///      (the receiver binds the sender only after
///      validating that bundled record against its own contained
///      Destination hash and the authenticated static key);
///    - a New Session Reply or Existing Session carries the
///      DateTime block plus the application Data clove only.
/// 4. Hands the payload bytes to the [`EciesSessionManager`], which
///    seals the planned form (bound New Session, New Session Reply,
///    or Existing Session) through one unambiguous precedence.
/// 5. Wraps the encrypted envelope in an [`I2npBody::Garlic`]
///    message and standard-encodes the carrier. The carrier is the
///    only byte stream the outbound tunnel data plane is allowed to
///    observe.
/// 6. Forwards the encoded Garlic message through the outbound
///    tunnel role with `DeliveryInstruction::Tunnel` targeting the
///    selected lease's gateway and tunnel id.
#[allow(clippy::too_many_arguments)]
pub fn compose_outbound_delivery<R: CryptoRng + RngCore>(
    routing: &DestinationRouting,
    session: &mut EciesSessionManager,
    outbound: &DestinationOutboundRole,
    local_id: DestinationId,
    local_static_secret: &[u8; i2pr_crypto::X25519_KEY_LENGTH],
    remote_hash: DestinationHash,
    request: &OutboundRequest,
    now_seconds: u32,
    now_ms: u64,
    rng: &mut R,
) -> Result<OutboundDeliveryPlan, SendError> {
    let remote_static = routing.remote_static_public_key(remote_hash)?;
    let selected = routing.select_lease(remote_hash, now_seconds, rng)?;
    let (data_clove, inner_envelope_bytes) = data_clove_for(remote_hash, request)?;
    // Choose the destination ECIES form from
    // destination-scoped session state before building the payload
    // so a fresh bound New Session always bundles the local
    // destination's current Standard LeaseSet2 while replies and
    // Existing Session traffic stay lean.
    let hybrid = routing.remote_prefers_hybrid(remote_hash);
    session.prefer_hybrid_for(&remote_static, hybrid);
    let form = session.planned_outbound_form(&remote_static, now_seconds);
    let database_store_message_id = outbound_message_message_id(now_seconds, rng);
    let database_store_expiration_seconds =
        now_seconds.saturating_add(DATABASE_STORE_CLOVE_LIFETIME_SECONDS);
    let payload_bytes = match form {
        PlannedOutboundForm::BoundNewSession => {
            let Some(ls2) = request.bundled_lease_set2() else {
                return Err(SendError::MissingBundledLeaseSet2);
            };
            let database_store_bytes = encode_database_store_clove(
                ls2,
                database_store_message_id,
                database_store_expiration_seconds,
            )?;
            let database_store_clove = GarlicCloveBlock {
                delivery: GarlicDelivery::Destination(*remote_hash.as_bytes()),
                message: database_store_bytes,
            };
            encode_two_clove_new_session(now_seconds, &data_clove, &database_store_clove)
                .map_err(SendError::Payload)?
        }
        PlannedOutboundForm::NewSessionReply | PlannedOutboundForm::ExistingSession => {
            encode_new_session_payload(now_seconds, data_clove).map_err(SendError::Payload)?
        }
    };
    seal_wrap_and_forward(
        session,
        outbound,
        local_id,
        local_static_secret,
        remote_hash,
        &remote_static,
        form,
        payload_bytes,
        inner_envelope_bytes,
        selected,
        now_seconds,
        now_ms,
        rng,
    )
}

/// Compose one bundled New Session Reply delivery plan carrying
/// every supplied request's application payload as its own data
/// clove.
///
/// The caller groups same-remote requests (the daemon outbound sweep
/// groups consecutive same-remote runs); every other contract
/// matches the single composer: lease selection, the reply-form
/// session seal, and the canonical Garlic carrier. Only the reply
/// form bundles — a bound New Session or Existing Session plan
/// fails with [`BundleError::FormNotBundlable`] so the handshake
/// bundle and the lean session path never change
/// shape. The diagnostic `inner_envelope_bytes` carries the first
/// request's envelope.
#[allow(clippy::too_many_arguments)]
pub fn compose_bundled_reply_delivery<R: CryptoRng + RngCore>(
    routing: &DestinationRouting,
    session: &mut EciesSessionManager,
    outbound: &DestinationOutboundRole,
    local_id: DestinationId,
    local_static_secret: &[u8; i2pr_crypto::X25519_KEY_LENGTH],
    remote_hash: DestinationHash,
    requests: &[OutboundRequest],
    bundling: ReplyBundling,
    now_seconds: u32,
    now_ms: u64,
    rng: &mut R,
) -> Result<OutboundDeliveryPlan, BundleError> {
    if !bundling.is_enabled() {
        return Err(BundleError::PolicyDisabled);
    }
    if requests.is_empty() {
        return Err(BundleError::EmptyBundle);
    }
    if requests.len() > usize::from(bundling.max_cloves()) {
        return Err(BundleError::TooManyCloves {
            actual: requests.len(),
            maximum: usize::from(bundling.max_cloves()),
        });
    }
    let remote_static = routing.remote_static_public_key(remote_hash)?;
    let selected = routing.select_lease(remote_hash, now_seconds, rng)?;
    let form = session.planned_outbound_form(&remote_static, now_seconds);
    if !matches!(form, PlannedOutboundForm::NewSessionReply) {
        return Err(BundleError::FormNotBundlable {
            planned: form_name_of_planned(form),
        });
    }
    let mut cloves = Vec::with_capacity(requests.len());
    let mut first_envelope = Vec::new();
    for (index, request) in requests.iter().enumerate() {
        let (clove, envelope) = data_clove_for(remote_hash, request)?;
        if index == 0 {
            first_envelope = envelope;
        }
        cloves.push(clove);
    }
    let payload_bytes = encode_bundled_reply_payload(now_seconds, &cloves, bundling.max_cloves())?;
    seal_wrap_and_forward(
        session,
        outbound,
        local_id,
        local_static_secret,
        remote_hash,
        &remote_static,
        form,
        payload_bytes,
        first_envelope,
        selected,
        now_seconds,
        now_ms,
        rng,
    )
    .map_err(BundleError::from)
}

/// Builds the destination-addressed application data clove for one
/// outbound request: the short-transport inner envelope is
/// the clove body. Shared by the single and bundled reply composers
/// so both paths emit byte-identical cloves.
fn data_clove_for(
    remote_hash: DestinationHash,
    request: &OutboundRequest,
) -> Result<(GarlicCloveBlock, Vec<u8>), SendError> {
    // The inner envelope is the 9-byte NTCP2/SSU2
    // short-transport form i2pd's `HandleECIESX25519GarlicClove`
    // parses inside ECIES cloves (`Garlic.cpp:1023-1028`). The
    // 16-byte standard header would be misread as part of the inner
    // Data body and overflow `HandleDataMessage`'s length check.
    let inner_envelope_bytes = request
        .inner_envelope
        .encode_short_transport_to_vec(MAX_I2NP_PAYLOAD_SIZE)
        .map_err(SendError::DataCodec)?;
    let data_clove = GarlicCloveBlock {
        delivery: GarlicDelivery::Destination(*remote_hash.as_bytes()),
        message: inner_envelope_bytes.clone(),
    };
    Ok((data_clove, inner_envelope_bytes))
}

/// Seals one composed garlic payload through the session manager and
/// wraps the encrypted envelope in the canonical Garlic carrier the
/// outbound tunnel data plane forwards. Shared by the single and
/// bundled reply composers so the carrier contract holds identically
/// for both.
#[allow(clippy::too_many_arguments)]
fn seal_wrap_and_forward<R: CryptoRng + RngCore>(
    session: &mut EciesSessionManager,
    outbound: &DestinationOutboundRole,
    local_id: DestinationId,
    local_static_secret: &[u8; i2pr_crypto::X25519_KEY_LENGTH],
    remote_hash: DestinationHash,
    remote_static: &[u8; i2pr_crypto::X25519_KEY_LENGTH],
    form: PlannedOutboundForm,
    payload_bytes: Vec<u8>,
    inner_envelope_bytes: Vec<u8>,
    selected: SelectedLease,
    now_seconds: u32,
    now_ms: u64,
    rng: &mut R,
) -> Result<OutboundDeliveryPlan, SendError> {
    let mut outbound_message = session
        .encrypt_to_remote(
            local_id,
            local_static_secret,
            remote_hash.as_bytes(),
            remote_static,
            &payload_bytes,
            now_seconds,
            rng,
        )
        .map_err(map_session_error)?;
    debug_assert_eq!(
        outbound_message.form_name(),
        form_name_of_planned(form),
        "session manager must seal the pre-queried destination ECIES form"
    );
    let encrypted = encode_encrypted_outbound(&mut outbound_message);
    // Corrective: every I2NP Date on the wire (outer
    // Garlic envelope, TunnelData cells) is a wall-clock Date the
    // reference checks (`HandleI2NPMsg` drops expired messages).
    // Derive them from the wall-clock `now_seconds`; `now_ms`
    // stays the caller-domain clock for role-lifetime checks only.
    let wire_expiration_ms = u64::from(now_seconds).saturating_mul(1_000);
    // Owns the following invariant: the bytes the tunnel
    // data plane carries are the standard-encoded I2NP `Garlic`
    // message that wraps the ECIES-encrypted envelope, never the
    // plaintext inner `Data` envelope. Wrap the encrypted payload
    // inside the canonical Garlic carrier and standard-encode it.
    let garlic_envelope = build_garlic_envelope(
        encrypted.message_bytes(),
        outbound_message_message_id(now_seconds, rng),
        // Corrective: wall-clock Date (see above).
        wire_expiration_ms,
    )?;
    let garlic_i2np_bytes = garlic_envelope
        .encode_standard_to_vec(MAX_I2NP_PAYLOAD_SIZE)
        .map_err(SendError::DataCodec)?;
    // Every composed delivery takes a fresh random
    // nonzero tunnel message id. The id keys TunnelData fragment
    // reassembly at the receiver (exact-pinned i2pd 2.61.0 tracks
    // one in-progress `m_CurrentMsgID` per endpoint plus an
    // out-of-sequence table keyed by id): a hardcoded id completes
    // sequential traffic but interleaves concurrent bursts, so only
    // the first message of a burst reassembles and the rest stall.
    // `next_u32` cannot fail; `.max(1)` keeps the nonzero invariant
    // follow-on fragments require.
    let tunnel_message_id = rng.next_u32().max(1);
    let header = TunnelPayloadHeader {
        delivery: DeliveryInstruction::Tunnel {
            tunnel_id: selected.tunnel_id,
            gateway: selected.gateway_router_hash,
        },
        message_id: tunnel_message_id,
        expiration_ms: wire_expiration_ms,
    };
    let cells = outbound
        .role
        .forward_cells(&header, &garlic_i2np_bytes, rng, now_ms)
        .map_err(map_role_error)?;
    Ok(OutboundDeliveryPlan {
        selected_lease: selected,
        inner_envelope_bytes,
        encrypted_message: encrypted,
        garlic_i2np_bytes,
        cells,
    })
}

/// Wraps the supplied encrypted envelope in an [`I2npBody::Garlic`]
/// envelope. The I2NP `Garlic` body carries the ECIES-encrypted
/// bytes verbatim; no additional transformation or padding is
/// applied. The caller is responsible for selecting a deterministic
/// message id in tests and a CSPRNG-backed id in production.
fn build_garlic_envelope(
    encrypted_bytes: &[u8],
    message_id: u32,
    expiration_ms: u64,
) -> Result<I2npMessage, SendError> {
    let body = I2npBody::Garlic(OpaqueMessageBody {
        payload: DeferredPayload::new(encrypted_bytes.to_vec(), MAX_I2NP_PAYLOAD_SIZE)
            .map_err(SendError::DataCodec)?,
    });
    I2npMessage::new_standard(message_id, Date::from_millis(expiration_ms), body)
        .map_err(SendError::DataCodec)
}

/// Derives a deterministic Garlic message id for a single send
/// composition. The id is trace-friendly so the OBEP and the local
/// endpoint can correlate the recovered message. Tests
/// observe the value; production callers pass a CSPRNG-backed id by
/// extending this helper before publication.
fn outbound_message_message_id<R: CryptoRng + RngCore>(now_seconds: u32, rng: &mut R) -> u32 {
    let mut buf = [0_u8; 4];
    let _ = now_seconds;
    let _ = rng.try_fill_bytes(&mut buf);
    u32::from_le_bytes(buf).max(1)
}

fn map_session_error(error: crate::session::EciesSessionError) -> SendError {
    match error {
        crate::session::EciesSessionError::Ecies(_) => {
            SendError::Session(EciesSessionError::Protocol("ECIES primitive error"))
        }
        crate::session::EciesSessionError::PendingHandshakeCapacity { maximum } => {
            SendError::Session(EciesSessionError::PendingHandshakeCapacity { maximum })
        }
        crate::session::EciesSessionError::NoSession => {
            SendError::Session(EciesSessionError::NoSession)
        }
        crate::session::EciesSessionError::PeerCapacity { maximum } => {
            SendError::Session(EciesSessionError::PendingHandshakeCapacity { maximum })
        }
        crate::session::EciesSessionError::NoPendingHandshake
        | crate::session::EciesSessionError::NoProvisionalResponder
        | crate::session::EciesSessionError::UnknownSessionTag
        | crate::session::EciesSessionError::DuplicateNewSession => {
            SendError::Session(EciesSessionError::Protocol("ECIES session state violation"))
        }
        crate::session::EciesSessionError::Protocol(message) => {
            SendError::Session(EciesSessionError::Protocol(message))
        }
    }
}

fn map_role_error(error: i2pr_tunnel::TunnelRoleError) -> SendError {
    SendError::TunnelRole(error)
}

fn map_i2cp_data_body_encode_error(error: i2pr_proto::I2cpDataBodyEncodeError) -> SendError {
    match error {
        i2pr_proto::I2cpDataBodyEncodeError::PayloadTooLarge { actual, maximum } => {
            SendError::DataCodec(CodecError::LengthExceeded {
                offset: 0,
                declared: actual,
                maximum,
                context: "I2CP Data body payload",
            })
        }
        i2pr_proto::I2cpDataBodyEncodeError::UnknownProtocol { observed: _ } => {
            SendError::DataCodec(CodecError::InvalidFieldValue {
                offset: 0,
                context: "I2CP Data body protocol byte",
            })
        }
    }
}

fn encode_encrypted_outbound(message: &mut EciesOutboundMessage) -> EncryptedOutbound {
    match message {
        EciesOutboundMessage::NewSession { message } => {
            let bytes = message.encode_to_vec(MAX_I2NP_PAYLOAD_SIZE).ok();
            EncryptedOutbound::NewSession {
                message: bytes.unwrap_or_default(),
            }
        }
        EciesOutboundMessage::HybridNewSession { message } => {
            let bytes = message.encode_to_vec(MAX_I2NP_PAYLOAD_SIZE).ok();
            EncryptedOutbound::NewSession {
                message: bytes.unwrap_or_default(),
            }
        }
        EciesOutboundMessage::NewSessionReply(message) => {
            let bytes = message.encode_to_vec(MAX_I2NP_PAYLOAD_SIZE).ok();
            EncryptedOutbound::NewSessionReply {
                message: bytes.unwrap_or_default(),
            }
        }
        EciesOutboundMessage::HybridNewSessionReply(message) => {
            let bytes = message.encode_to_vec(MAX_I2NP_PAYLOAD_SIZE).ok();
            EncryptedOutbound::NewSessionReply {
                message: bytes.unwrap_or_default(),
            }
        }
        EciesOutboundMessage::Existing(message) => {
            let bytes = message.encode_to_vec(MAX_I2NP_PAYLOAD_SIZE).ok();
            EncryptedOutbound::Existing {
                message: bytes.unwrap_or_default(),
            }
        }
    }
}

/// Diagnostic mapping from a planned form to its canonical name.
const fn form_name_of_planned(form: crate::session::PlannedOutboundForm) -> &'static str {
    match form {
        crate::session::PlannedOutboundForm::BoundNewSession => "new-session",
        crate::session::PlannedOutboundForm::NewSessionReply => "new-session-reply",
        crate::session::PlannedOutboundForm::ExistingSession => "existing-session",
    }
}

/// Wall-clock lifetime, in seconds, of the bundled LeaseSet2
/// DatabaseStore clove a bound New Session carries. The reference
/// routers drop any clove whose message expiry has already passed
/// (`MessageValidator.validateMessage`), so the inner message needs
/// a wall-clock Date, not the zero value.
const DATABASE_STORE_CLOVE_LIFETIME_SECONDS: u32 = 120;

fn encode_database_store_clove(
    ls2: &LeaseSet2,
    message_id: u32,
    expiration_seconds: u32,
) -> Result<Vec<u8>, SendError> {
    let body = i2pr_proto::I2npBody::DatabaseStore(Box::new(i2pr_proto::DatabaseStoreMessage {
        key: ls2.key_hash().map_err(SendError::DataCodec)?,
        reply_token: 0,
        reply_tunnel_id: None,
        reply_gateway: None,
        data: i2pr_proto::DatabaseStoreData::LeaseSet2(Box::new(ls2.clone())),
    }));
    // The Garlic Clove carries the *short-form* I2NP envelope; we
    // must encode the inner message with the 9-byte short-transport
    // header so the recipient can decode it.
    let envelope = I2npMessage::new_short_transport(message_id, expiration_seconds, body)
        .map_err(SendError::DataCodec)?;
    envelope
        .encode_short_transport_to_vec(MAX_I2NP_PAYLOAD_SIZE)
        .map_err(SendError::DataCodec)
}

fn encode_two_clove_new_session(
    now_seconds: u32,
    data_clove: &GarlicCloveBlock,
    database_store_clove: &GarlicCloveBlock,
) -> Result<Vec<u8>, EciesPayloadError> {
    let mut sequence = i2pr_proto::EciesPayloadSequence::empty();
    sequence
        .push(i2pr_proto::EciesPayloadBlock::DateTime(now_seconds))
        .map_err(EciesPayloadError::Codec)?;
    // Fix: the DatabaseStore clove that bundles the local
    // Standard LeaseSet2 must reach i2pd's `m_RemoteLeaseSets` cache
    // BEFORE the streaming SYN reaches the StreamingDestination. i2pd
    // processes Garlic cloves in order inside `HandleECIESPayload`,
    // and `StreamingDestination::HandleNextPacket` only finds the
    // remote LeaseSet via `FindLeaseSet` on the destination's cache —
    // it never falls back to a NetDb lookup or calls
    // `RequestDestination`. Sending the DatabaseStore clove first
    // populates the cache, then the SYN sees it.
    sequence
        .push(i2pr_proto::EciesPayloadBlock::GarlicClove(
            database_store_clove.clone(),
        ))
        .map_err(EciesPayloadError::Codec)?;
    sequence
        .push(i2pr_proto::EciesPayloadBlock::GarlicClove(
            data_clove.clone(),
        ))
        .map_err(EciesPayloadError::Codec)?;
    sequence
        .encode_to_vec(crate::message::MAX_DESTINATION_PAYLOAD_BYTES, true)
        .map_err(EciesPayloadError::Codec)
}

/// Decodes the recipient-side `Data` body out of a decrypted
/// Garlic clove. The helper fails closed on any malformed sequence.
pub fn decode_data_clove(plaintext: &[u8]) -> Result<Vec<u8>, EciesPayloadError> {
    let clove = decode_decrypted_payload(plaintext)?;
    Ok(clove.message)
}

/// Convenience constructor that re-exports a builder for the inner
/// I2NP message. Tests use this to drive the recipient-side
/// dispatcher.
pub fn build_local_data_envelope(
    protocol_byte: u8,
    payload: &[u8],
    now_ms: u64,
) -> Result<I2npMessage, SendError> {
    let _ = protocol_byte;
    let body = i2pr_proto::I2npBody::Data(OpaqueMessageBody {
        payload: DeferredPayload::new(payload.to_vec(), MAX_I2NP_PAYLOAD_SIZE)
            .map_err(SendError::DataCodec)?,
    });
    I2npMessage::new_standard(0, Date::from_millis(now_ms), body).map_err(SendError::DataCodec)
}

// Silence unused imports for modules the Phase H dispatch layer
// will pull in once we add the inbound surface.
#[allow(dead_code)]
fn _silence_tunnel_unused(
    _: &EstablishedTunnel,
    _: &LayerKeys,
    _: &TunnelLifetime,
    _: &TunnelId,
    _: &Hash,
) {
}

// Silence unused imports for the Phase G typed router-delivery
// boundary helper.
#[allow(dead_code)]
fn _silence_crypto_unused(_: &EciesX25519BuildCryptography) {}

#[allow(dead_code)]
fn _silence_tunnel_data_unused(_: &TunnelDataMessage) {}

// Avoid `unused` lint for items brought in only when the inbound
// dispatcher module extends this crate in a follow-up commit.
#[allow(dead_code)]
fn _silence_reply_path(_: &dyn ReplyPathProvider) -> Option<ReplyPath> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_config_enforces_ceilings() {
        assert!(matches!(
            DestinationRoutingConfig::try_new(257, 32, 60, 64),
            Err(DestinationRoutingError::RemoteLookupBudgetExceeded)
        ));
        assert!(matches!(
            DestinationRoutingConfig::try_new(64, 65, 60, 64),
            Err(DestinationRoutingError::PendingOutboundBudgetExceeded)
        ));
        assert!(matches!(
            DestinationRoutingConfig::try_new(64, 32, 601, 64),
            Err(DestinationRoutingError::InvalidLeaseSafetyMargin)
        ));
        assert!(matches!(
            DestinationRoutingConfig::try_new(64, 32, 60, 0),
            Err(DestinationRoutingError::ZeroActiveRemotes)
        ));
        assert!(matches!(
            DestinationRoutingConfig::try_new(64, 32, 60, 257),
            Err(DestinationRoutingError::ActiveRemoteBudgetExceeded)
        ));
    }

    #[test]
    fn routing_state_initially_empty() {
        let routing = DestinationRouting::new(DestinationRoutingConfig::balanced());
        assert_eq!(routing.active_remote_count(), 0);
        assert_eq!(routing.lease_set2_store().len(), 0);
    }

    fn sticky_pin_lease_set2(
        identity: &crate::DestinationIdentity,
        leases: &[(u32, u64)],
    ) -> ValidatedLeaseSet2 {
        let sources: Vec<crate::InboundLeaseSource> = leases
            .iter()
            .map(|(tunnel_id, expires)| {
                crate::InboundLeaseSource::from_parts(
                    i2pr_tunnel::TunnelSlot::from_raw(*tunnel_id),
                    i2pr_proto::Hash::from_bytes([0x11; 32]),
                    *tunnel_id,
                    *expires,
                    *expires,
                )
            })
            .collect();
        let signed =
            crate::build_signed_lease_set2(identity, &sources, 1_000).expect("signed lease set");
        ValidatedLeaseSet2::from_lease_set2(
            signed,
            Some(identity.id().as_netdb_key()),
            i2pr_netdb::LeaseSet2ValidationContext::new(1_000),
        )
        .expect("validated lease set")
    }

    fn pinned(remote: DestinationHash, tunnel_id: u32, expiration_seconds: u32) -> SelectedLease {
        SelectedLease {
            destination_hash: remote.as_hash().copy(),
            gateway_router_hash: i2pr_proto::Hash::from_bytes([0x11; 32]),
            tunnel_id,
            lease_expiration_seconds: expiration_seconds,
            lease_set2_published_seconds: 1_000,
        }
    }

    #[test]
    fn a_pinned_lease_serves_every_send_until_it_leaves_the_lease_set() {
        use rand_chacha::ChaCha8Rng;
        use rand_core::SeedableRng;
        let mut rng = ChaCha8Rng::seed_from_u64(0x53);
        let identity = crate::DestinationIdentity::generate(&mut rng).expect("destination");
        let validated = sticky_pin_lease_set2(&identity, &[(100, 2_000), (200, 1_030)]);
        let remote = validated.key();
        let mut routing = DestinationRouting::new(
            DestinationRoutingConfig::try_new(64, 32, 60, 64).expect("config"),
        );
        routing
            .install_remote_lease_set2(validated)
            .expect("install resolved remote lease set");
        // The safety margin excludes the 1_030 lease at this instant, so
        // an unpinned selection can only return tunnel 100.
        let selected = routing
            .select_lease(remote, 1_000, &mut rng)
            .expect("unpinned selection");
        assert_eq!(selected.tunnel_id, 100);
        // The pin is set by a lease replacement and serves every send,
        // not only the next composed one.
        routing.pin_outbound_lease(remote, pinned(remote, 200, 1_030));
        for _ in 0..2 {
            let selected = routing
                .select_lease(remote, 1_000, &mut rng)
                .expect("pinned selection");
            assert_eq!(selected.tunnel_id, 200);
        }
        // The pin expires with its own lease, not with the record.
        let selected = routing
            .select_lease(remote, 1_030, &mut rng)
            .expect("expired pin selection");
        assert_eq!(selected.tunnel_id, 100);
        // A LeaseSet2 that no longer carries the pinned tunnel drops the
        // pin, so the next send follows the new record.
        routing.pin_outbound_lease(remote, pinned(remote, 100, 2_000));
        routing
            .install_remote_lease_set2(sticky_pin_lease_set2(&identity, &[(300, 3_000)]))
            .expect("reinstall without the pinned tunnel");
        let selected = routing
            .select_lease(remote, 1_000, &mut rng)
            .expect("selection after the pinned tunnel left");
        assert_eq!(selected.tunnel_id, 300);
        // Dropping the remote clears the pin with the destination.
        routing.pin_outbound_lease(remote, pinned(remote, 300, 3_000));
        assert!(routing.forget_remote(remote));
        assert!(matches!(
            routing.select_lease(remote, 1_000, &mut rng),
            Err(SendError::LeaseSet2LookupPending)
        ));
    }

    #[test]
    fn encode_database_store_clove_round_trips_through_short_transport() {
        // Build a placeholder LS2 just to exercise the envelope
        // encoder. We do not validate signatures here because the
        // helper never inspects the LS2 contents.
        use i2pr_crypto::RouterIdentityBundle;
        use i2pr_proto::{
            CryptoKeyType, Date32, LeaseSet2EncryptionKey, LeaseSet2Flags, LeaseSet2Header, Mapping,
        };
        use rand_chacha::ChaCha8Rng;
        use rand_core::SeedableRng;
        let mut rng = ChaCha8Rng::seed_from_u64(0x33);
        let bundle = RouterIdentityBundle::generate(&mut rng).expect("bundle");
        let destination =
            i2pr_proto::Destination::new(bundle.identity().key_and_cert().clone()).expect("dest");
        let header = LeaseSet2Header::new(destination, 1_000, 60, LeaseSet2Flags::from_raw(0))
            .expect("header");
        let encryption_keys =
            vec![LeaseSet2EncryptionKey::new(CryptoKeyType::X25519, vec![0x55; 32]).expect("key")];
        let leases = vec![i2pr_proto::Lease2::new(
            i2pr_proto::Hash::from_bytes([0x11; 32]),
            1,
            Date32::from_seconds(1_200),
        )];
        let placeholder =
            i2pr_proto::SignatureValue::new(i2pr_crypto::ROUTER_SIGNING_KEY_TYPE, vec![0u8; 64])
                .expect("placeholder");
        let ls2 = LeaseSet2::new(
            header,
            Mapping::empty(),
            encryption_keys,
            leases,
            placeholder,
        )
        .expect("ls2");
        let bytes = encode_database_store_clove(&ls2, 0x5151_5151, 1_260).expect("encode");
        let decoded =
            I2npMessage::decode_short_transport(&bytes, MAX_I2NP_PAYLOAD_SIZE).expect("decode");
        assert!(matches!(
            decoded.body(),
            i2pr_proto::I2npBody::DatabaseStore(_)
        ));
        // The bundled clove is a real I2NP message: the reference
        // validates the wall-clock expiry, so the short-transport
        // header must carry the supplied id and expiry.
        assert_eq!(&bytes[1..5], &0x5151_5151_u32.to_be_bytes());
        assert_eq!(&bytes[5..9], &1_260_u32.to_be_bytes());
    }

    #[test]
    fn outbound_lease_pin_accessor_round_trips() {
        let routing = DestinationRouting::new(DestinationRoutingConfig::balanced());
        let remote = DestinationHash::from_hash(i2pr_proto::Hash::from_bytes([0x5e; 32]));
        assert!(routing.outbound_lease_pin(remote).is_none());
        let lease = pinned(remote, 200, 1_030);
        routing.pin_outbound_lease(remote, lease);
        assert_eq!(routing.outbound_lease_pin(remote), Some(lease));
        routing.clear_outbound_lease_pin(remote);
        assert!(routing.outbound_lease_pin(remote).is_none());
    }
}
