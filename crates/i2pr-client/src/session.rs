//! Bounded ECIES-X25519-AEAD-Ratchet destination session manager.
//!
//! Replaces the i2pr-internal ECIES dialect with
//! the normative I2P ECIES-X25519-AEAD-Ratchet contract. The manager
//! owns one paired ECIES session per remote static key per local
//! destination:
//!
//! - the outbound tag set (local -> remote),
//! - the inbound tag window (remote -> local, bounded look-ahead,
//!   remove-on-hit replay rejection),
//! - the pending New Session Reply window while an outbound
//!   handshake is in flight, and
//! - the provisional responder state while an inbound bound New
//!   Session awaits its reply.
//!
//! The manager is the single producer of bound New Session /
//! New Session Reply / Existing Session messages. Unbound New
//! Sessions are structurally rejected by the primitive.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use i2pr_crypto::{
    BoundNewSessionMessage, BoundNewSessionSender, EciesError, EciesTagSet, EciesTagSetEntry,
    ExistingSessionMessage, HybridBoundNewSessionMessage, HybridBoundNewSessionSender,
    HybridNewSessionReplyMessage, HybridNewSessionResponder, MAX_NEW_SESSION_CIPHERTEXT,
    NewSessionReplyMessage, NewSessionResponder, REPRESENTATIVE_LENGTH, SESSION_TAG_LENGTH,
    X25519_KEY_LENGTH, hybrid_new_session_candidate, open_bound_new_session,
    open_bound_new_session_hybrid, open_existing_session, open_new_session_reply,
    open_new_session_reply_hybrid, seal_bound_new_session, seal_bound_new_session_hybrid,
    seal_existing_session, seal_new_session_reply, seal_new_session_reply_hybrid,
};
use i2pr_proto::{EciesPayloadBlock, EciesPayloadSequence, GarlicCloveBlock, GarlicDelivery};

use crate::identity::DestinationId;

/// Hard ceiling on the number of paired sessions per local
/// destination.
pub const MAX_PEERS_PER_LOCAL_DESTINATION: usize = 64;
/// Hard ceiling on the number of pending New Session handshakes per
/// local destination.
pub const MAX_PENDING_NEW_SESSIONS: usize = 64;
/// Hard ceiling on the number of retained session-tag look-ahead
/// entries per inbound session window.
pub const MAX_TAG_LOOK_AHEAD: usize = 32;
/// Maximum distance behind the highest opened tag index for which an
/// inbound window retains late/out-of-order tags and their symmetric
/// keys. The pinned i2pd 2.61.0 ratchet trims behind with the same
/// 800-index bound (`ECIESX25519_MAX_NUM_GENERATED_TAGS`).
const INBOUND_TAG_TRIM_BEHIND: u32 = 800;
/// Hard ceiling on the maximum retained session lifetime in seconds.
pub const MAX_SESSION_IDLE_SECONDS: u32 = 1800;
/// Default retained-session lifetime in seconds.
pub const DEFAULT_SESSION_IDLE_SECONDS: u32 = 600;
/// Lifetime of an outbound New Session awaiting its reply, in seconds.
///
/// Exact-pinned i2pd 2.61.0 `SESSION_ESTABLISH_TIMEOUT` is 15 seconds
/// (`libi2pd/ECIESX25519AEADRatchetSession.h`). A retransmitted SYN
/// allocates a fresh New Session while each sent New Session keeps its
/// own reply context until this timeout, so a silent remote must not
/// leave its pending slot occupied forever.
pub const PENDING_HANDSHAKE_TIMEOUT_SECONDS: u32 = 15;

/// Hard ceiling on removed inbound tag provenance entries kept in
/// process memory.
const MAX_INBOUND_TAG_PROVENANCE_ENTRIES: usize = 512;

/// Configuration for [`EciesSessionManager`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EciesSessionConfig {
    /// Maximum paired sessions tracked per local destination.
    max_peers: u16,
    /// Maximum pending outbound New Session handshakes per local
    /// destination.
    max_pending_handshakes: u16,
    /// Maximum inbound tag look-ahead entries per session window.
    max_tag_look_ahead: u16,
    /// Idle/lifetime session cap in seconds.
    idle_seconds: u32,
}

impl EciesSessionConfig {
    /// Builds a configuration after applying every ceiling.
    pub const fn try_new(
        max_peers: u16,
        max_pending_handshakes: u16,
        max_tag_look_ahead: u16,
        idle_seconds: u32,
    ) -> Result<Self, EciesSessionConfigError> {
        if max_peers == 0 {
            return Err(EciesSessionConfigError::ZeroPeers);
        }
        if (max_peers as usize) > MAX_PEERS_PER_LOCAL_DESTINATION {
            return Err(EciesSessionConfigError::PeersExceedsMaximum {
                actual: max_peers,
                maximum: MAX_PEERS_PER_LOCAL_DESTINATION as u16,
            });
        }
        if max_pending_handshakes == 0 {
            return Err(EciesSessionConfigError::ZeroPendingHandshakes);
        }
        if (max_pending_handshakes as usize) > MAX_PENDING_NEW_SESSIONS {
            return Err(EciesSessionConfigError::PendingExceedsMaximum {
                actual: max_pending_handshakes,
                maximum: MAX_PENDING_NEW_SESSIONS as u16,
            });
        }
        if max_tag_look_ahead == 0 {
            return Err(EciesSessionConfigError::ZeroTagLookAhead);
        }
        if (max_tag_look_ahead as usize) > MAX_TAG_LOOK_AHEAD {
            return Err(EciesSessionConfigError::TagLookAheadExceedsMaximum {
                actual: max_tag_look_ahead,
                maximum: MAX_TAG_LOOK_AHEAD as u16,
            });
        }
        if idle_seconds == 0 {
            return Err(EciesSessionConfigError::ZeroIdleSeconds);
        }
        if idle_seconds > MAX_SESSION_IDLE_SECONDS {
            return Err(EciesSessionConfigError::IdleExceedsMaximum {
                actual: idle_seconds,
                maximum: MAX_SESSION_IDLE_SECONDS,
            });
        }
        Ok(Self {
            max_peers,
            max_pending_handshakes,
            max_tag_look_ahead,
            idle_seconds,
        })
    }

    /// Returns a balanced experimental default.
    pub fn balanced() -> Self {
        Self::try_new(8, 8, 8, DEFAULT_SESSION_IDLE_SECONDS)
            .expect("balanced ECIES session config is within every ceiling")
    }

    /// Returns the maximum pending-handshake ceiling.
    pub const fn max_pending_handshakes(&self) -> usize {
        self.max_pending_handshakes as usize
    }

    /// Returns the inbound tag look-ahead ceiling.
    pub const fn max_tag_look_ahead(&self) -> usize {
        self.max_tag_look_ahead as usize
    }

    /// Returns the idle lifetime ceiling.
    pub const fn idle_seconds(&self) -> u32 {
        self.idle_seconds
    }
}

impl Default for EciesSessionConfig {
    fn default() -> Self {
        Self::balanced()
    }
}

/// Typed configuration validation failures.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum EciesSessionConfigError {
    /// The peer ceiling was zero.
    #[error("ECIES peers per local destination must be nonzero")]
    ZeroPeers,
    /// The peer ceiling exceeded the local bound.
    #[error("ECIES peers {actual} exceeds maximum {maximum}")]
    PeersExceedsMaximum {
        /// Actual value.
        actual: u16,
        /// Accepted ceiling.
        maximum: u16,
    },
    /// The pending-handshake ceiling was zero.
    #[error("ECIES pending handshakes must be nonzero")]
    ZeroPendingHandshakes,
    /// The pending-handshake ceiling exceeded the local bound.
    #[error("ECIES pending handshakes {actual} exceeds maximum {maximum}")]
    PendingExceedsMaximum {
        /// Actual value.
        actual: u16,
        /// Accepted ceiling.
        maximum: u16,
    },
    /// The tag-look-ahead ceiling was zero.
    #[error("ECIES tag look-ahead must be nonzero")]
    ZeroTagLookAhead,
    /// The tag-look-ahead ceiling exceeded the local bound.
    #[error("ECIES tag look-ahead {actual} exceeds maximum {maximum}")]
    TagLookAheadExceedsMaximum {
        /// Actual value.
        actual: u16,
        /// Accepted ceiling.
        maximum: u16,
    },
    /// The idle-seconds lifetime was zero.
    #[error("ECIES session idle seconds must be nonzero")]
    ZeroIdleSeconds,
    /// The idle-seconds lifetime exceeded the local bound.
    #[error("ECIES session idle seconds {actual} exceeds maximum {maximum}")]
    IdleExceedsMaximum {
        /// Actual value.
        actual: u32,
        /// Accepted ceiling.
        maximum: u32,
    },
}

/// The canonical 64-hex SHA-256 router-hash key type for session
/// ownership: the remote endpoint's X25519 static public key bytes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
struct RemoteStaticKey([u8; X25519_KEY_LENGTH]);

impl RemoteStaticKey {
    fn from_public(public: &[u8; X25519_KEY_LENGTH]) -> Self {
        Self(*public)
    }

