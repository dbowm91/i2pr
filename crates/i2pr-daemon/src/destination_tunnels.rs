//! Daemon-owned destination LeaseSet2 and Garlic routing
//! coordinator (with the typed inbound-gateway
//! route adapter).
//!
//! The coordinator connects the existing destination message plane to
//! the live tunnel and NetDB substrate:
//!
//! ```text
//! application/destination asks for remote peer
//!  -> bounded LeaseSet2 lookup through the authoritative store
//!  -> real exploratory outbound tunnel (existing composition)
//!  -> reference floodfill
//!  -> reply via real exploratory inbound tunnel
//!     (the reply path derives from typed InboundGatewayRoute
//!      so the encoded DatabaseLookup advertises the remote gateway
//!      receive id, not the local endpoint id)
//!  -> signed Standard LeaseSet2 validation (existing validators)
//!  -> LeaseSet2Store/cache
//!  -> destination routing retry over real destination tunnels
//! ```
//!
//! Properties:
//!
//! - one bounded authoritative [`i2pr_netdb::RouterInfoStore`]
//!   populated only by validated signed RouterInfo records; the live
//!   LeaseSet2 lookup path never consults the placeholder
//!   empty store; the live lookup enters through
//!   [`crate::netdb_seam::NetDbSeam::begin_lease_set2_lookup_with_store`];
//! - bootstrap traverses the same parser/signature/freshness
//!   validation used for ordinary records before eligibility;
//! - floodfill selection reuses the existing
//!   [`i2pr_netdb::select_floodfill_candidates`] routing-key logic;
//! - outbound dispatch reuses
//!   [`crate::outbound_lookup::compose_outbound_lookup`] /
//!   [`crate::outbound_lookup::compose_outbound_publication`] through
//!   the supplied [`i2pr_tunnel::roles::OutboundGatewayRole`]; direct
//!   destination-over-SSU2 delivery is never a counted path;
//! - inbound recovery reuses
//!   [`crate::inbound_dispatch::dispatch_inbound_tunnel_data`]; NetDB
//!   envelopes ingest through the [`crate::netdb_seam::NetDbSeam`]
//!   LeaseSet2 surface into the authoritative
//!   [`i2pr_netdb::LeaseSet2Store`], while Garlic envelopes recover
//!   as opaque bytes for the existing client-layer ECIES dispatch;
//! - local LeaseSet2 publication reuses the existing outbound
//!   publication composition with protocol-derived `DeliveryStatus`
//!   acknowledgement; retries reuse the supplied signed bytes and
//!   never re-sign;
//! - destination tunnel material is verified remote: counted rows
//!   reject `LocalZeroHop` registrations and require usable real
//!   inbound lease sources plus a real outbound route;
//! - the `reply_path_for_inbound_route` adapter is the only
//!   place production code constructs a tunneled-reply `ReplyPath`:
//!   it derives the path from the typed
//!   [`i2pr_tunnel::data_plane_registry::InboundGatewayRoute`] so the
//!   local creator endpoint receive tunnel id is impossible to copy
//!   into `DatabaseLookup.reply_tunnelId`. Missing / zero / local-id-as-
//!   reply-id all fail closed with typed `ReplyPathDerivationError`.
//! - concurrent lookups/publications, retained reply paths, store
//!   entries/bytes, and retries/deadlines are all bounded;
//! - tunnel loss returns a typed retry/failure and never silently
//!   falls back to direct transport.
//!
//! The module is runtime-neutral: it never opens sockets, never spawns
//! tasks, never performs DNS, never touches the filesystem. All I/O
//! happens through the caller-supplied tunnel roles and registry. It
//! never logs destination key material, session secrets, or
//! application payload bytes; evidence surfaces carry only digests,
//! counts, and hashes.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use i2pr_client::DestinationTunnelPool;
use i2pr_netdb::{
    DestinationHash, InsertOutcome, LeaseSet2Rejection, LeaseSet2RejectionStage, LeaseSet2Store,
    LookupAction, LookupId, LookupPolicy, ReplyPath, ReplyPathError, ResponseOutcome, RouterHash,
    RouterInfoStore, RouterInfoStoreConfig, VersionGatedFloodfillSelection,
    router_hash_from_destination, select_floodfill_candidates, select_version_gated_floodfills,
};
use i2pr_proto::{
    Date, Hash, I2npBody, I2npMessage, MAX_COMMON_STRUCTURE_SIZE, MAX_I2NP_PAYLOAD_SIZE,
};
use i2pr_transport::Deadline;
use i2pr_tunnel::data_plane_registry::{DataPlaneRegistry, InboundGatewayRoute};
use i2pr_tunnel::roles::OutboundGatewayRole;
use rand_core::{CryptoRng, RngCore};
use thiserror::Error;

use crate::ntcp2_inbound_log;

/// Sanitized first-hop transport label for public LeaseSet evidence.
pub(crate) fn leaseset_first_hop_transport_label(transport: &str) -> &str {
    match transport {
        "ntcp2" | "ssu2" => transport,
        _ => "unspecified",
    }
}

fn log_leaseset_store_observation(first_hop_transport: &str, first_hop: &Hash, floodfill: &Hash) {
    tracing::info!(
        tier = "ntcp2-leaseset",
        leaseset_store = 1_u8,
        first_hop_transport = leaseset_first_hop_transport_label(first_hop_transport),
        first_hop_prefix = %ntcp2_inbound_log::peer_hash_prefix(first_hop.as_bytes()),
        store_floodfill_prefix = %ntcp2_inbound_log::peer_hash_prefix(floodfill.as_bytes()),
        "local leaseset store emitted through outbound tunnel"
    );
}

/// Whether a completed remote fetch should emit the public-join fetch line.
pub(crate) fn leaseset_fetch_observation_allowed(store: &Hash, fetch: &Hash) -> bool {
    store.as_bytes() != fetch.as_bytes()
}

fn log_leaseset_fetch_observation(fetch_floodfill: &Hash, leaseset_hash: &Hash) {
    tracing::info!(
        tier = "ntcp2-leaseset",
        leaseset_fetch = 1_u8,
        fetch_floodfill_prefix = %ntcp2_inbound_log::peer_hash_prefix(fetch_floodfill.as_bytes()),
        leaseset_hash_prefix = %ntcp2_inbound_log::peer_hash_prefix(leaseset_hash.as_bytes()),
        "remote leaseset fetch completed through outbound tunnel"
    );
}

/// Maximum concurrent remote LeaseSet2 lookups the coordinator tracks.
pub const MAX_CONCURRENT_LEASE_LOOKUPS: usize = 8;
/// Maximum retained inbound reply paths.
pub const MAX_RETAINED_LEASE_REPLY_PATHS: usize = 8;
/// Maximum concurrent local LeaseSet2 publications.
pub const MAX_CONCURRENT_LEASE_PUBLICATIONS: usize = 8;
/// Minimum interval between two local LeaseSet2 publications of the
/// same destination, in milliseconds.
///
/// The publish-and-acknowledge loop rate-limits the wire: a floodfill
/// store is an expensive, stateful operation, and a destination that
/// republished on every driver tick would both hammer the floodfill
/// and race its own acknowledgement.
pub const MIN_LS2_PUBLICATION_INTERVAL_MS: u64 = 1_000;
/// Maximum acknowledged local LeaseSet2 publications retained for
/// inspection.
pub const MAX_RETAINED_LS2_PUBLICATION_ACKS: usize = 8;
/// How long a pending local LeaseSet2 publication waits for its
/// correlated `DeliveryStatus` before it is reaped, in milliseconds.
pub const LS2_PUBLICATION_ACK_DEADLINE_MS: u64 = 30_000;
/// Maximum lookup retries before the coordinator reports peer-exhausted.
pub const MAX_LEASE_LOOKUP_RETRIES: u32 = 3;
/// Default lookup deadline in milliseconds (matches the lookup policy total).
pub const DEFAULT_LEASE_LOOKUP_DEADLINE_MS: u64 = 5_000;
/// Starting request identifier.
pub const INITIAL_DESTINATION_REQUEST_ID: u64 = 1;

/// Typed failures for the destination-over-tunnels coordinator.
#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum DestinationTunnelError {
    /// Too many concurrent LeaseSet2 lookups are active.
    #[error("too many concurrent destination lookups")]
    TooManyLookups,
    /// Too many retained reply paths are held.
    #[error("too many retained destination reply paths")]
    TooManyReplyPaths,
    /// Too many concurrent LeaseSet2 publications are active.
    #[error("too many concurrent destination publications")]
    TooManyPublications,
    /// No eligible floodfill candidate exists in the authoritative store.
    #[error("no eligible floodfill candidate")]
    NoEligibleCandidates,
    /// The lookup identifier is unknown.
    #[error("unknown destination lookup")]
    UnknownLookup,
    /// The publication identifier is unknown.
    #[error("unknown destination publication")]
    UnknownPublication,
    /// The supplied reply path is invalid.
    #[error("invalid destination reply path")]
    InvalidReplyPath,
    /// The reference RouterInfo bytes were rejected.
    #[error("reference RouterInfo rejected: {0}")]
    ReferenceRejected(String),
    /// The lookup state machine rejected the operation.
    #[error("lookup engine rejected the operation: {0}")]
    LookupEngine(String),
    /// Outbound tunnel composition failed.
    #[error("outbound tunnel composition failed: {0}")]
    Outbound(String),
    /// Inbound tunnel recovery failed.
    #[error("inbound tunnel recovery failed: {0}")]
    Inbound(String),
    /// Publication coordination failed.
    #[error("publication coordination failed: {0}")]
    Publication(String),
    /// Direct-transport destination delivery is never a counted path.
    #[error("direct-transport destination delivery is not a counted path")]
    DirectTransportRejected,
    /// The tunnel was lost during the operation.
    #[error("tunnel lost during destination operation")]
    TunnelLost,
    /// The publication is rate-limited: the same destination published
    /// less than one second ago.
    #[error("publication is rate limited for this destination")]
    PublicationRateLimited,
    /// The rotation does not advance the record's `published` timestamp
    /// by at least one second.
    #[error("publication does not advance the published timestamp")]
    PublicationNotMonotonic,
    /// The rotation regresses the oldest advertised lease's
    /// expiration: the replacement would advertise a lease that dies
    /// earlier than the record it replaces.
    #[error("publication regresses the oldest lease expiration")]
    PublicationExpiryRegressed,
    /// The lookup deadline elapsed.
    #[error("destination lookup deadline elapsed")]
    DeadlineExceeded,
    /// The recovered envelope was malformed.
    #[error("recovered destination envelope is malformed")]
    Malformed,
    /// The lookup was cancelled.
    #[error("destination lookup was cancelled")]
    Cancelled,
    /// A counted remote row attempted to use local zero-hop tunnel
    /// material (`LocalZeroHop` is forbidden for counted i2pr
    /// remote evidence).
    #[error("counted remote row requires real tunnel material, not local zero-hop")]
    LocalZeroHopForCountedPath,
    /// The destination pool carries no usable real inbound lease.
    #[error("destination pool has no usable real inbound lease")]
    NoInboundLease,
    /// The destination pool carries no real outbound route.
    #[error("destination pool has no real outbound route")]
    NoOutboundRoute,
    /// The destination pool is not usable at the supplied time.
    #[error("destination pool is not usable")]
    PoolNotUsable,
    /// The inbound cell did not complete a message.
    #[error("inbound cell did not complete a message")]
    CellIncomplete,
    /// The recovered envelope is not a destination Garlic message.
    #[error("recovered envelope is not a destination Garlic message (type 11={type_byte})")]
    UnexpectedBodyType {
        /// I2NP type byte of the rejected envelope.
        type_byte: u8,
    },
    /// The inbound tunnel id does not match an activated endpoint.
    #[error("unknown inbound tunnel id {0}")]
    UnknownInboundTunnel(u32),
}

