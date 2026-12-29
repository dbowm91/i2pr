//! Destination-owned inbound dispatch and authenticated Garlic
//! processing.
//!
//! The dispatcher receives a recovered I2NP envelope from the local
//! inbound endpoint, classifies the raw ECIES encrypted data through
//! the local destination's [`EciesSessionManager`], and routes the
//! resulting cloves to the owning destination only after session
//! authentication succeeds. There is no legacy message-type byte:
//! classification is structure- and tag-driven, never inferred from
//! a magic first byte.
//!
//! Owns the bound New Session processing order:
//!
//! ```text
//! authenticate/decrypt NS
//!  -> obtain authenticated A static X25519 key
//!  -> decode all payload blocks
//!  -> find bundled DatabaseStore(Standard LeaseSet2)
//!  -> validate LS2 signature/time/structure/leases under its own
//!     contained Destination hash
//!  -> verify LS2 usable type-4 X25519 key == authenticated static key
//!  -> only then bind provisional state to A DestinationHash
//!  -> make validated A LS2 available to reverse routing
//! ```
//!
//! The remote identity is derived exclusively from the validated
//! bundled LeaseSet2's contained Destination. It is never taken from
//! NS static-key bytes, an NSR tag, or an ES tag. When the binding
//! fails the retained New Session Reply context is dropped so no
//! reply can be emitted for an unbindable session.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, VecDeque};

use i2pr_netdb::{
    DestinationHash, LeaseSet2Store, LeaseSet2ValidationContext, LeaseSet2ValidationError,
    ValidatedLeaseSet2,
};
use i2pr_proto::{
    CodecError, EciesPayloadBlock, EciesPayloadSequence, GarlicCloveBlock, GarlicDelivery, Hash,
    I2npBody, I2npMessage, MAX_I2NP_PAYLOAD_SIZE,
};

use crate::identity::DestinationId;
use crate::message::{DestinationPayload, PayloadError};
use crate::session::{
    ClassifiedInbound, ClassifiedUnknown, EciesPayloadError, EciesSessionError,
    EciesSessionManager, InboundTagProvenance,
};

/// Hard ceiling on the number of inbound destinations the dispatcher
/// can keep track of simultaneously.
pub const MAX_INBOUND_DESTINATIONS: usize = 256;

/// Hard ceiling on the aggregate pending payload bytes a single
/// inbound destination can retain.
pub const MAX_INBOUND_PAYLOAD_BYTES_PER_DESTINATION: usize = 512 * 1024;

/// Hard ceiling on the number of pending inbound application
/// payloads per destination. The dispatcher mirrors the
/// [`crate::config::MAX_PENDING_DESTINATION_MESSAGES`] ceiling
/// from the local destination policy.
pub const MAX_INBOUND_PENDING_MESSAGES: usize = 256;

/// Outcome of an inbound dispatch attempt.
#[derive(Debug)]
pub enum InboundDispatchOutcome {
    /// A bound New Session was authenticated and the sender's
    /// bundled LeaseSet2 was validated under its own contained
    /// Destination hash with a matching type-4 static key. The
    /// session is bound to the remote DestinationHash
    /// and the validated record is handed back for reverse-routing
    /// installation without any raw reparse.
    NewSessionProcessed {
        /// The owning local destination context that decrypted the
        /// message (selected before ECIES processing through the
        /// inbound tunnel ownership).
        local_destination: DestinationId,
        /// Remote peer identity after binding: the NetDB key derived
        /// from the Destination contained in the sender's validated
        /// LeaseSet2. Never derived from NS static-key bytes.
        remote_destination_hash: DestinationHash,
        /// The validated sender Standard LeaseSet2 ready to install
        /// into the local [`crate::routing::DestinationRouting`] for
        /// reverse routing.
        validated_remote_lease_set2: Box<ValidatedLeaseSet2>,
        /// Number of cloves the dispatcher surfaced.
        clove_count: usize,
    },
    /// An Existing Session message was successfully decrypted and
    /// the cloves were surfaced.
    ExistingSessionProcessed {
        /// The sender's X25519 static public key (the paired session
        /// identity).
        remote_static_public: [u8; i2pr_crypto::X25519_KEY_LENGTH],
        /// The sender's DestinationHash when the dispatcher can bind
        /// it against previously validated knowledge; `None` when no
        /// validated record carries that static key yet.
        sender_destination: Option<DestinationHash>,
        /// Number of cloves the dispatcher surfaced.
        clove_count: usize,
    },
    /// A New Session Reply was authenticated and the local pending
    /// handshake was matched through its retained reply tag/context.
    NewSessionReplyProcessed {
        /// The remote X25519 static public key the pending handshake
        /// was bound to at initiation time.
        remote_static_public: [u8; i2pr_crypto::X25519_KEY_LENGTH],
        /// The sender's DestinationHash when the dispatcher can bind
        /// it against previously validated knowledge; `None` when no
        /// validated record carries that static key yet.
        sender_destination: Option<DestinationHash>,
        /// Number of cloves the dispatcher surfaced.
        clove_count: usize,
    },
    /// The inbound message could not be authenticated or processed.
    Rejected(InboundDispatchError),
}

impl core::fmt::Display for InboundDispatchOutcome {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NewSessionProcessed {
                remote_destination_hash,
                clove_count,
                ..
            } => write!(
                formatter,
                "new session processed ({clove_count} cloves, remote {remote_destination_hash:?})"
            ),
            Self::ExistingSessionProcessed { clove_count, .. } => write!(
                formatter,
                "existing session processed ({clove_count} cloves)"
            ),
            Self::NewSessionReplyProcessed { clove_count, .. } => write!(
                formatter,
                "new session reply processed ({clove_count} cloves)"
            ),
            Self::Rejected(error) => write!(formatter, "rejected: {error}"),
        }
    }
}

/// Typed codec failures surfaced through [`InboundDispatchError::Codec`].
#[derive(Debug, Eq, PartialEq)]
pub enum InboundDispatchCodecFailure {
    /// The standard I2NP decoder rejected the bytes.
    I2np(i2pr_proto::CodecError),
    /// The ECIES message decoder rejected the bytes.
    Ecies(i2pr_crypto::EciesError),
    /// Ad hoc dispatch rejection text.
    Detail(String),
}

impl core::fmt::Display for InboundDispatchCodecFailure {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::I2np(error) => write!(formatter, "{error:?}"),
            Self::Ecies(error) => write!(formatter, "{error:?}"),
            Self::Detail(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for InboundDispatchCodecFailure {}

impl From<i2pr_proto::CodecError> for InboundDispatchCodecFailure {
    fn from(error: i2pr_proto::CodecError) -> Self {
        Self::I2np(error)
    }
}

impl From<i2pr_crypto::EciesError> for InboundDispatchCodecFailure {
    fn from(error: i2pr_crypto::EciesError) -> Self {
        Self::Ecies(error)
    }
}

/// Typed inbound dispatch failures.
#[derive(Debug)]
pub enum InboundDispatchError {
    /// The supplied envelope is not an I2NP `Garlic` message.
    NotGarlic,
    /// The I2NP codec rejected the envelope bytes.
    Codec(InboundDispatchCodecFailure),
    /// The encrypted envelope is shorter than the smallest valid
    /// ECIES message.
    EnvelopeTooShort {
        /// Observed byte count.
        actual: usize,
        /// Smallest acceptable byte count.
        minimum: usize,
    },
    /// The Garlic flag byte is unsupported.
    UnsupportedGarlicFlag(u8),
    /// The ECIES session manager rejected the message.
    Session(EciesSessionError),
    /// The ECIES payload block codec rejected the decrypted
    /// plaintext.
    Payload(EciesPayloadError),
    /// A bound New Session carried no bundled sender LeaseSet2 or
    /// more than one ambiguous candidate; the repliable M6 path
    /// requires exactly one.
    MissingSenderLeaseSet2,
    /// A bundled sender LeaseSet2 failed validation under its own
    /// contained Destination hash.
    LeaseSet2Validation(LeaseSet2ValidationError),
    /// The bundled sender LeaseSet2 is valid but its usable type-4
    /// X25519 key does not match the authenticated NS static key;
    /// the binding is rejected and no reply may be sent. The New
    /// Session binding order forbids a reply for an unbindable session.
    SenderKeyMismatch,
    /// The destination hash in the clove delivery instructions does
    /// not match any registered local destination.
    UnknownDestination(DestinationHash),
    /// The destination already received this exact New Session
    /// message and the dispatcher is suppressing the duplicate.
    DuplicateReplay,
    /// The local application queue refused the payload.
    QueueFull(PayloadError),
}

impl core::fmt::Display for InboundDispatchError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotGarlic => formatter.write_str("envelope is not an I2NP Garlic body"),
            Self::Codec(failure) => write!(formatter, "I2NP codec: {failure}"),
            Self::EnvelopeTooShort { actual, minimum } => write!(
                formatter,
                "encrypted envelope too short: {actual} bytes, minimum {minimum}"
            ),
            Self::UnsupportedGarlicFlag(flag) => {
                write!(formatter, "unsupported Garlic flag {flag}")
            }
            Self::Session(error) => write!(formatter, "ECIES session: {error}"),
            Self::Payload(error) => write!(formatter, "ECIES payload: {error}"),
            Self::MissingSenderLeaseSet2 => {
                formatter.write_str("bound New Session carried no unambiguous bundled LeaseSet2")
            }
            Self::LeaseSet2Validation(error) => {
                write!(formatter, "bundled LeaseSet2 validation: {error}")
            }
            Self::SenderKeyMismatch => write!(
                formatter,
                "bundled LeaseSet2 type-4 key does not match the authenticated NS static key"
            ),
            Self::UnknownDestination(hash) => {
                write!(formatter, "unknown local destination {hash:?}")
            }
            Self::DuplicateReplay => formatter.write_str("duplicate New Session suppressed"),
            Self::QueueFull(error) => write!(formatter, "payload queue: {error}"),
        }
    }
}