    fn public(&self) -> &[u8; X25519_KEY_LENGTH] {
        &self.0
    }
}

/// Local tag-state provenance of the leading tag value on an inbound
/// ECIES authentication failure.
///
/// Labels describe only which local tag state matched or removed the
/// value. They do not assert remote cause, authenticity, or that an
/// unmatched value was never issued.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InboundTagProvenance {
    /// The tag is live in a pending New Session Reply window.
    PendingReplyLive,
    /// The tag was removed when its pending handshake expired.
    PendingReplyExpired,
    /// The tag was removed when its pending reply was accepted.
    PendingReplyAccepted,
    /// The tag was removed when its pending reply failed after removal.
    PendingReplyFailed,
    /// The tag is live in a paired inbound session window.
    PairedInboundLive,
    /// The tag was consumed by an accepted Existing Session open.
    PairedInboundOpened,
    /// The tag was consumed by an Existing Session open that failed.
    PairedInboundFailed,
    /// The tag was removed from a paired inbound window by trim,
    /// idle expiry, or session replacement.
    PairedInboundEvicted,
    /// The tag was neither live nor among the most recent removals.
    Unmatched,
}

impl InboundTagProvenance {
    /// Every provenance label in fixed order.
    pub const ALL: [Self; 9] = [
        Self::PendingReplyLive,
        Self::PendingReplyExpired,
        Self::PendingReplyAccepted,
        Self::PendingReplyFailed,
        Self::PairedInboundLive,
        Self::PairedInboundOpened,
        Self::PairedInboundFailed,
        Self::PairedInboundEvicted,
        Self::Unmatched,
    ];

    /// Returns the stable sanitized label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::PendingReplyLive => "pending-reply-live",
            Self::PendingReplyExpired => "pending-reply-expired",
            Self::PendingReplyAccepted => "pending-reply-accepted",
            Self::PendingReplyFailed => "pending-reply-failed",
            Self::PairedInboundLive => "paired-inbound-live",
            Self::PairedInboundOpened => "paired-inbound-opened",
            Self::PairedInboundFailed => "paired-inbound-failed",
            Self::PairedInboundEvicted => "paired-inbound-evicted",
            Self::Unmatched => "unmatched",
        }
    }

    /// Returns the fixed array index for this label.
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::PendingReplyLive => 0,
            Self::PendingReplyExpired => 1,
            Self::PendingReplyAccepted => 2,
            Self::PendingReplyFailed => 3,
            Self::PairedInboundLive => 4,
            Self::PairedInboundOpened => 5,
            Self::PairedInboundFailed => 6,
            Self::PairedInboundEvicted => 7,
            Self::Unmatched => 8,
        }
    }
}

/// One removed inbound tag and the local state that removed it.
#[derive(Clone, Copy, Debug)]
struct InboundTagProvenanceEntry {
    tag: [u8; SESSION_TAG_LENGTH],
    provenance: InboundTagProvenance,
}

/// Bounded in-memory history of removed inbound tags.
#[derive(Debug)]
struct InboundTagProvenanceHistory {
    entries: VecDeque<InboundTagProvenanceEntry>,
    capacity: usize,
}

impl InboundTagProvenanceHistory {
    fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            capacity,
        }
    }

    fn record(&mut self, tag: [u8; SESSION_TAG_LENGTH], provenance: InboundTagProvenance) {
        if self.capacity == 0 {
            return;
        }
        while self.entries.len() >= self.capacity {
            let _ = self.entries.pop_front();
        }
        self.entries
            .push_back(InboundTagProvenanceEntry { tag, provenance });
    }

    fn lookup(&self, tag: &[u8; SESSION_TAG_LENGTH]) -> Option<InboundTagProvenance> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.tag == *tag)
            .map(|entry| entry.provenance)
    }
}

/// Bounded inbound tag window over one tag set: a fixed look-ahead
/// of pre-derived tags with remove-on-hit replay rejection.
#[derive(Debug)]
struct InboundTagWindow {
    tag_set: EciesTagSet,
    entries: BTreeMap<[u8; SESSION_TAG_LENGTH], u32>,
    capacity: usize,
    highest_opened: u32,
}

impl InboundTagWindow {
    fn new(tag_set: EciesTagSet, capacity: usize) -> Result<Self, EciesError> {
        let mut window = Self {
            tag_set,
            entries: BTreeMap::new(),
            capacity,
            highest_opened: 0,
        };
        window.refill()?;
        Ok(window)
    }

    fn refill(&mut self) -> Result<(), EciesError> {
        while self.entries.len() < self.capacity {
            let EciesTagSetEntry { index, tag } = self.tag_set.next_entry()?;
            self.entries.insert(tag, index);
        }
        Ok(())
    }

    fn contains(&self, tag: &[u8; SESSION_TAG_LENGTH]) -> bool {
        self.entries.contains_key(tag)
    }

    fn consume(&mut self, tag: &[u8; SESSION_TAG_LENGTH]) -> Option<u32> {
        let index = self.entries.remove(tag)?;
        if self.refill().is_err() {
            // A exhausted tag set leaves the window short but never
            // panics; subsequent traffic fails authentication typed.
        }
        Some(index)
    }

    /// Bounds retained keys after an open: tags more than the
    /// trim-behind distance below the highest opened index expire,
    /// then every key below the oldest still-retained tag is dropped.
    /// A tag whose key was already trimmed can no longer be presented
    /// by the window; direct primitive opens fail with a typed error.
    fn trim_after_open(&mut self, index: u32) -> Vec<[u8; SESSION_TAG_LENGTH]> {
        self.highest_opened = self.highest_opened.max(index);
        let watermark = self.highest_opened.saturating_sub(INBOUND_TAG_TRIM_BEHIND);
        let mut dropped = Vec::new();
        if watermark > 0 {
            let stale: Vec<[u8; SESSION_TAG_LENGTH]> = self
                .entries
                .iter()
                .filter_map(|(tag, entry_index)| (*entry_index < watermark).then_some(*tag))
                .collect();
            for tag in stale {
                if self.entries.remove(&tag).is_some() {
                    dropped.push(tag);
                }
            }
        }
        let trim_below = self
            .entries
            .values()
            .min()
            .copied()
            .unwrap_or_else(|| self.tag_set.issued_entries());
        self.tag_set.trim_keys_below(trim_below);
        dropped
    }

    fn tags(&self) -> impl Iterator<Item = [u8; SESSION_TAG_LENGTH]> + '_ {
        self.entries.keys().copied()
    }
}

/// One paired ECIES session keyed by the remote static public key.
#[derive(Debug)]
struct PairedSession {
    /// Outbound tag set (local destination -> remote).
    outbound: EciesTagSet,
    /// Inbound tag window (remote -> local destination).
    inbound: InboundTagWindow,
    last_used_seconds: u32,
}

/// Retained outbound handshake, classical or hybrid.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // Hybrid variant holds ML-KEM state; classical stays stack-allocated.
enum PendingSender {
    Classical(BoundNewSessionSender),
    Hybrid(HybridBoundNewSessionSender),
}

impl PendingSender {
    fn reply_tag_set(&self) -> Result<EciesTagSet, EciesError> {
        match self {
            Self::Classical(sender) => sender.reply_tag_set(),
            Self::Hybrid(sender) => sender.reply_tag_set(),
        }
    }

    fn bob_static_public(&self) -> &[u8; X25519_KEY_LENGTH] {
        match self {
            Self::Classical(sender) => sender.bob_static_public(),
            Self::Hybrid(sender) => sender.bob_static_public(),
        }
    }

    fn is_hybrid(&self) -> bool {
        matches!(self, Self::Hybrid(_))
    }
}

/// Retained inbound responder, classical or hybrid.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // Hybrid variant holds ML-KEM state; classical stays stack-allocated.
enum ResponderState {
    Classical(NewSessionResponder),
    Hybrid(HybridNewSessionResponder),
}

/// An outbound bound New Session awaiting its reply.
#[derive(Debug)]
struct PendingInitiated {
    sender: PendingSender,
    created_seconds: u32,
}

/// An accepted inbound bound New Session awaiting reply sealing.
#[derive(Debug)]
struct ProvisionalResponder {
    responder: ResponderState,
    last_used_seconds: u32,
}

/// The local-destination scoped session manager.
#[derive(Debug)]
pub struct EciesSessionManager {
    config: EciesSessionConfig,
    sessions: BTreeMap<RemoteStaticKey, PairedSession>,
    /// Pending outbound handshakes; tombstoned slots are reusable.
    pending_initiated: Vec<Option<PendingInitiated>>,
    /// Reply-window tags -> pending slot index, pre-derived at
    /// handshake creation so inbound replies classify in O(log n).
    pending_reply_tags: BTreeMap<[u8; SESSION_TAG_LENGTH], usize>,
    provisional_responders: BTreeMap<RemoteStaticKey, ProvisionalResponder>,
    seen_new_session_ephemerals: VecDeque<[u8; REPRESENTATIVE_LENGTH]>,
    /// Remote static keys whose LeaseSet selected ML-KEM-768.
    hybrid_remotes: BTreeSet<[u8; X25519_KEY_LENGTH]>,
    /// When false, a long message that fails hybrid authentication
    /// is not retried as type 4. Local destinations publish both,
    /// so the default is true.
    type4_fallback: bool,
    /// Bounded in-memory history of removed inbound tags.
    inbound_tag_provenance_history: InboundTagProvenanceHistory,
}