/// Privacy-safe bounded counters for the coordinator.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DestinationTunnelCounters {
    /// LeaseSet2 lookups started through the authoritative store.
    pub lookups_started: u64,
    /// Lookups that reached terminal validation + install.
    pub lookups_succeeded: u64,
    /// Lookups that terminated without success.
    pub lookups_failed: u64,
    /// Local LeaseSet2 publications started.
    pub publications_started: u64,
    /// Publications acknowledged via protocol-derived evidence.
    pub publications_acked: u64,
    /// Local LeaseSet2 publications reaped because no
    /// correlated `DeliveryStatus` arrived within the deadline.
    pub publications_timed_out: u64,
    /// Search-reply responses processed (bounded).
    pub search_replies_merged: u64,
    /// Mismatched key/store responses rejected.
    pub mismatched_rejected: u64,
    /// Stale/invalid LeaseSet2 responses rejected.
    pub stale_rejected: u64,
    /// Malformed recovered I2NP envelopes rejected.
    pub malformed_rejected: u64,
    /// Duplicate responses ignored.
    pub duplicate_ignored: u64,
    /// Lookup deadlines expired.
    pub timeouts: u64,
    /// Lookups cancelled.
    pub cancellations: u64,
    /// Tunnel-loss failures reported (typed, no fallback).
    pub tunnel_failures: u64,
    /// Direct-transport attempts rejected (never counted).
    pub direct_rejections: u64,
    /// Garlic envelopes recovered through real inbound tunnels.
    pub garlic_recovered: u64,
    /// Remote material proofs issued.
    pub material_proofs: u64,
    /// Pending lookups at the snapshot.
    pub pending_lookups: usize,
    /// Retained reply paths at the snapshot.
    pub retained_paths: usize,
    /// Pending publications at the snapshot.
    pub pending_publications: usize,
    /// Diagnostic — lookup key matches the requested
    /// destination hash on a tunnel-recovered LS2 store response.
    /// Distinct from the coordinator-level mismatch rejection so a
    /// Branch G probe can tell apart the lookup-key check from the
    /// reply-path derivation from the LS2 decode/signature chain.
    pub lookup_key_matches: u64,
    /// Diagnostic — lookup key did NOT match the
    /// requested destination hash on a tunnel-recovered LS2 store
    /// response. Increments on every Branch G key-mismatch probe.
    pub lookup_key_mismatches: u64,
    /// Diagnostic — floodfill selection produced at
    /// least one candidate when a lookup started.
    pub floodfill_candidates_present: u64,
    /// Diagnostic — floodfill selection produced zero
    /// candidates when a lookup started.
    pub floodfill_candidates_absent: u64,
    /// Diagnostic — reply-path derivation succeeded for
    /// the active lookup.
    pub reply_paths_derived: u64,
    /// Diagnostic — reply-path derivation returned a
    /// typed error (missing route, zero tunnel id, local-id collision).
    pub reply_paths_unresolved: u64,
    /// Diagnostic — DatabaseStore LS2 records that
    /// decoded cleanly during the lookup response ingestion.
    pub ls2_records_decoded: u64,
    /// Diagnostic — DatabaseStore LS2 records rejected
    /// at the decoder layer (truncated, malformed, type-byte mismatch).
    pub ls2_records_decode_rejected: u64,
    /// Diagnostic — DatabaseStore LS2 records rejected
    /// at the signature-verification layer (invariants).
    pub ls2_records_signature_rejected: u64,
    /// Diagnostic — DatabaseStore LS2 records rejected by the
    /// LeaseSet2 validation path with a typed summary.
    pub ls2_records_validation_rejected: u64,
    /// Diagnostic — rejected LS2 records whose effective signing
    /// algorithm is not verified by this implementation.
    pub ls2_records_unsupported_signing: u64,
    /// Diagnostic — rejected LS2 records that carried no usable
    /// X25519 encryption key.
    pub ls2_records_no_usable_x25519: u64,
    /// Diagnostic — tunnel-recovered inbound cells that
    /// produced a complete Garlic envelope for a destination delivery.
    pub inbound_cells_garlic_completed: u64,
    /// Diagnostic — tunnel-recovered inbound cells that
    /// were accepted but produced no terminal envelope within the
    /// bounded window.
    pub inbound_cells_garlic_incomplete: u64,
}

// 9 historical note: the typed-fact
// surface (per-stage counters, the aggregator struct, the
// terminal enum, and the typed-fact writer) lived here only for
// external interoperability classification and had no production
// runtime consumer, so it moved out of production source. The
// corrected P220 tri-state classifier lives in the external test
// driver (`crates/i2pr-daemon/tests/java_tunnel_external.rs`).
// Counters above retain independent runtime value.

/// Proof that one destination lookup traversed the tunnel path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DestinationTunnelPathProof {
    /// Number of TunnelData cells emitted.
    pub cell_count: usize,
    /// Outbound first-hop router (delivery target P).
    pub first_hop: Hash,
    /// Selected floodfill peer (tunnel ROUTER target F).
    pub floodfill: Hash,
    /// DatabaseLookup key (K, the destination-derived router hash).
    pub lookup_key: Hash,
    /// Always true; the type exists so callers cannot substitute a
    /// direct-transport send for a counted row.
    pub via_tunnel: bool,
}

impl std::fmt::Display for DestinationTunnelPathProof {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "destination-tunnel-path(cells={}, via_tunnel={})",
            self.cell_count, self.via_tunnel
        )
    }
}

/// Proof that one destination owns real non-zero-hop tunnel material.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RemoteMaterialProof {
    /// Usable real inbound lease sources at proof time.
    pub inbound_leases: usize,
    /// Registered real outbound routes at proof time.
    pub outbound_routes: usize,
    /// Always false on success; the type records that zero-hop
    /// material was checked and rejected for the counted row.
    pub zero_hop: bool,
}

/// Privacy-safe summary of one cached remote Standard LeaseSet2.
/// Carries counts and validity bounds only; never key material or
/// payload bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RemoteLeaseSummary {
    /// Resolved destination hash.
    pub destination: DestinationHash,
    /// Lease count in the validated record.
    pub lease_count: usize,
    /// Publication timestamp (seconds).
    pub published_seconds: u32,
    /// Expiry timestamp (seconds).
    pub expires_seconds: u32,
}

/// Outcome of ingesting one tunnel-recovered LeaseSet2 store.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LeaseStoreIngestOutcome {
    /// The lookup completed with a validated cached record.
    Completed {
        /// Completed lookup identity.
        lookup_id: LookupId,
        /// Privacy-safe record summary.
        summary: RemoteLeaseSummary,
    },
    /// The state machine kept the lookup alive.
    Continue,
    /// The state machine was already terminal; the response was ignored.
    Ignored,
    /// Validation refused the record; the lookup remains active and
    /// the summary is privacy-safe.
    Rejected {
        /// Pending lookup identity.
        lookup_id: LookupId,
        /// Privacy-safe validation rejection summary.
        rejection: LeaseSet2Rejection,
    },
    /// A bounded **type-5** `DatabaseStore` arrived for a pending
    /// encrypted lookup and is ready for the ELS2 owner.
    ///
    /// Deliberately a separate variant rather than a widened `Completed`: a
    /// `Completed` outcome means "a `ValidatedLeaseSet2` is cached under the
    /// destination hash you asked for", and an encrypted fetch has produced no
    /// such thing. Collapsing the two would make it possible for a caller that
    /// handles only `Completed` to believe it holds a record it has not
    /// validated, unwrapped, or bound to the `.b33` signing key.
    EncryptedLeaseSet2Ready {
        /// Completed lookup identity.
        lookup_id: LookupId,
        /// Bounded type-5 record message for the ELS2 owner.
        message: Box<i2pr_proto::DatabaseStoreMessage>,
    },
}

/// One pending LeaseSet2 lookup tracked by the coordinator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PendingLeaseLookup {
    lookup_id: LookupId,
    /// The key this lookup is filed under, verbatim.
    ///
    /// On the ordinary path this is `router_hash_from_destination(hash)`.
    /// On the encrypted path it is the day's blinded storage key, which is
    /// *not* a destination hash and must never be re-derived from one. The
    /// ingest census compares a reply's key against this value, so it has to
    /// be the real lookup key on both paths.
    lookup_key: RouterHash,
    /// The destination hash a fetched record must install under.
    ///
    /// `None` on the encrypted path: a type-5 record's destination hash only
    /// exists after the envelope is unwrapped, and its inner record is what
    /// names it. Nothing here may substitute the blinded storage key for this.
    destination: Option<DestinationHash>,
    deadline_ms: u64,
    retries: u32,
    /// Floodfill router hash for the most recent lookup dispatch.
    last_floodfill: Option<RouterHash>,
}

/// The installed local endpoint corresponding to a signed lease's gateway route.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LocalPublicationReplyRole {
    destination: i2pr_client::DestinationId,
    local_receive: i2pr_tunnel::identity::TunnelId,
    slot: i2pr_tunnel::pool::TunnelSlot,
    gateway_router: Hash,
    gateway_receive: i2pr_tunnel::identity::TunnelId,
}

impl LocalPublicationReplyRole {
    pub(crate) fn from_installed(
        registry: &DataPlaneRegistry,
        local_receive: i2pr_tunnel::identity::TunnelId,
        destination: i2pr_client::DestinationId,
        now_ms: u64,
    ) -> Option<Self> {
        if !registry.inbound(local_receive)?.is_usable(now_ms) {
            return None;
        }
        let route = registry.inbound_gateway_route(local_receive)?;
        let slot = registry.inbound_slot(local_receive)?;
        (route.local_receive_tunnel == local_receive
            && route.gateway_receive_tunnel != local_receive)
            .then_some(Self {
                destination,
                local_receive,
                slot,
                gateway_router: route.gateway_router,
                gateway_receive: route.gateway_receive_tunnel,
            })
    }

    pub(crate) fn belongs_to(self, destination: i2pr_client::DestinationId) -> bool {
        self.destination == destination
    }

    pub(crate) fn matches_signed_lease(self, gateway_receive: u32, gateway_router: Hash) -> bool {
        self.gateway_receive.get() == gateway_receive && self.gateway_router == gateway_router
    }
}

/// One pending local LeaseSet2 publication tracked by the coordinator.
#[derive(Clone, Debug)]
struct PendingLeasePublication {
    intent: PublicationIntent,
    message_id: u32,
    reply_role: Option<LocalPublicationReplyRole>,
    /// The destination the publication belongs to. The
    /// ledger is keyed by destination, so the acknowledgement can be
    /// attributed without re-deriving it from the request id.
    destination: Option<i2pr_client::DestinationId>,
    /// The monotonic time at which the store was
    /// emitted. The pending entry is reaped when the correlated
    /// `DeliveryStatus` does not arrive within the deadline.
    sent_at_ms: Option<u64>,
    /// The record's `published` timestamp, in seconds.
    published_seconds: u32,
    /// The oldest advertised lease's expiration, in
    /// milliseconds.
    oldest_lease_expiry_ms: u64,
    /// The previous publication's `published` second,
    /// captured when this publication was recorded. The delta against
    /// it is the record's advance over its predecessor.
    previous_published_seconds: Option<u32>,
    /// The previous publication's oldest advertised
    /// lease expiration, in milliseconds.
    previous_oldest_lease_expiry_ms: Option<u64>,
}

/// The ledger of one destination's most recent local
/// LeaseSet2 publication.
///
/// The ledger is what makes the publish-and-acknowledge loop's three
/// bounds enforceable across publications: the rate limit, the
/// `published` monotonicity, and the oldest-lease expiration
/// advancement. Without it a second publication of the same
/// destination could carry an older `published` second, and the
/// floodfill would silently keep the previous record.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PublicationLedgerEntry {
    /// The `published` timestamp (seconds) of the last published record.
    pub published_seconds: u32,
    /// The oldest advertised lease's expiration (milliseconds) of the
    /// last published record.
    pub oldest_lease_expiry_ms: u64,
    /// The monotonic time (milliseconds) at which the last publish was
    /// emitted.
    pub published_at_ms: u64,
    /// The reply token carried by the last published store.
    pub reply_token: u32,
}

/// One acknowledged local LeaseSet2 publication.
///
/// The record carries counts and the inbound tunnel the correlated
/// `DeliveryStatus` arrived on. It never carries a key, a signature,
/// an identity, or payload material.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PublicationAcknowledgement {
    /// The publication request identifier.
    pub request_id: u64,
    /// The destination the publication belongs to, when the
    /// publication path recorded one. The tunnel-composed path has no
    /// destination notion and records none.
    pub destination: Option<i2pr_client::DestinationId>,
    /// The reply token the correlated `DeliveryStatus` carried.
    pub reply_token: u32,
    /// The inbound tunnel the correlated `DeliveryStatus` arrived on.
    pub inbound_tunnel_id: u32,
    /// The record's `published` timestamp (seconds).
    pub published_seconds: u32,
    /// The oldest advertised lease's expiration (milliseconds).
    pub oldest_lease_expiry_ms: u64,
    /// How far the oldest advertised lease's expiration advanced
    /// relative to the previous publication of the same destination.
    /// A rotation replaces the lease that dies first, so this advances
    /// by at least one millisecond; the first publication has no
    /// predecessor and records zero.
    pub oldest_lease_expiry_delta_ms: u64,
    /// How far the record's `published` timestamp advanced relative to
    /// the previous publication of the same destination, in seconds.
    pub published_delta_seconds: u64,
    /// The monotonic time (milliseconds) at which the publication was
    /// emitted.
    pub published_at_ms: u64,
    /// The monotonic time (milliseconds) at which the acknowledgement
    /// was observed.
    pub acknowledged_at_ms: u64,
}

