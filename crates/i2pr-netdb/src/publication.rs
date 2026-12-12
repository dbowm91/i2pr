//! Local RouterInfo publication coordinator.
//!
//! The coordinator emits one bounded `DatabaseStore` attempt per
//! nearest eligible floodfill without becoming a live effects
//! service. It does not open sockets, does not build exploratory
//! tunnels, and does not sign a fresh `RouterInfo` per retry.

use std::collections::BTreeMap;

use i2pr_proto::{DatabaseStoreData, DatabaseStoreMessage, DeferredPayload, Hash, I2npBody};
use thiserror::Error;

use crate::local::LocalRouterInfo;
use crate::lookup_id::LookupKind;
use crate::lookup_policy::{
    DEFAULT_MAX_CANDIDATES_CONSIDERED, DEFAULT_MAX_PEERS_PER_LOOKUP, LookupPolicy,
};
use crate::router_info::RouterHash;
use crate::store::RouterInfoStore;
use crate::version::VersionRefusalCounts;

/// Maximum number of concurrent publication attempts the coordinator
/// will track. The bound is intentionally small to keep runtime
/// ownership tight.
pub const MAX_PUBLICATION_ATTEMPTS: usize = 32;

/// The eligible DSM publication targets and the counted API-version refusals.
///
/// The targets are the floodfills that satisfy the DSM
/// minimum-version floor; the refusals count the floodfills that did not,
/// by reason. No peer hash, address, key, or payload is retained here beyond
/// the target set the coordinator must already hold.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FloodfillTargetSelection {
    targets: Vec<RouterHash>,
    refusals: VersionRefusalCounts,
}

impl FloodfillTargetSelection {
    /// The eligible publication targets, in nearest order.
    pub fn targets(&self) -> &[RouterHash] {
        &self.targets
    }

    /// The counted API-version refusals.
    pub const fn refusals(&self) -> &VersionRefusalCounts {
        &self.refusals
    }

    /// Whether no eligible target remains.
    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    /// The number of eligible targets.
    pub fn len(&self) -> usize {
        self.targets.len()
    }
}

/// Diagnostic failures for the publication coordinator.
#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum PublicationError {
    /// A publication attempt referenced an unknown request identifier.
    #[error("unknown publication request id {request_id}")]
    UnknownRequest {
        /// The unknown request identifier.
        request_id: u64,
    },
    /// A retry was issued after the publication already terminated.
    #[error("publication request id {request_id} already terminated")]
    AlreadyTerminal {
        /// The terminating request identifier.
        request_id: u64,
    },
    /// A reply token reused a value already bound to another attempt.
    #[error("reply token {token} reused across attempts")]
    ReplyTokenReuse {
        /// The reused reply token.
        token: u32,
    },
    /// A request id reused a value already bound to another attempt.
    #[error("publication request id {request_id} reused across attempts")]
    RequestIdReuse {
        /// The reused request identifier.
        request_id: u64,
    },
    /// The coordinator was asked to publish while no local RouterInfo
    /// snapshot was registered.
    #[error("no local RouterInfo snapshot registered")]
    NoLocalSnapshot,
}

/// State of a single publication attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PublicationAttemptState {
    /// The attempt is queued and the runtime has not yet acknowledged
    /// the corresponding send.
    Queued,
    /// The attempt was acknowledged as delivered by the runtime.
    Delivered,
    /// The attempt was acknowledged as a delivery failure.
    DeliveryFailed,
    /// The attempt received a matching DeliveryStatus ack.
    Acknowledged,
    /// The attempt received an unexpected or rejected DeliveryStatus.
    Rejected,
    /// The attempt was cancelled.
    Cancelled,
}

/// Bounded per-attempt bookkeeping.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublicationAttempt {
    request_id: u64,
    peer: RouterHash,
    reply_token: u32,
    state: PublicationAttemptState,
}

impl PublicationAttempt {
    /// Returns the peer RouterHash this attempt targets.
    pub const fn peer(&self) -> RouterHash {
        self.peer
    }

    /// Returns the bounded reply token the coordinator minted for
    /// this attempt.
    pub const fn reply_token(&self) -> u32 {
        self.reply_token
    }

    /// Returns the request identifier the runtime uses to drive
    /// delivery outcomes.
    pub const fn request_id(&self) -> u64 {
        self.request_id
    }

    /// Returns the current attempt state.
    pub const fn state(&self) -> PublicationAttemptState {
        self.state
    }
}

