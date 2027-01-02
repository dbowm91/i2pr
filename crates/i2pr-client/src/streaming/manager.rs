//! Streaming connection manager with full wire-level packet processing.
//!
//! The [`StreamingManager`] is per-destination and owns:
//!
//! - the outbound connection table (keyed by `local_send_stream_id`),
//! - the inbound connection table (keyed by `local_receive_stream_id`),
//! - the per-port listener backlog,
//! - a bounded pre-SYN unknown-stream reorder buffer,
//! - the outbound transport request queue the runtime adapter drains.
//!
//! # Wire-level handshake
//!
//! Owns a real SYN / SYN-response lifecycle:
//!
//! ```text
//! originator (A):
//!   A_selects A_receive_id > 0
//!   SYN: sendStreamId = 0, receiveStreamId = A_receive_id
//!   -> waits for authenticated SYN response before becoming Established
//!
//! recipient (B):
//!   accepts A's SYN (FROM_INCLUDED, SIGNATURE_INCLUDED, MAX_PACKET_SIZE_INCLUDED)
//!   B selects B_receive_id > 0
//!   SYN response: sendStreamId = A_receive_id, receiveStreamId = B_receive_id
//!   -> transitions the inbound connection to Established
//!
//! originator (A):
//!   validates B's signed SYN response, learns B_receive_id
//!   negotiated_max_payload = min(A_max, B_max)
//!   -> transitions the outbound connection to Established
//! ```
//!
//! Stream IDs are owned separately: `local_send_stream_id` is the id
//! we transmit in `sendStreamId` (it is 0 until the peer supplies the
//! id through a SYN response), `local_receive_stream_id` is the id
//! the peer transmits to us in `sendStreamId`, and
//! `peer_receive_stream_id` is the id the peer expects in our
//! `receiveStreamId` (it is set to the id the peer selected in its
//! SYN response).

#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use i2pr_crypto::verify_signature;
use i2pr_proto::streaming::{
    CLOSE_FLAGS, ClientPayload, DELAY_CHOKE, FLAG_DELAY_REQUESTED, FLAG_NO_ACK, INITIAL_SYN_FLAGS,
    MAX_STREAMING_PACKET_BYTES, RESET_FLAGS, SYN_RESPONSE_FLAGS, SignatureLocation, StreamingFlags,
    StreamingOptionDecodeContext, StreamingOptions, StreamingPacket, StreamingPacketBuilder,
    StreamingPacketError, StreamingReceiveLimit, StreamingSendLimit, build_signature_preimage,
    decode_client_payload, decode_streaming_packet, encode_client_payload, encode_streaming_packet,
    encode_syn_replay_binding, install_packet_signature_at, peek_streaming_header,
    validate_initial_syn, validate_syn_response,
};
use i2pr_proto::{CodecError, SignatureValue};

use i2pr_proto::LeaseSet2;

use crate::identity::DestinationIdentity;
use crate::lease_selection::{
    LeaseSelectionError, LeaseSelectionPolicy, LeaseSelector, SelectedLease,
};
use crate::streaming::config::StreamingConfig;
use crate::streaming::connection::{
    ConnectionId, ConnectionState, ConnectionTransition, StreamDirection, StreamingConnection,
};
use crate::streaming::errors::StreamingError;
use crate::streaming::events::{
    AckGenerationAccounting, DataPacketIngressAccounting, SynIngressAccounting,
    SynIngressRejectCause, SynResponseIngressAccounting, WirePacketObservation,
};
use crate::streaming::send_window::SendWindowDecision;
use crate::streaming::transport::{OutboundPacketKind, TransportSendRequest};

/// Hard ceiling on the number of streams per local destination.
pub const MAX_STREAMS_PER_DESTINATION: usize =
    crate::streaming::config::MAX_STREAMS_PER_DESTINATION_LIMIT;

/// Maximum outbound lease replacements per open stream before the
/// stream fails closed.
pub const MAX_STREAM_LEASE_REPLACEMENTS: u32 = 3;

/// Hard ceiling on the pre-SYN unknown-stream reorder buffer.
pub const MAX_PRE_SYN_BUFFER: usize = 8;

/// Maximum remembered SYN-response originator stream ids.
pub const MAX_SYN_RESPONSE_ORIGINATORS: usize = 8;

/// Default local maximum Streaming payload bytes advertised through
/// the SYN's MAX_PACKET_SIZE option. This bounds the payload only;
/// the full encoded packet is larger (header + NACKs + options).
pub const DEFAULT_ADVERTISED_MAX_PAYLOAD: u16 =
    i2pr_proto::streaming::DEFAULT_ADVERTISED_MAX_PAYLOAD;

/// Identifier used to refer to a remote destination in the manager.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RemoteDestinationKey {
    /// SHA-256 destination hash.
    pub destination_hash: [u8; 32],
}

impl RemoteDestinationKey {
    /// Wraps a 32-byte destination hash.
    pub const fn from_hash(hash: [u8; 32]) -> Self {
        Self {
            destination_hash: hash,
        }
    }
}

/// Lightweight handle to the remote destination needed for streaming
/// session establishment and signature verification.
#[derive(Clone, Debug)]
pub struct RemoteDestination {
    /// Destination hash used as the replay binding.
    pub destination_hash: [u8; 32],
    /// Public signing key the remote destination signs streaming
    /// packets with.
    pub signing_public_key: i2pr_proto::SigningPublicKey,
    /// Static X25519 public key (only needed for ECIES session layer
    /// reuse; not consumed by the minimal streaming core).
    pub static_public_key: [u8; 32],
}

/// Typed outcome of a connect attempt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConnectOutcome {
    /// Connection was created in `OutboundSynSent` state and a SYN
    /// packet was emitted for the runtime to dispatch.
    SynSent {
        /// Connection ID assigned to the new outbound stream.
        connection_id: ConnectionId,
        /// Sender's stream ID (always 0 for an originator SYN).
        send_stream_id: u32,
        /// Local receive stream ID we selected for this connection.
        receive_stream_id: u32,
    },
    /// The connection table is full.
    ConnectionTableFull,
    /// The outbound pending budget is exhausted.
    PendingBudgetExhausted,
    /// The local destination's payload exceeds the configured ceiling.
    PayloadTooLarge { actual: usize, maximum: usize },
    /// A streaming-codec error occurred.
    Codec(StreamingPacketError),
}

/// Typed outcome of a listener bind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListenerOutcome {
    /// The listener is bound to the requested port.
    Listening { port: u16 },
    /// The port is already in use.
    PortAlreadyInUse,
    /// The accept backlog is full.
    BacklogFull,
}