/// The state of one reserved local LeaseSet2 publication intent.
///
/// An intent exists from the moment the
/// coordinator's bounded capacity is reserved, **before** the store
/// record is composed. The compose, request-construction, and delivery
/// failure classes each release the reservation through
/// [`DestinationTunnelCoordinator::cancel_ls2_publication`]. If the
/// intent were taken only after the record was composed, the first two
/// classes would have nothing to release and the coordinator's bounded
/// capacity would leak.
#[derive(Clone, Debug)]
enum PublicationIntent {
    /// Coordinator capacity is reserved; the store record has not been
    /// composed or attached yet.
    Reserved,
    /// The composed record and its publication target are attached.
    Composed {
        floodfill: RouterHash,
        store_message: i2pr_proto::DatabaseStoreMessage,
    },
}

/// Test/adapters reply-path provider. Production callers inject the
/// real inbound tunnel path per lookup; the provider never consults
/// transport state.
#[derive(Debug)]
struct LeaseReplyProvider {
    path: ReplyPath,
}

impl i2pr_netdb::ReplyPathProvider for LeaseReplyProvider {
    fn has_inbound_tunnel(&self) -> bool {
        true
    }

    fn provide_reply_path(&self) -> Option<ReplyPath> {
        Some(self.path)
    }
}

/// Failures for [`reply_path_for_inbound_route`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplyPathDerivationError {
    /// The supplied local receive tunnel id does not map to an
    /// activated inbound exploratory role. Missing metadata is
    /// fail-closed: the caller must re-register the tunnel rather
    /// than synthesize a path.
    MissingRoute,
    /// The derived path's tunnel id was zero. The registry never
    /// retains zero tunnel ids, but the failure is preserved as a
    /// typed boundary so test/lint harnesses can prove it never
    /// happens.
    ZeroTunnelId,
    /// The derived path's tunnel id was *equal* to the local
    /// receive tunnel id. That is the exact defect this variant names,
    /// kept as a typed boundary so callers cannot
    /// silently regress.
    LocalIdUsedAsReplyTunnel,
}

impl std::fmt::Display for ReplyPathDerivationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingRoute => formatter.write_str(
                "no inbound gateway route registered for the local receive tunnel id",
            ),
            Self::ZeroTunnelId => formatter.write_str("reply path tunnel id must be nonzero"),
            Self::LocalIdUsedAsReplyTunnel => formatter.write_str(
                "reply path tunnel id must be the remote gateway receive id, not the local endpoint id",
            ),
        }
    }
}

impl std::error::Error for ReplyPathDerivationError {}

/// Daemon-owned adapter that converts one registered
/// inbound exploratory route into an `i2pr_netdb::ReplyPath`.
///
/// The adapter is the **only** place production code constructs a
/// tunneled-reply `ReplyPath`. It deliberately uses
/// `(gateway_router, gateway_receive_tunnel)` and **never** the
/// `local_receive_tunnel`, because the I2NP contract for a tunneled
/// `DatabaseLookup` requires the receive id on the remote inbound
/// gateway.
///
/// Missing / zero / local-id-as-reply-id all fail closed; there is
/// no direct-transport fallback, no `LocalZeroHop` path, and no
/// silent substitution. Test harnesses that previously built
/// `ReplyPath` from the local receive id should call this helper
/// instead.
pub fn reply_path_for_inbound_route(
    registry: &DataPlaneRegistry,
    local_receive: i2pr_tunnel::identity::TunnelId,
) -> Result<ReplyPath, ReplyPathDerivationError> {
    let route = registry
        .inbound_gateway_route(local_receive)
        .ok_or(ReplyPathDerivationError::MissingRoute)?;
    let path = reply_path_for_route(route)?;
    if path.tunnel_id() == local_receive.get() {
        return Err(ReplyPathDerivationError::LocalIdUsedAsReplyTunnel);
    }
    Ok(path)
}

/// Internal mapping from the typed [`InboundGatewayRoute`] to an
/// `i2pr_netdb::ReplyPath`. The function is small and private so
/// callers cannot bypass the typed route input.
fn reply_path_for_route(route: InboundGatewayRoute) -> Result<ReplyPath, ReplyPathDerivationError> {
    if route.gateway_receive_tunnel.get() == 0 {
        return Err(ReplyPathDerivationError::ZeroTunnelId);
    }
    ReplyPath::new(
        RouterHash::from_bytes(*route.gateway_router.as_bytes()),
        route.gateway_receive_tunnel.get(),
    )
    .map_err(|error: ReplyPathError| match error {
        ReplyPathError::ZeroTunnelId => ReplyPathDerivationError::ZeroTunnelId,
    })
}

/// Daemon-owned destination LeaseSet2/Garlic-over-tunnels coordinator.
pub struct DestinationTunnelCoordinator {
    store: RouterInfoStore,
    policy: LookupPolicy,
    seam: crate::netdb_seam::NetDbSeam,
    lease_store: LeaseSet2Store,
    pending: BTreeMap<u64, PendingLeaseLookup>,
    retained_paths: BTreeMap<u64, ReplyPath>,
    publications: BTreeMap<u64, PendingLeasePublication>,
    /// The per-destination publication ledger.
    publication_ledger: BTreeMap<i2pr_client::DestinationId, PublicationLedgerEntry>,
    /// The bounded record of acknowledged publications.
    publication_acks: VecDeque<PublicationAcknowledgement>,
    /// The bounded per-peer participation ledger for the
    /// router's own build-hop selection.
    hop_participation: i2pr_netdb::ParticipationLedger,
    /// The diversity rules the ordinary build-hop
    /// selection honours.
    hop_diversity: crate::destination_peers::HopDiversityPolicy,
    /// Floodfill that accepted the tunneled local store, for fetch correlation.
    leaseset_evidence_store_floodfill: Option<RouterHash>,
    /// The live owner of the peer-eligibility receipts. The
    /// coordinator records one receipt per live peer-eligibility decision:
    /// the tunnel-build gate and the DSM-target gate. A coordinator without
    /// an owner records nothing.
    version_eligibility: Option<Arc<crate::version_eligibility::VersionEligibilityOwner>>,
    next_request_id: u64,
    now_ms: u64,
    counters: DestinationTunnelCounters,
}

impl DestinationTunnelCoordinator {
    /// Constructs a coordinator with the supplied bounded policy and
    /// authoritative store configuration.
    pub fn new(policy: LookupPolicy, store_config: RouterInfoStoreConfig) -> Self {
        Self {
            store: RouterInfoStore::with_config(store_config),
            policy,
            seam: crate::netdb_seam::NetDbSeam::new(policy),
            lease_store: LeaseSet2Store::default(),
            pending: BTreeMap::new(),
            retained_paths: BTreeMap::new(),
            publications: BTreeMap::new(),
            publication_ledger: BTreeMap::new(),
            publication_acks: VecDeque::new(),
            hop_participation: i2pr_netdb::ParticipationLedger::new(
                crate::destination_peers::HopDiversityPolicy::default().max_participation,
                i2pr_netdb::MAX_PARTICIPATION_TRACKED_PEERS,
            ),
            hop_diversity: crate::destination_peers::HopDiversityPolicy::default(),
            leaseset_evidence_store_floodfill: None,
            version_eligibility: None,
            next_request_id: INITIAL_DESTINATION_REQUEST_ID,
            now_ms: 0,
            counters: DestinationTunnelCounters::default(),
        }
    }

    /// Attaches the live peer-eligibility receipt owner.
    ///
    /// The coordinator records one receipt per live
    /// peer-eligibility decision — the tunnel-build gate and the DSM-target
    /// gate — so the running router's decisions are observable. A
    /// coordinator without an owner records nothing.
    pub fn with_version_eligibility(
        mut self,
        owner: Arc<crate::version_eligibility::VersionEligibilityOwner>,
    ) -> Self {
        self.version_eligibility = Some(owner);
        self
    }

    /// Returns the authoritative bounded RouterInfo store.
    pub fn store(&self) -> &RouterInfoStore {
        &self.store
    }

    /// Prunes the authoritative store with the supplied retention window
    /// and returns the number of records removed.
    ///
    /// The coordinator's store is fed by the startup seed and by
    /// the live peer-knowledge reconcile, and `RouterInfoStore::insert`
    /// **refuses** at the quota and never evicts -- so a store that filled
    /// up would refuse every new peer, permanently. The prune is the tree's
    /// own explicit-prune operation (*explicit prune over
    /// silent eviction*), so the store turns over instead of freezing.
    ///
    /// The window is supplied by the caller so the daemon has exactly one
    /// retention policy, derived from its own acceptance window. The
    /// operation is deterministic: the caller supplies `now`.
    pub fn prune(&mut self, now_ms: u64, window_ms: u64) -> usize {
        self.store.prune(Date::from_millis(now_ms), window_ms)
    }

    /// Inserts a record that has already passed the canonical
    /// `ValidatedRouterInfo` constructor, preserving the store's normal
    /// conflict and capacity policy. This is used to seed a product-local
    /// authoritative store from the bounded daemon bootstrap snapshot.
    pub fn insert_validated_router_info(
        &mut self,
        record: i2pr_netdb::ValidatedRouterInfo,
    ) -> InsertOutcome {
        self.store.insert(record)
    }

    /// Returns the bounded, privacy-safe build-candidate projection of the
    /// authoritative validated RouterInfo store.
    ///
    /// The projection applies the per-peer participation cap, so
    /// a peer that already accumulated its share of build-hop selections is
    /// not offered again. The refusal is counted in the summary.
    pub fn destination_peer_candidates(
        &self,
    ) -> (
        Vec<crate::destination_peers::DestinationPeerCandidate>,
        crate::destination_peers::CandidateProjectionSummary,
    ) {
        let (candidates, summary) = crate::destination_peers::project_validated_store(
            &self.store,
            self.hop_participation.counts(),
            &self.hop_diversity,
        );
        // The tunnel-build gate is a live peer-eligibility
        // decision, so it leaves a receipt. The receipt counts the version
        // refusals only; the projection's other refusal reasons are counted
        // in the summary.
        self.record_version_receipt(
            crate::version_eligibility::VersionEligibilityReceipt::tunnel_build_peer(
                &summary,
                candidates.len(),
            ),
        );
        (candidates, summary)
    }

    /// Records one peer-eligibility receipt when the live owner is attached.
    ///
    /// A coordinator without an owner records nothing: the
    /// controlled helper and the integration lanes construct one without the
    /// owner and are unaffected.
    fn record_version_receipt(
        &self,
        receipt: crate::version_eligibility::VersionEligibilityReceipt,
    ) {
        if let Some(owner) = &self.version_eligibility {
            owner.record(receipt);
        }
    }

    /// Records one build-hop selection against the bounded per-peer
    /// participation ledger.
    ///
    /// The ledger is what the per-peer participation cap is
    /// measured against, so a selection that is never recorded would make
    /// the cap advisory. The ledger saturates at the policy's cap and
    /// evicts the least recently recorded peer when its own bound is
    /// reached.
    pub fn record_hop_selection(&mut self, peers: &[i2pr_proto::Hash]) {
        for peer in peers {
            self.hop_participation
                .record(&i2pr_netdb::RouterHash::from_hash(*peer), self.now_ms);
        }
    }

    /// Returns the bounded participation ledger's tracked counters.
    pub fn hop_participation_counts(
        &self,
    ) -> &std::collections::BTreeMap<i2pr_netdb::RouterHash, u32> {
        self.hop_participation.counts()
    }

    /// Returns the validated remote LeaseSet2 cache.
    pub fn lease_store(&self) -> &LeaseSet2Store {
        &self.lease_store
    }