impl std::error::Error for InboundDispatchError {}

impl From<InboundDispatchCodecFailure> for InboundDispatchError {
    fn from(failure: InboundDispatchCodecFailure) -> Self {
        Self::Codec(failure)
    }
}

impl From<CodecError> for InboundDispatchError {
    fn from(error: CodecError) -> Self {
        Self::Codec(error.into())
    }
}

/// Dispatcher-owned application queue. The queue matches
/// [`crate::message::BoundedPayloadQueue`] semantics but is private
/// to the dispatcher and never shares a reference with the local
/// destination runtime.
#[derive(Debug)]
struct InboundApplicationQueue {
    pending: VecDeque<DestinationPayload>,
    queued_bytes: usize,
    max_messages: usize,
    max_bytes: usize,
}

impl InboundApplicationQueue {
    fn new(max_messages: usize, max_bytes: usize) -> Self {
        Self {
            pending: VecDeque::new(),
            queued_bytes: 0,
            max_messages,
            max_bytes,
        }
    }

    fn push(&mut self, payload: DestinationPayload) -> Result<(), PayloadError> {
        if self.pending.len() >= self.max_messages {
            return Err(PayloadError::QueueFull {
                queued: self.pending.len(),
                maximum: self.max_messages,
            });
        }
        let projected = self.queued_bytes + payload.len();
        if projected > self.max_bytes {
            return Err(PayloadError::QueueBytesExceeded {
                projected,
                maximum: self.max_bytes,
            });
        }
        self.queued_bytes = projected;
        self.pending.push_back(payload);
        Ok(())
    }

    fn pop(&mut self) -> Option<DestinationPayload> {
        // FIFO like `BoundedPayloadQueue` (the oldest
        // payload first), so bundled replies deliver in wire order.
        let payload = self.pending.pop_front()?;
        self.queued_bytes = self.queued_bytes.saturating_sub(payload.len());
        Some(payload)
    }

    fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether the queue can admit `extra_messages` more payloads
    /// totaling `extra_bytes` without breaching either ceiling.
    /// Mirrors [`Self::push`] exactly so batch admission is atomic:
    /// a batch that fits here routes infallibly below.
    fn can_hold(&self, extra_messages: usize, extra_bytes: usize) -> bool {
        self.pending.len().saturating_add(extra_messages) <= self.max_messages
            && self.queued_bytes.saturating_add(extra_bytes) <= self.max_bytes
    }

    fn release_all(&mut self) -> usize {
        let count = self.pending.len();
        self.pending.clear();
        self.queued_bytes = 0;
        count
    }
}

/// Per-destination inbound dispatch state.
#[derive(Debug)]
struct InboundDestinationState {
    /// Owning local destination id; retained for diagnostics and
    /// for atomically removing the matching hash binding when the
    /// destination is unregistered.
    #[allow(dead_code)]
    destination_id: DestinationId,
    queue: InboundApplicationQueue,
    /// Validated sender-side LeaseSet2 records this destination
    /// accepted from bound New Sessions, keyed by the remote
    /// DestinationHash derived from each record's own contained
    /// Destination.
    accepted_lease_set2: BTreeMap<DestinationHash, ValidatedLeaseSet2>,
}

impl InboundDestinationState {
    fn new(destination_id: DestinationId) -> Self {
        Self {
            destination_id,
            queue: InboundApplicationQueue::new(
                MAX_INBOUND_PENDING_MESSAGES,
                MAX_INBOUND_PAYLOAD_BYTES_PER_DESTINATION,
            ),
            accepted_lease_set2: BTreeMap::new(),
        }
    }
}

/// Structure-driven inbound ECIES form that produced an
/// authentication failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InboundEciesForm {
    /// The New Session Reply branch selected by a pending reply tag.
    NewSessionReply,
    /// The Existing Session branch selected by a paired inbound tag
    /// window.
    ExistingSession,
    /// The Candidate/unknown New Session branch selected by an
    /// unmatched tag and the candidate length floor.
    CandidateNewSession,
}

impl InboundEciesForm {
    /// Every form in fixed order.
    pub const ALL: [Self; 3] = [
        Self::NewSessionReply,
        Self::ExistingSession,
        Self::CandidateNewSession,
    ];

    /// Returns the stable sanitized label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::NewSessionReply => "new-session-reply",
            Self::ExistingSession => "existing-session",
            Self::CandidateNewSession => "new-session-candidate",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::NewSessionReply => 0,
            Self::ExistingSession => 1,
            Self::CandidateNewSession => 2,
        }
    }
}

/// Cumulative inbound ECIES authentication failures by form.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InboundAuthenticationFailureCounts {
    counts: [u64; 3],
}

impl InboundAuthenticationFailureCounts {
    /// Returns the count for one form.
    pub const fn count(&self, form: InboundEciesForm) -> u64 {
        self.counts[form.index()]
    }

    /// Returns the total across all forms.
    pub fn total(&self) -> u64 {
        self.counts.iter().copied().fold(0_u64, u64::saturating_add)
    }

    /// Returns the per-form increase since `earlier`.
    pub fn delta_since(&self, earlier: &Self) -> Self {
        let mut delta = Self::default();
        for form in InboundEciesForm::ALL {
            delta.counts[form.index()] = self.count(form).saturating_sub(earlier.count(form));
        }
        delta
    }

    fn increment(&mut self, form: InboundEciesForm) {
        let slot = &mut self.counts[form.index()];
        *slot = slot.saturating_add(1);
    }
}

/// Cumulative inbound ECIES authentication failures by local tag
/// provenance.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InboundAuthenticationFailureProvenanceCounts {
    counts: [u64; 9],
}

impl InboundAuthenticationFailureProvenanceCounts {
    /// Returns the count for one provenance label.
    pub const fn count(&self, provenance: InboundTagProvenance) -> u64 {
        self.counts[provenance.index()]
    }

    /// Returns the total across all provenance labels.
    pub fn total(&self) -> u64 {
        self.counts.iter().copied().fold(0_u64, u64::saturating_add)
    }

    /// Returns the per-provenance increase since `earlier`.
    pub fn delta_since(&self, earlier: &Self) -> Self {
        let mut delta = Self::default();
        for provenance in InboundTagProvenance::ALL {
            delta.counts[provenance.index()] = self
                .count(provenance)
                .saturating_sub(earlier.count(provenance));
        }
        delta
    }

    fn increment(&mut self, provenance: InboundTagProvenance) {
        let slot = &mut self.counts[provenance.index()];
        *slot = slot.saturating_add(1);
    }
}

/// Bounded dispatcher that owns one inbound queue per registered
/// destination and one sender-session-key per accepted New Session.
#[derive(Debug)]
pub struct DestinationDispatcher {
    /// Map keyed by the local destination's [`DestinationId`] —
    /// the dispatcher routes every recovered clove to exactly one
    /// destination context.
    destinations: BTreeMap<DestinationId, InboundDestinationState>,
    /// Reverse map from the local destination's
    /// [`i2pr_netdb::DestinationHash`] to the local
    /// [`DestinationId`]. The dispatcher uses the binding to look up
    /// the owning destination for every accepted Garlic clove.
    destination_hashes: BTreeMap<DestinationHash, DestinationId>,
    /// Cumulative ECIES authentication failures by inbound form.
    authentication_failures: InboundAuthenticationFailureCounts,
    /// Cumulative ECIES authentication failures by local tag provenance.
    authentication_failure_provenance: InboundAuthenticationFailureProvenanceCounts,
}

/// Decrypted clove set extracted from one authenticated payload.
struct DecryptedCloves {
    application_clove: GarlicCloveBlock,
    /// Every non-LeaseSet2 data clove in wire order. Single-clove
    /// payloads carry exactly one (identical to
    /// `application_clove`); bundled replies carry one
    /// per bundled application payload.
    application_cloves: Vec<GarlicCloveBlock>,
    clove_count: usize,
    /// Bundled DatabaseStore LeaseSet2 candidates found in the
    /// payload sequence.
    sender_lease_set2s: Vec<i2pr_proto::LeaseSet2>,
}

