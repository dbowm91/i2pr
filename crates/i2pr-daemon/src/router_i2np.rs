//! Authenticated router-I2NP dispatch spine.
//!
//! The daemon-owned SSU2 runtime delivers authenticated inbound I2NP
//! through [`i2pr_runtime::Ssu2InboundI2np`]. This module owns the
//! single central dispatcher above the existing
//! [`crate::inbound_dispatch`] tunnel-payload helper plus the narrow
//! outbound router-delivery capability used by future tunnel/NetDB
//! plans.
//!
//! ```text
//! Ssu2InboundI2np { authenticated peer/link metadata, encoded message }
//!  -> bounded standard/short I2NP decode
//!  -> expiration/size/type validation
//!  -> typed dispatch outcome
//! ```
//!
//! Properties:
//!
//! - the authenticated peer/link identity travels with every outcome;
//!   no caller-supplied peer identity enters the live path;
//! - standard (16-byte) and short-transport (9-byte) headers are both
//!   accepted and explicitly classified; the obsolete 5-byte short-SSU
//!   header is rejected boundedly;
//! - expiration is validated against the supplied wall clock with a
//!   bounded future horizon; size is bounded by the transport
//!   boundary; unknown/unsupported bodies receive an explicit bounded
//!   disposition and never panic or retain unbounded state;
//! - outbound delivery resolves an already-established authenticated
//!   link through the existing `Ssu2RuntimeService::send_i2np` path
//!   with no task per delivery and no global router context leaking
//!   into tunnel/NetDB/client crates.
//!
//! Initial destinations:
//!
//! - `ShortTunnelBuild` / `OutboundTunnelBuildReply`: typed hook
//!   reserved for the build coordinator (no tunnel-build claim here);
//! - `TunnelData`: typed hook into the existing data-plane
//!   registry/`inbound_dispatch` seam;
//! - `DatabaseStore` / `DatabaseLookup` / `DatabaseSearchReply` /
//!   `DeliveryStatus`: typed router-control/NetDB hooks (live NetDB
//!   exchange is owned elsewhere);
//! - every other known body or unknown type byte: bounded explicit
//!   `Unsupported` disposition.
//!
//! `inbound_dispatch.rs` stays focused on recovered tunnel payloads;
//! this dispatcher sits above it and never duplicates its NetDB
//! normalization logic.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use i2pr_crypto::{OsRng, RouterIdentityBundle, router_identity_hash};
use i2pr_netdb::{
    BandwidthClass, CONTROLLED_ROUTER_VERSION, LocalRouterInfoBuilder, LookupKind, RouterHash,
    RouterInfoStore, controlled_router_options,
};
use i2pr_proto::{
    Date, Hash, I2npBody, I2npHeader, I2npMessage, Mapping, MessageType, RouterAddress, RouterInfo,
    SHORT_BUILD_RECORD_SIZE,
};
use i2pr_runtime::BandwidthGovernor;
use i2pr_runtime::{
    CancellationToken, ChildScope, IntroKey, Ssu2DialTarget, Ssu2Endpoint, Ssu2EstablishedLink,
    Ssu2IdentityMaterial, Ssu2LiveCapabilities, Ssu2PublicKey, Ssu2RouterAddress,
    Ssu2RuntimeConfig, Ssu2RuntimeDeadlines, Ssu2RuntimeLimits, Ssu2RuntimeService,
    Ssu2SendOutcome, Ssu2ServiceHandle, Ssu2SocketConfig, constants,
};
use i2pr_storage::{Ntcp2TransportIdentityMaterial, Ssu2TransportIdentityMaterial};
use i2pr_transport::{EncodedI2npMessage, LinkId, MAX_I2NP_MESSAGE_BYTES, PeerId};
use thiserror::Error;

use crate::config::{Ssu2Config, Ssu2QualificationProfile};

/// Largest encoded router-I2NP message accepted by the dispatcher.
///
/// Matches the transport boundary so no second buffering policy can
/// diverge from `send_i2np` admission.
pub const MAX_ROUTER_I2NP_BYTES: usize = MAX_I2NP_MESSAGE_BYTES;
/// Bounded future horizon for router-I2NP expiration.
///
/// Inbound expirations beyond `now + horizon` are rejected as
/// `FarFuture` rather than queued. The horizon comfortably covers the
/// controlled-loopback control exchange (driver uses `now + 60 s`)
/// while rejecting tunnel-style multi-hour horizons that never belong
/// on the direct router link.
pub const MAX_ROUTER_I2NP_FUTURE_MS: u64 = 15 * 60 * 1000;
/// Maximum outbound router-delivery timeout accepted by the narrow
/// capability. Keeps one delivery bounded without a per-delivery task.
pub const MAX_ROUTER_DELIVERY_TIMEOUT: Duration = Duration::from_secs(60);
/// Minimum outbound router-delivery timeout (nonzero).
pub const MIN_ROUTER_DELIVERY_TIMEOUT: Duration = Duration::from_millis(1);

/// Which I2NP header variant carried the dispatched message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouterI2npHeaderKind {
    /// 16-byte standard header with millisecond expiration.
    Standard,
    /// 9-byte NTCP2/SSU2 short-transport header with seconds expiration.
    ShortTransport,
}

/// Typed router-I2NP body classification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouterI2npKind {
    /// Short tunnel-build request.
    ShortTunnelBuild,
    /// Short tunnel-build reply.
    OutboundTunnelBuildReply,
    /// Tunnel data cell.
    TunnelData,
    /// RouterInfo/LeaseSet store.
    DatabaseStore,
    /// RouterInfo lookup.
    DatabaseLookup,
    /// NetDB search reply.
    DatabaseSearchReply,
    /// Delivery confirmation (preflight observable control).
    DeliveryStatus,
}

/// Typed outcome of one authenticated router-I2NP dispatch.
///
/// Every variant preserves the authenticated peer/link identity from
/// the live runtime handoff. Lengths are reported, never payloads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouterI2npOutcome {
    /// Short-build request/reply reserved for the tunnel
    /// coordinator. No build is attempted at this seam.
    TunnelBuildReserved {
        /// Which reserved build body arrived.
        kind: RouterI2npKind,
        /// Which header variant carried it.
        header: RouterI2npHeaderKind,
        /// Transport message identifier.
        message_id: u32,
        /// Validated expiration in milliseconds since the Unix epoch.
        expiration_ms: u64,
        /// Authenticated peer reference.
        peer: PeerId,
        /// Exact link the message arrived on.
        link_id: LinkId,
        /// Encoded length of the dispatched message.
        encoded_len: usize,
    },
    /// Peer-testing message. The answer owed to the peer is derived from
    /// this authenticated delivery, never from a caller-supplied identity.
    PeerTest {
        /// Which header variant carried it.
        header: RouterI2npHeaderKind,
        /// Transport message identifier.
        message_id: u32,
        /// Validated expiration in milliseconds since the Unix epoch.
        expiration_ms: u64,
        /// Identifier the responder echoes unchanged.
        peer_test_msg_id: u32,
        /// Opaque timestamp the responder echoes unchanged.
        peer_test_timestamp: u64,
        /// Authenticated peer reference.
        peer: PeerId,
        /// Exact link the message arrived on.
        link_id: LinkId,
        /// Encoded length of the dispatched message.
        encoded_len: usize,
    },
    /// TunnelData cell for the existing data-plane registry seam.
    TunnelData {
        /// Which header variant carried it.
        header: RouterI2npHeaderKind,
        /// Transport message identifier.
        message_id: u32,
        /// Validated expiration in milliseconds since the Unix epoch.
        expiration_ms: u64,
        /// Tunnel identifier carried by the cell body.
        tunnel_id: u32,
        /// Authenticated peer reference.
        peer: PeerId,
        /// Exact link the message arrived on.
        link_id: LinkId,
        /// Encoded length of the dispatched message.
        encoded_len: usize,
    },
    /// Direct router-control/NetDB message for future hooks.
    RouterControl {
        /// Which control body arrived.
        kind: RouterI2npKind,
        /// Which header variant carried it.
        header: RouterI2npHeaderKind,
        /// Transport message identifier.
        message_id: u32,
        /// Validated expiration in milliseconds since the Unix epoch.
        expiration_ms: u64,
        /// Authenticated peer reference.
        peer: PeerId,
        /// Exact link the message arrived on.
        link_id: LinkId,
        /// Encoded length of the dispatched message.
        encoded_len: usize,
        /// Identifier of the message this control body acknowledges,
        /// when the body carries one.
        ///
        /// The `DeliveryStatus` body already carries the
        /// acknowledged message id in
        /// [`i2pr_proto::DeliveryStatusMessage::message_id`]. The
        /// dispatcher used to discard it, so an inbound echo could
        /// not be attributed to the probe that caused it. The
        /// transport `message_id` above is a different identifier (the
        /// id of the message that *arrived*) and is left untouched.
        ///
        /// Every control body other than `DeliveryStatus` reports
        /// `None`; the classification of those bodies is unchanged.
        acknowledged_message_id: Option<u32>,
    },
    /// Bounded explicit disposition for unsupported/unknown bodies.
    /// Never a panic, never unbounded retention.
    Unsupported {
        /// I2NP type byte of the rejected body.
        type_byte: u8,
        /// Authenticated peer reference.
        peer: PeerId,
        /// Exact link the message arrived on.
        link_id: LinkId,
        /// Encoded length of the rejected message.
        encoded_len: usize,
    },
}

impl RouterI2npOutcome {
    /// Returns the authenticated peer preserved by this outcome.
    pub const fn peer(self) -> PeerId {
        match self {
            Self::TunnelBuildReserved { peer, .. }
            | Self::PeerTest { peer, .. }
            | Self::TunnelData { peer, .. }
            | Self::RouterControl { peer, .. }
            | Self::Unsupported { peer, .. } => peer,
        }
    }

    /// Returns the exact link preserved by this outcome.
    pub const fn link_id(self) -> LinkId {
        match self {
            Self::TunnelBuildReserved { link_id, .. }
            | Self::PeerTest { link_id, .. }
            | Self::TunnelData { link_id, .. }
            | Self::RouterControl { link_id, .. }
            | Self::Unsupported { link_id, .. } => link_id,
        }
    }

    /// Returns the decoded transport message ID where the outcome carries one.
    pub const fn message_id(self) -> Option<u32> {
        match self {
            Self::TunnelBuildReserved { message_id, .. }
            | Self::PeerTest { message_id, .. }
            | Self::TunnelData { message_id, .. }
            | Self::RouterControl { message_id, .. } => Some(message_id),
            Self::Unsupported { .. } => None,
        }
    }

    /// Returns the encoded length carried by this outcome.
    pub const fn encoded_len(self) -> usize {
        match self {
            Self::TunnelBuildReserved { encoded_len, .. }
            | Self::PeerTest { encoded_len, .. }
            | Self::TunnelData { encoded_len, .. }
            | Self::RouterControl { encoded_len, .. }
            | Self::Unsupported { encoded_len, .. } => encoded_len,
        }
    }

    /// Returns the identifier of the message this outcome
    /// acknowledges, when the body carries one.
    ///
    /// Only a `DeliveryStatus` body names the message it
    /// acknowledges. The value is the acknowledged message id, never
    /// the transport `message_id` of the arriving message. `None`
    /// means the outcome carries no acknowledgement, so it is not
    /// evidence for anything.
    pub const fn acknowledged_message_id(self) -> Option<u32> {
        match self {
            Self::RouterControl {
                acknowledged_message_id,
                ..
            } => acknowledged_message_id,
            _ => None,
        }
    }
}

/// Bounded dispatcher failures.
#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum RouterI2npError {
    /// No bytes were supplied.
    #[error("router I2NP message must not be empty")]
    Empty,
    /// The encoded message exceeds the transport boundary.
    #[error("router I2NP message exceeds its bound")]
    TooLarge {
        /// Supplied encoded length.
        actual: usize,
        /// Transport boundary maximum.
        maximum: usize,
    },
    /// Neither the standard nor the short-transport decoder accepted
    /// the bytes.
    #[error("router I2NP decoding failed: {0}")]
    Codec(String),
    /// The message expiration is in the past or undefined.
    #[error("router I2NP message is expired")]
    Expired,
    /// The message expiration exceeds the bounded future horizon.
    #[error("router I2NP expiration exceeds its horizon")]
    FarFuture,
}

/// Narrow typed handoff carrying the already-decoded transit bodies
/// from the single canonical router-I2NP decode.
///
/// The struct is derived directly from the canonical decoded
/// [`I2npMessage`] inside
/// [`dispatch_router_i2np_with_transit_bodies`]; it performs no
/// second decode, retains no unbounded queue, and logs no payload.
/// Ordinary callers that only need [`RouterI2npOutcome`] keep using
/// [`dispatch_router_i2np`] and never retain these bytes.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct TransitInboundBodies {
    /// Exact count-prefixed STBM body expected by
    /// `process_short_build_message` (`[count] + records`). Present
    /// only for `ShortTunnelBuild`; never for
    /// `OutboundTunnelBuildReply`.
    pub short_build_body: Option<Vec<u8>>,
    /// Bounded copy of the inbound `TunnelData` cell. Present only
    /// for `TunnelData`.
    pub tunnel_data_cell: Option<i2pr_proto::TunnelDataMessage>,
    /// Bounded TunnelGateway ingress parts. Present only for
    /// `TunnelGateway`.
    pub tunnel_gateway: Option<TransitGatewayParts>,
    /// Bounded opaque payload of an inbound `Garlic` message.
    /// Present only for `Garlic`. The transit service may unwrap
    /// a Noise-N router garlic (a creator-routed build request
    /// the reference garlic-wrapped because its own outbound
    /// tunnel endpoint differs from this hop) and dispatch the
    /// inner short-build body; every other garlic keeps the
    /// existing `Unsupported` outcome untouched.
    pub garlic_opaque: Option<Vec<u8>>,
}

/// Bounded TunnelGateway ingress parts derived from the single
/// canonical decode.
#[derive(Debug, Eq, PartialEq)]
pub struct TransitGatewayParts {
    /// Destination tunnel identifier carried by the gateway body.
    pub tunnel_id: u32,
    /// Complete encoded nested standard I2NP message the gateway
    /// carries.
    pub nested: Vec<u8>,
}

/// Owned DatabaseStore/DatabaseLookup body extracted from the same authenticated bounded decode.
/// It intentionally has no Debug implementation because DatabaseStore can carry raw record bytes.
pub enum FloodfillControlBody {
    DatabaseStore(i2pr_proto::DatabaseStoreMessage),
    DatabaseLookup(i2pr_proto::DatabaseLookupMessage),
}

/// Narrow borrowed transit-build view (an architecture
/// constraint).
///
/// The body slice is the exact count-prefixed STBM body expected by
/// `process_short_build_message`, bounded by existing I2NP limits,
/// with the authenticated `peer` / `link_id` attached to the same
/// decoded message.
#[derive(Debug, Eq, PartialEq)]
pub struct RouterI2npTransitBuild<'a> {
    /// Exact count-prefixed STBM body bytes.
    pub body: &'a [u8],
    /// Transport message identifier.
    pub message_id: u32,
    /// Validated expiration in milliseconds since the Unix epoch.
    pub expiration_ms: u64,
    /// Authenticated peer reference.
    pub peer: PeerId,
    /// Exact link the message arrived on.
    pub link_id: LinkId,
}

/// One canonical bounded decode of an authenticated router message. The
/// normal daemon owner shares this value with NetDB, tunnel, and service
/// consumers so each one observes the same peer/link attribution.
pub struct DecodedRouterI2np {
    message: Option<I2npMessage>,
    outcome: RouterI2npOutcome,
}

impl DecodedRouterI2np {
    /// Returns the decoded standard or short-transport message, if its type
    /// is recognized and supported by the codec.
    pub fn message(&self) -> Option<&I2npMessage> {
        self.message.as_ref()
    }

    /// Returns the typed admission and dispatch classification.
    pub const fn outcome(&self) -> RouterI2npOutcome {
        self.outcome
    }
}

/// Decodes one authenticated message once for all normal router consumers.
pub fn decode_authenticated_router_i2np(
    inbound: &i2pr_runtime::Ssu2InboundI2np,
    now_ms: u64,
) -> Result<DecodedRouterI2np, RouterI2npError> {
    let (message, outcome) =
        dispatch_inner_parts(inbound.peer, inbound.link_id, &inbound.bytes, now_ms)?;
    Ok(DecodedRouterI2np { message, outcome })
}

/// Projects the NetDB control bodies from the canonical decoded message.
pub fn floodfill_body_from_message(message: Option<&I2npMessage>) -> Option<FloodfillControlBody> {
    match message.map(I2npMessage::body) {
        Some(I2npBody::DatabaseStore(message)) => {
            Some(FloodfillControlBody::DatabaseStore((**message).clone()))
        }
        Some(I2npBody::DatabaseLookup(message)) => {
            Some(FloodfillControlBody::DatabaseLookup((**message).clone()))
        }
        _ => None,
    }
}

/// Dispatches one authenticated inbound I2NP message.
///
/// The caller passes the live [`i2pr_runtime::Ssu2InboundI2np`]
/// handoff by reference so the authenticated peer/link identity
/// cannot be substituted. `now_ms` is wall-clock milliseconds since
/// the Unix epoch. The function decodes standard first, then
/// short-transport, validates expiration/size/type, and returns the
/// typed outcome. Unknown type bytes and known-but-unsupported bodies
/// return `Ok(Unsupported)`; only malformed/expired/oversized inputs
/// return `Err`.
pub fn dispatch_router_i2np(
    inbound: &i2pr_runtime::Ssu2InboundI2np,
    now_ms: u64,
) -> Result<RouterI2npOutcome, RouterI2npError> {
    dispatch_router_i2np_parts(inbound.peer, inbound.link_id, &inbound.bytes, now_ms)
}

/// Dispatches one authenticated I2NP message from any router transport through
/// the same bounded decoder used by the SSU2 owner.
pub fn dispatch_router_i2np_parts(
    peer: PeerId,
    link_id: LinkId,
    bytes: &[u8],
    now_ms: u64,
) -> Result<RouterI2npOutcome, RouterI2npError> {
    dispatch_inner_parts(peer, link_id, bytes, now_ms).map(|(_, outcome)| outcome)
}

#[allow(dead_code)]
fn transit_build_view<'a>(
    body: &'a [u8],
    message_id: u32,
    expiration_ms: u64,
    peer: PeerId,
    link_id: LinkId,
) -> RouterI2npTransitBuild<'a> {
    RouterI2npTransitBuild {
        body,
        message_id,
        expiration_ms,
        peer,
        link_id,
    }
}

/// Dispatches one authenticated inbound I2NP message and derives the
/// narrow transit bodies from the same single canonical decode.
///
/// The returned [`TransitInboundBodies`] are derived from the exact
/// decoded [`I2npMessage`] that produced the outcome; no second
/// decoder runs. `short_build_body` is present only for inbound
/// `ShortTunnelBuild` (never for `OutboundTunnelBuildReply`);
/// malformed/expired/far-future input returns `Err` before transit
/// sees any body.
pub fn dispatch_router_i2np_with_transit_bodies(
    inbound: &i2pr_runtime::Ssu2InboundI2np,
    now_ms: u64,
) -> Result<(RouterI2npOutcome, TransitInboundBodies), RouterI2npError> {
    let (message, outcome) = dispatch_inner(inbound, now_ms)?;
    let mut bodies = TransitInboundBodies::default();
    let Some(message) = message.as_ref() else {
        return Ok((outcome, bodies));
    };
    match message.body() {
        I2npBody::ShortTunnelBuild(records) => {
            let expected =
                usize::from(records.count()).saturating_mul(usize::from(records.record_size()));
            if !records.records().is_empty() && records.records().len() == expected {
                let mut body = Vec::with_capacity(1 + expected);
                body.push(records.count());
                body.extend_from_slice(records.records());
                bodies.short_build_body = Some(body);
            }
        }
        I2npBody::TunnelData(cell) => {
            bodies.tunnel_data_cell = Some((**cell).clone());
        }
        I2npBody::TunnelGateway(gateway) => {
            if gateway.tunnel_id != 0
                && let Ok(nested) = gateway
                    .message
                    .encode_standard_to_vec(MAX_ROUTER_I2NP_BYTES)
            {
                bodies.tunnel_gateway = Some(TransitGatewayParts {
                    tunnel_id: gateway.tunnel_id,
                    nested,
                });
            }
        }
        I2npBody::Garlic(opaque)
            if !opaque.payload.as_bytes().is_empty()
                && opaque.payload.as_bytes().len() <= MAX_ROUTER_I2NP_BYTES =>
        {
            // Bounded copy only; unwrap happens in the transit
            // service (which owns the static key), never here.
            bodies.garlic_opaque = Some(opaque.payload.as_bytes().to_vec());
        }
        I2npBody::Garlic(_) => {}
        _ => {}
    }
    // Defence in depth: an OutboundTunnelBuildReply must never be
    // misclassified as an inbound transit build body.
    if matches!(
        outcome,
        RouterI2npOutcome::TunnelBuildReserved {
            kind: RouterI2npKind::OutboundTunnelBuildReply,
            ..
        }
    ) {
        bodies.short_build_body = None;
    }
    Ok((outcome, bodies))
}

/// Dispatches and extracts only DatabaseStore/DatabaseLookup bodies from one canonical decode.
pub fn dispatch_router_i2np_with_floodfill_body(
    inbound: &i2pr_runtime::Ssu2InboundI2np,
    now_ms: u64,
) -> Result<(RouterI2npOutcome, Option<FloodfillControlBody>), RouterI2npError> {
    let decoded = decode_authenticated_router_i2np(inbound, now_ms)?;
    Ok((
        decoded.outcome(),
        floodfill_body_from_message(decoded.message()),
    ))
}

fn dispatch_inner(
    inbound: &i2pr_runtime::Ssu2InboundI2np,
    now_ms: u64,
) -> Result<(Option<I2npMessage>, RouterI2npOutcome), RouterI2npError> {
    dispatch_inner_parts(inbound.peer, inbound.link_id, &inbound.bytes, now_ms)
}

fn dispatch_inner_parts(
    peer: PeerId,
    link_id: LinkId,
    bytes: &[u8],
    now_ms: u64,
) -> Result<(Option<I2npMessage>, RouterI2npOutcome), RouterI2npError> {
    if bytes.is_empty() {
        return Err(RouterI2npError::Empty);
    }
    if bytes.len() > MAX_ROUTER_I2NP_BYTES {
        return Err(RouterI2npError::TooLarge {
            actual: bytes.len(),
            maximum: MAX_ROUTER_I2NP_BYTES,
        });
    }
    // Unknown first-byte types receive the bounded unsupported
    // disposition without entering either decoder.
    let first = bytes[0];
    if matches!(MessageType::from_code(first), MessageType::Unknown(_)) {
        return Ok((
            None,
            RouterI2npOutcome::Unsupported {
                type_byte: first,
                peer,
                link_id,
                encoded_len: bytes.len(),
            },
        ));
    }
    let standard = I2npMessage::decode_standard(bytes, MAX_ROUTER_I2NP_BYTES);
    let (message, header_kind) = match standard {
        Ok(message) => (message, RouterI2npHeaderKind::Standard),
        Err(first_err) => match I2npMessage::decode_short_transport(bytes, MAX_ROUTER_I2NP_BYTES) {
            Ok(message) => (message, RouterI2npHeaderKind::ShortTransport),
            Err(_) => {
                return Err(RouterI2npError::Codec(format!("{first_err:?}")));
            }
        },
    };
    let (message_id, expiration_ms) = match message.header() {
        I2npHeader::Standard {
            message_id,
            expiration,
            ..
        } => (message_id, expiration.as_millis()),
        I2npHeader::ShortTransport {
            message_id,
            expiration_seconds,
            ..
        } => (
            message_id,
            u64::from(expiration_seconds).saturating_mul(1000),
        ),
        I2npHeader::ShortSsu { .. } => {
            return Err(RouterI2npError::Codec(
                "obsolete short-SSU header is not accepted on the router link".to_owned(),
            ));
        }
    };
    if expiration_ms == 0 || expiration_ms <= now_ms {
        return Err(RouterI2npError::Expired);
    }
    if expiration_ms.saturating_sub(now_ms) > MAX_ROUTER_I2NP_FUTURE_MS {
        return Err(RouterI2npError::FarFuture);
    }
    let outcome = classify_message(
        &message,
        header_kind,
        message_id,
        expiration_ms,
        peer,
        link_id,
        bytes.len(),
    )?;
    Ok((Some(message), outcome))
}

/// Extracts a count-prefixed short-build body from reconstructed
/// OBEP-delivered I2NP bytes when the inner message is a
/// `ShortTunnelBuild`. Returns the body plus the inner message id
/// for creator correlation. Returns `None` for any other message
/// type or undecodable input so opaque deliveries keep their
/// existing path. Envelope decoding lives here (not in transit
/// owners) per the router-handoff boundary: the canonical decode
/// enforces exact consumption, checksum, and bounded shape; the
/// build dispatch re-validates the `1 + n*218` shape before any
/// state mutation, so hostile inner bytes fail closed twice.
pub(crate) fn extract_inner_short_build(message: &[u8]) -> Option<(Vec<u8>, u32)> {
    let decoded = I2npMessage::decode_standard(message, MAX_ROUTER_I2NP_BYTES).ok()?;
    let message_id = decoded.header().message_id()?;
    let I2npBody::ShortTunnelBuild(records) = decoded.body() else {
        return None;
    };
    if usize::from(records.record_size()) != SHORT_BUILD_RECORD_SIZE {
        return None;
    }
    let mut body = Vec::with_capacity(1 + records.records().len());
    body.push(records.count());
    body.extend_from_slice(records.records());
    Some((body, message_id))
}

fn classify_message(
    message: &I2npMessage,
    header: RouterI2npHeaderKind,
    message_id: u32,
    expiration_ms: u64,
    peer: PeerId,
    link_id: LinkId,
    encoded_len: usize,
) -> Result<RouterI2npOutcome, RouterI2npError> {
    match message.body() {
        I2npBody::ShortTunnelBuild(_) => Ok(RouterI2npOutcome::TunnelBuildReserved {
            kind: RouterI2npKind::ShortTunnelBuild,
            header,
            message_id,
            expiration_ms,
            peer,
            link_id,
            encoded_len,
        }),
        I2npBody::OutboundTunnelBuildReply(_) => Ok(RouterI2npOutcome::TunnelBuildReserved {
            kind: RouterI2npKind::OutboundTunnelBuildReply,
            header,
            message_id,
            expiration_ms,
            peer,
            link_id,
            encoded_len,
        }),
        I2npBody::TunnelData(cell) => Ok(RouterI2npOutcome::TunnelData {
            header,
            message_id,
            expiration_ms,
            tunnel_id: cell.tunnel_id,
            peer,
            link_id,
            encoded_len,
        }),
        I2npBody::DatabaseStore(_) => Ok(RouterI2npOutcome::RouterControl {
            kind: RouterI2npKind::DatabaseStore,
            header,
            message_id,
            expiration_ms,
            peer,
            link_id,
            encoded_len,
            acknowledged_message_id: None,
        }),
        I2npBody::DatabaseLookup(_) => Ok(RouterI2npOutcome::RouterControl {
            kind: RouterI2npKind::DatabaseLookup,
            header,
            message_id,
            expiration_ms,
            peer,
            link_id,
            encoded_len,
            acknowledged_message_id: None,
        }),
        I2npBody::DatabaseSearchReply(_) => Ok(RouterI2npOutcome::RouterControl {
            kind: RouterI2npKind::DatabaseSearchReply,
            header,
            message_id,
            expiration_ms,
            peer,
            link_id,
            encoded_len,
            acknowledged_message_id: None,
        }),
        I2npBody::DeliveryStatus(status) => Ok(RouterI2npOutcome::RouterControl {
            kind: RouterI2npKind::DeliveryStatus,
            header,
            message_id,
            expiration_ms,
            peer,
            link_id,
            encoded_len,
            // The body names the message it acknowledges;
            // the dispatcher used to discard it, so an inbound echo
            // could not be attributed to the probe that caused it.
            acknowledged_message_id: Some(status.message_id),
        }),
        I2npBody::TunnelTest(test) => Ok(RouterI2npOutcome::PeerTest {
            header,
            message_id,
            expiration_ms,
            peer_test_msg_id: test.msg_id,
            peer_test_timestamp: test.timestamp,
            peer,
            link_id,
            encoded_len,
        }),
        other => Ok(RouterI2npOutcome::Unsupported {
            type_byte: other.message_type().code(),
            peer,
            link_id,
            encoded_len,
        }),
    }
}

/// Bounded outbound router-delivery request.
#[derive(Debug)]
pub struct RouterDeliveryRequest {
    peer: PeerId,
    message: EncodedI2npMessage,
    timeout: Duration,
}

impl RouterDeliveryRequest {
    /// Validates one outbound delivery without touching a socket.
    pub fn new(
        peer: PeerId,
        bytes: Vec<u8>,
        timeout: Duration,
    ) -> Result<Self, RouterDeliveryError> {
        if timeout < MIN_ROUTER_DELIVERY_TIMEOUT {
            return Err(RouterDeliveryError::ZeroTimeout);
        }
        if timeout > MAX_ROUTER_DELIVERY_TIMEOUT {
            return Err(RouterDeliveryError::TimeoutTooLong);
        }
        let message =
            EncodedI2npMessage::new(bytes).map_err(|_| RouterDeliveryError::MessageTooLarge)?;
        Ok(Self {
            peer,
            message,
            timeout,
        })
    }

    /// Returns the target peer reference.
    pub fn peer(&self) -> PeerId {
        self.peer
    }

    /// Returns the delivery timeout.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }
}

/// Builds one bounded direct DatabaseLookup for a controlled outbound-link
/// qualification. The target key is supplied by the caller so it can be
/// retained as the response correlation key; the reply route is always the
/// hash derived from the verified local signed RouterInfo.
pub(crate) fn build_initiator_database_lookup_probe(
    router_info_bytes: &[u8],
    lookup_key: Hash,
    now_ms: u64,
) -> Result<Vec<u8>, RouterDeliveryError> {
    if router_info_bytes.is_empty() {
        return Err(RouterDeliveryError::InvalidControlledProbe);
    }
    let router_info =
        i2pr_proto::RouterInfo::decode(router_info_bytes, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    i2pr_crypto::verify_router_info(&router_info)
        .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    let local_hash = router_identity_hash(router_info.router_identity())
        .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    let expiration_seconds = now_ms
        .checked_div(1_000)
        .and_then(|seconds| seconds.checked_add(90))
        .and_then(|seconds| u32::try_from(seconds).ok())
        .ok_or(RouterDeliveryError::InvalidControlledProbe)?;
    let mut envelope_id = u32::from_be_bytes(
        lookup_key.as_bytes()[..4]
            .try_into()
            .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?,
    );
    if envelope_id == 0 {
        envelope_id = 1;
    }
    let lookup = i2pr_proto::DatabaseLookupMessage {
        key: lookup_key,
        from: local_hash,
        delivery_flag: false,
        reply_tunnel_id: None,
        // LeaseSet lookup is accepted directly from floodfill peers by the
        // pinned Java handler. ANY/EXPL requests have a separate anti-floodfill
        // drop branch and are not needed for this response-correlation probe.
        lookup_type: 1,
        excluded_peers: Vec::new(),
        reply_encryption: i2pr_proto::ReplyEncryption::None,
    };
    let message = I2npMessage::new_short_transport(
        envelope_id,
        expiration_seconds,
        I2npBody::DatabaseLookup(Box::new(lookup)),
    )
    .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    message
        .encode_short_transport_to_vec(MAX_ROUTER_I2NP_BYTES)
        .map_err(|_| RouterDeliveryError::InvalidControlledProbe)
}

/// Queue-admission bound for the one participant lookup.
const PARTICIPANT_LOOKUP_SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// Latches the single SSU2 participant-lookup attempt for this process.
static PARTICIPANT_LOOKUP_ATTEMPTED: AtomicBool = AtomicBool::new(false);

/// Latches the single NTCP2 participant-lookup attempt for this process.
static NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED: AtomicBool = AtomicBool::new(false);

/// Session peer that accepted this process's SSU2 participant lookup.
static PARTICIPANT_LOOKUP_PEER: OnceLock<[u8; 32]> = OnceLock::new();

/// Session peer that accepted this process's NTCP2 participant lookup.
static NTCP2_PARTICIPANT_LOOKUP_PEER: OnceLock<[u8; 32]> = OnceLock::new();

/// I2NP message id of the NTCP2 participant lookup.
static NTCP2_PARTICIPANT_LOOKUP_MESSAGE_ID: OnceLock<u32> = OnceLock::new();

/// Whether one validated record names a direct SSU2 endpoint the pool may dial.
fn record_has_qualified_ssu2_dial_endpoint(record: &i2pr_netdb::ValidatedRouterInfo) -> bool {
    if record
        .router_info()
        .options()
        .get("netId")
        .is_some_and(|net_id| net_id != "2")
    {
        return false;
    }
    record.router_info().addresses().iter().any(|address| {
        let Ok(parsed) = Ssu2RouterAddress::parse(address) else {
            return false;
        };
        parsed.endpoint().is_some() && parsed.intro_key().is_some()
    })
}

fn participant_transport_profile_for_record(
    record: &i2pr_netdb::ValidatedRouterInfo,
    public_dial: bool,
    ntcp2_enabled: bool,
) -> ParticipantTransportProfile {
    if !ntcp2_enabled {
        return ParticipantTransportProfile::Ssu2Only;
    }
    if crate::ssu2_admission::admit_ntcp2_dial_target(record, public_dial).is_ok() {
        ParticipantTransportProfile::Ntcp2Qualified {
            ssu2: record_has_qualified_ssu2_dial_endpoint(record),
        }
    } else {
        ParticipantTransportProfile::Ssu2Only
    }
}

/// Hands one RouterInfo `DatabaseLookup` through the router delivery selector.
///
/// The reply route is this router on the same session: `delivery_flag` is
/// false and there is no reply tunnel. The target is another router hash
/// from the bootstrap store, preferring a floodfill other than the session
/// peer. The bootstrap lock is held only while that hash is copied. The
/// lookup type is [`LookupKind::RouterInfo`] (wire code 2). One accepted
/// handoff is latched per transport family.
pub(crate) fn hand_participant_lookup(
    delivery: &RouterDeliveryService,
    bootstrap: &Mutex<crate::bootstrap::Bootstrap>,
    local_hash: RouterHash,
    session_peer: RouterHash,
    public_dial: bool,
    ntcp2_lookup_capacity: usize,
    ntcp2_enabled: bool,
) {
    if NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.load(Ordering::Relaxed)
        || PARTICIPANT_LOOKUP_ATTEMPTED.load(Ordering::Relaxed)
    {
        return;
    }
    let (profile, target) = {
        let Ok(guard) = bootstrap.lock() else {
            tracing::info!(
                reason = "bootstrap_lock",
                "participant lookup handoff failed"
            );
            return;
        };
        let store = guard.store();
        let target = select_participant_lookup_target(store, local_hash, session_peer);
        let Some(target) = target else {
            tracing::info!(reason = "no_other_router", "participant lookup skipped");
            return;
        };
        let profile = store
            .get(&session_peer)
            .map(|record| {
                participant_transport_profile_for_record(record, public_dial, ntcp2_enabled)
            })
            .unwrap_or(ParticipantTransportProfile::Ssu2Only);
        (profile, target)
    };
    let peer = PeerId::from_hash(*session_peer.as_hash());
    delivery.note_participant_profile(peer, profile);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0);
    if now_ms == 0 {
        tracing::info!(reason = "clock", "participant lookup handoff failed");
        return;
    }
    let message_id = if delivery.ntcp2_peer_link(peer).is_some() {
        participant_lookup_message_id_ntcp2(&target)
    } else {
        participant_lookup_message_id_ssu2(&target)
    };
    let bytes = match encode_participant_router_lookup(local_hash, target, now_ms, message_id) {
        Ok(bytes) => bytes,
        Err(reason) => {
            tracing::info!(reason, "participant lookup handoff failed");
            return;
        }
    };
    let request = match RouterDeliveryRequest::new(peer, bytes, PARTICIPANT_LOOKUP_SEND_TIMEOUT) {
        Ok(request) => request,
        Err(_) => {
            tracing::info!(reason = "request", "participant lookup handoff failed");
            return;
        }
    };
    let cancellation = CancellationToken::new();
    let ntcp2_link_id = delivery.ntcp2_peer_link(peer);
    let mut ntcp2_lookup_registered = false;
    if let Some(link_id) = ntcp2_link_id {
        if NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED
            .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        let expires_ms = now_ms.saturating_add(90_000);
        let registered = delivery.with_ntcp2_registry(|registry| {
            registry.register_lookup(
                peer,
                link_id,
                *target.as_hash(),
                now_ms,
                expires_ms,
                ntcp2_lookup_capacity,
            )
        });
        if !registered.unwrap_or(false) {
            NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
            tracing::info!(
                reason = "lookup_register",
                "participant lookup handoff failed"
            );
            return;
        }
        ntcp2_lookup_registered = true;
    }
    let (outcome, transport) = delivery.deliver_with_transport(request, &cancellation);
    match outcome {
        RouterDeliveryOutcome::Accepted => match transport {
            Some(RouterDeliveryTransport::Ntcp2(_)) => {
                let _ = NTCP2_PARTICIPANT_LOOKUP_PEER.set(*session_peer.as_bytes());
                let _ = NTCP2_PARTICIPANT_LOOKUP_MESSAGE_ID.set(message_id);
                tracing::info!(
                    transport = "ntcp2",
                    peer_prefix = %router_hash_prefix(session_peer.as_bytes()),
                    message_id,
                    "participant lookup handed to session"
                );
            }
            Some(RouterDeliveryTransport::Ssu2(_)) => {
                PARTICIPANT_LOOKUP_ATTEMPTED.store(true, Ordering::Relaxed);
                let _ = PARTICIPANT_LOOKUP_PEER.set(*session_peer.as_bytes());
                tracing::info!(
                    transport = "ssu2",
                    peer_prefix = %router_hash_prefix(session_peer.as_bytes()),
                    message_id,
                    "participant lookup handed to session"
                );
            }
            None => {
                tracing::info!(reason = "no_transport", "participant lookup handoff failed");
            }
        },
        RouterDeliveryOutcome::NoActiveSession => {
            if ntcp2_lookup_registered {
                if let Some(link_id) = ntcp2_link_id {
                    delivery.with_ntcp2_registry(|registry| {
                        registry.cancel_lookup(peer, link_id);
                    });
                }
                NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
            }
            if matches!(profile, ParticipantTransportProfile::Ntcp2Qualified { .. }) {
                tracing::info!(
                    peer_prefix = %router_hash_prefix(session_peer.as_bytes()),
                    "participant lookup waiting for ntcp2"
                );
            } else {
                tracing::info!(reason = "no_session", "participant lookup handoff failed");
            }
        }
        RouterDeliveryOutcome::QueueFull
        | RouterDeliveryOutcome::ResourceDenied
        | RouterDeliveryOutcome::TooLarge
        | RouterDeliveryOutcome::DeadlineElapsed
        | RouterDeliveryOutcome::Cancelled => {
            if ntcp2_lookup_registered {
                if let Some(link_id) = ntcp2_link_id {
                    delivery.with_ntcp2_registry(|registry| {
                        registry.cancel_lookup(peer, link_id);
                    });
                }
                NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
            }
            tracing::info!(
                reason = "handoff_failed",
                "participant lookup handoff failed"
            );
        }
    }
}