/// Snapshot returned by [`PublicationCoordinator::snapshot`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublicationSnapshot {
    /// Number of attempts that are still queued, delivered, or
    /// acknowledged.
    pub active: usize,
    /// Number of attempts the runtime reported as delivery failures.
    pub failed: usize,
    /// Number of attempts that received a matching DeliveryStatus.
    pub acknowledged: usize,
    /// Number of attempts that received an unexpected DeliveryStatus.
    pub rejected: usize,
    /// Number of attempts cancelled locally.
    pub cancelled: usize,
}

/// The record a publication publishes: the local RouterHash and the
/// encoded RouterInfo bytes, taken from **one** record.
///
/// The store message's key, its reply gateway and its payload
/// must all describe the same record. Registering the record explicitly,
/// rather than re-encoding a snapshot at attempt time, is what makes that
/// provable rather than incidental.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublicationLocalRecord {
    hash: RouterHash,
    encoded: Vec<u8>,
}

impl PublicationLocalRecord {
    /// Builds a record from the local RouterHash and the encoded bytes.
    pub fn new(hash: RouterHash, encoded: Vec<u8>) -> Self {
        Self { hash, encoded }
    }

    /// The local RouterHash the record is published under.
    pub const fn hash(&self) -> RouterHash {
        self.hash
    }

    /// The encoded RouterInfo bytes.
    pub fn encoded(&self) -> &[u8] {
        &self.encoded
    }
}

/// Publication coordinator.
#[derive(Clone, Debug)]
pub struct PublicationCoordinator {
    policy: LookupPolicy,
    local_record: Option<PublicationLocalRecord>,
    attempts: BTreeMap<u64, PublicationAttempt>,
    tokens_by_value: BTreeMap<u32, u64>,
    next_request_id: u64,
    next_reply_token: u32,
}

impl PublicationCoordinator {
    /// Constructs a coordinator with the supplied bounded policy.
    pub fn new(policy: LookupPolicy) -> Self {
        Self {
            policy,
            local_record: None,
            attempts: BTreeMap::new(),
            tokens_by_value: BTreeMap::new(),
            next_request_id: 1,
            next_reply_token: 1,
        }
    }