/// Streaming event surfaced to the runtime.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StreamingEvent {
    /// A connection transitioned states.
    ConnectionTransition {
        /// Connection ID.
        connection_id: ConnectionId,
        /// The transition.
        transition: ConnectionTransition,
    },
    /// An inbound SYN is pending acceptance.
    InboundSynPending {
        /// Connection ID assigned to the new inbound stream.
        connection_id: ConnectionId,
        /// Sender's stream ID we observed (originator's local id).
        remote_send_stream_id: u32,
        /// Local receive stream ID we assigned.
        local_receive_stream_id: u32,
    },
    /// A packet was received from the transport.
    PacketReceived {
        /// Observation of the decoded packet.
        observation: WirePacketObservation,
    },
    /// Application bytes were delivered to the receiving connection.
    ApplicationDelivered {
        /// Connection ID.
        connection_id: ConnectionId,
        /// Delivered bytes in order.
        bytes: Vec<u8>,
    },
    /// A connection terminated (graceful close or reset).
    ConnectionClosed {
        /// Connection ID.
        connection_id: ConnectionId,
        /// Final state.
        final_state: ConnectionState,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionRefused {
    TableFull,
    BudgetExhausted,
    BacklogFull,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StreamingManagerError {
    #[error("streaming manager config: {0}")]
    Config(String),
    #[error("streaming manager connection table full")]
    ConnectionTableFull,
    #[error("destination stream identifier space exhausted")]
    StreamIdSpaceExhausted,
    #[error("streaming manager listener backlog full")]
    ListenerBacklogFull,
    #[error("streaming manager port already in use")]
    PortAlreadyInUse,
    #[error("streaming manager unknown connection")]
    UnknownConnection,
    #[error("streaming packet authenticated peer differs from the connection owner")]
    PeerDestinationMismatch,
    #[error("streaming packet peer receive identifier is unbound or mismatched")]
    PeerStreamIdMismatch,
    #[error("streaming manager invalid connection state")]
    InvalidConnectionState,
    #[error("no streaming listener matches destination port {destination_port}")]
    NoMatchingListener {
        /// The wire destination port no listener claimed.
        destination_port: u16,
    },
    #[error(
        "streaming port tuple mismatch: expected source {expected_source}/destination \
         {expected_destination}, got source {actual_source}/destination {actual_destination}"
    )]
    PortTupleMismatch {
        /// Local port recorded at establishment.
        expected_destination: u16,
        /// Remote port recorded at establishment.
        expected_source: u16,
        /// Wire source port of the rejected delivery.
        actual_source: u16,
        /// Wire destination port of the rejected delivery.
        actual_destination: u16,
    },
    #[error("initial SYN payload {actual} exceeds advertised receive ceiling {maximum}")]
    InitialSynPayloadTooLarge { actual: usize, maximum: usize },
    #[error("streaming: {0}")]
    Streaming(#[from] StreamingError),
    #[error("streaming codec: {0}")]
    Codec(#[from] StreamingPacketError),
    #[error("streaming codec: {0}")]
    I2npCodec(#[from] CodecError),
    #[error("randomness unavailable")]
    RandomnessUnavailable,
    #[error("streaming outbound envelope: {0}")]
    OutboundEnvelope(i2pr_proto::streaming::ClientPayloadEncodeError),
    #[error("streaming inbound envelope: {0}")]
    InboundEnvelope(i2pr_proto::streaming::ClientPayloadDecodeError),
    #[error("destination identity: {0}")]
    DestinationIdentity(#[from] crate::identity::DestinationIdentityError),
    #[error("streaming manager lease replacements exhausted")]
    LeaseReplacementsExhausted,
    #[error("streaming manager has no alternate lease after tunnel loss")]
    NoAlternateLease,
}

/// Tracked outbound packet for retransmission. The integrated-path
/// contract: the tracked record keeps the exact
/// [`TransportSendRequest`] that was originally queued so a
/// retransmission re-encodes nothing and re-signs nothing; it simply
/// traverses the gzip -> ECIES -> outbound-tunnel pipeline again.
#[derive(Clone, Debug)]
struct OutboundPacket {
    sequence: u32,
    payload_len: usize,
    sent_at_ms: u64,
    retransmit_count: u32,
    /// The original transport request (client-payload framing
    /// included) ready for redelivery.
    request: TransportSendRequest,
    /// Whether the packet was signed (SYN / SYN response / CLOSE / RESET).
    signed: bool,
}

/// Application bytes delivered in order by one processed inbound
/// packet. Surfaced through [`StreamingManager::drain_delivered`] so
/// the runtime adapter can hand the original byte order to the
/// application.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeliveredApplicationBytes {
    /// Connection that received the bytes.
    pub connection_id: ConnectionId,
    /// Concatenated payloads in ascending sequence order.
    pub bytes: Vec<u8>,
}

/// A buffered inbound packet whose stream ID is not yet known.
#[derive(Clone, Debug)]
struct PreSynBufferEntry {
    received_at_ms: u64,
    wire_bytes: Vec<u8>,
}

/// Per-destination streaming manager.
pub struct StreamingManager {
    config: StreamingConfig,
    /// All active connections, keyed by `ConnectionId`.
    connections: BTreeMap<ConnectionId, StreamingConnection>,
    /// Outbound connections keyed by their `local_receive_stream_id`
    /// (the id we put in `receiveStreamId` on every packet we send).
    outbound_by_stream: BTreeMap<u32, ConnectionId>,
    /// Inbound connections keyed by their `local_receive_stream_id`
    /// (the id the peer puts in `sendStreamId` on every packet it
    /// sends to us).
    inbound_by_stream: BTreeMap<u32, ConnectionId>,
    /// Per-listener pending accept backlog.
    listeners: BTreeMap<u16, VecDeque<ConnectionId>>,
    /// Pre-SYN reorder buffer (keyed by sender stream ID).
    pre_syn_buffer: BTreeMap<u32, PreSynBufferEntry>,
    /// Outbound transport send requests pending dispatch.
    outbound_queue: VecDeque<TransportSendRequest>,
    /// Per-connection outbound packet tracking for retransmit.
    outbound_packets: BTreeMap<ConnectionId, BTreeMap<u32, OutboundPacket>>,
    /// Per-connection standalone delayed-ACK deadlines. Bounded by the
    /// connection count; entries are cancelled by
    /// any piggybacking outbound packet and purged on termination.
    pending_acks: BTreeMap<ConnectionId, u64>,
    /// Next connection ID.
    next_connection_id: u64,
    /// Next inbound stream ID candidate (the id we assign as our
    /// `local_receive_stream_id`).
    next_inbound_stream_id: u32,
    /// Issued ordinal shared by the two managers of a paired destination.
    paired_stream_ids: Option<Arc<AtomicU64>>,
    /// In-order application bytes delivered by processed inbound
    /// packets, awaiting the runtime drain.
    pending_delivered: VecDeque<DeliveredApplicationBytes>,
    /// Undrained delivered bytes per connection. This accounting
    /// carries receive-side backpressure, and the bound is the
    /// reference's own rather than an acknowledgement gate: a
    /// connection holding more than
    /// [`Self::delivered_cap_bytes`] undrained bytes has its
    /// in-order inbound data **dropped** (never delivered to the
    /// application) and the peer is **choked** with the reference's
    /// `DELAY_REQUESTED` / choke vocabulary, while acknowledgements
    /// keep flowing on transport state. The accounting itself is
    /// retained as the application-visible backpressure signal.
    pending_bytes_by_connection: BTreeMap<ConnectionId, usize>,
    /// Connections whose peer is currently choked.
    ///
    /// A choke is asserted when the connection's inbound buffer is
    /// full and an inbound payload had to be dropped, and is carried
    /// by the next outbound packet for that connection, exactly as
    /// i2pd carries `m_IsChoking3` on its next `SendQuickAck`
    /// (`libi2pd/Streaming.cpp:256-269`, `:1265-1292`). Bounded by the
    /// connection count; purged with the connection.
    choking_connections: BTreeSet<ConnectionId>,
    /// Initial application bytes carried by inbound SYNs, retained until
    /// the application accepts the pending connection.
    pending_syn_payloads: BTreeMap<ConnectionId, Vec<u8>>,
    /// Redacted SYN-response ingress accounting (counts only, no
    /// stream ids, ports, hashes, or payload material).
    syn_response_ingress: SynResponseIngressAccounting,
    /// Bounded ring of originator stream ids from observed SYN-response
    /// packets in observation order. Matched internally; never logged.
    syn_response_originator_ids: VecDeque<u32>,
    /// Cumulative count of recorded SYN-response originator stream ids.
    syn_response_originator_total: u64,
    /// Redacted inbound-SYN ingress accounting (counts only).
    /// Lets the runtime distinguish "no SYN ever arrived"
    /// (`observed == 0`) from "SYNs arrived but never reached a
    /// listener backlog" (`observed > accepted`).
    syn_ingress: SynIngressAccounting,
    /// Cumulative listener-backlog entries evicted for age. Counts only; lets the runtime distinguish "backlog
    /// drained by acceptors" from "backlog swept as stale".
    backlog_evicted: u64,
    /// Redacted established-traffic ingress accounting (counts
    /// only). Lets the runtime distinguish "no data packet ever
    /// arrived" (`observed == 0`) from "arrived but rejected"
    /// (`rejected > 0`) and "only control arrived"
    /// (`payload_bytes_admitted == 0`).
    data_packet_ingress: DataPacketIngressAccounting,
    /// **ACK-generated** stage counters.
    ack_generation: AckGenerationAccounting,
    /// Outbound lease replacements already used per connection.
    lease_replacements_used: BTreeMap<ConnectionId, u32>,
}

/// Outcome of rebinding one dropped outbound lease.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RebindDroppedLeaseOutcome {
    /// Every packet was already acknowledged; nothing was re-queued.
    NothingOutstanding,
    /// A replacement lease was selected and unacknowledged packets were
    /// re-queued for delivery.
    Rebound {
        /// Replacement lease selected from the installed LeaseSet2.
        selected_lease: SelectedLease,
        /// Unacknowledged packets re-queued for delivery.
        resend_count: usize,
    },
}

impl StreamingManager {
    /// Creates a new streaming manager.
    pub fn new(config: StreamingConfig) -> Self {
        Self {
            config,
            connections: BTreeMap::new(),
            outbound_by_stream: BTreeMap::new(),
            inbound_by_stream: BTreeMap::new(),
            listeners: BTreeMap::new(),
            pre_syn_buffer: BTreeMap::new(),
            outbound_queue: VecDeque::new(),
            outbound_packets: BTreeMap::new(),
            pending_acks: BTreeMap::new(),
            next_connection_id: 1,
            // The non-zero range is canonical for I2P Streaming.
            next_inbound_stream_id: 0x8000_0000,
            paired_stream_ids: None,
            pending_delivered: VecDeque::new(),
            pending_bytes_by_connection: BTreeMap::new(),
            choking_connections: BTreeSet::new(),
            pending_syn_payloads: BTreeMap::new(),
            syn_response_ingress: SynResponseIngressAccounting::default(),
            syn_response_originator_ids: VecDeque::new(),
            syn_response_originator_total: 0,
            syn_ingress: SynIngressAccounting::default(),
            backlog_evicted: 0,
            data_packet_ingress: DataPacketIngressAccounting::default(),
            ack_generation: AckGenerationAccounting::default(),
            lease_replacements_used: BTreeMap::new(),
        }
    }

    /// Creates two managers belonging to the same local Destination.
    /// Both allocate from one nonzero identifier space without reuse.
    pub fn new_paired(config: StreamingConfig) -> (Self, Self) {
        let issued = Arc::new(AtomicU64::new(0));
        let mut first = Self::new(config.clone());
        let mut second = Self::new(config);
        first.paired_stream_ids = Some(Arc::clone(&issued));
        second.paired_stream_ids = Some(issued);
        (first, second)
    }

    /// Temporarily takes delivery state while keeping the same paired
    /// identifier owner in the empty replacement.
    pub fn take_for_delivery(&mut self) -> Self {
        let mut replacement = Self::new(self.config.clone());
        replacement.paired_stream_ids = self.paired_stream_ids.clone();
        std::mem::replace(self, replacement)
    }

    /// Returns the manager configuration.
    pub fn config(&self) -> &StreamingConfig {
        &self.config
    }

    /// Returns the number of active connections.
    pub fn connection_count(&self) -> usize {
        self.connections.len()
    }

    /// Returns the redacted SYN-response ingress accounting snapshot
    /// (counts only). Lets the runtime distinguish "no SYN-ACK ever
    /// arrived" (`observed == 0`) from "SYN-ACKs arrived but never
    /// established" (`observed > accepted`).
    pub fn syn_response_ingress(&self) -> SynResponseIngressAccounting {
        self.syn_response_ingress
    }

    fn note_syn_response_observed(&mut self) {
        self.syn_response_ingress.observed = self.syn_response_ingress.observed.saturating_add(1);
    }

    fn note_syn_response_accepted(&mut self) {
        self.syn_response_ingress.accepted = self.syn_response_ingress.accepted.saturating_add(1);
    }

    fn note_syn_response_rejected(&mut self) {
        self.syn_response_ingress.rejected = self.syn_response_ingress.rejected.saturating_add(1);
    }

    fn note_syn_response_originator(&mut self, stream_id: u32) {
        self.syn_response_originator_total = self.syn_response_originator_total.saturating_add(1);
        if self.syn_response_originator_ids.len() >= MAX_SYN_RESPONSE_ORIGINATORS {
            self.syn_response_originator_ids.pop_front();
        }
        self.syn_response_originator_ids.push_back(stream_id);
    }

    /// Returns the cumulative count of SYN-response originator stream ids
    /// recorded from observed SYN-response packets.
    pub fn syn_response_originator_total(&self) -> u64 {
        self.syn_response_originator_total
    }

    /// Returns the originator stream ids recorded after `baseline_total`,
    /// in observation order, bounded to the retained ring.
    pub fn syn_response_originator_ids_since(&self, baseline_total: u64) -> Vec<u32> {
        let new_count = self
            .syn_response_originator_total
            .saturating_sub(baseline_total);
        if new_count == 0 {
            return Vec::new();
        }
        let available = self.syn_response_originator_ids.len();
        let take = usize::try_from(new_count)
            .unwrap_or(usize::MAX)
            .min(available);
        let skip = available - take;
        self.syn_response_originator_ids
            .iter()
            .skip(skip)
            .copied()
            .collect()
    }

    /// Returns the redacted inbound-SYN ingress accounting snapshot
    /// (counts only). Lets the runtime distinguish "no SYN ever
    /// arrived" (`observed == 0`) from "SYNs arrived but never
    /// reached a listener backlog" (`observed > accepted`).
    pub fn syn_ingress(&self) -> SynIngressAccounting {
        self.syn_ingress
    }

    /// Returns the cumulative count of listener-backlog entries
    /// evicted for age. Counts only.
    pub fn backlog_evicted(&self) -> u64 {
        self.backlog_evicted
    }

    fn note_syn_ingress_observed(&mut self) {
        self.syn_ingress.observed = self.syn_ingress.observed.saturating_add(1);
    }

    fn note_syn_ingress_accepted(&mut self) {
        self.syn_ingress.accepted = self.syn_ingress.accepted.saturating_add(1);
    }

    fn note_syn_ingress_rejected(&mut self, cause: SynIngressRejectCause) {
        self.syn_ingress.note_rejected(cause);
    }

    /// Returns the redacted established-traffic ingress accounting
    /// snapshot (counts only). `accepted + rejected == observed`
    /// always holds; `payload_bytes_admitted` counts only receive-
    /// window-admitted application payload bytes.
    pub fn data_packet_ingress(&self) -> DataPacketIngressAccounting {
        self.data_packet_ingress
    }

    /// Returns the ACK-generation accounting snapshot
    /// (counts only).
    pub fn ack_generation(&self) -> AckGenerationAccounting {
        self.ack_generation
    }

    /// An acknowledgement was **produced** (armed) in
    /// response to received DATA.
    fn note_ack_generated(&mut self) {
        self.ack_generation.generated = self.ack_generation.generated.saturating_add(1);
    }

    /// An acknowledgement was **transmitted** (turned
    /// into a packet).
    fn note_ack_transmitted(&mut self) {
        self.ack_generation.transmitted = self.ack_generation.transmitted.saturating_add(1);
    }

    fn note_ack_generated_after_drop(&mut self) {
        self.ack_generation.generated_after_drop =
            self.ack_generation.generated_after_drop.saturating_add(1);
    }

    fn note_no_ack_emitted(&mut self) {
        self.ack_generation.no_ack_emitted = self.ack_generation.no_ack_emitted.saturating_add(1);
    }

    fn note_data_observed(&mut self) {
        self.data_packet_ingress.observed = self.data_packet_ingress.observed.saturating_add(1);
    }

    fn note_data_accepted(&mut self) {
        self.data_packet_ingress.accepted = self.data_packet_ingress.accepted.saturating_add(1);
    }

    fn note_data_rejected(&mut self) {
        self.data_packet_ingress.rejected = self.data_packet_ingress.rejected.saturating_add(1);
    }

    /// The **manager-arrival** stage. Incremented once
    /// per inbound packet that reached the application receive window
    /// as new data.
    fn note_data_arrived(&mut self) {
        self.data_packet_ingress.data_arrived =
            self.data_packet_ingress.data_arrived.saturating_add(1);
    }

    fn note_data_payload_admitted(&mut self, bytes: u64) {
        self.data_packet_ingress.payload_bytes_admitted = self
            .data_packet_ingress
            .payload_bytes_admitted
            .saturating_add(bytes);
    }

    /// Binds a listener on the given port.
    pub fn listen(&mut self, port: u16) -> Result<ListenerOutcome, StreamingManagerError> {
        if self.listeners.contains_key(&port) {
            return Ok(ListenerOutcome::PortAlreadyInUse);
        }
        let total_pending: usize = self.listeners.values().map(|q| q.len()).sum();
        if total_pending >= self.config.max_listener_backlog as usize {
            return Ok(ListenerOutcome::BacklogFull);
        }
        self.listeners.insert(port, VecDeque::new());
        Ok(ListenerOutcome::Listening { port })
    }

    /// Initiates an outbound connection to a remote destination. The
    /// caller supplies the local destination identity (used for signing
    /// the SYN), the remote destination key, and the local/remote
    /// streaming ports. The connection remains in
    /// `OutboundSynSent` until the runtime delivers a signed SYN
    /// response through [`Self::process_inbound_packet`].
    #[allow(clippy::too_many_arguments)]
    pub fn connect<R: CryptoRngStub + ?Sized>(
        &mut self,
        local_dest: &DestinationIdentity,
        remote: &RemoteDestination,
        local_port: u16,
        remote_port: u16,
        advertised_max_payload: u16,
        now_ms: u64,
        _rng: &mut R,
    ) -> Result<ConnectOutcome, StreamingManagerError> {
        self.connect_with_initial_payload(
            local_dest,
            remote,
            local_port,
            remote_port,
            advertised_max_payload,
            &[],
            now_ms,
            _rng,
        )
    }

    /// Initiates an outbound connection with bounded application data in
    /// the originator SYN. This supports the Streaming connect-delay mode,
    /// where initial writes are bundled into the first packet.
    #[allow(clippy::too_many_arguments)]
    pub fn connect_with_initial_payload<R: CryptoRngStub + ?Sized>(
        &mut self,
        local_dest: &DestinationIdentity,
        remote: &RemoteDestination,
        local_port: u16,
        remote_port: u16,
        advertised_max_payload: u16,
        initial_payload: &[u8],
        now_ms: u64,
        _rng: &mut R,
    ) -> Result<ConnectOutcome, StreamingManagerError> {
        if self.connections.len() >= self.config.max_streams_per_destination as usize {
            return Ok(ConnectOutcome::ConnectionTableFull);
        }
        let maximum = usize::from(advertised_max_payload);
        if initial_payload.len() > maximum {
            return Ok(ConnectOutcome::PayloadTooLarge {
                actual: initial_payload.len(),
                maximum,
            });
        }

        let local_receive_stream_id = self.allocate_inbound_stream_id()?;
        let connection_id = ConnectionId::new(self.next_connection_id);
        self.next_connection_id = self.next_connection_id.saturating_add(1);
        // Originator SYN uses `sendStreamId = 0` until
        // the peer supplies the id via the SYN response.
        let request = self.build_syn_packet(
            local_dest,
            remote,
            local_receive_stream_id,
            local_port,
            remote_port,
            advertised_max_payload,
            initial_payload,
        )?;

        let mut conn = StreamingConnection::new_outbound(
            connection_id,
            self.config.clone(),
            local_receive_stream_id,
            0,
            remote.signing_public_key.clone(),
            remote.destination_hash,
            local_port,
            remote_port,
            now_ms,
        );
        conn.set_local_advertised_max_payload(advertised_max_payload);
        self.connections.insert(connection_id, conn);
        self.outbound_by_stream
            .insert(local_receive_stream_id, connection_id);
        self.outbound_packets.insert(connection_id, BTreeMap::new());

        // The connection is created in `OutboundSynSent`
        // state. It does NOT transition to Established here; that
        // happens after the peer supplies a signed SYN response.
        //
        // Track the originator SYN for retransmission
        // like any other signed packet. Without this the first SYN
        // is single-shot: a single loss anywhere on the path fails
        // the whole CONNECT with a timeout, and the sweep has
        // nothing to retry. Sequence 0 is cleared by the SYN
        // response acknowledgement through the standard path.
        self.outbound_packets
            .entry(connection_id)
            .or_default()
            .insert(
                0,
                OutboundPacket {
                    sequence: 0,
                    payload_len: initial_payload.len(),
                    sent_at_ms: now_ms,
                    retransmit_count: 0,
                    request: request.clone(),
                    signed: true,
                },
            );
        self.outbound_queue.push_back(request);

        Ok(ConnectOutcome::SynSent {
            connection_id,
            send_stream_id: 0,
            receive_stream_id: local_receive_stream_id,
        })
    }

    fn allocate_inbound_stream_id(&mut self) -> Result<u32, StreamingManagerError> {
        if let Some(issued) = &self.paired_stream_ids {
            let space = u64::from(u32::MAX);
            let ordinal = issued
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < space).then(|| n + 1)
                })
                .map_err(|_| StreamingManagerError::StreamIdSpaceExhausted)?;
            // Traverse every nonzero u32 exactly once, starting at the
            // existing initial value. No manager-specific wire partition.
            return Ok(((ordinal + 0x7fff_ffff) % space + 1) as u32);
        }
        let mut candidate = self.next_inbound_stream_id;
        while self.inbound_by_stream.contains_key(&candidate)
            || self.outbound_by_stream.contains_key(&candidate)
        {
            candidate = candidate.wrapping_add(1);
        }
        self.next_inbound_stream_id = candidate.wrapping_add(1);
        Ok(candidate)
    }

    /// Encodes, signs, and wraps one signed streaming packet
    /// (SYN / SYN response / CLOSE / RESET). The option region ends
    /// with a zeroed signature placeholder of the exact signing-key
    /// length; the complete placeholder packet is signed directly (it
    /// already equals the canonical preimage) and the real signature
    /// is patched into place.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    fn build_signed_packet(
        &self,
        local_dest: &DestinationIdentity,
        remote: &RemoteDestination,
        send_stream_id: u32,
        receive_stream_id: u32,
        sequence_num: u32,
        ack_through: u32,
        flags_bits: u16,
        options: &StreamingOptions,
        nacks: Vec<u32>,
        local_port: u16,
        remote_port: u16,
        payload: &[u8],
        kind: OutboundPacketKind,
    ) -> Result<TransportSendRequest, StreamingManagerError> {
        let flags = StreamingFlags::new(flags_bits)?;
        let signature_length = local_dest
            .signing_public_key()
            .key_type()
            .signature_len()
            .ok_or(StreamingPacketError::SignatureContextUnavailable)?;
        let option_bytes = options.encode_with_placeholder(flags, signature_length)?;
        let nack_bytes = nacks
            .len()
            .checked_mul(4)
            .ok_or(StreamingPacketError::ArithmeticOverflow)?;
        let signature_offset_in_options = option_bytes
            .len()
            .checked_sub(signature_length)
            .ok_or(StreamingPacketError::SignatureMissing)?;
        let signature_offset = i2pr_proto::streaming::MIN_STREAMING_HEADER_BYTES
            .checked_add(nack_bytes)
            .and_then(|offset| offset.checked_add(signature_offset_in_options))
            .ok_or(StreamingPacketError::ArithmeticOverflow)?;
        let builder = StreamingPacketBuilder {
            send_stream_id,
            receive_stream_id,
            sequence_num,
            ack_through,
            nacks,
            resend_delay: 0,
            flags,
            option_bytes,
            payload: payload.to_vec(),
        };
        let mut wire_bytes = encode_streaming_packet(&builder, StreamingSendLimit::default())?;
        // `wire_bytes` still carries the zeroed placeholder, so it is
        // exactly the canonical preimage.
        let signature = local_dest.sign(&wire_bytes)?;
        install_packet_signature_at(
            &mut wire_bytes,
            SignatureLocation {
                offset: signature_offset,
                length: signature_length,
            },
            signature.as_bytes(),
        )?;

        let envelope = ClientPayload {
            protocol: i2pr_proto::streaming::STREAMING_PROTOCOL_NUMBER,
            source_port: local_port,
            destination_port: remote_port,
            payload: wire_bytes,
        };
        let application_bytes =
            encode_client_payload(&envelope).map_err(StreamingManagerError::OutboundEnvelope)?;

        Ok(TransportSendRequest {
            destination_hash: remote.destination_hash,
            source_port: local_port,
            destination_port: remote_port,
            application_payload: application_bytes,
            sequence: sequence_num,
            send_stream_id,
            receive_stream_id,
            kind,
        })
    }

    /// Builds the originator SYN packet and wraps it in a Streaming
    /// client payload frame. The SYN carries
    /// `INITIAL_SYN_FLAGS` (`0x04A9`), advertises the default maximum
    /// payload ([`DEFAULT_ADVERTISED_MAX_PAYLOAD`]), and carries eight
    /// replay-binding NACK words holding the remote Destination hash.
    /// The signature covers the replay hash through the canonical
    /// preimage.
    #[allow(clippy::too_many_arguments)]
    fn build_syn_packet(
        &self,
        local_dest: &DestinationIdentity,
        remote: &RemoteDestination,
        local_receive_stream_id: u32,
        local_port: u16,
        remote_port: u16,
        advertised_max_payload: u16,
        initial_payload: &[u8],
    ) -> Result<TransportSendRequest, StreamingManagerError> {
        let options = StreamingOptions {
            delay_requested: None,
            from_destination: Some(local_dest.destination().clone()),
            max_payload_size: Some(advertised_max_payload),
            signature: None,
        };
        let nack_binding = encode_syn_replay_binding(&remote.destination_hash).to_vec();
        self.build_signed_packet(
            local_dest,
            remote,
            0, // sendStreamId = 0 for originator SYN
            local_receive_stream_id,
            0,
            0,
            INITIAL_SYN_FLAGS,
            &options,
            nack_binding,
            local_port,
            remote_port,
            initial_payload,
            OutboundPacketKind::Syn,
        )
    }

    /// Builds one signed originator SYN request with a freshly allocated
    /// receive stream id without creating a connection or queueing the
    /// request.
    pub fn build_probe_syn_request(
        &mut self,
        local_dest: &DestinationIdentity,
        remote: &RemoteDestination,
        local_port: u16,
        remote_port: u16,
        advertised_max_payload: u16,
    ) -> Result<TransportSendRequest, StreamingManagerError> {
        let local_receive_stream_id = self.allocate_inbound_stream_id()?;
        self.build_syn_packet(
            local_dest,
            remote,
            local_receive_stream_id,
            local_port,
            remote_port,
            advertised_max_payload,
            &[],
        )
    }

    /// Builds a signed SYN response packet after the local destination
    /// accepts an inbound SYN. The response carries
    /// `SYN_RESPONSE_FLAGS` (`0x00A9`), zero replay NACKs, and a valid
    /// `ackThrough`; the response's `sendStreamId` is the originator's
    /// receive stream id and its `receiveStreamId` is the freshly
    /// selected local id. The `ackThrough` field carries this side's
    /// current acknowledgement state (it acknowledges the
    /// peer's sequence-0 SYN).
    #[allow(clippy::too_many_arguments)]
    fn build_syn_response_packet(
        &self,
        local_dest: &DestinationIdentity,
        remote: &RemoteDestination,
        inbound_connection: &StreamingConnection,
        local_port: u16,
        remote_port: u16,
        advertised_max_payload: u16,
    ) -> Result<TransportSendRequest, StreamingManagerError> {
        let options = StreamingOptions {
            delay_requested: None,
            from_destination: Some(local_dest.destination().clone()),
            max_payload_size: Some(advertised_max_payload),
            signature: None,
        };
        let (ack_through, nacks) = inbound_connection.recv_window().ack_view();
        self.build_signed_packet(
            local_dest,
            remote,
            inbound_connection.remote_stream_id(),
            inbound_connection.local_stream_id(),
            0,
            ack_through,
            SYN_RESPONSE_FLAGS,
            &options,
            nacks,
            local_port,
            remote_port,
            &[],
            OutboundPacketKind::SynAck,
        )
    }

    /// Drains the outbound transport send queue.
    pub fn drain_outbound(&mut self) -> Vec<TransportSendRequest> {
        self.outbound_queue.drain(..).collect()
    }

    /// Queues a single transport send request into the outbound
    /// queue. Used by callers that produce requests from
    /// `accept_inbound_syn` / direct session sealing paths where the
    /// manager does not own the corresponding state transition. The
    /// request is appended at the queue tail.
    pub fn queue_outbound_packet(&mut self, request: TransportSendRequest) {
        self.outbound_queue.push_back(request);
    }

    /// Returns the number of pending outbound transport requests.
    pub fn outbound_queue_len(&self) -> usize {
        self.outbound_queue.len()
    }

    /// Maximum undrained delivered bytes tolerated per connection
    /// before the inbound buffer is considered full. Derived from the
    /// configured
    /// receive window so the bound scales with the negotiated profile;
    /// no new configuration surface and no wire change.
    ///
    /// Reaching this cap no longer gates the
    /// acknowledgement. It is the bound on the *inbound buffer*: an
    /// in-order payload that would exceed it is dropped, the peer is
    /// choked, and the acknowledgement keeps flowing. This matches the
    /// reference contract, where the acknowledgement is a function of
    /// transport state and backpressure is expressed by dropping data
    /// and choking the peer (i2pd `libi2pd/Streaming.cpp:256-269`; I2P
    /// Java `.../impl/ConnectionPacketHandler.java:145-161`).
    pub fn delivered_cap_bytes(&self) -> usize {
        self.config.max_recv_window_packets as usize
            * crate::streaming::config::MAX_PACKET_PAYLOAD_BYTES
    }

    /// Returns the undrained delivered bytes currently held for
    /// `connection_id`. Read-only non-secret diagnostic.
    pub fn pending_bytes_for(&self, connection_id: ConnectionId) -> usize {
        self.pending_bytes_by_connection
            .get(&connection_id)
            .copied()
            .unwrap_or(0)
    }

    /// Returns whether the connection's inbound buffer is full: its
    /// undrained delivered bytes reached the per-connection cap.
    ///
    /// This is the *drop* bound, not an acknowledgement
    /// gate. The acknowledgement is emitted regardless; the bound
    /// decides whether an in-order inbound payload is admitted to the
    /// application and whether the peer is choked.
    pub fn delivered_over_cap(&self, connection_id: ConnectionId) -> bool {
        self.pending_bytes_for(connection_id) >= self.delivered_cap_bytes()
    }

    /// Returns whether the peer of `connection_id` is currently
    /// choked. Read-only non-secret diagnostic.
    pub fn is_choking(&self, connection_id: ConnectionId) -> bool {
        self.choking_connections.contains(&connection_id)
    }

    fn note_delivered_bytes(&mut self, connection_id: ConnectionId, bytes: usize) {
        if bytes == 0 {
            return;
        }
        self.pending_bytes_by_connection
            .entry(connection_id)
            .and_modify(|held| *held = held.saturating_add(bytes))
            .or_insert(bytes);
    }

    fn forget_delivered_bytes(&mut self, connection_id: ConnectionId, bytes: usize) {
        if bytes == 0 {
            return;
        }
        if let Some(held) = self.pending_bytes_by_connection.get_mut(&connection_id) {
            *held = held.saturating_sub(bytes);
            if *held == 0 {
                self.pending_bytes_by_connection.remove(&connection_id);
            }
        }
    }

    /// Processes a streaming payload envelope received from the
    /// transport. The envelope is the protocol-6 client payload frame
    /// that wraps every inbound streaming packet. The envelope's wire
    /// ports are authoritative: the caller cannot
    /// redirect a delivery to another listener.
    pub fn process_inbound_envelope(
        &mut self,
        wire_bytes: &[u8],
        from_destination_hash: &[u8; 32],
        to_destination: &DestinationIdentity,
        source_port: u16,
        destination_port: u16,
        now_ms: u64,
    ) -> Result<WirePacketObservation, StreamingManagerError> {
        let envelope = decode_client_payload(wire_bytes, MAX_STREAMING_PACKET_BYTES + 256)
            .map_err(|error| {
                StreamingManagerError::Streaming(StreamingError::InboundEnvelope(error))
            })?;
        if envelope.source_port != source_port || envelope.destination_port != destination_port {
            return Err(StreamingManagerError::PortTupleMismatch {
                expected_destination: destination_port,
                expected_source: source_port,
                actual_source: envelope.source_port,
                actual_destination: envelope.destination_port,
            });
        }
        let streaming_bytes = envelope.payload;
        self.process_inbound_packet(
            &streaming_bytes,
            from_destination_hash,
            to_destination,
            source_port,
            destination_port,
            now_ms,
        )
    }

    /// Processes a raw inbound streaming packet (after the protocol-6
    /// client payload envelope has been stripped). The `source_port`
    /// and `destination_port` arguments are the **wire** I2P ports
    /// decoded from the client payload; they select the listener for
    /// an inbound SYN and are validated against the established port
    /// tuple otherwise.
    ///
    /// The packet header is peeked first to route the packet; the full
    /// strict decode then runs with the option context the route
    /// requires (SYN/SYN-response packets carry FROM; established
    /// connection control packets verify against the retained peer
    /// signing key).
    #[allow(clippy::too_many_arguments)]
    pub fn process_inbound_packet(
        &mut self,
        wire_bytes: &[u8],
        from_destination_hash: &[u8; 32],
        to_destination: &DestinationIdentity,
        source_port: u16,
        destination_port: u16,
        now_ms: u64,
    ) -> Result<WirePacketObservation, StreamingManagerError> {
        let peek = peek_streaming_header(wire_bytes)?;
        let flags_bits = peek.flags_bits & !i2pr_proto::streaming::FLAG_RESERVED_MASK;

        // Inbound SYN (originator): packet.sendStreamId == 0 AND
        // packet.receiveStreamId != 0 (the originator picked an id
        // for us to address them by).
        if flags_bits & i2pr_proto::streaming::FLAG_SYNCHRONIZE != 0
            && peek.send_stream_id == 0
            && peek.receive_stream_id != 0
        {
            // Accounting starts at the peek classification so every
            // outcome below (decode failure, handler rejection, or
            // acceptance into a listener backlog) is attributed
            // against the same arrival count, mirroring the
            // SYN-response arm below.
            self.note_syn_ingress_observed();
            let limit = StreamingReceiveLimit::destination_path();
            let (packet, signature_location) = match decode_streaming_packet(
                wire_bytes,
                limit,
                StreamingOptionDecodeContext::anonymous(),
            ) {
                Ok(decoded) => decoded,
                Err(error) => {
                    self.note_syn_ingress_rejected(SynIngressRejectCause::Decode);
                    return Err(StreamingManagerError::Codec(error));
                }
            };
            let outcome = self.handle_inbound_syn(
                &packet,
                signature_location,
                wire_bytes,
                from_destination_hash,
                to_destination,
                source_port,
                destination_port,
                now_ms,
            );
            // Rejections are already counted with their cause
            // inside `handle_inbound_syn`; only acceptance is
            // recorded here so no outcome is double-counted.
            if outcome.is_ok() {
                self.note_syn_ingress_accepted();
            }
            return outcome;
        }

        // SYN response (recipient): packet.sendStreamId == our
        // local_receive_stream_id AND packet.receiveStreamId != 0
        // (the recipient picked an id for us to address them by).
        if flags_bits & i2pr_proto::streaming::FLAG_SYNCHRONIZE != 0
            && peek.send_stream_id != 0
            && peek.receive_stream_id != 0
        {
            // Accounting starts at the peek classification so every
            // outcome below (port-tuple mismatch, decode failure,
            // handler rejection, or acceptance) is attributed against
            // the same arrival count.
            self.note_syn_response_observed();
            self.note_syn_response_originator(peek.send_stream_id);
            // Validate the decoded ClientPayload
            // source/destination ports against the outbound
            // connection established by `connect()`. The wire
            // response must arrive on the exact port tuple our SYN
            // requested, otherwise the connection stays in
            // `OutboundSynSent` and the wrong-port response is
            // discarded.
            let outbound_id = self.outbound_by_stream.get(&peek.send_stream_id).copied();
            let tuple_ok = outbound_id
                .and_then(|cid| self.connections.get(&cid))
                .is_some_and(|conn| conn.ports_match(source_port, destination_port));
            if !tuple_ok {
                let (expected_source, expected_destination) = outbound_id
                    .and_then(|cid| self.connections.get(&cid))
                    .map(|conn| (conn.remote_port(), conn.local_port()))
                    .unwrap_or((0, 0));
                self.note_syn_response_rejected();
                return Err(StreamingManagerError::PortTupleMismatch {
                    expected_destination,
                    expected_source,
                    actual_source: source_port,
                    actual_destination: destination_port,
                });
            }
            let limit = StreamingReceiveLimit::destination_path();
            let (packet, signature_location) = match decode_streaming_packet(
                wire_bytes,
                limit,
                StreamingOptionDecodeContext::anonymous(),
            ) {
                Ok(decoded) => decoded,
                Err(error) => {
                    self.note_syn_response_rejected();
                    return Err(StreamingManagerError::Codec(error));
                }
            };
            let outcome = self.handle_inbound_syn_response(
                &packet,
                signature_location,
                wire_bytes,
                from_destination_hash,
                now_ms,
            );
            match &outcome {
                Ok(_) => self.note_syn_response_accepted(),
                Err(_) => self.note_syn_response_rejected(),
            }
            return outcome;
        }

        // Data / CLOSE / RESET / plain ACK on an established
        // connection. Signed control packets without FROM verify
        // against the retained peer signing key, so resolve the
        // connection before the full strict decode supplies its option
        // context.
        //
        // Data-phase attribution: accounting starts at the
        // peek classification so every outcome below (unknown
        // connection, port-tuple mismatch, decode failure, handler
        // rejection, or acceptance) is attributed against the same
        // arrival count, mirroring the SYN-response arm above.
        self.note_data_observed();
        let connection_id = match self
            .inbound_by_stream
            .get(&peek.send_stream_id)
            .copied()
            .or_else(|| self.outbound_by_stream.get(&peek.send_stream_id).copied())
        {
            Some(connection_id) => connection_id,
            None => {
                self.note_data_rejected();
                return Err(StreamingManagerError::UnknownConnection);
            }
        };

        // Established traffic must carry the exact
        // port tuple fixed by the handshake. A mismatched delivery is
        // rejected without corrupting connection state.
        let recorded_ports = self.connections.get(&connection_id).map(|conn| {
            (
                conn.ports_match(source_port, destination_port),
                conn.remote_port(),
                conn.local_port(),
            )
        });
        let Some((ports_match, expected_source, expected_destination)) = recorded_ports else {
            self.note_data_rejected();
            return Err(StreamingManagerError::UnknownConnection);
        };
        if !ports_match {
            self.note_data_rejected();
            return Err(StreamingManagerError::PortTupleMismatch {
                expected_destination,
                expected_source,
                actual_source: source_port,
                actual_destination: destination_port,
            });
        }

        let peer_signing_key = match self.connections.get(&connection_id) {
            Some(connection) => connection.peer_signing_key().clone(),
            None => {
                // Unreachable while the stream-id maps stay coherent
                // with the connection table (see `remove_connection`),
                // but counted so the observed/accepted/rejected
                // invariant holds structurally on every path.
                self.note_data_rejected();
                return Err(StreamingManagerError::UnknownConnection);
            }
        };
        let limit = StreamingReceiveLimit::destination_path();
        let (packet, signature_location) = match decode_streaming_packet(
            wire_bytes,
            limit,
            StreamingOptionDecodeContext::with_peer_key(&peer_signing_key),
        ) {
            Ok(decoded) => decoded,
            Err(error) => {
                self.note_data_rejected();
                return Err(StreamingManagerError::Codec(error));
            }
        };
        let outcome = self.handle_data_packet(
            &packet,
            signature_location,
            wire_bytes,
            from_destination_hash,
            connection_id,
            now_ms,
        );
        match &outcome {
            Ok(_) => self.note_data_accepted(),
            Err(_) => self.note_data_rejected(),
        }
        outcome
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_inbound_syn(
        &mut self,
        packet: &StreamingPacket,
        signature_location: Option<SignatureLocation>,
        wire_bytes: &[u8],
        from_destination_hash: &[u8; 32],
        to_destination: &DestinationIdentity,
        source_port: u16,
        destination_port: u16,
        now_ms: u64,
    ) -> Result<WirePacketObservation, StreamingManagerError> {
        // The SYN replay binding NACK field carries the receiver
        // (local destination) hash.
        let local_destination_hash: [u8; 32] = match to_destination
            .destination()
            .hash()
            .map_err(StreamingManagerError::I2npCodec)
        {
            Ok(hash) => *hash.as_bytes(),
            Err(error) => {
                self.note_syn_ingress_rejected(SynIngressRejectCause::Validation);
                return Err(error);
            }
        };
        if let Err(error) = validate_initial_syn(packet, &local_destination_hash) {
            self.note_syn_ingress_rejected(SynIngressRejectCause::Validation);
            return Err(StreamingManagerError::Codec(error));
        }
        let initial_maximum = usize::from(DEFAULT_ADVERTISED_MAX_PAYLOAD);
        if packet.payload.len() > initial_maximum {
            self.note_syn_ingress_rejected(SynIngressRejectCause::Validation);
            return Err(StreamingManagerError::InitialSynPayloadTooLarge {
                actual: packet.payload.len(),
                maximum: initial_maximum,
            });
        }

        // Verify the originator's signature over the canonical
        // preimage (the full packet with the raw signature zeroed)
        // against the FROM destination's signing key.
        let destination = match packet.options.from_destination.clone() {
            Some(destination) => destination,
            None => {
                self.note_syn_ingress_rejected(SynIngressRejectCause::Signature);
                return Err(StreamingManagerError::Codec(
                    StreamingPacketError::SynMissingFrom,
                ));
            }
        };
        let location = match signature_location {
            Some(location) => location,
            None => {
                self.note_syn_ingress_rejected(SynIngressRejectCause::Signature);
                return Err(StreamingManagerError::Codec(
                    StreamingPacketError::SignatureMissing,
                ));
            }
        };
        let preimage = build_signature_preimage(wire_bytes, Some(location));
        let signature = match packet.options.signature.clone() {
            Some(signature) => signature,
            None => {
                self.note_syn_ingress_rejected(SynIngressRejectCause::Signature);
                return Err(StreamingManagerError::Codec(
                    StreamingPacketError::SignatureMissing,
                ));
            }
        };
        let signature_value =
            match SignatureValue::new(destination.signing_key().key_type(), signature) {
                Ok(value) => value,
                Err(_) => {
                    self.note_syn_ingress_rejected(SynIngressRejectCause::Signature);
                    return Err(StreamingManagerError::Codec(
                        StreamingPacketError::SignatureContextUnavailable,
                    ));
                }
            };
        if verify_signature(destination.signing_key(), &preimage, &signature_value).is_err() {
            self.note_syn_ingress_rejected(SynIngressRejectCause::Signature);
            return Err(StreamingManagerError::Codec(
                StreamingPacketError::SignatureInvalid,
            ));
        }

        let signed_peer_hash = match destination.hash().map_err(StreamingManagerError::I2npCodec) {
            Ok(hash) => hash,
            Err(error) => {
                self.note_syn_ingress_rejected(SynIngressRejectCause::Validation);
                return Err(error);
            }
        };
        if signed_peer_hash.as_bytes() != from_destination_hash {
            self.note_syn_ingress_rejected(SynIngressRejectCause::Validation);
            return Err(StreamingManagerError::PeerDestinationMismatch);
        }

        // Allocate a new inbound connection. The originator's
        // `receiveStreamId` is the id they want us to use in our
        // `sendStreamId`; from our perspective that's their
        // `remote_stream_id` (which we send to them as
        // `receiveStreamId`). The peer signing key is retained so
        // later signed control packets can verify without FROM.
        let local_receive_stream_id = match self.allocate_inbound_stream_id() {
            Ok(id) => id,
            Err(error) => {
                self.note_syn_ingress_rejected(SynIngressRejectCause::Validation);
                return Err(error);
            }
        };
        let connection_id = ConnectionId::new(self.next_connection_id);
        self.next_connection_id = self.next_connection_id.saturating_add(1);
        let remote_send_stream_id = packet.receive_stream_id;
        let remote_advertised_max = packet.options.max_payload_size;
        let mut conn = StreamingConnection::new_inbound(
            connection_id,
            self.config.clone(),
            local_receive_stream_id,
            remote_send_stream_id,
            destination.signing_key().clone(),
            *from_destination_hash,
            destination_port,
            source_port,
            now_ms,
        );
        if let Some(max) = remote_advertised_max {
            conn.set_remote_advertised_max_payload(max);
        }
        // Retain the authenticated public Destination so a SAM ACCEPT
        // endpoint can emit peer metadata without reconstructing it from
        // only a hash or an untrusted command argument.
        conn.set_peer_destination(destination.clone());
        conn.set_local_advertised_max_payload(DEFAULT_ADVERTISED_MAX_PAYLOAD);
        // The inbound connection starts in `InboundSynReceived` and
        // does NOT transition to Established yet. The application
        // must accept() the SYN; then the manager builds and queues a
        // SYN response, after which both sides transition to
        // Established (the inbound side here, the originator side when
        // its SYN response arrives).
        self.connections.insert(connection_id, conn);
        self.inbound_by_stream
            .insert(local_receive_stream_id, connection_id);
        self.outbound_packets.insert(connection_id, BTreeMap::new());

        // Listener selection follows the reference
        // I2P demultiplexer contract. The wire `destination_port` is
        // authoritative: an exact listener wins; otherwise a listener
        // explicitly bound to the wildcard port 0 (`PORT_ANY`)
        // catches the delivery. No listener is created by side
        // effect, and unclaimed ports fail closed with a typed
        // error instead of entering any backlog.
        let matched_listener = if self.listeners.contains_key(&destination_port) {
            destination_port
        } else if self.listeners.contains_key(&0) {
            0
        } else {
            self.connections.remove(&connection_id);
            self.pending_syn_payloads.remove(&connection_id);
            self.inbound_by_stream.remove(&local_receive_stream_id);
            self.outbound_packets.remove(&connection_id);
            self.note_syn_ingress_rejected(SynIngressRejectCause::NoListener);
            return Err(StreamingManagerError::NoMatchingListener { destination_port });
        };
        let backlog_full = self
            .listeners
            .get(&matched_listener)
            .map(|q| q.len() >= self.config.max_listener_backlog as usize)
            .unwrap_or(false);
        if backlog_full {
            self.connections.remove(&connection_id);
            self.pending_syn_payloads.remove(&connection_id);
            self.inbound_by_stream.remove(&local_receive_stream_id);
            self.outbound_packets.remove(&connection_id);
            self.note_syn_ingress_rejected(SynIngressRejectCause::BacklogFull);
            return Err(StreamingManagerError::ListenerBacklogFull);
        }
        if let Some(entry) = self.listeners.get_mut(&matched_listener) {
            entry.push_back(connection_id);
        }
        if !packet.payload.is_empty() {
            self.pending_syn_payloads
                .insert(connection_id, packet.payload.clone());
        }

        Ok(WirePacketObservation {
            connection_id: Some(connection_id),
            flags: packet.flags.bits(),
            send_stream_id: packet.send_stream_id,
            receive_stream_id: packet.receive_stream_id,
            sequence: packet.sequence_num,
            ack_through: packet.ack_through,
            nack_count: packet.nacks.len(),
            payload_len: packet.payload.len(),
        })
    }

    /// Accepts the pending inbound SYN identified by
    /// `connection_id`, transitions the connection to `Established`,
    /// and returns a signed SYN response packet for the runtime to
    /// dispatch. The SYN response is **not** appended to the
    /// outbound queue — the runtime drains the returned request
    /// directly. The caller is expected to obtain the
    /// `connection_id` via [`Self::accept`].
    #[allow(clippy::too_many_arguments)]
    pub fn accept_inbound_syn<R: CryptoRngStub + ?Sized>(
        &mut self,
        local_dest: &DestinationIdentity,
        remote: &RemoteDestination,
        connection_id: ConnectionId,
        local_port: u16,
        remote_port: u16,
        advertised_max_payload: u16,
        now_ms: u64,
        _rng: &mut R,
    ) -> Result<TransportSendRequest, StreamingManagerError> {
        // The accept path may not redirect the stream
        // to a different port tuple than the SYN established.
        {
            let conn = self
                .connections
                .get(&connection_id)
                .ok_or(StreamingManagerError::UnknownConnection)?;
            if conn.local_port() != local_port || conn.remote_port() != remote_port {
                return Err(StreamingManagerError::PortTupleMismatch {
                    expected_destination: conn.local_port(),
                    expected_source: conn.remote_port(),
                    actual_source: remote_port,
                    actual_destination: local_port,
                });
            }
        }
        let conn = self
            .connections
            .get(&connection_id)
            .ok_or(StreamingManagerError::UnknownConnection)?;
        let inbound_connection_snapshot = conn.clone_for_syn_response();
        let request = self.build_syn_response_packet(
            local_dest,
            remote,
            &inbound_connection_snapshot,
            local_port,
            remote_port,
            advertised_max_payload,
        )?;
        let remote_max = conn.remote_advertised_max_payload();
        let conn = self
            .connections
            .get_mut(&connection_id)
            .ok_or(StreamingManagerError::UnknownConnection)?;
        // Record our own advertisement so negotiation is
        // `min(local advertised, remote advertised)`.
        conn.set_local_advertised_max_payload(advertised_max_payload);
        // Negotiation is `min(local, remote)`; the connection records
        // the peer's advertised payload max from its SYN.
        let negotiated = remote_max.unwrap_or(DEFAULT_ADVERTISED_MAX_PAYLOAD);
        conn.transition_established(u32::from(negotiated), now_ms)
            .map_err(StreamingManagerError::Streaming)?;
        if let Some(bytes) = self.pending_syn_payloads.remove(&connection_id) {
            self.note_delivered_bytes(connection_id, bytes.len());
            self.pending_delivered.push_back(DeliveredApplicationBytes {
                connection_id,
                bytes,
            });
        }
        // Track the SYN response packet for retransmission until the
        // originator confirms with a non-SYN packet.
        let outbound = OutboundPacket {
            sequence: 0,
            payload_len: 0,
            sent_at_ms: now_ms,
            retransmit_count: 0,
            request: request.clone(),
            signed: true,
        };
        self.outbound_packets
            .entry(connection_id)
            .or_default()
            .insert(0, outbound);
        Ok(request)
    }

    fn handle_inbound_syn_response(
        &mut self,
        packet: &StreamingPacket,
        signature_location: Option<SignatureLocation>,
        wire_bytes: &[u8],
        from_destination_hash: &[u8; 32],
        now_ms: u64,
    ) -> Result<WirePacketObservation, StreamingManagerError> {
        // SYN response: packet.sendStreamId == our local_receive_stream_id.
        let connection_id = self
            .outbound_by_stream
            .get(&packet.send_stream_id)
            .copied()
            .ok_or(StreamingManagerError::UnknownConnection)?;

        validate_syn_response(packet)?;

        // Verify the responder's signature over the canonical
        // preimage against the FROM destination's signing key.
        let destination =
            packet
                .options
                .from_destination
                .clone()
                .ok_or(StreamingManagerError::Codec(
                    StreamingPacketError::SynMissingFrom,
                ))?;
        let location = signature_location.ok_or(StreamingManagerError::Codec(
            StreamingPacketError::SignatureMissing,
        ))?;
        let preimage = build_signature_preimage(wire_bytes, Some(location));
        let signature = packet
            .options
            .signature
            .clone()
            .ok_or(StreamingManagerError::Codec(
                StreamingPacketError::SignatureMissing,
            ))?;
        let signature_value = SignatureValue::new(destination.signing_key().key_type(), signature)
            .map_err(|_| {
                StreamingManagerError::Codec(StreamingPacketError::SignatureContextUnavailable)
            })?;
        verify_signature(destination.signing_key(), &preimage, &signature_value)
            .map_err(|_| StreamingManagerError::Codec(StreamingPacketError::SignatureInvalid))?;

        let signed_peer_hash = destination
            .hash()
            .map_err(StreamingManagerError::I2npCodec)?;
        let remote_max = packet.options.max_payload_size;
        let conn = self
            .connections
            .get_mut(&connection_id)
            .ok_or(StreamingManagerError::UnknownConnection)?;
        if signed_peer_hash.as_bytes() != from_destination_hash
            || conn.peer_destination_hash() != from_destination_hash
        {
            return Err(StreamingManagerError::PeerDestinationMismatch);
        }
        if let Some(max) = remote_max {
            conn.set_remote_advertised_max_payload(max);
        }
        // Peer receive stream id is the
        // `receiveStreamId` the SYN response supplied; set it on the
        // outbound connection before transitioning to Established.
        // Negotiated payload max is `min(local, remote)`.
        let negotiated = remote_max.unwrap_or(DEFAULT_ADVERTISED_MAX_PAYLOAD);
        conn.set_remote_stream_id(packet.receive_stream_id);
        conn.transition_established(u32::from(negotiated), now_ms)
            .map_err(StreamingManagerError::Streaming)?;
        // The originator SYN (sequence 0) is acknowledged by this
        // SYN response; drop its retransmit tracking so an
        // established connection never re-emits SYNs.
        if let Some(tracked) = self.outbound_packets.get_mut(&connection_id) {
            tracked.remove(&0);
        }

        Ok(WirePacketObservation {
            connection_id: Some(connection_id),
            flags: packet.flags.bits(),
            send_stream_id: packet.send_stream_id,
            receive_stream_id: packet.receive_stream_id,
            sequence: packet.sequence_num,
            ack_through: packet.ack_through,
            nack_count: packet.nacks.len(),
            payload_len: packet.payload.len(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_data_packet(
        &mut self,
        packet: &StreamingPacket,
        signature_location: Option<SignatureLocation>,
        wire_bytes: &[u8],
        from_destination_hash: &[u8; 32],
        connection_id: ConnectionId,
        now_ms: u64,
    ) -> Result<WirePacketObservation, StreamingManagerError> {
        // CLOSE and RESET require SIGNATURE_INCLUDED; FROM is not
        // required since 0.9.20 because verification uses the peer
        // signing key retained in connection state.
        if packet.flags.close() && !packet.flags.signature_included() {
            return Err(StreamingManagerError::Codec(
                StreamingPacketError::CloseMissingSignature,
            ));
        }
        if packet.flags.reset() && !packet.flags.signature_included() {
            return Err(StreamingManagerError::Codec(
                StreamingPacketError::ResetMissingSignature,
            ));
        }
        let connection = self
            .connections
            .get(&connection_id)
            .ok_or(StreamingManagerError::UnknownConnection)?;
        if connection.peer_destination_hash() != from_destination_hash {
            return Err(StreamingManagerError::PeerDestinationMismatch);
        }
        if connection.remote_stream_id() == 0
            || connection.remote_stream_id() != packet.receive_stream_id
        {
            return Err(StreamingManagerError::PeerStreamIdMismatch);
        }
        let peer_signing_key = connection.peer_signing_key().clone();

        // Verify any signed packet (CLOSE / RESET / signed data)
        // against the retained peer identity.
        if packet.flags.signature_included() {
            let expected = peer_signing_key
                .key_type()
                .signature_len()
                .ok_or(StreamingPacketError::SignatureContextUnavailable)?;
            let signature =
                packet
                    .options
                    .signature
                    .as_ref()
                    .ok_or(StreamingManagerError::Codec(
                        StreamingPacketError::SignatureMissing,
                    ))?;
            if signature.len() != expected {
                return Err(StreamingManagerError::Codec(
                    StreamingPacketError::SignatureLengthMismatch {
                        expected,
                        actual: signature.len(),
                    },
                ));
            }
            let location = signature_location.ok_or(StreamingManagerError::Codec(
                StreamingPacketError::SignatureMissing,
            ))?;
            let preimage = build_signature_preimage(wire_bytes, Some(location));
            let signature_value = SignatureValue::new(
                peer_signing_key.key_type(),
                signature.clone(),
            )
            .map_err(|_| {
                StreamingManagerError::Codec(StreamingPacketError::SignatureLengthMismatch {
                    expected,
                    actual: signature.len(),
                })
            })?;
            verify_signature(&peer_signing_key, &preimage, &signature_value).map_err(|_| {
                StreamingManagerError::Codec(StreamingPacketError::SignatureInvalid)
            })?;
        }

        // The inbound-buffer bound is evaluated before
        // the connection borrow so the acknowledgement contract stays
        // independent of it. The bound is a *drop* bound, never an
        // acknowledgement gate.
        let delivered_cap = self.delivered_cap_bytes();
        let undrained_bytes = self.pending_bytes_for(connection_id);

        let conn = self
            .connections
            .get_mut(&connection_id)
            .ok_or(StreamingManagerError::UnknownConnection)?;

        // Control flags first, then delivery.
        // A CLOSE received while Established moves the connection to
        // `ClosingRemote` (draining); a CLOSE received while the
        // local side already sent its own CLOSE (`ClosingLocal`)
        // completes the graceful close — the local side never marks
        // itself Closed merely because it queued a CLOSE.
        if packet.flags.close() {
            match conn.state() {
                ConnectionState::Established => {
                    let _ = conn.remote_close_received(now_ms);
                }
                ConnectionState::ClosingLocal => {
                    let _ = conn.close(now_ms);
                }
                _ => {}
            }
        }
        if packet.flags.reset() {
            let _ = conn.reset(now_ms);
        }

        // Acknowledgement information is present
        // whenever the packet semantics carry it. Numeric zero is a
        // valid cumulative ACK (it acknowledges sequence 0); only the
        // NO_ACK flag suppresses processing. The previous
        // "ackThrough == 0 means no ack" reading was wrong.
        let terminated = matches!(
            conn.state(),
            ConnectionState::Closed | ConnectionState::Reset
        );
        if !packet.flags.no_ack() && !terminated {
            let observation = conn.receive_ack(packet.ack_through, &packet.nacks, now_ms);
            let _ = observation;
            if let Some(tracked) = self.outbound_packets.get_mut(&connection_id) {
                // NACK-aware clearing: sequences the
                // receiver explicitly NACKed stay tracked so their
                // retransmission records survive; everything else at
                // or below ack_through is cleared.
                let nacked: std::collections::BTreeSet<u32> = packet
                    .nacks
                    .iter()
                    .copied()
                    .filter(|&sequence| sequence < packet.ack_through)
                    .collect();
                let covered: Vec<u32> = tracked
                    .range(..=packet.ack_through)
                    .map(|(&sequence, _)| sequence)
                    .filter(|sequence| !nacked.contains(sequence))
                    .collect();
                for sequence in covered {
                    tracked.remove(&sequence);
                }
            }
        }

        // Sequence 0 without SYNCHRONIZE is the
        // plain-ACK control form (or a hostile seq-0 data attempt).
        // It never enters the application receive window: no
        // delivery, no reorder buffering, no delivered-count advance,
        // and no new pending ACK (an ACK-only packet must not cause
        // an ACK-of-ACK loop).
        let plain_ack_form = packet.sequence_num == 0 && !packet.flags.synchronize();
        let mut decision_opt = None;
        // An in-order payload that would push the
        // connection's inbound buffer past its cap is **dropped**
        // rather than admitted, and the peer is choked. The packet is
        // not admitted to the receive window, so the acknowledgement
        // ceiling does not advance and the peer will retransmit once
        // the application drains — exactly the reference behaviour
        // (i2pd deletes the overflow packet and still calls
        // `SendQuickAck()`, `libi2pd/Streaming.cpp:256-269`; I2P Java
        // drops it and calls `ackImmediately()`,
        // `.../impl/ConnectionPacketHandler.java:145-161`).
        //
        // Out-of-order packets are unaffected: they enter the bounded
        // reorder buffer, which carries its own bound.
        let mut dropped_over_cap = false;
        if !terminated && !plain_ack_form {
            let would_deliver_in_order = packet.sequence_num == conn.recv_window().next_expected();
            let inbound_full = undrained_bytes.saturating_add(packet.payload.len()) > delivered_cap;
            if would_deliver_in_order && inbound_full {
                dropped_over_cap = true;
            } else {
                let payload = packet.payload.clone();
                let decision = conn
                    .receive_packet(packet.sequence_num, payload, now_ms)
                    .map_err(StreamingManagerError::Streaming)?;
                decision_opt = Some(decision);
            }
        }

        let state = conn.state();
        // Newly received data — delivered in order
        // OR accepted into the reorder buffer — schedules (or keeps)
        // one coalescing standalone ACK per connection with a bounded
        // deadline, so reorder feedback reaches the peer without
        // waiting for reverse application traffic. Window-overflow
        // drops do not extend any deadline; a terminated connection
        // never retains a pending standalone ACK.
        //
        // Duplicates DO schedule an immediate coalesced
        // ACK. The previous "duplicates never re-arm" rule stranded
        // the sender's window permanently after a single standalone-
        // ACK loss (retransmits were deduplicated silently with no
        // ACK ever returning). Coalescing through the single pending
        // deadline per connection keeps this bounded, and ACK-only
        // packets still never schedule ACKs (see `plain_ack_form`),
        // so no ACK-of-ACK loop is possible.
        let received_new_data = matches!(
            decision_opt,
            Some(crate::streaming::recv_window::RecvWindowDecision::Delivered { .. })
                | Some(crate::streaming::recv_window::RecvWindowDecision::Buffered { .. })
        );
        let received_duplicate = matches!(
            decision_opt,
            Some(crate::streaming::recv_window::RecvWindowDecision::Duplicate { .. })
        );
        let connection_active = !matches!(
            state,
            ConnectionState::ClosingLocal
                | ConnectionState::ClosingRemote
                | ConnectionState::Closed
                | ConnectionState::Reset
        );
        let delay_requested_now =
            received_new_data && connection_active && packet.options.delay_requested == Some(0);
        let _ = conn;

        // Data-phase attribution: the arriving packet's
        // application payload was admitted by the receive window
        // (in-order delivery or reorder-buffer admission; duplicates,
        // plain ACKs, and terminated connections admit nothing).
        // Counts wire payload bytes exactly once per admission, so
        // the lane can split "payload arrived" from "only control
        // arrived" without touching payload material.
        if received_new_data {
            // The **manager-arrival** stage. The packet
            // reached the application receive window as new data.
            self.note_data_arrived();
            self.note_data_payload_admitted(packet.payload.len() as u64);
        }

        if terminated {
            self.pending_acks.remove(&connection_id);
        }

        if received_duplicate && connection_active && !terminated {
            // A duplicate re-arms the acknowledgement, so
            // it counts as a produced acknowledgement too.
            self.note_ack_generated();
            self.pending_acks
                .entry(connection_id)
                .and_modify(|deadline| *deadline = (*deadline).min(now_ms))
                .or_insert(now_ms);
        }

        // The dropped-payload path asserts the choke and
        // still acknowledges. The reference implementations send an
        // acknowledgement when they drop an overflow packet; neither
        // withholds one because the local application has not drained.
        // i2pd calls `SendQuickAck()` on the drop path
        // (`libi2pd/Streaming.cpp:256-269`); I2P Java calls
        // `ackImmediately()` (`.../impl/ConnectionPacketHandler.java:145-161`).
        if dropped_over_cap && connection_active && !terminated {
            self.choking_connections.insert(connection_id);
            if !self.pending_acks.contains_key(&connection_id)
                && let Some(request) = self.build_simple_ack_request(connection_id)
            {
                self.outbound_queue.push_back(request);
                self.note_ack_generated_after_drop();
            }
        }

        if received_new_data && connection_active {
            // An explicit zero-delay request from the peer is honored
            // immediately (specification: delay value 0 requests an
            // immediate ack); otherwise the reference default delayed-
            // ACK deadline applies.
            //
            // The acknowledgement is a function of
            // transport state, never of local application drain. The
            // Condition that suppressed an immediate
            // request while the connection held more undrained bytes
            // than its cap is removed: the reference implementations
            // acknowledge on receipt even when their inbound buffer is
            // full (i2pd still calls `SendQuickAck()` when it drops an
            // overflow packet, `libi2pd/Streaming.cpp:256-269`; I2P
            // Java calls `ackImmediately()`, `.../impl/
            // ConnectionPacketHandler.java:145-161`). The bound itself
            // is preserved by dropping the overflowing payload and
            // choking the peer, never by withholding the
            // acknowledgement.
            if delay_requested_now {
                // The acknowledgement was **produced**
                // (armed) in response to the received DATA.
                self.note_ack_generated();
                let request = self.build_simple_ack_request(connection_id);
                if let Some(request) = request {
                    self.outbound_queue.push_back(request);
                }
            } else {
                let deadline = if delay_requested_now {
                    now_ms
                } else {
                    now_ms.saturating_add(self.config.delayed_ack_ms)
                };
                // The acknowledgement was **produced**
                // (armed) in response to the received DATA. The peer
                // is now owed an acknowledgement; whether it becomes a
                // packet is the next stage.
                self.note_ack_generated();
                self.pending_acks
                    .entry(connection_id)
                    .and_modify(|current| *current = (*current).min(deadline))
                    .or_insert(deadline);
            }
        }

        // Surface in-order delivered payloads (including reorder
        // buffer drains) so the adapter observes the original byte
        // order.
        if let Some(crate::streaming::recv_window::RecvWindowDecision::Delivered {
            delivered,
            ..
        }) = decision_opt
        {
            let mut bytes = Vec::new();
            for entry in delivered {
                bytes.extend_from_slice(&entry.payload);
            }
            self.note_delivered_bytes(connection_id, bytes.len());
            self.pending_delivered.push_back(DeliveredApplicationBytes {
                connection_id,
                bytes,
            });
        }

        let observation = WirePacketObservation {
            connection_id: Some(connection_id),
            flags: packet.flags.bits(),
            send_stream_id: packet.send_stream_id,
            receive_stream_id: packet.receive_stream_id,
            sequence: packet.sequence_num,
            ack_through: packet.ack_through,
            nack_count: packet.nacks.len(),
            payload_len: packet.payload.len(),
        };

        Ok(observation)
    }

    /// Sends application data over an established connection. Returns
    /// the [`TransportSendRequest`] carrying the serialized data packet
    /// ready for the runtime to dispatch.
    ///
    /// The connection owns its I2P port tuple after
    /// the handshake completes. The `local_port` / `remote_port`
    /// parameters are therefore treated only as **assertions** — if
    /// they do not match the connection-stored tuple, the call fails
    /// closed with [`StreamingManagerError::PortTupleMismatch`] before
    /// any sequence is allocated, send-window state is touched, or
    /// outbound queue state mutates. The wire ClientPayload ports
    /// always come from the stored connection.
    ///
    /// Oversized writes are rejected **before**
    /// sequence allocation, send-window mutation, retransmit
    /// tracking, or outbound queue mutation. A rejected write
    /// therefore consumes no sequence and creates no state.
    #[allow(clippy::too_many_arguments, unused_variables)]
    pub fn send_data(
        &mut self,
        connection_id: ConnectionId,
        local_dest: &DestinationIdentity,
        remote: &RemoteDestination,
        local_port: u16,
        remote_port: u16,
        payload: &[u8],
        now_ms: u64,
    ) -> Result<TransportSendRequest, StreamingManagerError> {
        // 1. Look up the connection (no state mutation yet).
        let conn = self
            .connections
            .get(&connection_id)
            .ok_or(StreamingManagerError::UnknownConnection)?;

        // 2. Validate state.
        if conn.state() != ConnectionState::Established {
            return Err(StreamingManagerError::InvalidConnectionState);
        }

        // 3. Validate caller port assertion against the
        //    connection-stored tuple. A mismatch is a typed error
        //    and never reaches state mutation.
        if conn.local_port() != local_port || conn.remote_port() != remote_port {
            return Err(StreamingManagerError::PortTupleMismatch {
                expected_destination: conn.local_port(),
                expected_source: conn.remote_port(),
                actual_source: remote_port,
                actual_destination: local_port,
            });
        }

        // 4. Validate payload size against the negotiated maximum
        //    **before** sequence allocation.
        let max_payload = conn.max_payload_size() as usize;
        if payload.len() > max_payload {
            return Err(StreamingManagerError::Streaming(
                StreamingError::PayloadTooLarge {
                    actual: payload.len(),
                    maximum: max_payload,
                },
            ));
        }

        // 5. Validate send-window capacity. The
        //    window state is still untouched here; only the next
        //    `enqueue_send` will mutate it on success.
        if conn.send_window().evaluate(payload.len()) == SendWindowDecision::Backpressure {
            return Err(StreamingManagerError::Streaming(
                StreamingError::SendWindowFull,
            ));
        }

        // Snapshot every piece of connection-owned state the
        // encoding step will need. The connection's outbound
        // identifiers and ports are owned by the connection
        // record; the caller-supplied ports were validated above
        // and are no longer consulted.
        let planned_sequence = conn.send_window().next_sequence();
        let local_receive_stream_id = conn.local_stream_id();
        let peer_receive_stream_id = conn.remote_stream_id();
        let (ack_through, ack_nacks) = conn.recv_window().ack_view();
        let wire_local_port = conn.local_port();
        let wire_remote_port = conn.remote_port();
        let _ = conn;

        // ---- Phase 2: build every fallible wire artifact ----------------------
        // The data packet uses our peer receive stream id as
        // `sendStreamId` and our local receive stream id as
        // `receiveStreamId`. Every data packet piggybacks this
        // side's current acknowledgement state (`ackThrough` =
        // highest received sequence, plus any bounded
        // missing-sequence NACKs).
        //
        // The piggyback is never suppressed. Withholding it with
        // `FLAG_NO_ACK` while the connection held
        // more undrained bytes than its cap, which coupled the
        // acknowledgement to local application drain and diverged
        // from the reference contract. A conforming peer does not
        // depend on the acknowledgement being withheld, and the
        // reference implementations never withhold it. The bound is
        // preserved by the drop-and-choke path on the receive side.
        //
        // A congested connection's peer is choked with
        // the reference's `DELAY_REQUESTED` vocabulary on this packet
        // instead of the piggybacked acknowledgement being withheld.
        let (flags, option_bytes) = self.build_choke_option(connection_id);
        // The **ACK-generated** stage, and its negative
        // control. A data packet always piggybacks the real
        // acknowledgement view; it must never carry `NO_ACK`.
        if ack_through > 0 || !ack_nacks.is_empty() {
            self.note_ack_transmitted();
        }
        if flags.bits() & FLAG_NO_ACK != 0 {
            self.note_no_ack_emitted();
        }
        let builder = StreamingPacketBuilder {
            send_stream_id: peer_receive_stream_id,
            receive_stream_id: local_receive_stream_id,
            sequence_num: planned_sequence,
            ack_through,
            nacks: ack_nacks,
            resend_delay: 0,
            flags,
            option_bytes,
            payload: payload.to_vec(),
        };
        let wire_bytes = encode_streaming_packet(&builder, StreamingSendLimit::default())
            .map_err(StreamingManagerError::Codec)?;

        let envelope = ClientPayload {
            protocol: i2pr_proto::streaming::STREAMING_PROTOCOL_NUMBER,
            source_port: wire_local_port,
            destination_port: wire_remote_port,
            payload: wire_bytes,
        };
        let application_bytes =
            encode_client_payload(&envelope).map_err(StreamingManagerError::OutboundEnvelope)?;

        let request = TransportSendRequest {
            destination_hash: remote.destination_hash,
            source_port: wire_local_port,
            destination_port: wire_remote_port,
            application_payload: application_bytes,
            sequence: planned_sequence,
            send_stream_id: peer_receive_stream_id,
            receive_stream_id: local_receive_stream_id,
            kind: OutboundPacketKind::Data,
        };
        // The choke has now been carried on a successfully encoded
        // packet; release it so the peer is not choked again until the
        // next overflow.
        self.release_choke(connection_id);

        // ---- Phase 3: protocol-state commit (single fallible mutation) --------
        // Every commit point below must be infallible or have an
        // explicit rollback. The first commit is `enqueue_send`;
        // every subsequent step is therefore infallible. The
        // sequence the window assigns must equal `planned_sequence`;
        // any divergence is a programming error.
        let conn = self
            .connections
            .get_mut(&connection_id)
            .ok_or(StreamingManagerError::UnknownConnection)?;
        let sequence = conn
            .enqueue_send(payload.len(), now_ms)
            .map_err(StreamingManagerError::Streaming)?;
        assert_eq!(
            sequence, planned_sequence,
            "send_window must assign the planned sequence on commit"
        );

        let outbound = OutboundPacket {
            sequence,
            payload_len: payload.len(),
            sent_at_ms: now_ms,
            retransmit_count: 0,
            request: request.clone(),
            signed: false,
        };
        self.outbound_packets
            .entry(connection_id)
            .or_default()
            .insert(sequence, outbound);
        self.outbound_queue.push_back(request.clone());
        // The piggybacked acknowledgement state always satisfies any
        // pending standalone ACK. The former exception — a `NO_ACK`
        // packet under drain gating left the deadline in place — is
        // gone with the gate itself.
        self.pending_acks.remove(&connection_id);

        let _ = local_dest;
        let _ = remote;
        Ok(request)
    }

    /// Builds and queues a signed CLOSE packet for the given
    /// connection. CLOSE carries `CLOSE_FLAGS`
    /// (`0x000A`, CLOSE | SIGNATURE_INCLUDED) with the raw signature
    /// as the final option field; FROM is not included.
    ///
    /// Graceful-close policy: calling this from
    /// `Established` begins the local close (`ClosingLocal`) and the
    /// side stays there until the peer's CLOSE response arrives over
    /// the reverse destination path. Calling this from
    /// `ClosingRemote` (a close already received from the peer)
    /// emits the required CLOSE response and completes the local
    /// half of the shutdown.
    ///
    /// The connection owns its I2P port tuple. The
    /// `local_port` / `remote_port` parameters are asserted against
    /// the stored tuple; mismatches fail closed before any state
    /// transition. The same guard extends to CLOSE
    /// and RESET so neither can be redirected by caller-supplied
    /// ports.
    pub fn send_close(
        &mut self,
        connection_id: ConnectionId,
        local_dest: &DestinationIdentity,
        remote: &RemoteDestination,
        local_port: u16,
        remote_port: u16,
        now_ms: u64,
    ) -> Result<TransportSendRequest, StreamingManagerError> {
        // ---- Phase 1: immutable validation ------------------------------------
        // Validate the port assertion and the pre-state-transition state
        // before any mutation. A mismatched port tuple, or an invalid
        // starting state, returns a typed error without touching the
        // connection.
        let (local_receive_stream_id, peer_receive_stream_id, was_closing_remote) = {
            let conn = self
                .connections
                .get(&connection_id)
                .ok_or(StreamingManagerError::UnknownConnection)?;
            if conn.local_port() != local_port || conn.remote_port() != remote_port {
                return Err(StreamingManagerError::PortTupleMismatch {
                    expected_destination: conn.local_port(),
                    expected_source: conn.remote_port(),
                    actual_source: remote_port,
                    actual_destination: local_port,
                });
            }
            match conn.state() {
                ConnectionState::Established | ConnectionState::ClosingRemote => {}
                other => {
                    return Err(StreamingManagerError::Streaming(
                        StreamingError::InvalidStateTransition {
                            from: other.label(),
                            to: "ClosingLocal",
                        },
                    ));
                }
            }
            (
                conn.local_stream_id(),
                conn.remote_stream_id(),
                conn.state() == ConnectionState::ClosingRemote,
            )
        };

        // Snapshot everything needed to build the CLOSE request.
        let conn_snapshot = self
            .connections
            .get(&connection_id)
            .ok_or(StreamingManagerError::UnknownConnection)?;
        // CLOSE is an ordinary message in the stream
        // sequence space (only plain ACKs and retransmissions are
        // exempt), so it allocates the next sequence number.
        let sequence_num = conn_snapshot.send_window().next_sequence();
        let (ack_through, ack_nacks) = conn_snapshot.recv_window().ack_view();
        let wire_local_port = conn_snapshot.local_port();
        let wire_remote_port = conn_snapshot.remote_port();
        let _ = conn_snapshot;

        // ---- Phase 2: build the signed CLOSE request (fallible) ---------------
        let options = StreamingOptions {
            delay_requested: None,
            from_destination: None,
            max_payload_size: None,
            signature: None,
        };
        let request = self.build_signed_packet(
            local_dest,
            remote,
            peer_receive_stream_id,
            local_receive_stream_id,
            sequence_num,
            ack_through,
            CLOSE_FLAGS,
            &options,
            ack_nacks,
            wire_local_port,
            wire_remote_port,
            &[],
            OutboundPacketKind::Close,
        )?;

        // ---- Phase 3: protocol-state commit (infallible after build) -----------
        // Begin the close transition only after the wire request has
        // been built and signed. A failure to build leaves the
        // connection in its prior state.
        let conn = self
            .connections
            .get_mut(&connection_id)
            .ok_or(StreamingManagerError::UnknownConnection)?;
        if conn.state() == ConnectionState::Established {
            conn.begin_close(now_ms)
                .map_err(StreamingManagerError::Streaming)?;
        }

        // A CLOSE emitted from `ClosingRemote` answers the peer's
        // CLOSE; once our own CLOSE is on the wire this side's half
        // of the shutdown is complete.
        if was_closing_remote {
            let _ = conn.close(now_ms);
        }

        let outbound = OutboundPacket {
            sequence: sequence_num,
            payload_len: 0,
            sent_at_ms: now_ms,
            retransmit_count: 0,
            request: request.clone(),
            signed: true,
        };
        self.outbound_packets
            .entry(connection_id)
            .or_default()
            .insert(sequence_num, outbound);
        self.outbound_queue.push_back(request.clone());
        self.pending_acks.remove(&connection_id);

        Ok(request)
    }

    /// Builds and queues a signed RESET packet. RESET
    /// carries `RESET_FLAGS` (`0x000C`, RESET | SIGNATURE_INCLUDED)
    /// with the raw signature as the final option field; FROM is not
    /// required since 0.9.20.
    ///
    /// The caller-supplied ports are asserted
    /// against the stored tuple before the state transition. A
    /// mismatch fails closed without touching the connection.
    pub fn send_reset(
        &mut self,
        connection_id: ConnectionId,
        local_dest: &DestinationIdentity,
        remote: &RemoteDestination,
        local_port: u16,
        remote_port: u16,
        now_ms: u64,
    ) -> Result<TransportSendRequest, StreamingManagerError> {
        // ---- Phase 1: immutable validation ------------------------------------
        // Validate the port assertion before any state mutation. A
        // mismatched port tuple returns a typed error without
        // touching the connection.
        let (local_receive_stream_id, peer_receive_stream_id, ack_through, ack_nacks) = {
            let conn = self
                .connections
                .get(&connection_id)
                .ok_or(StreamingManagerError::UnknownConnection)?;
            if conn.local_port() != local_port || conn.remote_port() != remote_port {
                return Err(StreamingManagerError::PortTupleMismatch {
                    expected_destination: conn.local_port(),
                    expected_source: conn.remote_port(),
                    actual_source: remote_port,
                    actual_destination: local_port,
                });
            }
            let (ack_through, ack_nacks) = conn.recv_window().ack_view();
            (
                conn.local_stream_id(),
                conn.remote_stream_id(),
                ack_through,
                ack_nacks,
            )
        };

        // ---- Phase 2: build the signed RESET request (fallible) ---------------
        let options = StreamingOptions {
            delay_requested: None,
            from_destination: None,
            max_payload_size: None,
            signature: None,
        };
        let request = self.build_signed_packet(
            local_dest,
            remote,
            peer_receive_stream_id,
            local_receive_stream_id,
            0,
            ack_through,
            RESET_FLAGS,
            &options,
            ack_nacks,
            local_port,
            remote_port,
            &[],
            OutboundPacketKind::Reset,
        )?;

        // ---- Phase 3: protocol-state commit (infallible after build) -----------
        // Reset the connection only after the wire request has been
        // built and signed. A failure to build leaves the connection
        // in its prior state.
        let conn = self
            .connections
            .get_mut(&connection_id)
            .ok_or(StreamingManagerError::UnknownConnection)?;
        conn.reset(now_ms)
            .map_err(StreamingManagerError::Streaming)?;

        // A reset connection never retains a pending
        // standalone ACK, and the RESET carries the final cumulative
        // acknowledgement state.
        self.pending_acks.remove(&connection_id);

        self.outbound_queue.push_back(request.clone());

        Ok(request)
    }

    /// Builds one unsigned plain-ACK request for the connection's
    /// current acknowledgement state. The packet
    /// follows the reference simple-ACK form: sequence number 0,
    /// SYNCHRONIZE clear, no payload, valid cumulative `ackThrough`
    /// and bounded NACK fields. Per the Streaming specification a
    /// plain ACK "should not be ACKed", so receiving it never
    /// schedules another acknowledgement — no ACK-of-ACK loop.
    ///
    /// Returns `None` when the connection vanished between the
    /// deadline scan and this build.
    /// Builds the outbound flag set and option region for a packet
    /// that may carry a congestion choke.
    ///
    /// While a connection's inbound buffer is full the peer is choked
    /// with the reference's own vocabulary — the `DELAY_REQUESTED`
    /// flag plus the `DELAY_CHOKE` value — instead of the
    /// acknowledgement being withheld. The choke rides on the next
    /// outbound packet for that connection and is then released,
    /// exactly as i2pd carries `m_IsChoking3` on its next
    /// `SendQuickAck` (`libi2pd/Streaming.cpp:256-269`, `:1265-1292`)
    /// and I2P Java carries `_isChoking` on its next outbound packet
    /// (`.../impl/Connection.java:396-400`).
    fn build_choke_option(&self, connection_id: ConnectionId) -> (StreamingFlags, Vec<u8>) {
        if self.choking_connections.contains(&connection_id) {
            (
                StreamingFlags::new(FLAG_DELAY_REQUESTED).expect("delay-requested flags"),
                DELAY_CHOKE.to_be_bytes().to_vec(),
            )
        } else {
            (StreamingFlags::new(0).expect("empty flags"), Vec::new())
        }
    }

    /// Releases a pending choke after the packet that carried it was
    /// built.
    fn release_choke(&mut self, connection_id: ConnectionId) {
        self.choking_connections.remove(&connection_id);
    }

    fn build_simple_ack_request(
        &mut self,
        connection_id: ConnectionId,
    ) -> Option<TransportSendRequest> {
        let (flags, option_bytes) = self.build_choke_option(connection_id);
        // The **ACK-transmitted** stage, and its
        // negative control. A standalone ACK must never carry
        // `NO_ACK`.
        self.note_ack_transmitted();
        if flags.bits() & FLAG_NO_ACK != 0 {
            self.note_no_ack_emitted();
        }
        let conn = self.connections.get(&connection_id)?;
        let (ack_through, nacks) = conn.recv_window().ack_view();
        let builder = StreamingPacketBuilder {
            send_stream_id: conn.remote_stream_id(),
            receive_stream_id: conn.local_stream_id(),
            sequence_num: 0,
            ack_through,
            nacks,
            resend_delay: 0,
            flags,
            option_bytes,
            payload: Vec::new(),
        };
        let wire_bytes = encode_streaming_packet(&builder, StreamingSendLimit::default()).ok()?;
        let envelope = ClientPayload {
            protocol: i2pr_proto::streaming::STREAMING_PROTOCOL_NUMBER,
            source_port: conn.local_port(),
            destination_port: conn.remote_port(),
            payload: wire_bytes,
        };
        let application_bytes = encode_client_payload(&envelope)
            .map_err(StreamingManagerError::OutboundEnvelope)
            .ok()?;
        let request = TransportSendRequest {
            destination_hash: *conn.peer_destination_hash(),
            source_port: conn.local_port(),
            destination_port: conn.remote_port(),
            application_payload: application_bytes,
            sequence: 0,
            send_stream_id: conn.remote_stream_id(),
            receive_stream_id: conn.local_stream_id(),
            kind: OutboundPacketKind::Ack,
        };
        // The choke has now been carried; release it so the peer is not
        // choked again until the next overflow.
        self.release_choke(connection_id);
        Some(request)
    }

    /// Emits every due standalone delayed ACK. The
    /// caller polls with the current monotonic clock exactly as it
    /// polls [`Self::poll_retransmits`]; nothing here allocates a
    /// timer, task, or socket. Before any deadline the poll returns
    /// an empty vector; after a deadline each eligible connection
    /// emits at most one coalesced plain-ACK request, so the output
    /// is bounded by the pending-ACK (connection) count. Terminated
    /// or vanished connections are pruned without emitting.
    ///
    /// A connection holding more undrained bytes than
    /// its cap is **not** skipped. Snoozing its deadline
    /// instead of emitting, which coupled the acknowledgement to
    /// local application drain; the reference contract acknowledges on
    /// transport state regardless of the local buffer. The bound is
    /// preserved on the receive side by dropping the overflowing
    /// payload and choking the peer.
    pub fn poll_acks(&mut self, now_ms: u64) -> Vec<TransportSendRequest> {
        let mut out = Vec::new();
        while let Some((&connection_id, _)) = self
            .pending_acks
            .iter()
            .find(|(_, deadline)| **deadline <= now_ms)
        {
            self.pending_acks.remove(&connection_id);
            let emit = self.connections.get(&connection_id).is_some_and(|conn| {
                !matches!(
                    conn.state(),
                    ConnectionState::ClosingLocal
                        | ConnectionState::ClosingRemote
                        | ConnectionState::Closed
                        | ConnectionState::Reset
                )
            });
            if !emit {
                continue;
            }
            if let Some(request) = self.build_simple_ack_request(connection_id) {
                self.outbound_queue.push_back(request.clone());
                out.push(request);
            }
        }
        out
    }

    /// Returns the number of connections with a pending standalone
    /// ACK.
    pub fn pending_ack_count(&self) -> usize {
        self.pending_acks.len()
    }

    /// Binds another live lease from `lease_set2` after the outbound
    /// tunnel carrying `connection_id` was lost, and re-queues every
    /// still-tracked unacknowledged packet. One replacement per call.
    pub fn rebind_dropped_lease(
        &mut self,
        connection_id: ConnectionId,
        lease_set2: &LeaseSet2,
        policy: &LeaseSelectionPolicy,
        failed_tunnel_id: u32,
        now_seconds: u32,
        now_ms: u64,
    ) -> Result<RebindDroppedLeaseOutcome, StreamingManagerError> {
        let conn = self
            .connections
            .get(&connection_id)
            .ok_or(StreamingManagerError::UnknownConnection)?;
        if matches!(
            conn.state(),
            ConnectionState::ClosingLocal
                | ConnectionState::ClosingRemote
                | ConnectionState::Closed
                | ConnectionState::Reset
        ) {
            return Err(StreamingManagerError::InvalidConnectionState);
        }
        let tracked = self.outbound_packets.get(&connection_id);
        let Some(tracked) = tracked else {
            return Ok(RebindDroppedLeaseOutcome::NothingOutstanding);
        };
        if tracked.is_empty() {
            return Ok(RebindDroppedLeaseOutcome::NothingOutstanding);
        }
        let replacements_used = self
            .lease_replacements_used
            .get(&connection_id)
            .copied()
            .unwrap_or(0);
        if replacements_used >= MAX_STREAM_LEASE_REPLACEMENTS {
            return Err(StreamingManagerError::LeaseReplacementsExhausted);
        }
        let selected = LeaseSelector::new()
            .select_lowest_excluding(lease_set2, policy, now_seconds, failed_tunnel_id)
            .map_err(|error| match error {
                LeaseSelectionError::NoUsableLeases
                | LeaseSelectionError::ZeroTunnelId
                | LeaseSelectionError::DestinationMismatch => {
                    StreamingManagerError::NoAlternateLease
                }
            })?;
        self.lease_replacements_used
            .insert(connection_id, replacements_used.saturating_add(1));
        let sequences: Vec<u32> = tracked.keys().copied().collect();
        let mut resend_count = 0_usize;
        if let Some(tracked_mut) = self.outbound_packets.get_mut(&connection_id) {
            for sequence in sequences {
                let Some(packet) = tracked_mut.get_mut(&sequence) else {
                    continue;
                };
                packet.retransmit_count = 0;
                packet.sent_at_ms = now_ms;
                self.outbound_queue.push_back(packet.request.clone());
                resend_count = resend_count.saturating_add(1);
            }
        }
        Ok(RebindDroppedLeaseOutcome::Rebound {
            selected_lease: selected,
            resend_count,
        })
    }

    /// Re-emits every tracked outbound packet whose retransmission
    /// deadline has expired. The integrated-path
    /// retransmission contract: the retransmitted request carries the
    /// exact original client-payload bytes (no re-encoding, no
    /// re-signing) so it traverses the gzip -> ECIES -> outbound
    /// tunnel pipeline again and the receiver's Streaming sequence
    /// dedup delivers the application bytes exactly once.
    ///
    /// The per-attempt window is the connection's current RTO;
    /// attempts beyond the configured maximum drop the tracking entry
    /// instead of retrying forever.
    pub fn poll_retransmits(&mut self, now_ms: u64) -> Vec<TransportSendRequest> {
        let mut out = Vec::new();
        let ids: Vec<ConnectionId> = self.outbound_packets.keys().copied().collect();
        for id in ids {
            let Some(rto_ms) = self
                .connections
                .get(&id)
                .map(|conn| conn.retransmit().current_rto_ms())
            else {
                continue;
            };
            let max_attempts = u32::from(self.config.max_retransmit_count);
            let Some(tracked) = self.outbound_packets.get_mut(&id) else {
                continue;
            };
            let sequences: Vec<u32> = tracked.keys().copied().collect();
            for sequence in sequences {
                let Some(packet) = tracked.get_mut(&sequence) else {
                    continue;
                };
                if now_ms.saturating_sub(packet.sent_at_ms) < rto_ms {
                    continue;
                }
                if packet.retransmit_count >= max_attempts {
                    tracked.remove(&sequence);
                    continue;
                }
                packet.retransmit_count = packet.retransmit_count.saturating_add(1);
                packet.sent_at_ms = now_ms;
                if let Some(conn) = self.connections.get_mut(&id) {
                    conn.send_window_mut().mark_retransmitted(sequence, now_ms);
                }
                self.outbound_queue.push_back(packet.request.clone());
                out.push(packet.request.clone());
            }
        }
        out
    }

    /// Drains the in-order application bytes delivered by processed
    /// inbound packets (after a reorder the receiver
    /// observes the original byte order through this drain).
    pub fn drain_delivered(&mut self) -> Vec<DeliveredApplicationBytes> {
        let drained: Vec<DeliveredApplicationBytes> = self.pending_delivered.drain(..).collect();
        for delivered in &drained {
            self.forget_delivered_bytes(delivered.connection_id, delivered.bytes.len());
        }
        drained
    }

    /// Drains only the queued application bytes owned by
    /// `connection_id`, retaining every other connection's bytes in
    /// arrival order. Sibling-stream isolation requires
    /// this: each raw pump drains the manager its bridge shares with
    /// sibling streams, and a shared whole-queue drain would
    /// silently discard bytes owned by another live stream (the
    /// sender already received their ACKs, so nothing would ever
    /// retransmit them).
    pub fn drain_delivered_for(
        &mut self,
        connection_id: ConnectionId,
    ) -> Vec<DeliveredApplicationBytes> {
        let mut owned = Vec::new();
        let mut retained = VecDeque::with_capacity(self.pending_delivered.len());
        for delivered in self.pending_delivered.drain(..) {
            if delivered.connection_id == connection_id {
                owned.push(delivered);
            } else {
                retained.push_back(delivered);
            }
        }
        self.pending_delivered = retained;
        for delivered in &owned {
            self.forget_delivered_bytes(connection_id, delivered.bytes.len());
        }
        owned
    }

    /// Returns the number of queued delivered-application-byte units
    /// awaiting the raw pump drain. Read-only non-secret diagnostic
    /// for slow-peer boundedness evidence.
    pub fn pending_delivered_len(&self) -> usize {
        self.pending_delivered.len()
    }

    /// Returns the total queued delivered-application bytes awaiting
    /// the raw pump drain. Read-only non-secret diagnostic that backs the
    /// slow-peer boundedness evidence.
    pub fn pending_delivered_bytes(&self) -> usize {
        self.pending_delivered
            .iter()
            .map(|delivered| delivered.bytes.len())
            .sum()
    }

    /// Returns the number of tracked retransmission records across
    /// every connection.
    pub fn tracked_retransmit_count(&self) -> usize {
        self.outbound_packets.values().map(BTreeMap::len).sum()
    }

    /// Returns the connection ID matching the local receive stream id
    /// (the id we use as `sendStreamId` for outbound packets and the
    /// id the peer uses to address us).
    pub fn lookup_outbound(&self, local_receive_stream_id: u32) -> Option<ConnectionId> {
        self.outbound_by_stream
            .get(&local_receive_stream_id)
            .copied()
    }

    /// Returns the connection ID matching the local receive stream id
    /// (the id the peer uses as `sendStreamId` to address us).
    pub fn lookup_inbound(&self, local_receive_stream_id: u32) -> Option<ConnectionId> {
        self.inbound_by_stream
            .get(&local_receive_stream_id)
            .copied()
    }

    /// Returns a reference to a connection.
    pub fn get_connection(&self, id: ConnectionId) -> Option<&StreamingConnection> {
        self.connections.get(&id)
    }

    /// Returns a mutable reference to a connection.
    pub fn get_connection_mut(&mut self, id: ConnectionId) -> Option<&mut StreamingConnection> {
        self.connections.get_mut(&id)
    }

    /// Iterates over active connections for runtime supervision and
    /// diagnostics without exposing the manager's backing table.
    pub fn iter_connections(&self) -> impl Iterator<Item = &StreamingConnection> {
        self.connections.values()
    }

    /// Drops a connection from the table.
    pub fn remove_connection(&mut self, id: ConnectionId) -> Option<StreamingConnection> {
        let removed = self.connections.remove(&id);
        self.pending_syn_payloads.remove(&id);
        if let Some(conn) = &removed {
            match conn.direction() {
                StreamDirection::Outbound => {
                    self.outbound_by_stream.remove(&conn.local_stream_id());
                }
                StreamDirection::Inbound => {
                    self.inbound_by_stream.remove(&conn.local_stream_id());
                }
            }
        }
        self.outbound_packets.remove(&id);
        self.lease_replacements_used.remove(&id);
        // Closed/reset/removed connections never leak
        // pending ACK state. A removed connection can
        // never drain again, so its undrained byte accounting is
        // purged with it rather than lingering in the map.
        self.pending_acks.remove(&id);
        self.pending_bytes_by_connection.remove(&id);
        // A removed connection can never carry the
        // choke, so its choke state is purged with it.
        self.choking_connections.remove(&id);
        self.pending_delivered
            .retain(|delivered| delivered.connection_id != id);
        removed
    }

    /// Returns the listener backlog for a given port.
    pub fn listener_backlog(&self, port: u16) -> usize {
        self.listeners.get(&port).map(|q| q.len()).unwrap_or(0)
    }

    /// Returns whether a backlogged connection is too old to hand
    /// to an acceptor. A queue entry whose connection
    /// is missing is also stale: `remove_connection` never leaves
    /// live ids behind, so a dangling id can never become
    /// acceptable later. Future-dated entries (clock skew between
    /// caller domains) are never stale.
    fn backlog_entry_stale(&self, id: ConnectionId, now_ms: u64) -> bool {
        let Some(connection) = self.connections.get(&id) else {
            return true;
        };
        now_ms.saturating_sub(connection.created_at_ms())
            > self.config.max_listener_backlog_entry_age_ms
    }

    /// Removes one backlogged connection from every table it could
    /// inhabit and counts the eviction. The queue entry
    /// itself is removed by the caller.
    fn evict_backlogged_connection(&mut self, id: ConnectionId) {
        let _ = self.remove_connection(id);
        self.backlog_evicted = self.backlog_evicted.saturating_add(1);
    }

    /// Sweeps every listener backlog, evicting entries older than
    /// `max_listener_backlog_entry_age_ms`. Returns the
    /// number of entries evicted. Bounded by the backlog ceilings;
    /// waiters that drain promptly never observe it.
    pub fn evict_stale_backlog_entries(&mut self, now_ms: u64) -> u64 {
        let ports: Vec<u16> = self.listeners.keys().copied().collect();
        let mut evicted = 0_u64;
        for port in ports {
            let stale: Vec<ConnectionId> = self
                .listeners
                .get(&port)
                .map(|queue| {
                    queue
                        .iter()
                        .copied()
                        .filter(|id| self.backlog_entry_stale(*id, now_ms))
                        .collect()
                })
                .unwrap_or_default();
            if stale.is_empty() {
                continue;
            }
            if let Some(queue) = self.listeners.get_mut(&port) {
                queue.retain(|id| !stale.contains(id));
            }
            for id in stale {
                self.evict_backlogged_connection(id);
                evicted = evicted.saturating_add(1);
            }
        }
        evicted
    }

    /// Pops the next pending inbound SYN from the listener backlog.
    /// Entries older than `max_listener_backlog_entry_age_ms` are
    /// evicted (and counted) instead of being handed out, so a
    /// waiter that parks after a previous waiter timed out never
    /// inherits a stale handshake.
    pub fn accept(&mut self, port: u16, now_ms: u64) -> Option<ConnectionId> {
        loop {
            let front = self.listeners.get(&port).and_then(|q| q.front().copied())?;
            if !self.backlog_entry_stale(front, now_ms) {
                break;
            }
            if let Some(queue) = self.listeners.get_mut(&port) {
                queue.pop_front();
            }
            self.evict_backlogged_connection(front);
        }
        self.listeners.get_mut(&port).and_then(|q| q.pop_front())
    }
}

/// Trait alias stub for the `CryptoRng` bound. Used by streaming layer
/// callers that inject deterministic RNG.
#[allow(dead_code)]
pub trait CryptoRngStub: rand_core::CryptoRng {}
impl<T: rand_core::CryptoRng + ?Sized> CryptoRngStub for T {}

// Suppress an "unused import" warning for BTreeSet (kept for future use
// when we add per-connection ID sets to the pre-SYN buffer eviction policy).
#[allow(dead_code)]
type _Unused = BTreeSet<u32>;

#[cfg(test)]
mod tests {
    use super::{ConnectOutcome, RemoteDestination, StreamingManager};
    use crate::DestinationIdentity;
    use crate::streaming::StreamingConfig;
    use i2pr_proto::streaming::{
        StreamingFlags, StreamingPacketBuilder, StreamingSendLimit, decode_client_payload,
        decode_streaming_packet, encode_streaming_packet,
    };
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    use crate::streaming::events::{
        DataPacketIngressAccounting, SynIngressAccounting, SynResponseIngressAccounting,
    };

    const LOCAL_PORT: u16 = 10_134;
    const REMOTE_PORT: u16 = 20_134;
    const REMOTE_STREAM_ID: u32 = 0x1340_0001;
    const NOW_MS: u64 = 134_000;

    fn destination(seed: u64) -> DestinationIdentity {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        DestinationIdentity::generate(&mut rng).expect("destination identity")
    }

    #[test]
    fn paired_stream_id_owner_survives_checkout_and_exhausts_without_reuse() {
        use super::StreamingManagerError;
        use std::sync::atomic::Ordering;

        let (mut canonical, mut mirror) = StreamingManager::new_paired(StreamingConfig::balanced());
        let local = destination(0x4871);
        let peer = destination(0x4872);
        let remote_for = |identity: &DestinationIdentity| RemoteDestination {
            destination_hash: *identity.id().as_hash().as_bytes(),
            signing_public_key: identity.destination().signing_key().clone(),
            static_public_key: identity.static_public_bytes(),
        };
        let remote_ref = remote_for(&peer);
        let local_ref = remote_for(&local);
        let mut rng = ChaCha8Rng::seed_from_u64(0x4873);

        for (manager, expected) in [(&mut canonical, 0x8000_0000), (&mut mirror, 0x8000_0001)] {
            assert_eq!(
                manager
                    .build_probe_syn_request(&local, &remote_ref, 0, 0, 1024)
                    .unwrap()
                    .receive_stream_id,
                expected
            );
        }
        let mut checked_out = mirror.take_for_delivery();
        assert_eq!(mirror.allocate_inbound_stream_id().unwrap(), 0x8000_0002);
        assert_eq!(
            checked_out.allocate_inbound_stream_id().unwrap(),
            0x8000_0003
        );
        mirror = checked_out;
        assert_eq!(canonical.allocate_inbound_stream_id().unwrap(), 0x8000_0004);

        let issued = canonical.paired_stream_ids.as_ref().unwrap().clone();
        issued.store(u64::from(u32::MAX - 0x8000_0000), Ordering::Relaxed);
        assert_eq!(canonical.allocate_inbound_stream_id().unwrap(), u32::MAX);
        assert_eq!(mirror.allocate_inbound_stream_id().unwrap(), 1);
        issued.store(u64::from(u32::MAX) - 1, Ordering::Relaxed);
        assert_eq!(mirror.allocate_inbound_stream_id().unwrap(), 0x7fff_ffff);
        let before_connection_id = canonical.next_connection_id;
        assert!(matches!(
            canonical.connect(&local, &remote_ref, 0, 0, 1024, NOW_MS, &mut rng),
            Err(StreamingManagerError::StreamIdSpaceExhausted)
        ));
        assert_eq!(canonical.next_connection_id, before_connection_id);
        assert_eq!(canonical.connection_count(), 0);
        assert!(canonical.drain_outbound().is_empty());
        assert!(matches!(
            mirror.build_probe_syn_request(&local, &remote_ref, 0, 0, 1024),
            Err(StreamingManagerError::StreamIdSpaceExhausted)
        ));

        let mut originator = StreamingManager::new(StreamingConfig::balanced());
        originator
            .connect(&peer, &local_ref, 0, 0, 1024, NOW_MS, &mut rng)
            .unwrap();
        let syn = originator.drain_outbound().pop().unwrap();
        let decoded = decode_client_payload(
            &syn.application_payload,
            i2pr_proto::streaming::MAX_CLIENT_PAYLOAD_BYTES,
        )
        .unwrap();
        mirror.listen(0).unwrap();
        let before_connection_id = mirror.next_connection_id;
        assert!(matches!(
            mirror.process_inbound_packet(
                &decoded.payload,
                &remote_ref.destination_hash,
                &local,
                0,
                0,
                NOW_MS
            ),
            Err(StreamingManagerError::StreamIdSpaceExhausted)
        ));
        assert_eq!(mirror.next_connection_id, before_connection_id);
        assert_eq!(mirror.connection_count(), 0);
        assert_eq!(mirror.listener_backlog(0), 0);
        assert!(mirror.drain_outbound().is_empty());
        assert_eq!(mirror.syn_ingress().observed, 1);
        assert_eq!(mirror.syn_ingress().accepted, 0);
    }

    fn raw_data_packet(send_stream_id: u32, receive_stream_id: u32, sequence: u32) -> Vec<u8> {
        encode_streaming_packet(
            &StreamingPacketBuilder {
                send_stream_id,
                receive_stream_id,
                sequence_num: sequence,
                ack_through: 0,
                nacks: Vec::new(),
                resend_delay: 0,
                flags: StreamingFlags::empty(),
                option_bytes: Vec::new(),
                payload: vec![sequence as u8],
            },
            StreamingSendLimit::default(),
        )
        .expect("data packet encoding")
    }

    fn raw_data_packet_with_payload(
        send_stream_id: u32,
        receive_stream_id: u32,
        sequence: u32,
        payload_len: usize,
    ) -> Vec<u8> {
        encode_streaming_packet(
            &StreamingPacketBuilder {
                send_stream_id,
                receive_stream_id,
                sequence_num: sequence,
                ack_through: 0,
                nacks: Vec::new(),
                resend_delay: 0,
                flags: StreamingFlags::empty(),
                option_bytes: Vec::new(),
                payload: vec![sequence as u8; payload_len],
            },
            StreamingSendLimit::default(),
        )
        .expect("data packet encoding")
    }

    #[test]
    fn data_packet_for_missing_connection_is_unknown_connection() {
        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        let local = destination(7);
        let send_stream_id = 0x3333_3333;
        manager.inbound_by_stream.insert(
            send_stream_id,
            crate::streaming::connection::ConnectionId::new(1),
        );
        let data = raw_data_packet(send_stream_id, 0x4444_4444, 1);
        let error = manager
            .process_inbound_packet(&data, &[0_u8; 32], &local, REMOTE_PORT, LOCAL_PORT, NOW_MS)
            .expect_err("missing connection");
        assert!(matches!(
            error,
            super::StreamingManagerError::UnknownConnection
        ));
        let ingress = manager.data_packet_ingress();
        assert_eq!(ingress.observed, 1);
        assert_eq!(ingress.rejected, 1);
        assert_eq!(ingress.accepted, 0);
    }

    #[test]
    fn rejected_far_ahead_packet_cannot_poison_later_production_ack() {
        let local = destination(0x1340_0001);
        let remote_identity = destination(0x1340_0002);
        let remote = RemoteDestination {
            destination_hash: *remote_identity.id().as_hash().as_bytes(),
            signing_public_key: remote_identity.destination().signing_key().clone(),
            static_public_key: remote_identity.static_public_bytes(),
        };
        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        let ConnectOutcome::SynSent {
            connection_id,
            receive_stream_id,
            ..
        } = manager
            .connect(
                &local,
                &remote,
                LOCAL_PORT,
                REMOTE_PORT,
                super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
                NOW_MS,
                &mut ChaCha8Rng::seed_from_u64(0x1340_0003),
            )
            .expect("connect")
        else {
            panic!("expected outbound SYN");
        };
        manager.drain_outbound();
        let tracked = manager.tracked_retransmit_count();
        let early = raw_ack_only_packet(receive_stream_id, REMOTE_STREAM_ID);
        assert!(matches!(
            manager.process_inbound_packet(
                &early,
                &remote.destination_hash,
                &local,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS
            ),
            Err(super::StreamingManagerError::PeerStreamIdMismatch)
        ));
        assert_eq!(manager.tracked_retransmit_count(), tracked);
        assert_eq!(manager.pending_ack_count(), 0);

        let connection = manager
            .get_connection_mut(connection_id)
            .expect("connection");
        connection.set_remote_stream_id(REMOTE_STREAM_ID);
        connection
            .transition_established(super::DEFAULT_ADVERTISED_MAX_PAYLOAD.into(), NOW_MS)
            .expect("established connection");

        let packet = raw_data_packet(receive_stream_id, REMOTE_STREAM_ID, 1);
        manager
            .process_inbound_packet(
                &packet,
                &remote.destination_hash,
                &local,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS,
            )
            .expect("accepted application packet");
        let connection = manager.get_connection(connection_id).expect("connection");
        assert_eq!(connection.recv_window().ack_view(), (1, Vec::new()));
        assert_eq!(manager.pending_ack_count(), 1);

        let far_ahead = {
            let connection = manager.get_connection(connection_id).expect("connection");
            connection
                .recv_window()
                .next_expected()
                .saturating_add(u32::from(manager.config().max_recv_window_packets))
        };
        let packet = raw_data_packet(receive_stream_id, REMOTE_STREAM_ID, far_ahead);
        let observation = manager
            .process_inbound_packet(
                &packet,
                &remote.destination_hash,
                &local,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS + 100,
            )
            .expect("far-ahead packet is a typed non-delivery observation");
        assert_eq!(observation.sequence, far_ahead);
        let connection = manager.get_connection(connection_id).expect("connection");
        assert_eq!(connection.recv_window().ack_view(), (1, Vec::new()));
        assert_eq!(manager.pending_ack_count(), 1);
        assert!(manager.poll_acks(NOW_MS + 749).is_empty());

        let outbound = manager
            .send_data(
                connection_id,
                &local,
                &remote,
                LOCAL_PORT,
                REMOTE_PORT,
                b"reply",
                NOW_MS + 100,
            )
            .expect("production data packet");
        let envelope = decode_client_payload(
            &outbound.application_payload,
            i2pr_proto::streaming::MAX_CLIENT_PAYLOAD_BYTES,
        )
        .expect("client payload");
        let (packet, _) = decode_streaming_packet(
            &envelope.payload,
            i2pr_proto::streaming::StreamingReceiveLimit::default(),
            i2pr_proto::streaming::StreamingOptionDecodeContext::anonymous(),
        )
        .expect("streaming packet");
        assert_eq!(packet.ack_through, 1);
        assert!(packet.nacks.is_empty());
        assert_eq!(packet.sequence_num, 1);
        let delivered = manager.drain_delivered();
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].bytes, vec![1]);
    }

    #[test]
    fn initial_syn_payload_is_bounded_authenticated_and_delivered_after_accept() {
        let initiator = destination(0x13A0_0001);
        let receiver = destination(0x13A0_0002);
        let initiator_remote = RemoteDestination {
            destination_hash: *initiator.id().as_hash().as_bytes(),
            signing_public_key: initiator.destination().signing_key().clone(),
            static_public_key: initiator.static_public_bytes(),
        };
        let receiver_remote = RemoteDestination {
            destination_hash: *receiver.id().as_hash().as_bytes(),
            signing_public_key: receiver.destination().signing_key().clone(),
            static_public_key: receiver.static_public_bytes(),
        };
        let payload = b"GET / HTTP/1.1\\r\\nHost: example.i2p\\r\\n\\r\\n";
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let ConnectOutcome::SynSent { .. } = sender
            .connect_with_initial_payload(
                &initiator,
                &receiver_remote,
                LOCAL_PORT,
                REMOTE_PORT,
                super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
                payload,
                NOW_MS,
                &mut ChaCha8Rng::seed_from_u64(0x13A0_0003),
            )
            .expect("connect with initial payload")
        else {
            panic!("expected outbound SYN");
        };
        let request = sender.drain_outbound().pop().expect("SYN request");
        let envelope = decode_client_payload(
            &request.application_payload,
            i2pr_proto::streaming::MAX_CLIENT_PAYLOAD_BYTES,
        )
        .expect("SYN client-payload envelope");
        let (syn, _) = decode_streaming_packet(
            &envelope.payload,
            i2pr_proto::streaming::StreamingReceiveLimit::default(),
            i2pr_proto::streaming::StreamingOptionDecodeContext::anonymous(),
        )
        .expect("signed SYN with initial payload");
        assert_eq!(syn.payload, payload);

        let mut sink = StreamingManager::new(StreamingConfig::balanced());
        sink.listen(REMOTE_PORT).expect("listener");
        sink.process_inbound_packet(
            &envelope.payload,
            initiator.id().as_hash().as_bytes(),
            &receiver,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        )
        .expect("authenticated inbound SYN");
        assert!(
            sink.drain_delivered().is_empty(),
            "pending SYN data is not exposed before accept"
        );
        let connection_id = sink
            .accept(REMOTE_PORT, NOW_MS)
            .expect("pending connection");
        sink.accept_inbound_syn(
            &receiver,
            &initiator_remote,
            connection_id,
            REMOTE_PORT,
            LOCAL_PORT,
            super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
            NOW_MS + 1,
            &mut ChaCha8Rng::seed_from_u64(0x13A0_0004),
        )
        .expect("accept SYN");
        let delivered = sink.drain_delivered();
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].bytes, payload);

        assert!(matches!(
            sender.connect_with_initial_payload(
                &initiator,
                &receiver_remote,
                LOCAL_PORT,
                REMOTE_PORT,
                4,
                b"12345",
                NOW_MS,
                &mut ChaCha8Rng::seed_from_u64(0x13A0_0005),
            ),
            Ok(ConnectOutcome::PayloadTooLarge {
                actual: 5,
                maximum: 4
            })
        ));
    }

    #[test]
    fn syn_response_ingress_accounting_accepts_a_full_handshake() {
        use crate::streaming::connection::ConnectionState;

        let originator = destination(0x1350_0001);
        let recipient = destination(0x1350_0002);
        let recipient_remote = RemoteDestination {
            destination_hash: *recipient.id().as_hash().as_bytes(),
            signing_public_key: recipient.destination().signing_key().clone(),
            static_public_key: recipient.static_public_bytes(),
        };
        let originator_remote = RemoteDestination {
            destination_hash: *originator.id().as_hash().as_bytes(),
            signing_public_key: originator.destination().signing_key().clone(),
            static_public_key: originator.static_public_bytes(),
        };
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let ConnectOutcome::SynSent { connection_id, .. } = sender
            .connect(
                &originator,
                &recipient_remote,
                LOCAL_PORT,
                REMOTE_PORT,
                super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
                NOW_MS,
                &mut ChaCha8Rng::seed_from_u64(0x1350_0003),
            )
            .expect("connect")
        else {
            panic!("expected outbound SYN");
        };
        let syn_request = sender.drain_outbound().pop().expect("SYN request");
        let syn_envelope = decode_client_payload(
            &syn_request.application_payload,
            i2pr_proto::streaming::MAX_CLIENT_PAYLOAD_BYTES,
        )
        .expect("SYN client-payload envelope");

        let mut sink = StreamingManager::new(StreamingConfig::balanced());
        sink.listen(REMOTE_PORT).expect("listener");
        sink.process_inbound_packet(
            &syn_envelope.payload,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        )
        .expect("authenticated inbound SYN");
        // The sink received an initial SYN, not a SYN response: its
        // own SYN-response accounting stays at zero.
        assert_eq!(
            sink.syn_response_ingress(),
            SynResponseIngressAccounting::default()
        );
        let inbound = sink
            .accept(REMOTE_PORT, NOW_MS)
            .expect("pending inbound SYN");
        let response = sink
            .accept_inbound_syn(
                &recipient,
                &originator_remote,
                inbound,
                REMOTE_PORT,
                LOCAL_PORT,
                super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
                NOW_MS,
                &mut ChaCha8Rng::seed_from_u64(0x1350_0004),
            )
            .expect("signed SYN response");
        let response_envelope = decode_client_payload(
            &response.application_payload,
            i2pr_proto::streaming::MAX_CLIENT_PAYLOAD_BYTES,
        )
        .expect("SYN-response client-payload envelope");

        assert_eq!(
            sender.syn_response_ingress(),
            SynResponseIngressAccounting::default()
        );
        sender
            .process_inbound_packet(
                &response_envelope.payload,
                recipient.id().as_hash().as_bytes(),
                &originator,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS,
            )
            .expect("SYN response accepted");
        let accounting = sender.syn_response_ingress();
        assert_eq!(accounting.observed, 1);
        assert_eq!(accounting.accepted, 1);
        assert_eq!(accounting.rejected, 0);
        assert_eq!(
            accounting.accepted.saturating_add(accounting.rejected),
            accounting.observed
        );
        let connection = sender.get_connection(connection_id).expect("connection");
        assert_eq!(connection.state(), ConnectionState::Established);
    }

    #[test]
    fn syn_ingress_accounting_accepts_an_inbound_syn() {
        let originator = destination(0x1360_0001);
        let recipient = destination(0x1360_0002);
        let recipient_remote = RemoteDestination {
            destination_hash: *recipient.id().as_hash().as_bytes(),
            signing_public_key: recipient.destination().signing_key().clone(),
            static_public_key: recipient.static_public_bytes(),
        };
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let ConnectOutcome::SynSent { .. } = sender
            .connect(
                &originator,
                &recipient_remote,
                LOCAL_PORT,
                REMOTE_PORT,
                super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
                NOW_MS,
                &mut ChaCha8Rng::seed_from_u64(0x1360_0003),
            )
            .expect("connect")
        else {
            panic!("expected outbound SYN");
        };
        let syn_request = sender.drain_outbound().pop().expect("SYN request");
        let syn_envelope = decode_client_payload(
            &syn_request.application_payload,
            i2pr_proto::streaming::MAX_CLIENT_PAYLOAD_BYTES,
        )
        .expect("SYN client-payload envelope");

        let mut sink = StreamingManager::new(StreamingConfig::balanced());
        assert_eq!(sink.syn_ingress(), SynIngressAccounting::default());
        sink.listen(REMOTE_PORT).expect("listener");
        sink.process_inbound_packet(
            &syn_envelope.payload,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        )
        .expect("authenticated inbound SYN");
        // The sink received an initial SYN as acceptor: its
        // SYN-ingress accounting moves, its SYN-response accounting
        // stays at zero.
        let accounting = sink.syn_ingress();
        assert_eq!(accounting.observed, 1);
        assert_eq!(accounting.accepted, 1);
        assert_eq!(accounting.rejected, 0);
        assert_eq!(
            accounting.accepted.saturating_add(accounting.rejected),
            accounting.observed
        );
        assert_eq!(accounting.split_rejected_sum(), 0);
        assert_eq!(
            sink.syn_response_ingress(),
            SynResponseIngressAccounting::default()
        );
    }

    #[test]
    fn syn_ingress_without_listener_counts_observed_and_rejected() {
        let originator = destination(0x1361_0001);
        let recipient = destination(0x1361_0002);
        let recipient_remote = RemoteDestination {
            destination_hash: *recipient.id().as_hash().as_bytes(),
            signing_public_key: recipient.destination().signing_key().clone(),
            static_public_key: recipient.static_public_bytes(),
        };
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let ConnectOutcome::SynSent { .. } = sender
            .connect(
                &originator,
                &recipient_remote,
                LOCAL_PORT,
                REMOTE_PORT,
                super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
                NOW_MS,
                &mut ChaCha8Rng::seed_from_u64(0x1361_0003),
            )
            .expect("connect")
        else {
            panic!("expected outbound SYN");
        };
        let syn_request = sender.drain_outbound().pop().expect("SYN request");
        let syn_envelope = decode_client_payload(
            &syn_request.application_payload,
            i2pr_proto::streaming::MAX_CLIENT_PAYLOAD_BYTES,
        )
        .expect("SYN client-payload envelope");

        // No listener installed: the well-formed SYN decodes and
        // verifies, then fails closed at listener selection.
        let mut sink = StreamingManager::new(StreamingConfig::balanced());
        let outcome = sink.process_inbound_packet(
            &syn_envelope.payload,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        );
        assert!(outcome.is_err(), "unclaimed port must fail closed");
        let accounting = sink.syn_ingress();
        assert_eq!(accounting.observed, 1);
        assert_eq!(accounting.accepted, 0);
        assert_eq!(accounting.rejected, 1);
        assert_eq!(accounting.rejected_no_listener, 1);
        assert_eq!(accounting.rejected_decode, 0);
        assert_eq!(accounting.rejected_validation, 0);
        assert_eq!(accounting.rejected_signature, 0);
        assert_eq!(accounting.rejected_backlog_full, 0);
        assert_eq!(
            accounting.accepted.saturating_add(accounting.rejected),
            accounting.observed
        );
        assert_eq!(accounting.split_rejected_sum(), accounting.rejected);
    }

    /// Builds one real originator SYN and returns its wire bytes as
    /// observed by the recipient (client-payload envelope stripped).
    fn inbound_syn_bytes(
        sender: &mut StreamingManager,
        originator: &DestinationIdentity,
        recipient_remote: &RemoteDestination,
        seed: u64,
    ) -> Vec<u8> {
        let ConnectOutcome::SynSent { .. } = sender
            .connect(
                originator,
                recipient_remote,
                LOCAL_PORT,
                REMOTE_PORT,
                super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
                NOW_MS,
                &mut ChaCha8Rng::seed_from_u64(seed),
            )
            .expect("connect")
        else {
            panic!("expected outbound SYN");
        };
        let syn_request = sender.drain_outbound().pop().expect("SYN request");
        decode_client_payload(
            &syn_request.application_payload,
            i2pr_proto::streaming::MAX_CLIENT_PAYLOAD_BYTES,
        )
        .expect("SYN client-payload envelope")
        .payload
    }

    fn syn_originator_pair(
        originator_seed: u64,
        recipient_seed: u64,
    ) -> (DestinationIdentity, DestinationIdentity, RemoteDestination) {
        let originator = destination(originator_seed);
        let recipient = destination(recipient_seed);
        let recipient_remote = RemoteDestination {
            destination_hash: *recipient.id().as_hash().as_bytes(),
            signing_public_key: recipient.destination().signing_key().clone(),
            static_public_key: recipient.static_public_bytes(),
        };
        (originator, recipient, recipient_remote)
    }

    #[test]
    fn syn_ingress_reject_causes_move_exactly_one_split_field() {
        use crate::streaming::events::SynIngressRejectCause;

        let causes = [
            (
                SynIngressRejectCause::Decode,
                SynIngressAccounting {
                    rejected_decode: 1,
                    ..SynIngressAccounting::default()
                },
            ),
            (
                SynIngressRejectCause::Validation,
                SynIngressAccounting {
                    rejected_validation: 1,
                    ..SynIngressAccounting::default()
                },
            ),
            (
                SynIngressRejectCause::Signature,
                SynIngressAccounting {
                    rejected_signature: 1,
                    ..SynIngressAccounting::default()
                },
            ),
            (
                SynIngressRejectCause::NoListener,
                SynIngressAccounting {
                    rejected_no_listener: 1,
                    ..SynIngressAccounting::default()
                },
            ),
            (
                SynIngressRejectCause::BacklogFull,
                SynIngressAccounting {
                    rejected_backlog_full: 1,
                    ..SynIngressAccounting::default()
                },
            ),
        ];
        for (cause, expected) in causes {
            let mut accounting = SynIngressAccounting::default();
            accounting.note_rejected(cause);
            assert_eq!(accounting.rejected, 1, "aggregate must move");
            let mut expected_full = expected;
            expected_full.rejected = 1;
            assert_eq!(accounting, expected_full, "exactly one split field moves");
            assert_eq!(
                accounting.split_rejected_sum(),
                accounting.rejected,
                "split sum must equal the aggregate"
            );
        }
        assert_eq!(SynIngressAccounting::default().split_rejected_sum(), 0);
    }

    #[test]
    fn syn_ingress_corrupt_signature_counts_signature_cause() {
        let (originator, recipient, recipient_remote) =
            syn_originator_pair(0x1362_0001, 0x1362_0002);
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let syn = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, 0x1362_0003);
        // Flip the trailing byte (inside the signature option, past
        // every length prefix): decode still parses, verification
        // must fail.
        let mut bad = syn.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0x01;
        let mut sink = StreamingManager::new(StreamingConfig::balanced());
        sink.listen(REMOTE_PORT).expect("listener");
        let outcome = sink.process_inbound_packet(
            &bad,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        );
        assert!(outcome.is_err(), "corrupt signature must fail closed");
        let accounting = sink.syn_ingress();
        assert_eq!(accounting.observed, 1);
        assert_eq!(accounting.accepted, 0);
        assert_eq!(accounting.rejected, 1);
        assert_eq!(accounting.rejected_signature, 1);
        assert_eq!(accounting.split_rejected_sum(), accounting.rejected);
    }

    #[test]
    fn syn_ingress_flag_only_syn_counts_validation_cause() {
        // SYNCHRONIZE-only shape (no FROM/SIGNATURE/MAX_PACKET_SIZE):
        // decodes, then fails initial-SYN policy validation.
        let shaped = encode_streaming_packet(
            &StreamingPacketBuilder {
                send_stream_id: 0,
                receive_stream_id: 0x1363_00b5,
                sequence_num: 0,
                ack_through: 0,
                nacks: Vec::new(),
                resend_delay: 0,
                flags: StreamingFlags::new(i2pr_proto::streaming::FLAG_SYNCHRONIZE)
                    .expect("SYN flags"),
                option_bytes: Vec::new(),
                payload: Vec::new(),
            },
            StreamingSendLimit::default(),
        )
        .expect("SYN-shaped packet encoding");
        let recipient = destination(0x1363_0002);
        let mut sink = StreamingManager::new(StreamingConfig::balanced());
        sink.listen(REMOTE_PORT).expect("listener");
        let outcome = sink.process_inbound_packet(
            &shaped,
            &[0_u8; 32],
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        );
        assert!(outcome.is_err(), "flag-only SYN must fail validation");
        let accounting = sink.syn_ingress();
        assert_eq!(accounting.observed, 1);
        assert_eq!(accounting.accepted, 0);
        assert_eq!(accounting.rejected, 1);
        assert_eq!(accounting.rejected_validation, 1);
        assert_eq!(accounting.split_rejected_sum(), accounting.rejected);
    }

    #[test]
    fn syn_ingress_truncated_packet_counts_decode_cause() {
        let (originator, recipient, recipient_remote) =
            syn_originator_pair(0x1364_0001, 0x1364_0002);
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let syn = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, 0x1364_0003);
        // Header present (peek classifies), body truncated (decode fails).
        let cut = &syn[..64];
        assert!(cut.len() >= i2pr_proto::streaming::MIN_STREAMING_HEADER_BYTES);
        let mut sink = StreamingManager::new(StreamingConfig::balanced());
        sink.listen(REMOTE_PORT).expect("listener");
        let outcome = sink.process_inbound_packet(
            cut,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        );
        assert!(outcome.is_err(), "truncated SYN must fail decode");
        let accounting = sink.syn_ingress();
        assert_eq!(accounting.observed, 1);
        assert_eq!(accounting.accepted, 0);
        assert_eq!(accounting.rejected, 1);
        assert_eq!(accounting.rejected_decode, 1);
        assert_eq!(accounting.split_rejected_sum(), accounting.rejected);
    }

    #[test]
    fn syn_ingress_full_backlog_counts_backlog_cause() {
        let (originator, recipient, recipient_remote) =
            syn_originator_pair(0x1365_0001, 0x1365_0002);
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let small_backlog = StreamingConfig {
            max_listener_backlog: 1,
            ..StreamingConfig::balanced()
        };
        let mut sink = StreamingManager::new(small_backlog);
        sink.listen(REMOTE_PORT).expect("listener");
        // First SYN fills the one-slot backlog.
        let first = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, 0x1365_0003);
        sink.process_inbound_packet(
            &first,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        )
        .expect("first SYN accepted");
        // Second SYN meets a full backlog.
        let second = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, 0x1365_0004);
        let outcome = sink.process_inbound_packet(
            &second,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        );
        assert!(outcome.is_err(), "over-backlog SYN must fail closed");
        let accounting = sink.syn_ingress();
        assert_eq!(accounting.observed, 2);
        assert_eq!(accounting.accepted, 1);
        assert_eq!(accounting.rejected, 1);
        assert_eq!(accounting.rejected_backlog_full, 1);
        assert_eq!(accounting.split_rejected_sum(), accounting.rejected);
    }

    /// Builds a config identical to balanced except for a short
    /// listener-backlog entry age.
    fn short_backlog_age_config(entry_age_ms: u64) -> StreamingConfig {
        StreamingConfig {
            max_listener_backlog_entry_age_ms: entry_age_ms,
            ..StreamingConfig::balanced()
        }
    }

    #[test]
    fn stale_backlog_entries_are_evicted_not_handed_out() {
        let (originator, recipient, recipient_remote) =
            syn_originator_pair(0x1366_0001, 0x1366_0002);
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let mut sink = StreamingManager::new(short_backlog_age_config(1_000));
        sink.listen(REMOTE_PORT).expect("listener");
        let syn = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, 0x1366_0003);
        sink.process_inbound_packet(
            &syn,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        )
        .expect("SYN accepted");
        assert_eq!(sink.listener_backlog(REMOTE_PORT), 1);
        // Past the entry age the acceptor observes an empty backlog:
        // the stale entry is evicted and counted, never handed out.
        assert!(sink.accept(REMOTE_PORT, NOW_MS + 1_001).is_none());
        assert_eq!(sink.listener_backlog(REMOTE_PORT), 0);
        assert_eq!(sink.backlog_evicted(), 1);
        assert_eq!(sink.connection_count(), 0);
        assert!(sink.drain_outbound().is_empty());
    }

    #[test]
    fn live_backlog_entries_survive_accept_before_ttl() {
        let (originator, recipient, recipient_remote) =
            syn_originator_pair(0x1367_0001, 0x1367_0002);
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let mut sink = StreamingManager::new(short_backlog_age_config(1_000));
        sink.listen(REMOTE_PORT).expect("listener");
        let syn = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, 0x1367_0003);
        let observation = sink
            .process_inbound_packet(
                &syn,
                originator.id().as_hash().as_bytes(),
                &recipient,
                LOCAL_PORT,
                REMOTE_PORT,
                NOW_MS,
            )
            .expect("SYN accepted");
        let expected = observation.connection_id.expect("backlogged id");
        // At exactly the entry age the entry is still live (eviction
        // fires only when strictly older).
        let handed = sink
            .accept(REMOTE_PORT, NOW_MS + 1_000)
            .expect("live entry");
        assert_eq!(handed, expected);
        assert_eq!(sink.backlog_evicted(), 0);
    }

    #[test]
    fn accept_skips_stale_front_and_hands_live_back() {
        let (originator, recipient, recipient_remote) =
            syn_originator_pair(0x1368_0001, 0x1368_0002);
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let mut sink = StreamingManager::new(StreamingConfig {
            max_listener_backlog: 2,
            max_listener_backlog_entry_age_ms: 1_000,
            ..StreamingConfig::balanced()
        });
        sink.listen(REMOTE_PORT).expect("listener");
        let first = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, 0x1368_0003);
        sink.process_inbound_packet(
            &first,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        )
        .expect("first SYN accepted");
        let second = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, 0x1368_0004);
        let second_observation = sink
            .process_inbound_packet(
                &second,
                originator.id().as_hash().as_bytes(),
                &recipient,
                LOCAL_PORT,
                REMOTE_PORT,
                NOW_MS + 500,
            )
            .expect("second SYN accepted");
        let second_id = second_observation.connection_id.expect("backlogged id");
        // The stale front entry is evicted; the live back entry is
        // handed out (a dangling-id pop can never strand the queue).
        let handed = sink.accept(REMOTE_PORT, NOW_MS + 1_001).expect("live back");
        assert_eq!(handed, second_id);
        assert_eq!(sink.backlog_evicted(), 1);
        assert_eq!(sink.listener_backlog(REMOTE_PORT), 0);
    }

    #[test]
    fn backlog_sweep_evicts_across_ports_and_frees_capacity() {
        const OTHER_PORT: u16 = REMOTE_PORT + 1;
        let (originator, recipient, recipient_remote) =
            syn_originator_pair(0x1369_0001, 0x1369_0002);
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let mut sink = StreamingManager::new(StreamingConfig {
            max_listener_backlog: 1,
            max_listener_backlog_entry_age_ms: 1_000,
            ..StreamingConfig::balanced()
        });
        sink.listen(REMOTE_PORT).expect("listener");
        sink.listen(OTHER_PORT).expect("listener");
        for (seed, port) in [(0x1369_0003, REMOTE_PORT), (0x1369_0004, OTHER_PORT)] {
            let syn = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, seed);
            sink.process_inbound_packet(
                &syn,
                originator.id().as_hash().as_bytes(),
                &recipient,
                LOCAL_PORT,
                port,
                NOW_MS,
            )
            .expect("SYN accepted");
        }
        // Both ports hold one stale entry; the sweep removes both
        // and counts both.
        assert_eq!(sink.evict_stale_backlog_entries(NOW_MS + 1_001), 2);
        assert_eq!(sink.backlog_evicted(), 2);
        assert_eq!(sink.listener_backlog(REMOTE_PORT), 0);
        assert_eq!(sink.listener_backlog(OTHER_PORT), 0);
        assert_eq!(sink.connection_count(), 0);
        // The freed capacity admits a fresh SYN.
        let fresh = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, 0x1369_0005);
        sink.process_inbound_packet(
            &fresh,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS + 1_001,
        )
        .expect("fresh SYN accepted after sweep");
        assert_eq!(sink.listener_backlog(REMOTE_PORT), 1);
    }

    #[test]
    fn backlog_entry_age_config_is_bounded() {
        // Zero age would evict every entry on arrival: refused.
        assert!(matches!(
            StreamingConfig::try_new(
                64, 32, 32, 16, 64, 64, 128, 8, 30_000, 300_000, 10_000, 750, 4, 0,
            ),
            Err(crate::streaming::config::StreamingConfigError::ZeroListenerBacklogEntryAge)
        ));
        // Above the ceiling: refused.
        assert!(matches!(
            StreamingConfig::try_new(
                64, 32, 32, 16, 64, 64, 128, 8, 30_000, 300_000, 10_000, 750, 4,
                crate::streaming::config::MAX_LISTENER_BACKLOG_ENTRY_AGE_MS + 1,
            ),
            Err(
                crate::streaming::config::StreamingConfigError::ListenerBacklogEntryAgeExceedsLimit
                    { .. }
            )
        ));
    }

    #[test]
    fn rejected_syns_queue_no_outbound_packets() {
        // Silent-drop invariant: every SYN reject path is
        // observable only through counts — no response packet is
        // ever queued toward the peer.
        let (originator, recipient, recipient_remote) =
            syn_originator_pair(0x1370_0001, 0x1370_0002);
        let mut sender = StreamingManager::new(StreamingConfig::balanced());
        let syn = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, 0x1370_0003);
        // Decode: header present so the peek classifies, body
        // truncated so the strict decode fails.
        let truncated = syn[..64].to_vec();
        // Validation: SYNCHRONIZE-only shape with no FROM/SIGNATURE.
        let flag_only = encode_streaming_packet(
            &StreamingPacketBuilder {
                send_stream_id: 0,
                receive_stream_id: 0x1370_00b5,
                sequence_num: 0,
                ack_through: 0,
                nacks: Vec::new(),
                resend_delay: 0,
                flags: StreamingFlags::new(i2pr_proto::streaming::FLAG_SYNCHRONIZE)
                    .expect("SYN flags"),
                option_bytes: Vec::new(),
                payload: Vec::new(),
            },
            StreamingSendLimit::default(),
        )
        .expect("SYN-shaped packet encoding");
        // Signature: valid decode, corrupted signature bytes.
        let mut corrupt = syn.clone();
        let last = corrupt.len() - 1;
        corrupt[last] ^= 0x01;
        let cases: Vec<(Vec<u8>, bool)> = vec![
            (truncated, true),
            (flag_only, true),
            (corrupt, true),
            // NoListener: well-formed SYN with no listener bound.
            (syn.clone(), false),
        ];
        for (bytes, bind_listener) in cases {
            let mut sink = StreamingManager::new(StreamingConfig::balanced());
            if bind_listener {
                sink.listen(REMOTE_PORT).expect("listener");
            }
            let outcome = sink.process_inbound_packet(
                &bytes,
                originator.id().as_hash().as_bytes(),
                &recipient,
                LOCAL_PORT,
                REMOTE_PORT,
                NOW_MS,
            );
            assert!(outcome.is_err(), "reject path must fail closed");
            assert!(
                sink.drain_outbound().is_empty(),
                "rejected SYN must queue no outbound packet"
            );
        }
        // BacklogFull: fill the one-slot backlog, then overflow it.
        let mut sink = StreamingManager::new(StreamingConfig {
            max_listener_backlog: 1,
            ..StreamingConfig::balanced()
        });
        sink.listen(REMOTE_PORT).expect("listener");
        sink.process_inbound_packet(
            &syn,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        )
        .expect("first SYN accepted");
        let overflow = inbound_syn_bytes(&mut sender, &originator, &recipient_remote, 0x1370_0004);
        let outcome = sink.process_inbound_packet(
            &overflow,
            originator.id().as_hash().as_bytes(),
            &recipient,
            LOCAL_PORT,
            REMOTE_PORT,
            NOW_MS,
        );
        assert!(outcome.is_err(), "over-backlog SYN must fail closed");
        assert_eq!(sink.syn_ingress().rejected_backlog_full, 1);
        assert!(
            sink.drain_outbound().is_empty(),
            "backlog-full SYN must queue no outbound packet"
        );
    }

    #[test]
    fn syn_response_without_outbound_state_counts_observed_and_rejected() {
        use i2pr_proto::streaming::SYN_RESPONSE_FLAGS;

        let local = destination(0x1351_0001);
        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        assert_eq!(
            manager.syn_response_ingress(),
            SynResponseIngressAccounting::default()
        );
        // SYN flag with both stream ids nonzero peeks as a SYN
        // response; with no outbound connection the port-tuple check
        // rejects it before decode.
        let shaped = encode_streaming_packet(
            &StreamingPacketBuilder {
                send_stream_id: 0x1111_1111,
                receive_stream_id: 0x2222_2222,
                sequence_num: 0,
                ack_through: 0,
                nacks: Vec::new(),
                resend_delay: 0,
                flags: StreamingFlags::new(SYN_RESPONSE_FLAGS).expect("response flags"),
                option_bytes: Vec::new(),
                payload: Vec::new(),
            },
            StreamingSendLimit::default(),
        )
        .expect("syn-response-shaped packet encoding");
        assert!(
            manager
                .process_inbound_packet(
                    &shaped,
                    &[0_u8; 32],
                    &local,
                    REMOTE_PORT,
                    LOCAL_PORT,
                    NOW_MS
                )
                .is_err()
        );
        assert_eq!(
            manager.syn_response_ingress(),
            SynResponseIngressAccounting {
                observed: 1,
                accepted: 0,
                rejected: 1,
            }
        );
        // Non-SYN traffic never touches the handshake accounting.
        let data = raw_data_packet(0x3333_3333, 0x4444_4444, 7);
        let _ = manager.process_inbound_packet(
            &data,
            &[0_u8; 32],
            &local,
            REMOTE_PORT,
            LOCAL_PORT,
            NOW_MS,
        );
        assert_eq!(manager.syn_response_ingress().observed, 1);
        assert_eq!(manager.syn_response_ingress().rejected, 1);
    }

    /// Establishes one outbound connection addressed by the returned
    /// local receive stream id, following the same forced-
    /// establishment shape as the production-path tests above.
    fn established_outbound(
        seed: u64,
    ) -> (
        StreamingManager,
        crate::DestinationIdentity,
        crate::streaming::connection::ConnectionId,
        u32,
    ) {
        let local = destination(seed);
        let remote_identity = destination(seed ^ 0x00FF_00FF);
        let remote = RemoteDestination {
            destination_hash: *remote_identity.id().as_hash().as_bytes(),
            signing_public_key: remote_identity.destination().signing_key().clone(),
            static_public_key: remote_identity.static_public_bytes(),
        };
        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        let ConnectOutcome::SynSent {
            connection_id,
            receive_stream_id,
            ..
        } = manager
            .connect(
                &local,
                &remote,
                LOCAL_PORT,
                REMOTE_PORT,
                super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
                NOW_MS,
                &mut ChaCha8Rng::seed_from_u64(seed ^ 0x0F0F_0F0F),
            )
            .expect("connect")
        else {
            panic!("expected outbound SYN");
        };
        manager.drain_outbound();
        let connection = manager
            .get_connection_mut(connection_id)
            .expect("connection");
        connection.set_remote_stream_id(REMOTE_STREAM_ID);
        connection
            .transition_established(super::DEFAULT_ADVERTISED_MAX_PAYLOAD.into(), NOW_MS)
            .expect("established connection");
        (manager, local, connection_id, receive_stream_id)
    }

    #[test]
    fn data_packet_ingress_counts_accepted_payload_on_established_connection() {
        let (mut manager, local, connection_id, receive_stream_id) =
            established_outbound(0x1352_0001);
        let peer_hash = *manager
            .get_connection(connection_id)
            .unwrap()
            .peer_destination_hash();
        assert_eq!(
            manager.data_packet_ingress(),
            DataPacketIngressAccounting::default()
        );
        let packet = raw_data_packet_with_payload(receive_stream_id, REMOTE_STREAM_ID, 1, 64);
        manager
            .process_inbound_packet(&packet, &peer_hash, &local, REMOTE_PORT, LOCAL_PORT, NOW_MS)
            .expect("data accepted");
        let accounting = manager.data_packet_ingress();
        assert_eq!(accounting.observed, 1);
        assert_eq!(accounting.accepted, 1);
        assert_eq!(accounting.rejected, 0);
        assert_eq!(accounting.payload_bytes_admitted, 64);
        assert_eq!(
            accounting.accepted.saturating_add(accounting.rejected),
            accounting.observed
        );
        // Data traffic never touches the handshake accounting.
        assert_eq!(
            manager.syn_response_ingress(),
            SynResponseIngressAccounting::default()
        );
    }

    #[test]
    fn data_packet_without_connection_counts_observed_and_rejected() {
        let local = destination(0x1352_0002);
        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        let packet = raw_data_packet(0x3333_3333, 0x4444_4444, 7);
        assert!(
            manager
                .process_inbound_packet(
                    &packet,
                    &[0_u8; 32],
                    &local,
                    REMOTE_PORT,
                    LOCAL_PORT,
                    NOW_MS
                )
                .is_err()
        );
        assert_eq!(
            manager.data_packet_ingress(),
            DataPacketIngressAccounting {
                observed: 1,
                accepted: 0,
                rejected: 1,
                payload_bytes_admitted: 0,
                data_arrived: 0,
            }
        );
    }

    #[test]
    fn data_packet_port_tuple_mismatch_counts_rejected() {
        let (mut manager, local, _, receive_stream_id) = established_outbound(0x1352_0003);
        let packet = raw_data_packet(receive_stream_id, REMOTE_STREAM_ID, 1);
        assert!(
            manager
                .process_inbound_packet(
                    &packet,
                    &[0_u8; 32],
                    &local,
                    LOCAL_PORT,
                    REMOTE_PORT,
                    NOW_MS
                )
                .is_err()
        );
        let accounting = manager.data_packet_ingress();
        assert_eq!(accounting.observed, 1);
        assert_eq!(accounting.accepted, 0);
        assert_eq!(accounting.rejected, 1);
        assert_eq!(accounting.payload_bytes_admitted, 0);
    }

    #[test]
    fn data_packet_buffered_out_of_order_admits_payload() {
        let (mut manager, local, connection_id, receive_stream_id) =
            established_outbound(0x1352_0004);
        let peer_hash = *manager
            .get_connection(connection_id)
            .unwrap()
            .peer_destination_hash();
        // Sequence 2 arrives with sequence 1 still missing: held in
        // the reorder buffer, not delivered, but its payload arrived.
        let packet = raw_data_packet_with_payload(receive_stream_id, REMOTE_STREAM_ID, 2, 32);
        manager
            .process_inbound_packet(&packet, &peer_hash, &local, REMOTE_PORT, LOCAL_PORT, NOW_MS)
            .expect("out-of-order data buffered");
        assert_eq!(manager.pending_delivered_len(), 0);
        let accounting = manager.data_packet_ingress();
        assert_eq!(accounting.observed, 1);
        assert_eq!(accounting.accepted, 1);
        assert_eq!(accounting.rejected, 0);
        assert_eq!(accounting.payload_bytes_admitted, 32);
    }

    #[test]
    fn close_without_signature_counts_rejected() {
        let (mut manager, local, _, receive_stream_id) = established_outbound(0x1352_0005);
        // CLOSE requires SIGNATURE_INCLUDED with a real signature;
        // the signature-free control shape is a typed decode
        // rejection, not a state transition.
        let packet = encode_streaming_packet(
            &StreamingPacketBuilder {
                send_stream_id: receive_stream_id,
                receive_stream_id: REMOTE_STREAM_ID,
                sequence_num: 1,
                ack_through: 0,
                nacks: Vec::new(),
                resend_delay: 0,
                flags: StreamingFlags::new(i2pr_proto::streaming::CLOSE_FLAGS)
                    .expect("close flags"),
                option_bytes: Vec::new(),
                payload: Vec::new(),
            },
            StreamingSendLimit::default(),
        )
        .expect("close-shaped packet encoding");
        assert!(
            manager
                .process_inbound_packet(
                    &packet,
                    &[0_u8; 32],
                    &local,
                    REMOTE_PORT,
                    LOCAL_PORT,
                    NOW_MS
                )
                .is_err()
        );
        let accounting = manager.data_packet_ingress();
        assert_eq!(accounting.observed, 1);
        assert_eq!(accounting.accepted, 0);
        assert_eq!(accounting.rejected, 1);
        assert_eq!(accounting.payload_bytes_admitted, 0);
    }

    #[test]
    fn syn_response_traffic_never_touches_data_accounting() {
        use i2pr_proto::streaming::SYN_RESPONSE_FLAGS;

        let local = destination(0x1352_0006);
        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        let shaped = encode_streaming_packet(
            &StreamingPacketBuilder {
                send_stream_id: 0x1111_1111,
                receive_stream_id: 0x2222_2222,
                sequence_num: 0,
                ack_through: 0,
                nacks: Vec::new(),
                resend_delay: 0,
                flags: StreamingFlags::new(SYN_RESPONSE_FLAGS).expect("response flags"),
                option_bytes: Vec::new(),
                payload: Vec::new(),
            },
            StreamingSendLimit::default(),
        )
        .expect("syn-response-shaped packet encoding");
        let _ = manager.process_inbound_packet(
            &shaped,
            &[0_u8; 32],
            &local,
            REMOTE_PORT,
            LOCAL_PORT,
            NOW_MS,
        );
        assert_eq!(
            manager.data_packet_ingress(),
            DataPacketIngressAccounting::default()
        );
    }

    #[test]
    fn data_packet_ingress_delta_since_subtracts_fieldwise() {
        let later = DataPacketIngressAccounting {
            observed: 10,
            accepted: 7,
            rejected: 3,
            payload_bytes_admitted: 2328,
            data_arrived: 7,
        };
        let earlier = DataPacketIngressAccounting {
            observed: 4,
            accepted: 4,
            rejected: 0,
            payload_bytes_admitted: 1000,
            data_arrived: 4,
        };
        assert_eq!(
            later.delta_since(earlier),
            DataPacketIngressAccounting {
                observed: 6,
                accepted: 3,
                rejected: 3,
                payload_bytes_admitted: 1328,
                data_arrived: 3,
            }
        );
        assert_eq!(
            earlier.delta_since(later),
            DataPacketIngressAccounting::default()
        );
    }

    #[test]
    fn drain_delivered_for_keeps_sibling_bytes_in_order() {
        use crate::streaming::connection::ConnectionId;
        use crate::streaming::manager::DeliveredApplicationBytes;

        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        let first = ConnectionId::new(1);
        let second = ConnectionId::new(2);
        manager
            .pending_delivered
            .push_back(DeliveredApplicationBytes {
                connection_id: first,
                bytes: vec![0xA1],
            });
        manager
            .pending_delivered
            .push_back(DeliveredApplicationBytes {
                connection_id: second,
                bytes: vec![0xB1],
            });
        manager
            .pending_delivered
            .push_back(DeliveredApplicationBytes {
                connection_id: first,
                bytes: vec![0xA2],
            });
        let owned = manager.drain_delivered_for(second);
        assert_eq!(owned.len(), 1);
        assert_eq!(owned[0].bytes, vec![0xB1]);
        assert_eq!(manager.pending_delivered_len(), 2);
        let rest = manager.drain_delivered();
        assert_eq!(rest.len(), 2);
        assert_eq!(rest[0].bytes, vec![0xA1]);
        assert_eq!(rest[1].bytes, vec![0xA2]);
    }

    fn established_pair() -> (
        StreamingManager,
        DestinationIdentity,
        RemoteDestination,
        crate::streaming::connection::ConnectionId,
        u32,
    ) {
        let local = destination(0x1520_0001);
        let remote_identity = destination(0x1520_0002);
        let remote = RemoteDestination {
            destination_hash: *remote_identity.id().as_hash().as_bytes(),
            signing_public_key: remote_identity.destination().signing_key().clone(),
            static_public_key: remote_identity.static_public_bytes(),
        };
        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        let ConnectOutcome::SynSent {
            connection_id,
            receive_stream_id,
            ..
        } = manager
            .connect(
                &local,
                &remote,
                LOCAL_PORT,
                REMOTE_PORT,
                super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
                NOW_MS,
                &mut ChaCha8Rng::seed_from_u64(0x1520_0003),
            )
            .expect("connect")
        else {
            panic!("expected outbound SYN");
        };
        manager.drain_outbound();
        let connection = manager
            .get_connection_mut(connection_id)
            .expect("connection");
        connection.set_remote_stream_id(REMOTE_STREAM_ID);
        connection
            .transition_established(super::DEFAULT_ADVERTISED_MAX_PAYLOAD.into(), NOW_MS)
            .expect("established connection");
        (manager, local, remote, connection_id, receive_stream_id)
    }

    #[test]
    fn duplicate_data_schedules_immediate_coalesced_ack() {
        // A duplicate must re-arm the standalone ACK
        // immediately (coalesced), otherwise a single lost ACK
        // strands the sender window forever.
        let (mut manager, local, remote, _connection_id, receive_stream_id) = established_pair();
        let first = raw_data_packet(receive_stream_id, REMOTE_STREAM_ID, 1);
        manager
            .process_inbound_packet(
                &first,
                &remote.destination_hash,
                &local,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS,
            )
            .expect("first delivery");
        // Delayed-ACK deadline is in the future: nothing due now.
        assert!(manager.poll_acks(NOW_MS).is_empty());
        assert_eq!(manager.pending_ack_count(), 1);
        // The duplicate re-arms the deadline to now.
        manager
            .process_inbound_packet(
                &first,
                &remote.destination_hash,
                &local,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS + 10,
            )
            .expect("duplicate observation");
        assert_eq!(manager.pending_ack_count(), 1);
        let acks = manager.poll_acks(NOW_MS + 10);
        assert_eq!(acks.len(), 1, "duplicate must trigger one coalesced ACK");
        assert_eq!(manager.pending_ack_count(), 0);
    }

    fn raw_ack_only_packet(send_stream_id: u32, receive_stream_id: u32) -> Vec<u8> {
        encode_streaming_packet(
            &StreamingPacketBuilder {
                send_stream_id,
                receive_stream_id,
                sequence_num: 0,
                ack_through: 0,
                nacks: Vec::new(),
                resend_delay: 0,
                flags: StreamingFlags::empty(),
                option_bytes: Vec::new(),
                payload: Vec::new(),
            },
            StreamingSendLimit::default(),
        )
        .expect("ack-only packet encoding")
    }

    fn raw_data_packet_with_immediate_ack_request(
        send_stream_id: u32,
        receive_stream_id: u32,
        sequence: u32,
    ) -> Vec<u8> {
        encode_streaming_packet(
            &StreamingPacketBuilder {
                send_stream_id,
                receive_stream_id,
                sequence_num: sequence,
                ack_through: 0,
                nacks: Vec::new(),
                resend_delay: 0,
                flags: StreamingFlags::new(i2pr_proto::streaming::FLAG_DELAY_REQUESTED)
                    .expect("delay-requested flags"),
                option_bytes: 0_u16.to_be_bytes().to_vec(),
                payload: vec![sequence as u8],
            },
            StreamingSendLimit::default(),
        )
        .expect("data packet encoding")
    }

    /// Fills a connection's inbound buffer up to its cap with
    /// maximum-size in-order payloads and returns the number of
    /// packets it took.
    fn fill_inbound_buffer_to_cap(
        manager: &mut StreamingManager,
        local: &DestinationIdentity,
        receive_stream_id: u32,
    ) -> (usize, usize) {
        let connection_id = manager.lookup_outbound(receive_stream_id).unwrap();
        let peer_hash = *manager
            .get_connection(connection_id)
            .unwrap()
            .peer_destination_hash();
        let window = manager.config().max_recv_window_packets as usize;
        let per_packet = crate::streaming::config::MAX_PACKET_PAYLOAD_BYTES;
        for sequence in 1..=(window as u32) {
            let packet = raw_data_packet_with_payload(
                receive_stream_id,
                REMOTE_STREAM_ID,
                sequence,
                per_packet,
            );
            manager
                .process_inbound_packet(&packet, &peer_hash, local, REMOTE_PORT, LOCAL_PORT, NOW_MS)
                .expect("in-order delivery");
        }
        (window, per_packet)
    }

    #[test]
    fn ack_is_emitted_while_the_application_has_not_drained() {
        // (Fail-before test): the receiver-ACK contract is
        // transport-state based, never application-drain based. A
        // connection whose inbound buffer is at its cap must still
        // acknowledge the data it received.
        //
        // Reference contract, read at the exact pins: i2pd 2.61.0
        // schedules the acknowledgement when a packet is received and
        // still calls `SendQuickAck()` when it *drops* an overflow
        // packet (`libi2pd/Streaming.cpp:256-269`, `:289-300`); I2P
        // Java 2.13.0 schedules the acknowledgement when
        // `messageReceived` reports a new in-sequence packet and calls
        // `ackImmediately()` on inbound-buffer overflow
        // (`.../impl/ConnectionPacketHandler.java:145-161`, `:180-236`).
        // Neither withholds an acknowledgement because the local
        // application has not read the bytes.
        //
        // This is the negative control: before the drain gate was
        // removed, `poll_acks` snoozed the deadline while the
        // connection was over cap.
        let (mut manager, local, _remote, connection_id, receive_stream_id) = established_pair();
        let cap = manager.delivered_cap_bytes();
        assert!(cap > 0);
        let (window, per_packet) =
            fill_inbound_buffer_to_cap(&mut manager, &local, receive_stream_id);
        assert_eq!(cap, window * per_packet);
        assert_eq!(manager.pending_bytes_for(connection_id), cap);
        assert!(manager.delivered_over_cap(connection_id));
        // The application has not drained a single byte.
        assert_eq!(manager.pending_delivered_len(), window);
        assert_eq!(manager.pending_bytes_for(connection_id), cap);

        // The acknowledgement is emitted anyway.
        let acks = manager.poll_acks(NOW_MS + 60_000);
        assert_eq!(
            acks.len(),
            1,
            "an ACK must be emitted while the application has not drained"
        );
        assert_eq!(manager.pending_ack_count(), 0);
    }

    #[test]
    fn over_cap_connection_still_emits_the_standalone_ack() {
        // The drain-gated snooze is gone. The standalone
        // ACK deadline fires on schedule regardless of the local
        // inbound buffer, and the drain is not what releases it.
        let (mut manager, local, _remote, connection_id, receive_stream_id) = established_pair();
        let cap = manager.delivered_cap_bytes();
        let (window, _) = fill_inbound_buffer_to_cap(&mut manager, &local, receive_stream_id);
        assert_eq!(manager.pending_bytes_for(connection_id), cap);
        assert!(manager.delivered_over_cap(connection_id));

        let acks = manager.poll_acks(NOW_MS + 60_000);
        assert_eq!(acks.len(), 1, "the standalone ACK must not be snoozed");
        assert_eq!(manager.pending_ack_count(), 0);

        // Draining is still the application-visible backpressure
        // signal, and it is what re-opens the inbound buffer.
        let drained = manager.drain_delivered();
        assert_eq!(drained.len(), window);
        assert_eq!(manager.pending_bytes_for(connection_id), 0);
        assert!(!manager.delivered_over_cap(connection_id));
    }

    #[test]
    fn send_data_piggybacks_the_real_ack_while_over_cap() {
        // The piggybacked acknowledgement is never
        // replaced by `NO_ACK`. Drain gating suppressed it while the
        // connection held more undrained bytes than its cap, coupling
        // the acknowledgement to local application drain.
        use i2pr_proto::streaming::FLAG_NO_ACK;

        let (mut manager, local, remote, connection_id, receive_stream_id) = established_pair();
        let window = manager.config().max_recv_window_packets as usize;
        let (_, _) = fill_inbound_buffer_to_cap(&mut manager, &local, receive_stream_id);
        assert!(manager.delivered_over_cap(connection_id));
        let request = manager
            .send_data(
                connection_id,
                &local,
                &remote,
                LOCAL_PORT,
                REMOTE_PORT,
                b"reply",
                NOW_MS + 5,
            )
            .expect("send while the inbound buffer is full");
        let envelope = decode_client_payload(
            &request.application_payload,
            i2pr_proto::streaming::MAX_CLIENT_PAYLOAD_BYTES,
        )
        .expect("client payload");
        let (packet, _) = decode_streaming_packet(
            &envelope.payload,
            i2pr_proto::streaming::StreamingReceiveLimit::default(),
            i2pr_proto::streaming::StreamingOptionDecodeContext::anonymous(),
        )
        .expect("streaming packet");
        assert_eq!(
            packet.flags.bits() & FLAG_NO_ACK,
            0,
            "the piggybacked acknowledgement must never be suppressed"
        );
        assert_eq!(
            packet.ack_through, window as u32,
            "the piggyback must carry the real acknowledgement ceiling"
        );
        assert_eq!(
            manager.pending_ack_count(),
            0,
            "the piggyback satisfies any pending standalone ACK"
        );
    }

    #[test]
    fn over_cap_inbound_payload_is_dropped_and_the_peer_is_choked() {
        // The inbound-buffer bound is a *drop* bound. The
        // payload that would exceed it is not admitted to the receive
        // window (so the acknowledgement ceiling does not advance and
        // the peer will retransmit), and the peer is choked with the
        // reference's own `DELAY_REQUESTED` vocabulary.
        //
        // Reference contract: i2pd deletes the overflow packet, sets
        // `m_IsChoking3`, and still calls `SendQuickAck()`
        // (`libi2pd/Streaming.cpp:256-269`); I2P Java drops the packet
        // and calls `setChoking(true)`, which calls `ackImmediately()`
        // (`.../impl/ConnectionPacketHandler.java:145-161`).
        use i2pr_proto::streaming::{DELAY_CHOKE, FLAG_DELAY_REQUESTED};

        let (mut manager, local, remote, connection_id, receive_stream_id) = established_pair();
        let cap = manager.delivered_cap_bytes();
        let (window, per_packet) =
            fill_inbound_buffer_to_cap(&mut manager, &local, receive_stream_id);
        assert_eq!(manager.pending_bytes_for(connection_id), cap);
        let delivered_before = manager.pending_delivered_len();
        assert_eq!(delivered_before, window);

        // The next in-order payload does not fit.
        let overflow = raw_data_packet_with_payload(
            receive_stream_id,
            REMOTE_STREAM_ID,
            window as u32 + 1,
            per_packet,
        );
        manager
            .process_inbound_packet(
                &overflow,
                &remote.destination_hash,
                &local,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS,
            )
            .expect("overflow observation");

        // The payload was dropped: it reached neither the application
        // nor the delivered-byte accounting.
        assert_eq!(
            manager.pending_delivered_len(),
            delivered_before,
            "the over-cap payload must not reach the application"
        );
        assert_eq!(
            manager.pending_bytes_for(connection_id),
            cap,
            "the over-cap payload must not be accounted as delivered"
        );
        // The peer is choked.
        assert!(
            manager.is_choking(connection_id),
            "the peer must be choked while the inbound buffer is full"
        );

        // The next outbound packet for the connection carries the
        // reference's choke vocabulary.
        let acks = manager.poll_acks(NOW_MS + 60_000);
        assert_eq!(acks.len(), 1, "the ACK is still emitted after a drop");
        let envelope = decode_client_payload(
            &acks[0].application_payload,
            i2pr_proto::streaming::MAX_CLIENT_PAYLOAD_BYTES,
        )
        .expect("client payload");
        let (packet, _) = decode_streaming_packet(
            &envelope.payload,
            i2pr_proto::streaming::StreamingReceiveLimit::default(),
            i2pr_proto::streaming::StreamingOptionDecodeContext::anonymous(),
        )
        .expect("streaming packet");
        assert_ne!(
            packet.flags.bits() & FLAG_DELAY_REQUESTED,
            0,
            "the choke must ride on the outbound packet"
        );
        assert_eq!(
            packet.options.delay_requested,
            Some(DELAY_CHOKE),
            "the choke must use the reference's choke delay"
        );
        // The choke is released once it has been carried.
        assert!(!manager.is_choking(connection_id));
    }

    #[test]
    fn immediate_ack_request_is_honoured() {
        // Regression matrix: an explicit immediate-ACK
        // request (delay value 0) is honoured on the reference's
        // schedule — it is emitted at once, not deferred to the
        // delayed-ACK deadline.
        let (mut manager, local, remote, _connection_id, receive_stream_id) = established_pair();
        let packet =
            raw_data_packet_with_immediate_ack_request(receive_stream_id, REMOTE_STREAM_ID, 1);
        manager
            .process_inbound_packet(
                &packet,
                &remote.destination_hash,
                &local,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS,
            )
            .expect("immediate-ack delivery");
        let queued = manager.drain_outbound();
        assert_eq!(
            queued.len(),
            1,
            "an immediate-ACK request must be answered at once"
        );
        assert_eq!(
            queued[0].sequence, 0,
            "the immediate ACK is an ACK-only packet"
        );
        assert_eq!(
            manager.pending_ack_count(),
            0,
            "the immediate ACK must not also arm the delayed deadline"
        );
    }

    #[test]
    fn ack_only_packet_never_schedules_an_ack() {
        // Regression matrix: no ACK-of-ACK loop. The
        // plain-ACK control form (sequence 0 without SYNCHRONIZE)
        // never enters the application receive window and never
        // schedules an acknowledgement.
        let (mut manager, local, remote, _connection_id, receive_stream_id) = established_pair();
        let packet = raw_ack_only_packet(receive_stream_id, REMOTE_STREAM_ID);
        manager
            .process_inbound_packet(
                &packet,
                &remote.destination_hash,
                &local,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS,
            )
            .expect("ack-only observation");
        assert_eq!(manager.pending_ack_count(), 0);
        assert!(manager.drain_outbound().is_empty());
        assert!(manager.poll_acks(NOW_MS + 60_000).is_empty());
    }

    #[test]
    fn plan487_four_stage_attribution_counts_each_stage_independently() {
        // The four DATA-phase stages are counted by their
        // own counters and none is inferred from another.
        //
        // Stage 1 (manager arrival): inbound DATA that reached the
        // application receive window as new data.
        // Stage 2 (ACK generated): acknowledgements the manager
        // produced, with `no_ack_emitted` as a permanent negative
        // control.
        let (mut manager, local, remote, _connection_id, receive_stream_id) = established_pair();
        let before_ingress = manager.data_packet_ingress();
        let before_ack = manager.ack_generation();

        let packet = raw_data_packet_with_payload(
            receive_stream_id,
            REMOTE_STREAM_ID,
            1,
            crate::streaming::config::MAX_PACKET_PAYLOAD_BYTES,
        );
        manager
            .process_inbound_packet(
                &packet,
                &remote.destination_hash,
                &local,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS,
            )
            .expect("in-order delivery");

        let ingress = manager.data_packet_ingress().delta_since(before_ingress);
        assert_eq!(ingress.observed, 1);
        assert_eq!(ingress.accepted, 1);
        assert_eq!(ingress.rejected, 0);
        assert_eq!(
            ingress.data_arrived, 1,
            "stage 1 (manager arrival) must count the new DATA"
        );
        assert_eq!(ingress.payload_bytes_admitted, 2048);

        let ack = manager.ack_generation().delta_since(before_ack);
        assert_eq!(
            ack.generated, 1,
            "stage 2 (ACK generated) must count the produced acknowledgement"
        );
        assert_eq!(
            ack.no_ack_emitted, 0,
            "Plan 487 WP1 removed the NO_ACK suppression; the control must stay zero"
        );
        assert_eq!(ack.generated_after_drop, 0);

        // A control packet is accepted but is not a manager arrival.
        let before_ingress = manager.data_packet_ingress();
        let control = raw_ack_only_packet(receive_stream_id, REMOTE_STREAM_ID);
        manager
            .process_inbound_packet(
                &control,
                &remote.destination_hash,
                &local,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS,
            )
            .expect("control observation");
        let ingress = manager.data_packet_ingress().delta_since(before_ingress);
        assert_eq!(ingress.accepted, 1);
        assert_eq!(
            ingress.data_arrived, 0,
            "a control packet is not a manager arrival"
        );
    }

    #[test]
    fn remove_connection_purges_undrained_accounting() {
        let (mut manager, local, remote, connection_id, receive_stream_id) = established_pair();
        let first = raw_data_packet(receive_stream_id, REMOTE_STREAM_ID, 1);
        manager
            .process_inbound_packet(
                &first,
                &remote.destination_hash,
                &local,
                REMOTE_PORT,
                LOCAL_PORT,
                NOW_MS,
            )
            .expect("delivery");
        assert_eq!(manager.pending_bytes_for(connection_id), 1);
        assert_eq!(manager.pending_delivered_len(), 1);
        manager.remove_connection(connection_id);
        assert_eq!(manager.pending_bytes_for(connection_id), 0);
        assert_eq!(manager.pending_delivered_len(), 0);
    }

    mod stream_tunnel_retry {
        use super::super::DEFAULT_ADVERTISED_MAX_PAYLOAD;
        use super::super::StreamingManagerError;
        use super::*;
        use crate::lease_selection::{LeaseSelectionPolicy, LeaseSelector};
        use crate::streaming::manager::RebindDroppedLeaseOutcome;
        use crate::streaming::transport::OutboundPacketKind;
        use i2pr_crypto::RouterIdentityBundle;
        use i2pr_proto::{
            CryptoKeyType, Date32, Hash, Lease2, LeaseSet2, LeaseSet2EncryptionKey, LeaseSet2Flags,
            LeaseSet2Header, Mapping, SignatureValue,
        };

        const NOW_SECONDS: u32 = 1_000;

        fn remote_ls2(seed: u64, tunnel_ids: &[u32]) -> LeaseSet2 {
            let mut rng = ChaCha8Rng::seed_from_u64(seed);
            let bundle = RouterIdentityBundle::generate(&mut rng).expect("bundle");
            let leases = tunnel_ids
                .iter()
                .map(|&tunnel_id| {
                    Lease2::new(
                        Hash::from_bytes([tunnel_id as u8; 32]),
                        tunnel_id,
                        Date32::from_seconds(5_000),
                    )
                })
                .collect();
            let header = LeaseSet2Header::new(
                i2pr_proto::Destination::new(bundle.identity().key_and_cert().clone())
                    .expect("destination"),
                NOW_SECONDS,
                4_000,
                LeaseSet2Flags::from_raw(0),
            )
            .expect("header");
            let encryption_keys = vec![
                LeaseSet2EncryptionKey::new(CryptoKeyType::X25519, vec![0x55; 32]).expect("key"),
            ];
            let placeholder_signature =
                SignatureValue::new(i2pr_crypto::ROUTER_SIGNING_KEY_TYPE, vec![0u8; 64])
                    .expect("placeholder");
            LeaseSet2::new(
                header,
                Mapping::empty(),
                encryption_keys,
                leases,
                placeholder_signature,
            )
            .expect("ls2")
        }

        fn lease_policy(ls2: &LeaseSet2) -> LeaseSelectionPolicy {
            let destination_hash = ls2.destination().hash().expect("hash");
            LeaseSelectionPolicy::try_new(destination_hash, 60).expect("policy")
        }

        #[test]
        fn stream_tunnel_retry_after_unanswered_syn_uses_next_lease() {
            let local = destination(0x0591_0001);
            let remote_identity = destination(0x0591_0002);
            let remote = RemoteDestination {
                destination_hash: *remote_identity.id().as_hash().as_bytes(),
                signing_public_key: remote_identity.destination().signing_key().clone(),
                static_public_key: remote_identity.static_public_bytes(),
            };
            let ls2 = remote_ls2(0x0591_0010, &[1, 2, 4]);
            let policy = lease_policy(&ls2);
            let mut manager = StreamingManager::new(StreamingConfig::balanced());
            let ConnectOutcome::SynSent { connection_id, .. } = manager
                .connect(
                    &local,
                    &remote,
                    LOCAL_PORT,
                    REMOTE_PORT,
                    DEFAULT_ADVERTISED_MAX_PAYLOAD,
                    NOW_MS,
                    &mut ChaCha8Rng::seed_from_u64(0x0591_0011),
                )
                .expect("connect")
            else {
                panic!("expected SYN");
            };
            manager.drain_outbound();
            let outcome = manager
                .rebind_dropped_lease(connection_id, &ls2, &policy, 1, NOW_SECONDS, NOW_MS + 1)
                .expect("rebind");
            let RebindDroppedLeaseOutcome::Rebound {
                selected_lease,
                resend_count,
            } = outcome
            else {
                panic!("expected rebound");
            };
            assert_eq!(selected_lease.tunnel_id, 2);
            assert_eq!(resend_count, 1);
            let resent = manager.drain_outbound();
            assert_eq!(resent.len(), 1);
            assert_eq!(resent[0].kind, OutboundPacketKind::Syn);
            assert_eq!(resent[0].sequence, 0);
        }

        #[test]
        fn stream_tunnel_retry_omits_acknowledged_sequences() {
            let (mut manager, local, connection_id, receive_stream_id) =
                established_outbound(0x0591_0020);
            let remote_identity = destination(0x0591_0020 ^ 0x00FF_00FF);
            let remote = RemoteDestination {
                destination_hash: *remote_identity.id().as_hash().as_bytes(),
                signing_public_key: remote_identity.destination().signing_key().clone(),
                static_public_key: remote_identity.static_public_bytes(),
            };
            let ls2 = remote_ls2(0x0591_0021, &[10, 20]);
            let policy = lease_policy(&ls2);
            manager
                .send_data(
                    connection_id,
                    &local,
                    &remote,
                    LOCAL_PORT,
                    REMOTE_PORT,
                    b"one",
                    NOW_MS,
                )
                .expect("first data");
            manager
                .send_data(
                    connection_id,
                    &local,
                    &remote,
                    LOCAL_PORT,
                    REMOTE_PORT,
                    b"two",
                    NOW_MS + 1,
                )
                .expect("second data");
            manager.drain_outbound();
            let ack_packet = encode_streaming_packet(
                &StreamingPacketBuilder {
                    send_stream_id: receive_stream_id,
                    receive_stream_id: REMOTE_STREAM_ID,
                    sequence_num: 99,
                    ack_through: 1,
                    nacks: Vec::new(),
                    resend_delay: 0,
                    flags: StreamingFlags::empty(),
                    option_bytes: Vec::new(),
                    payload: Vec::new(),
                },
                StreamingSendLimit::default(),
            )
            .expect("ack packet");
            manager
                .process_inbound_packet(
                    &ack_packet,
                    &remote.destination_hash,
                    &local,
                    REMOTE_PORT,
                    LOCAL_PORT,
                    NOW_MS + 2,
                )
                .expect("peer ack");
            assert_eq!(manager.tracked_retransmit_count(), 1);
            let outcome = manager
                .rebind_dropped_lease(connection_id, &ls2, &policy, 10, NOW_SECONDS, NOW_MS + 3)
                .expect("rebind");
            let RebindDroppedLeaseOutcome::Rebound { resend_count, .. } = outcome else {
                panic!("expected rebound");
            };
            assert_eq!(resend_count, 1);
            let sequences: Vec<u32> = manager
                .drain_outbound()
                .into_iter()
                .map(|request| request.sequence)
                .collect();
            assert_eq!(sequences, vec![2]);
        }

        #[test]
        fn stream_tunnel_retry_fourth_drop_fails_stream() {
            let local = destination(0x0591_0030);
            let remote_identity = destination(0x0591_0031);
            let remote = RemoteDestination {
                destination_hash: *remote_identity.id().as_hash().as_bytes(),
                signing_public_key: remote_identity.destination().signing_key().clone(),
                static_public_key: remote_identity.static_public_bytes(),
            };
            let ls2 = remote_ls2(0x0591_0032, &[1, 2, 3, 4, 5]);
            let policy = lease_policy(&ls2);
            let mut manager = StreamingManager::new(StreamingConfig::balanced());
            let ConnectOutcome::SynSent { connection_id, .. } = manager
                .connect(
                    &local,
                    &remote,
                    LOCAL_PORT,
                    REMOTE_PORT,
                    DEFAULT_ADVERTISED_MAX_PAYLOAD,
                    NOW_MS,
                    &mut ChaCha8Rng::seed_from_u64(0x0591_0033),
                )
                .expect("connect")
            else {
                panic!("expected SYN");
            };
            manager.drain_outbound();
            for failed in [1_u32, 2, 3] {
                manager
                    .rebind_dropped_lease(
                        connection_id,
                        &ls2,
                        &policy,
                        failed,
                        NOW_SECONDS,
                        NOW_MS + failed as u64,
                    )
                    .expect("rebind within budget");
                let _ = manager.drain_outbound();
            }
            let error = manager
                .rebind_dropped_lease(connection_id, &ls2, &policy, 4, NOW_SECONDS, NOW_MS + 9)
                .expect_err("fourth loss exhausts the budget");
            assert!(matches!(
                error,
                StreamingManagerError::LeaseReplacementsExhausted
            ));
            assert!(manager.drain_outbound().is_empty());
        }

        #[test]
        fn stream_tunnel_retry_selects_lowest_remaining_tunnel_id() {
            let ls2 = remote_ls2(0x0591_0040, &[5, 2, 8]);
            let policy = lease_policy(&ls2);
            let selected = LeaseSelector::new()
                .select_lowest_excluding(&ls2, &policy, NOW_SECONDS, 5)
                .expect("selection");
            assert_eq!(selected.tunnel_id, 2);
        }
    }

    #[test]
    fn build_probe_syn_request_allocates_fresh_receive_id_without_queueing() {
        let local = destination(0x1360_0001);
        let remote_identity = destination(0x1360_0002);
        let remote = RemoteDestination {
            destination_hash: *remote_identity.id().as_hash().as_bytes(),
            signing_public_key: remote_identity.destination().signing_key().clone(),
            static_public_key: remote_identity.static_public_bytes(),
        };
        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        let first = manager
            .build_probe_syn_request(
                &local,
                &remote,
                LOCAL_PORT,
                REMOTE_PORT,
                super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
            )
            .expect("first probe syn");
        let second = manager
            .build_probe_syn_request(
                &local,
                &remote,
                LOCAL_PORT,
                REMOTE_PORT,
                super::DEFAULT_ADVERTISED_MAX_PAYLOAD,
            )
            .expect("second probe syn");
        assert_ne!(first.receive_stream_id, 0);
        assert_ne!(second.receive_stream_id, 0);
        assert_ne!(first.receive_stream_id, second.receive_stream_id);
        assert_eq!(first.send_stream_id, 0);
        assert_eq!(second.send_stream_id, 0);
        assert_eq!(
            first.kind,
            crate::streaming::transport::OutboundPacketKind::Syn
        );
        assert_eq!(
            second.kind,
            crate::streaming::transport::OutboundPacketKind::Syn
        );
        assert_eq!(first.destination_hash, remote.destination_hash);
        assert_eq!(first.source_port, LOCAL_PORT);
        assert_eq!(first.destination_port, REMOTE_PORT);
        assert_eq!(manager.connection_count(), 0);
        assert_eq!(manager.tracked_retransmit_count(), 0);
        assert!(manager.drain_outbound().is_empty());
    }

    #[test]
    fn syn_response_originator_ring_records_observed_rejected_id_and_is_bounded() {
        use i2pr_proto::streaming::SYN_RESPONSE_FLAGS;

        let local = destination(0x1361_0001);
        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        assert_eq!(manager.syn_response_originator_total(), 0);
        let mut ids = Vec::new();
        for index in 0..10_u32 {
            let send_stream_id = 0x1111_0000 + index;
            ids.push(send_stream_id);
            let shaped = encode_streaming_packet(
                &StreamingPacketBuilder {
                    send_stream_id,
                    receive_stream_id: 0x2222_0000 + index,
                    sequence_num: 0,
                    ack_through: 0,
                    nacks: Vec::new(),
                    resend_delay: 0,
                    flags: StreamingFlags::new(SYN_RESPONSE_FLAGS).expect("response flags"),
                    option_bytes: Vec::new(),
                    payload: Vec::new(),
                },
                StreamingSendLimit::default(),
            )
            .expect("syn-response-shaped packet encoding");
            assert!(
                manager
                    .process_inbound_packet(
                        &shaped,
                        &[0_u8; 32],
                        &local,
                        REMOTE_PORT,
                        LOCAL_PORT,
                        NOW_MS
                    )
                    .is_err()
            );
            assert_eq!(
                manager
                    .syn_response_originator_ids_since(manager.syn_response_originator_total() - 1),
                vec![send_stream_id]
            );
        }
        assert_eq!(manager.syn_response_originator_total(), 10);
        assert_eq!(
            manager.syn_response_ingress(),
            SynResponseIngressAccounting {
                observed: 10,
                accepted: 0,
                rejected: 10,
            }
        );
        assert_eq!(
            manager.syn_response_originator_ids_since(0),
            ids[2..].to_vec()
        );
        assert_eq!(
            manager.syn_response_originator_ids_since(4),
            ids[4..].to_vec()
        );
        assert_eq!(manager.syn_response_originator_ids_since(9), vec![ids[9]]);
        assert!(manager.syn_response_originator_ids_since(10).is_empty());
        let data = raw_data_packet(0x3333_3333, 0x4444_4444, 7);
        let _ = manager.process_inbound_packet(
            &data,
            &[0_u8; 32],
            &local,
            REMOTE_PORT,
            LOCAL_PORT,
            NOW_MS,
        );
        assert_eq!(manager.syn_response_originator_total(), 10);
    }
}