/// Picks the lookup key from the bootstrap store.
///
/// A floodfill other than the session peer wins. Any other hash wins over
/// the session peer. The session peer is the key only when it is the only
/// router besides this one. An empty store yields nothing.
fn select_participant_lookup_target(
    store: &RouterInfoStore,
    local_hash: RouterHash,
    session_peer: RouterHash,
) -> Option<RouterHash> {
    for record in store.floodfill_advertisers() {
        let key = record.key();
        if key != local_hash && key != session_peer {
            return Some(key);
        }
    }
    for (key, _) in store.iter() {
        if *key != local_hash && *key != session_peer {
            return Some(*key);
        }
    }
    for (key, _) in store.iter() {
        if *key != local_hash {
            return Some(*key);
        }
    }
    None
}

/// Encodes one direct RouterInfo `DatabaseLookup` in the short SSU2 header.
fn encode_participant_router_lookup(
    local_hash: RouterHash,
    target: RouterHash,
    now_ms: u64,
    message_id: u32,
) -> Result<Vec<u8>, &'static str> {
    let expiration_seconds = now_ms
        .checked_div(1_000)
        .and_then(|seconds| seconds.checked_add(90))
        .and_then(|seconds| u32::try_from(seconds).ok())
        .ok_or("expiration")?;
    let lookup = i2pr_proto::DatabaseLookupMessage {
        key: *target.as_hash(),
        from: *local_hash.as_hash(),
        delivery_flag: false,
        reply_tunnel_id: None,
        lookup_type: LookupKind::RouterInfo.wire_code(),
        excluded_peers: Vec::new(),
        reply_encryption: i2pr_proto::ReplyEncryption::None,
    };
    let message = I2npMessage::new_short_transport(
        message_id,
        expiration_seconds,
        I2npBody::DatabaseLookup(Box::new(lookup)),
    )
    .map_err(|_| "encode")?;
    message
        .encode_short_transport_to_vec(MAX_ROUTER_I2NP_BYTES)
        .map_err(|_| "encode")
}

/// Logs one DatabaseStore or DatabaseSearchReply from the session that
/// accepted the SSU2 participant lookup. Other peers stay quiet here.
pub(crate) fn note_participant_lookup_reply(peer: PeerId, reply: &'static str) {
    let Some(asked) = PARTICIPANT_LOOKUP_PEER.get() else {
        return;
    };
    if peer.hash().as_bytes() != asked {
        return;
    }
    tracing::info!(
        transport = "ssu2",
        peer_prefix = %router_hash_prefix(peer.hash().as_bytes()),
        reply,
        "participant lookup reply"
    );
}

/// Hands one RouterInfo `DatabaseLookup` to an established NTCP2 session.
///
/// One attempt is made per process on the first promoted outbound link; a
/// failed send does not latch and does not touch the SSU2 latch.
pub(crate) fn hand_ntcp2_participant_lookup(
    delivery: &Ntcp2RouterDeliveryRegistry,
    bootstrap: &Mutex<crate::bootstrap::Bootstrap>,
    local_hash: RouterHash,
    session_peer: RouterHash,
    link_id: LinkId,
    lookup_capacity: usize,
) {
    if delivery.lookup_owner != Ntcp2LookupOwner::Participant
        || NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.load(Ordering::Relaxed)
    {
        return;
    }
    let target = {
        let Ok(guard) = bootstrap.lock() else {
            tracing::info!(
                transport = "ntcp2",
                reason = "bootstrap_lock",
                "participant lookup handoff failed"
            );
            return;
        };
        select_participant_lookup_target(guard.store(), local_hash, session_peer)
    };
    let Some(target) = target else {
        tracing::info!(
            transport = "ntcp2",
            reason = "no_other_router",
            "participant lookup skipped"
        );
        return;
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0);
    if now_ms == 0 {
        tracing::info!(
            transport = "ntcp2",
            reason = "clock",
            "participant lookup handoff failed"
        );
        return;
    }
    let message_id = participant_lookup_message_id_ntcp2(&target);
    let bytes = match encode_participant_router_lookup(local_hash, target, now_ms, message_id) {
        Ok(bytes) => bytes,
        Err(reason) => {
            tracing::info!(
                transport = "ntcp2",
                reason,
                "participant lookup handoff failed"
            );
            return;
        }
    };
    let peer = PeerId::from_hash(*session_peer.as_hash());
    if NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED
        .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let expires_ms = now_ms.saturating_add(90_000);
    if !delivery.register_lookup(
        peer,
        link_id,
        *target.as_hash(),
        now_ms,
        expires_ms,
        lookup_capacity,
    ) {
        NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
        tracing::info!(
            transport = "ntcp2",
            reason = "lookup_register",
            "participant lookup handoff failed"
        );
        return;
    }
    let (outcome, _) = delivery.deliver_on_link(peer, link_id, bytes);
    match outcome {
        RouterDeliveryOutcome::Accepted => {
            let _ = NTCP2_PARTICIPANT_LOOKUP_PEER.set(*session_peer.as_bytes());
            let _ = NTCP2_PARTICIPANT_LOOKUP_MESSAGE_ID.set(message_id);
            tracing::info!(
                transport = "ntcp2",
                peer_prefix = %router_hash_prefix(session_peer.as_bytes()),
                target_prefix = %router_hash_prefix(target.as_bytes()),
                message_id,
                "participant lookup handed to session"
            );
        }
        RouterDeliveryOutcome::QueueFull => {
            delivery.cancel_lookup(peer, link_id);
            NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
            tracing::info!(
                transport = "ntcp2",
                reason = "queue_full",
                "participant lookup handoff failed"
            );
        }
        RouterDeliveryOutcome::ResourceDenied => {
            delivery.cancel_lookup(peer, link_id);
            NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
            tracing::info!(
                transport = "ntcp2",
                reason = "resource_denied",
                "participant lookup handoff failed"
            );
        }
        RouterDeliveryOutcome::NoActiveSession => {
            delivery.cancel_lookup(peer, link_id);
            NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
            tracing::info!(
                transport = "ntcp2",
                reason = "closed",
                "participant lookup handoff failed"
            );
        }
        RouterDeliveryOutcome::TooLarge => {
            delivery.cancel_lookup(peer, link_id);
            NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
            tracing::info!(
                transport = "ntcp2",
                reason = "too_large",
                "participant lookup handoff failed"
            );
        }
        RouterDeliveryOutcome::DeadlineElapsed => {
            delivery.cancel_lookup(peer, link_id);
            NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
            tracing::info!(
                transport = "ntcp2",
                reason = "deadline_elapsed",
                "participant lookup handoff failed"
            );
        }
        RouterDeliveryOutcome::Cancelled => {
            delivery.cancel_lookup(peer, link_id);
            NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
            tracing::info!(
                transport = "ntcp2",
                reason = "cancelled",
                "participant lookup handoff failed"
            );
        }
    }
}

/// Logs one DatabaseStore or DatabaseSearchReply from the NTCP2 session that
/// accepted the participant lookup.
pub(crate) fn note_ntcp2_participant_lookup_reply(peer: PeerId, reply: &'static str) {
    let Some(asked) = NTCP2_PARTICIPANT_LOOKUP_PEER.get() else {
        return;
    };
    if peer.hash().as_bytes() != asked {
        return;
    }
    tracing::info!(
        transport = "ntcp2",
        peer_prefix = %router_hash_prefix(peer.hash().as_bytes()),
        reply,
        "participant lookup reply"
    );
}

/// Logs one DeliveryStatus that retires the NTCP2 participant lookup id.
pub(crate) fn note_ntcp2_participant_lookup_acked(peer: PeerId, message_id: u32) {
    let Some(asked) = NTCP2_PARTICIPANT_LOOKUP_PEER.get() else {
        return;
    };
    let Some(expected_id) = NTCP2_PARTICIPANT_LOOKUP_MESSAGE_ID.get() else {
        return;
    };
    if peer.hash().as_bytes() != asked || message_id != *expected_id {
        return;
    }
    tracing::info!(
        transport = "ntcp2",
        peer_prefix = %router_hash_prefix(peer.hash().as_bytes()),
        message_id,
        lookup_acked = true,
        "participant lookup acked"
    );
}

/// SSU2 participant lookup id: the first four bytes of the target hash.
fn participant_lookup_message_id_ssu2(target: &RouterHash) -> u32 {
    let hash_bytes = target.as_bytes();
    let mut message_id =
        u32::from_be_bytes([hash_bytes[0], hash_bytes[1], hash_bytes[2], hash_bytes[3]]);
    if message_id == 0 {
        message_id = 1;
    }
    message_id
}

/// NTCP2 participant lookup id: bytes four through seven of the target hash.
fn participant_lookup_message_id_ntcp2(target: &RouterHash) -> u32 {
    let hash_bytes = target.as_bytes();
    let mut message_id =
        u32::from_be_bytes([hash_bytes[4], hash_bytes[5], hash_bytes[6], hash_bytes[7]]);
    if message_id == 0 {
        message_id = 2;
    }
    let ssu2_id = participant_lookup_message_id_ssu2(target);
    if message_id == ssu2_id {
        message_id = message_id.wrapping_add(0x5820) | 1;
    }
    message_id
}

/// First eight lowercase hex characters of a router hash.
fn router_hash_prefix(bytes: &[u8; 32]) -> String {
    let mut prefix = String::with_capacity(8);
    for byte in bytes.iter().take(4) {
        prefix.push_str(&format!("{byte:02x}"));
    }
    prefix
}

/// Builds a controlled qualification DatabaseStore for the exact signed local
/// RouterInfo. Its response route is the authenticated router hash and tunnel
/// zero, matching the ordinary direct DeliveryStatus form.
pub(crate) fn build_reply_token_router_info_probe(
    router_info_bytes: &[u8],
    reply_token: u32,
    now_ms: u64,
) -> Result<(PeerId, Vec<u8>), RouterDeliveryError> {
    if reply_token == 0 || reply_token == u32::MAX || router_info_bytes.is_empty() {
        return Err(RouterDeliveryError::InvalidControlledProbe);
    }
    let router_info =
        i2pr_proto::RouterInfo::decode(router_info_bytes, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    i2pr_crypto::verify_router_info(&router_info)
        .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    let router_hash = router_identity_hash(router_info.router_identity())
        .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    use std::io::Write as _;
    encoder
        .write_all(router_info_bytes)
        .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    let compressed = encoder
        .finish()
        .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    let payload = i2pr_proto::DeferredPayload::new(compressed, i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
        .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    let store = i2pr_proto::DatabaseStoreMessage {
        key: router_hash,
        reply_token,
        reply_tunnel_id: Some(0),
        reply_gateway: Some(router_hash),
        data: i2pr_proto::DatabaseStoreData::RouterInfoCompressed(payload),
    };
    let expiration_seconds = now_ms
        .checked_div(1_000)
        .and_then(|seconds| seconds.checked_add(90))
        .and_then(|seconds| u32::try_from(seconds).ok())
        .ok_or(RouterDeliveryError::InvalidControlledProbe)?;
    let envelope_id = reply_token.rotate_left(7) ^ 0xA51C_3E29;
    let envelope_id = if envelope_id == 0 { 1 } else { envelope_id };
    let message = I2npMessage::new_short_transport(
        envelope_id,
        expiration_seconds,
        I2npBody::DatabaseStore(Box::new(store)),
    )
    .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    let bytes = message
        .encode_short_transport_to_vec(MAX_ROUTER_I2NP_BYTES)
        .map_err(|_| RouterDeliveryError::InvalidControlledProbe)?;
    Ok((PeerId::from_hash(router_hash), bytes))
}

/// Applies the body-token and timestamp checks used by the live one-shot
/// qualification consumer. The caller separately binds the peer, link
/// generation, and pending-request expiry.
pub(crate) fn reply_token_status_matches(
    expected_token: u32,
    received_token: u32,
    status_timestamp_ms: u64,
    now_ms: u64,
) -> bool {
    expected_token != 0
        && expected_token != u32::MAX
        && received_token == expected_token
        && status_timestamp_ms.saturating_add(300_000) >= now_ms
        && status_timestamp_ms <= now_ms.saturating_add(300_000)
}

/// Validation failures constructing or starting an outbound router-delivery request.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum RouterDeliveryError {
    /// The encoded message was empty or exceeds the transport boundary.
    #[error("router delivery message exceeds its bound")]
    MessageTooLarge,
    /// The timeout was zero.
    #[error("router delivery timeout must be nonzero")]
    ZeroTimeout,
    /// The timeout exceeds the bounded delivery horizon.
    #[error("router delivery timeout exceeds its horizon")]
    TimeoutTooLong,
    /// The controlled NTCP2 probe is invalid.
    #[error("controlled NTCP2 probe is invalid")]
    InvalidControlledProbe,
}

/// Typed outcome of one outbound router delivery.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouterDeliveryOutcome {
    /// The message entered the bounded session outbound queue.
    Accepted,
    /// The session or manager queue is full.
    QueueFull,
    /// A shared resource budget denied admission.
    ResourceDenied,
    /// No active authenticated session exists for the peer.
    NoActiveSession,
    /// The encoded message exceeds the transport boundary.
    TooLarge,
    /// The caller deadline had already elapsed.
    DeadlineElapsed,
    /// The caller cancelled before admission.
    Cancelled,
}

impl RouterDeliveryOutcome {
    /// Returns the sanitized evidence label for this terminal outcome.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::QueueFull => "queue-full",
            Self::ResourceDenied => "resource-denied",
            Self::NoActiveSession => "no-active-session",
            Self::TooLarge => "too-large",
            Self::DeadlineElapsed => "deadline-elapsed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Typed refusal resolving a transit target through the validated store.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum TransitTargetRefusal {
    /// No record exists for the target router hash.
    #[error("transit target router is unknown")]
    Unknown,
    /// The stored record exists but is not validated.
    #[error("transit target router is not validated")]
    Unvalidated,
    /// The validated store is unavailable to the resolver.
    #[error("transit validated target store is unavailable")]
    Unavailable,
}

impl TransitTargetRefusal {
    /// Returns the sanitized evidence label for this refusal.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Unvalidated => "unvalidated",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Validated transit target facts. Constructed only from a validated
/// RouterInfo record; a bare hash is never accepted as a peer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ValidatedTransitTarget {
    router: Hash,
    peer: PeerId,
}

impl ValidatedTransitTarget {
    /// Derives the target peer only from the validated record's key.
    pub(crate) const fn from_validated(router: Hash) -> Self {
        Self {
            router,
            peer: PeerId::from_hash(router),
        }
    }

    /// Returns the validated router hash.
    pub(crate) const fn router(self) -> Hash {
        self.router
    }

    /// Returns the peer derived from the validated record.
    pub(crate) const fn peer(self) -> PeerId {
        self.peer
    }
}

/// Bounded read-only validated-target resolver supplied by the
/// composition root from the existing Bootstrap store snapshot.
pub(crate) trait ValidatedTransitTargetResolver: Send + Sync {
    /// Resolves one router hash to validated target facts or a typed refusal.
    fn resolve(&self, router: &Hash) -> Result<ValidatedTransitTarget, TransitTargetRefusal>;
}

/// Process-local completion for one admitted router delivery. A positive
/// value means the selected socket writer accepted the whole delivery; it
/// does not assert remote receipt or protocol acceptance.
pub(crate) struct RouterDeliveryTicket {
    _peer: PeerId,
    _transport: RouterDeliveryTransport,
    receiver: tokio::sync::oneshot::Receiver<bool>,
}

impl RouterDeliveryTicket {
    pub(crate) fn from_receiver(
        peer: PeerId,
        transport: RouterDeliveryTransport,
        receiver: tokio::sync::oneshot::Receiver<bool>,
    ) -> Self {
        Self {
            _peer: peer,
            _transport: transport,
            receiver,
        }
    }

    pub(crate) fn try_result(&mut self) -> Option<bool> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => None,
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => Some(false),
        }
    }
}

/// The authenticated transport path selected for one product delivery.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RouterDeliveryTransport {
    /// An established SSU2 session accepted the message.
    Ssu2(LinkId),
    /// The exact authenticated NTCP2 link generation accepted the message.
    Ntcp2(LinkId),
}

impl RouterDeliveryTransport {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Ssu2(_) => "ssu2",
            Self::Ntcp2(_) => "ntcp2",
        }
    }
}

/// How a peer's RouterInfo qualifies for each transport family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ParticipantTransportProfile {
    /// No qualified public NTCP2 address; delivery may use SSU2.
    Ssu2Only,
    /// A qualified public NTCP2 address is present; `ssu2` records SSU2 too.
    Ntcp2Qualified { ssu2: bool },
}

#[derive(Clone, Debug, Default)]
struct PeerNtcp2DeliveryState {
    profile: Option<ParticipantTransportProfile>,
    ntcp2_dial_failed: bool,
    ntcp2_dial_pending: bool,
}

/// Exclusive owner of the bounded direct NTCP2 lookup correlation slot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Ntcp2LookupOwner {
    #[default]
    Participant,
    ControlledProbe,
}

/// Bounded registry of currently authenticated NTCP2 link send queues.
///
/// The registry stores only queue handles keyed by authenticated peer and
/// link generation. Runtime active-link admission bounds the number of entries;
/// link tasks remain the sole owners of sockets and remove their exact route.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ntcp2RouterDeliveryRegistry {
    lookup_owner: Ntcp2LookupOwner,
    links: Arc<Mutex<HashMap<(PeerId, LinkId), Ntcp2RouterLinkRoute>>>,
    pending_lookups: Arc<Mutex<PendingLookupMap>>,
    dial_requests: Arc<Mutex<Option<tokio::sync::mpsc::Sender<PeerId>>>>,
    dial_admission: Option<Arc<AtomicBool>>,
    peer_state: Arc<Mutex<HashMap<PeerId, PeerNtcp2DeliveryState>>>,
}

type PendingLookupMap = HashMap<(PeerId, LinkId), (Hash, u64)>;

/// One bounded message plus a source-owned completion edge for a queued
/// NTCP2 delivery. The completion is resolved by the authenticated link owner
/// only after its socket writer accepts the full frame.
pub(crate) struct Ntcp2RouterDeliveryMessage {
    pub(crate) bytes: Vec<u8>,
    pub(crate) completion: Option<tokio::sync::oneshot::Sender<bool>>,
}

#[derive(Clone, Debug)]
struct Ntcp2RouterLinkRoute {
    sender: tokio::sync::mpsc::Sender<Ntcp2RouterDeliveryMessage>,
    outbound: bool,
}

impl Ntcp2RouterDeliveryRegistry {
    pub(crate) fn with_lookup_owner(lookup_owner: Ntcp2LookupOwner) -> Self {
        Self {
            lookup_owner,
            ..Self::default()
        }
    }

    pub(crate) fn with_dial_admission(mut self, admission: Arc<AtomicBool>) -> Self {
        self.dial_admission = Some(admission);
        self
    }

    fn outbound_dial_admitted(&self) -> bool {
        self.dial_admission
            .as_ref()
            .is_none_or(|admission| admission.load(Ordering::Acquire))
    }

    pub(crate) fn cancel_outbound_dial(&self, peer: PeerId) {
        if let Ok(mut peers) = self.peer_state.lock()
            && let Some(state) = peers.get_mut(&peer)
        {
            state.ntcp2_dial_pending = false;
        }
    }

    pub(crate) fn lookup_owner(&self) -> Ntcp2LookupOwner {
        self.lookup_owner
    }

    /// Remembers how a peer's RouterInfo qualifies for each transport family.
    pub(crate) fn note_participant_profile(
        &self,
        peer: PeerId,
        profile: ParticipantTransportProfile,
    ) -> bool {
        let Ok(mut peers) = self.peer_state.lock() else {
            return false;
        };
        peers.entry(peer).or_default().profile = Some(profile);
        true
    }

    /// Records a failed authenticated NTCP2 dial and clears any pending flag.
    pub(crate) fn note_ntcp2_dial_failed(&self, peer: PeerId) -> bool {
        let Ok(mut peers) = self.peer_state.lock() else {
            return false;
        };
        let state = peers.entry(peer).or_default();
        state.ntcp2_dial_failed = true;
        state.ntcp2_dial_pending = false;
        true
    }

    /// Clears failed and pending NTCP2 dial state after a live link accepts traffic.
    pub(crate) fn clear_ntcp2_dial_failure(&self, peer: PeerId) -> bool {
        let Ok(mut peers) = self.peer_state.lock() else {
            return false;
        };
        if let Some(state) = peers.get_mut(&peer) {
            state.ntcp2_dial_failed = false;
            state.ntcp2_dial_pending = false;
        }
        true
    }

    pub(crate) fn participant_profile(&self, peer: PeerId) -> Option<ParticipantTransportProfile> {
        let Ok(peers) = self.peer_state.lock() else {
            return None;
        };
        peers.get(&peer).and_then(|state| state.profile)
    }

    pub(crate) fn ntcp2_dial_failed(&self, peer: PeerId) -> bool {
        let Ok(peers) = self.peer_state.lock() else {
            return false;
        };
        peers
            .get(&peer)
            .is_some_and(|state| state.ntcp2_dial_failed)
    }

    pub(crate) fn ntcp2_dial_pending(&self, peer: PeerId) -> bool {
        let Ok(peers) = self.peer_state.lock() else {
            return false;
        };
        peers
            .get(&peer)
            .is_some_and(|state| state.ntcp2_dial_pending)
    }

    pub(crate) fn set_ntcp2_dial_pending(&self, peer: PeerId, pending: bool) -> bool {
        let Ok(mut peers) = self.peer_state.lock() else {
            return false;
        };
        peers.entry(peer).or_default().ntcp2_dial_pending = pending;
        true
    }

    /// Attaches the supervised outbound dial request queue.
    pub(crate) fn attach_dial_request_sender(
        &self,
        sender: tokio::sync::mpsc::Sender<PeerId>,
    ) -> bool {
        let Ok(mut requests) = self.dial_requests.lock() else {
            return false;
        };
        *requests = Some(sender);
        true
    }

    /// Requests an authenticated dial for a product destination after both
    /// existing-family route owners reported a miss. The queue is bounded and
    /// may coalesce by rejecting overflow; callers still receive the original
    /// `NoActiveSession` result and can retry after link establishment.
    pub(crate) fn request_outbound_dial(&self, peer: PeerId) -> bool {
        if !self.outbound_dial_admitted() {
            self.cancel_outbound_dial(peer);
            return false;
        }
        let Ok(requests) = self.dial_requests.lock() else {
            return false;
        };
        if let Some(sender) = requests.as_ref() {
            return sender.try_send(peer).is_ok();
        }
        false
    }

    /// Returns whether a live outbound authenticated generation routes to the
    /// peer. Inbound sessions do not satisfy an outbound dial request: both
    /// directions may coexist for the same authenticated peer.
    pub(crate) fn has_outbound_peer_route(&self, peer: PeerId) -> bool {
        let Ok(mut links) = self.links.lock() else {
            return false;
        };
        links.retain(|_, route| !route.sender.is_closed());
        links
            .iter()
            .any(|((route_peer, _), route)| *route_peer == peer && route.outbound)
    }

    /// Returns the newest live outbound authenticated generation for a peer.
    pub(crate) fn current_outbound_link(&self, peer: PeerId) -> Option<LinkId> {
        let Ok(mut links) = self.links.lock() else {
            return None;
        };
        links.retain(|_, route| !route.sender.is_closed());
        links
            .iter()
            .filter(|((route_peer, _), route)| *route_peer == peer && route.outbound)
            .map(|((_, link_id), _)| *link_id)
            .max_by_key(|link_id| link_id.value())
    }

    /// Returns the newest live authenticated generation for one peer,
    /// regardless of who initiated the link.
    pub(crate) fn current_peer_link(&self, peer: PeerId) -> Option<LinkId> {
        let Ok(mut links) = self.links.lock() else {
            return None;
        };
        links.retain(|_, route| !route.sender.is_closed());
        links
            .keys()
            .filter(|(route_peer, _)| *route_peer == peer)
            .map(|(_, link_id)| *link_id)
            .max_by_key(|link_id| link_id.value())
    }

    /// Active delivery generations, including multiple links to one peer.
    /// A poisoned registry is unavailable, not evidence of an empty owner.
    pub(crate) fn live_route_count(&self) -> Option<usize> {
        let links = self.links.lock().ok()?;
        Some(
            links
                .values()
                .filter(|route| !route.sender.is_closed())
                .count(),
        )
    }

    /// Peers that currently have a live authenticated link, either direction.
    ///
    /// Closed senders are dropped first. The result is capped so a caller
    /// that prefers an established session cannot walk an unbounded map.
    pub(crate) fn live_peer_ids(&self) -> Vec<PeerId> {
        let Ok(mut links) = self.links.lock() else {
            return Vec::new();
        };
        links.retain(|_, route| !route.sender.is_closed());
        let mut peers: Vec<PeerId> = links.keys().map(|(peer, _)| *peer).collect();
        peers.sort();
        peers.dedup();
        const MAX_LIVE_PEERS: usize = 64;
        if peers.len() > MAX_LIVE_PEERS {
            peers.truncate(MAX_LIVE_PEERS);
        }
        peers
    }

    /// Registers one bounded queue for this authenticated peer generation.
    /// A peer may hold concurrent inbound and outbound links; generation keys
    /// keep delivery and response correlation attached to the exact socket.
    pub(crate) fn register(
        &self,
        peer: PeerId,
        link_id: LinkId,
        sender: tokio::sync::mpsc::Sender<Ntcp2RouterDeliveryMessage>,
    ) -> bool {
        self.register_link(peer, link_id, sender, false)
    }

    /// Registers a route established by the outbound peer dial owner.
    pub(crate) fn register_outbound(
        &self,
        peer: PeerId,
        link_id: LinkId,
        sender: tokio::sync::mpsc::Sender<Ntcp2RouterDeliveryMessage>,
    ) -> bool {
        self.outbound_dial_admitted() && self.register_link(peer, link_id, sender, true)
    }

    fn register_link(
        &self,
        peer: PeerId,
        link_id: LinkId,
        sender: tokio::sync::mpsc::Sender<Ntcp2RouterDeliveryMessage>,
        outbound: bool,
    ) -> bool {
        let Ok(mut links) = self.links.lock() else {
            return false;
        };
        if links
            .get(&(peer, link_id))
            .is_some_and(|route| !route.sender.is_closed())
        {
            return false;
        }
        links.insert((peer, link_id), Ntcp2RouterLinkRoute { sender, outbound });
        true
    }

    /// Removes one route only when its link generation still owns the peer.
    pub(crate) fn remove(&self, peer: PeerId, link_id: LinkId) {
        let Ok(mut links) = self.links.lock() else {
            return;
        };
        links.remove(&(peer, link_id));
        if let Ok(mut pending) = self.pending_lookups.lock() {
            pending.remove(&(peer, link_id));
        }
    }

    /// Tracks one expected direct DatabaseSearchReply/DatabaseStore per
    /// authenticated peer generation. The active-link ceiling bounds entries.
    pub(crate) fn register_lookup(
        &self,
        peer: PeerId,
        link_id: LinkId,
        key: Hash,
        now_ms: u64,
        expires_ms: u64,
        maximum: usize,
    ) -> bool {
        self.register_owned_lookup(
            Ntcp2LookupOwner::Participant,
            peer,
            link_id,
            key,
            now_ms,
            expires_ms,
            maximum,
        )
    }

    pub(crate) fn register_controlled_lookup(
        &self,
        peer: PeerId,
        link_id: LinkId,
        key: Hash,
        now_ms: u64,
        expires_ms: u64,
        maximum: usize,
    ) -> bool {
        self.register_owned_lookup(
            Ntcp2LookupOwner::ControlledProbe,
            peer,
            link_id,
            key,
            now_ms,
            expires_ms,
            maximum,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn register_owned_lookup(
        &self,
        owner: Ntcp2LookupOwner,
        peer: PeerId,
        link_id: LinkId,
        key: Hash,
        now_ms: u64,
        expires_ms: u64,
        maximum: usize,
    ) -> bool {
        if self.lookup_owner != owner
            || maximum == 0
            || expires_ms <= now_ms
            || !self.is_current(peer, link_id)
        {
            return false;
        }
        let Ok(mut pending) = self.pending_lookups.lock() else {
            return false;
        };
        pending.retain(|_, (_, expiry)| now_ms < *expiry);
        if pending.len() >= maximum || pending.contains_key(&(peer, link_id)) {
            return false;
        }
        pending.insert((peer, link_id), (key, expires_ms));
        true
    }

    /// Consumes a direct lookup response only when authenticated peer,
    /// current link generation, key, and pending deadline all match.
    /// Returns the immutable owner, never an inferred qualification receipt.
    pub(crate) fn correlate_lookup_response(
        &self,
        peer: PeerId,
        link_id: LinkId,
        key: Hash,
        now_ms: u64,
    ) -> Option<Ntcp2LookupOwner> {
        if !self.is_current(peer, link_id) {
            return None;
        }
        let Ok(mut pending) = self.pending_lookups.lock() else {
            return None;
        };
        let (expected, expires_ms) = pending.get(&(peer, link_id)).copied()?;
        if now_ms >= expires_ms {
            pending.remove(&(peer, link_id));
            return None;
        }
        if expected != key {
            return None;
        }
        pending.remove(&(peer, link_id));
        Some(self.lookup_owner)
    }

    /// Removes one pending response expectation after the matching send was
    /// rejected before it entered an authenticated link queue.
    pub(crate) fn cancel_lookup(&self, peer: PeerId, link_id: LinkId) {
        self.cancel_owned_lookup(Ntcp2LookupOwner::Participant, peer, link_id);
    }

    pub(crate) fn cancel_controlled_lookup(&self, peer: PeerId, link_id: LinkId) {
        self.cancel_owned_lookup(Ntcp2LookupOwner::ControlledProbe, peer, link_id);
    }

    fn cancel_owned_lookup(&self, owner: Ntcp2LookupOwner, peer: PeerId, link_id: LinkId) {
        if self.lookup_owner == owner
            && let Ok(mut pending) = self.pending_lookups.lock()
        {
            pending.remove(&(peer, link_id));
        }
    }

    /// Checks that an inbound event still belongs to its registered
    /// authenticated connection generation.
    pub(crate) fn is_current(&self, peer: PeerId, link_id: LinkId) -> bool {
        let Ok(mut links) = self.links.lock() else {
            return false;
        };
        let key = (peer, link_id);
        let current = links
            .get(&key)
            .is_some_and(|route| !route.sender.is_closed());
        if !current
            && links
                .get(&key)
                .is_some_and(|route| route.sender.is_closed())
        {
            links.remove(&key);
        }
        current
    }

    /// Attempts bounded delivery and returns the exact selected generation.
    #[cfg(test)]
    fn deliver_with_link(
        &self,
        peer: PeerId,
        bytes: Vec<u8>,
    ) -> (RouterDeliveryOutcome, Option<LinkId>) {
        let (outcome, link, _) = self.deliver_with_link_and_receipt(peer, bytes, false);
        (outcome, link)
    }

    /// Delivers one message on an exact authenticated peer generation.
    pub(crate) fn deliver_on_link(
        &self,
        peer: PeerId,
        link_id: LinkId,
        bytes: Vec<u8>,
    ) -> (RouterDeliveryOutcome, Option<LinkId>) {
        if bytes.is_empty() || bytes.len() > MAX_ROUTER_I2NP_BYTES {
            return (RouterDeliveryOutcome::TooLarge, None);
        }
        if !self.is_current(peer, link_id) {
            return (RouterDeliveryOutcome::NoActiveSession, None);
        }
        let Ok(mut links) = self.links.lock() else {
            return (RouterDeliveryOutcome::NoActiveSession, None);
        };
        let key = (peer, link_id);
        let Some(route) = links
            .get(&key)
            .filter(|route| !route.sender.is_closed())
            .cloned()
        else {
            return (RouterDeliveryOutcome::NoActiveSession, None);
        };
        match route.sender.try_send(Ntcp2RouterDeliveryMessage {
            bytes,
            completion: None,
        }) {
            Ok(()) => (RouterDeliveryOutcome::Accepted, Some(link_id)),
            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                (RouterDeliveryOutcome::QueueFull, Some(link_id))
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                links.remove(&key);
                (RouterDeliveryOutcome::NoActiveSession, None)
            }
        }
    }

    fn deliver_with_link_and_receipt(
        &self,
        peer: PeerId,
        bytes: Vec<u8>,
        completion: bool,
    ) -> (
        RouterDeliveryOutcome,
        Option<LinkId>,
        Option<tokio::sync::oneshot::Receiver<bool>>,
    ) {
        if bytes.is_empty() || bytes.len() > MAX_ROUTER_I2NP_BYTES {
            return (RouterDeliveryOutcome::TooLarge, None, None);
        }
        let Ok(mut links) = self.links.lock() else {
            return (RouterDeliveryOutcome::NoActiveSession, None, None);
        };
        let Some((key, route)) = links
            .iter()
            .filter(|((route_peer, _), route)| *route_peer == peer && !route.sender.is_closed())
            .max_by_key(|((_, link_id), _)| link_id.value())
            .map(|(key, route)| (*key, route.clone()))
        else {
            return (RouterDeliveryOutcome::NoActiveSession, None, None);
        };
        let (completion_sender, completion_receiver) = if completion {
            let (sender, receiver) = tokio::sync::oneshot::channel();
            (Some(sender), Some(receiver))
        } else {
            (None, None)
        };
        match route.sender.try_send(Ntcp2RouterDeliveryMessage {
            bytes,
            completion: completion_sender,
        }) {
            Ok(()) => (
                RouterDeliveryOutcome::Accepted,
                Some(key.1),
                completion_receiver,
            ),
            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                (RouterDeliveryOutcome::QueueFull, Some(key.1), None)
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                links.remove(&key);
                (RouterDeliveryOutcome::NoActiveSession, None, None)
            }
        }
    }
}

/// Narrow transport-neutral outbound capability.
///
/// The owner first resolves established SSU2 sessions through the
/// existing `send_i2np` seam, then uses the bounded authenticated
/// NTCP2 link registry on a direct miss. No task is spawned per
/// delivery; per-link and runtime queue limits remain authoritative.
/// The type lives in the daemon so tunnel/NetDB/client crates never
/// receive a global router context.
#[derive(Clone)]
pub struct RouterDeliveryService {
    service: Ssu2RuntimeService,
    ntcp2: Arc<Mutex<Option<Ntcp2RouterDeliveryRegistry>>>,
    validated_targets: Arc<Mutex<Option<Arc<dyn ValidatedTransitTargetResolver>>>>,
}

impl fmt::Debug for RouterDeliveryService {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let has_validated_target_resolver = self
            .validated_targets
            .lock()
            .is_ok_and(|slot| slot.is_some());
        formatter
            .debug_struct("RouterDeliveryService")
            .field(
                "has_validated_target_resolver",
                &has_validated_target_resolver,
            )
            .finish_non_exhaustive()
    }
}

impl RouterDeliveryService {
    /// Wraps the daemon-owned runtime service.
    pub fn new(service: Ssu2RuntimeService) -> Self {
        Self {
            service,
            ntcp2: Arc::new(Mutex::new(None)),
            validated_targets: Arc::new(Mutex::new(None)),
        }
    }

    /// Installs the composition-supplied validated-target resolver seam.
    pub(crate) fn install_validated_target_resolver(
        &self,
        resolver: Arc<dyn ValidatedTransitTargetResolver>,
    ) -> bool {
        let Ok(mut targets) = self.validated_targets.lock() else {
            return false;
        };
        *targets = Some(resolver);
        true
    }

    /// Resolves a validated transit target when the resolver seam is installed.
    pub(crate) fn resolve_validated_target(
        &self,
        router: &Hash,
    ) -> Option<Result<ValidatedTransitTarget, TransitTargetRefusal>> {
        let resolver = {
            let targets = self.validated_targets.lock().ok()?;
            Arc::clone(targets.as_ref()?)
        };
        Some(resolver.resolve(router))
    }

    /// Requests one bounded outbound dial through the existing private
    /// NTCP2 dial-request queue. Returns false when no queue is attached
    /// or the bounded queue refuses the request.
    pub(crate) fn request_outbound_dial(&self, peer: PeerId) -> bool {
        self.with_ntcp2_registry(|registry| registry.request_outbound_dial(peer))
            .unwrap_or(false)
    }

    /// Attaches the daemon-owned NTCP2 link registry for bounded fallback
    /// when the existing SSU2 session owner has no active peer session.
    pub(crate) fn attach_ntcp2_registry(&self, registry: Ntcp2RouterDeliveryRegistry) -> bool {
        let Ok(mut ntcp2) = self.ntcp2.lock() else {
            return false;
        };
        *ntcp2 = Some(registry);
        true
    }

    pub(crate) fn note_participant_profile(
        &self,
        peer: PeerId,
        profile: ParticipantTransportProfile,
    ) -> bool {
        self.with_ntcp2_registry(|registry| registry.note_participant_profile(peer, profile))
            .unwrap_or(false)
    }

    #[cfg(test)]
    pub(crate) fn note_ntcp2_dial_failed(&self, peer: PeerId) -> bool {
        self.with_ntcp2_registry(|registry| registry.note_ntcp2_dial_failed(peer))
            .unwrap_or(false)
    }