    /// Registers the locally signed RouterInfo snapshot the
    /// coordinator will publish. The coordinator never re-signs the
    /// record; retried publication attempts reuse the supplied
    /// bytes.
    ///
    /// The snapshot becomes the coordinator's **record**, so the
    /// key, the reply gateway and the payload are one record by
    /// construction. A record that cannot be encoded leaves the
    /// coordinator without one, and every attempt is refused — the
    /// coordinator never publishes a partial record.
    pub fn register_local(&mut self, local: LocalRouterInfo) {
        let hash = local.router_hash();
        self.local_record = local
            .encoded(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .ok()
            .map(|encoded| PublicationLocalRecord::new(hash, encoded));
    }

    /// Registers the record a publication publishes.
    ///
    /// The router registers the record it **installed** — the
    /// bytes it hands to its peers' handshakes, which are the bytes that
    /// name the router's address — rather than a re-encoded copy of a
    /// different record. The key, the reply gateway and the payload then
    /// all come from this one record.
    pub fn register_record(&mut self, record: PublicationLocalRecord) {
        self.local_record = Some(record);
    }

    /// Returns the closest eligible floodfill set for the local
    /// RouterHash. The selector uses the policy's
    /// `max_candidates_considered` ceiling.
    ///
    /// The returned set contains only floodfills that satisfy the
    /// DSM minimum-version floor. A floodfill that publishes no comparable
    /// API version, or one below the floor, is never a publication target.
    pub fn nearest_floodfills(&self, store: &RouterInfoStore) -> Vec<RouterHash> {
        self.nearest_eligible_floodfills(store).targets
    }

    /// Returns the eligible floodfill publication targets together with the
    /// counted API-version refusals.
    ///
    /// The specification's API-version table attaches "minimum floodfill
    /// peers will send DSM to" to the level this router declares. A floodfill
    /// that publishes an unknown, uncomparable, or below-floor API version is
    /// refused, counted by reason, and excluded from the target set. The
    /// refusal is never a silent skip.
    ///
    /// The selection is the shared
    /// [`crate::lookup_policy::select_version_gated_floodfills`], so this
    /// enforcement point and the live publication paths share one
    /// implementation. The routing key is the local RouterHash and the local
    /// RouterHash is excluded, exactly as the hand-rolled selection did.
    pub fn nearest_eligible_floodfills(&self, store: &RouterInfoStore) -> FloodfillTargetSelection {
        let Some(local) = self.local_record.as_ref() else {
            return FloodfillTargetSelection::default();
        };
        let local_key = local.hash();
        let selection = crate::lookup_policy::select_version_gated_floodfills(
            store,
            &local_key,
            &[local_key],
            &self.policy,
        );
        FloodfillTargetSelection {
            targets: selection.targets().to_vec(),
            refusals: *selection.refusals(),
        }
    }

    /// Builds the `DatabaseStore` I2NP body for one publication
    /// attempt. Returns the body, the encoded RouterInfo bytes, the
    /// bounded reply token, and the request identifier. A retry of
    /// an existing attempt reuses the previously minted token so the
    /// remote peer can correlate the delivery acknowledgement.
    pub fn begin_attempt(
        &mut self,
        peer: RouterHash,
        store: &RouterInfoStore,
    ) -> Result<PublicationAttemptRecord, PublicationError> {
        let local = self
            .local_record
            .as_ref()
            .ok_or(PublicationError::NoLocalSnapshot)?;
        if self.attempts.len() >= MAX_PUBLICATION_ATTEMPTS {
            return Err(PublicationError::AlreadyTerminal { request_id: 0 });
        }
        if !store.contains(&peer) {
            return Err(PublicationError::NoLocalSnapshot);
        }
        let request_id = self.next_request_id;
        let reply_token = self.next_reply_token;
        if self.attempts.contains_key(&request_id) {
            return Err(PublicationError::RequestIdReuse { request_id });
        }
        if self.tokens_by_value.contains_key(&reply_token) {
            return Err(PublicationError::ReplyTokenReuse { token: reply_token });
        }
        // Request ids and reply tokens mint from 1. Zero is reserved: a
        // DatabaseStore reply token of 0 asks for no reply, and request id 0
        // is the unknown-request sentinel. After the type maximum the counter
        // wraps to 1. A value still bound to a live attempt was refused above.
        self.next_request_id = request_id.checked_add(1).unwrap_or(1);
        self.next_reply_token = reply_token.checked_add(1).unwrap_or(1);
        let encoded = local.encoded().to_vec();
        if encoded.len() > i2pr_proto::MAX_I2NP_PAYLOAD_SIZE - 64 {
            return Err(PublicationError::NoLocalSnapshot);
        }
        // The correlation token reaches the wire, so the peer can
        // answer with the DeliveryStatus that carries it. The reply form
        // is the reference's **direct** reply: a zero reply tunnel id
        // means "send the DeliveryStatus straight back to me"
        // (`libi2pd/I2NPProtocol.cpp:285`), and the gateway is the local
        // hash (`:287-289`). The token is the correlator's own, minted
        // above, so the wire token and the correlation key are the same
        // value by construction.
        let gzip_payload = gzip_encode(&encoded).map_err(|_| PublicationError::NoLocalSnapshot)?;
        if gzip_payload.len() > i2pr_proto::MAX_I2NP_PAYLOAD_SIZE - 64 {
            return Err(PublicationError::NoLocalSnapshot);
        }
        let local_hash = Hash::from_bytes(*local.hash().as_bytes());
        let store_message = DatabaseStoreMessage {
            key: local_hash,
            reply_token,
            reply_tunnel_id: Some(0),
            reply_gateway: Some(local_hash),
            data: DatabaseStoreData::RouterInfoCompressed(
                DeferredPayload::new(gzip_payload, i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
                    .map_err(|_| PublicationError::NoLocalSnapshot)?,
            ),
        };
        let body = I2npBody::DatabaseStore(Box::new(store_message.clone()));
        body.encode_to_vec(i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
            .map_err(|_| PublicationError::NoLocalSnapshot)?;
        let attempt = PublicationAttempt {
            request_id,
            peer,
            reply_token,
            state: PublicationAttemptState::Queued,
        };
        self.attempts.insert(request_id, attempt.clone());
        self.tokens_by_value.insert(reply_token, request_id);
        Ok(PublicationAttemptRecord {
            attempt,
            encoded,
            store_message,
        })
    }

    /// Reuses a previously built attempt record. The function only
    /// succeeds when the attempt is still active.
    pub fn retry_attempt(&mut self, request_id: u64) -> Result<(), PublicationError> {
        let attempt = self
            .attempts
            .get_mut(&request_id)
            .ok_or(PublicationError::UnknownRequest { request_id })?;
        match attempt.state {
            PublicationAttemptState::Queued
            | PublicationAttemptState::Delivered
            | PublicationAttemptState::DeliveryFailed
            | PublicationAttemptState::Rejected => {
                attempt.state = PublicationAttemptState::Queued;
                Ok(())
            }
            PublicationAttemptState::Acknowledged | PublicationAttemptState::Cancelled => {
                Err(PublicationError::AlreadyTerminal { request_id })
            }
        }
    }

    /// Marks an attempt as delivered. Idempotent.
    pub fn mark_delivered(&mut self, request_id: u64) -> Result<(), PublicationError> {
        let attempt = self
            .attempts
            .get_mut(&request_id)
            .ok_or(PublicationError::UnknownRequest { request_id })?;
        if matches!(
            attempt.state,
            PublicationAttemptState::Acknowledged | PublicationAttemptState::Cancelled
        ) {
            return Err(PublicationError::AlreadyTerminal { request_id });
        }
        attempt.state = PublicationAttemptState::Delivered;
        Ok(())
    }

    /// Marks an attempt as a delivery failure. Idempotent.
    pub fn mark_delivery_failed(&mut self, request_id: u64) -> Result<(), PublicationError> {
        let attempt = self
            .attempts
            .get_mut(&request_id)
            .ok_or(PublicationError::UnknownRequest { request_id })?;
        if matches!(
            attempt.state,
            PublicationAttemptState::Acknowledged | PublicationAttemptState::Cancelled
        ) {
            return Err(PublicationError::AlreadyTerminal { request_id });
        }
        attempt.state = PublicationAttemptState::DeliveryFailed;
        Ok(())
    }

    /// Correlates a `DeliveryStatus` reply with a tracked attempt. A
    /// mismatched token returns [`PublicationError::UnknownRequest`].
    pub fn correlate_delivery_status(
        &mut self,
        message_id: u32,
    ) -> Result<PublicationCorrelation, PublicationError> {
        let request_id = self
            .tokens_by_value
            .get(&message_id)
            .copied()
            .ok_or(PublicationError::UnknownRequest { request_id: 0 })?;
        let attempt = self
            .attempts
            .get_mut(&request_id)
            .ok_or(PublicationError::UnknownRequest { request_id })?;
        attempt.state = PublicationAttemptState::Acknowledged;
        Ok(PublicationCorrelation {
            request_id,
            message_id,
        })
    }

    /// Records a rejected `DeliveryStatus` (e.g. an existing token
    /// reported back as a failure code).
    pub fn record_rejection(&mut self, request_id: u64) -> Result<(), PublicationError> {
        let attempt = self
            .attempts
            .get_mut(&request_id)
            .ok_or(PublicationError::UnknownRequest { request_id })?;
        if matches!(
            attempt.state,
            PublicationAttemptState::Acknowledged | PublicationAttemptState::Cancelled
        ) {
            return Err(PublicationError::AlreadyTerminal { request_id });
        }
        attempt.state = PublicationAttemptState::Rejected;
        Ok(())
    }

    /// Cancels the supplied attempt. Cancellation is idempotent.
    pub fn cancel(&mut self, request_id: u64) -> Result<(), PublicationError> {
        let attempt = self
            .attempts
            .get_mut(&request_id)
            .ok_or(PublicationError::UnknownRequest { request_id })?;
        attempt.state = PublicationAttemptState::Cancelled;
        Ok(())
    }

    /// Returns the bounded attempt book. Used by tests and
    /// diagnostics.
    pub fn attempt(&self, request_id: u64) -> Option<&PublicationAttempt> {
        self.attempts.get(&request_id)
    }

    /// Returns the count of attempts in each terminal category.
    pub fn snapshot(&self) -> PublicationSnapshot {
        let mut snapshot = PublicationSnapshot {
            active: 0,
            failed: 0,
            acknowledged: 0,
            rejected: 0,
            cancelled: 0,
        };
        for attempt in self.attempts.values() {
            match attempt.state {
                PublicationAttemptState::Queued | PublicationAttemptState::Delivered => {
                    snapshot.active += 1
                }
                PublicationAttemptState::DeliveryFailed => snapshot.failed += 1,
                PublicationAttemptState::Acknowledged => snapshot.acknowledged += 1,
                PublicationAttemptState::Rejected => snapshot.rejected += 1,
                PublicationAttemptState::Cancelled => snapshot.cancelled += 1,
            }
        }
        snapshot
    }

    /// Indicates the coordinator requires a follow-up verification
    /// `DatabaseLookup` over an exploratory reply path before the
    /// publication can be considered complete.
    pub fn needs_verification_lookup(&self) -> bool {
        self.local_record.is_some()
    }

    /// Returns the bounded default policy used by callers that do not
    /// supply one.
    pub fn default_policy() -> LookupPolicy {
        LookupPolicy::new(
            DEFAULT_MAX_CANDIDATES_CONSIDERED,
            DEFAULT_MAX_PEERS_PER_LOOKUP,
            crate::lookup_policy::DEFAULT_MAX_SUGGESTED_HASHES,
            crate::lookup_policy::DEFAULT_SUGGESTED_HASH_LIMIT,
            crate::lookup_policy::DEFAULT_TOTAL_DEADLINE_MS,
            crate::lookup_policy::DEFAULT_PER_ATTEMPT_DEADLINE_MS,
        )
        .expect("default policy is valid")
    }

    /// Internal accessor used by the publication lookup helpers.
    pub fn lookup_kind(&self) -> LookupKind {
        LookupKind::RouterInfo
    }
}

/// Record returned by [`PublicationCoordinator::begin_attempt`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublicationAttemptRecord {
    /// Bounded per-attempt bookkeeping.
    pub attempt: PublicationAttempt,
    /// Already-encoded local RouterInfo bytes the runtime should
    /// transmit. The bytes never change across retry attempts.
    pub encoded: Vec<u8>,
    /// Typed `DatabaseStore` body the runtime must deliver. The
    /// coordinator is the authoritative owner of the message; the
    /// runtime adapter assigns standard-header fields and encodes
    /// the body exactly once.
    pub store_message: DatabaseStoreMessage,
}

/// Correlation result for a successful DeliveryStatus ack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublicationCorrelation {
    /// Publication attempt identifier.
    pub request_id: u64,
    /// Echoed message identifier from the DeliveryStatus.
    pub message_id: u32,
}

/// Gzip-compress the supplied bytes into a single I2NP
/// `DatabaseStore` `RouterInfoCompressed` payload. The helper is
/// `pub(crate)` so production callers can verify the publication
/// payload independently decompresses to the local RouterInfo
/// snapshot.
pub(crate) fn gzip_encode(input: &[u8]) -> Result<Vec<u8>, std::io::Error> {
    use std::io::Write as _;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(input)?;
    encoder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decompress_router_info;
    use crate::router_info::{ValidationContext, router_hash};
    use i2pr_crypto::RouterIdentityBundle;
    use i2pr_proto::{Date, Mapping};
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    fn bundle(seed: u64) -> RouterIdentityBundle {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        RouterIdentityBundle::generate(&mut rng).expect("deterministic test identity")
    }

    fn local_router_info(signer: &RouterIdentityBundle) -> LocalRouterInfo {
        crate::local::LocalRouterInfoBuilder::new(signer)
            .build_default(Date::from_millis(1))
            .expect("build local")
    }

    fn validate(signer: &RouterIdentityBundle) -> crate::router_info::ValidatedRouterInfo {
        let info = signer
            .sign_router_info(
                Date::from_millis(1),
                Vec::new(),
                Vec::new(),
                Mapping::empty(),
            )
            .expect("sign");
        crate::router_info::ValidatedRouterInfo::from_router_info(
            info,
            None,
            ValidationContext::new(Date::from_millis(1)),
        )
        .expect("validate")
    }

    #[test]
    fn publication_counters_wrap_to_one() {
        let signer = bundle(0x710);
        let floodfill = bundle(0x711);
        let mut store = RouterInfoStore::default();
        store.insert(validate(&floodfill));
        let peer = router_hash(floodfill.identity()).unwrap();
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local_router_info(&signer));
        coordinator.next_request_id = u64::MAX;
        coordinator.next_reply_token = u32::MAX;
        let record = coordinator.begin_attempt(peer, &store).expect("attempt");
        assert_eq!(record.attempt.request_id(), u64::MAX);
        assert_eq!(record.attempt.reply_token(), u32::MAX);
        assert_eq!(coordinator.next_request_id, 1);
        assert_eq!(coordinator.next_reply_token, 1);
        let wrapped = coordinator
            .begin_attempt(peer, &store)
            .expect("wrapped attempt");
        assert_eq!(wrapped.attempt.request_id(), 1);
        assert_eq!(wrapped.attempt.reply_token(), 1);
    }