impl EciesSessionManager {
    /// Constructs an empty session manager.
    pub fn new(config: EciesSessionConfig) -> Self {
        Self {
            config,
            sessions: BTreeMap::new(),
            pending_initiated: Vec::new(),
            pending_reply_tags: BTreeMap::new(),
            provisional_responders: BTreeMap::new(),
            seen_new_session_ephemerals: VecDeque::new(),
            hybrid_remotes: BTreeSet::new(),
            type4_fallback: true,
            inbound_tag_provenance_history: InboundTagProvenanceHistory::new(
                MAX_INBOUND_TAG_PROVENANCE_ENTRIES,
            ),
        }
    }

    /// Records whether the next handshake to `remote_static_public`
    /// uses hybrid ML-KEM-768. Existing sessions are left in place.
    pub fn prefer_hybrid_for(
        &mut self,
        remote_static_public: &[u8; X25519_KEY_LENGTH],
        hybrid: bool,
    ) {
        if hybrid {
            self.hybrid_remotes.insert(*remote_static_public);
        } else {
            self.hybrid_remotes.remove(remote_static_public);
        }
    }

    /// Disables the type-4 retry after a failed hybrid open.
    /// A type-6-only destination uses this and fails closed.
    pub fn set_type4_fallback(&mut self, enabled: bool) {
        self.type4_fallback = enabled;
    }

    /// Returns the manager configuration.
    pub const fn config(&self) -> EciesSessionConfig {
        self.config
    }

    /// Returns the number of established paired sessions.
    pub fn established_sessions(&self) -> usize {
        self.sessions.len()
    }

    /// Returns the number of pending outbound New Session
    /// handshakes.
    pub fn pending_handshake_count(&self) -> usize {
        self.pending_initiated.iter().flatten().count()
    }

    /// Returns the number of provisional inbound responders.
    pub fn provisional_responder_count(&self) -> usize {
        self.provisional_responders.len()
    }

    /// Returns the local tag-state provenance of a leading tag value.
    ///
    /// This read-only query checks live pending-reply membership first,
    /// then live paired inbound windows, then the bounded removal
    /// history newest-first, then reports unmatched.
    pub(crate) fn inbound_tag_provenance(
        &self,
        tag: &[u8; SESSION_TAG_LENGTH],
    ) -> InboundTagProvenance {
        if self.pending_reply_tags.contains_key(tag) {
            return InboundTagProvenance::PendingReplyLive;
        }
        if self
            .sessions
            .values()
            .any(|session| session.inbound.contains(tag))
        {
            return InboundTagProvenance::PairedInboundLive;
        }
        self.inbound_tag_provenance_history
            .lookup(tag)
            .unwrap_or(InboundTagProvenance::Unmatched)
    }

    fn record_removed_inbound_tag(
        &mut self,
        tag: [u8; SESSION_TAG_LENGTH],
        provenance: InboundTagProvenance,
    ) {
        self.inbound_tag_provenance_history.record(tag, provenance);
    }

    fn evict_replaced_paired_session(&mut self, remote_key: RemoteStaticKey) {
        let tags: Vec<[u8; SESSION_TAG_LENGTH]> = self
            .sessions
            .get(&remote_key)
            .map(|session| session.inbound.tags().collect())
            .unwrap_or_default();
        for tag in tags {
            self.record_removed_inbound_tag(tag, InboundTagProvenance::PairedInboundEvicted);
        }
    }

    /// Reports the destination-scoped outbound form the manager
    /// will emit for the next send to `remote_static_public`.
    ///
    /// Owns the unambiguous precedence:
    ///
    /// 1. a retained New Session Reply context (the first reply to
    ///    an accepted inbound bound New Session must ride the retained
    ///    reply window, never an unrelated fresh handshake),
    /// 2. a live paired Existing Session outbound tag set,
    /// 3. otherwise a fresh bound New Session handshake.
    pub fn planned_outbound_form(
        &self,
        remote_static_public: &[u8; X25519_KEY_LENGTH],
        now_seconds: u32,
    ) -> PlannedOutboundForm {
        let remote_key = RemoteStaticKey::from_public(remote_static_public);
        if self.provisional_responders.contains_key(&remote_key) {
            return PlannedOutboundForm::NewSessionReply;
        }
        if let Some(session) = self.sessions.get(&remote_key)
            && now_seconds.saturating_sub(session.last_used_seconds) <= self.config.idle_seconds
        {
            return PlannedOutboundForm::ExistingSession;
        }
        PlannedOutboundForm::BoundNewSession
    }

    /// Drops the retained New Session Reply context for
    /// `alice_static_public` without sealing a reply.
    ///
    /// The dispatcher must invoke this whenever post-authentication
    /// binding of an accepted inbound bound New Session fails (for
    /// example the bundled sender LeaseSet2 is invalid or its
    /// type-4 key does not match the authenticated static key):
    /// Forbids emitting a New Session Reply for a
    /// session whose remote identity could not be bound.
    pub fn drop_provisional_responder(
        &mut self,
        alice_static_public: &[u8; X25519_KEY_LENGTH],
    ) -> bool {
        self.provisional_responders
            .remove(&RemoteStaticKey::from_public(alice_static_public))
            .is_some()
    }

    /// Returns the retained New Session Reply context for
    /// `alice_static_public`, when one exists.
    pub fn has_provisional_responder(&self, alice_static_public: &[u8; X25519_KEY_LENGTH]) -> bool {
        self.provisional_responders
            .contains_key(&RemoteStaticKey::from_public(alice_static_public))
    }

    /// Encrypts a Garlic Clove payload destined for the remote
    /// endpoint identified by `remote_hash` whose X25519 static
    /// public key is `remote_static_public`, choosing the outbound
    /// form through [`Self::planned_outbound_form`]'s precedence:
    /// retained New Session Reply context, then live paired
    /// Existing Session, then a fresh bound New Session handshake
    /// rooted at the local destination's own static key.
    #[allow(clippy::too_many_arguments)]
    pub fn encrypt_to_remote<R: rand_core::TryCryptoRng + ?Sized>(
        &mut self,
        local_id: DestinationId,
        local_static_secret: &[u8; X25519_KEY_LENGTH],
        remote_hash: &[u8; 32],
        remote_static_public: &[u8; X25519_KEY_LENGTH],
        payload: &[u8],
        now_seconds: u32,
        rng: &mut R,
    ) -> Result<EciesOutboundMessage, EciesSessionError> {
        let _ = local_id;
        let _ = remote_hash;
        // Expire stale pending handshakes before checking capacity so
        // a retransmitted SYN frees its predecessor's slot instead of
        // meeting a permanently full table when the remote is silent.
        self.expire_pending_handshakes(now_seconds);
        // Precedence 1: the first reply to a bound New Session uses
        // the retained reply context, never a fresh New
        // Session merely because no Established Session slot exists.
        if self
            .provisional_responders
            .contains_key(&RemoteStaticKey::from_public(remote_static_public))
        {
            let reply = self.seal_new_session_reply_for(
                local_id,
                local_static_secret,
                remote_static_public,
                payload,
                now_seconds,
                rng,
            )?;
            return Ok(match reply.hybrid_message {
                Some(message) => EciesOutboundMessage::HybridNewSessionReply(message),
                None => EciesOutboundMessage::NewSessionReply(
                    reply
                        .message
                        .ok_or(EciesSessionError::Protocol("missing classical reply"))?,
                ),
            });
        }
        let remote_key = RemoteStaticKey::from_public(remote_static_public);
        let mut expired_tags: Option<Vec<[u8; SESSION_TAG_LENGTH]>> = None;
        if let Some(session) = self.sessions.get_mut(&remote_key) {
            if now_seconds.saturating_sub(session.last_used_seconds) <= self.config.idle_seconds {
                session.last_used_seconds = now_seconds;
                let message = seal_existing_session(&mut session.outbound, payload)?;
                return Ok(EciesOutboundMessage::Existing(message));
            }
            expired_tags = Some(session.inbound.tags().collect());
        }
        if let Some(tags) = expired_tags {
            // The paired session expired; drop it and re-initiate.
            self.sessions.remove(&remote_key);
            for tag in tags {
                self.record_removed_inbound_tag(tag, InboundTagProvenance::PairedInboundEvicted);
            }
        }

        if self.pending_handshake_count() >= self.config.max_pending_handshakes as usize {
            return Err(EciesSessionError::PendingHandshakeCapacity {
                maximum: self.config.max_pending_handshakes,
            });
        }
        if self.sessions.len().saturating_add(1) > self.config.max_peers as usize {
            return Err(EciesSessionError::PeerCapacity {
                maximum: self.config.max_peers,
            });
        }

        let ephemeral_keypair = i2pr_crypto::EciesEphemeralKeypair::generate(rng)?;
        if self.hybrid_remotes.contains(remote_static_public) {
            let (message, sender) = seal_bound_new_session_hybrid(
                local_static_secret,
                &ephemeral_keypair,
                remote_static_public,
                payload,
                rng,
            )?;
            self.install_pending(PendingSender::Hybrid(sender), now_seconds)?;
            return Ok(EciesOutboundMessage::HybridNewSession { message });
        }
        let (message, sender) = seal_bound_new_session(
            local_static_secret,
            &ephemeral_keypair,
            remote_static_public,
            payload,
        )?;
        self.install_pending(PendingSender::Classical(sender), now_seconds)?;
        Ok(EciesOutboundMessage::NewSession { message })
    }