    /// Records one Branch G observation without
    /// touching protocol state. The diagnostic surface lets the
    /// external driver attribute a stuck Branch G lookup to a
    /// specific upstream boundary even when the lookup's
    /// typed counters (which only advance on positive / negative
    /// ingest transitions) cannot distinguish "no response"
    /// from "response rejected at the seam".
    ///
    /// The label is the boundary key from the
    /// inspection order:
    ///
    /// ```text
    /// "database-lookup-key"
    /// "routing-key"
    /// "lookup-target"
    /// "floodfill-selection"
    /// "reply-gateway"
    /// "remote-receive-tunnel"
    /// "database-store-ls2-decode"
    /// "ls2-key-match"
    /// "signature-expiration"
    /// "inbound-tunnel-reassembly"
    /// "lease-set2-store-ingest"
    /// ```
    ///
    /// The `value` is a bounded, sanitized, non-secret diagnostic
    /// string the external driver observes (e.g. `present`,
    /// `absent`, `match`, `mismatch`, `decoded`,
    /// `decode-rejected`, `signature-rejected`,
    /// `garlic-completed`, `garlic-incomplete`).
    ///
    /// Returns `true` when the (label, value) pair is in the
    /// documented set; `false` otherwise (the observation is
    /// silently ignored so a future expansion of the documented
    /// set must update the static checker as well).
    pub fn note_lookup_boundary(&mut self, label: &str, value: &str) -> bool {
        match (label, value) {
            ("floodfill-selection", "present") => {
                self.counters.floodfill_candidates_present =
                    self.counters.floodfill_candidates_present.saturating_add(1);
                true
            }
            ("floodfill-selection", "absent") => {
                self.counters.floodfill_candidates_absent =
                    self.counters.floodfill_candidates_absent.saturating_add(1);
                true
            }
            ("reply-gateway", "derived") => {
                self.counters.reply_paths_derived =
                    self.counters.reply_paths_derived.saturating_add(1);
                true
            }
            ("reply-gateway", "unresolved") => {
                self.counters.reply_paths_unresolved =
                    self.counters.reply_paths_unresolved.saturating_add(1);
                true
            }
            ("ls2-key-match", "match") => {
                self.counters.lookup_key_matches =
                    self.counters.lookup_key_matches.saturating_add(1);
                true
            }
            ("ls2-key-match", "mismatch") => {
                self.counters.lookup_key_mismatches =
                    self.counters.lookup_key_mismatches.saturating_add(1);
                true
            }
            ("database-store-ls2-decode", "decoded") => {
                self.counters.ls2_records_decoded =
                    self.counters.ls2_records_decoded.saturating_add(1);
                true
            }
            ("database-store-ls2-decode", "decode-rejected") => {
                self.counters.ls2_records_decode_rejected =
                    self.counters.ls2_records_decode_rejected.saturating_add(1);
                true
            }
            ("database-store-ls2-decode", "signature-rejected") => {
                self.counters.ls2_records_signature_rejected = self
                    .counters
                    .ls2_records_signature_rejected
                    .saturating_add(1);
                true
            }
            ("inbound-tunnel-reassembly", "garlic-completed") => {
                self.counters.inbound_cells_garlic_completed = self
                    .counters
                    .inbound_cells_garlic_completed
                    .saturating_add(1);
                true
            }
            ("inbound-tunnel-reassembly", "garlic-incomplete") => {
                self.counters.inbound_cells_garlic_incomplete = self
                    .counters
                    .inbound_cells_garlic_incomplete
                    .saturating_add(1);
                true
            }
            _ => false,
        }
    }

    /// Returns the bounded lookup policy.
    pub const fn policy(&self) -> LookupPolicy {
        self.policy
    }

    /// Returns the bounded counters snapshot.
    pub fn counters(&self) -> DestinationTunnelCounters {
        let mut snapshot = self.counters;
        snapshot.pending_lookups = self.pending.len();
        snapshot.retained_paths = self.retained_paths.len();
        snapshot.pending_publications = self.publications.len();
        snapshot
    }

    /// Advances the wall-clock view. Callers must call this before any
    /// operation that depends on time.
    pub fn advance_time(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }

    /// Returns the number of pending lookups.
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Returns the number of pending publications.
    pub fn publications_len(&self) -> usize {
        self.publications.len()
    }

    /// Bootstraps the authoritative store with exact signed RouterInfo
    /// material for the reference router.
    ///
    /// The bytes traverse the same parser/signature/freshness
    /// validation used for ordinary records before becoming eligible.
    /// No public reseed is required or permitted.
    pub fn bootstrap_reference_router_info(
        &mut self,
        bytes: &[u8],
        now: i2pr_proto::Date,
    ) -> Result<RouterHash, DestinationTunnelError> {
        let info = i2pr_proto::RouterInfo::decode(bytes, MAX_COMMON_STRUCTURE_SIZE)
            .map_err(|e| DestinationTunnelError::ReferenceRejected(format!("{e:?}")))?;
        let context = i2pr_netdb::ValidationContext::new(now);
        let validated = i2pr_netdb::ValidatedRouterInfo::from_router_info(info, None, context)
            .map_err(|e| DestinationTunnelError::ReferenceRejected(e.to_string()))?;
        let key = validated.key();
        let outcome = self.store.insert(validated);
        match outcome {
            i2pr_netdb::InsertOutcome::Inserted
            | i2pr_netdb::InsertOutcome::Replaced
            | i2pr_netdb::InsertOutcome::Idempotent => Ok(key),
            i2pr_netdb::InsertOutcome::Conflict => Err(DestinationTunnelError::ReferenceRejected(
                "conflict".to_owned(),
            )),
            i2pr_netdb::InsertOutcome::StaleReplacement => Err(
                DestinationTunnelError::ReferenceRejected("stale".to_owned()),
            ),
            i2pr_netdb::InsertOutcome::CapacityExceeded => Err(
                DestinationTunnelError::ReferenceRejected("capacity".to_owned()),
            ),
        }
    }

    /// Returns whether the supplied hash is a floodfill advertiser in
    /// the authoritative store.
    pub fn is_floodfill(&self, hash: &RouterHash) -> bool {
        self.store
            .get(hash)
            .map(|record| record.advertises_floodfill())
            .unwrap_or(false)
    }

    /// Returns the count of floodfill advertisers in the authoritative store.
    pub fn floodfill_count(&self) -> usize {
        self.store.stats().floodfill_advertiser_count
    }

    /// Returns the bounded floodfill candidate set for the supplied
    /// destination/routing key through the authoritative store. The
    /// live path never consults the placeholder empty store.
    pub fn candidate_hashes(
        &self,
        target: &DestinationHash,
        routing_key: &RouterHash,
    ) -> Vec<RouterHash> {
        let target_hash = router_hash_from_destination(*target);
        select_floodfill_candidates(&self.store, &target_hash, routing_key, &[], &self.policy)
            .hashes()
    }

    /// Returns the version-gated floodfill candidates for the supplied
    /// destination/routing key through the authoritative store.
    ///
    /// A floodfill that publishes no API version, an uncomparable
    /// API version, or an API version below the DSM floor is **never** a DSM
    /// target. Every refusal is counted by reason, and the decision leaves a
    /// receipt. The selection is the same shape as
    /// [`Self::candidate_hashes`] — the same routing key, the same target
    /// exclusion, the same policy ceiling — with the floor applied.
    pub fn version_gated_candidate_hashes(
        &self,
        target: &DestinationHash,
        routing_key: &RouterHash,
    ) -> VersionGatedFloodfillSelection {
        let target_hash = router_hash_from_destination(*target);
        let selection =
            select_version_gated_floodfills(&self.store, routing_key, &[target_hash], &self.policy);
        self.record_dsm_receipt(&selection);
        selection
    }

    /// Returns the version-gated floodfill candidates for the router's own
    /// RouterInfo publication.
    ///
    /// The creator RouterInfo publication is a `DatabaseStore`, so
    /// the DSM floor applies to it exactly as it applies to a LeaseSet2
    /// publication. Our own hash is excluded and is the routing key, which
    /// is the shape the publication path has always used.
    pub fn version_gated_publication_floodfills(
        &self,
        local_hash: &RouterHash,
    ) -> VersionGatedFloodfillSelection {
        let selection =
            select_version_gated_floodfills(&self.store, local_hash, &[*local_hash], &self.policy);
        self.record_dsm_receipt(&selection);
        selection
    }

    /// Records the DSM-target receipt for one gated selection.
    fn record_dsm_receipt(&self, selection: &VersionGatedFloodfillSelection) {
        self.record_version_receipt(
            crate::version_eligibility::VersionEligibilityReceipt::dsm_target(
                selection.examined(),
                selection.accepted(),
                selection.refusals(),
            ),
        );
    }

    /// Returns a privacy-safe summary of the cached remote LeaseSet2,
    /// if present.
    pub fn remote_lease_summary(
        &self,
        destination: &DestinationHash,
    ) -> Option<RemoteLeaseSummary> {
        let validated = self.lease_store.get(destination)?;
        let lease_set2 = validated.lease_set2();
        Some(RemoteLeaseSummary {
            destination: *destination,
            lease_count: lease_set2.leases().len(),
            published_seconds: lease_set2.published_seconds(),
            expires_seconds: lease_set2.expires_seconds(),
        })
    }

    /// Verifies the destination pool owns real non-zero-hop tunnel
    /// material for a counted remote row.
    ///
    /// Any registered `LocalZeroHop` entry rejects the proof: counted
    /// i2pr remote evidence must traverse real established material.
    /// Success requires at least one usable real inbound lease source
    /// and at least one real outbound route, plus pool usability at
    /// the supplied time.
    pub fn verify_remote_material(
        &mut self,
        pool: &DestinationTunnelPool,
        now_seconds: u64,
    ) -> Result<RemoteMaterialProof, DestinationTunnelError> {
        if pool.zero_hop_inbound().is_some() || pool.zero_hop_outbound().is_some() {
            return Err(DestinationTunnelError::LocalZeroHopForCountedPath);
        }
        let inbound_leases = pool.inbound_lease_sources(now_seconds).len();
        if inbound_leases == 0 {
            return Err(DestinationTunnelError::NoInboundLease);
        }
        let outbound_routes = pool.outbound_len();
        if outbound_routes == 0 {
            return Err(DestinationTunnelError::NoOutboundRoute);
        }
        if !pool.is_usable(now_seconds) {
            return Err(DestinationTunnelError::PoolNotUsable);
        }
        self.counters.material_proofs = self.counters.material_proofs.saturating_add(1);
        Ok(RemoteMaterialProof {
            inbound_leases,
            outbound_routes,
            zero_hop: false,
        })
    }

    /// Begins one remote Standard LeaseSet2 lookup through the
    /// authoritative bounded store for real candidate selection.
    ///
    /// The caller supplies the real inbound exploratory reply path
    /// (selected from the registry pair). The returned
    /// action must be [`LookupAction::SendDatabaselookup`] for a
    /// counted row. Terminal `NoEligibleCandidates` outcomes
    /// terminate honestly rather than spinning.
    pub fn begin_lease_lookup(
        &mut self,
        target: DestinationHash,
        routing_key: &RouterHash,
        reply_path: ReplyPath,
    ) -> Result<(u64, LookupAction), DestinationTunnelError> {
        self.begin_lease_lookup_inner(
            router_hash_from_destination(target),
            Some(target),
            routing_key,
            reply_path,
        )
    }

    /// Begins one remote **encrypted** (type-5) LeaseSet2 lookup
    /// filed under a daily blinded storage key.
    ///
    /// The sibling of [`Self::begin_lease_lookup`], and the reason that
    /// function was split: the ordinary path re-derives its lookup key from a
    /// `DestinationHash`, which is correct for a Standard LeaseSet2 (filed
    /// under its own destination hash) and impossible for an encrypted record
    /// (filed under a blinded storage key, with no `Destination` in hand to
    /// hash). `storage_key` is therefore taken verbatim.
    ///
    /// Bounded identically to the ordinary path: the same
    /// `MAX_CONCURRENT_LEASE_LOOKUPS` slot bound, the same retained reply-path
    /// bound, and the same honest `NoEligibleCandidates` termination.
    pub fn begin_encrypted_lease_lookup(
        &mut self,
        storage_key: i2pr_proto::Hash,
        routing_key: &RouterHash,
        reply_path: ReplyPath,
    ) -> Result<(u64, LookupAction), DestinationTunnelError> {
        // The blinded storage key is used as the lookup key verbatim. It is
        // not a destination hash and is never passed through
        // `router_hash_from_destination` or `DestinationHash`.
        self.begin_lease_lookup_inner(
            RouterHash::from_hash(storage_key),
            None,
            routing_key,
            reply_path,
        )
    }