impl DestinationDispatcher {
    /// Constructs an empty dispatcher.
    pub fn new() -> Self {
        Self {
            destinations: BTreeMap::new(),
            destination_hashes: BTreeMap::new(),
            authentication_failures: InboundAuthenticationFailureCounts::default(),
            authentication_failure_provenance:
                InboundAuthenticationFailureProvenanceCounts::default(),
        }
    }

    /// Returns the cumulative inbound ECIES authentication failures
    /// keyed by the structure-driven form that produced them.
    pub fn authentication_failure_counts(&self) -> InboundAuthenticationFailureCounts {
        self.authentication_failures
    }

    /// Returns the cumulative inbound ECIES authentication failures
    /// keyed by local tag provenance.
    pub fn authentication_failure_provenance_counts(
        &self,
    ) -> InboundAuthenticationFailureProvenanceCounts {
        self.authentication_failure_provenance
    }

    /// Records one ECIES authentication failure when the session
    /// acceptance error is exactly `AuthenticationFailed`.
    fn note_authentication_failure(
        &mut self,
        form: InboundEciesForm,
        provenance: InboundTagProvenance,
        error: &EciesSessionError,
    ) {
        if matches!(
            error,
            EciesSessionError::Ecies(i2pr_crypto::EciesError::AuthenticationFailed)
        ) {
            self.authentication_failures.increment(form);
            self.authentication_failure_provenance.increment(provenance);
        }
    }

    /// Returns the number of registered inbound destinations.
    pub fn destination_count(&self) -> usize {
        self.destinations.len()
    }

    /// Returns the queued payload count for a single destination.
    pub fn queued_payloads(&self, destination: DestinationId) -> usize {
        self.destinations
            .get(&destination)
            .map(|state| state.queue.len())
            .unwrap_or(0)
    }

    /// Returns the next queued application payload for the supplied
    /// destination, if any. The dispatcher pops the oldest payload.
    pub fn pop_payload(&mut self, destination: DestinationId) -> Option<DestinationPayload> {
        self.destinations
            .get_mut(&destination)
            .and_then(|state| state.queue.pop())
    }

    /// Registers a local destination. Duplicate registrations are
    /// rejected to keep the dispatch table consistent.
    pub fn register_destination(
        &mut self,
        destination: DestinationId,
    ) -> Result<(), InboundDispatchError> {
        if self.destinations.len() >= MAX_INBOUND_DESTINATIONS {
            return Err(InboundDispatchError::QueueFull(PayloadError::QueueFull {
                queued: self.destinations.len(),
                maximum: MAX_INBOUND_DESTINATIONS,
            }));
        }
        if self.destinations.contains_key(&destination) {
            return Err(InboundDispatchError::Codec(
                InboundDispatchCodecFailure::Detail(format!(
                    "destination {destination:?} already registered"
                )),
            ));
        }
        self.destinations
            .insert(destination, InboundDestinationState::new(destination));
        Ok(())
    }

    /// Binds the supplied destination hash to the supplied
    /// registered local destination. The dispatcher uses the binding
    /// to look up the owning destination for every accepted Garlic
    /// clove. Replacing an existing binding fails closed to keep the
    /// ownership table consistent.
    pub fn bind_destination_hash(
        &mut self,
        destination: DestinationId,
        hash: DestinationHash,
    ) -> Result<(), InboundDispatchError> {
        if !self.destinations.contains_key(&destination) {
            return Err(InboundDispatchError::UnknownDestination(hash));
        }
        self.destination_hashes.insert(hash, destination);
        Ok(())
    }

    /// Removes a local destination and releases its queue. The
    /// matching hash bindings are removed atomically.
    pub fn unregister_destination(&mut self, destination: DestinationId) -> usize {
        self.destination_hashes
            .retain(|_, bound| *bound != destination);
        self.destinations
            .remove(&destination)
            .map(|mut state| state.queue.release_all())
            .unwrap_or(0)
    }