    /// Pre-derives the reply-window tags for a freshly created
    /// outbound handshake and installs it in the first free slot.
    fn install_pending(
        &mut self,
        sender: PendingSender,
        created_seconds: u32,
    ) -> Result<(), EciesSessionError> {
        let slot = match self.pending_initiated.iter().position(Option::is_none) {
            Some(free) => free,
            None => {
                self.pending_initiated.push(None);
                self.pending_initiated.len() - 1
            }
        };
        // `reply_tag_set()` returns an already-ratcheted window;
        // calling `begin_tag_ratchet` again would re-initialize it.
        // Every tag is installed before the slot is published and is
        // rolled back if any tag step fails, so the reply-tag table
        // can never point at a slot that carries no handshake.
        let look_ahead = self.config.max_tag_look_ahead as usize;
        let mut installed: Vec<[u8; SESSION_TAG_LENGTH]> = Vec::with_capacity(look_ahead);
        let fill = (|| -> Result<(), EciesSessionError> {
            let mut window = sender.reply_tag_set()?;
            for _ in 0..look_ahead {
                let entry = window.next_entry()?;
                if self.pending_reply_tags.contains_key(&entry.tag) {
                    return Err(EciesSessionError::Protocol(
                        "reply-window tag collision across pending handshakes",
                    ));
                }
                self.pending_reply_tags.insert(entry.tag, slot);
                installed.push(entry.tag);
            }
            Ok(())
        })();
        if let Err(error) = fill {
            for tag in &installed {
                self.pending_reply_tags.remove(tag);
            }
            return Err(error);
        }
        self.pending_initiated[slot] = Some(PendingInitiated {
            sender,
            created_seconds,
        });
        Ok(())
    }

    /// Classifies one inbound encrypted envelope by structure and
    /// tag membership without consuming any state. The caller feeds
    /// the classified variant to the matching `accept_*` method,
    /// which performs the stateful decryption.
    pub fn classify(&self, envelope_bytes: &[u8]) -> ClassifiedInbound {
        let len = envelope_bytes.len();
        if len < 8 + 16 {
            return ClassifiedInbound::Unknown(ClassifiedUnknown::TooShort {
                actual: len,
                minimum: 8 + 16,
            });
        }
        let mut tag = [0_u8; SESSION_TAG_LENGTH];
        tag.copy_from_slice(&envelope_bytes[..SESSION_TAG_LENGTH]);
        if len >= 72 && self.pending_reply_tags.contains_key(&tag) {
            return ClassifiedInbound::NewSessionReply;
        }
        if self
            .sessions
            .values()
            .any(|session| session.inbound.contains(&tag))
        {
            return ClassifiedInbound::ExistingSession;
        }
        if len >= 96 + 16 {
            return ClassifiedInbound::CandidateNewSession;
        }
        ClassifiedInbound::Unknown(ClassifiedUnknown::UnmatchedTag)
    }

    /// Decrypts an inbound bound New Session message, installs the
    /// provisional responder state, and returns the decrypted
    /// Garlic Clove payload together with the sender's static
    /// public key (the session identity).
    pub fn accept_new_session(
        &mut self,
        local_id: DestinationId,
        local_static_secret: &[u8; X25519_KEY_LENGTH],
        local_static_public: &[u8; X25519_KEY_LENGTH],
        message: &BoundNewSessionMessage,
        now_seconds: u32,
    ) -> Result<AcceptedNewSession, EciesSessionError> {
        let _ = local_id;
        if self
            .seen_new_session_ephemerals
            .iter()
            .any(|seen| *seen == *message.representative.as_bytes())
        {
            return Err(EciesSessionError::DuplicateNewSession);
        }
        let opened = open_bound_new_session(local_static_secret, local_static_public, message)?;
        self.remember_new_session_ephemeral(message.representative.as_bytes());
        let alice_static_public = opened.responder.alice_static_public;
        if !self
            .provisional_responders
            .contains_key(&RemoteStaticKey::from_public(&alice_static_public))
            && self.provisional_responders.len() >= self.config.max_pending_handshakes as usize
        {
            return Err(EciesSessionError::PendingHandshakeCapacity {
                maximum: self.config.max_pending_handshakes,
            });
        }
        self.provisional_responders.insert(
            RemoteStaticKey::from_public(&alice_static_public),
            ProvisionalResponder {
                responder: ResponderState::Classical(opened.responder),
                last_used_seconds: now_seconds,
            },
        );
        Ok(AcceptedNewSession {
            payload: opened.payload,
            alice_static_public,
        })
    }

    /// Seals the New Session Reply for the provisional responder
    /// installed under `alice_static_public`, promotes the paired
    /// session, and returns the wire message to transmit.
    pub fn seal_new_session_reply_for<R: rand_core::TryCryptoRng + ?Sized>(
        &mut self,
        local_id: DestinationId,
        local_static_secret: &[u8; X25519_KEY_LENGTH],
        alice_static_public: &[u8; X25519_KEY_LENGTH],
        payload: &[u8],
        now_seconds: u32,
        rng: &mut R,
    ) -> Result<NewSessionReplyOutbound, EciesSessionError> {
        let _ = local_id;
        let remote_key = RemoteStaticKey::from_public(alice_static_public);
        if self.sessions.contains_key(&remote_key)
            && self.sessions.len() >= self.config.max_peers as usize
        {
            return Err(EciesSessionError::PeerCapacity {
                maximum: self.config.max_peers,
            });
        }
        let provisional = self
            .provisional_responders
            .remove(&remote_key)
            .ok_or(EciesSessionError::NoProvisionalResponder)?;
        let sealed = match provisional.responder {
            ResponderState::Classical(responder) => {
                seal_new_session_reply(&responder, local_static_secret, payload, rng)?
            }
            ResponderState::Hybrid(responder) => {
                let hybrid =
                    seal_new_session_reply_hybrid(&responder, local_static_secret, payload, rng)?;
                self.evict_replaced_paired_session(remote_key);
                self.sessions.insert(
                    remote_key,
                    PairedSession {
                        outbound: hybrid.outbound_tag_set,
                        inbound: InboundTagWindow::new(
                            hybrid.inbound_tag_set,
                            self.config.max_tag_look_ahead as usize,
                        )?,
                        last_used_seconds: now_seconds,
                    },
                );
                return Ok(NewSessionReplyOutbound {
                    message: None,
                    hybrid_message: Some(hybrid.message),
                });
            }
        };
        let inbound = InboundTagWindow::new(
            sealed.inbound_tag_set,
            self.config.max_tag_look_ahead as usize,
        )?;
        self.evict_replaced_paired_session(remote_key);
        self.sessions.insert(
            remote_key,
            PairedSession {
                outbound: sealed.outbound_tag_set,
                inbound,
                last_used_seconds: now_seconds,
            },
        );
        Ok(NewSessionReplyOutbound {
            message: Some(sealed.message),
            hybrid_message: None,
        })
    }

    /// Accepts a New Session Reply for one of this manager's
    /// pending outbound handshakes. The reply tag selects the
    /// pending handshake; no caller-supplied remote identity is
    /// consulted. On success the paired session is installed under
    /// the remote static public key Alice bound into the handshake.
    pub fn accept_new_session_reply(
        &mut self,
        local_id: DestinationId,
        local_static_secret: &[u8; X25519_KEY_LENGTH],
        reply: &NewSessionReplyMessage,
        now_seconds: u32,
    ) -> Result<AcceptedNewSessionReply, EciesSessionError> {
        let _ = local_id;
        self.expire_pending_handshakes(now_seconds);
        let slot = *self
            .pending_reply_tags
            .get(&reply.tag)
            .ok_or(EciesSessionError::NoPendingHandshake)?;
        let pending = self.pending_initiated[slot]
            .take()
            .ok_or(EciesSessionError::NoPendingHandshake)?;
        let mut removed_pending_tags = Vec::new();
        self.pending_reply_tags.retain(|tag, index| {
            let keep = *index != slot;
            if !keep {
                removed_pending_tags.push(*tag);
            }
            keep
        });
        let remote_static_public = *pending.sender.bob_static_public();
        let result = (|| -> Result<
            (AcceptedNewSessionReply, RemoteStaticKey, PairedSession),
            EciesSessionError,
        > {
            let PendingSender::Classical(sender) = pending.sender else {
                return Err(EciesSessionError::Protocol(
                    "hybrid handshake cannot open a classical New Session Reply",
                ));
            };
            let opened = open_new_session_reply(&sender, local_static_secret, reply)?;
            let remote_key = RemoteStaticKey::from_public(&remote_static_public);
            if self.sessions.len() >= self.config.max_peers as usize
                && !self.sessions.contains_key(&remote_key)
            {
                return Err(EciesSessionError::PeerCapacity {
                    maximum: self.config.max_peers,
                });
            }
            let inbound = InboundTagWindow::new(
                opened.inbound_tag_set,
                self.config.max_tag_look_ahead as usize,
            )?;
            Ok((
                AcceptedNewSessionReply {
                    payload: opened.payload,
                    remote_static_public,
                },
                remote_key,
                PairedSession {
                    outbound: opened.outbound_tag_set,
                    inbound,
                    last_used_seconds: now_seconds,
                },
            ))
        })();
        let provenance = if result.is_ok() {
            InboundTagProvenance::PendingReplyAccepted
        } else {
            InboundTagProvenance::PendingReplyFailed
        };
        for tag in &removed_pending_tags {
            self.record_removed_inbound_tag(*tag, provenance);
        }
        let (accepted, remote_key, paired) = result?;
        self.evict_replaced_paired_session(remote_key);
        self.sessions.insert(remote_key, paired);
        Ok(accepted)
    }