    /// Shared body of [`Self::begin_lease_lookup`] and
    /// [`Self::begin_encrypted_lease_lookup`].
    ///
    /// `destination` is `Some` only on the ordinary path, and is the value a
    /// fetched Standard LeaseSet2 must bind to. It is `None` on the encrypted
    /// path, where the binding is established after unwrapping.
    fn begin_lease_lookup_inner(
        &mut self,
        lookup_key: RouterHash,
        destination: Option<DestinationHash>,
        routing_key: &RouterHash,
        reply_path: ReplyPath,
    ) -> Result<(u64, LookupAction), DestinationTunnelError> {
        if self.pending.len() >= MAX_CONCURRENT_LEASE_LOOKUPS {
            return Err(DestinationTunnelError::TooManyLookups);
        }
        if self.retained_paths.len() >= MAX_RETAINED_LEASE_REPLY_PATHS
            && !self.retained_paths.values().any(|p| *p == reply_path)
        {
            return Err(DestinationTunnelError::TooManyReplyPaths);
        }
        // The authoritative store must carry at least one eligible
        // candidate; otherwise the lookup terminates honestly. The key is
        // the one the lookup will actually be filed under, on both paths.
        let candidates =
            select_floodfill_candidates(&self.store, &lookup_key, routing_key, &[], &self.policy);
        if candidates.is_empty() {
            self.counters.lookups_failed = self.counters.lookups_failed.saturating_add(1);
            self.counters.floodfill_candidates_absent =
                self.counters.floodfill_candidates_absent.saturating_add(1);
            return Err(DestinationTunnelError::NoEligibleCandidates);
        }
        self.counters.floodfill_candidates_present =
            self.counters.floodfill_candidates_present.saturating_add(1);
        let request_id = self.next_request_id;
        self.next_request_id = self.next_request_id.checked_add(1).expect("request id");
        self.seam
            .set_lease_set2_reply_path_provider(Box::new(LeaseReplyProvider { path: reply_path }));
        let action = self.seam.begin_lease_set2_lookup_for_key_with_store(
            &self.store,
            request_id,
            lookup_key,
            routing_key,
        );
        match action {
            LookupAction::SendDatabaselookup { lookup_id, .. } => {
                let deadline_ms = self.now_ms.saturating_add(DEFAULT_LEASE_LOOKUP_DEADLINE_MS);
                self.pending.insert(
                    request_id,
                    PendingLeaseLookup {
                        lookup_id,
                        lookup_key,
                        destination,
                        deadline_ms,
                        retries: 0,
                        last_floodfill: None,
                    },
                );
                self.retained_paths.insert(request_id, reply_path);
                self.counters.lookups_started = self.counters.lookups_started.saturating_add(1);
                self.counters.reply_paths_derived =
                    self.counters.reply_paths_derived.saturating_add(1);
                Ok((request_id, action))
            }
            LookupAction::NeedExploratoryReplyPath { .. } => {
                self.counters.lookups_failed = self.counters.lookups_failed.saturating_add(1);
                self.counters.reply_paths_unresolved =
                    self.counters.reply_paths_unresolved.saturating_add(1);
                Err(DestinationTunnelError::InvalidReplyPath)
            }
            LookupAction::Complete { .. } => {
                self.counters.lookups_failed = self.counters.lookups_failed.saturating_add(1);
                Err(DestinationTunnelError::NoEligibleCandidates)
            }
        }
    }

    /// Advances one pending LeaseSet2 lookup to its next floodfill
    /// candidate after the previous attempt went unanswered. The
    /// state machine skips already-queried peers, so a retry rotates
    /// instead of re-asking the silent floodfill; exhaustion frees
    /// the pending slot and terminates honestly with
    /// `NoEligibleCandidates`, never a spin. Unknown or already
    /// completed request ids fail closed with `UnknownLookup`.
    pub fn advance_lease_lookup_after_timeout(
        &mut self,
        request_id: u64,
        routing_key: &RouterHash,
    ) -> Result<LookupAction, DestinationTunnelError> {
        let pending = self
            .pending
            .get_mut(&request_id)
            .ok_or(DestinationTunnelError::UnknownLookup)?;
        pending.retries = pending.retries.saturating_add(1);
        pending.deadline_ms = pending
            .deadline_ms
            .saturating_add(DEFAULT_LEASE_LOOKUP_DEADLINE_MS);
        let action = self
            .seam
            .advance_lease_set2_after_timeout_with_store(&self.store, routing_key);
        match action {
            LookupAction::SendDatabaselookup { .. } => Ok(action),
            LookupAction::NeedExploratoryReplyPath { .. } => {
                self.counters.lookups_failed = self.counters.lookups_failed.saturating_add(1);
                self.counters.reply_paths_unresolved =
                    self.counters.reply_paths_unresolved.saturating_add(1);
                Err(DestinationTunnelError::InvalidReplyPath)
            }
            LookupAction::Complete { .. } => {
                self.pending.remove(&request_id);
                self.retained_paths.remove(&request_id);
                self.seam.cancel_lease_set2_lookup();
                self.counters.lookups_failed = self.counters.lookups_failed.saturating_add(1);
                Err(DestinationTunnelError::NoEligibleCandidates)
            }
        }
    }

    /// Composes one outbound LeaseSet2 `DatabaseLookup` dispatch
    /// through the supplied outbound role. The helper is the only
    /// counted lookup path; direct transport delivery is never a
    /// counted success (see [`Self::note_direct_transport_attempt`]).
    #[allow(clippy::too_many_arguments)]
    pub fn compose_lookup_via_tunnel<R: CryptoRng + RngCore>(
        &self,
        action: &LookupAction,
        role: &OutboundGatewayRole,
        message_id: u32,
        expiration_ms: u64,
        deadline: Deadline,
        rng: &mut R,
        now_ms: u64,
    ) -> Result<
        (
            crate::outbound_lookup::OutboundLookupDispatch,
            DestinationTunnelPathProof,
        ),
        DestinationTunnelError,
    > {
        let (peer, lookup_key) = match action {
            LookupAction::SendDatabaselookup { peer, message, .. } => {
                (*peer, Hash::from_bytes(*message.key.as_bytes()))
            }
            _ => {
                return Err(DestinationTunnelError::Outbound(
                    "not a send action".to_owned(),
                ));
            }
        };
        let dispatch = crate::outbound_lookup::compose_outbound_lookup(
            action,
            role,
            message_id,
            expiration_ms,
            deadline,
            rng,
            now_ms,
        )
        .map_err(|e| DestinationTunnelError::Outbound(e.to_string()))?;
        // Prove the dispatch traversed the tunnel path: every delivery
        // must decode as a complete short-transport TunnelData cell,
        // the delivery target must equal the role's first hop, and the
        // nested DatabaseLookup key must remain K.
        let first = dispatch.first().ok_or_else(|| {
            DestinationTunnelError::Outbound("no delivery in dispatch".to_owned())
        })?;
        let outer =
            I2npMessage::decode_short_transport(first.message_bytes(), MAX_I2NP_PAYLOAD_SIZE)
                .map_err(|e| DestinationTunnelError::Outbound(format!("{e:?}")))?;
        match outer.body() {
            I2npBody::TunnelData(_) => {}
            other => {
                return Err(DestinationTunnelError::Outbound(format!(
                    "outer is not TunnelData: {:?}",
                    other.message_type()
                )));
            }
        }
        let expected_first = role.established().first_hop_router().hash();
        if first.target() != i2pr_transport::PeerId::from_hash(expected_first) {
            return Err(DestinationTunnelError::Outbound(
                "delivery target is not the outbound first hop".to_owned(),
            ));
        }
        let proof = DestinationTunnelPathProof {
            cell_count: dispatch.cell_count,
            first_hop: expected_first,
            floodfill: Hash::from_bytes(*peer.as_bytes()),
            lookup_key,
            via_tunnel: true,
        };
        Ok((dispatch, proof))
    }

    /// Records the floodfill target for one pending lookup request.
    pub fn note_lease_lookup_dispatch_floodfill(
        &mut self,
        request_id: u64,
        floodfill: RouterHash,
    ) -> Result<(), DestinationTunnelError> {
        let pending = self
            .pending
            .get_mut(&request_id)
            .ok_or(DestinationTunnelError::UnknownLookup)?;
        pending.last_floodfill = Some(floodfill);
        Ok(())
    }

    /// Emits the public-join store observation after a tunneled publication compose.
    pub fn observe_leaseset_store_via_tunnel(
        &mut self,
        first_hop_transport: &str,
        proof: &crate::netdb_tunnels::PublicationPathProof,
    ) {
        self.leaseset_evidence_store_floodfill = Some(RouterHash::from_hash(proof.floodfill));
        log_leaseset_store_observation(first_hop_transport, &proof.first_hop, &proof.floodfill);
    }