    #[test]
    fn publication_refuses_a_live_reply_token_and_request_id() {
        let signer = bundle(0x712);
        let floodfill = bundle(0x713);
        let mut store = RouterInfoStore::default();
        store.insert(validate(&floodfill));
        let peer = router_hash(floodfill.identity()).unwrap();
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local_router_info(&signer));
        let first = coordinator.begin_attempt(peer, &store).expect("attempt");
        assert_eq!(first.attempt.request_id(), 1);
        assert_eq!(first.attempt.reply_token(), 1);
        coordinator.next_request_id = 2;
        coordinator.next_reply_token = 1;
        let token_error = coordinator.begin_attempt(peer, &store).unwrap_err();
        assert_eq!(token_error, PublicationError::ReplyTokenReuse { token: 1 });
        assert_eq!(coordinator.next_reply_token, 1);
        assert_eq!(coordinator.next_request_id, 2);
        coordinator.next_request_id = 1;
        coordinator.next_reply_token = 2;
        let id_error = coordinator.begin_attempt(peer, &store).unwrap_err();
        assert_eq!(id_error, PublicationError::RequestIdReuse { request_id: 1 });
        assert_eq!(coordinator.next_request_id, 1);
        assert_eq!(coordinator.next_reply_token, 2);
    }

    #[test]
    fn missing_local_snapshot_rejects_attempt() {
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        let store = RouterInfoStore::default();
        let peer = RouterHash::from_bytes([0x55u8; 32]);
        let error = coordinator.begin_attempt(peer, &store).unwrap_err();
        assert_eq!(error, PublicationError::NoLocalSnapshot);
    }

    #[test]
    fn attempt_record_carries_snapshot_encoded_bytes() {
        let signer = bundle(0x700);
        let floodfill = bundle(0x701);
        let mut store = RouterInfoStore::default();
        let floodfill_validated = validate(&floodfill);
        let floodfill_key = floodfill_validated.key();
        store.insert(floodfill_validated);
        let local = local_router_info(&signer);
        let local_hash = router_hash(signer.identity()).unwrap();
        let peer_hash = router_hash(floodfill.identity()).unwrap();
        assert_eq!(peer_hash, floodfill_key);
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local.clone());
        let record = coordinator
            .begin_attempt(peer_hash, &store)
            .expect("attempt");
        assert_eq!(record.attempt.peer, peer_hash);
        assert!(record.attempt.reply_token > 0);
        let _ = local_hash;
        assert!(!record.encoded.is_empty());
    }

    #[test]
    fn publication_attempt_carries_typed_database_store_body() {
        let signer = bundle(0x702);
        let floodfill = bundle(0x703);
        let mut store = RouterInfoStore::default();
        store.insert(validate(&floodfill));
        let peer = router_hash(floodfill.identity()).unwrap();
        let local = local_router_info(&signer);
        let local_hash = local.router_hash();
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local);
        let record = coordinator.begin_attempt(peer, &store).expect("attempt");
        let body = record.store_message;
        assert_eq!(
            body.key,
            i2pr_proto::Hash::from_bytes(*local_hash.as_bytes())
        );
        match body.data {
            DatabaseStoreData::RouterInfoCompressed(payload) => {
                let decompressed = decompress_router_info(payload.as_bytes()).expect("decompress");
                assert_eq!(decompressed, record.encoded);
            }
            other => panic!("expected RouterInfoCompressed, got {other:?}"),
        }
    }

    #[test]
    fn delivery_status_correlation_returns_request() {
        let signer = bundle(0x710);
        let floodfill = bundle(0x711);
        let mut store = RouterInfoStore::default();
        store.insert(validate(&floodfill));
        let peer = router_hash(floodfill.identity()).unwrap();
        let local = local_router_info(&signer);
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local);
        let record = coordinator.begin_attempt(peer, &store).expect("attempt");
        let token = record.attempt.reply_token;
        let correlation = coordinator
            .correlate_delivery_status(token)
            .expect("correlate");
        assert_eq!(correlation.message_id, token);
        assert_eq!(correlation.request_id, record.attempt.request_id);
    }

    #[test]
    fn unknown_token_returns_unknown_request() {
        let signer = bundle(0x720);
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local_router_info(&signer));
        let error = coordinator
            .correlate_delivery_status(0xdead_beef)
            .unwrap_err();
        assert_eq!(error, PublicationError::UnknownRequest { request_id: 0 });
    }

    #[test]
    fn retry_attempt_resets_queued_state() {
        let signer = bundle(0x730);
        let floodfill = bundle(0x731);
        let mut store = RouterInfoStore::default();
        store.insert(validate(&floodfill));
        let peer = router_hash(floodfill.identity()).unwrap();
        let local = local_router_info(&signer);
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local);
        let record = coordinator.begin_attempt(peer, &store).expect("attempt");
        let request_id = record.attempt.request_id;
        coordinator
            .mark_delivery_failed(request_id)
            .expect("mark delivery failed");
        coordinator.retry_attempt(request_id).expect("retry");
        let snapshot = coordinator.snapshot();
        assert_eq!(snapshot.active, 1);
        assert_eq!(snapshot.failed, 0);
    }

    #[test]
    fn acknowledge_blocks_retry_attempt() {
        let signer = bundle(0x740);
        let floodfill = bundle(0x741);
        let mut store = RouterInfoStore::default();
        store.insert(validate(&floodfill));
        let peer = router_hash(floodfill.identity()).unwrap();
        let local = local_router_info(&signer);
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local);
        let record = coordinator.begin_attempt(peer, &store).expect("attempt");
        let token = record.attempt.reply_token;
        let request_id = record.attempt.request_id;
        coordinator.correlate_delivery_status(token).expect("ack");
        let error = coordinator.retry_attempt(request_id).unwrap_err();
        assert_eq!(error, PublicationError::AlreadyTerminal { request_id });
    }

    #[test]
    fn cancel_is_idempotent() {
        let signer = bundle(0x750);
        let floodfill = bundle(0x751);
        let mut store = RouterInfoStore::default();
        store.insert(validate(&floodfill));
        let peer = router_hash(floodfill.identity()).unwrap();
        let local = local_router_info(&signer);
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local);
        let record = coordinator.begin_attempt(peer, &store).expect("attempt");
        let request_id = record.attempt.request_id;
        coordinator.cancel(request_id).expect("cancel");
        coordinator.cancel(request_id).expect("cancel idempotent");
        assert_eq!(
            coordinator.attempt(request_id).map(|a| a.state),
            Some(PublicationAttemptState::Cancelled)
        );
    }

    #[test]
    fn nearest_floodfills_returns_only_advertisers() {
        let signer = bundle(0x760);
        let floodfill_a = bundle(0x761);
        let floodfill_b = bundle(0x762);
        let plain = bundle(0x763);
        let mut store = RouterInfoStore::default();
        let floodfill_a_validated = floodfill_helper(&floodfill_a);
        let floodfill_b_validated = floodfill_helper(&floodfill_b);
        let plain_validated = validate(&plain);
        store.insert(floodfill_a_validated);
        store.insert(floodfill_b_validated);
        store.insert(plain_validated);
        let local = local_router_info(&signer);
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local);
        let hashes = coordinator.nearest_floodfills(&store);
        assert_eq!(hashes.len(), 2);
        assert!(hashes.contains(&router_hash(floodfill_a.identity()).unwrap()));
        assert!(hashes.contains(&router_hash(floodfill_b.identity()).unwrap()));
        assert!(!hashes.contains(&router_hash(plain.identity()).unwrap()));
    }

    /// A floodfill below the DSM floor, or one that publishes no
    /// comparable version, is never a publication target — and every refusal
    /// is counted by reason.
    #[test]
    fn a_floodfill_below_the_dsm_floor_is_refused_and_counted() {
        let signer = bundle(0x780);
        let eligible = bundle(0x781);
        let below_floor = bundle(0x782);
        let unknown_version = bundle(0x783);
        let uncomparable = bundle(0x784);
        let mut store = RouterInfoStore::default();
        store.insert(floodfill_helper(&eligible));
        store.insert(floodfill_helper_with_version(&below_floor, "0.9.61"));
        store.insert(floodfill_helper_without_version(&unknown_version));
        store.insert(floodfill_helper_with_version(&uncomparable, "0.9.62."));
        let local = local_router_info(&signer);
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local);
        let selection = coordinator.nearest_eligible_floodfills(&store);
        assert_eq!(
            selection.targets(),
            &[router_hash(eligible.identity()).unwrap()]
        );
        assert_eq!(selection.refusals().below_floor, 1);
        assert_eq!(selection.refusals().unknown_version, 1);
        assert_eq!(selection.refusals().uncomparable_version, 1);
        assert_eq!(selection.refusals().total(), 3);
    }

    /// The coordinator's publication selection and the shared
    /// version-gated selection are one implementation, so they produce the
    /// same targets and the same counted refusals.
    #[test]
    fn the_refactored_publication_selection_matches_the_shared_selection() {
        let signer = bundle(0x790);
        let eligible = bundle(0x791);
        let below_floor = bundle(0x792);
        let unknown_version = bundle(0x793);
        let uncomparable = bundle(0x794);
        let mut store = RouterInfoStore::default();
        store.insert(floodfill_helper(&eligible));
        store.insert(floodfill_helper_with_version(&below_floor, "0.9.61"));
        store.insert(floodfill_helper_without_version(&unknown_version));
        store.insert(floodfill_helper_with_version(&uncomparable, "0.9.62."));
        let local = local_router_info(&signer);
        let local_key = local.router_hash();
        let policy = PublicationCoordinator::default_policy();
        let mut coordinator = PublicationCoordinator::new(policy);
        coordinator.register_local(local);
        let selection = coordinator.nearest_eligible_floodfills(&store);
        let shared = crate::lookup_policy::select_version_gated_floodfills(
            &store,
            &local_key,
            &[local_key],
            &policy,
        );
        assert_eq!(selection.targets(), shared.targets());
        assert_eq!(selection.refusals(), shared.refusals());
        // The pre-refactor expectations are unchanged.
        assert_eq!(
            selection.targets(),
            &[router_hash(eligible.identity()).unwrap()]
        );
        assert_eq!(selection.refusals().below_floor, 1);
        assert_eq!(selection.refusals().unknown_version, 1);
        assert_eq!(selection.refusals().uncomparable_version, 1);
        assert_eq!(selection.refusals().total(), 3);
    }

    #[test]
    fn unknown_peer_token_returns_unknown_request() {
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        let error = coordinator.correlate_delivery_status(42).unwrap_err();
        assert_eq!(error, PublicationError::UnknownRequest { request_id: 0 });
    }

    #[test]
    fn retry_does_not_resign_routerinfo() {
        let signer = bundle(0x770);
        let floodfill = bundle(0x771);
        let mut store = RouterInfoStore::default();
        store.insert(validate(&floodfill));
        let peer = router_hash(floodfill.identity()).unwrap();
        let local = local_router_info(&signer);
        let mut coordinator = PublicationCoordinator::new(PublicationCoordinator::default_policy());
        coordinator.register_local(local);
        let record = coordinator.begin_attempt(peer, &store).expect("attempt");
        let original_bytes = record.encoded.clone();
        let request_id = record.attempt.request_id;
        coordinator
            .mark_delivery_failed(request_id)
            .expect("mark failed");
        coordinator.retry_attempt(request_id).expect("retry");
        // After retry, the previously built record's bytes should
        // still match the local RouterInfo snapshot — no
        // re-signing took place.
        let second_record = coordinator
            .begin_attempt(peer, &store)
            .expect("second attempt");
        assert_eq!(second_record.encoded, original_bytes);
    }

    fn floodfill_helper(b: &RouterIdentityBundle) -> crate::router_info::ValidatedRouterInfo {
        floodfill_helper_with_optional_version(b, Some(crate::local::CONTROLLED_ROUTER_VERSION))
    }

    /// A floodfill record that publishes an explicit API version.
    ///
    /// A publication target must publish a comparable API version
    /// at or above the DSM floor, so the fixture states one explicitly.
    fn floodfill_helper_with_version(
        b: &RouterIdentityBundle,
        version: &str,
    ) -> crate::router_info::ValidatedRouterInfo {
        floodfill_helper_with_optional_version(b, Some(version))
    }

    /// A floodfill record that publishes no API version at all.
    ///
    /// The `router.version` option is absent rather than empty: the signed
    /// RouterInfo validation rejects an empty value, so "no version" and
    /// "malformed version" are the only two non-comparable cases.
    fn floodfill_helper_without_version(
        b: &RouterIdentityBundle,
    ) -> crate::router_info::ValidatedRouterInfo {
        floodfill_helper_with_optional_version(b, None)
    }

    fn floodfill_helper_with_optional_version(
        b: &RouterIdentityBundle,
        version: Option<&str>,
    ) -> crate::router_info::ValidatedRouterInfo {
        let mut options = i2pr_proto::Mapping::builder();
        options.insert("caps".to_owned(), "f".to_owned()).unwrap();
        if let Some(version) = version {
            options
                .insert("router.version".to_owned(), version.to_owned())
                .unwrap();
        }
        let info = b
            .sign_router_info(
                Date::from_millis(1),
                Vec::new(),
                Vec::new(),
                options.build().unwrap(),
            )
            .expect("sign");
        crate::router_info::ValidatedRouterInfo::from_router_info(
            info,
            None,
            ValidationContext::new(Date::from_millis(1)),
        )
        .expect("validate")
    }
}