    /// Opens a hybrid New Session and retains the encapsulation key
    /// for the reply.
    pub fn accept_hybrid_new_session(
        &mut self,
        local_id: DestinationId,
        local_static_secret: &[u8; X25519_KEY_LENGTH],
        local_static_public: &[u8; X25519_KEY_LENGTH],
        message: &HybridBoundNewSessionMessage,
        now_seconds: u32,
    ) -> Result<AcceptedNewSession, EciesSessionError> {
        let _ = local_id;
        if self
            .seen_new_session_ephemerals
            .iter()
            .any(|seen| *seen == *message.representative.as_bytes())
        {
            return Err(EciesSessionError::DuplicateNewSession);
        }
        let opened =
            open_bound_new_session_hybrid(local_static_secret, local_static_public, message)?;
        self.remember_new_session_ephemeral(message.representative.as_bytes());
        let alice_static_public = opened.responder.alice_static_public;
        if !self
            .provisional_responders
            .contains_key(&RemoteStaticKey::from_public(&alice_static_public))
            && self.provisional_responders.len() >= self.config.max_pending_handshakes as usize
        {
            return Err(EciesSessionError::PendingHandshakeCapacity {
                maximum: self.config.max_pending_handshakes,
            });
        }
        self.provisional_responders.insert(
            RemoteStaticKey::from_public(&alice_static_public),
            ProvisionalResponder {
                responder: ResponderState::Hybrid(opened.responder),
                last_used_seconds: now_seconds,
            },
        );
        Ok(AcceptedNewSession {
            payload: opened.payload,
            alice_static_public,
        })
    }

    /// Tries hybrid ML-KEM-768 when the message is long enough, then
    /// type 4 when that authentication fails and type-4 fallback is
    /// enabled.
    pub fn accept_new_session_bytes(
        &mut self,
        local_id: DestinationId,
        local_static_secret: &[u8; X25519_KEY_LENGTH],
        local_static_public: &[u8; X25519_KEY_LENGTH],
        bytes: &[u8],
        now_seconds: u32,
    ) -> Result<AcceptedNewSession, EciesSessionError> {
        if hybrid_new_session_candidate(bytes.len()) {
            if let Ok(message) =
                HybridBoundNewSessionMessage::decode(bytes, MAX_NEW_SESSION_CIPHERTEXT)
            {
                match self.accept_hybrid_new_session(
                    local_id,
                    local_static_secret,
                    local_static_public,
                    &message,
                    now_seconds,
                ) {
                    Ok(accepted) => return Ok(accepted),
                    Err(EciesSessionError::Ecies(EciesError::AuthenticationFailed))
                        if self.type4_fallback => {}
                    Err(error) => return Err(error),
                }
            } else if !self.type4_fallback {
                return Err(EciesSessionError::Ecies(EciesError::CiphertextTooShort {
                    actual: bytes.len(),
                    minimum: i2pr_crypto::HYBRID_NEW_SESSION_MIN_LENGTH,
                }));
            }
        }
        let message = BoundNewSessionMessage::decode(bytes, MAX_NEW_SESSION_CIPHERTEXT)?;
        self.accept_new_session(
            local_id,
            local_static_secret,
            local_static_public,
            &message,
            now_seconds,
        )
    }

    /// Whether the pending handshake selected by `tag` is hybrid.
    pub fn pending_reply_is_hybrid(&self, tag: &[u8; SESSION_TAG_LENGTH]) -> bool {
        self.pending_reply_tags
            .get(tag)
            .and_then(|slot| self.pending_initiated.get(*slot))
            .and_then(|pending| pending.as_ref())
            .is_some_and(|pending| pending.sender.is_hybrid())
    }

    /// Accepts a hybrid New Session Reply for a pending hybrid handshake.
    pub fn accept_hybrid_new_session_reply(
        &mut self,
        local_id: DestinationId,
        local_static_secret: &[u8; X25519_KEY_LENGTH],
        reply: &HybridNewSessionReplyMessage,
        now_seconds: u32,
    ) -> Result<AcceptedNewSessionReply, EciesSessionError> {
        let _ = local_id;
        self.expire_pending_handshakes(now_seconds);
        let slot = *self
            .pending_reply_tags
            .get(&reply.tag)
            .ok_or(EciesSessionError::NoPendingHandshake)?;
        let pending = self.pending_initiated[slot]
            .take()
            .ok_or(EciesSessionError::NoPendingHandshake)?;
        let mut removed_pending_tags = Vec::new();
        self.pending_reply_tags.retain(|tag, index| {
            let keep = *index != slot;
            if !keep {
                removed_pending_tags.push(*tag);
            }
            keep
        });
        let remote_static_public = *pending.sender.bob_static_public();
        let result = (|| -> Result<
            (AcceptedNewSessionReply, RemoteStaticKey, PairedSession),
            EciesSessionError,
        > {
            let PendingSender::Hybrid(sender) = pending.sender else {
                return Err(EciesSessionError::Protocol(
                    "classical handshake cannot open a hybrid New Session Reply",
                ));
            };
            let opened = open_new_session_reply_hybrid(&sender, local_static_secret, reply)?;
            let remote_key = RemoteStaticKey::from_public(&remote_static_public);
            if self.sessions.len() >= self.config.max_peers as usize
                && !self.sessions.contains_key(&remote_key)
            {
                return Err(EciesSessionError::PeerCapacity {
                    maximum: self.config.max_peers,
                });
            }
            let inbound = InboundTagWindow::new(
                opened.inbound_tag_set,
                self.config.max_tag_look_ahead as usize,
            )?;
            Ok((
                AcceptedNewSessionReply {
                    payload: opened.payload,
                    remote_static_public,
                },
                remote_key,
                PairedSession {
                    outbound: opened.outbound_tag_set,
                    inbound,
                    last_used_seconds: now_seconds,
                },
            ))
        })();
        let provenance = if result.is_ok() {
            InboundTagProvenance::PendingReplyAccepted
        } else {
            InboundTagProvenance::PendingReplyFailed
        };
        for tag in &removed_pending_tags {
            self.record_removed_inbound_tag(*tag, provenance);
        }
        let (accepted, remote_key, paired) = result?;
        self.evict_replaced_paired_session(remote_key);
        self.sessions.insert(remote_key, paired);
        Ok(accepted)
    }

    /// Decrypts an inbound Existing Session message against the
    /// paired session selected by its tag.
    pub fn accept_existing_session(
        &mut self,
        message: &ExistingSessionMessage,
    ) -> Result<AcceptedExistingSession, EciesSessionError> {
        let mut matched = None;
        for (remote_key, session) in self.sessions.iter_mut() {
            if let Some(index) = session.inbound.consume(&message.tag) {
                let opened = open_existing_session(&mut session.inbound.tag_set, index, message);
                let dropped_tags = session.inbound.trim_after_open(index);
                matched = Some((*remote_key, opened, dropped_tags));
                break;
            }
        }
        let Some((remote_key, opened, dropped_tags)) = matched else {
            return Err(EciesSessionError::UnknownSessionTag);
        };
        let provenance = if opened.is_ok() {
            InboundTagProvenance::PairedInboundOpened
        } else {
            InboundTagProvenance::PairedInboundFailed
        };
        self.record_removed_inbound_tag(message.tag, provenance);
        for tag in dropped_tags {
            self.record_removed_inbound_tag(tag, InboundTagProvenance::PairedInboundEvicted);
        }
        let payload = opened?;
        Ok(AcceptedExistingSession {
            payload,
            remote_static_public: *remote_key.public(),
        })
    }