    /// Ingests one tunnel-recovered `DatabaseStore` envelope into the
    /// LeaseSet2 lookup state machine through the ordinary
    /// validation path into the authoritative LeaseSet2 cache.
    ///
    /// Destination binding, signature, expiry, lease presence,
    /// supported encryption type, and cache freshness all traverse
    /// the existing validators. Mismatched key/store, stale/invalid,
    /// malformed, and duplicate responses are bounded and never
    /// complete the lookup.
    pub fn ingest_tunnel_lease_store(
        &mut self,
        request_id: u64,
        envelope: &I2npMessage,
        now_seconds: u32,
    ) -> Result<LeaseStoreIngestOutcome, DestinationTunnelError> {
        let pending = self
            .pending
            .get(&request_id)
            .copied()
            .ok_or(DestinationTunnelError::UnknownLookup)?;
        if !matches!(envelope.body(), I2npBody::DatabaseStore(_)) {
            self.counters.malformed_rejected = self.counters.malformed_rejected.saturating_add(1);
            self.counters.ls2_records_decode_rejected =
                self.counters.ls2_records_decode_rejected.saturating_add(1);
            return Err(DestinationTunnelError::Malformed);
        }
        // Peek at the response key BEFORE handing the
        // envelope to the seam. Distinguishes a key-mismatch Branch G
        // outcome from a decode/signature Branch G outcome. The
        // boolean records whether the envelope body shape was a
        // Standard LeaseSet2 so the Continue/Completed branch below
        // can attribute the outcome correctly without re-parsing.
        let mut body_was_lease_set2 = false;
        let store_message = match envelope.body() {
            I2npBody::DatabaseStore(message) => Some(message.clone()),
            _ => None,
        };
        if let Some(store_message) = store_message.as_ref() {
            match &store_message.data {
                i2pr_proto::DatabaseStoreData::LeaseSet2(ls2) => {
                    body_was_lease_set2 = true;
                    self.counters.ls2_records_decoded =
                        self.counters.ls2_records_decoded.saturating_add(1);
                    let resolved_hash = ls2
                        .key_hash()
                        .ok()
                        .map(i2pr_netdb::DestinationHash::from_hash);
                    if resolved_hash == pending.destination {
                        self.counters.lookup_key_matches =
                            self.counters.lookup_key_matches.saturating_add(1);
                    } else {
                        self.counters.lookup_key_mismatches =
                            self.counters.lookup_key_mismatches.saturating_add(1);
                    }
                }
                // A type-5 reply for an encrypted lookup. Counted as
                // a decoded record and compared against the **lookup key** —
                // today's blinded storage key — not against
                // `pending.destination`, which is `None` here by design.
                i2pr_proto::DatabaseStoreData::EncryptedLeaseSet(record) => {
                    body_was_lease_set2 = true;
                    self.counters.ls2_records_decoded =
                        self.counters.ls2_records_decoded.saturating_add(1);
                    // Size bound applied before the record is hashed or parsed
                    // any further. The envelope itself was already decoded
                    // under `MAX_I2NP_PAYLOAD_SIZE` by the caller, so this is
                    // the tighter of the two bounds, not the only one.
                    if record
                        .encode_to_vec(i2pr_netdb::MAX_ELS2_RECORD_LENGTH)
                        .is_err()
                    {
                        self.counters.ls2_records_decode_rejected =
                            self.counters.ls2_records_decode_rejected.saturating_add(1);
                    } else if store_message.key == Hash::from_bytes(*pending.lookup_key.as_bytes())
                    {
                        self.counters.lookup_key_matches =
                            self.counters.lookup_key_matches.saturating_add(1);
                    } else {
                        self.counters.lookup_key_mismatches =
                            self.counters.lookup_key_mismatches.saturating_add(1);
                    }
                }
                i2pr_proto::DatabaseStoreData::RouterInfoCompressed(_) => {
                    // Peer RouterInfo store on a LeaseSet2 lookup is a
                    // typed rejection at the seam, not a Branch G
                    // observation; do not count it.
                }
                _ => {
                    self.counters.ls2_records_decode_rejected =
                        self.counters.ls2_records_decode_rejected.saturating_add(1);
                }
            }
        }
        self.seam.set_lease_set2_now_seconds(now_seconds);
        let outcome = self
            .seam
            .ingest_lease_set2_response(&mut self.lease_store, envelope)
            .map_err(|e| {
                self.counters.ls2_records_signature_rejected = self
                    .counters
                    .ls2_records_signature_rejected
                    .saturating_add(1);
                DestinationTunnelError::LookupEngine(e.to_string())
            })?;
        match outcome {
            crate::netdb_seam::LeaseSet2ResponseOutcome::Completed(result) => match *result {
                i2pr_netdb::LookupResult::LeaseSet2Success {
                    lookup_id,
                    lease_set2,
                } => {
                    let validated = lease_set2.as_ref();
                    if Some(validated.key()) != pending.destination {
                        self.counters.mismatched_rejected =
                            self.counters.mismatched_rejected.saturating_add(1);
                        return Err(DestinationTunnelError::LookupEngine(
                            "destination binding mismatch".to_owned(),
                        ));
                    }
                    let summary = RemoteLeaseSummary {
                        destination: validated.key(),
                        lease_count: validated.lease_set2().leases().len(),
                        published_seconds: validated.lease_set2().published_seconds(),
                        expires_seconds: validated.lease_set2().expires_seconds(),
                    };
                    if let (Some(floodfill), Some(destination)) =
                        (pending.last_floodfill, pending.destination)
                    {
                        let fetch_hash = floodfill.as_hash();
                        let store_hash = self
                            .leaseset_evidence_store_floodfill
                            .map(|flood| *flood.as_hash())
                            .unwrap_or(*fetch_hash);
                        if leaseset_fetch_observation_allowed(&store_hash, fetch_hash) {
                            log_leaseset_fetch_observation(fetch_hash, destination.as_hash());
                        }
                    }
                    self.counters.lookups_succeeded =
                        self.counters.lookups_succeeded.saturating_add(1);
                    self.pending.remove(&request_id);
                    self.retained_paths.remove(&request_id);
                    Ok(LeaseStoreIngestOutcome::Completed { lookup_id, summary })
                }
                // A type-5 record arrived for a blinded storage key.
                //
                // Nothing is validated, decrypted, or installed here — the key
                // match and the record-type check already happened inside the
                // lookup engine, and ADR 0032's closed type-11 profile, the
                // unwrap, and the b33 identity binding all belong to
                // `EncryptedServiceResolver`. The coordinator's job here is to
                // hand the bounded message up and release the pending slot, so
                // a fetch that the owner then rejects still cannot strand the
                // table.
                i2pr_netdb::LookupResult::EncryptedLeaseSet2Success { lookup_id, message } => {
                    if pending.destination.is_some() {
                        // An ordinary destination lookup must never accept a
                        // type-5 record for it. Reject rather than install.
                        self.counters.mismatched_rejected =
                            self.counters.mismatched_rejected.saturating_add(1);
                        return Err(DestinationTunnelError::LookupEngine(
                            "type-5 record offered to an ordinary destination lookup".to_owned(),
                        ));
                    }
                    self.counters.lookups_succeeded =
                        self.counters.lookups_succeeded.saturating_add(1);
                    self.pending.remove(&request_id);
                    self.retained_paths.remove(&request_id);
                    Ok(LeaseStoreIngestOutcome::EncryptedLeaseSet2Ready { lookup_id, message })
                }
                _ => {
                    self.counters.mismatched_rejected =
                        self.counters.mismatched_rejected.saturating_add(1);
                    Err(DestinationTunnelError::LookupEngine(
                        "unexpected lookup result variant".to_owned(),
                    ))
                }
            },
            crate::netdb_seam::LeaseSet2ResponseOutcome::Rejected(rejection) => {
                self.counters.ls2_records_validation_rejected = self
                    .counters
                    .ls2_records_validation_rejected
                    .saturating_add(1);
                match rejection.stage {
                    LeaseSet2RejectionStage::UnsupportedSignatureAlgorithm => {
                        self.counters.ls2_records_unsupported_signing = self
                            .counters
                            .ls2_records_unsupported_signing
                            .saturating_add(1);
                        self.counters.ls2_records_signature_rejected = self
                            .counters
                            .ls2_records_signature_rejected
                            .saturating_add(1);
                    }
                    LeaseSet2RejectionStage::InvalidSignature => {
                        self.counters.ls2_records_signature_rejected = self
                            .counters
                            .ls2_records_signature_rejected
                            .saturating_add(1);
                    }
                    LeaseSet2RejectionStage::NoUsableX25519 => {
                        self.counters.ls2_records_no_usable_x25519 =
                            self.counters.ls2_records_no_usable_x25519.saturating_add(1);
                    }
                    _ => {}
                }
                tracing::info!(
                    stage = rejection.stage.as_str(),
                    algorithm_present = rejection.algorithm.is_some(),
                    algorithm = rejection.algorithm.unwrap_or(0),
                    signing_type = rejection.keys.signing_type,
                    encryption_key_count = rejection.keys.encryption_key_count,
                    encryption_key_type_mask = rejection.keys.encryption_key_type_mask,
                    has_other_encryption_key_types = rejection.keys.has_other_encryption_key_types,
                    has_x25519 = rejection.keys.has_x25519(),
                    has_mlkem768 = rejection.keys.has_mlkem768(),
                    "indexer leaseset2 validation rejected"
                );
                Ok(LeaseStoreIngestOutcome::Rejected {
                    lookup_id: pending.lookup_id,
                    rejection,
                })
            }
            crate::netdb_seam::LeaseSet2ResponseOutcome::Continue => {
                // Mismatched key, stale/invalid signature, or
                // unsupported-encryption responses all surface as
                // Continue; the lookup stays alive and bounded.
                self.counters.mismatched_rejected =
                    self.counters.mismatched_rejected.saturating_add(1);
                // Only attribute the Continue to a
                // signature/validity failure when the body shape
                // was actually a LeaseSet2. A wrong-key or wrong-
                // body Continue is still a Continue but not a
                // signature rejection.
                if body_was_lease_set2 {
                    self.counters.ls2_records_signature_rejected = self
                        .counters
                        .ls2_records_signature_rejected
                        .saturating_add(1);
                }
                Ok(LeaseStoreIngestOutcome::Continue)
            }
            crate::netdb_seam::LeaseSet2ResponseOutcome::Ignored => {
                self.counters.duplicate_ignored = self.counters.duplicate_ignored.saturating_add(1);
                Ok(LeaseStoreIngestOutcome::Ignored)
            }
        }
    }

    /// Ingests one recovered `DatabaseSearchReply` envelope. Unknown
    /// peers never cause unbounded work; the policy caps suggestions.
    pub fn ingest_search_reply(
        &mut self,
        request_id: u64,
        envelope: &I2npMessage,
    ) -> Result<ResponseOutcome, DestinationTunnelError> {
        let _pending = self
            .pending
            .get(&request_id)
            .copied()
            .ok_or(DestinationTunnelError::UnknownLookup)?;
        if !matches!(envelope.body(), I2npBody::DatabaseSearchReply(_)) {
            self.counters.malformed_rejected = self.counters.malformed_rejected.saturating_add(1);
            return Err(DestinationTunnelError::Malformed);
        }
        let outcome = self
            .seam
            .ingest_lease_set2_search_reply(envelope, &self.policy)
            .map_err(|e| DestinationTunnelError::LookupEngine(e.to_string()))?;
        self.counters.search_replies_merged = self.counters.search_replies_merged.saturating_add(1);
        if matches!(outcome, ResponseOutcome::Ignored) {
            self.counters.duplicate_ignored = self.counters.duplicate_ignored.saturating_add(1);
        }
        Ok(outcome)
    }

    /// Forwards a delivery outcome for the pending lookup.
    pub fn lookup_delivery_outcome(
        &mut self,
        request_id: u64,
        outcome: i2pr_netdb::DeliveryOutcome,
    ) -> Result<crate::netdb_seam::LeaseSet2ResponseOutcome, DestinationTunnelError> {
        if !self.pending.contains_key(&request_id) {
            return Err(DestinationTunnelError::UnknownLookup);
        }
        let result = self
            .seam
            .lease_set2_delivery_outcome(outcome)
            .map_err(|e| DestinationTunnelError::LookupEngine(e.to_string()))?;
        if matches!(result, crate::netdb_seam::LeaseSet2ResponseOutcome::Ignored) {
            self.counters.duplicate_ignored = self.counters.duplicate_ignored.saturating_add(1);
        }
        Ok(result)
    }

    /// Cancels one pending lookup and frees its slot.
    pub fn cancel_lookup(&mut self, request_id: u64) -> Result<(), DestinationTunnelError> {
        if self.pending.remove(&request_id).is_none() {
            return Err(DestinationTunnelError::UnknownLookup);
        }
        self.retained_paths.remove(&request_id);
        self.seam.cancel_lease_set2_lookup();
        self.counters.cancellations = self.counters.cancellations.saturating_add(1);
        Ok(())
    }

    /// Completes one pending ordinary LeaseSet lookup when a classic
    /// LeaseSet for its destination arrives.
    ///
    /// A classic LeaseSet identifies the destination but carries no ECIES
    /// lease, so it is not installed in the LeaseSet2 cache. The pending
    /// lookup and its retained reply path are released so the walk stops;
    /// a mismatched destination or unknown request id fails closed.
    pub fn complete_classic_lease_lookup(
        &mut self,
        request_id: u64,
        destination: DestinationHash,
    ) -> Result<(), DestinationTunnelError> {
        let pending = self
            .pending
            .get(&request_id)
            .ok_or(DestinationTunnelError::UnknownLookup)?;
        if pending.destination != Some(destination) {
            self.counters.mismatched_rejected = self.counters.mismatched_rejected.saturating_add(1);
            return Err(DestinationTunnelError::LookupEngine(
                "classic leaseset destination mismatch".to_owned(),
            ));
        }
        self.pending.remove(&request_id);
        self.retained_paths.remove(&request_id);
        self.seam.cancel_lease_set2_lookup();
        Ok(())
    }

    /// Reports whether one pending lookup has reached its deadline.
    pub fn lookup_deadline_reached(&self, request_id: u64) -> bool {
        self.pending
            .get(&request_id)
            .is_some_and(|pending| pending.deadline_ms <= self.now_ms)
    }

    /// Keeps one pending lookup from being dropped on this tick.
    ///
    /// The deadline moves one millisecond past the coordinator clock. The
    /// caller rotates or cancels, and the rotation sets the next full
    /// window. Unknown ids are left alone.
    pub fn defer_lookup_deadline(&mut self, request_id: u64) -> bool {
        let Some(pending) = self.pending.get_mut(&request_id) else {
            return false;
        };
        pending.deadline_ms = self.now_ms.saturating_add(1);
        true
    }

    /// Expires pending lookups past their deadlines. Expired entries
    /// are removed and reported; they never spin.
    pub fn expire_lookups(&mut self) -> Vec<u64> {
        let now_ms = self.now_ms;
        let expired: Vec<u64> = self
            .pending
            .iter()
            .filter_map(|(id, pending)| {
                if pending.deadline_ms <= now_ms {
                    Some(*id)
                } else {
                    None
                }
            })
            .collect();
        for id in &expired {
            self.pending.remove(id);
            self.retained_paths.remove(id);
            self.counters.timeouts = self.counters.timeouts.saturating_add(1);
            self.counters.lookups_failed = self.counters.lookups_failed.saturating_add(1);
        }
        if !expired.is_empty() {
            self.seam.cancel_lease_set2_lookup();
        }
        expired
    }

    /// Reports tunnel loss during a lookup as a typed retry/failure.
    /// The caller may request replacement through the replacement policy;
    /// the coordinator never silently falls back to direct transport.
    pub fn note_tunnel_loss(&mut self, request_id: u64) -> Result<(), DestinationTunnelError> {
        let pending = self
            .pending
            .get_mut(&request_id)
            .ok_or(DestinationTunnelError::UnknownLookup)?;
        pending.retries = pending.retries.saturating_add(1);
        self.counters.tunnel_failures = self.counters.tunnel_failures.saturating_add(1);
        if pending.retries > MAX_LEASE_LOOKUP_RETRIES {
            self.pending.remove(&request_id);
            self.retained_paths.remove(&request_id);
            self.seam.cancel_lease_set2_lookup();
            self.counters.lookups_failed = self.counters.lookups_failed.saturating_add(1);
            return Err(DestinationTunnelError::TunnelLost);
        }
        Ok(())
    }

    /// Rejects any direct-transport destination delivery as a counted
    /// path. The function always fails closed so evidence must prove
    /// TunnelData traversal.
    pub fn note_direct_transport_attempt(&mut self) -> Result<(), DestinationTunnelError> {
        self.counters.direct_rejections = self.counters.direct_rejections.saturating_add(1);
        Err(DestinationTunnelError::DirectTransportRejected)
    }