    pub(crate) fn ntcp2_peer_link(&self, peer: PeerId) -> Option<LinkId> {
        self.with_ntcp2_registry(|registry| registry.current_peer_link(peer))
            .flatten()
    }

    /// Authenticated peers a direct request can use without waiting for a dial.
    ///
    /// Both session families are included. A peer with no live link is absent.
    pub(crate) fn live_session_peers(&self) -> Vec<PeerId> {
        let mut peers: Vec<PeerId> = self
            .service
            .active_peer_hashes()
            .into_iter()
            .map(PeerId::from_hash)
            .collect();
        peers.extend(self.live_ntcp2_peers());
        peers.sort();
        peers.dedup();
        peers
    }

    /// Authenticated NTCP2 peers a build can use without waiting for a dial.
    pub(crate) fn live_ntcp2_peers(&self) -> Vec<PeerId> {
        self.with_ntcp2_registry(|registry| registry.live_peer_ids())
            .unwrap_or_default()
    }

    pub(crate) fn with_ntcp2_registry<R>(
        &self,
        inspect: impl FnOnce(&Ntcp2RouterDeliveryRegistry) -> R,
    ) -> Option<R> {
        let Ok(guard) = self.ntcp2.lock() else {
            return None;
        };
        guard.as_ref().map(inspect)
    }

    /// Delivers one validated request to its established session.
    ///
    /// Cancellation is checked before admission; no delivery task is
    /// spawned. Unknown/not-established peers report
    /// `NoActiveSession` explicitly.
    pub fn deliver(
        &self,
        request: RouterDeliveryRequest,
        cancellation: &CancellationToken,
    ) -> RouterDeliveryOutcome {
        self.deliver_with_transport(request, cancellation).0
    }

    /// Applies the NTCP2-preferred participant selector and returns the exact
    /// family/link generation selected for diagnostics and qualification.
    pub(crate) fn deliver_with_transport(
        &self,
        request: RouterDeliveryRequest,
        cancellation: &CancellationToken,
    ) -> (RouterDeliveryOutcome, Option<RouterDeliveryTransport>) {
        let (outcome, transport, _) = self.deliver_inner(request, cancellation, false);
        (outcome, transport)
    }

    /// Delivers one message and returns a private source-owned completion
    /// ticket where the selected writer supports it.
    pub(crate) fn deliver_with_ticket(
        &self,
        request: RouterDeliveryRequest,
        cancellation: &CancellationToken,
    ) -> (
        RouterDeliveryOutcome,
        Option<RouterDeliveryTransport>,
        Option<RouterDeliveryTicket>,
    ) {
        let peer = request.peer;
        let (outcome, transport, ticket) = self.deliver_inner(request, cancellation, true);
        (
            outcome,
            transport,
            ticket.zip(transport).map(|(receiver, transport)| {
                RouterDeliveryTicket::from_receiver(peer, transport, receiver)
            }),
        )
    }

    /// Delivers one request only through a live authenticated NTCP2 link.
    ///
    /// The public trial destination uses this for every send, so a window
    /// cannot silently fall back to SSU2 when the link is gone. With no
    /// live link the call queues one bounded dial request and reports
    /// `NoActiveSession`; nothing reaches the SSU2 service.
    pub(crate) fn deliver_ntcp2_only_with_ticket(
        &self,
        request: RouterDeliveryRequest,
        cancellation: &CancellationToken,
    ) -> (
        RouterDeliveryOutcome,
        Option<RouterDeliveryTransport>,
        Option<RouterDeliveryTicket>,
    ) {
        if cancellation.is_cancelled() {
            return (RouterDeliveryOutcome::Cancelled, None, None);
        }
        let RouterDeliveryRequest { peer, message, .. } = request;
        let ntcp2_bytes = message.as_bytes().to_vec();
        let registry = self.ntcp2.lock().ok().and_then(|guard| guard.clone());
        let Some(registry) = registry else {
            return (RouterDeliveryOutcome::NoActiveSession, None, None);
        };
        if registry.current_peer_link(peer).is_none() {
            if !registry.ntcp2_dial_pending(peer) {
                registry.set_ntcp2_dial_pending(peer, true);
                registry.request_outbound_dial(peer);
            }
            return (RouterDeliveryOutcome::NoActiveSession, None, None);
        }
        let (outcome, link_id, completion) =
            registry.deliver_with_link_and_receipt(peer, ntcp2_bytes, true);
        if outcome == RouterDeliveryOutcome::Accepted {
            registry.clear_ntcp2_dial_failure(peer);
        }
        let transport = link_id.map(RouterDeliveryTransport::Ntcp2);
        let ticket = completion.zip(transport).map(|(receiver, transport)| {
            RouterDeliveryTicket::from_receiver(peer, transport, receiver)
        });
        (outcome, transport, ticket)
    }

    fn deliver_inner(
        &self,
        request: RouterDeliveryRequest,
        cancellation: &CancellationToken,
        with_ticket: bool,
    ) -> (
        RouterDeliveryOutcome,
        Option<RouterDeliveryTransport>,
        Option<tokio::sync::oneshot::Receiver<bool>>,
    ) {
        if cancellation.is_cancelled() {
            return (RouterDeliveryOutcome::Cancelled, None, None);
        }
        let RouterDeliveryRequest {
            peer,
            message,
            timeout,
        } = request;
        let ntcp2_bytes = message.as_bytes().to_vec();
        let registry = self.ntcp2.lock().ok().and_then(|guard| guard.clone());
        if let Some(registry) = registry.as_ref() {
            if registry.current_peer_link(peer).is_some() {
                let (outcome, link_id, completion) =
                    registry.deliver_with_link_and_receipt(peer, ntcp2_bytes, with_ticket);
                if outcome == RouterDeliveryOutcome::Accepted {
                    registry.clear_ntcp2_dial_failure(peer);
                }
                return (
                    outcome,
                    link_id.map(RouterDeliveryTransport::Ntcp2),
                    completion,
                );
            }
            match registry.participant_profile(peer) {
                Some(ParticipantTransportProfile::Ntcp2Qualified { ssu2: false })
                    if registry.ntcp2_dial_failed(peer) =>
                {
                    return (RouterDeliveryOutcome::NoActiveSession, None, None);
                }
                Some(ParticipantTransportProfile::Ntcp2Qualified { .. })
                    if !registry.ntcp2_dial_failed(peer) =>
                {
                    if !registry.ntcp2_dial_pending(peer) {
                        registry.set_ntcp2_dial_pending(peer, true);
                        registry.request_outbound_dial(peer);
                    }
                    return (RouterDeliveryOutcome::NoActiveSession, None, None);
                }
                _ => {}
            }
        }
        let encoded = match EncodedI2npMessage::new(ntcp2_bytes.clone()) {
            Ok(encoded) => encoded,
            Err(_) => return (RouterDeliveryOutcome::TooLarge, None, None),
        };
        let (ssu2_outcome, ssu2_link, ssu2_ticket) = if with_ticket {
            let (outcome, link_id, ticket) =
                self.service.send_i2np_with_receipt(peer, encoded, timeout);
            (outcome, link_id, ticket)
        } else {
            let (outcome, link_id) = self.service.send_i2np_with_link(peer, encoded, timeout);
            (outcome, link_id, None)
        };
        let outcome = match ssu2_outcome {
            Ssu2SendOutcome::Accepted => RouterDeliveryOutcome::Accepted,
            Ssu2SendOutcome::QueueFull => RouterDeliveryOutcome::QueueFull,
            Ssu2SendOutcome::ResourceDenied => RouterDeliveryOutcome::ResourceDenied,
            Ssu2SendOutcome::Closed => RouterDeliveryOutcome::NoActiveSession,
            Ssu2SendOutcome::TooLarge => RouterDeliveryOutcome::TooLarge,
            Ssu2SendOutcome::DeadlineElapsed => RouterDeliveryOutcome::DeadlineElapsed,
        };
        if outcome != RouterDeliveryOutcome::NoActiveSession {
            let transport = ssu2_link.map(RouterDeliveryTransport::Ssu2);
            return (outcome, transport, ssu2_ticket);
        }
        let Some(registry) = registry else {
            return (outcome, None, None);
        };
        if matches!(
            registry.participant_profile(peer),
            Some(ParticipantTransportProfile::Ntcp2Qualified { .. })
        ) {
            return (RouterDeliveryOutcome::NoActiveSession, None, None);
        }
        let (outcome, link_id, completion) =
            registry.deliver_with_link_and_receipt(peer, ntcp2_bytes, with_ticket);
        if outcome == RouterDeliveryOutcome::NoActiveSession {
            registry.request_outbound_dial(peer);
        }
        if outcome == RouterDeliveryOutcome::Accepted {
            registry.clear_ntcp2_dial_failure(peer);
        }
        (
            outcome,
            link_id.map(RouterDeliveryTransport::Ntcp2),
            completion,
        )
    }
}

/// Failures constructing or starting the daemon-owned SSU2 service.
#[derive(Debug, Error)]
pub enum Ssu2ServiceError {
    /// The `[ssu2]` surface violates the strict controlled profile.
    #[error("SSU2 controlled profile rejected: {0}")]
    ControlledProfile(String),
    /// Local identity material was rejected.
    #[error("SSU2 identity material is invalid")]
    InvalidIdentity,
    /// The runtime configuration mapping failed validation.
    #[error("SSU2 runtime configuration is invalid: {0}")]
    RuntimeConfig(String),
    /// No loopback socket family was available.
    #[error("SSU2 service has no loopback socket to bind")]
    NoSocket,
    /// The OS rejected the UDP bind.
    #[error("SSU2 socket bind failed")]
    Bind,
    /// Shared service state was unavailable.
    #[error("SSU2 service state unavailable")]
    State,
    /// The child scope could not retain the loop task.
    #[error("SSU2 loop task rejected by scope")]
    Scope,
    /// The persistent router identity could not be loaded.
    #[error("SSU2 router identity unavailable: {0}")]
    Identity(String),
}

impl From<i2pr_runtime::Ssu2BindError> for Ssu2ServiceError {
    fn from(error: i2pr_runtime::Ssu2BindError) -> Self {
        match error {
            i2pr_runtime::Ssu2BindError::NoSocket => Self::NoSocket,
            i2pr_runtime::Ssu2BindError::Bind => Self::Bind,
            i2pr_runtime::Ssu2BindError::State => Self::State,
            i2pr_runtime::Ssu2BindError::Scope => Self::Scope,
        }
    }
}

/// Maps the daemon `[ssu2]` surface to the runtime policy.
///
/// Daemon ceilings stay authoritative; runtime-only fields use the
/// bounded runtime defaults clamped to the daemon ceilings so both
/// bounds hold without double buffering.
pub fn ssu2_runtime_config_from(
    config: &Ssu2Config,
) -> Result<Ssu2RuntimeConfig, Ssu2ServiceError> {
    let default_limits = Ssu2RuntimeLimits::default();
    let default_deadlines = Ssu2RuntimeDeadlines::default();
    let max_active_per_ip = default_limits
        .max_active_per_ip
        .min(config.max_active_sessions);
    let max_active_per_subnet = default_limits
        .max_active_per_subnet
        .min(config.max_active_sessions);
    let dial = default_deadlines.dial.max(config.handshake_timeout);
    let runtime = Ssu2RuntimeConfig {
        limits: Ssu2RuntimeLimits {
            max_pending_handshakes: config.max_pending_handshakes,
            max_pending_per_ip: config.max_pending_per_ip,
            max_pending_per_subnet: config.max_pending_per_subnet,
            max_active_sessions: config.max_active_sessions,
            max_active_per_ip: max_active_per_ip.max(1),
            max_active_per_subnet: max_active_per_subnet.max(1),
            max_outbound_datagrams: config.max_datagram_queue_items,
            max_outbound_bytes: config.max_datagram_queue_bytes,
            max_inbound_i2np_queue: config.max_inbound_i2np_queue,
            // The relay handoff is a separate bounded queue.
            max_inbound_relay_queue: default_limits.max_inbound_relay_queue,
        },
        deadlines: Ssu2RuntimeDeadlines {
            handshake: config.handshake_timeout,
            dial,
            idle: config.idle_timeout,
            // The keepalive rides the **existing** session
            // scheduler, so it is a deadline and not a task. Its
            // interval is the transport's own constant, so there is no
            // second value to disagree with. A router without the
            // pool sends no keepalive at all.
            keepalive: config
                .peer_pool
                .then(|| Duration::from_millis(i2pr_runtime::KEEPALIVE_INTERVAL_MS)),
            queue_wait: default_deadlines.queue_wait,
            drain: default_deadlines.drain,
            scheduler_poll_max: config.scheduler_poll_max,
        },
        prefixes: i2pr_runtime::IpPrefixPolicy::default(),
        // The observation lifetime is the transport's own, and the
        // runtime reads it back from the tracker's policy. The daemon's
        // configuration surface gains no key for it.
        reachability: i2pr_runtime::Ssu2RuntimeReachability::default(),
        // Explicit-bind corroboration. This is the *only*
        // production route to `Reachable`, so it matters rather than being
        // inert -- but it still records only through the narrow bind note, and
        // only when `publish_bound_address` admits the bind. With the key off,
        // the runtime still refuses every non-loopback publication.
        // The runtime's own cadence for re-proving the path in use.
        // The daemon passes the default; this is a runtime knob, not an
        // operator key, and no configuration surface gains a field for it.
        path_revalidation_interval_ms: i2pr_runtime::PATH_REVALIDATION_INTERVAL_MS,
        explicit_bind_corroboration: true,
        // May the bound address be published? Off by default; the
        // operator's key is the only thing that widens it.
        publish_bound_address: config.publish_bound_address,
        // The operator's existing `ssu2.peer_test` opt-in gates the
        // in-band three-party peer test. No second key is added: a separate
        // switch would let an operator enable half a protocol.
        peer_test: config.peer_test,
        // Same posture for the controlled peer-test evidence path: the
        // service parses and routes peer-test datagrams but never responds on its
        // own, records nothing without a live started test, and starts tests only
        // through the narrow controlled APIs the M12 activation composition calls.
        controlled_peer_test: true,
        external_ipv4: config.external_ipv4,
        configured_ssu2_port: config.port,
        // Ssu2DaemonService rejects every non-qualified bind above. The
        // private-LAN and controlled-loopback profiles are explicit local
        // qualification modes; ordinary/default-off startup never constructs
        // this runtime observer.
        qualification_observer: true,
        // The introducer (Bob) role runs only behind the
        // explicit `ssu2.introducer_service` opt-in. It stays
        // non-advertised and default-off.
        introducer_service: config.introducer_service,
        // The requester (Alice) role runs only behind the
        // explicit `ssu2.relay_requester` opt-in. It stays
        // non-advertised and default-off.
        relay_requester: config.relay_requester,
        relay_target: config.relay_target,
        pq_hybrid_enabled: config.pq_hybrid_enabled,
    };
    runtime
        .validate()
        .map_err(|error| Ssu2ServiceError::RuntimeConfig(format!("{error}")))
}

fn private_lan_bind_valid(config: &Ssu2Config) -> bool {
    config.enabled
        && config.port >= 1024
        && config.bind_ipv6.is_none()
        && matches!(config.bind_ipv4, Some(std::net::IpAddr::V4(ip)) if ip.is_private())
}

/// Builds the profile-permitted socket selection for the daemon-owned service.
///
/// Both families are re-validated fail-closed here so a future config
/// bypass cannot reach the socket layer. At least one permitted family
/// must be present; `port` comes from the daemon surface (`0` selects
/// an ephemeral port for tests).
pub fn ssu2_socket_config_from(config: &Ssu2Config) -> Result<Ssu2SocketConfig, Ssu2ServiceError> {
    if !config.enabled {
        return Err(Ssu2ServiceError::ControlledProfile(
            "SSU2 service requires enabled = true".to_owned(),
        ));
    }
    // The router may publish **its own** SSU2 address behind an
    // explicit opt-in. The publication is confined to the controlled
    // loopback profile: the runtime's publication material is refused for
    // any non-loopback bind, so a private-LAN bind could never earn the
    // address, and the switch is refused there rather than silently
    // publishing nothing.
    if config.advertise
        && config.qualification_profile == crate::config::Ssu2QualificationProfile::PrivateLan
    {
        return Err(Ssu2ServiceError::ControlledProfile(
            "the private-LAN SSU2 profile cannot publish an SSU2 address".to_owned(),
        ));
    }
    if config.qualification_profile == crate::config::Ssu2QualificationProfile::PrivateLan
        && !private_lan_bind_valid(config)
    {
        return Err(Ssu2ServiceError::ControlledProfile(
            "private-LAN SSU2 requires one RFC1918 IPv4 bind and an explicit non-privileged port"
                .to_owned(),
        ));
    }
    let ipv4 = match config.bind_ipv4 {
        Some(ip) => {
            let allowed = ip.is_loopback()
                || (config.public_bind
                    && crate::ntcp2_activation::operator_bind_address_permitted(ip))
                || (config.qualification_profile
                    == crate::config::Ssu2QualificationProfile::PrivateLan
                    && matches!(ip, std::net::IpAddr::V4(address) if address.is_private()));
            if !allowed {
                return Err(Ssu2ServiceError::ControlledProfile(
                    "SSU2 IPv4 bind is outside the selected qualification profile".to_owned(),
                ));
            }
            Some(SocketAddr::new(ip, config.port))
        }
        None => None,
    };
    let ipv6 = match config.bind_ipv6 {
        Some(ip) => {
            // IPv6 has one shape only — loopback, or a non-loopback
            // unicast literal the operator's bind authority admits. There is no
            // private-LAN IPv6 arm, because the operator profile is
            // RFC1918 IPv4 by contract.
            let allowed = ip.is_loopback()
                || (config.public_bind
                    && crate::ntcp2_activation::operator_bind_address_permitted(ip));
            if !allowed {
                return Err(Ssu2ServiceError::ControlledProfile(
                    "SSU2 IPv6 bind is outside the selected qualification profile".to_owned(),
                ));
            }
            Some(SocketAddr::new(ip, config.port))
        }
        None => None,
    };
    if ipv4.is_none() && ipv6.is_none() {
        return Err(Ssu2ServiceError::NoSocket);
    }
    Ok(Ssu2SocketConfig { ipv4, ipv6 })
}

/// I2P Base64 alphabet (`A-Za-z0-9-~`, `=` padding) for controlled
/// RouterInfo construction. Matches the SAM correction.
fn i2p_b64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-~";
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let mut n: u32 = 0;
        for byte in chunk {
            n = (n << 8) | u32::from(*byte);
        }
        n <<= 8 * (3 - chunk.len());
        let digits = match chunk.len() {
            1 => 2,
            2 => 3,
            _ => 4,
        };
        for index in 0..digits {
            output.push(ALPHABET[((n >> (18 - 6 * index)) & 0x3f) as usize] as char);
        }
        for _ in digits..4 {
            output.push('=');
        }
    }
    output
}

fn wall_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(1_700_000_000)
}

/// Builds controlled loopback SSU2 identity material for one daemon
/// service instance.
///
/// The caller supplies the persistent router bundle (loaded from the
/// daemon data directory). Static/intro secrets come from the OS
/// CSPRNG; the signed RouterInfo carries exactly one loopback SSU2
/// address for the supplied host/port with the controlled
/// `router.version`/`netId` options the pinned reference requires
/// for ingest. No secret material appears in diagnostics. The address
/// is loopback-only and `advertise = false` stays mandatory, so the
/// record is never a public advertisement.
pub fn generate_controlled_identity(
    bundle: &RouterIdentityBundle,
    host: &str,
    port: u16,
) -> Result<Ssu2IdentityMaterial, Ssu2ServiceError> {
    let hash = bundle
        .identity()
        .hash()
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let material = Ssu2TransportIdentityMaterial::generate(*hash.as_bytes(), &mut OsRng)
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    generate_controlled_identity_with_keys(bundle, host, port, &material)
}

/// Builds controlled SSU2 identity material from persistent transport keys.
///
/// The keys must be bound to the supplied router identity. This is the
/// production daemon path; the ephemeral wrapper above is retained for focused
/// unit tests and controlled fixtures.
pub fn generate_controlled_identity_with_keys(
    bundle: &RouterIdentityBundle,
    host: &str,
    port: u16,
    transport: &Ssu2TransportIdentityMaterial,
) -> Result<Ssu2IdentityMaterial, Ssu2ServiceError> {
    generate_identity_with_keys(
        bundle,
        host,
        port,
        transport,
        Ssu2SessionIdentityProfile::Controlled(None),
    )
}

pub(crate) fn generate_mtu_qualification_identity_with_keys(
    bundle: &RouterIdentityBundle,
    host: &str,
    port: u16,
    transport: &Ssu2TransportIdentityMaterial,
    mtu: u16,
) -> Result<Ssu2IdentityMaterial, Ssu2ServiceError> {
    generate_identity_with_keys(
        bundle,
        host,
        port,
        transport,
        Ssu2SessionIdentityProfile::Controlled(Some(mtu)),
    )
}

/// Session RouterInfo parameters for an operator public bind.
///
/// `capabilities` is the runtime-authored live capability state for the
/// published host's address family; it is never read from configuration
/// here. Pre-bind or unpublished callers pass [`Ssu2LiveCapabilities::NONE`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct OperatorBindSessionParams {
    pub external_ipv4: Option<std::net::Ipv4Addr>,
    pub declared_external_suppressed: bool,
    pub capabilities: Ssu2LiveCapabilities,
}

/// The host an operator-bind session record publishes, if any.
///
/// A non-routable bind publishes the declared external IPv4 unless a
/// firewalled peer test suppressed it; a globally routable bind publishes
/// its own address. `None` is the unpublished `s`/`i`/`v` form.
pub(crate) fn operator_bind_published_host(
    bind_ip: std::net::IpAddr,
    external_ipv4: Option<std::net::Ipv4Addr>,
    declared_external_suppressed: bool,
) -> Option<std::net::IpAddr> {
    if !i2pr_runtime::is_globally_routable_unicast(bind_ip) {
        if declared_external_suppressed {
            None
        } else {
            external_ipv4.map(std::net::IpAddr::V4)
        }
    } else {
        Some(bind_ip)
    }
}

/// The family of [`operator_bind_published_host`], for querying the
/// runtime's per-family capability seam.
pub(crate) fn operator_bind_published_family(
    bind_ip: std::net::IpAddr,
    external_ipv4: Option<std::net::Ipv4Addr>,
    declared_external_suppressed: bool,
) -> Option<i2pr_transport::AddressFamily> {
    operator_bind_published_host(bind_ip, external_ipv4, declared_external_suppressed).map(|host| {
        match host {
            std::net::IpAddr::V4(_) => i2pr_transport::AddressFamily::Ipv4,
            std::net::IpAddr::V6(_) => i2pr_transport::AddressFamily::Ipv6,
        }
    })
}

/// Builds SSU2 identity material for an operator public bind.
///
/// `bind_host` is the configured socket bind. On a non-routable bind the
/// record names `external_ipv4` when set, or i2pd's unpublished address
/// when the key is absent or suppressed after a firewalled peer test.
pub(crate) fn generate_operator_bind_identity_with_keys(
    bundle: &RouterIdentityBundle,
    bind_host: &str,
    port: u16,
    transport: &Ssu2TransportIdentityMaterial,
    params: OperatorBindSessionParams,
) -> Result<Ssu2IdentityMaterial, Ssu2ServiceError> {
    generate_identity_with_keys(
        bundle,
        bind_host,
        port,
        transport,
        Ssu2SessionIdentityProfile::OperatorBind(params),
    )
}

/// Reinstalls SessionConfirmed material after a firewalled peer test cleared
/// a declared external host.
pub(crate) fn reinstall_operator_session_router_info_after_declared_host_suppressed(
    bundle: &RouterIdentityBundle,
    service: &Ssu2RuntimeService,
    ssu2_config: &crate::config::Ssu2Config,
    transport: &Ssu2TransportIdentityMaterial,
    now_ms: u64,
) -> Result<(), i2pr_runtime::Ssu2PublicationUnavailable> {
    if !service.declared_external_session_suppressed() {
        return Ok(());
    }
    let Some(bound) = service
        .local_bound_endpoint()
        .map(Ssu2Endpoint::socket_addr)
    else {
        return Err(i2pr_runtime::Ssu2PublicationUnavailable::NoBoundSocket);
    };
    let capabilities = operator_bind_published_family(bound.ip(), ssu2_config.external_ipv4, true)
        .map_or(Ssu2LiveCapabilities::NONE, |family| {
            service.live_capabilities(family)
        });
    let params = OperatorBindSessionParams {
        external_ipv4: ssu2_config.external_ipv4,
        declared_external_suppressed: true,
        capabilities,
    };
    let identity = generate_operator_bind_identity_with_keys(
        bundle,
        &bound.ip().to_string(),
        bound.port(),
        transport,
        params,
    )
    .map_err(|_| i2pr_runtime::Ssu2PublicationUnavailable::InvalidPublication)?;
    service.install_local_router_info(identity.router_info, now_ms)
}

/// Re-dates and re-signs the router's own RouterInfo, and installs it.
///
/// The record the router publishes carries the publication date
/// the router signed at **startup**, so it ages out of the network's view.
/// The netdb's acceptance window is 24 hours
/// (`i2pr_netdb::DEFAULT_MAX_AGE`), and the reference's own netdb expires
/// routers between one and a half and twenty-seven hours
/// (`libi2pd/NetDb.hpp:49-51`), so a router that never re-dates publishes a
/// record the network will not accept.
///
/// The reference re-dates and re-signs its record before each publish
/// (`libi2pd/RouterInfo.cpp:1218`, `libi2pd/RouterContext.cpp:1474`). This
/// does the same: the **fresh** record is returned and installed, so the
/// record the router hands out in `SessionConfirmed` carries the fresh date
/// too.
///
/// A refused signing or installation produces no publication candidate.
/// The previous installed record is not returned as a substitute, and the
/// caller must not expose bytes that the runtime did not admit.
pub fn refresh_local_router_info_record(
    bundle: &RouterIdentityBundle,
    handle: &Ssu2PublicationHandle,
    now_ms: u64,
    ntcp2_endpoint: Option<SocketAddr>,
    ntcp2_scope: i2pr_runtime::Ntcp2DialScope,
) -> Option<Vec<u8>> {
    let installed = handle.service().installed_local_router_info()?;
    match i2pr_crypto::resign_router_info_with_published(
        bundle,
        &installed,
        Date::from_millis(now_ms),
    ) {
        Ok(fresh) => {
            // A record that names **both** transports is
            // installed through the scoped form, so the install gate
            // still verifies that the record's NTCP2 address names the
            // separately bound endpoint and falls inside the scope.
            //
            // The endpoint is **supplied**, never inferred from the
            // record: inferring it would make the test compare the
            // record with itself. A record that names no NTCP2 address
            // keeps the plain form, whose gate requires exactly that.
            let outcome = match ntcp2_endpoint {
                Some(endpoint) if router_info_names_ntcp2(&fresh) => handle
                    .service()
                    .install_scoped_dual_router_info(fresh.clone(), now_ms, endpoint, ntcp2_scope),
                _ => handle
                    .service()
                    .install_local_router_info(fresh.clone(), now_ms),
            };
            match outcome {
                Ok(()) => Some(fresh),
                Err(error) => {
                    tracing::warn!(
                        reason = ?error,
                        "the re-dated RouterInfo was not installed"
                    );
                    None
                }
            }
        }
        Err(error) => {
            tracing::warn!(reason = %error, "the local RouterInfo could not be re-dated");
            None
        }
    }
}

/// Whether one encoded RouterInfo names an NTCP2 address.
///
/// The re-dating path chooses between the plain install form and
/// the scoped dual-transport form by the record's **own** content, because
/// the two forms partition: the plain form requires a record that names no
/// NTCP2 address, and the scoped form requires a record that names exactly
/// one and that it names the separately bound endpoint.
///
/// A record that cannot be decoded names no NTCP2 address here, and the
/// install gate refuses it in turn: the two never disagree.
fn router_info_names_ntcp2(encoded: &[u8]) -> bool {
    let Ok(info) = RouterInfo::decode(encoded, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
    else {
        return false;
    };
    info.addresses()
        .iter()
        .any(|address| address.transport_style() == "NTCP2")
}

/// Builds a fresh, signed NTCP2 RouterInfo for the explicit loopback profile.
///
/// The persisted static key must already be bound to the supplied RouterIdentity.
/// This RouterInfo is local handshake material only; callers must not publish it.
pub fn generate_controlled_ntcp2_router_info(
    bundle: &RouterIdentityBundle,
    host: std::net::IpAddr,
    port: u16,
    network_id: u16,
    transport: &Ntcp2TransportIdentityMaterial,
) -> Result<Vec<u8>, Ssu2ServiceError> {
    if !host.is_loopback() || port < 1024 {
        return Err(Ssu2ServiceError::ControlledProfile(
            "NTCP2 controlled profile requires a loopback endpoint and fixed port".to_owned(),
        ));
    }
    let network_id = u8::try_from(network_id).map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let hash = bundle
        .identity()
        .hash()
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    if transport.router_hash() != hash.as_bytes() {
        return Err(Ssu2ServiceError::InvalidIdentity);
    }
    let static_key = transport.transport().key();
    let options = Mapping::from_entries(vec![
        ("host".to_owned(), host.to_string()),
        ("port".to_owned(), port.to_string()),
        ("v".to_owned(), "2".to_owned()),
        ("s".to_owned(), i2p_b64_encode(&static_key.public_bytes())),
        ("i".to_owned(), i2p_b64_encode(transport.transport().iv())),
    ])
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let address = RouterAddress::new(
        10,
        Date::from_millis(wall_secs().saturating_add(86_400).saturating_mul(1000)),
        "NTCP2".to_owned(),
        options,
    )
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let router_options = Mapping::from_entries(vec![
        (
            "router.version".to_owned(),
            CONTROLLED_ROUTER_VERSION.to_owned(),
        ),
        ("netId".to_owned(), network_id.to_string()),
    ])
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let info = bundle
        .sign_router_info(
            Date::from_millis(wall_secs().saturating_mul(1000)),
            vec![address],
            Vec::new(),
            router_options,
        )
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let encoded = info
        .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let decoded =
        i2pr_proto::RouterInfo::decode(&encoded, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    i2pr_crypto::verify_router_info(&decoded).map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let published_address = decoded
        .addresses()
        .iter()
        .find(|candidate| candidate.transport_style() == "NTCP2")
        .ok_or(Ssu2ServiceError::InvalidIdentity)?;
    if published_address.options().get("host") != Some(host.to_string().as_str())
        || published_address.options().get("port") != Some(port.to_string().as_str())
        || published_address.options().get("v") != Some("2")
    {
        return Err(Ssu2ServiceError::InvalidIdentity);
    }
    Ok(encoded)
}

/// Session RouterInfo for a public-path NTCP2 listener.
///
/// The host is `ssu2.external_ipv4` and the port is the listen port. The
/// bound socket is not an input, so an RFC1918 bind cannot become the host.
/// This record is what the handshake sends. NetDB publication remains the
/// separate `publish_bound_address` grant.
pub fn generate_public_path_ntcp2_session_router_info(
    bundle: &RouterIdentityBundle,
    external_ipv4: std::net::Ipv4Addr,
    listen_port: u16,
    network_id: u16,
    transport: &Ntcp2TransportIdentityMaterial,
) -> Result<Vec<u8>, Ssu2ServiceError> {
    if listen_port < 1024
        || !i2pr_runtime::is_globally_routable_unicast(std::net::IpAddr::V4(external_ipv4))
    {
        return Err(Ssu2ServiceError::ControlledProfile(
            "a public NTCP2 session record requires a globally routable external host and a non-privileged listen port"
                .to_owned(),
        ));
    }
    let network_id = u8::try_from(network_id).map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let hash = bundle
        .identity()
        .hash()
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    if transport.router_hash() != hash.as_bytes() {
        return Err(Ssu2ServiceError::InvalidIdentity);
    }
    let static_key = transport.transport().key();
    let options = Mapping::from_entries(vec![
        ("host".to_owned(), external_ipv4.to_string()),
        ("port".to_owned(), listen_port.to_string()),
        ("v".to_owned(), "2".to_owned()),
        ("s".to_owned(), i2p_b64_encode(&static_key.public_bytes())),
        ("i".to_owned(), i2p_b64_encode(transport.transport().iv())),
    ])
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let address = RouterAddress::new(
        10,
        Date::from_millis(wall_secs().saturating_add(86_400).saturating_mul(1000)),
        "NTCP2".to_owned(),
        options,
    )
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let router_options = Mapping::from_entries(vec![
        (
            "router.version".to_owned(),
            CONTROLLED_ROUTER_VERSION.to_owned(),
        ),
        ("netId".to_owned(), network_id.to_string()),
    ])
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let info = bundle
        .sign_router_info(
            Date::from_millis(wall_secs().saturating_mul(1000)),
            vec![address],
            Vec::new(),
            router_options,
        )
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let encoded = info
        .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let decoded =
        i2pr_proto::RouterInfo::decode(&encoded, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    i2pr_crypto::verify_router_info(&decoded).map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let published_address = decoded
        .addresses()
        .iter()
        .find(|candidate| candidate.transport_style() == "NTCP2")
        .ok_or(Ssu2ServiceError::InvalidIdentity)?;
    if published_address.options().get("host") != Some(external_ipv4.to_string().as_str())
        || published_address.options().get("port") != Some(listen_port.to_string().as_str())
    {
        return Err(Ssu2ServiceError::InvalidIdentity);
    }
    Ok(encoded)
}

/// Static-only NTCP2 address from independently loaded identity-bound material.
pub(crate) fn static_only_ntcp2_address(
    transport: &Ntcp2TransportIdentityMaterial,
    now_ms: u64,
) -> Result<RouterAddress, Ssu2ServiceError> {
    let options = Mapping::from_entries(vec![
        (
            "s".to_owned(),
            i2p_b64_encode(&transport.transport().key().public_bytes()),
        ),
        ("v".to_owned(), "2".to_owned()),
    ])
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    RouterAddress::new(
        14,
        Date::from_millis(now_ms.saturating_add(86_400_000)),
        "NTCP2".to_owned(),
        options,
    )
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)
}

/// Builds one signed RouterInfo for the explicit dual-transport loopback
/// qualification profile. Both endpoint/key tuples are copied from the live
/// owners' validated configuration and identity-bound stores. No capability
/// letters are added here; the controlled floodfill permit path may later
/// publish a separate `caps=f` snapshot after the live role is active.
pub fn generate_controlled_dual_transport_router_info(
    bundle: &RouterIdentityBundle,
    ssu2_endpoint: SocketAddr,
    ssu2_transport: &Ssu2TransportIdentityMaterial,
    ntcp2_endpoint: SocketAddr,
    ntcp2_transport: &Ntcp2TransportIdentityMaterial,
    network_id: u16,
) -> Result<Vec<u8>, Ssu2ServiceError> {
    generate_scoped_dual_transport_router_info(
        bundle,
        ssu2_endpoint,
        ssu2_transport,
        ntcp2_endpoint,
        ntcp2_transport,
        network_id,
        i2pr_runtime::Ntcp2DialScope::Loopback,
    )
}

/// Builds the controlled dual-loopback record with the local NTCP2
/// responder's explicit hybrid policy. No other profile inherits it.
pub(crate) fn generate_controlled_dual_transport_router_info_with_ntcp2_pq(
    bundle: &RouterIdentityBundle,
    ssu2_endpoint: SocketAddr,
    ssu2_transport: &Ssu2TransportIdentityMaterial,
    ntcp2_endpoint: SocketAddr,
    ntcp2_transport: &Ntcp2TransportIdentityMaterial,
    network_id: u16,
    emit_pq_hybrid: bool,
) -> Result<Vec<u8>, Ssu2ServiceError> {
    generate_scoped_dual_transport_router_info_with_policy(
        bundle,
        ssu2_endpoint,
        ssu2_transport,
        ntcp2_endpoint,
        ntcp2_transport,
        network_id,
        i2pr_runtime::Ntcp2DialScope::Loopback,
        emit_pq_hybrid,
    )
}

/// Builds one signed RouterInfo for the guarded operator profile, whose two
/// transports both live on the same RFC1918 IPv4 private LAN.
///
/// The record is held locally and is never published to the
/// NetDB; the operator hands it to a lab peer out of band.
pub fn generate_private_lan_dual_transport_router_info(
    bundle: &RouterIdentityBundle,
    ssu2_endpoint: SocketAddr,
    ssu2_transport: &Ssu2TransportIdentityMaterial,
    ntcp2_endpoint: SocketAddr,
    ntcp2_transport: &Ntcp2TransportIdentityMaterial,
    network_id: u16,
) -> Result<Vec<u8>, Ssu2ServiceError> {
    generate_scoped_dual_transport_router_info(
        bundle,
        ssu2_endpoint,
        ssu2_transport,
        ntcp2_endpoint,
        ntcp2_transport,
        network_id,
        i2pr_runtime::Ntcp2DialScope::PrivateLan,
    )
}

/// Builds one signed RouterInfo for an explicit dual-transport qualification
/// profile. Both endpoint/key tuples are copied from the live owners'
/// validated configuration and identity-bound stores, and both endpoints must
/// fall inside `scope`. No capability letters are added here.
pub fn generate_scoped_dual_transport_router_info(
    bundle: &RouterIdentityBundle,
    ssu2_endpoint: SocketAddr,
    ssu2_transport: &Ssu2TransportIdentityMaterial,
    ntcp2_endpoint: SocketAddr,
    ntcp2_transport: &Ntcp2TransportIdentityMaterial,
    network_id: u16,
    scope: i2pr_runtime::Ntcp2DialScope,
) -> Result<Vec<u8>, Ssu2ServiceError> {
    generate_scoped_dual_transport_router_info_with_policy(
        bundle,
        ssu2_endpoint,
        ssu2_transport,
        ntcp2_endpoint,
        ntcp2_transport,
        network_id,
        scope,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn generate_scoped_dual_transport_router_info_with_policy(
    bundle: &RouterIdentityBundle,
    ssu2_endpoint: SocketAddr,
    ssu2_transport: &Ssu2TransportIdentityMaterial,
    ntcp2_endpoint: SocketAddr,
    ntcp2_transport: &Ntcp2TransportIdentityMaterial,
    network_id: u16,
    scope: i2pr_runtime::Ntcp2DialScope,
    emit_pq_hybrid: bool,
) -> Result<Vec<u8>, Ssu2ServiceError> {
    if !scope.admits(ssu2_endpoint.ip())
        || !scope.admits(ntcp2_endpoint.ip())
        || ssu2_endpoint.port() < 1024
        || ntcp2_endpoint.port() < 1024
        || ssu2_endpoint.is_ipv4() != ntcp2_endpoint.is_ipv4()
        || (emit_pq_hybrid && scope != i2pr_runtime::Ntcp2DialScope::Loopback)
    {
        return Err(Ssu2ServiceError::ControlledProfile(
            "dual-transport qualification requires matching fixed endpoints inside the permitted address scope"
                .to_owned(),
        ));
    }
    let network_id = u8::try_from(network_id).map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let hash = bundle
        .identity()
        .hash()
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    if ssu2_transport.router_hash() != hash.as_bytes()
        || ntcp2_transport.router_hash() != hash.as_bytes()
    {
        return Err(Ssu2ServiceError::InvalidIdentity);
    }
    let ssu2_options = Mapping::from_entries(vec![
        ("host".to_owned(), ssu2_endpoint.ip().to_string()),
        ("port".to_owned(), ssu2_endpoint.port().to_string()),
        (
            "caps".to_owned(),
            if ssu2_endpoint.is_ipv4() { "4" } else { "6" }.to_owned(),
        ),
        ("mtu".to_owned(), i2pr_runtime::SSU2_DEFAULT_MTU.to_string()),
        ("v".to_owned(), "2".to_owned()),
        (
            "s".to_owned(),
            i2p_b64_encode(&ssu2_transport.static_key().public_bytes()),
        ),
        (
            "i".to_owned(),
            i2p_b64_encode(ssu2_transport.intro_key_bytes()),
        ),
    ])
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let mut ntcp2_entries = vec![
        ("host".to_owned(), ntcp2_endpoint.ip().to_string()),
        ("port".to_owned(), ntcp2_endpoint.port().to_string()),
        ("v".to_owned(), "2".to_owned()),
        (
            "s".to_owned(),
            i2p_b64_encode(&ntcp2_transport.transport().key().public_bytes()),
        ),
        (
            "i".to_owned(),
            i2p_b64_encode(ntcp2_transport.transport().iv()),
        ),
    ];
    if emit_pq_hybrid {
        ntcp2_entries.push(("pq".to_owned(), "4".to_owned()));
    }
    let ntcp2_options =
        Mapping::from_entries(ntcp2_entries).map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let expires = Date::from_millis(wall_secs().saturating_add(86_400).saturating_mul(1000));
    let ssu2_address = RouterAddress::new(10, expires, "SSU2".to_owned(), ssu2_options)
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let ntcp2_address = RouterAddress::new(10, expires, "NTCP2".to_owned(), ntcp2_options)
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let router_options = Mapping::from_entries(vec![
        (
            "router.version".to_owned(),
            CONTROLLED_ROUTER_VERSION.to_owned(),
        ),
        ("netId".to_owned(), network_id.to_string()),
    ])
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let published = Date::from_millis(wall_secs().saturating_mul(1000));
    let info = bundle
        .sign_router_info(
            published,
            vec![ssu2_address, ntcp2_address],
            Vec::new(),
            router_options,
        )
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let encoded = info
        .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let decoded =
        i2pr_proto::RouterInfo::decode(&encoded, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    i2pr_crypto::verify_router_info(&decoded).map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    if decoded.addresses().len() != 2
        || decoded
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "SSU2")
            .and_then(|address| address.options().get("host"))
            != Some(ssu2_endpoint.ip().to_string().as_str())
        || decoded
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "SSU2")
            .and_then(|address| address.options().get("port"))
            != Some(ssu2_endpoint.port().to_string().as_str())
        || decoded
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "NTCP2")
            .and_then(|address| address.options().get("host"))
            != Some(ntcp2_endpoint.ip().to_string().as_str())
        || decoded
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "NTCP2")
            .and_then(|address| address.options().get("port"))
            != Some(ntcp2_endpoint.port().to_string().as_str())
    {
        return Err(Ssu2ServiceError::InvalidIdentity);
    }
    Ok(encoded)
}

/// Placeholder NTCP2 address for a composed socket the operator has not
/// authorized publishing.
///
/// The publication task hands the bound endpoint into `decide_ntcp2` so the
/// withhold is counted, but the self-publication authority keeps the
/// published record SSU2-only. This address is never attached to the record.
pub(crate) fn ntcp2_composition_withhold_placeholder(now_ms: u64) -> RouterAddress {
    let options = Mapping::from_entries(vec![
        ("host".to_owned(), "127.0.0.1".to_owned()),
        ("port".to_owned(), "65535".to_owned()),
        ("v".to_owned(), "2".to_owned()),
        (
            "s".to_owned(),
            i2pr_netdb::encode(&[0u8; 32]).expect("static"),
        ),
        (
            "i".to_owned(),
            i2pr_netdb::encode(&[1u8; 32]).expect("intro"),
        ),
    ])
    .expect("withhold placeholder options");
    RouterAddress::new(10, Date::from_millis(now_ms), "NTCP2".to_owned(), options)
        .expect("withhold placeholder address")
}

/// Which host the published NTCP2 address names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PublishedNtcp2HostPolicy {
    /// Private-LAN and loopback profiles: the published host is the bound socket.
    BoundEndpoint,
    /// ADR 0048 public path: `ssu2.external_ipv4` and the listen port, or withhold.
    PublicDeclaredExternal {
        external_ipv4: Option<std::net::Ipv4Addr>,
    },
}