    /// Drops pending outbound handshakes whose establish window
    /// elapsed and releases their reply-window tags. Returns the
    /// number of dropped handshakes.
    ///
    /// A pending handshake is dropped when
    /// `now_seconds.saturating_sub(created_seconds)` is greater than
    /// [`PENDING_HANDSHAKE_TIMEOUT_SECONDS`]. Callers that check
    /// pending-handshake capacity before composing a bound New
    /// Session invoke this first so stale slots are freed.
    ///
    /// This expiry keeps the bounded pending table from filling
    /// permanently when a destination does not answer a New Session.
    /// It is also invoked on every outbound compose and
    /// reply-acceptance path so a retransmitted SYN can allocate a
    /// fresh handshake while each sent New Session keeps its own reply
    /// context until [`PENDING_HANDSHAKE_TIMEOUT_SECONDS`].
    pub fn expire_pending_handshakes(&mut self, now_seconds: u32) -> usize {
        let mut dropped = 0_usize;
        for slot in self.pending_initiated.iter_mut() {
            let expired = slot.as_ref().is_some_and(|pending| {
                now_seconds.saturating_sub(pending.created_seconds)
                    > PENDING_HANDSHAKE_TIMEOUT_SECONDS
            });
            if expired {
                *slot = None;
                dropped = dropped.saturating_add(1);
            }
        }
        if dropped > 0 {
            let live: Vec<bool> = self.pending_initiated.iter().map(Option::is_some).collect();
            let mut expired_tags = Vec::new();
            self.pending_reply_tags.retain(|tag, index| {
                let keep = live.get(*index).copied().unwrap_or(false);
                if !keep {
                    expired_tags.push(*tag);
                }
                keep
            });
            for tag in expired_tags {
                self.record_removed_inbound_tag(tag, InboundTagProvenance::PendingReplyExpired);
            }
        }
        dropped
    }

    /// Advances the deterministic clock: expires stale sessions,
    /// pending handshakes, and provisional responders.
    pub fn advance_time(&mut self, now_seconds: u32) -> EciesAdvanceReport {
        let idle = self.config.idle_seconds;
        let mut expired = 0_usize;
        let mut evicted_tags = Vec::new();
        self.sessions.retain(|_, session| {
            let alive = now_seconds.saturating_sub(session.last_used_seconds) <= idle;
            if !alive {
                expired = expired.saturating_add(1);
                evicted_tags.extend(session.inbound.tags());
            }
            alive
        });
        for tag in evicted_tags {
            self.record_removed_inbound_tag(tag, InboundTagProvenance::PairedInboundEvicted);
        }
        let dropped_pending = self.expire_pending_handshakes(now_seconds);
        let before_provisional = self.provisional_responders.len();
        self.provisional_responders.retain(|_, provisional| {
            now_seconds.saturating_sub(provisional.last_used_seconds) <= idle
        });
        let dropped_provisional = before_provisional - self.provisional_responders.len();
        EciesAdvanceReport {
            expired_sessions: expired,
            dropped_replay_entries: dropped_pending + dropped_provisional,
            pending_handshakes: self.pending_initiated.iter().flatten().count() as u16,
        }
    }

    fn remember_new_session_ephemeral(&mut self, representative: &[u8; REPRESENTATIVE_LENGTH]) {
        if self.seen_new_session_ephemerals.len() >= self.config.max_pending_handshakes as usize {
            self.seen_new_session_ephemerals.pop_front();
        }
        self.seen_new_session_ephemerals.push_back(*representative);
    }
}

/// Encrypted ECIES outbound message produced by the manager.
#[derive(Debug)]
pub enum EciesOutboundMessage {
    /// A bound New Session handshake message. The manager retains
    /// the pending reply window internally.
    NewSession {
        /// The wire-encoded bound New Session message.
        message: BoundNewSessionMessage,
    },
    /// Hybrid ML-KEM-768 New Session.
    HybridNewSession {
        /// The hybrid wire message.
        message: HybridBoundNewSessionMessage,
    },
    /// A New Session Reply sealed from the retained responder
    /// context of a previously accepted inbound bound New Session.
    /// The paired session is promoted on both sides on delivery.
    NewSessionReply(NewSessionReplyMessage),
    /// Hybrid ML-KEM-768 New Session Reply.
    HybridNewSessionReply(HybridNewSessionReplyMessage),
    /// An Existing Session message riding the paired outbound tag
    /// set.
    Existing(ExistingSessionMessage),
}

impl EciesOutboundMessage {
    /// Diagnostic name for the emitted destination ECIES form. The
    /// value is derived from the typed variant, never from wire
    /// bytes or magic markers.
    pub const fn form_name(&self) -> &'static str {
        match self {
            Self::NewSession { .. } | Self::HybridNewSession { .. } => "new-session",
            Self::NewSessionReply(_) | Self::HybridNewSessionReply(_) => "new-session-reply",
            Self::Existing(_) => "existing-session",
        }
    }
}

/// Destination-scoped outbound form the manager selects for the
/// next send to one remote static key. See
/// [`EciesSessionManager::planned_outbound_form`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlannedOutboundForm {
    /// A fresh bound New Session handshake will be allocated.
    BoundNewSession,
    /// The retained New Session Reply context will be sealed.
    NewSessionReply,
    /// The paired Existing Session outbound tag set will be used.
    ExistingSession,
}

/// Decrypted inbound bound New Session result.
#[derive(Debug)]
pub struct AcceptedNewSession {
    /// The decrypted Garlic Clove payload.
    pub payload: Vec<u8>,
    /// The sender's X25519 static public key (session identity).
    pub alice_static_public: [u8; X25519_KEY_LENGTH],
}

/// Wire-bound New Session Reply ready for transmission.
#[derive(Debug)]
pub struct NewSessionReplyOutbound {
    /// Classical reply. Absent when `hybrid_message` is set.
    pub message: Option<NewSessionReplyMessage>,
    /// Hybrid ML-KEM-768 reply. Absent on the type-4 path.
    pub hybrid_message: Option<HybridNewSessionReplyMessage>,
}

/// Decrypted inbound New Session Reply result.
#[derive(Debug)]
pub struct AcceptedNewSessionReply {
    /// The decrypted Garlic Clove payload.
    pub payload: Vec<u8>,
    /// The remote static public key the session is paired under.
    pub remote_static_public: [u8; X25519_KEY_LENGTH],
}

/// Decrypted inbound Existing Session result.
#[derive(Debug)]
pub struct AcceptedExistingSession {
    /// The decrypted Garlic Clove payload.
    pub payload: Vec<u8>,
    /// The remote static public key the session is paired under.
    pub remote_static_public: [u8; X25519_KEY_LENGTH],
}

/// Classification outcome for [`EciesSessionManager::classify`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClassifiedInbound {
    /// The leading tag matches a pending outbound handshake's
    /// reply window.
    NewSessionReply,
    /// The leading tag matches an established session's inbound
    /// window.
    ExistingSession,
    /// No tag matched; the length is consistent with a bound New
    /// Session message.
    CandidateNewSession,
    /// The envelope matches no known classification.
    Unknown(ClassifiedUnknown),
}

/// Typed unknown-classification reasons.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClassifiedUnknown {
    /// The envelope is shorter than the smallest valid ECIES
    /// message.
    TooShort {
        /// Observed byte count.
        actual: usize,
        /// Smallest acceptable byte count.
        minimum: usize,
    },
    /// The leading 8 bytes match no window and the envelope is too
    /// short to be a New Session.
    UnmatchedTag,
}

/// Aggregated report from [`EciesSessionManager::advance_time`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EciesAdvanceReport {
    /// Number of expired paired sessions dropped by the advance.
    pub expired_sessions: usize,
    /// Number of stale pending handshakes plus provisional
    /// responders dropped by the advance.
    pub dropped_replay_entries: usize,
    /// Pending outbound handshakes still held.
    pub pending_handshakes: u16,
}