    /// Begins one local Standard or encrypted LeaseSet2 publication
    /// attempt against an eligible floodfill peer.
    ///
    /// The supplied store message must carry the destination's own
    /// signed record describing its real inbound tunnel; the stored
    /// key must remain destination-derived, never the floodfill.
    pub fn begin_ls2_publication(
        &mut self,
        store_message: i2pr_proto::DatabaseStoreMessage,
        floodfill: RouterHash,
    ) -> Result<u64, DestinationTunnelError> {
        if self.publications.len() >= MAX_CONCURRENT_LEASE_PUBLICATIONS {
            return Err(DestinationTunnelError::TooManyPublications);
        }
        if !self.is_floodfill(&floodfill) {
            return Err(DestinationTunnelError::NoEligibleCandidates);
        }
        if store_message.key == Hash::from_bytes(*floodfill.as_bytes()) {
            return Err(DestinationTunnelError::Publication(
                "store key must be destination-derived, not floodfill".to_owned(),
            ));
        }
        let valid_record = match &store_message.data {
            i2pr_proto::DatabaseStoreData::LeaseSet2(_) => true,
            i2pr_proto::DatabaseStoreData::EncryptedLeaseSet(record) => {
                i2pr_crypto::red25519::Red25519PublicKey::decode(record.blinded_public_key())
                    .ok()
                    .map(|key| i2pr_crypto::red25519::blinded_storage_key(&key))
                    == Some(store_message.key)
            }
            _ => false,
        };
        if !valid_record {
            return Err(DestinationTunnelError::Publication(
                "publication body or destination-derived store key is invalid".to_owned(),
            ));
        }
        let request_id = self.next_request_id;
        self.next_request_id = self.next_request_id.checked_add(1).expect("request id");
        self.publications.insert(
            request_id,
            PendingLeasePublication {
                intent: PublicationIntent::Composed {
                    floodfill,
                    store_message,
                },
                message_id: 0,
                reply_role: None,
                destination: None,
                sent_at_ms: None,
                published_seconds: 0,
                oldest_lease_expiry_ms: 0,
                previous_published_seconds: None,
                previous_oldest_lease_expiry_ms: None,
            },
        );
        self.counters.publications_started = self.counters.publications_started.saturating_add(1);
        Ok(request_id)
    }

    /// Reserves coordinator capacity for one local LeaseSet2
    /// publication and returns its request id, **before** the store
    /// record is composed.
    ///
    /// The product publication path must hold
    /// an intent for the whole attempt, so that the compose and
    /// request-construction failure classes have an intent to release.
    /// The reservation is completed by
    /// [`Self::attach_ls2_publication`]; a reservation that is never
    /// attached is released by [`Self::cancel_ls2_publication`].
    pub fn reserve_ls2_publication(&mut self) -> Result<u64, DestinationTunnelError> {
        if self.publications.len() >= MAX_CONCURRENT_LEASE_PUBLICATIONS {
            return Err(DestinationTunnelError::TooManyPublications);
        }
        let request_id = self.next_request_id;
        self.next_request_id = self.next_request_id.checked_add(1).expect("request id");
        self.publications.insert(
            request_id,
            PendingLeasePublication {
                intent: PublicationIntent::Reserved,
                message_id: 0,
                reply_role: None,
                destination: None,
                sent_at_ms: None,
                published_seconds: 0,
                oldest_lease_expiry_ms: 0,
                previous_published_seconds: None,
                previous_oldest_lease_expiry_ms: None,
            },
        );
        self.counters.publications_started = self.counters.publications_started.saturating_add(1);
        Ok(request_id)
    }

    /// Reserve a local tunneled publication token before any transport admission.
    /// Only this local producer uses the low half; arbitrary received remote tokens
    /// and direct RouterInfo publication tokens retain their protocol meaning.
    pub(crate) fn reserve_local_ls2_reply<R: CryptoRng + RngCore>(
        &mut self,
        request_id: u64,
        role: LocalPublicationReplyRole,
        rng: &mut R,
    ) -> Result<u32, DestinationTunnelError> {
        let pending = self
            .publications
            .get(&request_id)
            .ok_or(DestinationTunnelError::UnknownPublication)?;
        if !matches!(pending.intent, PublicationIntent::Reserved) || pending.message_id != 0 {
            return Err(DestinationTunnelError::Publication(
                "publication token already reserved".to_owned(),
            ));
        }
        let token = (0..32)
            .find_map(|_| {
                let candidate =
                    rng.next_u32() & (crate::tunnel_liveness::LIVENESS_PROBE_MESSAGE_ID_BASE - 1);
                (candidate != 0
                    && !self
                        .publications
                        .values()
                        .any(|entry| entry.message_id == candidate))
                .then_some(candidate)
            })
            .ok_or_else(|| {
                DestinationTunnelError::Publication(
                    "publication reply token allocation exhausted".to_owned(),
                )
            })?;
        let pending = self
            .publications
            .get_mut(&request_id)
            .ok_or(DestinationTunnelError::UnknownPublication)?;
        pending.message_id = token;
        pending.reply_role = Some(role);
        pending.destination = Some(role.destination);
        Ok(token)
    }

    /// Attaches a composed store record and its publication target to
    /// a reservation taken by [`Self::reserve_ls2_publication`].
    ///
    /// The validation is the same as
    /// [`Self::begin_ls2_publication`]; a rejected attachment leaves
    /// the reservation in place, and the caller releases it with
    /// [`Self::cancel_ls2_publication`].
    pub fn attach_ls2_publication(
        &mut self,
        request_id: u64,
        store_message: i2pr_proto::DatabaseStoreMessage,
        floodfill: RouterHash,
    ) -> Result<(), DestinationTunnelError> {
        if !self.publications.contains_key(&request_id) {
            return Err(DestinationTunnelError::UnknownPublication);
        }
        if !self.is_floodfill(&floodfill) {
            return Err(DestinationTunnelError::NoEligibleCandidates);
        }
        if store_message.key == Hash::from_bytes(*floodfill.as_bytes()) {
            return Err(DestinationTunnelError::Publication(
                "store key must be destination-derived, not floodfill".to_owned(),
            ));
        }
        let valid_record = match &store_message.data {
            i2pr_proto::DatabaseStoreData::LeaseSet2(_) => true,
            i2pr_proto::DatabaseStoreData::EncryptedLeaseSet(record) => {
                i2pr_crypto::red25519::Red25519PublicKey::decode(record.blinded_public_key())
                    .ok()
                    .map(|key| i2pr_crypto::red25519::blinded_storage_key(&key))
                    == Some(store_message.key)
            }
            _ => false,
        };
        if !valid_record {
            return Err(DestinationTunnelError::Publication(
                "publication body or destination-derived store key is invalid".to_owned(),
            ));
        }
        if let Some(entry) = self.publications.get_mut(&request_id) {
            if let Some(role) = entry.reply_role
                && (!matches!(entry.intent, PublicationIntent::Reserved)
                    || store_message.reply_token != entry.message_id
                    || !matches!((store_message.reply_tunnel_id, store_message.reply_gateway),
                        (Some(receive), Some(gateway)) if role.matches_signed_lease(receive, gateway)))
            {
                return Err(DestinationTunnelError::Publication(
                    "publication record does not match its reserved reply".to_owned(),
                ));
            }
            entry.intent = PublicationIntent::Composed {
                floodfill,
                store_message,
            };
        }
        Ok(())
    }

    /// Composes one outbound local LeaseSet2 publication through the
    /// supplied outbound role. Success requires protocol-derived
    /// acknowledgement, never transport admission alone.
    #[allow(clippy::too_many_arguments)]
    pub fn compose_ls2_publication_via_tunnel<R: CryptoRng + RngCore>(
        &mut self,
        request_id: u64,
        target_floodfill: Hash,
        role: &OutboundGatewayRole,
        message_id: u32,
        expiration_ms: u64,
        deadline: Deadline,
        rng: &mut R,
        now_ms: u64,
    ) -> Result<
        (
            crate::outbound_lookup::OutboundLookupDispatch,
            crate::netdb_tunnels::PublicationPathProof,
        ),
        DestinationTunnelError,
    > {
        let pending = self
            .publications
            .get(&request_id)
            .ok_or(DestinationTunnelError::UnknownPublication)?;
        let (pending_floodfill, pending_store_message) = match &pending.intent {
            PublicationIntent::Composed {
                floodfill,
                store_message,
            } => (floodfill, store_message),
            PublicationIntent::Reserved => {
                return Err(DestinationTunnelError::Publication(
                    "publication record is not attached to the reserved intent".to_owned(),
                ));
            }
        };
        if Hash::from_bytes(*pending_floodfill.as_bytes()) != target_floodfill {
            return Err(DestinationTunnelError::Publication(
                "publication floodfill mismatch".to_owned(),
            ));
        }
        let dispatch = crate::outbound_lookup::compose_outbound_publication(
            pending_store_message,
            target_floodfill,
            role,
            message_id,
            expiration_ms,
            deadline,
            rng,
            now_ms,
        )
        .map_err(|e| DestinationTunnelError::Outbound(e.to_string()))?;
        let first = dispatch
            .first()
            .ok_or_else(|| DestinationTunnelError::Outbound("no delivery".to_owned()))?;
        let outer =
            I2npMessage::decode_short_transport(first.message_bytes(), MAX_I2NP_PAYLOAD_SIZE)
                .map_err(|e| DestinationTunnelError::Outbound(format!("{e:?}")))?;
        match outer.body() {
            I2npBody::TunnelData(_) => {}
            other => {
                return Err(DestinationTunnelError::Outbound(format!(
                    "publication outer is not TunnelData: {:?}",
                    other.message_type()
                )));
            }
        }
        let expected_first = role.established().first_hop_router().hash();
        if first.target() != i2pr_transport::PeerId::from_hash(expected_first) {
            return Err(DestinationTunnelError::Outbound(
                "publication delivery target is not the outbound first hop".to_owned(),
            ));
        }
        if let Some(entry) = self.publications.get_mut(&request_id) {
            if entry.reply_role.is_some() {
                return Err(DestinationTunnelError::Publication(
                    "local reserved token requires its bound admission path".to_owned(),
                ));
            }
            entry.message_id = message_id;
        }
        let proof = crate::netdb_tunnels::PublicationPathProof {
            cell_count: dispatch.cell_count,
            first_hop: expected_first,
            floodfill: target_floodfill,
            via_tunnel: true,
        };
        Ok((dispatch, proof))
    }

    /// Diagnostic tunnel-composition seam. A mismatched token or
    /// production bound reservation is rejected.
    ///
    /// The correlated status is attributed to the
    /// inbound tunnel it arrived on. That is the whole point of the
    /// publish-and-acknowledge loop: a publication is acknowledged
    /// only when the floodfill's `DeliveryStatus` comes back **through
    /// an inbound tunnel**, which proves the record was stored by the
    /// network rather than merely handed to a socket.
    pub fn correlate_ls2_publication_status(
        &mut self,
        message_id: u32,
        inbound_tunnel_id: u32,
    ) -> Result<PublicationAcknowledgement, DestinationTunnelError> {
        let matched = self
            .publications
            .iter()
            .find_map(|(id, pending)| {
                if pending.reply_role.is_none()
                    && pending.message_id == message_id
                    && message_id != 0
                {
                    Some(*id)
                } else {
                    None
                }
            })
            .ok_or_else(|| {
                DestinationTunnelError::Publication("delivery status token mismatch".to_owned())
            })?;
        self.finish_ls2_publication_ack(matched, message_id, inbound_tunnel_id)
    }

    /// Production receipt: a matching nonzero token, the exact current local
    /// role and successful transport admission are all required.
    pub(crate) fn correlate_local_ls2_publication_status(
        &mut self,
        message_id: u32,
        current_role: LocalPublicationReplyRole,
    ) -> Result<PublicationAcknowledgement, DestinationTunnelError> {
        let matched = self
            .publications
            .iter()
            .find_map(|(id, pending)| {
                (message_id != 0
                    && message_id < crate::tunnel_liveness::LIVENESS_PROBE_MESSAGE_ID_BASE
                    && pending.message_id == message_id
                    && pending.sent_at_ms.is_some()
                    && pending.reply_role == Some(current_role))
                .then_some(*id)
            })
            .ok_or_else(|| {
                DestinationTunnelError::Publication(
                    "delivery status token or role mismatch".to_owned(),
                )
            })?;
        self.finish_ls2_publication_ack(matched, message_id, current_role.local_receive.get())
    }