    /// Processes one inbound `I2npMessage` carrying a `Garlic`
    /// body. The dispatcher fails closed on every malformed input,
    /// passes the raw ECIES encrypted data to the session manager's
    /// structure-driven classifier, and processes payload blocks
    /// only after session authentication succeeds.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_garlic_envelope(
        &mut self,
        session: &mut EciesSessionManager,
        local_id: DestinationId,
        local_static_secret: &[u8; i2pr_crypto::X25519_KEY_LENGTH],
        local_static_public: &[u8; i2pr_crypto::X25519_KEY_LENGTH],
        now_seconds: u32,
        envelope: &I2npMessage,
        lease_set2_store: &mut LeaseSet2Store,
    ) -> InboundDispatchOutcome {
        let bytes = match envelope.body() {
            I2npBody::Garlic(body) => body.payload.as_bytes().to_vec(),
            _ => return InboundDispatchOutcome::Rejected(InboundDispatchError::NotGarlic),
        };
        if bytes.is_empty() {
            return InboundDispatchOutcome::Rejected(InboundDispatchError::Codec(
                InboundDispatchCodecFailure::Detail("empty Garlic payload".to_owned()),
            ));
        }
        let classified = session.classify(&bytes);
        match classified {
            ClassifiedInbound::NewSessionReply => {
                let mut tag = [0_u8; 8];
                if bytes.len() >= 8 {
                    tag.copy_from_slice(&bytes[..8]);
                }
                let accepted = if session.pending_reply_is_hybrid(&tag) {
                    let reply_parsed = match i2pr_crypto::HybridNewSessionReplyMessage::decode(
                        &bytes,
                        MAX_I2NP_PAYLOAD_SIZE,
                    ) {
                        Ok(message) => message,
                        Err(error) => {
                            return InboundDispatchOutcome::Rejected(InboundDispatchError::Codec(
                                error.into(),
                            ));
                        }
                    };
                    session.accept_hybrid_new_session_reply(
                        local_id,
                        local_static_secret,
                        &reply_parsed,
                        now_seconds,
                    )
                } else {
                    let reply_parsed = match i2pr_crypto::NewSessionReplyMessage::decode(
                        &bytes,
                        MAX_I2NP_PAYLOAD_SIZE,
                    ) {
                        Ok(message) => message,
                        Err(error) => {
                            return InboundDispatchOutcome::Rejected(InboundDispatchError::Codec(
                                error.into(),
                            ));
                        }
                    };
                    session.accept_new_session_reply(
                        local_id,
                        local_static_secret,
                        &reply_parsed,
                        now_seconds,
                    )
                };
                let accepted = match accepted {
                    Ok(accepted) => accepted,
                    Err(error) => {
                        self.note_authentication_failure(
                            InboundEciesForm::NewSessionReply,
                            InboundTagProvenance::PendingReplyLive,
                            &error,
                        );
                        return InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                            error,
                        ));
                    }
                };
                let sender_destination = self
                    .resolve_remote_destination(&accepted.remote_static_public, lease_set2_store);
                match self.process_existing_payload(local_id, &accepted.payload) {
                    Ok(clove_count) => InboundDispatchOutcome::NewSessionReplyProcessed {
                        remote_static_public: accepted.remote_static_public,
                        sender_destination,
                        clove_count,
                    },
                    Err(error) => InboundDispatchOutcome::Rejected(error),
                }
            }
            ClassifiedInbound::ExistingSession => {
                let parsed = match i2pr_crypto::ExistingSessionMessage::decode(
                    &bytes,
                    MAX_I2NP_PAYLOAD_SIZE,
                ) {
                    Ok(m) => m,
                    Err(error) => {
                        return InboundDispatchOutcome::Rejected(InboundDispatchError::Codec(
                            error.into(),
                        ));
                    }
                };
                let accepted = match session.accept_existing_session(&parsed) {
                    Ok(accepted) => accepted,
                    Err(error) => {
                        self.note_authentication_failure(
                            InboundEciesForm::ExistingSession,
                            InboundTagProvenance::PairedInboundLive,
                            &error,
                        );
                        return InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                            error,
                        ));
                    }
                };
                let sender_destination = self
                    .resolve_remote_destination(&accepted.remote_static_public, lease_set2_store);
                match self.process_existing_payload(local_id, &accepted.payload) {
                    Ok(clove_count) => InboundDispatchOutcome::ExistingSessionProcessed {
                        remote_static_public: accepted.remote_static_public,
                        sender_destination,
                        clove_count,
                    },
                    Err(error) => InboundDispatchOutcome::Rejected(error),
                }
            }
            ClassifiedInbound::CandidateNewSession | ClassifiedInbound::Unknown(_) => {
                if let ClassifiedInbound::Unknown(ClassifiedUnknown::TooShort { actual, minimum }) =
                    classified
                {
                    return InboundDispatchOutcome::Rejected(
                        InboundDispatchError::EnvelopeTooShort { actual, minimum },
                    );
                }
                let mut leading_tag = [0_u8; 8];
                leading_tag.copy_from_slice(&bytes[..8]);
                let rejection_provenance = session.inbound_tag_provenance(&leading_tag);
                let accepted = match session.accept_new_session_bytes(
                    local_id,
                    local_static_secret,
                    local_static_public,
                    &bytes,
                    now_seconds,
                ) {
                    Ok(accepted) => accepted,
                    Err(error) => {
                        self.note_authentication_failure(
                            InboundEciesForm::CandidateNewSession,
                            rejection_provenance,
                            &error,
                        );
                        return InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                            error,
                        ));
                    }
                };
                match self.process_bound_new_session_payload(
                    local_id,
                    &accepted,
                    now_seconds,
                    lease_set2_store,
                ) {
                    Ok(outcome) => outcome,
                    Err(error) => {
                        // A failed binding must never leave a
                        // sealable reply context behind — no NSR may be
                        // sent for an unbindable session.
                        session.drop_provisional_responder(&accepted.alice_static_public);
                        InboundDispatchOutcome::Rejected(error)
                    }
                }
            }
        }
    }

    /// Processing order for an authenticated inbound
    /// bound New Session: decode every payload block, require the
    /// bundled sender LeaseSet2, validate it under **its own**
    /// contained Destination hash, verify its usable type-4 X25519
    /// key equals the authenticated NS static key, and only then
    /// bind the session to the derived remote DestinationHash and
    /// hand the validated record back for reverse routing.
    fn process_bound_new_session_payload(
        &mut self,
        local_id: DestinationId,
        accepted: &crate::session::AcceptedNewSession,
        now_seconds: u32,
        lease_set2_store: &mut LeaseSet2Store,
    ) -> Result<InboundDispatchOutcome, InboundDispatchError> {
        let cloves = decode_cloves(&accepted.payload)?;
        // Exactly one bundled sender LeaseSet2 is required on the
        // repliable M6 path.
        let [sender_ls2] = cloves.sender_lease_set2s.as_slice() else {
            return Err(InboundDispatchError::MissingSenderLeaseSet2);
        };
        // Validate under the record's OWN contained Destination hash:
        // `expected_key = None` derives the NetDB key from the
        // embedded Destination instead of assuming the local
        // recipient's hash.
        let context = LeaseSet2ValidationContext::new(now_seconds);
        let validated = ValidatedLeaseSet2::from_lease_set2(sender_ls2.clone(), None, context)
            .map_err(InboundDispatchError::LeaseSet2Validation)?;
        let remote_destination_hash = validated.key();
        // The LS2 usable type-4 X25519 key must equal the
        // authenticated NS static key before the binding completes.
        let ls2_key = validated
            .lease_set2()
            .usable_x25519_key()
            .map_err(|_| InboundDispatchError::SenderKeyMismatch)?;
        if ls2_key.as_bytes() != accepted.alice_static_public {
            return Err(InboundDispatchError::SenderKeyMismatch);
        }
        // Binding succeeds: record the validated sender LS2 under the
        // derived remote DestinationHash and make the
        // record available to router-side routing through the typed
        // handoff store. No raw reparse happens later.
        self.record_accepted_lease_set2(local_id, remote_destination_hash, validated.clone());
        let _ = lease_set2_store.insert(validated.clone());
        // Local target ownership is selected before/independently of
        // the remote identity: the delivery instruction names the
        // local owner, and the sender identity stays separate
        //.
        let clove_count = cloves.clove_count;
        let has_application_data = cloves
            .application_cloves
            .iter()
            .any(|clove| extract_lease_set2_from_clove(clove).is_none());
        if has_application_data {
            self.route_application_clove(local_id, &cloves.application_clove)?;
        }
        Ok(InboundDispatchOutcome::NewSessionProcessed {
            local_destination: local_id,
            remote_destination_hash,
            validated_remote_lease_set2: Box::new(validated),
            clove_count,
        })
    }

    /// Processing for already-bound traffic (NSR and ES): the
    /// session identity was established during the handshake, so the
    /// payload needs no re-binding; cloves are routed to the owning
    /// local destination after authentication.
    fn process_existing_payload(
        &mut self,
        local_id: DestinationId,
        plaintext: &[u8],
    ) -> Result<usize, InboundDispatchError> {
        let cloves = decode_cloves(plaintext)?;
        // Bundled replies carry several application data
        // cloves; route every one in wire order. Admission is
        // atomic: the pre-count cap, the uniform-target check, and
        // the queue capacity check all run before the first push,
        // so a rejected bundle leaves no partial queue effect.
        // Single-clove traffic (all current senders) routes exactly
        // as before.
        if cloves.application_cloves.len() > crate::bundle::MAX_BUNDLED_DATA_CLOVES {
            return Err(InboundDispatchError::Payload(
                EciesPayloadError::TooManyDataCloves {
                    actual: cloves.application_cloves.len(),
                    maximum: crate::bundle::MAX_BUNDLED_DATA_CLOVES,
                },
            ));
        }
        let local_hash = *local_id.as_hash();
        for clove in &cloves.application_cloves {
            let target_hash = match clove.delivery {
                GarlicDelivery::Local => local_hash,
                GarlicDelivery::Destination(bytes) => Hash::from_bytes(bytes),
            };
            if target_hash != local_hash {
                return Err(InboundDispatchError::UnknownDestination(
                    DestinationHash::from_hash(target_hash),
                ));
            }
        }
        let state = self.destinations.get(&local_id).ok_or_else(|| {
            InboundDispatchError::UnknownDestination(DestinationHash::from_hash(local_hash))
        })?;
        let needed_bytes: usize = cloves
            .application_cloves
            .iter()
            .map(|clove| clove.message.len())
            .sum();
        if !state
            .queue
            .can_hold(cloves.application_cloves.len(), needed_bytes)
        {
            return Err(InboundDispatchError::QueueFull(PayloadError::QueueFull {
                queued: state.queue.len(),
                maximum: MAX_INBOUND_PENDING_MESSAGES,
            }));
        }
        for clove in &cloves.application_cloves {
            self.route_application_clove(local_id, clove)?;
        }
        Ok(cloves.clove_count)
    }

    /// Routes the application clove to the local owner named by the
    /// delivery instruction. `Local` delivery resolves to the
    /// tunnel-owned local destination context; a `Destination`
    /// instruction must name that same local destination. The sender
    /// identity is never consulted for local routing,
    /// and no trial decryption across local keys ever occurs because
    /// exactly one destination-scoped session manager decrypts.
    fn route_application_clove(
        &mut self,
        local_id: DestinationId,
        clove: &GarlicCloveBlock,
    ) -> Result<(), InboundDispatchError> {
        let target_hash = match clove.delivery {
            GarlicDelivery::Local => *local_id.as_hash(),
            GarlicDelivery::Destination(bytes) => Hash::from_bytes(bytes),
        };
        if target_hash != *local_id.as_hash() {
            return Err(InboundDispatchError::UnknownDestination(
                DestinationHash::from_hash(target_hash),
            ));
        }
        let local = self.destinations.get_mut(&local_id).ok_or_else(|| {
            InboundDispatchError::UnknownDestination(DestinationHash::from_hash(target_hash))
        })?;
        let payload = DestinationPayload::new(0, clove.message.clone())
            .map_err(InboundDispatchError::QueueFull)?;
        local
            .queue
            .push(payload)
            .map_err(InboundDispatchError::QueueFull)
    }

    /// Records a validated sender LeaseSet2 under the remote
    /// DestinationHash derived from the record's own contained
    /// Destination.
    fn record_accepted_lease_set2(
        &mut self,
        local_id: DestinationId,
        remote: DestinationHash,
        validated: ValidatedLeaseSet2,
    ) {
        if let Some(state) = self.destinations.get_mut(&local_id) {
            state.accepted_lease_set2.insert(remote, validated);
        }
    }

    /// Resolves a paired-session static key to a remote
    /// DestinationHash using previously validated knowledge only:
    /// first the accepted sender LeaseSet2 records, then the
    /// router-side LeaseSet2 cache. The static key bytes themselves
    /// are never hashed into a destination identity.
    fn resolve_remote_destination(
        &self,
        remote_static_public: &[u8; i2pr_crypto::X25519_KEY_LENGTH],
        lease_set2_store: &LeaseSet2Store,
    ) -> Option<DestinationHash> {
        for state in self.destinations.values() {
            for (hash, validated) in &state.accepted_lease_set2 {
                if let Ok(key) = validated.lease_set2().usable_x25519_key()
                    && key.as_bytes() == remote_static_public
                {
                    return Some(*hash);
                }
            }
        }
        lease_set2_store.iter().find_map(|(hash, validated)| {
            let key = validated.lease_set2().usable_x25519_key().ok()?;
            (key.as_bytes() == remote_static_public).then_some(*hash)
        })
    }

    /// Returns the count of accepted sender-side LeaseSet2 records
    /// across every registered destination.
    pub fn accepted_lease_set2_count(&self) -> usize {
        self.destinations
            .values()
            .map(|state| state.accepted_lease_set2.len())
            .sum()
    }

    /// Returns the validated sender LeaseSet2 recorded for the
    /// supplied remote DestinationHash, if any. This is the read side
    /// composition callers use for reverse routing.
    pub fn accepted_lease_set2_for(
        &self,
        local_id: DestinationId,
        remote: DestinationHash,
    ) -> Option<&ValidatedLeaseSet2> {
        self.destinations
            .get(&local_id)?
            .accepted_lease_set2
            .get(&remote)
    }
}