/// Whether a published NTCP2 address was built or withheld on the public path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PublishedNtcp2Outcome {
    Address(RouterAddress),
    Withheld,
}

/// Maps the operator's NTCP2 dial scope to the host policy the builder applies.
pub(crate) fn published_ntcp2_host_policy(
    scope: i2pr_runtime::Ntcp2DialScope,
    external_ipv4: Option<std::net::Ipv4Addr>,
) -> PublishedNtcp2HostPolicy {
    match scope {
        i2pr_runtime::Ntcp2DialScope::Public => {
            PublishedNtcp2HostPolicy::PublicDeclaredExternal { external_ipv4 }
        }
        _ => PublishedNtcp2HostPolicy::BoundEndpoint,
    }
}

/// Builds the **published** NTCP2 address for the operator's path.
///
/// This is the one place an NTCP2 address is constructed for publication, and
/// it is deliberately narrow. It takes the endpoint the listener bound, the
/// router hash the caller is publishing under, the transport's own persisted
/// key material, and the host policy for the profile — it mints nothing,
/// derives nothing and rotates nothing. Key lifecycle belongs to the storage
/// owner.
///
/// On the public path the encoded host is `ssu2.external_ipv4`, not the NAT
/// bind. When that key is absent the outcome is [`PublishedNtcp2Outcome::Withheld`].
/// The private-LAN path still names the bound endpoint.
pub fn published_ntcp2_address(
    bind_endpoint: std::net::SocketAddr,
    router_hash: &[u8; 32],
    transport: &Ntcp2TransportIdentityMaterial,
    host_policy: PublishedNtcp2HostPolicy,
    emit_pq_hybrid: bool,
) -> Result<PublishedNtcp2Outcome, Ssu2ServiceError> {
    if bind_endpoint.port() < 1024 {
        return Err(Ssu2ServiceError::ControlledProfile(
            "a published NTCP2 address requires a non-privileged listen port".to_owned(),
        ));
    }
    if transport.router_hash() != router_hash {
        return Err(Ssu2ServiceError::InvalidIdentity);
    }
    let (host, port) = match host_policy {
        PublishedNtcp2HostPolicy::BoundEndpoint => {
            if !crate::ntcp2_activation::operator_bind_address_permitted(bind_endpoint.ip()) {
                return Err(Ssu2ServiceError::ControlledProfile(
                    "a published NTCP2 address requires a non-loopback unicast endpoint on a non-privileged port"
                        .to_owned(),
                ));
            }
            (
                bind_endpoint.ip().to_string(),
                bind_endpoint.port().to_string(),
            )
        }
        PublishedNtcp2HostPolicy::PublicDeclaredExternal {
            external_ipv4: None,
        } => {
            return Ok(PublishedNtcp2Outcome::Withheld);
        }
        PublishedNtcp2HostPolicy::PublicDeclaredExternal {
            external_ipv4: Some(external),
        } => {
            if !i2pr_runtime::is_globally_routable_unicast(std::net::IpAddr::V4(external)) {
                return Err(Ssu2ServiceError::ControlledProfile(
                    "a public published NTCP2 host must be globally routable".to_owned(),
                ));
            }
            (external.to_string(), bind_endpoint.port().to_string())
        }
    };
    let mut option_entries = vec![
        ("host".to_owned(), host),
        ("port".to_owned(), port),
        ("v".to_owned(), "2".to_owned()),
        (
            "s".to_owned(),
            i2p_b64_encode(&transport.transport().key().public_bytes()),
        ),
        ("i".to_owned(), i2p_b64_encode(transport.transport().iv())),
    ];
    if emit_pq_hybrid {
        option_entries.insert(3, ("pq".to_owned(), "4".to_owned()));
    }
    let options =
        Mapping::from_entries(option_entries).map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let address = RouterAddress::new(
        10,
        Date::from_millis(wall_secs().saturating_add(86_400).saturating_mul(1000)),
        "NTCP2".to_owned(),
        options,
    )
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    Ok(PublishedNtcp2Outcome::Address(address))
}

/// Whether a direct SSU2 address in `encoded` names `external`.
///
/// A record with no direct SSU2 host does not. The caller uses this to
/// choose a base record that already carries the declared host, so adding
/// NTCP2 does not drop that SSU2 address.
pub fn ssu2_record_names_external_host(encoded: &[u8], external: std::net::Ipv4Addr) -> bool {
    let Ok(info) = RouterInfo::decode(encoded, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
    else {
        return false;
    };
    let expected = external.to_string();
    info.addresses().iter().any(|address| {
        address.transport_style() == "SSU2"
            && address.options().get("host") == Some(expected.as_str())
            && address
                .options()
                .get("port")
                .is_some_and(|port| !port.is_empty())
    })
}

/// Copies `encoded` and names the public NTCP2 address as `external_ipv4`.
///
/// The listen port is the bound socket's port. The bound address is not
/// written into `host`. An NTCP2 address that already names that host and
/// port is kept. Any other NTCP2 address is replaced. SSU2 addresses are
/// copied as they stand. This is not the permission to publish a bind.
pub fn attach_public_ntcp2_address(
    bundle: &RouterIdentityBundle,
    encoded: &[u8],
    bind_endpoint: SocketAddr,
    external_ipv4: std::net::Ipv4Addr,
    transport: &Ntcp2TransportIdentityMaterial,
    now_ms: u64,
) -> Result<Vec<u8>, Ssu2ServiceError> {
    if !i2pr_runtime::is_globally_routable_unicast(std::net::IpAddr::V4(external_ipv4)) {
        return Err(Ssu2ServiceError::ControlledProfile(
            "a public published NTCP2 host must be globally routable".to_owned(),
        ));
    }
    let info = RouterInfo::decode(encoded, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let expected_host = external_ipv4.to_string();
    let expected_port = bind_endpoint.port().to_string();
    let ntcp2_addresses: Vec<_> = info
        .addresses()
        .iter()
        .filter(|address| address.transport_style() == "NTCP2")
        .collect();
    let already = ntcp2_addresses.len() == 1
        && ntcp2_addresses.iter().any(|address| {
            address.options().get("host") == Some(expected_host.as_str())
                && address.options().get("port") == Some(expected_port.as_str())
        });
    if already {
        return Ok(encoded.to_vec());
    }
    let router_hash = bundle
        .identity()
        .hash()
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let ntcp2 = match published_ntcp2_address(
        bind_endpoint,
        router_hash.as_bytes(),
        transport,
        PublishedNtcp2HostPolicy::PublicDeclaredExternal {
            external_ipv4: Some(external_ipv4),
        },
        false,
    )? {
        PublishedNtcp2Outcome::Address(address) => address,
        PublishedNtcp2Outcome::Withheld => return Ok(encoded.to_vec()),
    };
    let mut addresses: Vec<RouterAddress> = info
        .addresses()
        .iter()
        .filter(|address| address.transport_style() != "NTCP2")
        .cloned()
        .collect();
    addresses.push(ntcp2);
    let signed = bundle
        .sign_router_info(
            Date::from_millis(now_ms),
            addresses,
            Vec::new(),
            info.options().clone(),
        )
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    signed
        .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)
}

/// Which capacity branch a public dual-transport install took.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PublicDualRecordBranch {
    /// The eligibility gate derived a capacity class and the record carries it.
    Classed,
    /// No class was derived, so the record stays classless.
    Classless,
}

impl PublicDualRecordBranch {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Classed => "classed",
            Self::Classless => "classless",
        }
    }
}

/// The check that refused a public dual-transport record install.
///
/// Every variant has one bounded, sanitized token. No variant carries a host,
/// key, hash or payload: the log line names the check and the branch only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PublicDualRecordCheck {
    ExternalHost,
    BaseDecode,
    BaseSsu2Missing,
    IdentityHash,
    Ssu2Unqualified,
    Ntcp2Address,
    RouterOptions,
    FamilyMismatch,
    PublicHostsInvalid,
    MappingInvalid,
    DualBuilder,
    Encode,
}

impl PublicDualRecordCheck {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::ExternalHost => "external-host-not-global",
            Self::BaseDecode => "base-decode",
            Self::BaseSsu2Missing => "base-ssu2-host-missing",
            Self::IdentityHash => "identity-hash",
            Self::Ssu2Unqualified => "ssu2-address-unqualified",
            Self::Ntcp2Address => "ntcp2-address",
            Self::RouterOptions => "router-options",
            Self::FamilyMismatch => "host-family-mismatch",
            Self::PublicHostsInvalid => "public-hosts-invalid",
            Self::MappingInvalid => "mapping-invalid",
            Self::DualBuilder => "dual-builder",
            Self::Encode => "encode",
        }
    }
}

/// One public dual-transport install refusal: the failing check and the branch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PublicDualRecordError {
    pub(crate) check: PublicDualRecordCheck,
    pub(crate) branch: PublicDualRecordBranch,
}

impl PublicDualRecordError {
    fn new(check: PublicDualRecordCheck, branch: PublicDualRecordBranch) -> Self {
        Self { check, branch }
    }
}

impl std::fmt::Display for PublicDualRecordError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "check={} branch={}",
            self.check.as_str(),
            self.branch.as_str()
        )
    }
}

impl std::error::Error for PublicDualRecordError {}

/// A successful public dual-transport install and the branch it took.
#[derive(Debug)]
pub(crate) struct PublicDualRecordInstall {
    pub(crate) encoded: Vec<u8>,
    pub(crate) branch: PublicDualRecordBranch,
    pub(crate) class: Option<BandwidthClass>,
    /// Whether the record carries the peer-test-confirmed reachability
    /// letter `R` beside the class.
    pub(crate) reachable: bool,
}

/// Builds the published dual record's SSU2 address from the declared-host
/// operator-bind base.
///
/// The base record is the session record, which names the declared external
/// host with its own static and intro keys but carries the session-shaped
/// `caps` and no `mtu`. The published address's capability string is
/// composed from the runtime-authored live capability state for the host's
/// family — never from the base record's own `caps` — using i2pr's
/// family-then-`B`-then-`C` order. The netdb's published-address rules
/// (direct or role-bearing) require the resulting address and a canonical
/// `mtu`; this derives that qualified form without changing the qualification
/// rule, the session record, or any runtime role gate.
fn qualified_public_dual_ssu2_address(
    base: &RouterAddress,
    branch: PublicDualRecordBranch,
    capabilities: Ssu2LiveCapabilities,
) -> Result<RouterAddress, PublicDualRecordError> {
    let unqualified = || PublicDualRecordError::new(PublicDualRecordCheck::Ssu2Unqualified, branch);
    if base.transport_style() != "SSU2" {
        return Err(PublicDualRecordError::new(
            PublicDualRecordCheck::BaseSsu2Missing,
            branch,
        ));
    }
    let options = base.options();
    let host = options
        .get("host")
        .and_then(|host| host.parse::<std::net::IpAddr>().ok())
        .filter(|host| !host.is_unspecified())
        .ok_or_else(unqualified)?;
    let caps = capabilities
        .capability_string(match host {
            std::net::IpAddr::V4(_) => i2pr_transport::AddressFamily::Ipv4,
            std::net::IpAddr::V6(_) => i2pr_transport::AddressFamily::Ipv6,
        })
        .ok_or_else(unqualified)?;
    let port = options
        .get("port")
        .and_then(|port| port.parse::<u16>().ok())
        .filter(|port| *port != 0)
        .ok_or_else(unqualified)?;
    let mtu = options
        .get("mtu")
        .and_then(|mtu| mtu.parse::<u16>().ok())
        .filter(|mtu| (1280..=9000).contains(mtu))
        .unwrap_or(i2pr_runtime::SSU2_DEFAULT_MTU);
    let static_key = options.get("s").ok_or_else(unqualified)?;
    let intro_key = options.get("i").ok_or_else(unqualified)?;
    let entries = vec![
        ("host".to_owned(), host.to_string()),
        ("port".to_owned(), port.to_string()),
        ("mtu".to_owned(), mtu.to_string()),
        ("v".to_owned(), "2".to_owned()),
        ("caps".to_owned(), caps.to_owned()),
        ("s".to_owned(), static_key.to_owned()),
        ("i".to_owned(), intro_key.to_owned()),
    ];
    let address = RouterAddress::new(
        base.cost(),
        base.expiration(),
        "SSU2".to_owned(),
        Mapping::from_entries(entries).map_err(|_| unqualified())?,
    )
    .map_err(|_| unqualified())?;
    if !i2pr_netdb::is_qualified_ssu2_address(&address)
        && !i2pr_netdb::is_qualified_ssu2_relay_role_address(&address)
    {
        return Err(unqualified());
    }
    Ok(address)
}

fn public_dual_builder_error(
    error: i2pr_netdb::LocalRouterInfoError,
    branch: PublicDualRecordBranch,
) -> PublicDualRecordError {
    let check = match error {
        i2pr_netdb::LocalRouterInfoError::InvalidPublishedTransportAddresses => {
            PublicDualRecordCheck::PublicHostsInvalid
        }
        i2pr_netdb::LocalRouterInfoError::InvalidMapping { .. } => {
            PublicDualRecordCheck::MappingInvalid
        }
        _ => PublicDualRecordCheck::DualBuilder,
    };
    PublicDualRecordError::new(check, branch)
}

/// Installs or refreshes the public dual-transport record on the declared
/// external host. When bandwidth enforcement is healthy, the record carries
/// the derived capacity letter; otherwise it stays classless.
///
/// The base record's declared-external SSU2 address is re-qualified in the
/// published form (family letter and `mtu`, same host, port and keys) before
/// it reaches the netdb builder; the qualification rules themselves are not
/// weakened. A refusal names the failing check and the branch.
///
/// Each argument is a distinct runtime authority the install reads —
/// identity, previous record, bind, declared host, transport material,
/// clock, governor, and share — so a params struct would only rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn install_public_ntcp2_dual_record(
    bundle: &RouterIdentityBundle,
    encoded: &[u8],
    bind_endpoint: SocketAddr,
    external_ipv4: std::net::Ipv4Addr,
    capabilities: Ssu2LiveCapabilities,
    transport: &Ntcp2TransportIdentityMaterial,
    now_ms: u64,
    bandwidth: Option<&BandwidthGovernor>,
    bandwidth_share_percent: u8,
    reachability_proof: Option<&i2pr_netdb::PeerTestReachabilityProof>,
) -> Result<PublicDualRecordInstall, PublicDualRecordError> {
    let capacity_class = bandwidth
        .and_then(|governor| {
            crate::bandwidth_eligibility::CapacityEligibility::issue(
                Some(governor),
                bandwidth_share_percent,
            )
        })
        .and_then(|eligibility| eligibility.current_class(bandwidth));
    let branch = if capacity_class.is_some() {
        PublicDualRecordBranch::Classed
    } else {
        PublicDualRecordBranch::Classless
    };
    let refusal = |check: PublicDualRecordCheck| PublicDualRecordError::new(check, branch);
    if !i2pr_runtime::is_globally_routable_unicast(std::net::IpAddr::V4(external_ipv4)) {
        return Err(refusal(PublicDualRecordCheck::ExternalHost));
    }
    let info = RouterInfo::decode(encoded, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .map_err(|_| refusal(PublicDualRecordCheck::BaseDecode))?;
    let expected_host = external_ipv4.to_string();
    let base_ssu2 = info
        .addresses()
        .iter()
        .find(|address| {
            address.transport_style() == "SSU2"
                && address.options().get("host") == Some(expected_host.as_str())
        })
        .ok_or_else(|| refusal(PublicDualRecordCheck::BaseSsu2Missing))?;
    let ssu2 = qualified_public_dual_ssu2_address(base_ssu2, branch, capabilities)?;
    if !i2pr_netdb::is_qualified_ssu2_address(&ssu2)
        && !i2pr_netdb::is_qualified_ssu2_relay_role_address(&ssu2)
    {
        return Err(refusal(PublicDualRecordCheck::Ssu2Unqualified));
    }
    let router_hash = bundle
        .identity()
        .hash()
        .map_err(|_| refusal(PublicDualRecordCheck::IdentityHash))?;
    let ntcp2 = match published_ntcp2_address(
        bind_endpoint,
        router_hash.as_bytes(),
        transport,
        PublishedNtcp2HostPolicy::PublicDeclaredExternal {
            external_ipv4: Some(external_ipv4),
        },
        false,
    )
    .map_err(|_| refusal(PublicDualRecordCheck::Ntcp2Address))?
    {
        PublishedNtcp2Outcome::Address(address) => address,
        PublishedNtcp2Outcome::Withheld => {
            return Err(refusal(PublicDualRecordCheck::Ntcp2Address));
        }
    };
    if !i2pr_netdb::is_published_ntcp2_address(&ntcp2) {
        return Err(refusal(PublicDualRecordCheck::Ntcp2Address));
    }
    if ssu2.options().get("host").map(|host| host.contains(':'))
        != ntcp2.options().get("host").map(|host| host.contains(':'))
    {
        return Err(refusal(PublicDualRecordCheck::FamilyMismatch));
    }
    let options =
        controlled_router_options().map_err(|_| refusal(PublicDualRecordCheck::RouterOptions))?;
    let published = Date::from_millis(now_ms);
    let builder = LocalRouterInfoBuilder::new(bundle);
    // A classless record never carries reachability: `R` stands only beside
    // the derived bandwidth class and only with the sealed peer-test proof.
    let (local, reachable) = match (capacity_class, reachability_proof) {
        (Some(class), Some(proof)) => (
            builder.build_with_published_dual_transport_reachable_bandwidth_class(
                published, options, ssu2, ntcp2, proof, class,
            ),
            true,
        ),
        (Some(class), None) => (
            builder.build_with_published_dual_transport_bandwidth_class(
                published, options, ssu2, ntcp2, class,
            ),
            false,
        ),
        (None, _) => (
            builder.build_with_published_dual_transport_addresses(published, options, ssu2, ntcp2),
            false,
        ),
    };
    let local = local.map_err(|error| public_dual_builder_error(error, branch))?;
    let encoded = local
        .encoded(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .map_err(|_| refusal(PublicDualRecordCheck::Encode))?;
    Ok(PublicDualRecordInstall {
        encoded,
        branch,
        class: capacity_class,
        reachable,
    })
}

/// Hand-off from a composed NTCP2 listener into self-publication.
///
/// When publication is not granted, the withhold placeholder is carried so the
/// counter moves and the record stays SSU2-only. When publication is granted,
/// the builder produces the path-appropriate host or withholds without naming
/// the bind on the public path.
///
/// The hand-off mixes borrowed listener state (placeholder, storage slot)
/// with owned material, so bundling the arguments would hide which of
/// them the caller still owns after the return.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ntcp2_composed_publication_handoff<'a>(
    bind_endpoint: std::net::SocketAddr,
    publication_ntcp2_scope: i2pr_runtime::Ntcp2DialScope,
    ssu2_external_ipv4: Option<std::net::Ipv4Addr>,
    ntcp2_publish_granted: bool,
    emit_pq_hybrid: bool,
    withhold_placeholder: &'a RouterAddress,
    router_hash: &[u8; 32],
    transport: &Ntcp2TransportIdentityMaterial,
    storage: &'a mut Option<RouterAddress>,
) -> Option<crate::self_publication::Ntcp2Publication<'a>> {
    if !ntcp2_publish_granted {
        return Some(crate::self_publication::Ntcp2Publication {
            address: withhold_placeholder,
            endpoint: bind_endpoint,
            scope: publication_ntcp2_scope,
        });
    }
    let host_policy = published_ntcp2_host_policy(publication_ntcp2_scope, ssu2_external_ipv4);
    match published_ntcp2_address(
        bind_endpoint,
        router_hash,
        transport,
        host_policy,
        emit_pq_hybrid,
    ) {
        Ok(PublishedNtcp2Outcome::Address(address)) => {
            *storage = Some(address);
            Some(crate::self_publication::Ntcp2Publication {
                address: storage.as_ref().expect("stored address"),
                endpoint: bind_endpoint,
                scope: publication_ntcp2_scope,
            })
        }
        Ok(PublishedNtcp2Outcome::Withheld) => None,
        Err(error) => {
            tracing::warn!(
                reason = ?error,
                "the published NTCP2 address could not be built"
            );
            None
        }
    }
}

fn operator_bind_ssu2_option_entries(
    bind_ip: std::net::IpAddr,
    port: u16,
    static_public: &[u8; 32],
    intro_bytes: &[u8; 32],
    params: OperatorBindSessionParams,
) -> Result<Vec<(String, String)>, Ssu2ServiceError> {
    let Some(session_host_ip) = operator_bind_published_host(
        bind_ip,
        params.external_ipv4,
        params.declared_external_suppressed,
    ) else {
        // The unpublished hostless form advertises the bind family only.
        // Stock i2pd emits `4`/`6` for this form; `B` and `C` are
        // published direct-form claims and are never manufactured here.
        let family_caps = match bind_ip {
            std::net::IpAddr::V4(_) => "4",
            std::net::IpAddr::V6(_) => "6",
        };
        return Ok(vec![
            ("port".to_owned(), port.to_string()),
            ("v".to_owned(), "2".to_owned()),
            ("caps".to_owned(), family_caps.to_owned()),
            ("s".to_owned(), i2p_b64_encode(static_public)),
            ("i".to_owned(), i2p_b64_encode(intro_bytes)),
        ]);
    };
    let session_family = match session_host_ip {
        std::net::IpAddr::V4(_) => i2pr_transport::AddressFamily::Ipv4,
        std::net::IpAddr::V6(_) => i2pr_transport::AddressFamily::Ipv6,
    };
    let caps = params
        .capabilities
        .capability_string(session_family)
        .ok_or(Ssu2ServiceError::InvalidIdentity)?
        .to_owned();
    Ok(vec![
        ("host".to_owned(), session_host_ip.to_string()),
        ("port".to_owned(), port.to_string()),
        ("v".to_owned(), "2".to_owned()),
        ("caps".to_owned(), caps),
        ("s".to_owned(), i2p_b64_encode(static_public)),
        ("i".to_owned(), i2p_b64_encode(intro_bytes)),
    ])
}

pub(crate) fn generate_private_lan_identity_with_keys(
    bundle: &RouterIdentityBundle,
    host: &str,
    port: u16,
    transport: &Ssu2TransportIdentityMaterial,
) -> Result<Ssu2IdentityMaterial, Ssu2ServiceError> {
    generate_identity_with_keys(
        bundle,
        host,
        port,
        transport,
        Ssu2SessionIdentityProfile::PrivateLan,
    )
}

#[derive(Clone, Copy)]
enum Ssu2SessionIdentityProfile {
    Controlled(Option<u16>),
    PrivateLan,
    OperatorBind(OperatorBindSessionParams),
}

fn generate_identity_with_keys(
    bundle: &RouterIdentityBundle,
    host: &str,
    port: u16,
    transport: &Ssu2TransportIdentityMaterial,
    profile: Ssu2SessionIdentityProfile,
) -> Result<Ssu2IdentityMaterial, Ssu2ServiceError> {
    let bind_ip: std::net::IpAddr = host.parse().map_err(|_| {
        Ssu2ServiceError::ControlledProfile("SSU2 identity host must be an IP literal".to_owned())
    })?;
    let allowed_host = bind_ip.is_loopback()
        || (matches!(profile, Ssu2SessionIdentityProfile::PrivateLan)
            && matches!(bind_ip, std::net::IpAddr::V4(ip) if ip.is_private()))
        || (matches!(profile, Ssu2SessionIdentityProfile::OperatorBind(_))
            && crate::ntcp2_activation::operator_bind_address_permitted(bind_ip));
    if !allowed_host {
        return Err(Ssu2ServiceError::ControlledProfile(
            "SSU2 identity host is outside the selected qualification profile".to_owned(),
        ));
    }
    if port == 0 {
        return Err(Ssu2ServiceError::ControlledProfile(
            "SSU2 controlled identity requires a nonzero port".to_owned(),
        ));
    }
    let hash = bundle
        .identity()
        .hash()
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    if transport.router_hash() != hash.as_bytes() {
        return Err(Ssu2ServiceError::InvalidIdentity);
    }
    let static_key = transport.static_key();
    let static_bytes = *static_key.secret_bytes();
    let intro_bytes = *transport.intro_key_bytes();
    if intro_bytes.iter().all(|byte| *byte == 0) {
        return Err(Ssu2ServiceError::InvalidIdentity);
    }
    let intro = IntroKey::new(intro_bytes);
    let mut option_entries = if let Ssu2SessionIdentityProfile::OperatorBind(params) = profile {
        operator_bind_ssu2_option_entries(
            bind_ip,
            port,
            &static_key.public_bytes(),
            &intro_bytes,
            params,
        )?
    } else {
        vec![
            ("host".to_string(), bind_ip.to_string()),
            ("port".to_string(), port.to_string()),
            ("v".to_string(), "2".to_string()),
            ("s".to_string(), i2p_b64_encode(&static_key.public_bytes())),
            ("i".to_string(), i2p_b64_encode(&intro_bytes)),
        ]
    };
    if let Ssu2SessionIdentityProfile::Controlled(Some(mtu)) = profile {
        if !bind_ip.is_loopback() || !(1280..=1500).contains(&mtu) {
            return Err(Ssu2ServiceError::InvalidIdentity);
        }
        option_entries.extend([
            (
                "caps".to_owned(),
                if bind_ip.is_ipv6() { "6" } else { "4" }.to_owned(),
            ),
            ("mtu".to_owned(), mtu.to_string()),
            (
                "pq".to_owned(),
                i2pr_runtime::pq_wire_for_mtu(mtu, bind_ip.is_ipv6()).to_owned(),
            ),
        ]);
    }
    let options =
        Mapping::from_entries(option_entries).map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let address = RouterAddress::new(
        10,
        Date::from_millis(9_999_999_999_999),
        "SSU2".to_string(),
        options,
    )
    .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let ri_options = controlled_router_options().map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let info = bundle
        .sign_router_info(
            Date::from_millis(wall_secs().saturating_mul(1000)),
            vec![address],
            Vec::new(),
            ri_options,
        )
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let router_info = info
        .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    // Re-validate through the standard decoder so a signing defect
    // fails closed before any socket opens.
    i2pr_proto::RouterInfo::decode(&router_info, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    Ok(Ssu2IdentityMaterial {
        router_hash: hash,
        static_secret_bytes: static_bytes,
        intro_key: intro,
        router_info,
    })
}

/// Verifies one out-of-band reference RouterInfo without importing
/// secrets.
///
/// Only public signed bytes cross this boundary; the caller retains
/// the file path for provenance. The decoded record must carry at
/// least one SSU2 address or the preflight fails closed.
pub fn verify_reference_router_info(
    bytes: &[u8],
) -> Result<(Hash, Ssu2RouterAddress), Ssu2ServiceError> {
    let info =
        i2pr_proto::RouterInfo::decode(bytes, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    let hash = info
        .router_identity()
        .hash()
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
    for address in info.addresses() {
        if address.transport_style() == "SSU2" {
            let parsed =
                Ssu2RouterAddress::parse(address).map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
            return Ok((hash, parsed));
        }
    }
    Err(Ssu2ServiceError::InvalidIdentity)
}

/// One daemon-owned SSU2 service instance.
///
/// Construction validates the strict profile and maps daemon ceilings
/// to the runtime policy; [`Ssu2DaemonService::start`] binds only the
/// profile-permitted UDP sockets under the caller-owned [`ChildScope`]. The handle is
/// the only runtime owner in counted tests: no hidden standalone
/// runtime coexists with it.
#[derive(Clone)]
pub struct Ssu2DaemonService {
    service: Ssu2RuntimeService,
    configured: Ssu2Config,
}

impl std::fmt::Debug for Ssu2DaemonService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Ssu2DaemonService(..)")
    }
}

impl Ssu2DaemonService {
    /// Creates the daemon-owned runtime without opening a socket.
    pub fn new(
        config: &Ssu2Config,
        identity: Ssu2IdentityMaterial,
    ) -> Result<Self, Ssu2ServiceError> {
        Self::new_with_bandwidth(config, identity, None)
    }

    /// Creates the daemon-owned service with a shared process governor.
    pub fn new_with_bandwidth(
        config: &Ssu2Config,
        identity: Ssu2IdentityMaterial,
        bandwidth: Option<i2pr_runtime::BandwidthGovernor>,
    ) -> Result<Self, Ssu2ServiceError> {
        if !config.enabled {
            return Err(Ssu2ServiceError::ControlledProfile(
                "SSU2 service requires enabled = true".to_owned(),
            ));
        }
        // The router may publish **its own** SSU2 address behind
        // an explicit opt-in. The publication is confined to the
        // controlled loopback profile: the runtime's publication material
        // is refused for any non-loopback bind, so a private-LAN bind
        // could never earn the address.
        if config.advertise
            && config.qualification_profile == crate::config::Ssu2QualificationProfile::PrivateLan
        {
            return Err(Ssu2ServiceError::ControlledProfile(
                "the private-LAN SSU2 profile cannot publish an SSU2 address".to_owned(),
            ));
        }
        if config.qualification_profile == crate::config::Ssu2QualificationProfile::PrivateLan
            && !private_lan_bind_valid(config)
        {
            return Err(Ssu2ServiceError::ControlledProfile(
                "private-LAN SSU2 requires one RFC1918 IPv4 bind and an explicit non-privileged port"
                    .to_owned(),
            ));
        }
        if config.bind_ipv4.is_none() && config.bind_ipv6.is_none() {
            return Err(Ssu2ServiceError::NoSocket);
        }
        for bind in [config.bind_ipv4, config.bind_ipv6].into_iter().flatten() {
            let allowed = bind.is_loopback()
                || (config.public_bind
                    && crate::ntcp2_activation::operator_bind_address_permitted(bind))
                || (config.qualification_profile
                    == crate::config::Ssu2QualificationProfile::PrivateLan
                    && matches!(bind, std::net::IpAddr::V4(ip) if ip.is_private()));
            if !allowed {
                return Err(Ssu2ServiceError::ControlledProfile(
                    "SSU2 bind is outside the selected qualification profile".to_owned(),
                ));
            }
        }
        if !config.valid_qualification_mtu() {
            return Err(Ssu2ServiceError::ControlledProfile(
                "invalid isolated SSU2 qualification MTU".to_owned(),
            ));
        }
        let runtime = ssu2_runtime_config_from(config)?;
        let service = if let Some(mtu) = config.qualification_mtu {
            let (hash, parsed) = verify_reference_router_info(&identity.router_info)?;
            let expected_host = config.bind_ipv4.or(config.bind_ipv6);
            if hash != identity.router_hash
                || !parsed.endpoint().is_some_and(|ep| {
                    Some(ep.ip()) == expected_host
                        && (config.port == 0 || ep.port() == config.port)
                        && parsed.mtu() == Some(mtu)
                        && parsed.pq_capabilities().as_wire()
                            == i2pr_runtime::pq_wire_for_mtu(mtu, ep.ip().is_ipv6())
                })
            {
                return Err(Ssu2ServiceError::InvalidIdentity);
            }
            Ssu2RuntimeService::new_for_controlled_mtu_with_bandwidth(
                runtime, identity, bandwidth, mtu,
            )
        } else {
            Ssu2RuntimeService::new_with_bandwidth(runtime, identity, bandwidth)
        }
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
        Ok(Self {
            service,
            configured: config.clone(),
        })
    }

    /// Returns the owned runtime for dial/send/snapshot calls.
    pub const fn service(&self) -> &Ssu2RuntimeService {
        &self.service
    }

    /// Installs one controlled dual-family record only when its NTCP2
    /// endpoint matches the separately configured live loopback listener.
    pub fn install_controlled_dual_router_info(
        &self,
        encoded: Vec<u8>,
        wall_now_ms: u64,
        ntcp2_endpoint: SocketAddr,
    ) -> Result<(), i2pr_runtime::Ssu2PublicationUnavailable> {
        self.service
            .install_controlled_dual_router_info(encoded, wall_now_ms, ntcp2_endpoint)
    }

    /// Installs one dual-family record only when its NTCP2 endpoint matches
    /// the separately configured live listener and falls inside `scope`.
    ///
    /// The controlled profile stays loopback-only; the guarded
    /// operator profile admits an RFC1918 IPv4 endpoint. The scope is the
    /// caller's and is never widened here.
    pub fn install_scoped_dual_router_info(
        &self,
        encoded: Vec<u8>,
        wall_now_ms: u64,
        ntcp2_endpoint: SocketAddr,
        scope: i2pr_runtime::Ntcp2DialScope,
    ) -> Result<(), i2pr_runtime::Ssu2PublicationUnavailable> {
        self.service
            .install_scoped_dual_router_info(encoded, wall_now_ms, ntcp2_endpoint, scope)
    }

    /// Returns the narrow outbound delivery capability.
    pub fn delivery(&self) -> RouterDeliveryService {
        RouterDeliveryService::new(self.service.clone())
    }