/// Typed session-manager failures.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum EciesSessionError {
    /// The wrapped ECIES primitive returned a typed error.
    #[error("ECIES session primitive failed: {0}")]
    Ecies(#[from] EciesError),
    /// The pending-handshake capacity was exhausted.
    #[error("ECIES pending-handshake capacity {maximum} exhausted")]
    PendingHandshakeCapacity {
        /// Accepted ceiling.
        maximum: u16,
    },
    /// The paired-session peer capacity was exhausted.
    #[error("ECIES paired-session capacity {maximum} exhausted")]
    PeerCapacity {
        /// Accepted ceiling.
        maximum: u16,
    },
    /// The caller addressed a session that does not exist.
    #[error("ECIES session not found for remote destination")]
    NoSession,
    /// No pending outbound handshake matched the reply tag.
    #[error("ECIES New Session Reply matched no pending handshake")]
    NoPendingHandshake,
    /// No provisional responder exists for the supplied remote
    /// static key.
    #[error("ECIES no provisional responder for remote static key")]
    NoProvisionalResponder,
    /// The inbound tag matched no established session window.
    #[error("ECIES Existing Session tag matched no session window")]
    UnknownSessionTag,
    /// A replayed bound New Session (duplicate ephemeral) was
    /// rejected.
    #[error("ECIES duplicate bound New Session rejected")]
    DuplicateNewSession,
    /// The session manager detected a protocol-level violation.
    #[error("ECIES session manager protocol violation: {0}")]
    Protocol(&'static str),
}

/// Decode a payload from the ECIES decoded bytes into a typed
/// Garlic Clove block.
pub fn decode_decrypted_payload(plaintext: &[u8]) -> Result<GarlicCloveBlock, EciesPayloadError> {
    let sequence = EciesPayloadSequence::decode(plaintext, plaintext.len(), false)
        .map_err(EciesPayloadError::Codec)?;
    sequence
        .into_blocks()
        .into_iter()
        .find_map(|block| match block {
            EciesPayloadBlock::GarlicClove(clove) => Some(clove),
            _ => None,
        })
        .ok_or(EciesPayloadError::NoClove)
}

/// Encode a Garlic Clove into the I2P ECIES payload block sequence.
pub fn encode_garlic_clove_payload(clove: GarlicCloveBlock) -> Result<Vec<u8>, EciesPayloadError> {
    let mut sequence = EciesPayloadSequence::empty();
    // Mandates a DateTime first block in a New
    // Session payload. Existing Session messages may omit the
    // DateTime because they ride an installed session. The
    // caller decides which case applies; the ECIES layer
    // itself does not insert a DateTime here.
    sequence
        .push(EciesPayloadBlock::GarlicClove(clove))
        .map_err(EciesPayloadError::Codec)?;
    sequence
        .encode_to_vec(crate::message::MAX_DESTINATION_PAYLOAD_BYTES, false)
        .map_err(EciesPayloadError::Codec)
}

/// Encode a New Session Garlic payload that contains a DateTime
/// block followed by the supplied Garlic Clove.
pub fn encode_new_session_payload(
    now_seconds: u32,
    clove: GarlicCloveBlock,
) -> Result<Vec<u8>, EciesPayloadError> {
    let mut sequence = EciesPayloadSequence::empty();
    sequence
        .push(EciesPayloadBlock::DateTime(now_seconds))
        .map_err(EciesPayloadError::Codec)?;
    sequence
        .push(EciesPayloadBlock::GarlicClove(clove))
        .map_err(EciesPayloadError::Codec)?;
    sequence
        .encode_to_vec(crate::message::MAX_DESTINATION_PAYLOAD_BYTES, true)
        .map_err(EciesPayloadError::Codec)
}

/// Build the local Garlic Clove block for a destination-local
/// payload destined for `now_seconds` and `message_id`. The
/// short-form I2NP message bytes are passed through unchanged.
pub fn local_clove(now_seconds: u32, message_id: u32, i2np_body: Vec<u8>) -> GarlicCloveBlock {
    let _ = (now_seconds, message_id);
    GarlicCloveBlock {
        delivery: GarlicDelivery::Local,
        message: i2np_body,
    }
}

/// Typed payload encoding/decoding failures.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EciesPayloadError {
    /// The I2P ECIES payload codec rejected the input.
    #[error("ECIES payload codec error: {0}")]
    Codec(i2pr_proto::CodecError),
    /// No Garlic Clove block was present in the decoded payload.
    #[error("ECIES decrypted payload did not contain a Garlic Clove")]
    NoClove,
    /// A reply/existing payload carried more application data cloves
    /// than the bundling bound accepts.
    #[error("ECIES payload carries {actual} data cloves, maximum {maximum}")]
    TooManyDataCloves {
        /// Supplied data clove count.
        actual: usize,
        /// Accepted maximum.
        maximum: usize,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::DestinationIdentity;
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    fn corrupt_last_byte(mut bytes: Vec<u8>) -> Vec<u8> {
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        bytes
    }

    fn initiate_new_session(
        alice_session: &mut EciesSessionManager,
        alice: &DestinationIdentity,
        bob: &DestinationIdentity,
        now_seconds: u32,
        rng: &mut ChaCha8Rng,
    ) -> i2pr_crypto::BoundNewSessionMessage {
        let outbound = alice_session
            .encrypt_to_remote(
                alice.id(),
                alice.static_secret_bytes(),
                &[0x22; 32],
                &bob.static_public_bytes(),
                &[0x55; 16],
                now_seconds,
                rng,
            )
            .expect("initiate bound new session");
        match outbound {
            EciesOutboundMessage::NewSession { message } => message,
            other => panic!("expected bound new session, got {}", other.form_name()),
        }
    }

    fn paired_managers(
        seed: u64,
        now_seconds: u32,
    ) -> (
        DestinationIdentity,
        DestinationIdentity,
        EciesSessionManager,
        EciesSessionManager,
        ChaCha8Rng,
    ) {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let alice = DestinationIdentity::generate(&mut rng).expect("alice identity");
        let bob = DestinationIdentity::generate(&mut rng).expect("bob identity");
        let mut alice_session = EciesSessionManager::new(EciesSessionConfig::balanced());
        let mut bob_session = EciesSessionManager::new(EciesSessionConfig::balanced());
        let message = initiate_new_session(&mut alice_session, &alice, &bob, now_seconds, &mut rng);
        bob_session
            .accept_new_session(
                bob.id(),
                bob.static_secret_bytes(),
                &bob.static_public_bytes(),
                &message,
                now_seconds,
            )
            .expect("bob accepts new session");
        let reply = bob_session
            .seal_new_session_reply_for(
                bob.id(),
                bob.static_secret_bytes(),
                &alice.static_public_bytes(),
                &[0x66; 16],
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
        (alice, bob, alice_session, bob_session, rng)
    }

    fn existing_from_alice(
        alice: &DestinationIdentity,
        bob: &DestinationIdentity,
        alice_session: &mut EciesSessionManager,
        now_seconds: u32,
        rng: &mut ChaCha8Rng,
        payload: &[u8],
    ) -> ExistingSessionMessage {
        let outbound = alice_session
            .encrypt_to_remote(
                alice.id(),
                alice.static_secret_bytes(),
                &[0x22; 32],
                &bob.static_public_bytes(),
                payload,
                now_seconds,
                rng,
            )
            .expect("seal existing session");
        match outbound {
            EciesOutboundMessage::Existing(message) => message,
            other => panic!("expected existing session, got {}", other.form_name()),
        }
    }

    #[test]
    fn inbound_tag_provenance_history_is_bounded() {
        assert_eq!(MAX_INBOUND_TAG_PROVENANCE_ENTRIES, 512);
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

        let tag_a = [0x11; SESSION_TAG_LENGTH];
        let tag_b = [0x22; SESSION_TAG_LENGTH];
        let mut capacity_one = InboundTagProvenanceHistory::new(1);
        capacity_one.record(tag_a, InboundTagProvenance::PendingReplyLive);
        assert_eq!(capacity_one.entries.len(), 1);
        assert_eq!(
            capacity_one.lookup(&tag_a),
            Some(InboundTagProvenance::PendingReplyLive)
        );
        capacity_one.record(tag_b, InboundTagProvenance::PendingReplyExpired);
        assert_eq!(capacity_one.entries.len(), 1);
        assert_eq!(capacity_one.lookup(&tag_a), None);
        assert_eq!(
            capacity_one.lookup(&tag_b),
            Some(InboundTagProvenance::PendingReplyExpired)
        );

        let mut exact = InboundTagProvenanceHistory::new(MAX_INBOUND_TAG_PROVENANCE_ENTRIES);
        let tag_for = |index: usize| {
            let mut tag = [0_u8; SESSION_TAG_LENGTH];
            tag[..4].copy_from_slice(&(index as u32).to_be_bytes());
            tag
        };
        for index in 0..MAX_INBOUND_TAG_PROVENANCE_ENTRIES {
            exact.record(tag_for(index), InboundTagProvenance::PairedInboundEvicted);
        }
        assert_eq!(exact.entries.len(), MAX_INBOUND_TAG_PROVENANCE_ENTRIES);
        assert_eq!(
            exact.lookup(&tag_for(0)),
            Some(InboundTagProvenance::PairedInboundEvicted)
        );
        assert_eq!(
            exact.lookup(&tag_for(MAX_INBOUND_TAG_PROVENANCE_ENTRIES - 1)),
            Some(InboundTagProvenance::PairedInboundEvicted)
        );

        let overflow_tag = tag_for(MAX_INBOUND_TAG_PROVENANCE_ENTRIES);
        exact.record(overflow_tag, InboundTagProvenance::PendingReplyFailed);
        assert_eq!(exact.entries.len(), MAX_INBOUND_TAG_PROVENANCE_ENTRIES);
        assert_eq!(exact.lookup(&tag_for(0)), None);
        assert_eq!(
            exact.lookup(&overflow_tag),
            Some(InboundTagProvenance::PendingReplyFailed)
        );

        exact.record(overflow_tag, InboundTagProvenance::PendingReplyAccepted);
        assert_eq!(
            exact.lookup(&overflow_tag),
            Some(InboundTagProvenance::PendingReplyAccepted)
        );
    }

    #[test]
    fn inbound_tag_provenance_records_every_removal_origin() {
        let now = 1_000_000_u32;

        // Pending reply live (read-only across repeated queries) and accepted.
        {
            let mut rng = ChaCha8Rng::seed_from_u64(0x6320_0101);
            let alice = DestinationIdentity::generate(&mut rng).expect("alice identity");
            let bob = DestinationIdentity::generate(&mut rng).expect("bob identity");
            let mut alice_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let mut bob_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let message = initiate_new_session(&mut alice_session, &alice, &bob, now, &mut rng);
            bob_session
                .accept_new_session(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &bob.static_public_bytes(),
                    &message,
                    now,
                )
                .expect("bob accepts new session");
            let reply = bob_session
                .seal_new_session_reply_for(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &alice.static_public_bytes(),
                    &[0x66; 16],
                    now,
                    &mut rng,
                )
                .expect("bob seals reply");
            let reply_message = reply.message.expect("classical reply");
            let reply_tag = reply_message.tag;
            for _ in 0..3 {
                assert_eq!(
                    alice_session.inbound_tag_provenance(&reply_tag),
                    InboundTagProvenance::PendingReplyLive
                );
            }
            alice_session
                .accept_new_session_reply(
                    alice.id(),
                    alice.static_secret_bytes(),
                    &reply_message,
                    now,
                )
                .expect("read-only queries preserve reply acceptance");
            assert_eq!(
                alice_session.inbound_tag_provenance(&reply_tag),
                InboundTagProvenance::PendingReplyAccepted
            );
        }

        // Pending reply failed after removal.
        {
            let mut rng = ChaCha8Rng::seed_from_u64(0x6320_0102);
            let alice = DestinationIdentity::generate(&mut rng).expect("alice identity");
            let bob = DestinationIdentity::generate(&mut rng).expect("bob identity");
            let mut alice_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let mut bob_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let message = initiate_new_session(&mut alice_session, &alice, &bob, now, &mut rng);
            bob_session
                .accept_new_session(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &bob.static_public_bytes(),
                    &message,
                    now,
                )
                .expect("bob accepts new session");
            let reply = bob_session
                .seal_new_session_reply_for(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &alice.static_public_bytes(),
                    &[0x66; 16],
                    now,
                    &mut rng,
                )
                .expect("bob seals reply");
            let reply_message = reply.message.expect("classical reply");
            let corrupted = corrupt_last_byte(
                reply_message
                    .encode_to_vec(i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
                    .expect("encode reply"),
            );
            let corrupted_reply =
                NewSessionReplyMessage::decode(&corrupted, i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
                    .expect("decode corrupted reply");
            assert_eq!(
                alice_session.inbound_tag_provenance(&corrupted_reply.tag),
                InboundTagProvenance::PendingReplyLive
            );
            let error = alice_session
                .accept_new_session_reply(
                    alice.id(),
                    alice.static_secret_bytes(),
                    &corrupted_reply,
                    now,
                )
                .expect_err("corrupted reply fails");
            assert!(matches!(
                error,
                EciesSessionError::Ecies(EciesError::AuthenticationFailed)
            ));
            assert_eq!(
                alice_session.inbound_tag_provenance(&corrupted_reply.tag),
                InboundTagProvenance::PendingReplyFailed
            );
        }

        // Pending reply expired.
        {
            let mut rng = ChaCha8Rng::seed_from_u64(0x6320_0103);
            let alice = DestinationIdentity::generate(&mut rng).expect("alice identity");
            let bob = DestinationIdentity::generate(&mut rng).expect("bob identity");
            let mut alice_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let _ = initiate_new_session(&mut alice_session, &alice, &bob, now, &mut rng);
            let tag = *alice_session
                .pending_reply_tags
                .keys()
                .next()
                .expect("pending reply tag");
            assert_eq!(
                alice_session.inbound_tag_provenance(&tag),
                InboundTagProvenance::PendingReplyLive
            );
            assert_eq!(
                alice_session.expire_pending_handshakes(
                    now.saturating_add(PENDING_HANDSHAKE_TIMEOUT_SECONDS)
                        .saturating_add(1)
                ),
                1
            );
            assert_eq!(
                alice_session.inbound_tag_provenance(&tag),
                InboundTagProvenance::PendingReplyExpired
            );
        }

        // Paired inbound live (read-only across repeated queries) and opened.
        {
            let (alice, bob, mut alice_session, mut bob_session, mut rng) =
                paired_managers(0x6320_0104, now);
            let message =
                existing_from_alice(&alice, &bob, &mut alice_session, now, &mut rng, &[0x71; 16]);
            for _ in 0..3 {
                assert_eq!(
                    bob_session.inbound_tag_provenance(&message.tag),
                    InboundTagProvenance::PairedInboundLive
                );
            }
            let accepted = bob_session
                .accept_existing_session(&message)
                .expect("read-only queries preserve existing open");
            assert_eq!(accepted.remote_static_public, alice.static_public_bytes());
            assert_eq!(
                bob_session.inbound_tag_provenance(&message.tag),
                InboundTagProvenance::PairedInboundOpened
            );
        }

        // Paired inbound failed after consume.
        {
            let (alice, bob, mut alice_session, mut bob_session, mut rng) =
                paired_managers(0x6320_0105, now);
            let message =
                existing_from_alice(&alice, &bob, &mut alice_session, now, &mut rng, &[0x72; 16]);
            let tag = message.tag;
            let corrupted = corrupt_last_byte(
                message
                    .encode_to_vec(i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
                    .expect("encode existing session"),
            );
            let corrupted_message =
                ExistingSessionMessage::decode(&corrupted, i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
                    .expect("decode corrupted existing session");
            assert_eq!(corrupted_message.tag, tag);
            assert_eq!(
                bob_session.inbound_tag_provenance(&tag),
                InboundTagProvenance::PairedInboundLive
            );
            let error = bob_session
                .accept_existing_session(&corrupted_message)
                .expect_err("corrupted existing session fails");
            assert!(matches!(
                error,
                EciesSessionError::Ecies(EciesError::AuthenticationFailed)
            ));
            assert_eq!(
                bob_session.inbound_tag_provenance(&tag),
                InboundTagProvenance::PairedInboundFailed
            );
        }

        // Paired inbound evicted by idle expiry.
        {
            let (alice, bob, mut alice_session, mut bob_session, mut rng) =
                paired_managers(0x6320_0106, now);
            let message =
                existing_from_alice(&alice, &bob, &mut alice_session, now, &mut rng, &[0x73; 16]);
            assert_eq!(
                bob_session.inbound_tag_provenance(&message.tag),
                InboundTagProvenance::PairedInboundLive
            );
            let idle = bob_session.config().idle_seconds();
            let report = bob_session.advance_time(now.saturating_add(idle).saturating_add(1));
            assert_eq!(report.expired_sessions, 1);
            assert_eq!(
                bob_session.inbound_tag_provenance(&message.tag),
                InboundTagProvenance::PairedInboundEvicted
            );
        }

        // Paired inbound evicted by replacement at session insertion.
        {
            let (alice, bob, mut alice_session, mut bob_session, mut rng) =
                paired_managers(0x6320_0107, now);
            let old_message =
                existing_from_alice(&alice, &bob, &mut alice_session, now, &mut rng, &[0x74; 16]);
            assert_eq!(
                bob_session.inbound_tag_provenance(&old_message.tag),
                InboundTagProvenance::PairedInboundLive
            );
            let mut fresh_alice_session = EciesSessionManager::new(EciesSessionConfig::balanced());
            let message =
                initiate_new_session(&mut fresh_alice_session, &alice, &bob, now, &mut rng);
            bob_session
                .accept_new_session(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &bob.static_public_bytes(),
                    &message,
                    now,
                )
                .expect("bob accepts replacement handshake");
            let reply = bob_session
                .seal_new_session_reply_for(
                    bob.id(),
                    bob.static_secret_bytes(),
                    &alice.static_public_bytes(),
                    &[0x75; 16],
                    now,
                    &mut rng,
                )
                .expect("bob seals replacement reply");
            assert!(reply.message.is_some());
            assert_eq!(
                bob_session.inbound_tag_provenance(&old_message.tag),
                InboundTagProvenance::PairedInboundEvicted
            );
        }

        // Paired inbound evicted by trim after opening a high index.
        {
            let (alice, bob, mut alice_session, mut bob_session, mut rng) =
                paired_managers(0x6320_0108, now);
            let lookahead = bob_session.config().max_tag_look_ahead();
            assert!(lookahead >= 2);
            let mut held_tag = [0_u8; SESSION_TAG_LENGTH];
            let mut deliver = Vec::new();
            for index in 0..=801_usize {
                let payload = index.to_be_bytes();
                let message =
                    existing_from_alice(&alice, &bob, &mut alice_session, now, &mut rng, &payload);
                if index == 0 {
                    held_tag = message.tag;
                }
                if index >= lookahead - 1 {
                    deliver.push(message);
                }
            }
            for message in &deliver {
                bob_session
                    .accept_existing_session(message)
                    .expect("ordered existing session opens");
            }
            assert_eq!(
                bob_session.inbound_tag_provenance(&held_tag),
                InboundTagProvenance::PairedInboundEvicted
            );
        }

        let empty = EciesSessionManager::new(EciesSessionConfig::balanced());
        assert_eq!(
            empty.inbound_tag_provenance(&[0xEE; SESSION_TAG_LENGTH]),
            InboundTagProvenance::Unmatched
        );
    }
}