impl Default for DestinationDispatcher {
    fn default() -> Self {
        Self::new()
    }
}

/// Decodes the full ECIES payload sequence into its clove set: the
/// first Garlic Clove is the application carrier, later cloves are
/// counted and inspected for bundled DatabaseStore LeaseSet2
/// records.
fn decode_cloves(plaintext: &[u8]) -> Result<DecryptedCloves, InboundDispatchError> {
    // The sequence decoder runs without the leading-DateTime
    // requirement so New Session, New Session Reply, and Existing
    // Session payloads share one path.
    let sequence = EciesPayloadSequence::decode(plaintext, plaintext.len(), false)
        .map_err(EciesPayloadError::Codec)
        .map_err(InboundDispatchError::Payload)?;
    let mut application_clove: Option<GarlicCloveBlock> = None;
    let mut application_cloves = Vec::new();
    let mut first_clove: Option<GarlicCloveBlock> = None;
    let mut clove_count = 0_usize;
    let mut sender_lease_set2s = Vec::new();
    for block in sequence.blocks() {
        if let EciesPayloadBlock::GarlicClove(clove) = block {
            clove_count += 1;
            if first_clove.is_none() {
                first_clove = Some(clove.clone());
            }
            // The application clove is the first NON-LS2
            // clove. i2pd sends DatabaseStore(LS2) before the SYN
            // (`HandleECIESPayload` processes in order and the
            // Streaming SYN needs the LS2 cached first), so taking
            // the raw first clove would route the DatabaseStore into
            // the Streaming adapter (`NotI2npData`). Skipping LS2
            // cloves keeps both orders working (LS2-first for i2pd,
            // data-first for older local captures).
            if extract_lease_set2_from_clove(clove).is_none() {
                if application_clove.is_none() {
                    application_clove = Some(clove.clone());
                }
                // Bundled replies carry several data
                // cloves; every non-LS2 clove is application data
                // and routes in wire order.
                application_cloves.push(clove.clone());
            }
            if let Some(ls2) = extract_lease_set2_from_clove(clove) {
                sender_lease_set2s.push(ls2);
            }
        }
    }
    // Fallback: payload carried only LS2 cloves (or undecodable
    // bodies). Route the first clove so the downstream adapter
    // reports the typed body mismatch instead of a bare `NoClove`.
    let application_clove = application_clove.or(first_clove);
    let application_clove =
        application_clove.ok_or(InboundDispatchError::Payload(EciesPayloadError::NoClove))?;
    if application_cloves.is_empty() {
        application_cloves.push(application_clove.clone());
    }
    Ok(DecryptedCloves {
        application_clove,
        application_cloves,
        clove_count,
        sender_lease_set2s,
    })
}