    /// Binds profile-permitted sockets and starts supervised loop tasks.
    pub async fn start(
        &self,
        scope: &ChildScope,
        config: &Ssu2Config,
    ) -> Result<Ssu2DaemonHandle, Ssu2ServiceError> {
        let sockets = ssu2_socket_config_from(config)?;
        let handle = self.service.start(scope, sockets).await?;
        Ok(Ssu2DaemonHandle {
            service: self.service.clone(),
            handle,
            delivery: self.delivery(),
            product_authority: (&self.configured == config).then(|| config.clone()),
        })
    }
}

fn product_endpoint_authorized(
    config: &Ssu2Config,
    endpoint: SocketAddr,
    profile: crate::config::Ssu2QualificationProfile,
    public_dial: bool,
) -> bool {
    use crate::config::Ssu2QualificationProfile::{ControlledLoopback, PrivateLan};
    if !config.enabled
        || config.qualification_profile != profile
        || config.public_dial != public_dial
        || endpoint.port() == 0
        || (config.port != 0 && config.port != endpoint.port())
        || config.bind_ipv4.or(config.bind_ipv6) != Some(endpoint.ip())
        || ssu2_socket_config_from(config).is_err()
    {
        return false;
    }
    match profile {
        ControlledLoopback => {
            if config.public_bind && config.port < 1024 {
                return false;
            }
            endpoint.ip().is_loopback()
                || (config.public_bind
                    && crate::ntcp2_activation::operator_bind_address_permitted(endpoint.ip()))
        }
        PrivateLan => !config.public_bind && !config.public_dial && private_lan_bind_valid(config),
    }
}

/// A started daemon-owned SSU2 service: bound addresses plus the
/// bounded authenticated-I2NP handoff and delivery seams.
pub struct Ssu2DaemonHandle {
    service: Ssu2RuntimeService,
    handle: Ssu2ServiceHandle,
    delivery: RouterDeliveryService,
    product_authority: Option<Ssu2Config>,
}

impl std::fmt::Debug for Ssu2DaemonHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Ssu2DaemonHandle(..)")
    }
}

impl Ssu2DaemonHandle {
    /// Returns the owning runtime service.
    pub const fn service(&self) -> &Ssu2RuntimeService {
        &self.service
    }

    /// Returns the opt-in private qualification observer, if configured.
    pub fn qualification_observer(&self) -> Option<i2pr_runtime::Ssu2QualificationObserver> {
        self.service.qualification_observer()
    }

    /// Installs one controlled dual-family record only when its NTCP2
    /// endpoint matches the separately configured live loopback listener.
    pub fn install_controlled_dual_router_info(
        &self,
        encoded: Vec<u8>,
        wall_now_ms: u64,
        ntcp2_endpoint: SocketAddr,
    ) -> Result<(), i2pr_runtime::Ssu2PublicationUnavailable> {
        self.service
            .install_controlled_dual_router_info(encoded, wall_now_ms, ntcp2_endpoint)
    }

    /// Installs one dual-family record only when its NTCP2 endpoint matches
    /// the separately configured live listener and falls inside `scope`.
    ///
    /// The controlled profile stays loopback-only; the guarded
    /// operator profile admits an RFC1918 IPv4 endpoint. The scope is the
    /// caller's and is never widened here.
    pub fn install_scoped_dual_router_info(
        &self,
        encoded: Vec<u8>,
        wall_now_ms: u64,
        ntcp2_endpoint: SocketAddr,
        scope: i2pr_runtime::Ntcp2DialScope,
    ) -> Result<(), i2pr_runtime::Ssu2PublicationUnavailable> {
        self.service
            .install_scoped_dual_router_info(encoded, wall_now_ms, ntcp2_endpoint, scope)
    }

    /// Returns publication material derived by the runtime from its live bind and reachability
    /// owner. The daemon receives no private transport key bytes.
    pub fn publication_material(
        &self,
        wall_now_ms: u64,
    ) -> Result<i2pr_runtime::Ssu2PublicationMaterial, i2pr_runtime::Ssu2PublicationUnavailable>
    {
        self.service.publication_material(wall_now_ms)
    }

    /// Returns the narrow outbound delivery capability.
    pub const fn delivery(&self) -> &RouterDeliveryService {
        &self.delivery
    }

    /// Returns the bound IPv4 socket address, if any.
    pub const fn local_v4(&self) -> Option<SocketAddr> {
        self.handle.local_v4()
    }

    /// Returns the bound IPv6 socket address, if any.
    pub const fn local_v6(&self) -> Option<SocketAddr> {
        self.handle.local_v6()
    }

    pub(crate) fn authorizes_product_endpoint(
        &self,
        endpoint: SocketAddr,
        profile: crate::config::Ssu2QualificationProfile,
        public_dial: bool,
    ) -> bool {
        self.local_v4().or_else(|| self.local_v6()) == Some(endpoint)
            && self.product_authority.as_ref().is_some_and(|config| {
                product_endpoint_authorized(config, endpoint, profile, public_dial)
            })
    }

    /// Receives the next authenticated inbound I2NP message, or `None`
    /// after service shutdown drains the handoff queue.
    pub async fn next_inbound(&mut self) -> Option<i2pr_runtime::Ssu2InboundI2np> {
        self.handle.next_inbound().await
    }

    /// Receives the next authenticated inbound relay block without waiting.
    ///
    /// The daemon's live inbound loop drains the runtime's relay
    /// handoff on a bounded tick. This is the non-blocking counterpart of
    /// the I2NP handoff's `next_inbound`.
    pub fn try_next_relay_event(&mut self) -> Option<i2pr_runtime::Ssu2InboundRelay> {
        self.handle.try_next_relay_event()
    }

    /// Receives the next inbound requester event without waiting.
    ///
    /// The requester's inbound events have their own bounded handoff: a
    /// Relay Response that correlates with one of the router's own live
    /// relay requests, and an out-of-session HolePunch.
    pub fn try_next_requester_event(&mut self) -> Option<i2pr_runtime::Ssu2InboundRequesterEvent> {
        self.handle.try_next_requester_event()
    }

    /// Receives the next inbound target event without waiting.
    pub fn try_next_target_event(&mut self) -> Option<i2pr_runtime::Ssu2InboundTarget> {
        self.handle.try_next_target_event()
    }

    /// Receives the next inbound message and dispatches it through
    /// the central router-I2NP dispatcher, preserving authenticated
    /// peer identity. Returns `None` after shutdown drains the queue.
    pub async fn next_dispatched(
        &mut self,
        now_ms: u64,
    ) -> Option<Result<RouterI2npOutcome, RouterI2npError>> {
        let inbound = self.handle.next_inbound().await?;
        Some(dispatch_router_i2np(&inbound, now_ms))
    }

    /// Receives the next authenticated inbound relay block and delivers
    /// it to the introducer (Bob) role owner.
    ///
    /// The dispatch order is **service first, transit second, unknown
    /// fail-closed**: the service owner (the introducer) sees a Relay
    /// Request or a Relay Response; a Relay Intro belongs to the target
    /// (transit) role and is refused by the service owner; the runtime
    /// never surfaces a block it could not classify. Returns `None`
    /// after shutdown drains the queue.
    pub async fn next_relay_dispatched(
        &mut self,
        introducer: &mut crate::ssu2_introducer::Ssu2IntroducerService,
        signers: &dyn crate::ssu2_introducer::IntroducerSignerResolver,
        now_ms: u64,
        now_secs: u64,
    ) -> Option<crate::ssu2_introducer::Ssu2IntroducerOutcome> {
        let event = self.handle.next_relay_event().await?;
        Some(introducer.on_relay_event(&event, signers, now_ms, now_secs))
    }

    /// Dials one validated SSU2 target to an authenticated session.
    pub async fn dial(
        &self,
        target: Ssu2DialTarget,
        timeout: Duration,
        cancellation: &CancellationToken,
    ) -> Result<Ssu2EstablishedLink, i2pr_runtime::Ssu2DialOutcome> {
        self.service.dial_ssu2(target, timeout, cancellation).await
    }

    /// Requests service shutdown. Loop tasks drain, release all
    /// handshakes/sessions/manager links, then exit for scope join.
    pub fn shutdown(&self) {
        self.service.shutdown();
    }

    /// Returns the privacy-safe runtime snapshot.
    pub fn snapshot(&self) -> i2pr_runtime::Ssu2Snapshot {
        self.service.snapshot()
    }

    /// Returns the narrow capability the router's own publication needs.
    ///
    /// The publication runs on its **own task**, so it cannot
    /// hold this handle: the handle owns the runtime's inbound handoff and
    /// is not cloneable. The capability carries only what a publication
    /// touches, and it hands out no authority the handle does not already
    /// hold.
    pub fn publication_handle(&self) -> Ssu2PublicationHandle {
        Ssu2PublicationHandle {
            service: self.service.clone(),
            delivery: self.delivery.clone(),
        }
    }
}

/// The narrow capability the router's own RouterInfo publication uses.
///
/// The publication is a **task of its own**, and a task that is
/// not the transport's service loop cannot hold the service's handle --
/// that handle owns the runtime's inbound handoff and is not cloneable.
/// This capability is the publication's whole view of the transport: the
/// runtime's service (the live sessions, the installed record), the
/// bounded delivery seam, and the dial seam.
///
/// It grants nothing the daemon did not already hold: it carries the same
/// [`Ssu2RuntimeService`] the handle carries, over the same shared state.
#[derive(Clone, Debug)]
pub struct Ssu2PublicationHandle {
    service: Ssu2RuntimeService,
    delivery: RouterDeliveryService,
}

impl Ssu2PublicationHandle {
    /// Builds the publication view over an unstarted runtime service for a
    /// local test that never opens a socket.
    #[cfg(test)]
    pub(crate) fn for_test(service: Ssu2RuntimeService) -> Self {
        let delivery = RouterDeliveryService::new(service.clone());
        Self { service, delivery }
    }

    /// Returns the owning runtime service.
    pub const fn service(&self) -> &Ssu2RuntimeService {
        &self.service
    }

    /// Returns the narrow outbound delivery capability.
    pub const fn delivery(&self) -> &RouterDeliveryService {
        &self.delivery
    }

    /// Returns the router hashes of the peers holding at least one live
    /// session link.
    ///
    /// The publication **prefers** a peer it is already connected
    /// to, because that is the peer whose send needs no handshake. The set
    /// is a point-in-time reading and is bounded by the runtime's own
    /// active-session ceiling.
    pub fn established_peer_hashes(&self) -> Vec<Hash> {
        self.service.active_peer_hashes()
    }

    /// Returns the installed local RouterInfo, if one is installed.
    pub fn installed_local_router_info(&self) -> Option<Vec<u8>> {
        self.service.installed_local_router_info()
    }

    /// Installs the local RouterInfo the router hands out.
    pub fn install_local_router_info(
        &self,
        encoded: Vec<u8>,
        wall_now_ms: u64,
    ) -> Result<(), i2pr_runtime::Ssu2PublicationUnavailable> {
        self.service.install_local_router_info(encoded, wall_now_ms)
    }

    /// Dials one validated SSU2 target to an authenticated session.
    pub async fn dial(
        &self,
        target: Ssu2DialTarget,
        timeout: Duration,
        cancellation: &CancellationToken,
    ) -> Result<Ssu2EstablishedLink, i2pr_runtime::Ssu2DialOutcome> {
        self.service.dial_ssu2(target, timeout, cancellation).await
    }
}

/// Builds the authenticated dial target for one verified reference
/// peer at its out-of-band loopback endpoint.
///
/// The peer hash must match the RouterInfo-derived hash; the address
/// must be loopback with a nonzero port. Returns the typed target or
/// a controlled-profile rejection without touching a socket.
pub fn daemon_dial_target(
    peer_hash: Hash,
    address: SocketAddr,
    responder_static: Ssu2PublicKey,
    responder_intro: IntroKey,
) -> Result<Ssu2DialTarget, Ssu2ServiceError> {
    let peer = PeerId::from_hash(peer_hash);
    Ssu2DialTarget::new(peer, peer_hash, address, responder_static, responder_intro)
        .map_err(|_| Ssu2ServiceError::ControlledProfile("invalid dial target".to_owned()))
}