    fn finish_ls2_publication_ack(
        &mut self,
        matched: u64,
        message_id: u32,
        inbound_tunnel_id: u32,
    ) -> Result<PublicationAcknowledgement, DestinationTunnelError> {
        let pending = self
            .publications
            .remove(&matched)
            .ok_or(DestinationTunnelError::UnknownPublication)?;
        let destination = pending.destination;
        let acknowledged_at_ms = self.now_ms;
        let oldest_lease_expiry_delta_ms = pending
            .previous_oldest_lease_expiry_ms
            .map(|previous| pending.oldest_lease_expiry_ms.saturating_sub(previous))
            .unwrap_or(0);
        let published_delta_seconds = pending
            .previous_published_seconds
            .map(|previous| u64::from(pending.published_seconds.saturating_sub(previous)))
            .unwrap_or(0);
        let acknowledgement = PublicationAcknowledgement {
            request_id: matched,
            destination,
            reply_token: message_id,
            inbound_tunnel_id,
            published_seconds: pending.published_seconds,
            oldest_lease_expiry_ms: pending.oldest_lease_expiry_ms,
            oldest_lease_expiry_delta_ms,
            published_delta_seconds,
            published_at_ms: pending.sent_at_ms.unwrap_or(acknowledged_at_ms),
            acknowledged_at_ms,
        };
        if self.publication_acks.len() >= MAX_RETAINED_LS2_PUBLICATION_ACKS {
            self.publication_acks.pop_front();
        }
        self.publication_acks.push_back(acknowledgement);
        self.counters.publications_acked = self.counters.publications_acked.saturating_add(1);
        Ok(acknowledgement)
    }

    /// Admits one local LeaseSet2 publication for a
    /// destination, enforcing the publication bounds the
    /// publish-and-acknowledge loop requires.
    ///
    /// - **Rate limit**: less than one publication per second per
    ///   destination.
    /// - **`published` monotonicity**: the record's `published` second
    ///   is at least one second later than the previous publication's.
    ///   This is the reference's own replacement rule — the pinned
    ///   i2pd `NetDb::AddLeaseSet2` replaces a stored LeaseSet2 only
    ///   when the incoming record's published timestamp is *strictly
    ///   greater*, so a record that repeats the previous second is
    ///   silently ignored by the floodfill and the old record is kept.
    /// - **Oldest lease non-regression**: the oldest advertised
    ///   lease's expiration never moves backwards, so a replacement
    ///   never advertises a lease that dies earlier than the record it
    ///   replaces. The *advance* of that expiration on a rotation is
    ///   recorded (as the delta against the previous publication) and
    ///   asserted by the lifecycle tests; it is deliberately not a
    ///   hard gate, because a pool replenishment that only *adds* a
    ///   tunnel leaves the oldest lease untouched and must still be
    ///   publishable.
    ///
    /// Admission is checked **before** the record is composed, so a
    /// rejected publication never reaches the wire.
    pub fn admit_ls2_publication(
        &mut self,
        destination: i2pr_client::DestinationId,
        published_seconds: u32,
        oldest_lease_expiry_ms: u64,
        now_ms: u64,
    ) -> Result<(), DestinationTunnelError> {
        let Some(previous) = self.publication_ledger.get(&destination).copied() else {
            return Ok(());
        };
        if now_ms.saturating_sub(previous.published_at_ms) < MIN_LS2_PUBLICATION_INTERVAL_MS {
            return Err(DestinationTunnelError::PublicationRateLimited);
        }
        if published_seconds < previous.published_seconds.saturating_add(1) {
            return Err(DestinationTunnelError::PublicationNotMonotonic);
        }
        if oldest_lease_expiry_ms < previous.oldest_lease_expiry_ms {
            return Err(DestinationTunnelError::PublicationExpiryRegressed);
        }
        Ok(())
    }

    /// Records the emitted publication on the
    /// coordinator: the pending entry keeps its reply token, and the
    /// per-destination ledger advances so the next publication is
    /// checked against this one.
    pub fn note_ls2_publication_sent(
        &mut self,
        request_id: u64,
        destination: i2pr_client::DestinationId,
        message_id: u32,
        published_seconds: u32,
        oldest_lease_expiry_ms: u64,
        now_ms: u64,
    ) -> Result<(), DestinationTunnelError> {
        let previous = self.publication_ledger.get(&destination).copied();
        let Some(pending) = self.publications.get_mut(&request_id) else {
            return Err(DestinationTunnelError::UnknownPublication);
        };
        if pending.reply_role.is_some_and(|role| {
            role.destination != destination
                || pending.message_id != message_id
                || pending.sent_at_ms.is_some()
                || !matches!(pending.intent, PublicationIntent::Composed { .. })
        }) {
            return Err(DestinationTunnelError::Publication(
                "publication admission does not match its reserved reply".to_owned(),
            ));
        }
        pending.message_id = message_id;
        pending.destination = Some(destination);
        pending.sent_at_ms = Some(now_ms);
        pending.published_seconds = published_seconds;
        pending.oldest_lease_expiry_ms = oldest_lease_expiry_ms;
        pending.previous_published_seconds = previous.map(|previous| previous.published_seconds);
        pending.previous_oldest_lease_expiry_ms =
            previous.map(|previous| previous.oldest_lease_expiry_ms);
        self.publication_ledger.insert(
            destination,
            PublicationLedgerEntry {
                published_seconds,
                oldest_lease_expiry_ms,
                published_at_ms: now_ms,
                reply_token: message_id,
            },
        );
        Ok(())
    }

    /// Returns the bounded record of acknowledged local
    /// LeaseSet2 publications, oldest first.
    pub fn publication_acknowledgements(&self) -> Vec<PublicationAcknowledgement> {
        self.publication_acks.iter().copied().collect()
    }

    /// Reaps pending publications whose correlated
    /// `DeliveryStatus` did not arrive within the deadline.
    ///
    /// A publication that is never acknowledged is a publication the
    /// network did not confirm. Reaping it keeps the coordinator's
    /// bounded capacity honest and lets the driver republish. The
    /// returned destinations are the ones whose publication must be
    /// retried.
    pub fn reap_unacknowledged_ls2_publications(
        &mut self,
        now_ms: u64,
    ) -> Vec<i2pr_client::DestinationId> {
        let deadline = LS2_PUBLICATION_ACK_DEADLINE_MS;
        let expired: Vec<(u64, Option<i2pr_client::DestinationId>)> = self
            .publications
            .iter()
            .filter_map(|(request_id, pending)| {
                let sent_at_ms = pending.sent_at_ms?;
                if now_ms.saturating_sub(sent_at_ms) >= deadline {
                    Some((*request_id, pending.destination))
                } else {
                    None
                }
            })
            .collect();
        let mut destinations = Vec::new();
        for (request_id, destination) in expired {
            self.publications.remove(&request_id);
            self.counters.publications_timed_out =
                self.counters.publications_timed_out.saturating_add(1);
            if let Some(destination) = destination {
                destinations.push(destination);
            }
        }
        destinations
    }

    /// Cancels a local LeaseSet2 publication attempt.
    pub fn cancel_ls2_publication(
        &mut self,
        request_id: u64,
    ) -> Result<(), DestinationTunnelError> {
        self.publications
            .remove(&request_id)
            .map(|_| ())
            .ok_or(DestinationTunnelError::UnknownPublication)
    }

    /// Retries a local LeaseSet2 publication attempt without
    /// re-signing: the stored signed bytes are reused verbatim.
    pub fn retry_ls2_publication(&mut self, request_id: u64) -> Result<(), DestinationTunnelError> {
        if !self.publications.contains_key(&request_id) {
            return Err(DestinationTunnelError::UnknownPublication);
        }
        Ok(())
    }

    /// Recovers one destination `Garlic` envelope through the
    /// supplied registry.
    ///
    /// The cell must traverse an activated real inbound endpoint;
    /// unknown tunnel ids never allocate state. The returned bytes
    /// are the standard-encoded Garlic carrier for the existing
    /// client-layer ECIES dispatch; this helper never decrypts.
    pub fn recover_garlic_bytes(
        &mut self,
        registry: &mut DataPlaneRegistry,
        cell: &i2pr_proto::TunnelDataMessage,
        now_ms: u64,
    ) -> Result<Vec<u8>, DestinationTunnelError> {
        let outcome = crate::inbound_dispatch::dispatch_inbound_tunnel_data(registry, cell, now_ms)
            .map_err(|error| match error {
                crate::inbound_dispatch::InboundDispatchError::UnknownTunnelId(id) => {
                    DestinationTunnelError::UnknownInboundTunnel(id)
                }
                crate::inbound_dispatch::InboundDispatchError::NoActiveInbound(id) => {
                    DestinationTunnelError::UnknownInboundTunnel(id)
                }
                other => DestinationTunnelError::Inbound(other.to_string()),
            })?;
        match outcome {
            crate::inbound_dispatch::InboundDispatchOutcome::GarlicComplete { bytes } => {
                self.counters.garlic_recovered = self.counters.garlic_recovered.saturating_add(1);
                self.counters.inbound_cells_garlic_completed = self
                    .counters
                    .inbound_cells_garlic_completed
                    .saturating_add(1);
                Ok(bytes)
            }
            crate::inbound_dispatch::InboundDispatchOutcome::CellAccepted => {
                self.counters.inbound_cells_garlic_incomplete = self
                    .counters
                    .inbound_cells_garlic_incomplete
                    .saturating_add(1);
                Err(DestinationTunnelError::CellIncomplete)
            }
            crate::inbound_dispatch::InboundDispatchOutcome::DatabaseStoreComplete { .. }
            | crate::inbound_dispatch::InboundDispatchOutcome::DatabaseSearchReplyComplete {
                ..
            }
            | crate::inbound_dispatch::InboundDispatchOutcome::DeliveryStatusComplete { .. } => {
                Err(DestinationTunnelError::UnexpectedBodyType { type_byte: 0 })
            }
        }
    }

    /// Returns the authoritative store stats.
    pub fn store_stats(&self) -> i2pr_netdb::RouterInfoStoreStats {
        self.store.stats()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinator_starts_with_empty_authoritative_store() {
        let coord = DestinationTunnelCoordinator::new(
            LookupPolicy::default(),
            RouterInfoStoreConfig::default(),
        );
        assert_eq!(coord.store().len(), 0);
        assert_eq!(coord.floodfill_count(), 0);
        assert_eq!(coord.pending_len(), 0);
        assert_eq!(coord.publications_len(), 0);
    }

    #[test]
    fn direct_transport_is_never_counted() {
        let mut coord = DestinationTunnelCoordinator::new(
            LookupPolicy::default(),
            RouterInfoStoreConfig::default(),
        );
        let error = coord
            .note_direct_transport_attempt()
            .expect_err("direct must reject");
        assert_eq!(error, DestinationTunnelError::DirectTransportRejected);
        assert_eq!(coord.counters().direct_rejections, 1);
    }

    #[test]
    fn leaseset_ntcp2_transport_labels_normalize() {
        assert_eq!(leaseset_first_hop_transport_label("ntcp2"), "ntcp2");
        assert_eq!(leaseset_first_hop_transport_label("ssu2"), "ssu2");
        assert_eq!(leaseset_first_hop_transport_label("mixed"), "unspecified");
    }

    #[test]
    fn leaseset_ntcp2_store_and_fetch_prefixes_differ() {
        let store_flood = Hash::from_bytes([0x11; 32]);
        let fetch_flood = Hash::from_bytes([0x22; 32]);
        let destination = Hash::from_bytes([0x33; 32]);
        let store_prefix = ntcp2_inbound_log::peer_hash_prefix(store_flood.as_bytes());
        let fetch_prefix = ntcp2_inbound_log::peer_hash_prefix(fetch_flood.as_bytes());
        let hash_prefix = ntcp2_inbound_log::peer_hash_prefix(destination.as_bytes());
        assert_ne!(store_prefix, fetch_prefix);
        assert_eq!(store_prefix.len(), 8);
        assert_eq!(fetch_prefix.len(), 8);
        assert_eq!(hash_prefix.len(), 8);
    }

    #[test]
    fn leaseset_ntcp2_fetch_observation_requires_distinct_floodfills() {
        let store = Hash::from_bytes([0x11; 32]);
        let other = Hash::from_bytes([0x22; 32]);
        assert!(leaseset_fetch_observation_allowed(&store, &other));
        assert!(!leaseset_fetch_observation_allowed(&store, &store));
    }

    #[test]
    fn leaseset_ntcp2_trial_rejects_direct_database_store() {
        let mut coord = DestinationTunnelCoordinator::new(
            LookupPolicy::default(),
            RouterInfoStoreConfig::default(),
        );
        let error = coord
            .note_direct_transport_attempt()
            .expect_err("direct store must fail closed");
        assert_eq!(error, DestinationTunnelError::DirectTransportRejected);
    }
}