/// Extract a LeaseSet2 out of a Garlic clove body when the inner I2NP
/// envelope is a `DatabaseStore(LeaseSet2)` short-transport message.
fn extract_lease_set2_from_clove(
    clove: &i2pr_proto::GarlicCloveBlock,
) -> Option<i2pr_proto::LeaseSet2> {
    let bytes = &clove.message;
    let envelope =
        i2pr_proto::I2npMessage::decode_short_transport(bytes, MAX_I2NP_PAYLOAD_SIZE).ok()?;
    match envelope.body() {
        i2pr_proto::I2npBody::DatabaseStore(store) => match &store.data {
            i2pr_proto::DatabaseStoreData::LeaseSet2(boxed) => Some(boxed.as_ref().clone()),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatcher_initially_empty() {
        let dispatcher = DestinationDispatcher::new();
        assert_eq!(dispatcher.destination_count(), 0);
        assert_eq!(dispatcher.accepted_lease_set2_count(), 0);
    }

    #[test]
    fn register_unregister_destinations() {
        let mut dispatcher = DestinationDispatcher::new();
        let destination = DestinationId::from_hash(i2pr_proto::Hash::from_bytes([0xAB; 32]));
        dispatcher
            .register_destination(destination)
            .expect("register");
        assert_eq!(dispatcher.destination_count(), 1);
        let released = dispatcher.unregister_destination(destination);
        assert_eq!(released, 0);
        assert_eq!(dispatcher.destination_count(), 0);
    }

    #[test]
    fn inbound_dispatch_codec_failure_variants_are_typed() {
        use i2pr_proto::CodecError;

        assert!(matches!(
            InboundDispatchCodecFailure::from(CodecError::Truncated {
                offset: 0,
                needed: 1,
                remaining: 0,
            }),
            InboundDispatchCodecFailure::I2np(CodecError::Truncated {
                offset: 0,
                needed: 1,
                remaining: 0,
            })
        ));
    }

    #[test]
    fn reject_non_garlic_envelope() {
        let mut dispatcher = DestinationDispatcher::new();
        let mut session = EciesSessionManager::new(crate::session::EciesSessionConfig::balanced());
        let local_id = DestinationId::from_hash(i2pr_proto::Hash::from_bytes([0x11; 32]));
        let envelope = i2pr_proto::I2npMessage::new_standard(
            1,
            i2pr_proto::Date::from_millis(0),
            i2pr_proto::I2npBody::DeliveryStatus(i2pr_proto::DeliveryStatusMessage::new(
                1,
                i2pr_proto::Date::from_millis(0),
            )),
        )
        .expect("envelope");
        let outcome = dispatcher.dispatch_garlic_envelope(
            &mut session,
            local_id,
            &[0u8; 32],
            &[0u8; 32],
            0,
            &envelope,
            &mut LeaseSet2Store::default(),
        );
        match outcome {
            InboundDispatchOutcome::Rejected(InboundDispatchError::NotGarlic) => {}
            other => panic!("expected NotGarlic, got {other:?}"),
        }
    }

    fn garlic_envelope(bytes: Vec<u8>) -> i2pr_proto::I2npMessage {
        use i2pr_proto::{
            Date, DeferredPayload, I2npBody, I2npMessage, MAX_I2NP_PAYLOAD_SIZE, OpaqueMessageBody,
        };
        I2npMessage::new_standard(
            1,
            Date::from_millis(0),
            I2npBody::Garlic(OpaqueMessageBody {
                payload: DeferredPayload::new(bytes, MAX_I2NP_PAYLOAD_SIZE)
                    .expect("garlic payload"),
            }),
        )
        .expect("garlic envelope")
    }

    fn corrupt_last_byte(mut bytes: Vec<u8>) -> Vec<u8> {
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        bytes
    }

    #[test]
    fn inbound_authentication_failure_form_counts_each_branch() {
        use crate::identity::DestinationIdentity;
        use crate::session::{EciesOutboundMessage, EciesSessionConfig, EciesSessionManager};
        use rand_chacha::ChaCha8Rng;
        use rand_core::SeedableRng;

        let mut rng = ChaCha8Rng::seed_from_u64(0x6310_0030);
        let alice = DestinationIdentity::generate(&mut rng).expect("alice");
        let bob = DestinationIdentity::generate(&mut rng).expect("bob");
        let now_seconds = 1_000_000_u32;
        let alice_hash = [0x11; 32];
        let bob_hash = [0x22; 32];

        assert_eq!(InboundEciesForm::ALL.len(), 3);
        assert_eq!(
            InboundEciesForm::NewSessionReply.label(),
            "new-session-reply"
        );
        assert_eq!(
            InboundEciesForm::ExistingSession.label(),
            "existing-session"
        );
        assert_eq!(
            InboundEciesForm::CandidateNewSession.label(),
            "new-session-candidate"
        );

        // New Session Reply branch: Alice has a pending handshake and the
        // reply tag selects it; the corrupted reply fails authentication.
        let mut alice_session = EciesSessionManager::new(EciesSessionConfig::balanced());
        let mut bob_session = EciesSessionManager::new(EciesSessionConfig::balanced());
        let outbound = alice_session
            .encrypt_to_remote(
                alice.id(),
                alice.static_secret_bytes(),
                &bob_hash,
                &bob.static_public_bytes(),
                &[0x33; 16],
                now_seconds,
                &mut rng,
            )
            .expect("alice initiates");
        let EciesOutboundMessage::NewSession { message } = outbound else {
            panic!("fresh handshake must be a bound New Session");
        };
        bob_session
            .accept_new_session(
                bob.id(),
                bob.static_secret_bytes(),
                &bob.static_public_bytes(),
                &message,
                now_seconds,
            )
            .expect("bob accepts");
        let reply = bob_session
            .seal_new_session_reply_for(
                bob.id(),
                bob.static_secret_bytes(),
                &alice.static_public_bytes(),
                &[0x44; 16],
                now_seconds,
                &mut rng,
            )
            .expect("bob seals reply");
        let reply_bytes = corrupt_last_byte(
            reply
                .message
                .expect("classical reply")
                .encode_to_vec(MAX_I2NP_PAYLOAD_SIZE)
                .expect("encode reply"),
        );
        let mut dispatcher = DestinationDispatcher::new();
        dispatcher
            .register_destination(alice.id())
            .expect("register alice");
        let before = dispatcher.authentication_failure_counts();
        let outcome = dispatcher.dispatch_garlic_envelope(
            &mut alice_session,
            alice.id(),
            alice.static_secret_bytes(),
            &alice.static_public_bytes(),
            now_seconds,
            &garlic_envelope(reply_bytes),
            &mut LeaseSet2Store::default(),
        );
        assert!(
            matches!(
                outcome,
                InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                    EciesSessionError::Ecies(i2pr_crypto::EciesError::AuthenticationFailed)
                ))
            ),
            "corrupted reply outcome: {outcome:?}"
        );
        let after = dispatcher.authentication_failure_counts();
        assert_eq!(after.count(InboundEciesForm::NewSessionReply), 1);
        assert_eq!(after.count(InboundEciesForm::ExistingSession), 0);
        assert_eq!(after.count(InboundEciesForm::CandidateNewSession), 0);
        assert_eq!(after.total(), 1);
        let delta = after.delta_since(&before);
        assert_eq!(delta.count(InboundEciesForm::NewSessionReply), 1);
        assert_eq!(delta.total(), 1);
        assert_eq!(before.total(), 0);

        // Existing Session branch: the tag is in Bob's paired inbound
        // window; the corrupted payload fails authentication.
        let mut alice_session = EciesSessionManager::new(EciesSessionConfig::balanced());
        let mut bob_session = EciesSessionManager::new(EciesSessionConfig::balanced());
        let outbound = alice_session
            .encrypt_to_remote(
                alice.id(),
                alice.static_secret_bytes(),
                &bob_hash,
                &bob.static_public_bytes(),
                &[0x33; 16],
                now_seconds,
                &mut rng,
            )
            .expect("alice initiates");
        let EciesOutboundMessage::NewSession { message } = outbound else {
            panic!("fresh handshake must be a bound New Session");
        };
        bob_session
            .accept_new_session(
                bob.id(),
                bob.static_secret_bytes(),
                &bob.static_public_bytes(),
                &message,
                now_seconds,
            )
            .expect("bob accepts");
        let reply = bob_session
            .seal_new_session_reply_for(
                bob.id(),
                bob.static_secret_bytes(),
                &alice.static_public_bytes(),
                &[0x44; 16],
                now_seconds,
                &mut rng,
            )
            .expect("bob seals reply");
        alice_session
            .accept_new_session_reply(
                alice.id(),
                alice.static_secret_bytes(),
                reply.message.as_ref().expect("classical reply"),
                now_seconds,
            )
            .expect("alice accepts reply");
        let outbound = alice_session
            .encrypt_to_remote(
                alice.id(),
                alice.static_secret_bytes(),
                &bob_hash,
                &bob.static_public_bytes(),
                &[0x55; 16],
                now_seconds,
                &mut rng,
            )
            .expect("alice existing session");
        let EciesOutboundMessage::Existing(message) = outbound else {
            panic!("paired session must produce an Existing Session message");
        };
        let existing_bytes = corrupt_last_byte(
            message
                .encode_to_vec(MAX_I2NP_PAYLOAD_SIZE)
                .expect("encode existing session"),
        );
        let mut dispatcher = DestinationDispatcher::new();
        dispatcher
            .register_destination(bob.id())
            .expect("register bob");
        let before = dispatcher.authentication_failure_counts();
        let outcome = dispatcher.dispatch_garlic_envelope(
            &mut bob_session,
            bob.id(),
            bob.static_secret_bytes(),
            &bob.static_public_bytes(),
            now_seconds,
            &garlic_envelope(existing_bytes),
            &mut LeaseSet2Store::default(),
        );
        assert!(
            matches!(
                outcome,
                InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                    EciesSessionError::Ecies(i2pr_crypto::EciesError::AuthenticationFailed)
                ))
            ),
            "corrupted existing session outcome: {outcome:?}"
        );
        let after = dispatcher.authentication_failure_counts();
        assert_eq!(after.count(InboundEciesForm::NewSessionReply), 0);
        assert_eq!(after.count(InboundEciesForm::ExistingSession), 1);
        assert_eq!(after.count(InboundEciesForm::CandidateNewSession), 0);
        assert_eq!(after.total(), 1);
        let delta = after.delta_since(&before);
        assert_eq!(delta.count(InboundEciesForm::ExistingSession), 1);
        assert_eq!(delta.total(), 1);

        // Candidate New Session branch: unknown tag selects the candidate
        // floor; the corrupted bound New Session fails authentication.
        let mut sender_session = EciesSessionManager::new(EciesSessionConfig::balanced());
        let outbound = sender_session
            .encrypt_to_remote(
                bob.id(),
                alice.static_secret_bytes(),
                &alice_hash,
                &bob.static_public_bytes(),
                &[0x66; 16],
                now_seconds,
                &mut rng,
            )
            .expect("candidate new session");
        let EciesOutboundMessage::NewSession { message } = outbound else {
            panic!("fresh sender must produce a bound New Session");
        };
        let candidate_bytes = corrupt_last_byte(
            message
                .encode_to_vec(MAX_I2NP_PAYLOAD_SIZE)
                .expect("encode bound new session"),
        );
        assert!(candidate_bytes.len() >= 112);
        let mut receiver_session = EciesSessionManager::new(EciesSessionConfig::balanced());
        let mut dispatcher = DestinationDispatcher::new();
        dispatcher
            .register_destination(bob.id())
            .expect("register bob");
        let before = dispatcher.authentication_failure_counts();
        let outcome = dispatcher.dispatch_garlic_envelope(
            &mut receiver_session,
            bob.id(),
            bob.static_secret_bytes(),
            &bob.static_public_bytes(),
            now_seconds,
            &garlic_envelope(candidate_bytes),
            &mut LeaseSet2Store::default(),
        );
        assert!(
            matches!(
                outcome,
                InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                    EciesSessionError::Ecies(i2pr_crypto::EciesError::AuthenticationFailed)
                ))
            ),
            "corrupted candidate outcome: {outcome:?}"
        );
        let after = dispatcher.authentication_failure_counts();
        assert_eq!(after.count(InboundEciesForm::NewSessionReply), 0);
        assert_eq!(after.count(InboundEciesForm::ExistingSession), 0);
        assert_eq!(after.count(InboundEciesForm::CandidateNewSession), 1);
        assert_eq!(after.total(), 1);
        let delta = after.delta_since(&before);
        assert_eq!(delta.count(InboundEciesForm::CandidateNewSession), 1);
        assert_eq!(delta.total(), 1);
    }

    #[test]
    fn inbound_authentication_failure_form_ignores_other_failures() {
        use crate::identity::DestinationIdentity;
        use crate::session::{EciesSessionConfig, EciesSessionManager};
        use i2pr_proto::{Date, DeliveryStatusMessage, I2npBody, I2npMessage};
        use rand_chacha::ChaCha8Rng;
        use rand_core::SeedableRng;

        let mut rng = ChaCha8Rng::seed_from_u64(0x6310_0031);
        let local = DestinationIdentity::generate(&mut rng).expect("local");
        let now_seconds = 1_000_000_u32;
        let mut session = EciesSessionManager::new(EciesSessionConfig::balanced());
        let mut dispatcher = DestinationDispatcher::new();
        dispatcher
            .register_destination(local.id())
            .expect("register local");

        let non_garlic = I2npMessage::new_standard(
            2,
            Date::from_millis(0),
            I2npBody::DeliveryStatus(DeliveryStatusMessage::new(1, Date::from_millis(0))),
        )
        .expect("non-garlic envelope");
        let outcome = dispatcher.dispatch_garlic_envelope(
            &mut session,
            local.id(),
            local.static_secret_bytes(),
            &local.static_public_bytes(),
            now_seconds,
            &non_garlic,
            &mut LeaseSet2Store::default(),
        );
        assert!(matches!(
            outcome,
            InboundDispatchOutcome::Rejected(InboundDispatchError::NotGarlic)
        ));
        assert_eq!(dispatcher.authentication_failure_counts().total(), 0);

        let too_short = garlic_envelope(vec![0u8; 12]);
        let outcome = dispatcher.dispatch_garlic_envelope(
            &mut session,
            local.id(),
            local.static_secret_bytes(),
            &local.static_public_bytes(),
            now_seconds,
            &too_short,
            &mut LeaseSet2Store::default(),
        );
        assert!(matches!(
            outcome,
            InboundDispatchOutcome::Rejected(InboundDispatchError::EnvelopeTooShort {
                actual: 12,
                minimum: 24,
            })
        ));
        assert_eq!(dispatcher.authentication_failure_counts().total(), 0);

        // A candidate-branch failure that is not an authentication failure
        // (zero Elligator2 representative) leaves the form counters at zero.
        let zero_candidate = garlic_envelope(vec![0u8; 112]);
        let outcome = dispatcher.dispatch_garlic_envelope(
            &mut session,
            local.id(),
            local.static_secret_bytes(),
            &local.static_public_bytes(),
            now_seconds,
            &zero_candidate,
            &mut LeaseSet2Store::default(),
        );
        assert!(
            matches!(
                outcome,
                InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                    EciesSessionError::Ecies(i2pr_crypto::EciesError::ElligatorDecode)
                ))
            ),
            "zero candidate outcome: {outcome:?}"
        );
        assert_eq!(dispatcher.authentication_failure_counts().total(), 0);
        assert_eq!(
            dispatcher
                .authentication_failure_provenance_counts()
                .total(),
            0
        );
    }

    #[test]
    fn stale_pending_reply_is_candidate_with_pending_reply_expired_provenance() {
        use crate::identity::DestinationIdentity;
        use crate::session::{EciesOutboundMessage, EciesSessionConfig, EciesSessionManager};
        use i2pr_crypto::EciesEphemeralRepresentative;
        use rand_chacha::ChaCha8Rng;
        use rand_core::SeedableRng;

        let now_seconds = 1_000_000_u32;
        let mut identity_rng = ChaCha8Rng::seed_from_u64(0x6320_0200);
        let alice = DestinationIdentity::generate(&mut identity_rng).expect("alice");
        let bob = DestinationIdentity::generate(&mut identity_rng).expect("bob");
        let bob_hash = [0x22; 32];

        let mut chosen = None;
        for attempt in 0..256_u64 {
            let mut rng = ChaCha8Rng::seed_from_u64(0x6320_0201_u64 ^ attempt);
            let mut alice_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let mut bob_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let outbound = alice_session
                .encrypt_to_remote(
                    alice.id(),
                    alice.static_secret_bytes(),
                    &bob_hash,
                    &bob.static_public_bytes(),
                    &[0x55; 16],
                    now_seconds,
                    &mut rng,
                )
                .expect("alice initiates");
            let EciesOutboundMessage::NewSession { message } = outbound else {
                panic!("fresh handshake must be a bound New Session");
            };
            bob_session
                .accept_new_session(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &bob.static_public_bytes(),
                    &message,
                    now_seconds,
                )
                .expect("bob accepts");
            let reply = bob_session
                .seal_new_session_reply_for(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &alice.static_public_bytes(),
                    &[0x5A; 48],
                    now_seconds,
                    &mut rng,
                )
                .expect("bob seals reply")
                .message
                .expect("classical reply");
            let reply_bytes = reply
                .encode_to_vec(MAX_I2NP_PAYLOAD_SIZE)
                .expect("encode reply");
            assert!(
                reply_bytes.len() >= 112,
                "reply must reach the candidate floor"
            );
            let mut representative = [0_u8; 32];
            representative.copy_from_slice(&reply_bytes[..32]);
            if i2pr_crypto::decode_representative(&EciesEphemeralRepresentative::from_bytes(
                representative,
            ))
            .is_err()
            {
                continue;
            }
            chosen = Some((alice_session, reply.tag, reply_bytes));
            break;
        }
        let (mut alice_session, reply_tag, reply_bytes) =
            chosen.expect("deterministic seed yields a valid candidate representative");
        assert_eq!(
            alice_session.inbound_tag_provenance(&reply_tag),
            InboundTagProvenance::PendingReplyLive
        );
        assert_eq!(alice_session.expire_pending_handshakes(now_seconds + 16), 1);
        assert_eq!(
            alice_session.inbound_tag_provenance(&reply_tag),
            InboundTagProvenance::PendingReplyExpired
        );
        assert!(matches!(
            alice_session.classify(&reply_bytes),
            ClassifiedInbound::CandidateNewSession
        ));

        let mut dispatcher = DestinationDispatcher::new();
        dispatcher
            .register_destination(alice.id())
            .expect("register alice");
        let forms_before = dispatcher.authentication_failure_counts();
        let provenance_before = dispatcher.authentication_failure_provenance_counts();
        let outcome = dispatcher.dispatch_garlic_envelope(
            &mut alice_session,
            alice.id(),
            alice.static_secret_bytes(),
            &alice.static_public_bytes(),
            now_seconds,
            &garlic_envelope(reply_bytes),
            &mut LeaseSet2Store::default(),
        );
        assert!(
            matches!(
                outcome,
                InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                    EciesSessionError::Ecies(i2pr_crypto::EciesError::AuthenticationFailed)
                ))
            ),
            "expired pending reply outcome: {outcome:?}"
        );
        let forms_after = dispatcher.authentication_failure_counts();
        let provenance_after = dispatcher.authentication_failure_provenance_counts();
        assert_eq!(forms_before.total(), 0);
        assert_eq!(provenance_before.total(), 0);
        assert_eq!(forms_after.total(), 1);
        assert_eq!(forms_after.count(InboundEciesForm::CandidateNewSession), 1);
        assert_eq!(forms_after.count(InboundEciesForm::NewSessionReply), 0);
        assert_eq!(forms_after.count(InboundEciesForm::ExistingSession), 0);
        assert_eq!(provenance_after.total(), 1);
        assert_eq!(
            provenance_after.count(InboundTagProvenance::PendingReplyExpired),
            1
        );
        for provenance in InboundTagProvenance::ALL {
            if provenance != InboundTagProvenance::PendingReplyExpired {
                assert_eq!(provenance_after.count(provenance), 0, "{provenance:?}");
            }
        }
        let form_delta = forms_after.delta_since(&forms_before);
        let provenance_delta = provenance_after.delta_since(&provenance_before);
        assert_eq!(form_delta.total(), 1);
        assert_eq!(form_delta.count(InboundEciesForm::CandidateNewSession), 1);
        assert_eq!(provenance_delta.total(), 1);
        assert_eq!(
            provenance_delta.count(InboundTagProvenance::PendingReplyExpired),
            1
        );
    }

    #[test]
    fn inbound_authentication_failure_provenance_counts_only_on_authentication_failed() {
        use crate::identity::DestinationIdentity;
        use crate::session::{EciesOutboundMessage, EciesSessionConfig, EciesSessionManager};
        use i2pr_proto::{Date, DeliveryStatusMessage, I2npBody, I2npMessage};
        use rand_chacha::ChaCha8Rng;
        use rand_core::SeedableRng;

        assert_eq!(InboundTagProvenance::ALL.len(), 9);
        assert_eq!(
            InboundTagProvenance::ALL.map(InboundTagProvenance::label),
            [
                "pending-reply-live",
                "pending-reply-expired",
                "pending-reply-accepted",
                "pending-reply-failed",
                "paired-inbound-live",
                "paired-inbound-opened",
                "paired-inbound-failed",
                "paired-inbound-evicted",
                "unmatched",
            ]
        );

        let now_seconds = 1_000_000_u32;
        let mut identity_rng = ChaCha8Rng::seed_from_u64(0x6320_0300);
        let alice = DestinationIdentity::generate(&mut identity_rng).expect("alice");
        let bob = DestinationIdentity::generate(&mut identity_rng).expect("bob");
        let alice_hash = [0x11; 32];
        let bob_hash = [0x22; 32];

        let check_single_pair =
            |forms_before: &InboundAuthenticationFailureCounts,
             provenance_before: &InboundAuthenticationFailureProvenanceCounts,
             forms_after: &InboundAuthenticationFailureCounts,
             provenance_after: &InboundAuthenticationFailureProvenanceCounts,
             form: InboundEciesForm,
             provenance: InboundTagProvenance| {
                assert_eq!(forms_before.total(), 0);
                assert_eq!(provenance_before.total(), 0);
                assert_eq!(forms_after.total(), 1);
                assert_eq!(forms_after.count(form), 1);
                for other in InboundEciesForm::ALL {
                    if other != form {
                        assert_eq!(forms_after.count(other), 0, "{other:?}");
                    }
                }
                assert_eq!(provenance_after.total(), 1);
                assert_eq!(provenance_after.count(provenance), 1);
                for other in InboundTagProvenance::ALL {
                    if other != provenance {
                        assert_eq!(provenance_after.count(other), 0, "{other:?}");
                    }
                }
                let form_delta = forms_after.delta_since(forms_before);
                let provenance_delta = provenance_after.delta_since(provenance_before);
                assert_eq!(form_delta.total(), 1);
                assert_eq!(form_delta.count(form), 1);
                assert_eq!(provenance_delta.total(), 1);
                assert_eq!(provenance_delta.count(provenance), 1);
            };

        {
            // New Session Reply branch: live pending tag, authenticated-failure
            // counter captures PendingReplyLive before acceptance removes it.
            let mut rng = ChaCha8Rng::seed_from_u64(0x6320_0301);
            let mut alice_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let mut bob_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let outbound = alice_session
                .encrypt_to_remote(
                    alice.id(),
                    alice.static_secret_bytes(),
                    &bob_hash,
                    &bob.static_public_bytes(),
                    &[0x33; 16],
                    now_seconds,
                    &mut rng,
                )
                .expect("alice initiates");
            let EciesOutboundMessage::NewSession { message } = outbound else {
                panic!("fresh handshake must be a bound New Session");
            };
            bob_session
                .accept_new_session(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &bob.static_public_bytes(),
                    &message,
                    now_seconds,
                )
                .expect("bob accepts");
            let reply = bob_session
                .seal_new_session_reply_for(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &alice.static_public_bytes(),
                    &[0x44; 16],
                    now_seconds,
                    &mut rng,
                )
                .expect("bob seals reply");
            let reply_bytes = corrupt_last_byte(
                reply
                    .message
                    .expect("classical reply")
                    .encode_to_vec(MAX_I2NP_PAYLOAD_SIZE)
                    .expect("encode reply"),
            );
            let mut dispatcher = DestinationDispatcher::new();
            dispatcher
                .register_destination(alice.id())
                .expect("register alice");
            let forms_before = dispatcher.authentication_failure_counts();
            let provenance_before = dispatcher.authentication_failure_provenance_counts();
            let outcome = dispatcher.dispatch_garlic_envelope(
                &mut alice_session,
                alice.id(),
                alice.static_secret_bytes(),
                &alice.static_public_bytes(),
                now_seconds,
                &garlic_envelope(reply_bytes),
                &mut LeaseSet2Store::default(),
            );
            assert!(
                matches!(
                    outcome,
                    InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                        EciesSessionError::Ecies(i2pr_crypto::EciesError::AuthenticationFailed)
                    ))
                ),
                "corrupted reply outcome: {outcome:?}"
            );
            check_single_pair(
                &forms_before,
                &provenance_before,
                &dispatcher.authentication_failure_counts(),
                &dispatcher.authentication_failure_provenance_counts(),
                InboundEciesForm::NewSessionReply,
                InboundTagProvenance::PendingReplyLive,
            );
        }

        {
            // Existing Session branch: live paired-inbound tag.
            let mut rng = ChaCha8Rng::seed_from_u64(0x6320_0302);
            let mut alice_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let mut bob_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let outbound = alice_session
                .encrypt_to_remote(
                    alice.id(),
                    alice.static_secret_bytes(),
                    &bob_hash,
                    &bob.static_public_bytes(),
                    &[0x33; 16],
                    now_seconds,
                    &mut rng,
                )
                .expect("alice initiates");
            let EciesOutboundMessage::NewSession { message } = outbound else {
                panic!("fresh handshake must be a bound New Session");
            };
            bob_session
                .accept_new_session(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &bob.static_public_bytes(),
                    &message,
                    now_seconds,
                )
                .expect("bob accepts");
            let reply = bob_session
                .seal_new_session_reply_for(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &alice.static_public_bytes(),
                    &[0x44; 16],
                    now_seconds,
                    &mut rng,
                )
                .expect("bob seals reply");
            alice_session
                .accept_new_session_reply(
                    alice.id(),
                    alice.static_secret_bytes(),
                    reply.message.as_ref().expect("classical reply"),
                    now_seconds,
                )
                .expect("alice accepts reply");
            let outbound = alice_session
                .encrypt_to_remote(
                    alice.id(),
                    alice.static_secret_bytes(),
                    &bob_hash,
                    &bob.static_public_bytes(),
                    &[0x55; 16],
                    now_seconds,
                    &mut rng,
                )
                .expect("alice existing session");
            let EciesOutboundMessage::Existing(message) = outbound else {
                panic!("paired session must produce an Existing Session message");
            };
            let existing_bytes = corrupt_last_byte(
                message
                    .encode_to_vec(MAX_I2NP_PAYLOAD_SIZE)
                    .expect("encode existing session"),
            );
            let mut dispatcher = DestinationDispatcher::new();
            dispatcher
                .register_destination(bob.id())
                .expect("register bob");
            let forms_before = dispatcher.authentication_failure_counts();
            let provenance_before = dispatcher.authentication_failure_provenance_counts();
            let outcome = dispatcher.dispatch_garlic_envelope(
                &mut bob_session,
                bob.id(),
                bob.static_secret_bytes(),
                &bob.static_public_bytes(),
                now_seconds,
                &garlic_envelope(existing_bytes),
                &mut LeaseSet2Store::default(),
            );
            assert!(
                matches!(
                    outcome,
                    InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                        EciesSessionError::Ecies(i2pr_crypto::EciesError::AuthenticationFailed)
                    ))
                ),
                "corrupted existing session outcome: {outcome:?}"
            );
            check_single_pair(
                &forms_before,
                &provenance_before,
                &dispatcher.authentication_failure_counts(),
                &dispatcher.authentication_failure_provenance_counts(),
                InboundEciesForm::ExistingSession,
                InboundTagProvenance::PairedInboundLive,
            );
        }

        {
            // Candidate branch with a fresh unmatched leading tag.
            let mut rng = ChaCha8Rng::seed_from_u64(0x6320_0303);
            let mut sender_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let outbound = sender_session
                .encrypt_to_remote(
                    bob.id(),
                    alice.static_secret_bytes(),
                    &alice_hash,
                    &bob.static_public_bytes(),
                    &[0x66; 16],
                    now_seconds,
                    &mut rng,
                )
                .expect("candidate new session");
            let EciesOutboundMessage::NewSession { message } = outbound else {
                panic!("fresh sender must produce a bound New Session");
            };
            let candidate_bytes = corrupt_last_byte(
                message
                    .encode_to_vec(MAX_I2NP_PAYLOAD_SIZE)
                    .expect("encode bound new session"),
            );
            assert!(candidate_bytes.len() >= 112);
            let mut receiver_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let mut dispatcher = DestinationDispatcher::new();
            dispatcher
                .register_destination(bob.id())
                .expect("register bob");
            let forms_before = dispatcher.authentication_failure_counts();
            let provenance_before = dispatcher.authentication_failure_provenance_counts();
            let outcome = dispatcher.dispatch_garlic_envelope(
                &mut receiver_session,
                bob.id(),
                bob.static_secret_bytes(),
                &bob.static_public_bytes(),
                now_seconds,
                &garlic_envelope(candidate_bytes),
                &mut LeaseSet2Store::default(),
            );
            assert!(
                matches!(
                    outcome,
                    InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                        EciesSessionError::Ecies(i2pr_crypto::EciesError::AuthenticationFailed)
                    ))
                ),
                "corrupted candidate outcome: {outcome:?}"
            );
            check_single_pair(
                &forms_before,
                &provenance_before,
                &dispatcher.authentication_failure_counts(),
                &dispatcher.authentication_failure_provenance_counts(),
                InboundEciesForm::CandidateNewSession,
                InboundTagProvenance::Unmatched,
            );
        }

        {
            // Non-authentication failures leave both form and provenance at zero.
            let mut rng = ChaCha8Rng::seed_from_u64(0x6320_0304);
            let local = DestinationIdentity::generate(&mut rng).expect("local");
            let mut session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let mut dispatcher = DestinationDispatcher::new();
            dispatcher
                .register_destination(local.id())
                .expect("register local");

            let non_garlic = I2npMessage::new_standard(
                2,
                Date::from_millis(0),
                I2npBody::DeliveryStatus(DeliveryStatusMessage::new(1, Date::from_millis(0))),
            )
            .expect("non-garlic envelope");
            let outcome = dispatcher.dispatch_garlic_envelope(
                &mut session,
                local.id(),
                local.static_secret_bytes(),
                &local.static_public_bytes(),
                now_seconds,
                &non_garlic,
                &mut LeaseSet2Store::default(),
            );
            assert!(matches!(
                outcome,
                InboundDispatchOutcome::Rejected(InboundDispatchError::NotGarlic)
            ));
            assert_eq!(dispatcher.authentication_failure_counts().total(), 0);
            assert_eq!(
                dispatcher
                    .authentication_failure_provenance_counts()
                    .total(),
                0
            );

            let too_short = garlic_envelope(vec![0_u8; 12]);
            let outcome = dispatcher.dispatch_garlic_envelope(
                &mut session,
                local.id(),
                local.static_secret_bytes(),
                &local.static_public_bytes(),
                now_seconds,
                &too_short,
                &mut LeaseSet2Store::default(),
            );
            assert!(matches!(
                outcome,
                InboundDispatchOutcome::Rejected(InboundDispatchError::EnvelopeTooShort {
                    actual: 12,
                    minimum: 24,
                })
            ));
            assert_eq!(dispatcher.authentication_failure_counts().total(), 0);
            assert_eq!(
                dispatcher
                    .authentication_failure_provenance_counts()
                    .total(),
                0
            );

            let zero_candidate = garlic_envelope(vec![0_u8; 112]);
            let outcome = dispatcher.dispatch_garlic_envelope(
                &mut session,
                local.id(),
                local.static_secret_bytes(),
                &local.static_public_bytes(),
                now_seconds,
                &zero_candidate,
                &mut LeaseSet2Store::default(),
            );
            assert!(
                matches!(
                    outcome,
                    InboundDispatchOutcome::Rejected(InboundDispatchError::Session(
                        EciesSessionError::Ecies(i2pr_crypto::EciesError::ElligatorDecode)
                    ))
                ),
                "zero candidate outcome: {outcome:?}"
            );
            assert_eq!(dispatcher.authentication_failure_counts().total(), 0);
            assert_eq!(
                dispatcher
                    .authentication_failure_provenance_counts()
                    .total(),
                0
            );
        }
    }
}