/// Constructs a direct SSU2 dial target under the daemon's explicit socket
/// qualification profile. Private-LAN dials remain RFC1918 IPv4-only and are
/// reachable only when the operator selected `private_lan_qualification` in
/// configuration; the default loopback path keeps its existing clamp.
pub fn daemon_dial_target_for_profile(
    peer_hash: Hash,
    address: SocketAddr,
    responder_static: Ssu2PublicKey,
    responder_intro: IntroKey,
    profile: Ssu2QualificationProfile,
    public_dial: bool,
) -> Result<Ssu2DialTarget, Ssu2ServiceError> {
    let peer = PeerId::from_hash(peer_hash);
    let target = match profile {
        Ssu2QualificationProfile::ControlledLoopback if public_dial => {
            Ssu2DialTarget::new_public(peer, peer_hash, address, responder_static, responder_intro)
        }
        Ssu2QualificationProfile::ControlledLoopback => {
            Ssu2DialTarget::new(peer, peer_hash, address, responder_static, responder_intro)
        }
        Ssu2QualificationProfile::PrivateLan => Ssu2DialTarget::new_private_lan(
            peer,
            peer_hash,
            address,
            responder_static,
            responder_intro,
        ),
    };
    target.map_err(|_| Ssu2ServiceError::ControlledProfile("invalid dial target".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use i2pr_proto::{
        DatabaseStoreData, DatabaseStoreMessage, Date, DeferredBuildRecords, DeferredPayload,
        DeliveryStatusMessage, I2npBody, I2npMessage, MessageType, OpaqueMessageBody,
    };
    use i2pr_runtime::PeerTestOutcome;
    use i2pr_transport::PeerId;

    const NOW_MS: u64 = 1_700_000_000_000;

    #[test]
    fn existing_product_endpoint_requires_exact_normalized_bind_authority() {
        let lan = "192.168.10.25:44123".parse::<SocketAddr>().unwrap();
        let config = crate::config::Config::parse(
            "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\nbind_ipv4 = \"192.168.10.25\"\nbind_ipv6 = \"\"\nport = 44123\npublic_bind = true\n",
        ).unwrap().ssu2;
        let profile = Ssu2QualificationProfile::ControlledLoopback;
        assert!(product_endpoint_authorized(&config, lan, profile, false));
        assert!(!product_endpoint_authorized(&config, lan, profile, true));
        assert!(!product_endpoint_authorized(
            &config,
            "192.168.10.25:44124".parse().unwrap(),
            profile,
            false
        ));
        assert!(!product_endpoint_authorized(
            &config,
            "192.168.10.26:44123".parse().unwrap(),
            profile,
            false
        ));
        assert!(!product_endpoint_authorized(
            &config,
            "192.168.10.25:0".parse().unwrap(),
            profile,
            false
        ));
        let mut withheld = config.clone();
        withheld.public_bind = false;
        withheld.public_dial = true;
        assert!(!product_endpoint_authorized(&withheld, lan, profile, true));
        let mut wrong_profile = config.clone();
        wrong_profile.qualification_profile = Ssu2QualificationProfile::PrivateLan;
        assert!(!product_endpoint_authorized(
            &wrong_profile,
            lan,
            Ssu2QualificationProfile::PrivateLan,
            false
        ));
        let mut invalid = config.clone();
        invalid.bind_ipv4 = Some("0.0.0.0".parse().unwrap());
        assert!(!product_endpoint_authorized(
            &invalid,
            "0.0.0.0:44123".parse().unwrap(),
            profile,
            false
        ));
        let mut private = config.clone();
        private.public_bind = false;
        private.qualification_profile = Ssu2QualificationProfile::PrivateLan;
        assert!(product_endpoint_authorized(
            &private,
            lan,
            Ssu2QualificationProfile::PrivateLan,
            false
        ));
    }

    #[test]
    fn daemon_dial_target_requires_explicit_private_lan_profile() {
        let hash = Hash::from_bytes([0x44; 32]);
        let static_key = Ssu2PublicKey::new([0x55; 32]).expect("static key");
        let intro = IntroKey::new([0x66; 32]);
        let private: SocketAddr = "192.168.44.11:19002".parse().expect("address");
        assert!(daemon_dial_target(hash, private, static_key, intro).is_err());
        assert!(
            daemon_dial_target_for_profile(
                hash,
                private,
                static_key,
                intro,
                Ssu2QualificationProfile::ControlledLoopback,
                false,
            )
            .is_err()
        );
        assert!(
            daemon_dial_target_for_profile(
                hash,
                private,
                static_key,
                intro,
                Ssu2QualificationProfile::PrivateLan,
                false,
            )
            .is_ok()
        );
        let public: SocketAddr = "8.8.8.8:19002".parse().expect("address");
        assert!(
            daemon_dial_target_for_profile(
                hash,
                public,
                static_key,
                intro,
                Ssu2QualificationProfile::PrivateLan,
                false,
            )
            .is_err()
        );
    }

    fn test_peer() -> (PeerId, LinkId) {
        (
            PeerId::from_hash(Hash::from_bytes([0x11; 32])),
            LinkId::new(7).expect("link"),
        )
    }

    #[test]
    fn reply_token_probe_binds_signed_store_and_zero_tunnel_to_local_hash() {
        let mut rng = OsRng;
        let bundle = RouterIdentityBundle::generate(&mut rng).expect("identity");
        let info = bundle
            .sign_router_info(
                Date::from_millis(NOW_MS),
                Vec::new(),
                Vec::new(),
                Mapping::empty(),
            )
            .expect("signed RouterInfo");
        let info_bytes = info
            .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .expect("RouterInfo bytes");
        let (peer, bytes) = build_reply_token_router_info_probe(&info_bytes, 0x467_0101, NOW_MS)
            .expect("tokened store probe");
        let message = I2npMessage::decode_short_transport(&bytes, MAX_ROUTER_I2NP_BYTES)
            .expect("short-transport store");
        let I2npBody::DatabaseStore(store) = message.body() else {
            panic!("expected DatabaseStore");
        };
        assert_eq!(peer.hash(), store.key);
        assert_eq!(store.reply_token, 0x467_0101);
        assert_eq!(store.reply_tunnel_id, Some(0));
        assert_eq!(store.reply_gateway, Some(store.key));
        let i2pr_proto::DatabaseStoreData::RouterInfoCompressed(payload) = &store.data else {
            panic!("expected signed RouterInfo payload");
        };
        use std::io::Read as _;
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(payload.as_bytes())
            .read_to_end(&mut decoded)
            .expect("gzip RouterInfo");
        assert_eq!(decoded, info_bytes);
    }

    #[test]
    fn reply_token_probe_rejects_reserved_tokens_and_invalid_router_info() {
        let mut rng = OsRng;
        let bundle = RouterIdentityBundle::generate(&mut rng).expect("identity");
        let info = bundle
            .sign_router_info(
                Date::from_millis(NOW_MS),
                Vec::new(),
                Vec::new(),
                Mapping::empty(),
            )
            .expect("signed RouterInfo");
        let info_bytes = info
            .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .expect("RouterInfo bytes");
        for token in [0, u32::MAX] {
            assert_eq!(
                build_reply_token_router_info_probe(&info_bytes, token, NOW_MS),
                Err(RouterDeliveryError::InvalidControlledProbe)
            );
        }
        let mut invalid = info_bytes;
        *invalid.last_mut().expect("signature byte") ^= 1;
        assert_eq!(
            build_reply_token_router_info_probe(&invalid, 0x467_0102, NOW_MS),
            Err(RouterDeliveryError::InvalidControlledProbe)
        );
    }

    #[test]
    fn initiator_lookup_probe_uses_verified_local_identity_and_direct_route() {
        let mut rng = OsRng;
        let bundle = RouterIdentityBundle::generate(&mut rng).expect("identity");
        let info = bundle
            .sign_router_info(
                Date::from_millis(NOW_MS),
                Vec::new(),
                Vec::new(),
                Mapping::empty(),
            )
            .expect("signed RouterInfo");
        let info_bytes = info
            .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .expect("RouterInfo bytes");
        let key = Hash::from_bytes([0xA7; 32]);
        let bytes = build_initiator_database_lookup_probe(&info_bytes, key, NOW_MS)
            .expect("bounded lookup probe");
        let message = I2npMessage::decode_short_transport(&bytes, MAX_ROUTER_I2NP_BYTES)
            .expect("short-transport lookup");
        let I2npBody::DatabaseLookup(lookup) = message.body() else {
            panic!("expected DatabaseLookup");
        };
        assert_eq!(lookup.key, key);
        assert_eq!(
            lookup.from,
            router_identity_hash(info.router_identity()).expect("local hash")
        );
        assert!(!lookup.delivery_flag);
        assert_eq!(lookup.reply_tunnel_id, None);
        assert_eq!(lookup.lookup_type, 1);
        assert!(lookup.excluded_peers.is_empty());
        assert_eq!(lookup.reply_encryption, i2pr_proto::ReplyEncryption::None);
    }

    #[test]
    fn reply_token_status_rejects_wrong_reserved_and_stale_correlation() {
        assert!(reply_token_status_matches(
            0x467_0103, 0x467_0103, NOW_MS, NOW_MS
        ));
        assert!(!reply_token_status_matches(
            0x467_0103, 0x467_0104, NOW_MS, NOW_MS
        ));
        assert!(!reply_token_status_matches(0, 0, NOW_MS, NOW_MS));
        assert!(!reply_token_status_matches(
            u32::MAX,
            u32::MAX,
            NOW_MS,
            NOW_MS
        ));
        assert!(!reply_token_status_matches(
            0x467_0103,
            0x467_0103,
            NOW_MS - 300_001,
            NOW_MS
        ));
        assert!(!reply_token_status_matches(
            0x467_0103,
            0x467_0103,
            NOW_MS + 300_001,
            NOW_MS
        ));
    }

    #[tokio::test]
    async fn ntcp2_delivery_registry_is_peer_bound_generation_safe_and_bounded() {
        let registry = Ntcp2RouterDeliveryRegistry::default();
        let peer = PeerId::from_hash(Hash::from_bytes([0x33; 32]));
        let active = LinkId::new(11).expect("active link");
        let stale = LinkId::new(12).expect("stale link");
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.register(peer, active, sender));
        let lifecycle = crate::service_lifecycle::ServiceLifecycleController::new();
        assert!(lifecycle.attach_ntcp2_routes(registry.clone()));
        assert_eq!(lifecycle.transport_sessions(), Some(1));
        assert!(registry.is_current(peer, active));
        assert!(!registry.is_current(peer, stale));
        let lookup_key = Hash::from_bytes([0x61; 32]);
        assert!(registry.register_lookup(peer, active, lookup_key, NOW_MS, NOW_MS + 10_000, 1,));
        assert_eq!(
            registry.correlate_lookup_response(peer, stale, lookup_key, NOW_MS + 1,),
            None
        );
        assert_eq!(
            registry.correlate_lookup_response(
                peer,
                active,
                Hash::from_bytes([0x62; 32]),
                NOW_MS + 1,
            ),
            None
        );
        assert_eq!(
            registry.correlate_lookup_response(peer, active, lookup_key, NOW_MS + 1,),
            Some(Ntcp2LookupOwner::Participant)
        );
        assert_eq!(
            registry.correlate_lookup_response(peer, active, lookup_key, NOW_MS + 2,),
            None
        );
        assert!(registry.register_lookup(peer, active, lookup_key, NOW_MS, NOW_MS + 10_000, 1,));
        assert_eq!(
            registry.correlate_lookup_response(peer, active, lookup_key, NOW_MS + 10_000,),
            None
        );
        assert!(registry.register_lookup(peer, active, lookup_key, NOW_MS, NOW_MS + 10_000, 1,));
        let (duplicate_sender, mut duplicate_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.register(peer, stale, duplicate_sender));
        assert_eq!(lifecycle.transport_sessions(), Some(2));
        assert!(registry.is_current(peer, stale));
        assert_eq!(
            registry.deliver_with_link(peer, vec![0]),
            (RouterDeliveryOutcome::Accepted, Some(stale)),
            "the newest authenticated generation is selected deterministically"
        );
        assert_eq!(duplicate_receiver.recv().await.unwrap().bytes, vec![0]);
        drop(duplicate_receiver);
        assert_eq!(lifecycle.transport_sessions(), Some(1));
        registry.remove(peer, stale);
        assert!(registry.is_current(peer, active));

        assert_eq!(
            registry.deliver_with_link(peer, vec![1]).0,
            RouterDeliveryOutcome::Accepted
        );
        assert_eq!(
            registry.deliver_with_link(peer, vec![2]).0,
            RouterDeliveryOutcome::QueueFull
        );
        assert_eq!(receiver.recv().await.unwrap().bytes, vec![1]);

        assert_eq!(
            registry.deliver_with_link(peer, vec![3]).0,
            RouterDeliveryOutcome::Accepted,
            "a stale close must not remove a newer authenticated generation"
        );
        registry.remove(peer, active);
        assert_eq!(lifecycle.transport_sessions(), Some(0));
        assert!(!registry.is_current(peer, active));
        assert_eq!(
            registry.correlate_lookup_response(peer, active, lookup_key, NOW_MS + 3,),
            None
        );
        assert_eq!(
            registry.deliver_with_link(peer, vec![4]).0,
            RouterDeliveryOutcome::NoActiveSession
        );

        // Corrupt ownership is unknown, not an observation of zero sessions.
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = registry.links.lock().unwrap();
            panic!("synthetic registry poison");
        }));
        assert!(poisoned.is_err());
        assert_eq!(lifecycle.transport_sessions(), None);
    }

    #[test]
    fn participant_lookup_latches_are_independent() {
        PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
        NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
        assert!(!PARTICIPANT_LOOKUP_ATTEMPTED.swap(true, Ordering::Relaxed));
        assert!(PARTICIPANT_LOOKUP_ATTEMPTED.load(Ordering::Relaxed));
        assert!(!NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED.load(Ordering::Relaxed));
        PARTICIPANT_LOOKUP_ATTEMPTED.store(false, Ordering::Relaxed);
        assert!(
            NTCP2_PARTICIPANT_LOOKUP_ATTEMPTED
                .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        );
        assert!(!PARTICIPANT_LOOKUP_ATTEMPTED.load(Ordering::Relaxed));
    }

    #[test]
    fn participant_lookup_message_ids_differ_between_transports() {
        let target = RouterHash::from_bytes([
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ]);
        let ssu2 = participant_lookup_message_id_ssu2(&target);
        let ntcp2 = participant_lookup_message_id_ntcp2(&target);
        assert_ne!(ssu2, ntcp2);
        assert_ne!(ssu2, 0);
        assert_ne!(ntcp2, 0);
    }

    #[test]
    fn participant_profile_uses_ssu2_when_ntcp2_is_disabled() {
        use i2pr_netdb::{ValidatedRouterInfo, ValidationContext};
        let (bundle, base, ntcp2_material, external, bind) = live_shaped_public_dual_fixture();
        let now = crate::service_product::wall_ms();
        let installed = install_public_ntcp2_dual_record(
            &bundle,
            &base,
            bind,
            external,
            Ssu2LiveCapabilities::NONE,
            &ntcp2_material,
            now,
            None,
            50,
            None,
        )
        .expect("classless dual install");
        let info = RouterInfo::decode(
            &installed.encoded,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode installed");
        let record = ValidatedRouterInfo::from_router_info(
            info,
            None,
            ValidationContext::new(Date::from_millis(now)),
        )
        .expect("validate installed");
        assert!(matches!(
            participant_transport_profile_for_record(&record, true, true),
            ParticipantTransportProfile::Ntcp2Qualified { .. }
        ));
        assert_eq!(
            participant_transport_profile_for_record(&record, true, false),
            ParticipantTransportProfile::Ssu2Only
        );
    }

    #[tokio::test]
    async fn router_delivery_falls_back_to_the_authenticated_ntcp2_peer_queue() {
        let peer = PeerId::from_hash(Hash::from_bytes([0x44; 32]));
        let link_id = LinkId::new(21).expect("link id");
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        let registry = Ntcp2RouterDeliveryRegistry::default();
        assert!(registry.register(peer, link_id, sender));
        let bundle =
            i2pr_crypto::RouterIdentityBundle::generate(&mut OsRng).expect("router identity");
        let identity = generate_controlled_identity(&bundle, "127.0.0.1", 44_321)
            .expect("controlled SSU2 identity");
        let runtime = Ssu2RuntimeService::new(Ssu2RuntimeConfig::default(), identity)
            .expect("runtime-neutral SSU2 service");
        let delivery = RouterDeliveryService::new(runtime);
        assert!(delivery.attach_ntcp2_registry(registry));
        let bytes = delivery_status_short(7, (NOW_MS / 1000) as u32 + 60);
        let request = RouterDeliveryRequest::new(peer, bytes.clone(), Duration::from_secs(2))
            .expect("bounded router delivery request");

        assert_eq!(
            delivery.deliver_with_transport(request, &CancellationToken::new()),
            (
                RouterDeliveryOutcome::Accepted,
                Some(RouterDeliveryTransport::Ntcp2(link_id)),
            )
        );
        assert_eq!(receiver.recv().await.unwrap().bytes, bytes);
    }

    #[tokio::test]
    async fn router_delivery_miss_requests_a_bounded_ntcp2_dial() {
        let peer = PeerId::from_hash(Hash::from_bytes([0x4a; 32]));
        let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("router identity");
        let identity = generate_controlled_identity(&bundle, "127.0.0.1", 44_322)
            .expect("controlled SSU2 identity");
        let runtime = Ssu2RuntimeService::new(Ssu2RuntimeConfig::default(), identity)
            .expect("runtime-neutral SSU2 service");
        let lifecycle = crate::service_lifecycle::ServiceLifecycleController::new();
        let registry = Ntcp2RouterDeliveryRegistry::default()
            .with_dial_admission(lifecycle.admit_new_sessions_flag());
        let (dial_sender, mut dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let delivery = RouterDeliveryService::new(runtime);
        assert!(delivery.attach_ntcp2_registry(registry.clone()));
        let cancellation = CancellationToken::new();
        let send = || {
            RouterDeliveryRequest::new(
                peer,
                delivery_status_short(0x461_2001, (NOW_MS / 1000) as u32 + 60),
                Duration::from_secs(2),
            )
            .expect("bounded request")
        };

        assert_eq!(
            delivery.deliver_with_transport(send(), &cancellation),
            (RouterDeliveryOutcome::NoActiveSession, None),
            "the caller still observes that its first request has not been sent"
        );
        assert_eq!(dial_receiver.recv().await, Some(peer));

        let link_id = LinkId::new(22).expect("link generation");
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.register(peer, link_id, sender));
        assert_eq!(
            delivery.deliver_with_transport(send(), &cancellation),
            (
                RouterDeliveryOutcome::Accepted,
                Some(RouterDeliveryTransport::Ntcp2(link_id)),
            ),
            "a subsequent product request uses the newly admitted route"
        );
        assert!(dial_receiver.try_recv().is_err());
        assert!(receiver.recv().await.is_some());

        let pending_peer = PeerId::from_hash(Hash::from_bytes([0x4b; 32]));
        assert!(registry.set_ntcp2_dial_pending(pending_peer, true));
        lifecycle.request_graceful();
        assert!(!registry.request_outbound_dial(pending_peer));
        assert!(!registry.ntcp2_dial_pending(pending_peer));
        assert!(!registry.ntcp2_dial_failed(pending_peer));
        assert!(dial_receiver.try_recv().is_err());
        let (denied, _denied_rx) = tokio::sync::mpsc::channel(1);
        assert!(!registry.register_outbound(pending_peer, LinkId::new(23).unwrap(), denied));
        assert_eq!(
            delivery.deliver_with_transport(send(), &cancellation),
            (
                RouterDeliveryOutcome::Accepted,
                Some(RouterDeliveryTransport::Ntcp2(link_id))
            ),
        );
        assert!(receiver.recv().await.is_some());
    }

    #[tokio::test]
    async fn router_delivery_survives_each_single_family_route_loss() {
        let text = "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\n";
        let config = crate::config::Config::parse(text)
            .expect("controlled config")
            .ssu2;
        let bundle_a = RouterIdentityBundle::generate(&mut OsRng).expect("identity A");
        let bundle_b = RouterIdentityBundle::generate(&mut OsRng).expect("identity B");
        let identity_a =
            generate_controlled_identity(&bundle_a, "127.0.0.1", 44_011).expect("SSU2 identity A");
        let identity_b =
            generate_controlled_identity(&bundle_b, "127.0.0.1", 44_012).expect("SSU2 identity B");
        let peer_b = PeerId::from_hash(identity_b.router_hash);
        let router_hash_b = identity_b.router_hash;
        let static_secret_b =
            i2pr_crypto::X25519PrivateKey::from_bytes(identity_b.static_secret_bytes);
        let static_public_b = i2pr_runtime::Ssu2PublicKey::new(static_secret_b.public_bytes())
            .expect("SSU2 static public key");
        let intro_b = identity_b.intro_key;
        let token_a = CancellationToken::new();
        let token_b = CancellationToken::new();
        let scope_a = ChildScope::for_test(&token_a, i2pr_runtime::ChildFailurePolicy::FailParent);
        let scope_b = ChildScope::for_test(&token_b, i2pr_runtime::ChildFailurePolicy::FailParent);
        let service_a = Ssu2DaemonService::new(&config, identity_a).expect("service A");
        let service_b = Ssu2DaemonService::new(&config, identity_b).expect("service B");
        let handle_a = service_a
            .start(
                &scope_a,
                &crate::config::Ssu2Config {
                    port: 0,
                    ..config.clone()
                },
            )
            .await
            .expect("bind A");
        let mut handle_b = service_b
            .start(
                &scope_b,
                &crate::config::Ssu2Config {
                    port: 0,
                    ..config.clone()
                },
            )
            .await
            .expect("bind B");
        let target = i2pr_runtime::Ssu2DialTarget::new(
            peer_b,
            router_hash_b,
            handle_b.local_v4().expect("B bind"),
            static_public_b,
            intro_b,
        )
        .expect("validated loopback target");
        handle_a
            .dial(target, Duration::from_secs(5), &token_a)
            .await
            .expect("SSU2 session establishes");

        let ntcp2 = Ntcp2RouterDeliveryRegistry::default();
        let ntcp2_link = LinkId::new(90).expect("NTCP2 generation");
        let (ntcp2_sender, mut ntcp2_receiver) = tokio::sync::mpsc::channel(2);
        assert!(ntcp2.register(peer_b, ntcp2_link, ntcp2_sender));
        let delivery = handle_a.delivery().clone();
        assert!(delivery.attach_ntcp2_registry(ntcp2.clone()));
        let cancellation = CancellationToken::new();

        let send = |message_id| {
            let bytes = delivery_status_short(message_id, (NOW_MS / 1000) as u32 + 60);
            RouterDeliveryRequest::new(peer_b, bytes, Duration::from_secs(2))
                .expect("bounded request")
        };
        for message_id in [0x461_0001, 0x461_0002] {
            let (outcome, selected) =
                delivery.deliver_with_transport(send(message_id), &cancellation);
            assert_eq!(outcome, RouterDeliveryOutcome::Accepted);
            if message_id == 0x461_0001 {
                assert!(matches!(selected, Some(RouterDeliveryTransport::Ntcp2(_))));
                let ntcp_frame = ntcp2_receiver
                    .recv()
                    .await
                    .expect("NTCP2 queue accepts when both families exist");
                assert_eq!(ntcp_frame.bytes, send(message_id).message.as_bytes());
                assert!(
                    tokio::time::timeout(Duration::from_millis(200), handle_b.next_inbound())
                        .await
                        .is_err(),
                    "SSU2 must not receive while NTCP2 is selected"
                );
                ntcp2.remove(peer_b, ntcp2_link);
            } else {
                assert!(matches!(selected, Some(RouterDeliveryTransport::Ssu2(_))));
                let inbound = tokio::time::timeout(Duration::from_secs(5), handle_b.next_inbound())
                    .await
                    .expect("SSU2 inbound deadline")
                    .expect("SSU2 inbound message");
                assert_eq!(inbound.bytes, send(message_id).message.as_bytes());
                assert!(ntcp2_receiver.try_recv().is_err());
            }
        }

        handle_a.shutdown();
        scope_a.shutdown().await;
        let (replacement_sender, _replacement_receiver) = tokio::sync::mpsc::channel(2);
        assert!(ntcp2.register(peer_b, ntcp2_link, replacement_sender));
        assert_eq!(
            delivery.deliver_with_transport(send(0x461_0003), &cancellation),
            (
                RouterDeliveryOutcome::Accepted,
                Some(RouterDeliveryTransport::Ntcp2(ntcp2_link)),
            ),
            "NTCP2 remains usable after the SSU2 owner is stopped"
        );
        assert!(ntcp2_receiver.try_recv().is_err());

        handle_b.shutdown();
        scope_b.shutdown().await;
        token_a.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        token_b.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
    }

    fn unpublished_ntcp2_fixture(
        bundle: &RouterIdentityBundle,
        transport: &Ntcp2TransportIdentityMaterial,
    ) -> Result<Vec<u8>, Ssu2ServiceError> {
        let hash = bundle
            .identity()
            .hash()
            .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
        if transport.router_hash() != hash.as_bytes() {
            return Err(Ssu2ServiceError::InvalidIdentity);
        }
        let address = static_only_ntcp2_address(transport, wall_secs().saturating_mul(1000))?;
        let router_options = Mapping::from_entries(vec![
            (
                "router.version".to_owned(),
                CONTROLLED_ROUTER_VERSION.to_owned(),
            ),
            ("netId".to_owned(), "2".to_owned()),
        ])
        .map_err(|_| Ssu2ServiceError::InvalidIdentity)?;
        bundle
            .sign_router_info(
                Date::from_millis(wall_secs().saturating_mul(1000)),
                vec![address],
                Vec::new(),
                router_options,
            )
            .map_err(|_| Ssu2ServiceError::InvalidIdentity)?
            .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .map_err(|_| Ssu2ServiceError::InvalidIdentity)
    }

    #[tokio::test]
    async fn unpublished_ntcp2_initiator_authenticates_without_local_listener() {
        use i2pr_crypto::X25519PrivateKey;
        use i2pr_runtime::{
            Ntcp2ResponderIdentity, Ntcp2RouterAddress, Ntcp2RuntimeConfig, Ntcp2RuntimeService,
        };
        use i2pr_storage::{IdentityStore, Ntcp2TransportIdentityStore};

        let bundle_a = RouterIdentityBundle::generate(&mut OsRng).expect("identity A");
        let bundle_b = RouterIdentityBundle::generate(&mut OsRng).expect("identity B");
        let hash_a = *bundle_a.identity().hash().expect("hash A").as_bytes();
        let hash_b = *bundle_b.identity().hash().expect("hash B").as_bytes();
        let temp = tempfile::tempdir().expect("temporary identity root");
        let root = temp.path().join("data");
        IdentityStore::prepare_directory(&root).expect("private identity root");
        let material_a = Ntcp2TransportIdentityStore::in_data_dir(&root.join("a"))
            .load_or_generate(hash_a, &mut OsRng)
            .expect("material A");
        let material_b = Ntcp2TransportIdentityStore::in_data_dir(&root.join("b"))
            .load_or_generate(hash_b, &mut OsRng)
            .expect("material B");
        assert!(unpublished_ntcp2_fixture(&bundle_a, &material_b).is_err());
        let bytes_a =
            unpublished_ntcp2_fixture(&bundle_a, &material_a).expect("unpublished signed RI");
        let info_a = i2pr_proto::RouterInfo::decode(
            &bytes_a,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode A");
        i2pr_crypto::verify_router_info(&info_a).expect("verify A");
        assert_eq!(info_a.router_identity().hash().unwrap().as_bytes(), &hash_a);
        assert_eq!(info_a.addresses().len(), 1);
        let address_a = &info_a.addresses()[0];
        assert_eq!(address_a.options().entries().len(), 2);
        assert_eq!(address_a.options().get("v"), Some("2"));
        assert_eq!(address_a.cost(), 14);
        let unpublished = Ntcp2RouterAddress::parse(address_a).expect("unpublished NTCP2");
        assert!(unpublished.endpoint().is_none());
        assert!(unpublished.obfuscation_iv().is_none());
        assert!(unpublished.configured_listen().is_err());
        assert!(
            unpublished
                .resolved_dial_target("127.0.0.1:44000".parse().unwrap())
                .is_err()
        );

        let runtime_a = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).expect("runtime A");
        let runtime_b = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).expect("runtime B");
        let token_a = CancellationToken::new();
        let token_b = CancellationToken::new();
        let scope_a = runtime_a.child_scope(&token_a);
        let scope_b = runtime_b.child_scope(&token_b);
        let mut listener = runtime_b
            .listen("127.0.0.1:0".parse().unwrap(), &scope_b)
            .await
            .expect("only B listens");
        let endpoint_b = listener.local_addr();
        let bytes_b = generate_controlled_ntcp2_router_info(
            &bundle_b,
            endpoint_b.ip(),
            endpoint_b.port(),
            2,
            &material_b,
        )
        .expect("signed B");
        let info_b = i2pr_proto::RouterInfo::decode(
            &bytes_b,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode B");
        let rejected = runtime_a
            .dial_authenticated_peer_in_scope(
                i2pr_runtime::Ntcp2DialScope::Public,
                &scope_a,
                &info_b,
                hash_b,
                X25519PrivateKey::from_bytes(*material_a.transport().key().secret_bytes()),
                &bytes_a,
                2,
                90,
                &token_a,
            )
            .await;
        assert!(matches!(
            rejected,
            Err(i2pr_runtime::DialOutcome::AddressOutOfScope)
        ));
        assert_eq!(runtime_a.snapshot().admission.pending, 0);
        let responder_static = *material_b.transport().key().secret_bytes();
        let accept = async {
            let incoming = listener.next().await.expect("loopback accept");
            let (incoming, handshake) = runtime_b
                .authenticate_inbound(
                    incoming,
                    Ntcp2ResponderIdentity::new(
                        &responder_static,
                        hash_b,
                        *material_b.transport().iv(),
                        2,
                        &bytes_b,
                    ),
                    &token_b,
                )
                .await
                .expect("real authenticated inbound");
            assert_eq!(
                handshake.authenticated.peer().router_hash.as_bytes(),
                &hash_a
            );
            runtime_b
                .promote_authenticated_inbound(&scope_b, incoming, handshake, 92)
                .expect("promote inbound")
        };
        let dial = runtime_a.dial_authenticated_loopback_peer(
            &scope_a,
            &info_b,
            hash_b,
            X25519PrivateKey::from_bytes(*material_a.transport().key().secret_bytes()),
            &bytes_a,
            2,
            91,
            &token_a,
        );
        let (outbound, mut inbound) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(dial, accept)
        })
        .await
        .expect("handshake deadline");
        let outbound = outbound.expect("promote outbound");
        let message = delivery_status_short(7, wall_secs() as u32 + 60);
        outbound
            .send_i2np_message(message.clone(), Duration::from_secs(2), &token_a)
            .await
            .expect("queue I2NP");
        let received =
            tokio::time::timeout(Duration::from_secs(5), inbound.recv_i2np_messages(&token_b))
                .await
                .expect("receive deadline")
                .expect("authenticated frame")
                .expect("I2NP");
        assert_eq!(received, vec![message]);
        outbound.close();
        inbound.close();
        listener.shutdown();
        token_a.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        token_b.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        scope_a.shutdown().await;
        scope_b.shutdown().await;
    }

    #[tokio::test]
    async fn canonical_ssu2_and_unpublished_ntcp2_candidate_retains_existing_install_guards() {
        use i2pr_crypto::X25519PrivateKey;
        use i2pr_runtime::{
            Ntcp2ResponderIdentity, Ntcp2RouterAddress, Ntcp2RuntimeConfig, Ntcp2RuntimeService,
            Ssu2PublicationUnavailable,
        };
        use i2pr_storage::{
            IdentityStore, Ntcp2TransportIdentityStore, Ssu2TransportIdentityStore,
        };

        let config = crate::config::Config::parse(
            "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\n",
        )
        .expect("controlled config")
        .ssu2;
        let bundle_a = RouterIdentityBundle::generate(&mut OsRng).expect("identity A");
        let bundle_b = RouterIdentityBundle::generate(&mut OsRng).expect("identity B");
        let hash_a = *bundle_a.identity().hash().unwrap().as_bytes();
        let hash_b = *bundle_b.identity().hash().unwrap().as_bytes();
        let temp = tempfile::tempdir().expect("identity root");
        let root = temp.path().join("data");
        IdentityStore::prepare_directory(&root).expect("private identity root");
        let material_a = Ntcp2TransportIdentityStore::in_data_dir(&root.join("a"))
            .load_or_generate(hash_a, &mut OsRng)
            .expect("NTCP2 A");
        let material_b = Ntcp2TransportIdentityStore::in_data_dir(&root.join("b"))
            .load_or_generate(hash_b, &mut OsRng)
            .expect("NTCP2 B");
        let ssu_material = Ssu2TransportIdentityStore::in_data_dir(&root.join("a"))
            .load_or_generate(hash_a, &mut OsRng)
            .expect("SSU2 A");

        let identity =
            generate_controlled_identity_with_keys(&bundle_a, "127.0.0.1", 44000, &ssu_material)
                .expect("pre-bind SSU2 identity");
        let ssu_service = Ssu2DaemonService::new(&config, identity).expect("SSU2 owner");
        let ssu_token = CancellationToken::new();
        let ssu_scope =
            ChildScope::for_test(&ssu_token, i2pr_runtime::ChildFailurePolicy::FailParent);
        let mut ssu_handle = ssu_service
            .start(&ssu_scope, &crate::config::Ssu2Config { port: 0, ..config })
            .await
            .expect("actual loopback UDP owner");
        let bound = ssu_handle.local_v4().expect("actual bound endpoint");
        let actual = generate_controlled_identity_with_keys(
            &bundle_a,
            &bound.ip().to_string(),
            bound.port(),
            &ssu_material,
        )
        .expect("actual bound SSU2 identity");
        let now_ms = wall_secs().saturating_mul(1000);
        ssu_service
            .service()
            .install_local_router_info(actual.router_info.clone(), now_ms)
            .expect("existing SSU2 owner accepted actual address");
        let before = ssu_service
            .service()
            .installed_local_router_info()
            .expect("installed");
        let generation = ssu_service.service().local_router_info_generation();
        let base =
            i2pr_proto::RouterInfo::decode(&before, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
                .unwrap();
        i2pr_crypto::verify_router_info(&base).unwrap();
        // Establish that this specifically generated base has no legacy peers
        // or other discarded semantic fields before constructing a candidate.
        let rebuilt = bundle_a
            .sign_router_info(
                base.published(),
                base.addresses().to_vec(),
                Vec::new(),
                base.options().clone(),
            )
            .unwrap()
            .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .unwrap();
        assert_eq!(rebuilt, before);
        let static_only = unpublished_ntcp2_fixture(&bundle_a, &material_a).unwrap();
        let static_record = i2pr_proto::RouterInfo::decode(
            &static_only,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .unwrap();
        i2pr_crypto::verify_router_info(&static_record).unwrap();
        let mut addresses = base.addresses().to_vec();
        addresses.push(static_record.addresses()[0].clone());
        let candidate_bytes = bundle_a
            .sign_router_info(
                base.published(),
                addresses,
                Vec::new(),
                base.options().clone(),
            )
            .unwrap()
            .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .unwrap();
        let candidate = i2pr_proto::RouterInfo::decode(
            &candidate_bytes,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .unwrap();
        i2pr_crypto::verify_router_info(&candidate).unwrap();
        assert_eq!(
            candidate.router_identity().hash().unwrap().as_bytes(),
            &hash_a
        );
        assert_eq!(candidate.addresses().len(), 2);
        assert_eq!(&candidate.addresses()[0], &base.addresses()[0]);
        assert_eq!(candidate.options(), base.options());
        let ntcp = Ntcp2RouterAddress::parse(&candidate.addresses()[1]).unwrap();
        assert_eq!(
            ntcp.static_public_key().as_bytes(),
            &material_a.transport().key().public_bytes()
        );
        assert_eq!(candidate.addresses()[1].options().entries().len(), 2);
        assert!(ntcp.endpoint().is_none());
        assert!(ntcp.obfuscation_iv().is_none());
        assert_eq!(
            ssu_service
                .service()
                .install_local_router_info(candidate_bytes.clone(), now_ms),
            Err(Ssu2PublicationUnavailable::InvalidPublication)
        );
        assert_eq!(
            ssu_service.service().install_controlled_dual_router_info(
                candidate_bytes.clone(),
                now_ms,
                "127.0.0.1:44001".parse().unwrap()
            ),
            Err(Ssu2PublicationUnavailable::InvalidPublication)
        );
        assert_eq!(
            ssu_service.service().installed_local_router_info(),
            Some(before.clone())
        );
        assert_eq!(
            ssu_service.service().local_router_info_generation(),
            generation
        );

        let owner_hash = Hash::from_bytes(hash_a);
        let own_static = X25519PrivateKey::from_bytes(*material_a.transport().key().secret_bytes());
        let wrong_static =
            X25519PrivateKey::from_bytes(*material_b.transport().key().secret_bytes());
        let service = ssu_service.service();
        let (committed_tx, committed_rx) =
            tokio::sync::watch::channel(Some(service.committed_router_info()));
        let reader = crate::ntcp2_committed::CommittedNtcp2Reader {
            owner: committed_rx,
            router_hash: hash_a,
            static_public: own_static.public_bytes(),
            endpoint: None,
            iv: None,
        };
        assert!(reader.current().is_none(), "only the SSU2 record committed");
        let install = |bytes: Vec<u8>, owner: Hash, key: &X25519PrivateKey, expected: u64| {
            service.install_unpublished_ntcp2_router_info(bytes, now_ms, owner, key, expected)
        };
        let invalid = Err(Ssu2PublicationUnavailable::InvalidPublication);
        assert_eq!(
            install(
                candidate_bytes.clone(),
                Hash::from_bytes(hash_b),
                &own_static,
                generation
            ),
            invalid
        );
        assert_eq!(
            install(
                candidate_bytes.clone(),
                owner_hash,
                &wrong_static,
                generation
            ),
            invalid
        );
        assert_eq!(
            install(
                candidate_bytes.clone(),
                owner_hash,
                &own_static,
                generation - 1
            ),
            invalid
        );
        let sign = |bundle: &RouterIdentityBundle,
                    addresses: Vec<RouterAddress>,
                    options: Mapping,
                    peers: Vec<Hash>| {
            bundle
                .sign_router_info(base.published(), addresses, peers, options)
                .unwrap()
                .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
                .unwrap()
        };
        assert_eq!(
            install(
                sign(
                    &bundle_b,
                    candidate.addresses().to_vec(),
                    base.options().clone(),
                    Vec::new()
                ),
                owner_hash,
                &own_static,
                generation
            ),
            invalid
        );
        let mut duplicate = candidate.addresses().to_vec();
        duplicate.push(candidate.addresses()[1].clone());
        assert_eq!(
            install(
                sign(&bundle_a, duplicate, base.options().clone(), Vec::new()),
                owner_hash,
                &own_static,
                generation
            ),
            invalid
        );
        assert_eq!(
            install(
                sign(
                    &bundle_a,
                    candidate.addresses().to_vec(),
                    base.options().clone(),
                    vec![Hash::from_bytes(hash_b)]
                ),
                owner_hash,
                &own_static,
                generation
            ),
            invalid
        );
        let mut changed_options = base
            .options()
            .entries()
            .iter()
            .map(|entry| (entry.key().to_owned(), entry.value().to_owned()))
            .collect::<Vec<_>>();
        changed_options.push(("test".to_owned(), "different".to_owned()));
        assert_eq!(
            install(
                sign(
                    &bundle_a,
                    candidate.addresses().to_vec(),
                    Mapping::from_entries(changed_options).unwrap(),
                    Vec::new()
                ),
                owner_hash,
                &own_static,
                generation
            ),
            invalid
        );
        for options in [
            vec![
                ("s".to_owned(), i2p_b64_encode(&own_static.public_bytes())),
                ("v".to_owned(), "1".to_owned()),
            ],
            vec![
                ("s".to_owned(), i2p_b64_encode(&wrong_static.public_bytes())),
                ("v".to_owned(), "2".to_owned()),
            ],
            vec![
                ("s".to_owned(), i2p_b64_encode(&own_static.public_bytes())),
                ("v".to_owned(), "2".to_owned()),
                ("pq".to_owned(), "4".to_owned()),
            ],
        ] {
            let bad = RouterAddress::new(
                14,
                candidate.addresses()[1].expiration(),
                "NTCP2".to_owned(),
                Mapping::from_entries(options).unwrap(),
            )
            .unwrap();
            assert_eq!(
                install(
                    sign(
                        &bundle_a,
                        vec![base.addresses()[0].clone(), bad],
                        base.options().clone(),
                        Vec::new()
                    ),
                    owner_hash,
                    &own_static,
                    generation
                ),
                invalid
            );
        }
        let mut reversed = candidate.addresses().to_vec();
        reversed.reverse();
        assert_eq!(
            install(
                sign(&bundle_a, reversed, base.options().clone(), Vec::new()),
                owner_hash,
                &own_static,
                generation
            ),
            invalid
        );
        let old_bytes = bundle_a
            .sign_router_info(
                Date::from_millis(base.published().as_millis() - 1000),
                candidate.addresses().to_vec(),
                Vec::new(),
                base.options().clone(),
            )
            .unwrap()
            .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .unwrap();
        assert_eq!(
            install(old_bytes, owner_hash, &own_static, generation),
            invalid
        );
        let ssu_static = ssu_material.static_key();
        let reused_key_address = RouterAddress::new(
            14,
            candidate.addresses()[1].expiration(),
            "NTCP2".to_owned(),
            Mapping::from_entries(vec![
                ("s".to_owned(), i2p_b64_encode(&ssu_static.public_bytes())),
                ("v".to_owned(), "2".to_owned()),
            ])
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            install(
                sign(
                    &bundle_a,
                    vec![base.addresses()[0].clone(), reused_key_address],
                    base.options().clone(),
                    Vec::new()
                ),
                owner_hash,
                ssu_static,
                generation
            ),
            invalid
        );
        let advertised_bytes = generate_controlled_ntcp2_router_info(
            &bundle_a,
            "127.0.0.1".parse().unwrap(),
            44001,
            2,
            &material_a,
        )
        .unwrap();
        let advertised = i2pr_proto::RouterInfo::decode(
            &advertised_bytes,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .unwrap();
        assert_eq!(
            install(
                sign(
                    &bundle_a,
                    vec![
                        base.addresses()[0].clone(),
                        advertised.addresses()[0].clone()
                    ],
                    base.options().clone(),
                    Vec::new()
                ),
                owner_hash,
                &own_static,
                generation
            ),
            invalid
        );
        assert_eq!(
            install(
                sign(
                    &bundle_a,
                    vec![candidate.addresses()[1].clone()],
                    base.options().clone(),
                    Vec::new()
                ),
                owner_hash,
                &own_static,
                generation
            ),
            invalid
        );
        assert_eq!(service.installed_local_router_info(), Some(before.clone()));
        assert_eq!(service.local_router_info_generation(), generation);
        install(candidate_bytes.clone(), owner_hash, &own_static, generation)
            .expect("explicit pinned authority installs");
        assert_eq!(service.local_router_info_generation(), generation + 1);
        assert_eq!(
            service.installed_local_router_info(),
            Some(candidate_bytes.clone())
        );
        assert_eq!(
            install(candidate_bytes.clone(), owner_hash, &own_static, generation),
            invalid
        );
        assert_eq!(service.local_router_info_generation(), generation + 1);

        let admitted = reader
            .current()
            .expect("dual owner committed static-only record");
        assert_eq!(admitted.encoded.as_ref(), &candidate_bytes);
        assert!(reader.still_current(&admitted));
        let foreign = crate::ntcp2_committed::CommittedNtcp2Reader {
            static_public: wrong_static.public_bytes(),
            ..reader.clone()
        };
        assert!(foreign.current().is_none());

        // The original admitted SSU2-only record cannot silently withdraw
        // the pinned composition through the ordinary refresh authority.
        assert_eq!(service.install_local_router_info(rebuilt, now_ms), invalid);
        assert_eq!(
            service.installed_local_router_info(),
            Some(candidate_bytes.clone())
        );
        assert_eq!(service.local_router_info_generation(), generation + 1);

        assert_eq!(
            refresh_local_router_info_record(
                &bundle_a,
                &ssu_handle.publication_handle(),
                now_ms + 1_000,
                None,
                i2pr_runtime::Ntcp2DialScope::Loopback,
            ),
            None,
            "no endpoint-based redate authority may expose an uninstalled static-only candidate",
        );
        assert_eq!(
            service.installed_local_router_info(),
            Some(candidate_bytes.clone())
        );
        assert_eq!(service.local_router_info_generation(), generation + 1);

        let ssu_identity_b = generate_controlled_identity(&bundle_b, "127.0.0.1", 44002).unwrap();
        let ssu_public_b = Ssu2PublicKey::new(
            X25519PrivateKey::from_bytes(ssu_identity_b.static_secret_bytes).public_bytes(),
        )
        .unwrap();
        let ssu_intro_b = ssu_identity_b.intro_key;
        let config_b = crate::config::Config::parse(
            "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\n",
        )
        .unwrap()
        .ssu2;
        let ssu_service_b = Ssu2DaemonService::new(&config_b, ssu_identity_b).unwrap();
        let ssu_token_b = CancellationToken::new();
        let ssu_scope_b =
            ChildScope::for_test(&ssu_token_b, i2pr_runtime::ChildFailurePolicy::FailParent);
        let mut ssu_handle_b = ssu_service_b
            .start(
                &ssu_scope_b,
                &crate::config::Ssu2Config {
                    port: 0,
                    ..config_b
                },
            )
            .await
            .unwrap();
        let target = i2pr_runtime::Ssu2DialTarget::new(
            PeerId::from_hash(Hash::from_bytes(hash_b)),
            Hash::from_bytes(hash_b),
            ssu_handle_b.local_v4().unwrap(),
            ssu_public_b,
            ssu_intro_b,
        )
        .unwrap();
        ssu_handle
            .dial(target, Duration::from_secs(5), &ssu_token)
            .await
            .expect("SSU2 establishes using installed canonical RI");

        let ssu_message = delivery_status_short(9, wall_secs() as u32 + 60);
        let request = RouterDeliveryRequest::new(
            PeerId::from_hash(Hash::from_bytes(hash_b)),
            ssu_message.clone(),
            Duration::from_secs(2),
        )
        .unwrap();
        let (outcome, selected) = ssu_handle
            .delivery()
            .deliver_with_transport(request, &ssu_token);
        assert_eq!(outcome, RouterDeliveryOutcome::Accepted);
        assert!(matches!(selected, Some(RouterDeliveryTransport::Ssu2(_))));
        let inbound = tokio::time::timeout(Duration::from_secs(5), ssu_handle_b.next_inbound())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(inbound.bytes, ssu_message);
        assert_eq!(inbound.peer, PeerId::from_hash(Hash::from_bytes(hash_a)));
        assert_eq!(
            service.installed_local_router_info(),
            Some(candidate_bytes.clone())
        );

        // The same canonical record is used by the listener-free NTCP2
        // initiator. Production service composition is not enabled here.
        let runtime_a = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).unwrap();
        let runtime_b = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).unwrap();
        let token_a = CancellationToken::new();
        let token_b = CancellationToken::new();
        let scope_a = runtime_a.child_scope(&token_a);
        let scope_b = runtime_b.child_scope(&token_b);
        let mut listener = runtime_b
            .listen("127.0.0.1:0".parse().unwrap(), &scope_b)
            .await
            .unwrap();
        let endpoint_b = listener.local_addr();
        let bytes_b = generate_controlled_ntcp2_router_info(
            &bundle_b,
            endpoint_b.ip(),
            endpoint_b.port(),
            2,
            &material_b,
        )
        .unwrap();
        let info_b = i2pr_proto::RouterInfo::decode(
            &bytes_b,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .unwrap();
        let responder_static = *material_b.transport().key().secret_bytes();
        let accept = async {
            let incoming = listener.next().await.unwrap();
            let (incoming, handshake) = runtime_b
                .authenticate_inbound(
                    incoming,
                    Ntcp2ResponderIdentity::new(
                        &responder_static,
                        hash_b,
                        *material_b.transport().iv(),
                        2,
                        &bytes_b,
                    ),
                    &token_b,
                )
                .await
                .unwrap();
            assert_eq!(
                handshake.authenticated.peer().router_hash.as_bytes(),
                &hash_a
            );
            runtime_b
                .promote_authenticated_inbound(&scope_b, incoming, handshake, 102)
                .unwrap()
        };
        let dial = runtime_a.dial_authenticated_loopback_peer(
            &scope_a,
            &info_b,
            hash_b,
            X25519PrivateKey::from_bytes(*material_a.transport().key().secret_bytes()),
            &candidate_bytes,
            2,
            101,
            &token_a,
        );
        let (outbound, mut inbound) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(dial, accept)
        })
        .await
        .expect("handshake deadline");
        let outbound = outbound.expect("authenticated dual-address candidate");
        let message = delivery_status_short(8, wall_secs() as u32 + 60);
        outbound
            .send_i2np_message(message.clone(), Duration::from_secs(2), &token_a)
            .await
            .unwrap();
        let received =
            tokio::time::timeout(Duration::from_secs(5), inbound.recv_i2np_messages(&token_b))
                .await
                .unwrap()
                .unwrap()
                .unwrap();
        assert_eq!(received, vec![message]);
        let redate = |offset| {
            bundle_a
                .sign_router_info(
                    Date::from_millis(candidate.published().as_millis() + offset),
                    candidate.addresses().to_vec(),
                    candidate.peers().to_vec(),
                    candidate.options().clone(),
                )
                .unwrap()
                .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
                .unwrap()
        };
        let next_a = redate(1);
        let next_b = redate(2);
        let barrier = std::sync::Barrier::new(2);
        let (result_a, result_b) = std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                barrier.wait();
                install(next_a.clone(), owner_hash, &own_static, generation + 1)
            });
            let second = scope.spawn(|| {
                barrier.wait();
                install(next_b.clone(), owner_hash, &own_static, generation + 1)
            });
            (first.join().unwrap(), second.join().unwrap())
        });
        assert!(matches!(
            (result_a, result_b),
            (Ok(()), Err(Ssu2PublicationUnavailable::InvalidPublication))
                | (Err(Ssu2PublicationUnavailable::InvalidPublication), Ok(()))
        ));
        assert_eq!(service.local_router_info_generation(), generation + 2);
        let committed = service.installed_local_router_info().unwrap();
        assert!(committed == next_a || committed == next_b);
        assert!(!reader.still_current(&admitted));
        assert_eq!(reader.current().unwrap().encoded.as_ref(), &committed);

        // Only the bound owner, not the cloneable publication service, can
        // suppress the SSU2 host while preserving the admitted static pin.
        let previous =
            RouterInfo::decode(&committed, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES).unwrap();
        let suppressed_address = |caps: &str| {
            let source = &previous.addresses()[0];
            let mut options = source
                .options()
                .entries()
                .iter()
                .filter(|entry| !matches!(entry.key(), "host" | "caps"))
                .map(|entry| (entry.key().to_owned(), entry.value().to_owned()))
                .collect::<Vec<_>>();
            options.push(("caps".to_owned(), caps.to_owned()));
            RouterAddress::new(
                source.cost(),
                source.expiration(),
                "SSU2".to_owned(),
                Mapping::from_entries(options).unwrap(),
            )
            .unwrap()
        };
        let successor_date = Date::from_millis(previous.published().as_millis() + 1);
        let successor = |bundle: &RouterIdentityBundle, address: RouterAddress, date: Date| {
            bundle
                .sign_router_info(
                    date,
                    vec![address, previous.addresses()[1].clone()],
                    previous.peers().to_vec(),
                    previous.options().clone(),
                )
                .unwrap()
                .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
                .unwrap()
        };
        let hostless = successor(&bundle_a, suppressed_address("4"), successor_date);
        let unchanged = generation + 2;
        let mut suppress = |bytes, owner, key: &X25519PrivateKey, expected, saved: &[u8]| {
            ssu_handle.handle.suppress_ssu2_host_in_pinned_router_info(
                bytes,
                now_ms + 1_000,
                owner,
                key,
                expected,
                saved,
            )
        };
        let mut refuse = |bytes, owner, key: &X25519PrivateKey, expected, saved: &[u8]| {
            assert_eq!(suppress(bytes, owner, key, expected, saved), invalid);
            assert_eq!(
                service.installed_local_router_info(),
                Some(committed.clone())
            );
            assert_eq!(service.local_router_info_generation(), unchanged);
        };
        refuse(
            hostless.clone(),
            owner_hash,
            &own_static,
            unchanged - 1,
            &committed,
        );
        refuse(
            hostless.clone(),
            owner_hash,
            &own_static,
            unchanged,
            &candidate_bytes,
        );
        refuse(
            hostless.clone(),
            owner_hash,
            &wrong_static,
            unchanged,
            &committed,
        );
        refuse(
            hostless.clone(),
            Hash::from_bytes(hash_b),
            &own_static,
            unchanged,
            &committed,
        );
        for bytes in [
            successor(&bundle_b, suppressed_address("4"), successor_date),
            successor(
                &bundle_a,
                suppressed_address("4"),
                Date::from_millis(previous.published().as_millis() - 1),
            ),
            successor(&bundle_a, previous.addresses()[0].clone(), successor_date),
            successor(&bundle_a, suppressed_address("4B"), successor_date),
        ] {
            refuse(bytes, owner_hash, &own_static, unchanged, &committed);
        }
        suppress(
            hostless.clone(),
            owner_hash,
            &own_static,
            unchanged,
            &committed,
        )
        .expect("bound owner admits a hostless successor");
        assert_eq!(
            suppress(
                hostless.clone(),
                owner_hash,
                &own_static,
                unchanged,
                &committed
            ),
            invalid
        );
        assert_eq!(
            service.installed_local_router_info(),
            Some(hostless.clone())
        );
        assert_eq!(service.local_router_info_generation(), unchanged + 1);
        let installed =
            RouterInfo::decode(&hostless, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES).unwrap();
        i2pr_crypto::verify_router_info(&installed).unwrap();
        assert_eq!(installed.addresses()[1], previous.addresses()[1]);
        assert!(
            Ssu2RouterAddress::parse(&installed.addresses()[0])
                .unwrap()
                .endpoint()
                .is_none()
        );
        assert_eq!(
            service.install_local_router_info(before.clone(), now_ms),
            invalid
        );
        assert_eq!(
            service.installed_local_router_info(),
            Some(hostless.clone())
        );
        assert_eq!(service.local_router_info_generation(), unchanged + 1);

        outbound.close();
        inbound.close();
        listener.shutdown();
        token_a.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        token_b.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        scope_a.shutdown().await;
        scope_b.shutdown().await;
        ssu_handle_b.shutdown();
        ssu_token_b.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        ssu_scope_b.shutdown().await;
        ssu_handle.shutdown();
        ssu_token.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        ssu_scope.shutdown().await;
        assert_eq!(service.installed_local_router_info(), None);
        assert_eq!(service.local_router_info_generation(), unchanged + 2);
        assert!(reader.current().is_none());
        assert!(!reader.still_current(&admitted));
        drop(committed_tx);
        assert_eq!(
            ssu_handle.handle.suppress_ssu2_host_in_pinned_router_info(
                hostless.clone(),
                now_ms + 1_000,
                owner_hash,
                &own_static,
                unchanged + 1,
                &hostless,
            ),
            Err(Ssu2PublicationUnavailable::Closed)
        );
        assert_eq!(service.local_router_info_generation(), unchanged + 2);
    }

    #[tokio::test]
    async fn daemon_dual_ntcp2_handshake_requires_current_ssu2_commit() {
        use i2pr_crypto::X25519PrivateKey;
        use i2pr_runtime::{Ntcp2RuntimeConfig, Ntcp2RuntimeService, ShutdownReason, Supervisor};
        use i2pr_storage::{IdentityStore, Ntcp2TransportIdentityStore};

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("router");
        IdentityStore::prepare_directory(&root).unwrap();
        let bundle = RouterIdentityBundle::generate(&mut OsRng).unwrap();
        IdentityStore::in_data_dir(&root).save(&bundle).unwrap();
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let ssu_port = udp.local_addr().unwrap().port();
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ntcp_port = tcp.local_addr().unwrap().port();
        drop((udp, tcp));
        let config = crate::config::Config::parse(&format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[reseed]\nenabled = false\n[ssu2]\nenabled = true\nbind_ipv4 = \"127.0.0.1\"\nport = {ssu_port}\n[transport.ntcp2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_address = \"127.0.0.1\"\nlisten_port = {ntcp_port}\n[floodfill]\nenabled = true\nqualification_profile = \"controlled_loopback\"\n",
            root.to_string_lossy(),
        )).unwrap();
        let (graph, inspection) = crate::build_daemon_graph_with_inspection(&config).unwrap();
        let supervisor = Supervisor::new(graph, Duration::from_secs(10)).unwrap();
        let owner = supervisor.handle();
        let runner = tokio::spawn(async move { supervisor.run().await });
        let (service, canonical) = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(service) = inspection.ssu2_runtime_service()
                    && let Some(bytes) = service.committed_router_info().borrow().encoded.clone()
                    && router_info_names_ntcp2(&bytes)
                {
                    break (service, bytes);
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("actual daemon committed both transport addresses");
        let info =
            RouterInfo::decode(&canonical, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES).unwrap();
        let hash = *info.router_identity().hash().unwrap().as_bytes();
        i2pr_crypto::verify_router_info(&info).unwrap();

        let peer = |name: &str| {
            let peer_bundle = RouterIdentityBundle::generate(&mut OsRng).unwrap();
            let peer_hash = *peer_bundle.identity().hash().unwrap().as_bytes();
            let material = Ntcp2TransportIdentityStore::in_data_dir(&temp.path().join(name))
                .load_or_generate(peer_hash, &mut OsRng)
                .unwrap();
            let bytes = unpublished_ntcp2_fixture(&peer_bundle, &material).unwrap();
            (
                X25519PrivateKey::from_bytes(*material.transport().key().secret_bytes()),
                bytes,
            )
        };
        let runtime = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).unwrap();
        let token = CancellationToken::new();
        let scope = runtime.child_scope(&token);
        let (key, own) = peer("first-peer");
        let link = tokio::time::timeout(
            Duration::from_secs(5),
            runtime.dial_authenticated_loopback_peer(&scope, &info, hash, key, &own, 2, 1, &token),
        )
        .await
        .unwrap()
        .expect("actual daemon inbound authentication from listener-free peer");
        link.close();

        service.shutdown();
        assert!(service.committed_router_info().borrow().encoded.is_none());
        assert_eq!(
            std::net::TcpListener::bind(("127.0.0.1", ntcp_port))
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::AddrInUse,
            "the independent NTCP2 listener is still bound while handshake authority is withdrawn",
        );
        let (key, own) = peer("second-peer");
        assert!(tokio::time::timeout(Duration::from_secs(5), runtime.dial_authenticated_loopback_peer(
            &scope, &info, hash, key, &own, 2, 2, &token,
        )).await.unwrap().is_err(), "an independent new peer cannot authenticate using withdrawn bytes");
        token.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        scope.shutdown().await;
        owner.shutdown(ShutdownReason::Test);
        let _ = tokio::time::timeout(Duration::from_secs(10), runner)
            .await
            .expect("graph joined")
            .unwrap();
    }

    #[tokio::test]
    async fn router_delivery_uses_real_ntcp2_link_after_ssu2_owner_stops() {
        use i2pr_crypto::{RouterIdentityBundle, X25519PrivateKey};
        use i2pr_runtime::{Ntcp2ResponderIdentity, Ntcp2RuntimeConfig, Ntcp2RuntimeService};
        use i2pr_storage::{IdentityStore, Ntcp2TransportIdentityStore};
        use std::net::IpAddr;

        let ssu2_config = crate::config::Config::parse(
            "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\n",
        )
        .expect("controlled config")
        .ssu2;
        let bundle_a = RouterIdentityBundle::generate(&mut OsRng).expect("identity A");
        let bundle_b = RouterIdentityBundle::generate(&mut OsRng).expect("identity B");
        let hash_a = *bundle_a.identity().hash().expect("hash A").as_bytes();
        let hash_b = *bundle_b.identity().hash().expect("hash B").as_bytes();
        let temp = tempfile::tempdir().expect("temporary identity root");
        let data_root = temp.path().join("router-data");
        IdentityStore::prepare_directory(&data_root).expect("prepare identity root");
        let data_dir_a = data_root.join("a");
        let data_dir_b = data_root.join("b");
        let ntcp_a = Ntcp2TransportIdentityStore::in_data_dir(&data_dir_a)
            .load_or_generate(hash_a, &mut OsRng)
            .expect("NTCP2 material A");
        let ntcp_b = Ntcp2TransportIdentityStore::in_data_dir(&data_dir_b)
            .load_or_generate(hash_b, &mut OsRng)
            .expect("NTCP2 material B");
        let ntcp_runtime_a =
            Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).expect("NTCP2 runtime A");
        let ntcp_runtime_b =
            Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).expect("NTCP2 runtime B");
        let token_ntcp_a = CancellationToken::new();
        let token_ntcp_b = CancellationToken::new();
        let scope_ntcp_a = ntcp_runtime_a.child_scope(&token_ntcp_a);
        let scope_ntcp_b = ntcp_runtime_b.child_scope(&token_ntcp_b);
        let mut listener = ntcp_runtime_b
            .listen("127.0.0.1:0".parse().expect("loopback bind"), &scope_ntcp_b)
            .await
            .expect("NTCP2 listener");
        let endpoint_b = listener.local_addr();
        let router_info_a = generate_controlled_ntcp2_router_info(
            &bundle_a,
            IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            44_001,
            2,
            &ntcp_a,
        )
        .expect("signed RouterInfo A");
        let router_info_b = generate_controlled_ntcp2_router_info(
            &bundle_b,
            endpoint_b.ip(),
            endpoint_b.port(),
            2,
            &ntcp_b,
        )
        .expect("signed RouterInfo B");
        let parsed_router_info_b =
            i2pr_proto::RouterInfo::decode(&router_info_b, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
                .expect("decode signed RouterInfo B");
        let responder_hash = bundle_b.identity().hash().expect("responder hash");
        let responder_static = *ntcp_b.transport().key().secret_bytes();
        let responder_iv = *ntcp_b.transport().iv();
        let network_id = 2_u8;
        let accept = async {
            let inbound = listener.next().await.expect("accepted NTCP2 stream");
            let (inbound, handshake) = ntcp_runtime_b
                .authenticate_inbound(
                    inbound,
                    Ntcp2ResponderIdentity::new(
                        &responder_static,
                        *responder_hash.as_bytes(),
                        responder_iv,
                        network_id,
                        &router_info_b,
                    ),
                    &token_ntcp_b,
                )
                .await
                .expect("authenticate NTCP2 initiator");
            ntcp_runtime_b
                .promote_authenticated_inbound(&scope_ntcp_b, inbound, handshake, 92)
                .expect("promote NTCP2 inbound")
        };
        let connect = ntcp_runtime_a.dial_authenticated_loopback_peer(
            &scope_ntcp_a,
            &parsed_router_info_b,
            hash_b,
            X25519PrivateKey::from_bytes(*ntcp_a.transport().key().secret_bytes()),
            &router_info_a,
            network_id,
            91,
            &token_ntcp_a,
        );
        let (outbound, inbound) = tokio::join!(connect, accept);
        let outbound = outbound.expect("authenticated NTCP2 outbound link");

        let ssu_identity_a =
            generate_controlled_identity(&bundle_a, "127.0.0.1", 44_011).expect("SSU2 A");
        let ssu_identity_b =
            generate_controlled_identity(&bundle_b, "127.0.0.1", 44_012).expect("SSU2 B");
        let ssu_static_b = X25519PrivateKey::from_bytes(ssu_identity_b.static_secret_bytes);
        let ssu_public_b =
            Ssu2PublicKey::new(ssu_static_b.public_bytes()).expect("SSU2 static public key");
        let ssu_intro_b = ssu_identity_b.intro_key;
        let ssu_service_a =
            Ssu2DaemonService::new(&ssu2_config, ssu_identity_a).expect("SSU2 service A");
        let ssu_service_b =
            Ssu2DaemonService::new(&ssu2_config, ssu_identity_b).expect("SSU2 service B");
        let token_ssu_a = CancellationToken::new();
        let token_ssu_b = CancellationToken::new();
        let scope_ssu_a = i2pr_runtime::ChildScope::for_test(
            &token_ssu_a,
            i2pr_runtime::ChildFailurePolicy::FailParent,
        );
        let scope_ssu_b = i2pr_runtime::ChildScope::for_test(
            &token_ssu_b,
            i2pr_runtime::ChildFailurePolicy::FailParent,
        );
        let handle_a = ssu_service_a
            .start(
                &scope_ssu_a,
                &crate::config::Ssu2Config {
                    port: 0,
                    ..ssu2_config.clone()
                },
            )
            .await
            .expect("bind SSU2 A");
        let mut handle_b = ssu_service_b
            .start(
                &scope_ssu_b,
                &crate::config::Ssu2Config {
                    port: 0,
                    ..ssu2_config.clone()
                },
            )
            .await
            .expect("bind SSU2 B");
        let peer_b = PeerId::from_hash(Hash::from_bytes(hash_b));
        let peer_a = PeerId::from_hash(Hash::from_bytes(hash_a));
        let target = i2pr_runtime::Ssu2DialTarget::new(
            peer_b,
            Hash::from_bytes(hash_b),
            handle_b.local_v4().expect("SSU2 B endpoint"),
            ssu_public_b,
            ssu_intro_b,
        )
        .expect("validated SSU2 target");
        handle_a
            .dial(target, Duration::from_secs(5), &token_ssu_a)
            .await
            .expect("SSU2 session establishes");

        let registry = Ntcp2RouterDeliveryRegistry::default();
        let link_id = LinkId::new(91).expect("NTCP2 generation");
        let (sender, mut receiver) = tokio::sync::mpsc::channel(2);
        assert!(registry.register(peer_b, link_id, sender.clone()));
        let delivery = handle_a.delivery().clone();
        assert!(delivery.attach_ntcp2_registry(registry.clone()));
        let cancellation = CancellationToken::new();
        let send = |message_id| {
            RouterDeliveryRequest::new(
                peer_b,
                delivery_status_short(message_id, (NOW_MS / 1000) as u32 + 60),
                Duration::from_secs(2),
            )
            .expect("bounded delivery")
        };

        let (outcome, selected) = delivery.deliver_with_transport(send(0x461_1001), &cancellation);
        assert_eq!(outcome, RouterDeliveryOutcome::Accepted);
        assert!(matches!(selected, Some(RouterDeliveryTransport::Ntcp2(_))));
        let ntcp_bytes = receiver
            .recv()
            .await
            .expect("NTCP2 queue accepts when both families exist")
            .bytes;
        assert_eq!(ntcp_bytes, send(0x461_1001).message.as_bytes());
        assert!(
            tokio::time::timeout(Duration::from_millis(200), handle_b.next_inbound())
                .await
                .is_err(),
            "SSU2 must not receive while NTCP2 is selected"
        );
        registry.remove(peer_b, link_id);
        outbound.close();
        inbound.close();
        let (outcome, selected) = delivery.deliver_with_transport(send(0x461_1002), &cancellation);
        assert_eq!(outcome, RouterDeliveryOutcome::Accepted);
        assert!(matches!(selected, Some(RouterDeliveryTransport::Ssu2(_))));
        let ssu_inbound_after_ntcp2_loss =
            tokio::time::timeout(Duration::from_secs(5), handle_b.next_inbound())
                .await
                .expect("SSU2 receive deadline after NTCP2 loss")
                .expect("SSU2 I2NP after NTCP2 loss");
        assert_eq!(ssu_inbound_after_ntcp2_loss.peer, peer_a);

        let reconnect_accept = async {
            let inbound = listener
                .next()
                .await
                .expect("accepted replacement NTCP2 stream");
            let (inbound, handshake) = ntcp_runtime_b
                .authenticate_inbound(
                    inbound,
                    Ntcp2ResponderIdentity::new(
                        &responder_static,
                        *responder_hash.as_bytes(),
                        responder_iv,
                        network_id,
                        &router_info_b,
                    ),
                    &token_ntcp_b,
                )
                .await
                .expect("authenticate replacement NTCP2 initiator");
            ntcp_runtime_b
                .promote_authenticated_inbound(&scope_ntcp_b, inbound, handshake, 94)
                .expect("promote replacement NTCP2 inbound")
        };
        let reconnect = ntcp_runtime_a.dial_authenticated_loopback_peer(
            &scope_ntcp_a,
            &parsed_router_info_b,
            hash_b,
            X25519PrivateKey::from_bytes(*ntcp_a.transport().key().secret_bytes()),
            &router_info_a,
            network_id,
            93,
            &token_ntcp_a,
        );
        let (outbound_replacement, inbound_replacement) = tokio::join!(reconnect, reconnect_accept);
        let outbound_replacement =
            outbound_replacement.expect("replacement authenticated NTCP2 outbound link");
        let mut inbound_replacement = inbound_replacement;
        let replacement_link_id = LinkId::new(93).expect("replacement link generation");
        let (replacement_sender, mut replacement_receiver) = tokio::sync::mpsc::channel(2);
        assert!(registry.register(peer_b, replacement_link_id, replacement_sender));

        handle_a.shutdown();
        scope_ssu_a.shutdown().await;
        assert_eq!(
            delivery.deliver_with_transport(send(0x461_1003), &cancellation),
            (
                RouterDeliveryOutcome::Accepted,
                Some(RouterDeliveryTransport::Ntcp2(replacement_link_id))
            ),
            "the replacement NTCP2 route survives SSU2 owner shutdown"
        );
        let bytes = replacement_receiver
            .recv()
            .await
            .expect("replacement NTCP2 route queue")
            .bytes;
        outbound_replacement
            .send_i2np_message(bytes, Duration::from_secs(2), &cancellation)
            .await
            .expect("send over replacement authenticated NTCP2 link");
        let ntcp_inbound = tokio::time::timeout(
            Duration::from_secs(5),
            inbound_replacement.recv_i2np_messages(&token_ntcp_b),
        )
        .await
        .expect("NTCP2 receive deadline")
        .expect("NTCP2 receive succeeds")
        .expect("NTCP2 I2NP frame");
        assert_eq!(
            ntcp_inbound,
            vec![send(0x461_1003).message.as_bytes().to_vec()]
        );
        assert_eq!(ssu_inbound_after_ntcp2_loss.peer, peer_a);

        outbound_replacement.close();
        inbound_replacement.close();
        handle_b.shutdown();
        scope_ssu_b.shutdown().await;
        token_ntcp_a.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        token_ntcp_b.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        scope_ntcp_a.shutdown().await;
        scope_ntcp_b.shutdown().await;
        token_ssu_a.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        token_ssu_b.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
    }

    async fn deliver_inner_ssu2_session_pair() -> (
        crate::router_i2np::Ssu2DaemonHandle,
        crate::router_i2np::Ssu2DaemonHandle,
        PeerId,
        CancellationToken,
        CancellationToken,
        ChildScope,
        ChildScope,
    ) {
        let text = "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\n";
        let config = crate::config::Config::parse(text)
            .expect("controlled config")
            .ssu2;
        let bundle_a = RouterIdentityBundle::generate(&mut OsRng).expect("identity A");
        let bundle_b = RouterIdentityBundle::generate(&mut OsRng).expect("identity B");
        let identity_a =
            generate_controlled_identity(&bundle_a, "127.0.0.1", 44_021).expect("SSU2 identity A");
        let identity_b =
            generate_controlled_identity(&bundle_b, "127.0.0.1", 44_022).expect("SSU2 identity B");
        let peer_b = PeerId::from_hash(identity_b.router_hash);
        let router_hash_b = identity_b.router_hash;
        let static_secret_b =
            i2pr_crypto::X25519PrivateKey::from_bytes(identity_b.static_secret_bytes);
        let static_public_b = i2pr_runtime::Ssu2PublicKey::new(static_secret_b.public_bytes())
            .expect("SSU2 static public key");
        let intro_b = identity_b.intro_key;
        let token_a = CancellationToken::new();
        let token_b = CancellationToken::new();
        let scope_a = ChildScope::for_test(&token_a, i2pr_runtime::ChildFailurePolicy::FailParent);
        let scope_b = ChildScope::for_test(&token_b, i2pr_runtime::ChildFailurePolicy::FailParent);
        let service_a = Ssu2DaemonService::new(&config, identity_a).expect("service A");
        let service_b = Ssu2DaemonService::new(&config, identity_b).expect("service B");
        let handle_a = service_a
            .start(
                &scope_a,
                &crate::config::Ssu2Config {
                    port: 0,
                    ..config.clone()
                },
            )
            .await
            .expect("bind A");
        let handle_b = service_b
            .start(
                &scope_b,
                &crate::config::Ssu2Config {
                    port: 0,
                    ..config.clone()
                },
            )
            .await
            .expect("bind B");
        let target = i2pr_runtime::Ssu2DialTarget::new(
            peer_b,
            router_hash_b,
            handle_b.local_v4().expect("B bind"),
            static_public_b,
            intro_b,
        )
        .expect("validated loopback target");
        handle_a
            .dial(target, Duration::from_secs(5), &token_a)
            .await
            .expect("SSU2 session establishes");
        (
            handle_a, handle_b, peer_b, token_a, token_b, scope_a, scope_b,
        )
    }

    #[tokio::test]
    async fn deliver_inner_ssu2_only_profile_uses_ssu2_without_ntcp2_queue_traffic() {
        let (handle_a, mut handle_b, peer_b, _token_a, _token_b, _scope_a, _scope_b) =
            deliver_inner_ssu2_session_pair().await;
        let registry = Ntcp2RouterDeliveryRegistry::default();
        let (_ntcp2_sender, mut ntcp2_receiver) =
            tokio::sync::mpsc::channel::<Ntcp2RouterDeliveryMessage>(2);
        let delivery = handle_a.delivery().clone();
        assert!(delivery.attach_ntcp2_registry(registry));
        delivery.note_participant_profile(peer_b, ParticipantTransportProfile::Ssu2Only);
        let cancellation = CancellationToken::new();
        let bytes = delivery_status_short(0x461_2001, (NOW_MS / 1000) as u32 + 60);
        let request =
            RouterDeliveryRequest::new(peer_b, bytes.clone(), Duration::from_secs(2)).expect("req");
        let (outcome, selected) = delivery.deliver_with_transport(request, &cancellation);
        assert_eq!(outcome, RouterDeliveryOutcome::Accepted);
        assert!(matches!(selected, Some(RouterDeliveryTransport::Ssu2(_))));
        assert!(ntcp2_receiver.try_recv().is_err());
        let inbound = tokio::time::timeout(Duration::from_secs(5), handle_b.next_inbound())
            .await
            .expect("SSU2 inbound deadline")
            .expect("SSU2 inbound message");
        assert_eq!(inbound.bytes, bytes);
        handle_a.shutdown();
        handle_b.shutdown();
    }

    #[tokio::test]
    async fn deliver_inner_ntcp2_qualified_waits_and_requests_dial_without_ssu2_send() {
        let (handle_a, mut handle_b, peer_b, _token_a, _token_b, _scope_a, _scope_b) =
            deliver_inner_ssu2_session_pair().await;
        let registry = Ntcp2RouterDeliveryRegistry::default();
        let (dial_sender, mut dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let delivery = handle_a.delivery().clone();
        assert!(delivery.attach_ntcp2_registry(registry));
        delivery.note_participant_profile(
            peer_b,
            ParticipantTransportProfile::Ntcp2Qualified { ssu2: true },
        );
        let cancellation = CancellationToken::new();
        let request = RouterDeliveryRequest::new(
            peer_b,
            delivery_status_short(0x461_2002, (NOW_MS / 1000) as u32 + 60),
            Duration::from_secs(2),
        )
        .expect("req");
        assert_eq!(
            delivery.deliver_with_transport(request, &cancellation),
            (RouterDeliveryOutcome::NoActiveSession, None)
        );
        assert_eq!(dial_receiver.recv().await, Some(peer_b));
        assert!(
            tokio::time::timeout(Duration::from_millis(200), handle_b.next_inbound())
                .await
                .is_err()
        );
        handle_a.shutdown();
        handle_b.shutdown();
    }

    #[tokio::test]
    async fn deliver_ntcp2_only_requests_dial_and_never_uses_ssu2() {
        let (handle_a, mut handle_b, peer_b, _token_a, _token_b, _scope_a, _scope_b) =
            deliver_inner_ssu2_session_pair().await;
        let registry = Ntcp2RouterDeliveryRegistry::default();
        let (dial_sender, mut dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let delivery = handle_a.delivery().clone();
        assert!(delivery.attach_ntcp2_registry(registry.clone()));
        let cancellation = CancellationToken::new();
        let request = RouterDeliveryRequest::new(
            peer_b,
            delivery_status_short(0x461_2101, (NOW_MS / 1000) as u32 + 60),
            Duration::from_secs(2),
        )
        .expect("req");
        let (outcome, transport, ticket) =
            delivery.deliver_ntcp2_only_with_ticket(request, &cancellation);
        assert_eq!(outcome, RouterDeliveryOutcome::NoActiveSession);
        assert!(transport.is_none());
        assert!(ticket.is_none());
        assert_eq!(dial_receiver.recv().await, Some(peer_b));
        assert!(
            tokio::time::timeout(Duration::from_millis(200), handle_b.next_inbound())
                .await
                .is_err(),
            "SSU2 session must not receive while only NTCP2 delivery is permitted"
        );

        let link_id = LinkId::new(97).expect("NTCP2 generation");
        let (sender, mut receiver) = tokio::sync::mpsc::channel(2);
        assert!(registry.register(peer_b, link_id, sender));
        let bytes = delivery_status_short(0x461_2102, (NOW_MS / 1000) as u32 + 60);
        let request =
            RouterDeliveryRequest::new(peer_b, bytes.clone(), Duration::from_secs(2)).expect("req");
        let (outcome, transport, ticket) =
            delivery.deliver_ntcp2_only_with_ticket(request, &cancellation);
        assert_eq!(outcome, RouterDeliveryOutcome::Accepted);
        assert!(matches!(transport, Some(RouterDeliveryTransport::Ntcp2(_))));
        assert!(ticket.is_some());
        let queued = receiver.recv().await.expect("queued NTCP2 message");
        assert_eq!(queued.bytes, bytes);
        assert!(
            tokio::time::timeout(Duration::from_millis(200), handle_b.next_inbound())
                .await
                .is_err()
        );
        handle_a.shutdown();
        handle_b.shutdown();
    }

    #[tokio::test]
    async fn deliver_inner_after_ntcp2_dial_failed_dual_peer_uses_ssu2() {
        let (handle_a, mut handle_b, peer_b, _token_a, _token_b, _scope_a, _scope_b) =
            deliver_inner_ssu2_session_pair().await;
        let registry = Ntcp2RouterDeliveryRegistry::default();
        let delivery = handle_a.delivery().clone();
        assert!(delivery.attach_ntcp2_registry(registry));
        delivery.note_participant_profile(
            peer_b,
            ParticipantTransportProfile::Ntcp2Qualified { ssu2: true },
        );
        delivery.note_ntcp2_dial_failed(peer_b);
        let cancellation = CancellationToken::new();
        let bytes = delivery_status_short(0x461_2003, (NOW_MS / 1000) as u32 + 60);
        let request =
            RouterDeliveryRequest::new(peer_b, bytes.clone(), Duration::from_secs(2)).expect("req");
        let (outcome, selected) = delivery.deliver_with_transport(request, &cancellation);
        assert_eq!(outcome, RouterDeliveryOutcome::Accepted);
        assert!(matches!(selected, Some(RouterDeliveryTransport::Ssu2(_))));
        let inbound = tokio::time::timeout(Duration::from_secs(5), handle_b.next_inbound())
            .await
            .expect("SSU2 inbound deadline")
            .expect("SSU2 inbound message");
        assert_eq!(inbound.bytes, bytes);
        handle_a.shutdown();
        handle_b.shutdown();
    }

    #[tokio::test]
    async fn deliver_inner_pending_ntcp2_dial_second_message_skips_ssu2() {
        let (handle_a, mut handle_b, peer_b, _token_a, _token_b, _scope_a, _scope_b) =
            deliver_inner_ssu2_session_pair().await;
        let registry = Ntcp2RouterDeliveryRegistry::default();
        let (dial_sender, mut dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let delivery = handle_a.delivery().clone();
        assert!(delivery.attach_ntcp2_registry(registry));
        delivery.note_participant_profile(
            peer_b,
            ParticipantTransportProfile::Ntcp2Qualified { ssu2: true },
        );
        let cancellation = CancellationToken::new();
        let send = || {
            RouterDeliveryRequest::new(
                peer_b,
                delivery_status_short(0x461_2004, (NOW_MS / 1000) as u32 + 60),
                Duration::from_secs(2),
            )
            .expect("req")
        };
        assert_eq!(
            delivery.deliver_with_transport(send(), &cancellation),
            (RouterDeliveryOutcome::NoActiveSession, None)
        );
        assert_eq!(dial_receiver.recv().await, Some(peer_b));
        assert_eq!(
            delivery.deliver_with_transport(send(), &cancellation),
            (RouterDeliveryOutcome::NoActiveSession, None)
        );
        assert!(dial_receiver.try_recv().is_err());
        assert!(
            tokio::time::timeout(Duration::from_millis(200), handle_b.next_inbound())
                .await
                .is_err()
        );
        handle_a.shutdown();
        handle_b.shutdown();
    }

    fn inbound_with(bytes: Vec<u8>) -> i2pr_runtime::Ssu2InboundI2np {
        let (peer, link_id) = test_peer();
        i2pr_runtime::Ssu2InboundI2np {
            link_id,
            peer,
            bytes,
        }
    }

    fn delivery_status_short(message_id: u32, expiration_secs: u32) -> Vec<u8> {
        let body = I2npBody::DeliveryStatus(DeliveryStatusMessage::new(
            0x51A4_2001,
            Date::from_millis(NOW_MS),
        ));
        I2npMessage::new_short_transport(message_id, expiration_secs, body)
            .expect("message")
            .encode_short_transport_to_vec(MAX_ROUTER_I2NP_BYTES)
            .expect("encode")
    }

    fn delivery_status_standard(message_id: u32, expiration_ms: u64) -> Vec<u8> {
        let body = I2npBody::DeliveryStatus(DeliveryStatusMessage::new(
            0x51A4_2001,
            Date::from_millis(NOW_MS),
        ));
        I2npMessage::new_standard(message_id, Date::from_millis(expiration_ms), body)
            .expect("message")
            .encode_standard_to_vec(MAX_ROUTER_I2NP_BYTES)
            .expect("encode")
    }

    fn now_secs() -> u64 {
        NOW_MS / 1000
    }

    #[test]
    fn dispatcher_classifies_standard_vs_short_delivery_status() {
        let short_exp = now_secs() as u32 + 60;
        let short_bytes = delivery_status_short(0xA1, short_exp);
        let outcome =
            dispatch_router_i2np(&inbound_with(short_bytes), NOW_MS).expect("short dispatches");
        assert!(matches!(
            outcome,
            RouterI2npOutcome::RouterControl {
                kind: RouterI2npKind::DeliveryStatus,
                header: RouterI2npHeaderKind::ShortTransport,
                ..
            }
        ));

        let standard_bytes = delivery_status_standard(0xA2, NOW_MS + 60_000);
        let outcome = dispatch_router_i2np(&inbound_with(standard_bytes), NOW_MS)
            .expect("standard dispatches");
        assert!(matches!(
            outcome,
            RouterI2npOutcome::RouterControl {
                kind: RouterI2npKind::DatabaseStore | RouterI2npKind::DeliveryStatus,
                header: RouterI2npHeaderKind::Standard,
                ..
            }
        ));
        assert!(matches!(
            outcome,
            RouterI2npOutcome::RouterControl {
                kind: RouterI2npKind::DeliveryStatus,
                ..
            }
        ));
    }

    #[test]
    fn dispatcher_preserves_authenticated_peer_identity() {
        let short_exp = now_secs() as u32 + 60;
        let bytes = delivery_status_short(0xB1, short_exp);
        let (peer, link) = test_peer();
        let outcome = dispatch_router_i2np(&inbound_with(bytes), NOW_MS).expect("dispatch");
        assert_eq!(outcome.peer(), peer);
        assert_eq!(outcome.link_id(), link);
    }

    #[test]
    fn dispatcher_rejects_expired_and_far_future() {
        // Expired: standard expiration at now.
        let expired = delivery_status_standard(0xC1, NOW_MS);
        assert_eq!(
            dispatch_router_i2np(&inbound_with(expired), NOW_MS),
            Err(RouterI2npError::Expired)
        );
        // Far future: standard expiration beyond the horizon.
        let far = delivery_status_standard(0xC2, NOW_MS + MAX_ROUTER_I2NP_FUTURE_MS + 1000);
        assert_eq!(
            dispatch_router_i2np(&inbound_with(far), NOW_MS),
            Err(RouterI2npError::FarFuture)
        );
        // Expired short-transport (seconds in the past).
        let past_secs = now_secs() as u32 - 10;
        let past = delivery_status_short(0xC3, past_secs);
        assert_eq!(
            dispatch_router_i2np(&inbound_with(past), NOW_MS),
            Err(RouterI2npError::Expired)
        );
    }

    #[test]
    fn dispatcher_rejects_oversized_and_empty() {
        assert_eq!(
            dispatch_router_i2np(&inbound_with(Vec::new()), NOW_MS),
            Err(RouterI2npError::Empty)
        );
        let oversized = vec![0x0A; MAX_ROUTER_I2NP_BYTES + 1];
        assert!(matches!(
            dispatch_router_i2np(&inbound_with(oversized), NOW_MS),
            Err(RouterI2npError::TooLarge { .. })
        ));
    }

    #[test]
    fn dispatcher_reports_unknown_and_unsupported_boundedly() {
        // Unknown type byte 99 never enters a decoder.
        let unknown = vec![99, 0, 1, 2, 3];
        let outcome =
            dispatch_router_i2np(&inbound_with(unknown.clone()), NOW_MS).expect("unsupported");
        assert!(matches!(
            outcome,
            RouterI2npOutcome::Unsupported { type_byte: 99, .. }
        ));
        assert_eq!(outcome.encoded_len(), unknown.len());

        // Known-but-unsupported Garlic body returns Unsupported, never an error.
        let garlic = I2npBody::Garlic(OpaqueMessageBody {
            payload: i2pr_proto::DeferredPayload::new(vec![1, 2, 3], 1024).expect("payload"),
        });
        let message = I2npMessage::new_standard(0xD1, Date::from_millis(NOW_MS + 60_000), garlic)
            .expect("garlic message");
        let bytes = message
            .encode_standard_to_vec(MAX_ROUTER_I2NP_BYTES)
            .expect("encode garlic");
        let outcome = dispatch_router_i2np(&inbound_with(bytes), NOW_MS).expect("garlic");
        assert!(matches!(
            outcome,
            RouterI2npOutcome::Unsupported { type_byte: 11, .. }
        ));
    }

    #[test]
    fn dispatcher_routes_database_store_and_tunnel_data() {
        // DatabaseStore control hook (short-transport, small RouterInfo-shaped payload is
        // unnecessary here: use a Deferred empty RouterInfo payload via the codec).
        let gzip: Vec<u8> = vec![0x1F, 0x8B, 0x08, 0x00, 0, 0, 0, 0, 0, 0xFF, 3, 0];
        let payload = DeferredPayload::new(gzip, usize::from(u16::MAX)).expect("deferred payload");
        let store = DatabaseStoreMessage {
            key: Hash::from_bytes([0x22; 32]),
            reply_token: 0,
            reply_tunnel_id: None,
            reply_gateway: None,
            data: DatabaseStoreData::RouterInfoCompressed(payload),
        };
        let body = I2npBody::DatabaseStore(Box::new(store));
        let short_exp = now_secs() as u32 + 60;
        let message = I2npMessage::new_short_transport(0xE1, short_exp, body).expect("store");
        let bytes = message
            .encode_short_transport_to_vec(MAX_ROUTER_I2NP_BYTES)
            .expect("encode store");
        let outcome = dispatch_router_i2np(&inbound_with(bytes), NOW_MS).expect("store");
        assert!(matches!(
            outcome,
            RouterI2npOutcome::RouterControl {
                kind: RouterI2npKind::DatabaseStore,
                ..
            }
        ));

        // TunnelData hook preserves the tunnel id.
        let cell = i2pr_proto::TunnelDataMessage {
            tunnel_id: 0x1234_5678,
            data: [0xAB; 1024],
        };
        let body = I2npBody::TunnelData(Box::new(cell));
        let message = I2npMessage::new_standard(0xE2, Date::from_millis(NOW_MS + 60_000), body)
            .expect("tunnel data");
        let bytes = message
            .encode_standard_to_vec(MAX_ROUTER_I2NP_BYTES)
            .expect("encode cell");
        let outcome = dispatch_router_i2np(&inbound_with(bytes), NOW_MS).expect("cell");
        assert!(matches!(
            outcome,
            RouterI2npOutcome::TunnelData {
                tunnel_id: 0x1234_5678,
                ..
            }
        ));
    }

    #[test]
    fn garlic_handoff_carries_bounded_opaque() {
        // A Garlic message keeps the Unsupported outcome but the
        // transit handoff carries the bounded opaque payload so
        // the service can attempt a router-garlic unwrap.
        let garlic = I2npBody::Garlic(OpaqueMessageBody {
            payload: DeferredPayload::new(vec![0xCC_u8; 64], MAX_ROUTER_I2NP_BYTES)
                .expect("payload"),
        });
        let message = I2npMessage::new_standard(0xD2, Date::from_millis(NOW_MS + 60_000), garlic)
            .expect("garlic message");
        let bytes = message
            .encode_standard_to_vec(MAX_ROUTER_I2NP_BYTES)
            .expect("encode garlic");
        let inbound = inbound_with(bytes);
        let (outcome, bodies) =
            dispatch_router_i2np_with_transit_bodies(&inbound, NOW_MS).expect("handoff");
        assert!(matches!(outcome, RouterI2npOutcome::Unsupported { .. }));
        assert_eq!(
            bodies.garlic_opaque,
            Some(vec![0xCC_u8; 64]),
            "garlic opaque must travel the handoff verbatim"
        );
        assert!(bodies.short_build_body.is_none());
    }

    #[test]
    fn delivery_request_validates_bounds() {
        let peer = PeerId::from_hash(Hash::from_bytes([0x33; 32]));
        assert!(matches!(
            RouterDeliveryRequest::new(peer, vec![1, 2, 3], Duration::from_secs(0)),
            Err(RouterDeliveryError::ZeroTimeout)
        ));
        assert!(matches!(
            RouterDeliveryRequest::new(
                peer,
                vec![1, 2, 3],
                MAX_ROUTER_DELIVERY_TIMEOUT + Duration::from_secs(1)
            ),
            Err(RouterDeliveryError::TimeoutTooLong)
        ));
        assert!(matches!(
            RouterDeliveryRequest::new(peer, Vec::new(), Duration::from_secs(1)),
            Err(RouterDeliveryError::MessageTooLarge)
        ));
        let oversized = vec![0_u8; MAX_I2NP_MESSAGE_BYTES + 1];
        assert!(matches!(
            RouterDeliveryRequest::new(peer, oversized, Duration::from_secs(1)),
            Err(RouterDeliveryError::MessageTooLarge)
        ));
    }

    #[test]
    fn runtime_config_mapping_preserves_daemon_ceilings() {
        let text = "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\n";
        let config = crate::config::Config::parse(text).expect("strict profile");
        let runtime = ssu2_runtime_config_from(&config.ssu2).expect("mapping");
        assert_eq!(
            runtime.limits.max_pending_handshakes,
            config.ssu2.max_pending_handshakes
        );
        assert_eq!(
            runtime.limits.max_active_sessions,
            config.ssu2.max_active_sessions
        );
        assert_eq!(
            runtime.limits.max_outbound_datagrams,
            config.ssu2.max_datagram_queue_items
        );
        assert_eq!(runtime.deadlines.handshake, config.ssu2.handshake_timeout);
        assert!(runtime.deadlines.dial >= runtime.deadlines.handshake);
        runtime.validate().expect("runtime validates");
    }

    #[test]
    fn socket_config_rejects_disabled_and_broad_profiles() {
        let text = "schema_version = 1\n[router]\ndata_dir = \"./state\"\n";
        let config = crate::config::Config::parse(text).expect("defaults");
        assert!(matches!(
            ssu2_socket_config_from(&config.ssu2),
            Err(Ssu2ServiceError::ControlledProfile(_))
        ));
        let text = "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\nbind_ipv4 = \"\"\nbind_ipv6 = \"::1\"\n";
        let config = crate::config::Config::parse(text).expect("ipv6 profile");
        let sockets = ssu2_socket_config_from(&config.ssu2).expect("ipv6 sockets");
        assert!(sockets.ipv4.is_none());
        assert!(sockets.ipv6.is_some());

        let text = "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"192.168.10.25\"\nbind_ipv6 = \"\"\nport = 44123\n";
        let config = crate::config::Config::parse(text).expect("private-LAN profile");
        let sockets = ssu2_socket_config_from(&config.ssu2).expect("private IPv4 socket");
        assert_eq!(
            sockets.ipv4.expect("v4"),
            "192.168.10.25:44123".parse().unwrap()
        );
        assert!(sockets.ipv6.is_none());
    }

    #[test]
    fn socket_config_permits_the_controlled_advertisement_opt_in() {
        // The router may publish **its own** SSU2 address behind
        // an explicit opt-in, and the introducer role is available behind
        // its own. The socket layer's independent gate is the **profile**:
        // the controlled loopback profile may opt in, and the private-LAN
        // profile may not, because the runtime's publication material is
        // refused for any non-loopback bind.
        let mut config = crate::config::Config::parse(
            "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\nbind_ipv4 = \"\"\nbind_ipv6 = \"::1\"\nintroducer_service = true\n",
        )
        .expect("introducer profile")
        .ssu2;
        assert!(config.introducer_service);
        assert!(!config.advertise);
        // The controlled loopback profile may opt in.
        config.advertise = true;
        assert!(ssu2_socket_config_from(&config).is_ok());
        // The private-LAN profile may not.
        let mut private = config.clone();
        private.qualification_profile = crate::config::Ssu2QualificationProfile::PrivateLan;
        private.bind_ipv4 = Some("192.168.10.25".parse().unwrap());
        private.bind_ipv6 = None;
        private.port = 44123;
        let Err(Ssu2ServiceError::ControlledProfile(reason)) = ssu2_socket_config_from(&private)
        else {
            panic!("the private-LAN profile must never publish an SSU2 address");
        };
        assert!(
            reason.contains("publish"),
            "the refusal must name the publication it forbids: {reason}"
        );
    }

    #[test]
    fn controlled_identity_rejects_non_loopback_and_zero_port() {
        use i2pr_crypto::RouterIdentityBundle;
        use rand_core::OsRng;
        let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
        assert!(generate_controlled_identity(&bundle, "192.0.2.1", 44001).is_err());
        assert!(generate_controlled_identity(&bundle, "192.168.182.143", 17654).is_err());
        assert!(generate_controlled_identity(&bundle, "127.0.0.1", 0).is_err());
        let material =
            generate_controlled_identity(&bundle, "127.0.0.1", 44001).expect("controlled");
        assert!(!material.router_info.is_empty());
        let router_hash = *bundle.identity().hash().expect("router hash").as_bytes();
        let transport = Ssu2TransportIdentityMaterial::generate(router_hash, &mut OsRng)
            .expect("transport keys");
        let params = OperatorBindSessionParams {
            external_ipv4: None,
            declared_external_suppressed: false,
            capabilities: Ssu2LiveCapabilities::NONE,
        };
        assert!(
            generate_operator_bind_identity_with_keys(
                &bundle,
                "192.168.182.143",
                17654,
                &transport,
                params
            )
            .is_ok()
        );
        assert!(
            generate_operator_bind_identity_with_keys(
                &bundle, "0.0.0.0", 17654, &transport, params
            )
            .is_err()
        );
        assert!(
            generate_operator_bind_identity_with_keys(
                &bundle,
                "192.168.182.143",
                0,
                &transport,
                params
            )
            .is_err()
        );
        let external = std::net::Ipv4Addr::new(8, 8, 8, 8);
        let declared = generate_operator_bind_identity_with_keys(
            &bundle,
            "192.168.182.143",
            17_654,
            &transport,
            OperatorBindSessionParams {
                external_ipv4: Some(external),
                declared_external_suppressed: false,
                capabilities: Ssu2LiveCapabilities::NONE,
            },
        )
        .expect("declared external identity");
        let info = i2pr_proto::RouterInfo::decode(
            &declared.router_info,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode");
        let address = info
            .addresses()
            .iter()
            .find(|entry| entry.transport_style() == "SSU2")
            .expect("ssu2");
        assert_eq!(address.options().get("host"), Some("8.8.8.8"));
        assert_eq!(
            address.options().get("caps"),
            Some("4"),
            "with no live capability the base carries only the family letter"
        );
        let unpublished = generate_operator_bind_identity_with_keys(
            &bundle,
            "192.168.182.143",
            17_654,
            &transport,
            OperatorBindSessionParams {
                external_ipv4: None,
                declared_external_suppressed: false,
                capabilities: Ssu2LiveCapabilities::NONE,
            },
        )
        .expect("unpublished identity");
        let info = i2pr_proto::RouterInfo::decode(
            &unpublished.router_info,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode unpublished");
        let address = info
            .addresses()
            .iter()
            .find(|entry| entry.transport_style() == "SSU2")
            .expect("ssu2");
        assert_eq!(address.options().get("host"), None);
        assert_eq!(
            address.options().get("caps"),
            Some("4"),
            "the unpublished base emits the bind family alone, never B or C"
        );
    }

    #[test]
    fn operator_bind_caps_follow_live_seam_and_never_manufacture_b_or_c() {
        use rand_core::OsRng;
        let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
        let router_hash = *bundle.identity().hash().expect("hash").as_bytes();
        let transport =
            Ssu2TransportIdentityMaterial::generate(router_hash, &mut OsRng).expect("transport");
        let external = std::net::Ipv4Addr::new(8, 8, 8, 8);
        for (capabilities, published_caps) in [
            (Ssu2LiveCapabilities::NONE, "4"),
            (
                Ssu2LiveCapabilities {
                    peer_test: true,
                    introducer_role: false,
                },
                "4B",
            ),
            (
                Ssu2LiveCapabilities {
                    peer_test: false,
                    introducer_role: true,
                },
                "4C",
            ),
            (
                Ssu2LiveCapabilities {
                    peer_test: true,
                    introducer_role: true,
                },
                "4BC",
            ),
        ] {
            let declared = generate_operator_bind_identity_with_keys(
                &bundle,
                "192.168.182.143",
                17_654,
                &transport,
                OperatorBindSessionParams {
                    external_ipv4: Some(external),
                    declared_external_suppressed: false,
                    capabilities,
                },
            )
            .expect("declared external identity");
            let info = RouterInfo::decode(
                &declared.router_info,
                constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
            )
            .expect("decode declared");
            let address = info
                .addresses()
                .iter()
                .find(|entry| entry.transport_style() == "SSU2")
                .expect("ssu2");
            assert_eq!(address.options().get("host"), Some("8.8.8.8"));
            assert_eq!(address.options().get("caps"), Some(published_caps));
            if !capabilities.peer_test {
                assert!(
                    !address
                        .options()
                        .get("caps")
                        .unwrap_or_default()
                        .contains('B')
                );
            }
            if !capabilities.introducer_role {
                assert!(
                    !address
                        .options()
                        .get("caps")
                        .unwrap_or_default()
                        .contains('C')
                );
            }

            let unpublished = generate_operator_bind_identity_with_keys(
                &bundle,
                "192.168.182.143",
                17_654,
                &transport,
                OperatorBindSessionParams {
                    external_ipv4: None,
                    declared_external_suppressed: false,
                    capabilities,
                },
            )
            .expect("unpublished identity");
            let info = RouterInfo::decode(
                &unpublished.router_info,
                constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
            )
            .expect("decode unpublished");
            let address = info
                .addresses()
                .iter()
                .find(|entry| entry.transport_style() == "SSU2")
                .expect("ssu2");
            assert_eq!(address.options().get("host"), None);
            assert_eq!(
                address.options().get("caps"),
                Some("4"),
                "the unpublished base never manufactures B or C even while both are live"
            );
        }

        let ipv6 = generate_operator_bind_identity_with_keys(
            &bundle,
            "::1",
            17_654,
            &transport,
            OperatorBindSessionParams {
                external_ipv4: None,
                declared_external_suppressed: false,
                capabilities: Ssu2LiveCapabilities {
                    peer_test: true,
                    introducer_role: true,
                },
            },
        )
        .expect("ipv6 unpublished identity");
        let info = RouterInfo::decode(
            &ipv6.router_info,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode ipv6 unpublished");
        let address = info
            .addresses()
            .iter()
            .find(|entry| entry.transport_style() == "SSU2")
            .expect("ssu2");
        assert_eq!(address.options().get("host"), None);
        assert_eq!(
            address.options().get("caps"),
            Some("6"),
            "the unpublished family follows the IPv6 bind"
        );
    }

    #[test]
    fn public_dual_record_composes_truthful_caps_from_live_seam() {
        let (bundle, base, ntcp2_material, external, bind) = live_shaped_public_dual_fixture();
        let base_info = RouterInfo::decode(&base, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .expect("decode base");
        let base_ssu2 = base_info
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "SSU2")
            .expect("base ssu2");
        for (capabilities, expected, role) in [
            (Ssu2LiveCapabilities::NONE, "4", false),
            (
                Ssu2LiveCapabilities {
                    peer_test: true,
                    introducer_role: false,
                },
                "4B",
                false,
            ),
            (
                Ssu2LiveCapabilities {
                    peer_test: false,
                    introducer_role: true,
                },
                "4C",
                true,
            ),
            (
                Ssu2LiveCapabilities {
                    peer_test: true,
                    introducer_role: true,
                },
                "4BC",
                true,
            ),
        ] {
            let ssu2 = qualified_public_dual_ssu2_address(
                base_ssu2,
                PublicDualRecordBranch::Classless,
                capabilities,
            )
            .expect("qualified dual ssu2 address");
            assert_eq!(ssu2.options().get("caps"), Some(expected));
            assert_eq!(ssu2.options().get("host"), Some("8.8.8.8"));
            assert_eq!(ssu2.options().get("mtu"), Some("1280"));
            assert!(ssu2.options().get("caps").unwrap_or_default().len() <= 4);
            assert!(!ssu2.options().get("caps").unwrap_or_default().contains('R'));
            assert!(!ssu2.options().get("caps").unwrap_or_default().contains('f'));
            if role {
                assert!(i2pr_netdb::is_qualified_ssu2_relay_role_address(&ssu2));
                assert!(!i2pr_netdb::is_qualified_ssu2_address(&ssu2));
            } else {
                assert!(i2pr_netdb::is_qualified_ssu2_address(&ssu2));
                assert!(!i2pr_netdb::is_qualified_ssu2_relay_role_address(&ssu2));
            }
        }

        let governor = capacity_governor_for_class_n();
        let installed = install_public_ntcp2_dual_record(
            &bundle,
            &base,
            bind,
            external,
            Ssu2LiveCapabilities {
                peer_test: true,
                introducer_role: true,
            },
            &ntcp2_material,
            NOW_MS,
            Some(&governor),
            50,
            None,
        )
        .expect("classed install with both live");
        assert_eq!(installed.branch, PublicDualRecordBranch::Classed);
        assert_eq!(installed.class, Some(BandwidthClass::N));
        assert!(!installed.reachable);
        let info = RouterInfo::decode(
            &installed.encoded,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode installed");
        let ssu2 = info
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "SSU2")
            .expect("installed ssu2");
        assert_eq!(ssu2.options().get("caps"), Some("4BC"));
        assert!(i2pr_netdb::is_qualified_ssu2_relay_role_address(ssu2));
        assert_eq!(info.options().get("caps"), Some("N"));
        assert!(!info.options().get("caps").unwrap_or_default().contains('R'));

        let stale_key = i2pr_netdb::encode(&[0x11; 32]).expect("static");
        let stale_intro = i2pr_netdb::encode(&[0x22; 32]).expect("intro");
        let stale_base_address = RouterAddress::new(
            10,
            Date::from_millis(NOW_MS),
            "SSU2".to_owned(),
            Mapping::from_entries(vec![
                ("host".to_owned(), external.to_string()),
                ("port".to_owned(), "17654".to_owned()),
                ("v".to_owned(), "2".to_owned()),
                ("caps".to_owned(), "4B".to_owned()),
                ("s".to_owned(), stale_key),
                ("i".to_owned(), stale_intro),
            ])
            .expect("stale options"),
        )
        .expect("stale base address");
        let stale_base = bundle
            .sign_router_info(
                Date::from_millis(NOW_MS),
                vec![stale_base_address],
                Vec::new(),
                controlled_router_options().expect("options"),
            )
            .expect("sign stale base")
            .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .expect("encode stale base");
        let installed = install_public_ntcp2_dual_record(
            &bundle,
            &stale_base,
            bind,
            external,
            Ssu2LiveCapabilities::NONE,
            &ntcp2_material,
            NOW_MS,
            None,
            50,
            None,
        )
        .expect("stale base caps are rebuilt from the seam");
        let info = RouterInfo::decode(
            &installed.encoded,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode rebuilt");
        let ssu2 = info
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "SSU2")
            .expect("rebuilt ssu2");
        assert_eq!(
            ssu2.options().get("caps"),
            Some("4"),
            "a base record's old B must not be grandfathered"
        );
    }

    #[test]
    fn private_lan_identity_still_names_rfc1918_bind() {
        use i2pr_storage::Ssu2TransportIdentityMaterial;
        let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
        let router_hash = *bundle.identity().hash().expect("hash").as_bytes();
        let transport =
            Ssu2TransportIdentityMaterial::generate(router_hash, &mut OsRng).expect("transport");
        let material =
            generate_private_lan_identity_with_keys(&bundle, "192.168.10.25", 44_123, &transport)
                .expect("private lan identity");
        let info = i2pr_proto::RouterInfo::decode(
            &material.router_info,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode");
        let address = info
            .addresses()
            .iter()
            .find(|entry| entry.transport_style() == "SSU2")
            .expect("ssu2");
        assert_eq!(address.options().get("host"), Some("192.168.10.25"));
    }

    #[test]
    fn firewalled_reinstall_drops_declared_external_host() {
        use i2pr_proto::RouterInfo;
        use i2pr_storage::Ssu2TransportIdentityMaterial;
        let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
        let router_hash = *bundle.identity().hash().expect("hash").as_bytes();
        let transport =
            Ssu2TransportIdentityMaterial::generate(router_hash, &mut OsRng).expect("transport");
        let external = std::net::Ipv4Addr::new(8, 8, 8, 8);
        let identity = generate_operator_bind_identity_with_keys(
            &bundle,
            "192.168.182.143",
            17_654,
            &transport,
            OperatorBindSessionParams {
                external_ipv4: Some(external),
                declared_external_suppressed: false,
                capabilities: Ssu2LiveCapabilities::NONE,
            },
        )
        .expect("identity");
        let runtime_config = Ssu2RuntimeConfig {
            external_ipv4: Some(external),
            configured_ssu2_port: 17_654,
            peer_test: true,
            ..Ssu2RuntimeConfig::default()
        };
        let service = Ssu2RuntimeService::new(runtime_config, identity).expect("service");
        service.qualification_override_bound_v4(std::net::SocketAddr::from((
            [192, 168, 182, 143],
            17_654,
        )));
        let now_ms = wall_secs().saturating_mul(1000);
        let ssu2_config = crate::config::Config::parse(
            "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\nbind_ipv4 = \"192.168.182.143\"\nport = 17654\npublic_bind = true\nexternal_ipv4 = \"8.8.8.8\"\n",
        )
        .expect("config")
        .ssu2;
        service
            .install_local_router_info(
                generate_operator_bind_identity_with_keys(
                    &bundle,
                    "192.168.182.143",
                    17_654,
                    &transport,
                    OperatorBindSessionParams {
                        external_ipv4: Some(external),
                        declared_external_suppressed: false,
                        capabilities: Ssu2LiveCapabilities::NONE,
                    },
                )
                .expect("identity")
                .router_info,
                now_ms,
            )
            .expect("initial install");
        service.note_peer_test_outcome(PeerTestOutcome::FirewalledLikely {
            family: i2pr_transport::AddressFamily::Ipv4,
        });
        reinstall_operator_session_router_info_after_declared_host_suppressed(
            &bundle,
            &service,
            &ssu2_config,
            &transport,
            now_ms,
        )
        .expect("reinstall");
        let installed = service.installed_local_router_info().expect("installed");
        let info = RouterInfo::decode(&installed, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .expect("decode");
        let address = info
            .addresses()
            .iter()
            .find(|entry| entry.transport_style() == "SSU2")
            .expect("ssu2");
        assert_eq!(address.options().get("host"), None);
    }

    #[test]
    fn ntcp2_router_info_is_fresh_signed_loopback_and_identity_bound() {
        use i2pr_crypto::RouterIdentityBundle;
        use i2pr_storage::{IdentityStore, Ntcp2TransportIdentityStore};
        use rand_core::OsRng;
        use tempfile::tempdir;

        let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
        let router_hash = *bundle.identity().hash().expect("router hash").as_bytes();
        let directory = tempdir().expect("temporary data directory");
        let data_dir = directory.path().join("router-data");
        IdentityStore::prepare_directory(&data_dir).expect("private directory");
        let store = Ntcp2TransportIdentityStore::in_data_dir(&data_dir);
        let transport = store
            .load_or_generate(router_hash, &mut OsRng)
            .expect("identity-bound transport material");

        let encoded = generate_controlled_ntcp2_router_info(
            &bundle,
            "127.0.0.1".parse().expect("loopback literal"),
            44_321,
            2,
            &transport,
        )
        .expect("signed local NTCP2 RouterInfo");
        let router_info = i2pr_proto::RouterInfo::decode(
            &encoded,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("RouterInfo decodes");
        i2pr_crypto::verify_router_info(&router_info).expect("RouterInfo signature");
        assert_eq!(
            router_info
                .router_identity()
                .hash()
                .expect("signed router hash"),
            bundle.identity().hash().expect("router hash")
        );
        let address = router_info
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "NTCP2")
            .expect("one NTCP2 address");
        assert_eq!(address.options().get("host"), Some("127.0.0.1"));
        assert_eq!(address.options().get("port"), Some("44321"));
        assert_eq!(address.options().get("v"), Some("2"));
        assert_eq!(
            router_info.options().get("netId"),
            Some("2"),
            "controlled address uses the active test network ID"
        );

        assert!(
            generate_controlled_ntcp2_router_info(
                &bundle,
                "0.0.0.0".parse().expect("wildcard"),
                44_321,
                2,
                &transport,
            )
            .is_err()
        );
    }

    #[test]
    fn controlled_dual_transport_router_info_binds_both_live_loopback_keys() {
        use i2pr_crypto::RouterIdentityBundle;
        use i2pr_storage::{
            IdentityStore, Ntcp2TransportIdentityStore, Ssu2TransportIdentityStore,
        };
        use rand_core::OsRng;
        use tempfile::tempdir;

        let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
        let hash = *bundle.identity().hash().expect("router hash").as_bytes();
        let directory = tempdir().expect("temporary data directory");
        let data_dir = directory.path().join("router-data");
        IdentityStore::prepare_directory(&data_dir).expect("private directory");
        let ssu2 = Ssu2TransportIdentityStore::in_data_dir(&data_dir)
            .load_or_generate(hash, &mut OsRng)
            .expect("SSU2 material");
        let ntcp2 = Ntcp2TransportIdentityStore::in_data_dir(&data_dir)
            .load_or_generate(hash, &mut OsRng)
            .expect("NTCP2 material");
        let encoded = generate_controlled_dual_transport_router_info(
            &bundle,
            "127.0.0.1:40123".parse().expect("SSU2 endpoint"),
            &ssu2,
            "127.0.0.1:40124".parse().expect("NTCP2 endpoint"),
            &ntcp2,
            2,
        )
        .expect("dual loopback RouterInfo");
        let info = i2pr_proto::RouterInfo::decode(
            &encoded,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("RouterInfo decodes");
        i2pr_crypto::verify_router_info(&info).expect("signature verifies");
        assert_eq!(info.addresses().len(), 2);
        assert_eq!(info.options().get("caps"), None);
        for (style, expected_port) in [("SSU2", "40123"), ("NTCP2", "40124")] {
            let address = info
                .addresses()
                .iter()
                .find(|address| address.transport_style() == style)
                .unwrap_or_else(|| panic!("missing {style} address"));
            assert_eq!(address.options().get("host"), Some("127.0.0.1"));
            assert_eq!(address.options().get("port"), Some(expected_port));
            assert_eq!(address.options().get("v"), Some("2"));
            assert_eq!(address.options().get("pq"), None);
        }
        for enabled in [false, true] {
            let bytes = generate_controlled_dual_transport_router_info_with_ntcp2_pq(
                &bundle,
                "127.0.0.1:40123".parse().unwrap(),
                &ssu2,
                "127.0.0.1:40124".parse().unwrap(),
                &ntcp2,
                2,
                enabled,
            )
            .expect("controlled opt-in signed RouterInfo");
            let record = i2pr_proto::RouterInfo::decode(
                &bytes,
                constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
            )
            .unwrap();
            i2pr_crypto::verify_router_info(&record).unwrap();
            assert_eq!(record.router_identity().hash().unwrap().as_bytes(), &hash);
            assert_eq!(record.options().get("caps"), None);
            let addresses =
                crate::floodfill::FloodfillServiceState::decode_controlled_dual_addresses(&bytes)
                    .expect("real activation gate accepts loopback record");
            let mut role = i2pr_netdb::FloodfillRoleController::new();
            role.update(i2pr_netdb::FloodfillEligibilitySnapshot {
                controlled_qualification_permit: true,
                qualified_ssu2_address: true,
                direct_reachability: true,
                netdb_ready: true,
                storage_ready: true,
                maintenance_ready: true,
                resource_headroom: true,
                clock_sane: true,
                supervision_healthy: true,
            });
            assert!(role.begin_activation());
            let permit = role.complete_activation().expect("active role");
            let activated = i2pr_netdb::LocalRouterInfoBuilder::new(&bundle)
                .build_controlled_floodfill_with_dual_loopback_addresses(
                    Date::from_millis(wall_secs().saturating_mul(1000)),
                    i2pr_netdb::controlled_router_options().unwrap(),
                    addresses,
                    &permit,
                )
                .expect("signed controlled floodfill record");
            i2pr_crypto::verify_router_info(activated.router_info()).unwrap();
            assert_eq!(activated.router_info().options().get("caps"), Some("f"));
            assert_eq!(activated.router_info().addresses(), record.addresses());
            for address in activated.router_info().addresses() {
                let expected_pq = (enabled && address.transport_style() == "NTCP2").then_some("4");
                assert_eq!(address.options().get("pq"), expected_pq);
            }
        }
        assert!(
            generate_controlled_dual_transport_router_info_with_ntcp2_pq(
                &bundle,
                "127.0.0.1:40123".parse().unwrap(),
                &ssu2,
                "0.0.0.0:40124".parse().unwrap(),
                &ntcp2,
                2,
                true,
            )
            .is_err()
        );
        assert!(
            generate_scoped_dual_transport_router_info_with_policy(
                &bundle,
                "10.0.0.1:40123".parse().unwrap(),
                &ssu2,
                "10.0.0.1:40124".parse().unwrap(),
                &ntcp2,
                2,
                i2pr_runtime::Ntcp2DialScope::PrivateLan,
                true,
            )
            .is_err()
        );
        assert!(
            generate_controlled_dual_transport_router_info(
                &bundle,
                "127.0.0.1:40123".parse().unwrap(),
                &ssu2,
                "0.0.0.0:40124".parse().unwrap(),
                &ntcp2,
                2,
            )
            .is_err()
        );
    }

    #[test]
    fn controlled_identity_uses_router_bound_persistent_transport_keys() {
        use i2pr_crypto::RouterIdentityBundle;
        use rand_core::OsRng;

        let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
        let hash = *bundle.identity().hash().expect("router hash").as_bytes();
        let transport =
            Ssu2TransportIdentityMaterial::generate(hash, &mut OsRng).expect("transport keys");
        let generated =
            generate_controlled_identity_with_keys(&bundle, "127.0.0.1", 44001, &transport)
                .expect("signed controlled identity");
        assert_eq!(
            generated.router_hash,
            bundle.identity().hash().expect("hash")
        );
        assert_eq!(
            generated.static_secret_bytes,
            *transport.static_key().secret_bytes()
        );
        let signed = i2pr_proto::RouterInfo::decode(
            &generated.router_info,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("signed RouterInfo decodes");
        let address = signed
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "SSU2")
            .expect("signed SSU2 address");
        assert_eq!(
            address.options().get("s"),
            Some(i2p_b64_encode(&transport.static_key().public_bytes()).as_str())
        );
        assert_eq!(
            address.options().get("i"),
            Some(i2p_b64_encode(transport.intro_key_bytes()).as_str())
        );
        let wrong_router = RouterIdentityBundle::generate(&mut OsRng).expect("other identity");
        assert!(
            generate_controlled_identity_with_keys(&wrong_router, "127.0.0.1", 44001, &transport,)
                .is_err()
        );
    }

    #[test]
    fn private_lan_identity_is_signed_for_rfc1918_endpoint_only() {
        use i2pr_crypto::RouterIdentityBundle;
        use rand_core::OsRng;

        let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
        let hash = *bundle.identity().hash().expect("router hash").as_bytes();
        let transport =
            Ssu2TransportIdentityMaterial::generate(hash, &mut OsRng).expect("transport keys");
        let generated =
            generate_private_lan_identity_with_keys(&bundle, "192.168.10.25", 44123, &transport)
                .expect("signed private-LAN identity");
        let info = i2pr_proto::RouterInfo::decode(
            &generated.router_info,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("RouterInfo decodes");
        i2pr_crypto::verify_router_info(&info).expect("signature verifies");
        assert_eq!(
            info.router_identity()
                .hash()
                .expect("router hash")
                .as_bytes(),
            &hash
        );
        let address = info
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "SSU2")
            .expect("SSU2 address");
        assert_eq!(address.options().get("host"), Some("192.168.10.25"));
        assert_eq!(address.options().get("port"), Some("44123"));
        assert_eq!(
            address.options().get("s"),
            Some(i2p_b64_encode(&transport.static_key().public_bytes()).as_str())
        );
        assert_eq!(
            address.options().get("i"),
            Some(i2p_b64_encode(transport.intro_key_bytes()).as_str())
        );
        assert!(
            generate_controlled_identity_with_keys(&bundle, "192.168.10.25", 44123, &transport)
                .is_err()
        );
        assert!(
            generate_private_lan_identity_with_keys(&bundle, "198.51.100.2", 44123, &transport)
                .is_err()
        );
    }

    #[tokio::test]
    #[ignore = "requires an explicitly selected, locally assigned RFC1918 IPv4 interface"]
    async fn private_lan_profile_binds_only_the_inventory_endpoint() {
        use i2pr_crypto::RouterIdentityBundle;
        use rand_core::OsRng;

        let endpoint: SocketAddr = std::env::var("I2PR_PRIVATE_LAN_BIND")
            .expect("explicit invocation requires I2PR_PRIVATE_LAN_BIND inventory")
            .parse()
            .expect("inventory endpoint must be an IP:port literal");
        assert!(matches!(endpoint.ip(), std::net::IpAddr::V4(ip) if ip.is_private()));
        assert!(endpoint.port() >= 1024);
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"{}\"\nbind_ipv6 = \"\"\nport = {}\n",
            endpoint.ip(),
            endpoint.port()
        );
        let config = crate::config::Config::parse(&text)
            .expect("profile validates")
            .ssu2;
        let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("router identity");
        let hash = *bundle.identity().hash().expect("router hash").as_bytes();
        let transport =
            Ssu2TransportIdentityMaterial::generate(hash, &mut OsRng).expect("transport keys");
        let identity = generate_private_lan_identity_with_keys(
            &bundle,
            &endpoint.ip().to_string(),
            endpoint.port(),
            &transport,
        )
        .expect("private RouterInfo");
        let service = Ssu2DaemonService::new(&config, identity).expect("qualified service");
        let token = CancellationToken::new();
        let scope = ChildScope::for_test(&token, i2pr_runtime::ChildFailurePolicy::FailParent);
        let handle = service
            .start(&scope, &config)
            .await
            .expect("bind inventory endpoint");
        assert_eq!(handle.local_v4(), Some(endpoint));
        token.cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        scope.shutdown().await;
    }

    #[test]
    fn verify_reference_rejects_bytes_without_ssu2() {
        assert!(matches!(
            verify_reference_router_info(b"not-a-routerinfo"),
            Err(Ssu2ServiceError::InvalidIdentity)
        ));
    }

    #[test]
    fn inner_short_build_extracts_body_and_msgid() {
        let records = DeferredBuildRecords::new(1, SHORT_BUILD_RECORD_SIZE, vec![0xAA_u8; 218])
            .expect("records");
        let bytes = I2npMessage::new_standard(
            0x1234_5678,
            Date::from_millis(1_800_000_000_000),
            I2npBody::ShortTunnelBuild(records),
        )
        .expect("message")
        .encode_standard_to_vec(MAX_ROUTER_I2NP_BYTES)
        .expect("encode");
        let (body, msgid) = extract_inner_short_build(&bytes).expect("extract");
        assert_eq!(msgid, 0x1234_5678);
        assert_eq!(body.len(), 1 + 218);
        assert_eq!(body[0], 1);
        assert!(body[1..].iter().all(|b| *b == 0xAA));
    }

    #[test]
    fn inner_non_build_returns_none() {
        let garlic = I2npMessage::new_standard(
            7,
            Date::from_millis(1_800_000_000_000),
            I2npBody::Garlic(OpaqueMessageBody {
                payload: DeferredPayload::new(vec![0xBB_u8; 32], MAX_ROUTER_I2NP_BYTES)
                    .expect("payload"),
            }),
        )
        .expect("message")
        .encode_standard_to_vec(MAX_ROUTER_I2NP_BYTES)
        .expect("encode");
        assert!(extract_inner_short_build(&garlic).is_none());
        // Message type must actually be garlic for the negative to be meaningful.
        assert_eq!(
            I2npMessage::decode_standard(&garlic, MAX_ROUTER_I2NP_BYTES)
                .expect("decode")
                .header()
                .message_type(),
            MessageType::Garlic
        );
    }

    #[test]
    fn truncated_inner_returns_none() {
        let records = DeferredBuildRecords::new(1, SHORT_BUILD_RECORD_SIZE, vec![0xAA_u8; 218])
            .expect("records");
        let bytes = I2npMessage::new_standard(
            9,
            Date::from_millis(1_800_000_000_000),
            I2npBody::ShortTunnelBuild(records),
        )
        .expect("message")
        .encode_standard_to_vec(MAX_ROUTER_I2NP_BYTES)
        .expect("encode");
        assert!(extract_inner_short_build(&bytes[..bytes.len() - 1]).is_none());
        assert!(extract_inner_short_build(&[]).is_none());
    }

    fn public_bandwidth_letter_fixture() -> (
        RouterIdentityBundle,
        Vec<u8>,
        Ntcp2TransportIdentityMaterial,
        std::net::Ipv4Addr,
        std::net::SocketAddr,
    ) {
        use i2pr_crypto::RouterIdentityBundle;
        use i2pr_storage::Ntcp2TransportIdentityStore;
        let temp = tempfile::tempdir().expect("temp data dir");
        let data_dir = temp.path().to_path_buf();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&data_dir, std::fs::Permissions::from_mode(0o700))
                .expect("chmod");
        }
        let mut rng = OsRng;
        let bundle = RouterIdentityBundle::generate(&mut rng).expect("identity");
        let router_hash = *bundle.identity().hash().expect("hash").as_bytes();
        let transport = Ntcp2TransportIdentityStore::in_data_dir(&data_dir)
            .load_or_generate(router_hash, &mut rng)
            .expect("NTCP2 transport");
        let external = std::net::Ipv4Addr::new(9, 9, 9, 9);
        let bind: std::net::SocketAddr = "9.9.9.9:19044".parse().expect("bind");
        let ssu2 = RouterAddress::new(
            10,
            Date::from_millis(NOW_MS),
            "SSU2".to_owned(),
            Mapping::from_entries(vec![
                ("caps".to_owned(), "4".to_owned()),
                ("host".to_owned(), external.to_string()),
                ("port".to_owned(), "19044".to_owned()),
                ("mtu".to_owned(), "1280".to_owned()),
                ("v".to_owned(), "2".to_owned()),
                (
                    "s".to_owned(),
                    i2pr_netdb::encode(&[0x11; 32]).expect("static"),
                ),
                (
                    "i".to_owned(),
                    i2pr_netdb::encode(&[0x22; 32]).expect("intro"),
                ),
            ])
            .expect("ssu2 options"),
        )
        .expect("ssu2 address");
        let encoded = bundle
            .sign_router_info(
                Date::from_millis(NOW_MS),
                vec![ssu2],
                Vec::new(),
                controlled_router_options().expect("controlled options"),
            )
            .expect("signed")
            .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .expect("encode");
        (bundle, encoded, transport, external, bind)
    }

    fn capacity_governor_for_class_n() -> i2pr_runtime::BandwidthGovernor {
        i2pr_runtime::BandwidthGovernor::new(i2pr_runtime::BandwidthGovernorConfig {
            inbound_bytes_per_second: 512 * 1024,
            outbound_bytes_per_second: 256 * 1024,
            burst_bytes: 16 * 1024,
            control_reserve_percent: 10,
            max_pending_requests: 16,
            max_pending_per_peer: 2,
        })
        .expect("enabled governor")
    }

    #[test]
    fn public_bandwidth_letter_install_adds_class_when_enforcement_on() {
        let (bundle, encoded, transport, external, bind) = public_bandwidth_letter_fixture();
        let governor = capacity_governor_for_class_n();
        let installed = install_public_ntcp2_dual_record(
            &bundle,
            &encoded,
            bind,
            external,
            Ssu2LiveCapabilities::NONE,
            &transport,
            NOW_MS,
            Some(&governor),
            50,
            None,
        )
        .expect("install");
        assert_eq!(installed.branch, PublicDualRecordBranch::Classed);
        assert_eq!(installed.class, Some(BandwidthClass::N));
        let info = RouterInfo::decode(
            &installed.encoded,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode");
        let caps = info.options().get("caps").expect("caps");
        assert!(caps.contains('N'));
        assert!(!caps.contains('f'));
        assert_eq!(
            info.options().get("router.version"),
            Some(CONTROLLED_ROUTER_VERSION)
        );
    }

    #[test]
    fn public_bandwidth_letter_install_stays_classless_when_governor_disabled() {
        let (bundle, encoded, transport, external, bind) = public_bandwidth_letter_fixture();
        let installed = install_public_ntcp2_dual_record(
            &bundle,
            &encoded,
            bind,
            external,
            Ssu2LiveCapabilities::NONE,
            &transport,
            NOW_MS,
            None,
            50,
            None,
        )
        .expect("install");
        assert_eq!(installed.branch, PublicDualRecordBranch::Classless);
        assert_eq!(installed.class, None);
        assert!(!installed.reachable, "no proof means no reachability");
        let info = RouterInfo::decode(
            &installed.encoded,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode");
        assert!(
            info.options().get("caps").is_none_or(str::is_empty),
            "a disabled governor must not add a capacity letter"
        );
    }

    /// Builds the live trial's operator-bind declared-external base record:
    /// RFC1918 SSU2 bind, global declared IPv4, family-only `caps=4` (no
    /// manufactured `B`), and no `mtu`.
    fn live_shaped_public_dual_fixture() -> (
        RouterIdentityBundle,
        Vec<u8>,
        Ntcp2TransportIdentityMaterial,
        std::net::Ipv4Addr,
        SocketAddr,
    ) {
        use i2pr_crypto::RouterIdentityBundle;
        use i2pr_storage::Ntcp2TransportIdentityStore;
        let temp = tempfile::tempdir().expect("temp data dir");
        let data_dir = temp.path().to_path_buf();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&data_dir, std::fs::Permissions::from_mode(0o700))
                .expect("chmod");
        }
        let mut rng = OsRng;
        let bundle = RouterIdentityBundle::generate(&mut rng).expect("identity");
        let router_hash = *bundle.identity().hash().expect("hash").as_bytes();
        let ssu2_transport =
            Ssu2TransportIdentityMaterial::generate(router_hash, &mut rng).expect("ssu2 transport");
        let external = std::net::Ipv4Addr::new(8, 8, 8, 8);
        let bind: SocketAddr = "192.168.182.143:17654".parse().expect("bind");
        let base = generate_operator_bind_identity_with_keys(
            &bundle,
            "192.168.182.143",
            17_654,
            &ssu2_transport,
            OperatorBindSessionParams {
                external_ipv4: Some(external),
                declared_external_suppressed: false,
                capabilities: Ssu2LiveCapabilities::NONE,
            },
        )
        .expect("operator bind identity")
        .router_info;
        let ntcp2 = Ntcp2TransportIdentityStore::in_data_dir(&data_dir)
            .load_or_generate(router_hash, &mut rng)
            .expect("NTCP2 transport");
        (bundle, base, ntcp2, external, bind)
    }

    #[test]
    fn public_dual_record_live_shaped_base_installs_classed() {
        let (bundle, base, ntcp2_material, external, bind) = live_shaped_public_dual_fixture();
        let expected_host = external.to_string();
        let base_info = RouterInfo::decode(&base, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .expect("decode base");
        let base_ssu2 = base_info
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "SSU2")
            .expect("base ssu2");
        assert_eq!(
            base_ssu2.options().get("host"),
            Some(expected_host.as_str())
        );
        assert_eq!(
            base_ssu2.options().get("caps"),
            Some("4"),
            "the base record no longer manufactures B"
        );
        assert_eq!(base_ssu2.options().get("mtu"), None);
        let governor = capacity_governor_for_class_n();
        let installed = install_public_ntcp2_dual_record(
            &bundle,
            &base,
            bind,
            external,
            Ssu2LiveCapabilities::NONE,
            &ntcp2_material,
            NOW_MS,
            Some(&governor),
            50,
            None,
        )
        .expect("live-shaped install");
        assert_eq!(installed.branch, PublicDualRecordBranch::Classed);
        assert_eq!(installed.class, Some(BandwidthClass::N));
        assert!(
            !installed.reachable,
            "a class without the sealed proof is not reachability"
        );
        let info = RouterInfo::decode(
            &installed.encoded,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode installed");
        let ssu2 = info
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "SSU2")
            .expect("installed ssu2");
        let ntcp2 = info
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "NTCP2")
            .expect("installed ntcp2");
        assert!(i2pr_netdb::is_qualified_ssu2_address(ssu2));
        assert!(i2pr_netdb::is_published_ntcp2_address(ntcp2));
        assert_eq!(ssu2.options().get("host"), Some("8.8.8.8"));
        assert_eq!(ssu2.options().get("port"), Some("17654"));
        assert_eq!(ssu2.options().get("caps"), Some("4"));
        assert_eq!(ssu2.options().get("mtu"), Some("1280"));
        assert_eq!(ssu2.options().entries().len(), 7);
        assert_eq!(ssu2.options().get("s"), base_ssu2.options().get("s"));
        assert_eq!(ssu2.options().get("i"), base_ssu2.options().get("i"));
        assert_eq!(ntcp2.options().get("host"), Some("8.8.8.8"));
        assert_eq!(ntcp2.options().get("port"), Some("17654"));
        let caps = info.options().get("caps").expect("caps");
        assert_eq!(caps, "N", "the classed record without proof carries only N");
        assert!(!caps.contains('R'));
        assert!(!caps.contains('f'));
        assert_eq!(
            info.options().get("router.version"),
            Some(CONTROLLED_ROUTER_VERSION)
        );
    }

    #[test]
    fn public_dual_record_live_shaped_base_installs_classless() {
        let (bundle, base, ntcp2_material, external, bind) = live_shaped_public_dual_fixture();
        let installed = install_public_ntcp2_dual_record(
            &bundle,
            &base,
            bind,
            external,
            Ssu2LiveCapabilities::NONE,
            &ntcp2_material,
            NOW_MS,
            None,
            50,
            None,
        )
        .expect("classless install");
        assert_eq!(installed.branch, PublicDualRecordBranch::Classless);
        assert_eq!(installed.class, None);
        assert!(!installed.reachable, "the classless record carries no R");
        let info = RouterInfo::decode(
            &installed.encoded,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode installed");
        let ssu2 = info
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "SSU2")
            .expect("installed ssu2");
        assert!(i2pr_netdb::is_qualified_ssu2_address(ssu2));
        assert_eq!(ssu2.options().get("caps"), Some("4"));
        assert_eq!(ssu2.options().get("mtu"), Some("1280"));
        assert!(
            info.options().get("caps").is_none_or(str::is_empty),
            "a disabled governor must not add a capacity letter"
        );
    }

    #[test]
    fn public_dual_record_withdraws_r_when_the_proof_is_gone() {
        let (bundle, base, ntcp2_material, external, bind) = live_shaped_public_dual_fixture();
        let base_info = RouterInfo::decode(&base, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .expect("decode base");
        let mut entries: Vec<_> = controlled_router_options()
            .expect("controlled options")
            .entries()
            .iter()
            .map(|entry| (entry.key().to_owned(), entry.value().to_owned()))
            .collect();
        entries.push(("caps".to_owned(), "RN".to_owned()));
        let options = Mapping::from_entries(entries).expect("options with R");
        let previous = bundle
            .sign_router_info(
                Date::from_millis(NOW_MS),
                base_info.addresses().to_vec(),
                Vec::new(),
                options,
            )
            .expect("sign previous record")
            .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .expect("encode previous record");
        let previous_info =
            RouterInfo::decode(&previous, constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
                .expect("decode previous record");
        assert_eq!(previous_info.options().get("caps"), Some("RN"));
        let governor = capacity_governor_for_class_n();
        let installed = install_public_ntcp2_dual_record(
            &bundle,
            &previous,
            bind,
            external,
            Ssu2LiveCapabilities::NONE,
            &ntcp2_material,
            NOW_MS,
            Some(&governor),
            50,
            None,
        )
        .expect("withdrawal install");
        assert!(
            !installed.reachable,
            "the install reports that R was withdrawn"
        );
        let info = RouterInfo::decode(
            &installed.encoded,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .expect("decode installed");
        let caps = info.options().get("caps").expect("caps");
        assert_eq!(caps, "N", "R is removed when the proof is gone");
        assert!(!caps.contains('R'));
        assert_eq!(
            info.options().get("router.version"),
            Some(CONTROLLED_ROUTER_VERSION)
        );
    }

    #[test]
    fn public_dual_record_refusals_name_their_check_and_branch() {
        use i2pr_crypto::RouterIdentityBundle;
        use i2pr_storage::Ntcp2TransportIdentityStore;
        let (bundle, base, ntcp2_material, external, bind) = live_shaped_public_dual_fixture();
        let governor = capacity_governor_for_class_n();

        let bad_host = std::net::Ipv4Addr::new(192, 168, 1, 20);
        let error = install_public_ntcp2_dual_record(
            &bundle,
            &base,
            bind,
            bad_host,
            Ssu2LiveCapabilities::NONE,
            &ntcp2_material,
            NOW_MS,
            None,
            50,
            None,
        )
        .expect_err("a non-global host must be refused");
        assert_eq!(error.check, PublicDualRecordCheck::ExternalHost);
        assert_eq!(error.branch, PublicDualRecordBranch::Classless);

        let error = install_public_ntcp2_dual_record(
            &bundle,
            b"not a router info",
            bind,
            external,
            Ssu2LiveCapabilities::NONE,
            &ntcp2_material,
            NOW_MS,
            Some(&governor),
            50,
            None,
        )
        .expect_err("malformed base must be refused");
        assert_eq!(error.check, PublicDualRecordCheck::BaseDecode);
        assert_eq!(error.branch, PublicDualRecordBranch::Classed);

        let mismatched = std::net::Ipv4Addr::new(9, 9, 9, 9);
        let error = install_public_ntcp2_dual_record(
            &bundle,
            &base,
            bind,
            mismatched,
            Ssu2LiveCapabilities::NONE,
            &ntcp2_material,
            NOW_MS,
            None,
            50,
            None,
        )
        .expect_err("a base without the declared host must be refused");
        assert_eq!(error.check, PublicDualRecordCheck::BaseSsu2Missing);

        let missing_key = RouterAddress::new(
            10,
            Date::from_millis(NOW_MS),
            "SSU2".to_owned(),
            Mapping::from_entries(vec![
                ("host".to_owned(), external.to_string()),
                ("port".to_owned(), "17654".to_owned()),
                ("v".to_owned(), "2".to_owned()),
                ("caps".to_owned(), "B".to_owned()),
                (
                    "i".to_owned(),
                    i2pr_netdb::encode(&[0x22; 32]).expect("intro"),
                ),
            ])
            .expect("options"),
        )
        .expect("address");
        let malformed_base = bundle
            .sign_router_info(
                Date::from_millis(NOW_MS),
                vec![missing_key],
                Vec::new(),
                controlled_router_options().expect("options"),
            )
            .expect("sign")
            .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .expect("encode");
        let error = install_public_ntcp2_dual_record(
            &bundle,
            &malformed_base,
            bind,
            external,
            Ssu2LiveCapabilities::NONE,
            &ntcp2_material,
            NOW_MS,
            None,
            50,
            None,
        )
        .expect_err("a base without a static key must be refused");
        assert_eq!(error.check, PublicDualRecordCheck::Ssu2Unqualified);

        let low_bind: SocketAddr = "192.168.182.143:80".parse().expect("low bind");
        let error = install_public_ntcp2_dual_record(
            &bundle,
            &base,
            low_bind,
            external,
            Ssu2LiveCapabilities::NONE,
            &ntcp2_material,
            NOW_MS,
            None,
            50,
            None,
        )
        .expect_err("a privileged NTCP2 port must be refused");
        assert_eq!(error.check, PublicDualRecordCheck::Ntcp2Address);
        let rendered = format!("{error}");
        assert!(rendered.contains("ntcp2-address"));
        assert!(rendered.contains("branch=classless"));
        assert!(!rendered.contains("InvalidIdentity"));
        assert!(!rendered.contains("8.8.8.8"));
        assert!(!rendered.contains("192.168.182.143"));

        let checks = [
            PublicDualRecordCheck::ExternalHost,
            PublicDualRecordCheck::BaseDecode,
            PublicDualRecordCheck::BaseSsu2Missing,
            PublicDualRecordCheck::IdentityHash,
            PublicDualRecordCheck::Ssu2Unqualified,
            PublicDualRecordCheck::Ntcp2Address,
            PublicDualRecordCheck::RouterOptions,
            PublicDualRecordCheck::FamilyMismatch,
            PublicDualRecordCheck::PublicHostsInvalid,
            PublicDualRecordCheck::MappingInvalid,
            PublicDualRecordCheck::DualBuilder,
            PublicDualRecordCheck::Encode,
        ];
        let mut tokens: Vec<&str> = checks.iter().map(|check| check.as_str()).collect();
        for token in &tokens {
            assert!(!token.is_empty() && token.len() <= 40);
            assert!(
                token.chars().all(|character| character.is_ascii_lowercase()
                    || character.is_ascii_digit()
                    || character == '-'),
                "token must be bounded and sanitized: {token}"
            );
        }
        let total = tokens.len();
        tokens.sort_unstable();
        tokens.dedup();
        assert_eq!(
            tokens.len(),
            total,
            "every check must have a distinct reason"
        );

        let other_bundle = RouterIdentityBundle::generate(&mut OsRng).expect("second identity");
        let temp = tempfile::tempdir().expect("temp data dir");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o700))
                .expect("chmod");
        }
        let other_hash = *other_bundle.identity().hash().expect("hash").as_bytes();
        let other_ntcp2 = Ntcp2TransportIdentityStore::in_data_dir(temp.path())
            .load_or_generate(other_hash, &mut OsRng)
            .expect("other NTCP2 transport");
        let error = install_public_ntcp2_dual_record(
            &bundle,
            &base,
            bind,
            external,
            Ssu2LiveCapabilities::NONE,
            &other_ntcp2,
            NOW_MS,
            None,
            50,
            None,
        )
        .expect_err("a transport key bound to another identity must be refused");
        assert_eq!(error.check, PublicDualRecordCheck::Ntcp2Address);
    }
}
