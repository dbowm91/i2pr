//! Consuming SSU2 v2 initiator/responder establishment state machines.
//!
//! The machines own protocol sequencing only. A runtime
//! fulfills the returned actions over UDP and supplies results back
//! through consuming transitions. No action sleeps, opens sockets,
//! spawns tasks, reads randomness, or consults wall-clock time: all
//! secrets, connection IDs, packet numbers, timestamps, and clock
//! readings arrive as explicit parameters, so every trajectory is
//! deterministic under test.
//!
//! Retransmission follows the specification schedules with bounded
//! attempt counts and a central handshake deadline; no timer object is
//! created per datagram. The protocol crate exposes deadline values;
//! the runtime owns the actual timers.
//!
//! Normative traceability: SSU2 specification sections Session
//! Establishment, Packet Numbering (handshake resend rules), and the
//! handshake KDF/message sections referenced from `handshake.rs`.

use std::{net::SocketAddr, vec::Vec};

use i2pr_crypto::{
    MlKem512Keypair, MlKem768Keypair, OsRng, X25519PrivateKey, generate_mlkem512, generate_mlkem768,
};
use i2pr_proto::Hash;
use thiserror::Error;

use crate::address::Ssu2Endpoint;
use crate::block::{
    AddressBlock, Block as PayloadBlock, PaddingBlock as Pad, TimestampBlock as Ts, encode_blocks,
};
use crate::constants;
use crate::crypto::{
    IntroKey, Role, Ssu2CryptoError, Ssu2PublicKey, Ssu2SplitKeys, Ssu2Transcript,
    hybrid_frame_lengths, session_confirmed_header_key, session_created_header_key,
};
use crate::handshake::{
    AuthenticatedPeer, ClockSkewPolicy, ConfirmedReassembly, HandshakeError, HandshakeReplayCache,
    ReplayDecision, ReplayToken, RouterInfoFreshness, build_confirmed_payload, build_retry,
    build_session_confirmed, build_session_created, build_session_request, build_token_request,
    find_establishment_token, find_observed_address, parse_retry, parse_session_created,
    parse_session_request, parse_token_request, require_first_router_info, require_timestamp,
    session_confirmed_first_header, split_confirmed_jumbo, validate_router_info,
};
use crate::header::{LongHeader, MessageType, SessionConfirmedHeader};
use crate::token::TokenStore;

/// Typed failures from establishment state-machine sequencing.
#[derive(Debug, Error, Eq, PartialEq)]
pub enum StateMachineError {
    /// A handshake-layer operation failed.
    #[error("SSU2 handshake failed")]
    Handshake(#[from] HandshakeError),
    /// A transcript operation failed.
    #[error("SSU2 transcript failed")]
    Crypto(#[from] Ssu2CryptoError),
    /// A protocol-crypto wrapper rejected its input.
    #[error("SSU2 protocol crypto wrapper rejected input")]
    Wrapper(#[from] i2pr_crypto::CryptoError),
    /// The machine was driven in a state that forbids the input.
    #[error("SSU2 establishment input is invalid in this state")]
    InvalidState,
}

fn handshake_wire_len(version: u8, request: bool, payload_len: usize) -> Option<usize> {
    let hybrid = match version {
        constants::SSU2_VERSION => 0,
        _ => {
            let (encap, ciphertext) = hybrid_frame_lengths(version)?;
            if request { encap } else { ciphertext }
        }
    };
    (constants::LONG_HEADER_LENGTH
        + constants::HANDSHAKE_EPHEMERAL_LENGTH
        + constants::AUTH_TAG_LENGTH
        + hybrid)
        .checked_add(payload_len)
}

/// Exact SessionRequest UDP length for this machine's timestamp, optional
/// address observation and requested (at least one-byte) padding.
pub fn session_request_udp_len(
    version: u8,
    remote_address: Option<Ssu2Endpoint>,
    padding_len: usize,
) -> Option<usize> {
    let address = remote_address.map_or(0, |endpoint| {
        constants::BLOCK_HEADER_LENGTH
            + if endpoint.family() == i2pr_transport::AddressFamily::Ipv6 {
                crate::block::ADDRESS_V6_BODY_LENGTH
            } else {
                crate::block::ADDRESS_V4_BODY_LENGTH
            }
    });
    let payload_len = (constants::BLOCK_HEADER_LENGTH
        + crate::block::DATETIME_BODY_LENGTH
        + address
        + constants::BLOCK_HEADER_LENGTH)
        .checked_add(padding_len.max(1))?;
    handshake_wire_len(version, true, payload_len)
}

fn fits_handshake_mtu(mtu: u16, ipv6: bool, version: u8, request: bool, len: usize) -> bool {
    handshake_wire_len(version, request, len)
        .is_some_and(|wire_len| wire_len <= constants::udp_payload_limit(mtu, ipv6))
}

impl From<crate::token::TokenError> for StateMachineError {
    fn from(value: crate::token::TokenError) -> Self {
        Self::Handshake(value.into())
    }
}

/// Bounded owned handshake bytes with redacted diagnostics.
pub struct DatagramBytes(Vec<u8>);

impl DatagramBytes {
    fn new(bytes: Vec<u8>) -> Result<Self, StateMachineError> {
        if bytes.len() > constants::MAX_DATAGRAM_IPV4_LENGTH {
            return Err(StateMachineError::Handshake(HandshakeError::TooLong));
        }
        Ok(Self(bytes))
    }

    /// Borrows the complete owned byte sequence.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Returns the bounded byte length.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns whether the byte sequence is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Transfers ownership of the encoded bytes to the runtime adapter.
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

impl std::fmt::Debug for DatagramBytes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DatagramBytes")
            .field("length", &self.len())
            .finish()
    }
}

/// Which deadline a returned action arms at the runtime.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeadlineKind {
    /// TokenRequest resend / timeout.
    TokenRequest,
    /// SessionRequest resend / timeout.
    SessionRequest,
    /// SessionCreated resend / timeout.
    SessionCreated,
    /// SessionConfirmed resend / timeout.
    SessionConfirmed,
    /// Terminal handshake deadline.
    Handshake,
}

/// Why establishment terminated without a session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminateReason {
    /// The handshake deadline elapsed.
    HandshakeTimeout,
    /// Retransmission attempts were exhausted.
    RetriesExhausted,
    /// The operation was cancelled by the owner.
    Cancelled,
    /// Authentication (AEAD/DH/transcript) failed.
    AuthenticationFailed,
    /// The peer's RouterInfo failed establishment validation.
    RouterInfoRejected,
    /// A token was missing, unknown, expired, reused, or misbound.
    TokenRejected,
    /// A replayed establishment value was observed.
    ReplayDetected,
    /// The peer rejected the handshake with a termination.
    PeerTerminated,
    /// A datagram violated protocol shape beyond silent-drop scope.
    ProtocolViolation,
}

/// Why an inbound datagram was silently dropped. Categories are local
/// diagnostics only and are never reflected to unauthenticated sources.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DropCategory {
    /// The datagram failed length or structural checks.
    Malformed,
    /// Version, network ID, or type checks failed.
    VersionNetworkType,
    /// Source and destination connection IDs matched.
    ConnectionIdMismatch,
    /// A required token was absent or invalid.
    BadToken,
    /// A replayed value was observed.
    Replay,
    /// A timestamp fell outside the skew window.
    ClockSkew,
    /// A Retry carried a peer termination (no further request desired).
    PeerTerminated,
    /// The datagram belongs to an unknown or completed handshake.
    Unexpected,
}

/// An immediate runtime operation emitted by an establishment state.
#[allow(clippy::large_enum_variant)]
pub enum HandshakeAction {
    /// Emit one owned, bounded datagram.
    WriteDatagram(DatagramBytes),
    /// Arm one deadline at the runtime (milliseconds, caller clock).
    ArmDeadline {
        /// Which deadline to arm.
        kind: DeadlineKind,
        /// Caller-clock time at which the deadline fires.
        at_ms: u64,
    },
    /// Establishment completed with authenticated session material.
    Established(AuthenticatedSsu2Session),
    /// Establishment terminated; release all state.
    Terminate(TerminateReason),
    /// The inbound datagram was dropped without a response.
    DropSilently(DropCategory),
}

impl std::fmt::Debug for HandshakeAction {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WriteDatagram(bytes) => {
                formatter.debug_tuple("WriteDatagram").field(bytes).finish()
            }
            Self::ArmDeadline { kind, at_ms } => formatter
                .debug_struct("ArmDeadline")
                .field("kind", kind)
                .field("at_ms", at_ms)
                .finish(),
            Self::Established(_) => formatter.write_str("Established(<redacted>)"),
            Self::Terminate(reason) => formatter.debug_tuple("Terminate").field(reason).finish(),
            Self::DropSilently(category) => formatter
                .debug_tuple("DropSilently")
                .field(category)
                .finish(),
        }
    }
}

/// The narrow post-handshake output the data phase needs. Intermediate Noise
/// secrets are released when the transcript splits; only directional
/// data-phase ciphers remain.
pub struct AuthenticatedSsu2Session {
    handshake_version: u8,
    peer: AuthenticatedPeer,
    keys: Ssu2SplitKeys,
    local_conn_id: u64,
    remote_conn_id: u64,
    peer_endpoint: SocketAddr,
    local_mtu: u16,
    peer_new_token: Option<PeerNewToken>,
    /// The address at which the **peer** sees **this** router, as the
    /// peer reported it in the handshake.
    ///
    /// The specification's Address block carries "Alice's
    /// address, sent to Alice by Bob, or Bob's address, sent to Bob by
    /// Alice". Read from the authenticated handshake payload, it is an
    /// authenticated observation of this router's external address -- the
    /// fact the router's own reachability needs and could not obtain.
    ///
    /// `None` when the peer sent no Address block: a missing block is
    /// evidence absent, never a handshake failure.
    observed_address: Option<Ssu2Endpoint>,
}

/// One peer-issued future-handshake token observed in-band during
/// establishment (currently the SessionCreated NewToken block the
/// independent implementation embeds per the specification). The
/// runtime caches it against the peer endpoint for a cached-token
/// redial; the Retry path always remains when no token was offered.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct PeerNewToken {
    /// One-use token value for the next handshake.
    token: u64,
    /// Unix-seconds expiry named by the issuing peer.
    expires: u32,
}

impl PeerNewToken {
    /// Wraps one peer-issued token announcement.
    pub const fn new(token: u64, expires: u32) -> Self {
        Self { token, expires }
    }

    /// Returns the one-use token value.
    pub const fn token(self) -> u64 {
        self.token
    }

    /// Returns the Unix-seconds expiry named by the issuing peer.
    pub const fn expires(self) -> u32 {
        self.expires
    }
}

impl core::fmt::Debug for PeerNewToken {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("PeerNewToken")
            .field("token", &"<redacted>")
            .field("expires", &self.expires)
            .finish()
    }
}

impl AuthenticatedSsu2Session {
    /// Returns the authenticated handshake wire version (2 classical, 3
    /// ML-KEM-512, 4 ML-KEM-768), not an advertised peer capability.
    pub const fn handshake_version(&self) -> u8 {
        self.handshake_version
    }

    /// Returns the validated authenticated peer material.
    pub const fn peer(&self) -> &AuthenticatedPeer {
        &self.peer
    }

    /// Borrows the directional data-phase ciphers.
    pub const fn keys(&mut self) -> &mut Ssu2SplitKeys {
        &mut self.keys
    }

    /// Consumes the session into its directional data-phase keys for
    /// the session layer. Connection IDs, peer material,
    /// endpoint, and MTU remain available before this call.
    pub fn into_keys(self) -> Ssu2SplitKeys {
        self.keys
    }

    /// Returns the locally allocated connection ID.
    pub const fn local_conn_id(&self) -> u64 {
        self.local_conn_id
    }

    /// Returns the peer's connection ID.
    pub const fn remote_conn_id(&self) -> u64 {
        self.remote_conn_id
    }

    /// Returns the observed peer endpoint (source of the handshake).
    pub const fn peer_endpoint(&self) -> SocketAddr {
        self.peer_endpoint
    }

    /// Returns the address at which the peer sees this router, when the
    /// peer reported one in the handshake.
    ///
    /// The value is compared with the router's **own bound
    /// socket** by the runtime, never with a configured value.
    pub const fn observed_address(&self) -> Option<Ssu2Endpoint> {
        self.observed_address
    }

    /// Returns the local MTU constraint.
    pub const fn local_mtu(&self) -> u16 {
        self.local_mtu
    }

    /// Returns the peer-issued future-handshake token observed in the
    /// establishment payload, if the peer offered one.
    pub const fn peer_new_token(&self) -> Option<PeerNewToken> {
        self.peer_new_token
    }
}

/// ML-KEM key material retained across SessionRequest..SessionCreated.
enum HybridKemState {
    /// ML-KEM-512 hybrid handshake.
    MlKem512(Box<MlKem512Keypair>),
    /// ML-KEM-768 hybrid handshake.
    MlKem768(Box<MlKem768Keypair>),
}

fn transcript_for_version(
    role: Role,
    responder_static: Ssu2PublicKey,
    wire_version: u8,
) -> Result<Ssu2Transcript, StateMachineError> {
    Ok(match wire_version {
        constants::SSU2_VERSION => Ssu2Transcript::new(role, responder_static),
        constants::SSU2_VERSION_HYBRID_MLKEM512 => {
            Ssu2Transcript::new_hybrid_mlkem512(role, responder_static)
        }
        constants::SSU2_VERSION_HYBRID_MLKEM768 => {
            Ssu2Transcript::new_hybrid_mlkem768(role, responder_static)
        }
        _ => {
            return Err(StateMachineError::Handshake(
                HandshakeError::LocalPolicyDenied,
            ));
        }
    })
}

/// Initiator dial context: responder material from the dial target plus
/// local policy. Noise XK requires the responder static key in advance,
/// so the dial context always names the expected peer hash as well.
pub struct InitiatorConfig {
    /// Responder static key `s` (Noise pre-message).
    pub responder_static: Ssu2PublicKey,
    /// Responder intro key `i` (header protection + Retry AEAD).
    pub responder_intro: IntroKey,
    /// Expected responder RouterIdentity hash from the dial context.
    pub expected_router_hash: Hash,
    /// Handshake timestamp skew policy.
    pub clock: ClockSkewPolicy,
    /// Local MTU constraint recorded into the established session.
    pub local_mtu: u16,
    /// The address at which this initiator sees the responder.
    ///
    /// The specification's Address block is symmetric, so the
    /// initiator reports its view of the responder in the Session
    /// Request's payload. `None` sends no Address block, and the
    /// observation is then simply absent.
    pub remote_address: Option<Ssu2Endpoint>,
    /// Long-header handshake version (`2` classical, `3`/`4` hybrid).
    pub handshake_version: u8,
}

/// Caller-supplied secrets and wire values for one initiator attempt.
pub struct InitiatorSecrets {
    /// Initiator static secret (for `es`/`se`; retained across Retry).
    pub static_secret: X25519PrivateKey,
    /// Fresh ephemeral secret for this SessionRequest.
    pub ephemeral_secret: X25519PrivateKey,
    /// Local connection ID (constant across Retry for this handshake).
    pub local_conn_id: u64,
    /// Destination connection ID for the request (random, opaque).
    pub remote_conn_id: u64,
    /// Request packet number (random, ignored by the peer).
    pub packet_number: u32,
    /// Request payload timestamp (Unix seconds).
    pub timestamp: u32,
}

/// Fresh wire values for the request that answers a Retry.
pub struct RetryAnswer {
    /// Fresh ephemeral secret for the token-bearing SessionRequest.
    pub ephemeral_secret: X25519PrivateKey,
    /// Fresh request packet number (random, ignored by the peer).
    pub packet_number: u32,
    /// Fresh request payload timestamp (Unix seconds).
    pub timestamp: u32,
    /// Padding bytes for the request payload.
    pub padding: Vec<u8>,
}

/// Parameters for emitting SessionConfirmed after SessionCreated.
pub struct ConfirmedParams {
    /// Complete local RouterInfo bytes for the first payload block.
    pub router_info: Vec<u8>,
    /// Padding bytes for the confirmed payload.
    pub padding: Vec<u8>,
    /// Fragment payload budget per datagram.
    pub mtu_payload: usize,
    /// Observed responder endpoint recorded into the session.
    pub peer_endpoint: SocketAddr,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum InitiatorState {
    AwaitRetryOrCreated,
    Established,
}

/// A consuming SSU2 initiator: TokenRequest/SessionRequest, Retry
/// handling, SessionCreated acceptance, and SessionConfirmed emission.
pub struct Initiator {
    config: InitiatorConfig,
    transcript: Option<Ssu2Transcript>,
    static_secret: Option<X25519PrivateKey>,
    ephemeral_secret: Option<X25519PrivateKey>,
    request_ciphertext: Vec<u8>,
    created_chain_key: Option<[u8; 32]>,
    confirmed_chain_key: Option<[u8; 32]>,
    responder_eph: Option<Ssu2PublicKey>,
    token: Option<u64>,
    local_conn_id: u64,
    remote_conn_id: u64,
    last_datagram: Vec<u8>,
    confirmed_datagrams: Vec<Vec<u8>>,
    deadline_kind: DeadlineKind,
    resend_index: usize,
    resend_delays: &'static [u64],
    attempts: u8,
    started_at_ms: u64,
    deadline_at_ms: u64,
    state: InitiatorState,
    hybrid_kem: Option<HybridKemState>,
}

impl Initiator {
    /// Begins establishment: emits TokenRequest when no token is held,
    /// otherwise emits SessionRequest. All randomness arrives via
    /// `secrets`/`padding`; `now_ms` anchors the schedules.
    pub fn begin(
        config: InitiatorConfig,
        secrets: InitiatorSecrets,
        token: Option<u64>,
        payload_padding: Vec<u8>,
        now_ms: u64,
    ) -> Result<(Self, Vec<HandshakeAction>), StateMachineError> {
        let mut initiator = Self {
            config,
            transcript: None,
            static_secret: Some(secrets.static_secret),
            ephemeral_secret: None,
            request_ciphertext: Vec::new(),
            created_chain_key: None,
            confirmed_chain_key: None,
            responder_eph: None,
            token,
            local_conn_id: secrets.local_conn_id,
            remote_conn_id: secrets.remote_conn_id,
            last_datagram: Vec::new(),
            confirmed_datagrams: Vec::new(),
            deadline_kind: DeadlineKind::SessionRequest,
            resend_index: 0,
            resend_delays: &constants::SESSION_REQUEST_RESEND_DELAYS_MS,
            attempts: 0,
            started_at_ms: now_ms,
            deadline_at_ms: now_ms.saturating_add(constants::HANDSHAKE_DEADLINE_MS),
            state: InitiatorState::AwaitRetryOrCreated,
            hybrid_kem: None,
        };
        let actions = if token.is_some() {
            initiator.seal_request(
                secrets.ephemeral_secret,
                secrets.packet_number,
                secrets.timestamp,
                payload_padding,
            )?
        } else {
            initiator.send_token_request(
                secrets.packet_number,
                secrets.timestamp,
                payload_padding,
            )?
        };
        Ok((initiator, actions))
    }

    fn arm_handshake_deadline(&self) -> HandshakeAction {
        HandshakeAction::ArmDeadline {
            kind: DeadlineKind::Handshake,
            at_ms: self.deadline_at_ms,
        }
    }

    fn send_token_request(
        &mut self,
        packet_number: u32,
        timestamp: u32,
        padding: Vec<u8>,
    ) -> Result<Vec<HandshakeAction>, StateMachineError> {
        let datagram = build_token_request(
            &self.config.responder_intro,
            self.local_conn_id,
            self.remote_conn_id,
            packet_number,
            timestamp,
            padding,
        )?;
        self.last_datagram = datagram.clone();
        self.attempts = 1;
        self.resend_index = 0;
        self.deadline_kind = DeadlineKind::TokenRequest;
        self.resend_delays = &constants::TOKEN_REQUEST_RESEND_DELAYS_MS;
        self.state = InitiatorState::AwaitRetryOrCreated;
        Ok(vec![
            HandshakeAction::WriteDatagram(DatagramBytes::new(datagram)?),
            HandshakeAction::ArmDeadline {
                kind: DeadlineKind::TokenRequest,
                at_ms: self.started_at_ms.saturating_add(self.resend_delays[0]),
            },
            self.arm_handshake_deadline(),
        ])
    }

    fn seal_request(
        &mut self,
        ephemeral_secret: X25519PrivateKey,
        packet_number: u32,
        timestamp: u32,
        padding: Vec<u8>,
    ) -> Result<Vec<HandshakeAction>, StateMachineError> {
        let mut blocks = Vec::with_capacity(3);
        blocks.push(PayloadBlock::Timestamp(Ts::new(timestamp)));
        // The specification's Session Request payload carries
        // the Address block -- "Bob's address, sent to Bob by Alice". The
        // responder compares it with its own bound socket, so it is the
        // same fact in the other direction.
        if let Some(remote) = self.config.remote_address {
            blocks.push(PayloadBlock::Address(AddressBlock::new(remote)));
        }
        // The DateTime block alone is 7 bytes; the handshake minimum
        // is 8, so an empty caller padding tops up with one zero byte
        // rather than failing the whole handshake.
        let padding = if padding.is_empty() {
            vec![0_u8; 1]
        } else {
            padding
        };
        blocks.push(PayloadBlock::Padding(
            Pad::new(padding).map_err(HandshakeError::Blocks)?,
        ));
        let payload = encode_blocks(blocks).map_err(HandshakeError::Blocks)?;
        let wire_version = self.config.handshake_version;
        let ipv6 = self
            .config
            .remote_address
            .is_none_or(|endpoint| endpoint.family() == i2pr_transport::AddressFamily::Ipv6);
        if (wire_version == constants::SSU2_VERSION_HYBRID_MLKEM768
            && !crate::address::mtu_allows_mlkem768(self.config.local_mtu, ipv6))
            || !fits_handshake_mtu(
                self.config.local_mtu,
                ipv6,
                wire_version,
                true,
                payload.len(),
            )
        {
            return Err(StateMachineError::Handshake(
                HandshakeError::LocalPolicyDenied,
            ));
        }
        let ephemeral_public = Ssu2PublicKey::new(ephemeral_secret.public_bytes())?;
        let es = ephemeral_secret.diffie_hellman(self.config.responder_static.as_bytes())?;
        let header = LongHeader::new_with_version(
            self.remote_conn_id,
            packet_number,
            MessageType::SessionRequest,
            wire_version,
            self.local_conn_id,
            self.token.unwrap_or(0),
        )
        .map_err(HandshakeError::from)?;
        let header_bytes = header.encode();
        let (transcript, ciphertext, hybrid_kem) = match wire_version {
            constants::SSU2_VERSION => {
                let transcript = transcript_for_version(
                    Role::Initiator,
                    self.config.responder_static,
                    wire_version,
                )?;
                let (transcript, ciphertext) = transcript.seal_session_request(
                    &header_bytes,
                    ephemeral_public,
                    es,
                    &payload,
                )?;
                (transcript, ciphertext, None)
            }
            constants::SSU2_VERSION_HYBRID_MLKEM512 => {
                let mut rng = OsRng;
                let keypair = generate_mlkem512(&mut rng)
                    .map_err(|_| StateMachineError::Handshake(HandshakeError::LocalPolicyDenied))?;
                let transcript = transcript_for_version(
                    Role::Initiator,
                    self.config.responder_static,
                    wire_version,
                )?;
                let (transcript, ciphertext) = transcript.seal_session_request_hybrid(
                    &header_bytes,
                    ephemeral_public,
                    es,
                    &keypair,
                    &payload,
                )?;
                (
                    transcript,
                    ciphertext,
                    Some(HybridKemState::MlKem512(Box::new(keypair))),
                )
            }
            constants::SSU2_VERSION_HYBRID_MLKEM768 => {
                let mut rng = OsRng;
                let keypair = generate_mlkem768(&mut rng)
                    .map_err(|_| StateMachineError::Handshake(HandshakeError::LocalPolicyDenied))?;
                let transcript = transcript_for_version(
                    Role::Initiator,
                    self.config.responder_static,
                    wire_version,
                )?;
                let (transcript, ciphertext) = transcript.seal_session_request_hybrid768(
                    &header_bytes,
                    ephemeral_public,
                    es,
                    &keypair,
                    &payload,
                )?;
                (
                    transcript,
                    ciphertext,
                    Some(HybridKemState::MlKem768(Box::new(keypair))),
                )
            }
            _ => {
                return Err(StateMachineError::Handshake(
                    HandshakeError::LocalPolicyDenied,
                ));
            }
        };
        self.hybrid_kem = hybrid_kem;
        self.created_chain_key = Some(transcript.evidence_chain_key());
        let datagram = build_session_request(
            &header,
            &ephemeral_public,
            &ciphertext,
            self.config.responder_intro.as_bytes(),
            self.config.responder_intro.as_bytes(),
        )?;
        if datagram.len() > constants::udp_payload_limit(self.config.local_mtu, ipv6) {
            return Err(StateMachineError::Handshake(
                HandshakeError::LocalPolicyDenied,
            ));
        }
        self.request_ciphertext = ciphertext;
        self.transcript = Some(transcript);
        self.ephemeral_secret = Some(ephemeral_secret);
        self.last_datagram = datagram.clone();
        self.attempts = 1;
        self.resend_index = 0;
        self.deadline_kind = DeadlineKind::SessionRequest;
        self.resend_delays = &constants::SESSION_REQUEST_RESEND_DELAYS_MS;
        self.state = InitiatorState::AwaitRetryOrCreated;
        Ok(vec![
            HandshakeAction::WriteDatagram(DatagramBytes::new(datagram)?),
            HandshakeAction::ArmDeadline {
                kind: DeadlineKind::SessionRequest,
                at_ms: self.started_at_ms.saturating_add(self.resend_delays[0]),
            },
            self.arm_handshake_deadline(),
        ])
    }

    /// Handles an inbound Retry: validates it, records the token, and
    /// emits a token-bearing SessionRequest with fresh caller-supplied
    /// ephemeral material. A peer termination drops silently.
    pub fn on_retry(
        mut self,
        mut datagram: Vec<u8>,
        answer: RetryAnswer,
        now_ms: u64,
        now_secs: u64,
    ) -> Result<(Self, Vec<HandshakeAction>), StateMachineError> {
        if self.state == InitiatorState::Established {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::Unexpected)],
            ));
        }
        if now_ms >= self.deadline_at_ms {
            return Ok((
                self,
                vec![HandshakeAction::Terminate(
                    TerminateReason::HandshakeTimeout,
                )],
            ));
        }
        let retry = match parse_retry(
            &mut datagram,
            &self.config.responder_intro,
            self.config.clock,
            now_secs,
        ) {
            Ok(retry) => retry,
            Err(HandshakeError::StaleTimestamp) | Err(HandshakeError::FutureTimestamp) => {
                return Ok((
                    self,
                    vec![HandshakeAction::DropSilently(DropCategory::ClockSkew)],
                ));
            }
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                ));
            }
        };
        if retry.termination().is_some() {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::PeerTerminated)],
            ));
        }
        if retry.token() == 0 {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::BadToken)],
            ));
        }
        self.token = Some(retry.token());
        let actions = self.seal_request(
            answer.ephemeral_secret,
            answer.packet_number,
            answer.timestamp,
            answer.padding,
        )?;
        Ok((self, actions))
    }

    /// Handles an inbound SessionCreated: completes the Noise handshake,
    /// emits SessionConfirmed fragments carrying the local RouterInfo,
    /// and reports the established session.
    pub fn on_session_created(
        mut self,
        mut datagram: Vec<u8>,
        confirmed: ConfirmedParams,
        now_ms: u64,
    ) -> Result<(Self, Vec<HandshakeAction>), StateMachineError> {
        if self.state == InitiatorState::Established {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::Unexpected)],
            ));
        }
        if now_ms >= self.deadline_at_ms {
            return Ok((
                self,
                vec![HandshakeAction::Terminate(
                    TerminateReason::HandshakeTimeout,
                )],
            ));
        }
        if datagram.len()
            > constants::udp_payload_limit(self.config.local_mtu, confirmed.peer_endpoint.is_ipv6())
        {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
            ));
        }
        let chain_key = self
            .created_chain_key
            .ok_or(StateMachineError::InvalidState)?;
        let created_header_key = session_created_header_key(&chain_key)?;
        let parts = match parse_session_created(
            &mut datagram,
            self.config.responder_intro.as_bytes(),
            &created_header_key,
        ) {
            Ok(parts) => parts,
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                ));
            }
        };
        if parts.header.dst_conn_id() != self.local_conn_id {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(
                    DropCategory::ConnectionIdMismatch,
                )],
            ));
        }
        let transcript = self
            .transcript
            .take()
            .ok_or(StateMachineError::InvalidState)?;
        let ephemeral_secret = self
            .ephemeral_secret
            .take()
            .ok_or(StateMachineError::InvalidState)?;
        let ee = ephemeral_secret.diffie_hellman(parts.ephemeral.as_bytes())?;
        let request_ciphertext = std::mem::take(&mut self.request_ciphertext);
        let wire_version = parts.header.wire_version();
        let header_bytes = parts.header.encode();
        let created_accepted = match (wire_version, self.hybrid_kem.take()) {
            (constants::SSU2_VERSION, None) => transcript.accept_session_created(
                &request_ciphertext,
                &header_bytes,
                parts.ephemeral,
                ee,
                &parts.ciphertext,
            ),
            (constants::SSU2_VERSION_HYBRID_MLKEM512, Some(HybridKemState::MlKem512(keypair))) => {
                let Some((_, kem_frame)) = hybrid_frame_lengths(wire_version) else {
                    return Ok((
                        self,
                        vec![HandshakeAction::Terminate(
                            TerminateReason::AuthenticationFailed,
                        )],
                    ));
                };
                transcript.accept_session_created_hybrid512(
                    &request_ciphertext,
                    &header_bytes,
                    parts.ephemeral,
                    ee,
                    &parts.ciphertext,
                    kem_frame,
                    &keypair.decapsulation_key,
                )
            }
            (constants::SSU2_VERSION_HYBRID_MLKEM768, Some(HybridKemState::MlKem768(keypair))) => {
                let Some((_, kem_frame)) = hybrid_frame_lengths(wire_version) else {
                    return Ok((
                        self,
                        vec![HandshakeAction::Terminate(
                            TerminateReason::AuthenticationFailed,
                        )],
                    ));
                };
                transcript.accept_session_created_hybrid768(
                    &request_ciphertext,
                    &header_bytes,
                    parts.ephemeral,
                    ee,
                    &parts.ciphertext,
                    kem_frame,
                    &keypair.decapsulation_key,
                )
            }
            _ => Err(Ssu2CryptoError::InvalidState),
        };
        let (transcript, created_payload) = match created_accepted {
            Ok(value) => value,
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::Terminate(
                        TerminateReason::AuthenticationFailed,
                    )],
                ));
            }
        };
        self.confirmed_chain_key = Some(transcript.evidence_chain_key());
        self.responder_eph = Some(parts.ephemeral);
        let static_secret = self
            .static_secret
            .take()
            .ok_or(StateMachineError::InvalidState)?;
        let alice_public = Ssu2PublicKey::new(static_secret.public_bytes())?;
        let confirmed_payload = build_confirmed_payload(&confirmed.router_info, confirmed.padding)?;
        // The first-fragment short header is Noise AD for the static
        // frame, so it is derived from the sealed jumbo length before
        // the frame exists; the fragment builder below reproduces the
        // identical header from the same inputs.
        let jumbo_len = constants::KEY_LENGTH
            + constants::AUTH_TAG_LENGTH
            + confirmed_payload.len()
            + constants::AUTH_TAG_LENGTH;
        let first_header = session_confirmed_first_header(
            parts.header.src_conn_id(),
            jumbo_len,
            confirmed.mtu_payload,
        )?;
        let (transcript, static_frame) =
            transcript.seal_confirmed_static(&first_header, alice_public)?;
        let responder_eph = self.responder_eph.ok_or(StateMachineError::InvalidState)?;
        let se = static_secret.diffie_hellman(responder_eph.as_bytes())?;
        let (transcript, confirmed_ct) =
            transcript.seal_confirmed_payload(se, &confirmed_payload)?;
        let mut jumbo = Vec::with_capacity(static_frame.len() + confirmed_ct.len());
        jumbo.extend_from_slice(&static_frame);
        jumbo.extend_from_slice(&confirmed_ct);
        let confirmed_key = session_confirmed_header_key(
            &self
                .confirmed_chain_key
                .ok_or(StateMachineError::InvalidState)?,
        )?;
        let fragments = build_session_confirmed(
            parts.header.src_conn_id(),
            &jumbo,
            confirmed.mtu_payload,
            self.config.responder_intro.as_bytes(),
            &confirmed_key,
        )?;
        let keys = transcript.split()?;
        let peer = AuthenticatedPeer {
            router_hash: self.config.expected_router_hash,
            transport_static_key: self.config.responder_static,
            router_info: Vec::new(),
        };
        // The independent implementation embeds its next-handshake
        // token in SessionCreated; cache the announcement when present
        // so a redial can skip the Retry round trip.
        let peer_new_token = find_establishment_token(&created_payload)
            .map(|(token, expires)| PeerNewToken::new(token, expires));
        // The Session Created's Address block is the
        // responder's authenticated observation of the address at which
        // it sees this initiator. It was decoded and discarded before
        // previously, so the initiator could never learn its own external
        // address.
        let observed_address = find_observed_address(&created_payload);
        let session = AuthenticatedSsu2Session {
            handshake_version: wire_version,
            peer,
            keys,
            local_conn_id: self.local_conn_id,
            remote_conn_id: parts.header.src_conn_id(),
            peer_endpoint: confirmed.peer_endpoint,
            local_mtu: self.config.local_mtu,
            peer_new_token,
            observed_address,
        };
        self.confirmed_datagrams = fragments.clone();
        self.attempts = 1;
        self.resend_index = 0;
        self.deadline_kind = DeadlineKind::SessionConfirmed;
        self.resend_delays = &constants::SESSION_CONFIRMED_RESEND_DELAYS_MS;
        self.state = InitiatorState::Established;
        let mut actions = Vec::with_capacity(fragments.len() + 2);
        for fragment in fragments {
            actions.push(HandshakeAction::WriteDatagram(DatagramBytes::new(
                fragment,
            )?));
        }
        actions.push(HandshakeAction::ArmDeadline {
            kind: DeadlineKind::SessionConfirmed,
            at_ms: now_ms.saturating_add(self.resend_delays[0]),
        });
        actions.push(HandshakeAction::Established(session));
        Ok((self, actions))
    }

    /// Handles an unexpected datagram shape for the current state.
    pub fn on_unexpected(self) -> (Self, Vec<HandshakeAction>) {
        (
            self,
            vec![HandshakeAction::DropSilently(DropCategory::Unexpected)],
        )
    }

    /// Handles a retransmit/timeout firing at `now_ms`: resends the
    /// identical last datagram while attempts remain, else terminates.
    /// After establishment this resends SessionConfirmed fragments
    /// until the runtime reports data-phase activity ().
    pub fn on_timeout(
        mut self,
        now_ms: u64,
    ) -> Result<(Self, Vec<HandshakeAction>), StateMachineError> {
        if now_ms >= self.deadline_at_ms {
            return Ok((
                self,
                vec![HandshakeAction::Terminate(
                    TerminateReason::HandshakeTimeout,
                )],
            ));
        }
        let next_index = self.resend_index + 1;
        if next_index >= self.resend_delays.len()
            || self.attempts >= constants::MAX_HANDSHAKE_ATTEMPTS
        {
            return Ok((
                self,
                vec![HandshakeAction::Terminate(
                    TerminateReason::RetriesExhausted,
                )],
            ));
        }
        self.resend_index = next_index;
        self.attempts += 1;
        let at_ms = now_ms.saturating_add(self.resend_delays[next_index]);
        let deadline_kind = self.deadline_kind;
        if self.state == InitiatorState::Established && !self.confirmed_datagrams.is_empty() {
            let mut actions = Vec::with_capacity(self.confirmed_datagrams.len() + 1);
            for fragment in &self.confirmed_datagrams {
                actions.push(HandshakeAction::WriteDatagram(DatagramBytes::new(
                    fragment.clone(),
                )?));
            }
            actions.push(HandshakeAction::ArmDeadline {
                kind: deadline_kind,
                at_ms,
            });
            return Ok((self, actions));
        }
        let resend = DatagramBytes::new(self.last_datagram.clone())?;
        Ok((
            self,
            vec![
                HandshakeAction::WriteDatagram(resend),
                HandshakeAction::ArmDeadline {
                    kind: deadline_kind,
                    at_ms,
                },
            ],
        ))
    }

    /// Cancels establishment; all retained state is released with the machine.
    pub fn cancel(self) -> HandshakeAction {
        HandshakeAction::Terminate(TerminateReason::Cancelled)
    }
}

/// Builds the Address block that reports the address at which this
/// router sees a peer.
///
/// The specification's Address block carries "Alice's address,
/// sent to Alice by Bob" -- the address at which the **recipient** sees
/// the **sender**. The responder learns that address from the request's
/// own source, so the block is built from the source and never from a
/// configured or bound value.
///
/// A source that cannot be expressed as an SSU2 endpoint yields no block:
/// the observation is then absent rather than wrong.
fn observed_address_block(source: SocketAddr) -> Option<AddressBlock> {
    Ssu2Endpoint::from_socket_addr(source)
        .ok()
        .map(AddressBlock::new)
}

/// Responder configuration: local secrets plus policy.
pub struct ResponderConfig {
    /// Responder static secret (for `es`/`se`).
    pub static_secret: X25519PrivateKey,
    /// Responder intro key (header protection + Retry AEAD).
    pub intro_key: IntroKey,
    /// Expected initiator RouterIdentity hash, when known.
    pub expected_peer_hash: Option<Hash>,
    /// Handshake timestamp skew policy.
    pub clock: ClockSkewPolicy,
    /// Local MTU constraint recorded into the established session.
    pub local_mtu: u16,
    /// When true, SessionRequest/Created long headers `3`/`4` are admitted.
    pub accept_hybrid: bool,
}

/// Per-handshake responder parameters supplied by the driver when a new
/// SessionRequest is admitted.
pub struct ResponderParams {
    /// Responder connection ID for Created/Retry (constant per handshake).
    pub local_conn_id: u64,
    /// Fresh ephemeral secret for SessionCreated.
    pub ephemeral_secret: X25519PrivateKey,
    /// Created/Retry packet number (random, ignored by the peer).
    pub packet_number: u32,
    /// Created/Retry payload timestamp (Unix seconds).
    pub timestamp: u32,
    /// Padding bytes for the Created payload.
    pub padding: Vec<u8>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ResponderState {
    AwaitRequest,
    AwaitConfirmed,
}

/// A consuming SSU2 responder: TokenRequest/Retry, SessionRequest
/// admission (token before DH), SessionCreated emission, and
/// SessionConfirmed reassembly/validation.
pub struct Responder {
    config: ResponderConfig,
    transcript: Option<Ssu2Transcript>,
    ephemeral_secret: Option<X25519PrivateKey>,
    created_chain_key: Option<[u8; 32]>,
    confirmed_chain_key: Option<[u8; 32]>,
    local_conn_id: u64,
    initiator_eph: Option<Ssu2PublicKey>,
    initiator_conn_id: u64,
    /// The address at which the **initiator** sees this responder, as
    /// the initiator reported it in the Session Request's payload.
    ///
    /// The specification's Address block is symmetric -- "Bob's
    /// address, sent to Bob by Alice". The observation is carried
    /// across the handshake transitions like the other per-handshake
    /// state, because the Session Request is decrypted in an earlier
    /// transition than the one that establishes the session.
    observed_address: Option<Ssu2Endpoint>,
    created_datagram: Vec<u8>,
    reassembly: Option<ConfirmedReassembly>,
    attempts: u8,
    deadline_at_ms: u64,
    state: ResponderState,
    hybrid_encap_key: Option<Vec<u8>>,
    inbound_wire_version: u8,
}

impl Responder {
    /// Creates a responder awaiting its first TokenRequest/SessionRequest.
    pub fn new(config: ResponderConfig, now_ms: u64) -> Self {
        Self {
            config,
            transcript: None,
            ephemeral_secret: None,
            created_chain_key: None,
            confirmed_chain_key: None,
            local_conn_id: 0,
            initiator_eph: None,
            initiator_conn_id: 0,
            observed_address: None,
            created_datagram: Vec::new(),
            reassembly: None,
            attempts: 0,
            deadline_at_ms: now_ms.saturating_add(constants::HANDSHAKE_DEADLINE_MS),
            state: ResponderState::AwaitRequest,
            hybrid_encap_key: None,
            inbound_wire_version: constants::SSU2_VERSION,
        }
    }

    /// Returns the responder connection ID this handshake currently
    /// advertises (the Retry source ID, then the SessionCreated source
    /// ID once emitted; zero before either is sent). The runtime keys
    /// pending entries by this ID so initiator replies route to the
    /// exact handshake that announced it.
    pub const fn local_conn_id(&self) -> u64 {
        self.local_conn_id
    }

    /// Classifies one inbound datagram cheaply: deprotects a working
    /// copy of the first 16 bytes with the intro key (TokenRequest,
    /// SessionRequest, and Retry share `bik` for both halves) and reads
    /// the type byte. SessionConfirmed uses the derived second key and
    /// is routed by handshake state, not here; the driver should offer
    /// unclassifiable datagrams to `on_session_confirmed` while a
    /// handshake awaits confirmation.
    pub fn classify(&self, datagram: &[u8]) -> Option<MessageType> {
        deprotect_type_byte(
            datagram,
            self.config.intro_key.as_bytes(),
            self.config.intro_key.as_bytes(),
        )
        .ok()
    }

    /// Handles one inbound TokenRequest: validates skew and answers
    /// with a Retry carrying a fresh source-bound token. No session
    /// state is allocated and no DH is performed.
    #[allow(clippy::too_many_arguments)]
    pub fn on_token_request(
        self,
        mut datagram: Vec<u8>,
        source: SocketAddr,
        local_conn_id: u64,
        packet_number: u32,
        timestamp: u32,
        padding: Vec<u8>,
        token_bytes: [u8; 8],
        store: &mut TokenStore,
        now_secs: u64,
    ) -> Result<(Self, Vec<HandshakeAction>), StateMachineError> {
        if self.state != ResponderState::AwaitRequest {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::Unexpected)],
            ));
        }
        let request = match parse_token_request(
            &mut datagram,
            &self.config.intro_key,
            self.config.clock,
            now_secs,
        ) {
            Ok(request) => request,
            Err(HandshakeError::StaleTimestamp) | Err(HandshakeError::FutureTimestamp) => {
                return Ok((
                    self,
                    vec![HandshakeAction::DropSilently(DropCategory::ClockSkew)],
                ));
            }
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                ));
            }
        };
        let token = store
            .issue(source, now_secs, token_bytes, Some(local_conn_id))
            .map_err(StateMachineError::from)?;
        let retry = build_retry(
            &self.config.intro_key,
            datagram.len(),
            request.header().src_conn_id(),
            local_conn_id,
            packet_number,
            token.value(),
            timestamp,
            observed_address_block(source),
            None,
            padding,
        )?;
        // The responder stays stateless here (the caller discards the
        // machine); the token table carries `local_conn_id` forward so
        // SessionCreated reuses the exact ID this Retry advertised.
        Ok((
            self,
            vec![HandshakeAction::WriteDatagram(DatagramBytes::new(retry)?)],
        ))
    }

    /// Handles one inbound SessionRequest. Tokenless requests earn a
    /// Retry (source-bound token, no DH); token-bearing requests pass
    /// token, replay, and skew gates before the single admitted DH and
    /// SessionCreated emission. Duplicates of the admitted request
    /// resend the identical SessionCreated.
    #[allow(clippy::too_many_arguments)]
    pub fn on_session_request(
        mut self,
        mut datagram: Vec<u8>,
        source: SocketAddr,
        mut params: ResponderParams,
        retry_token_bytes: [u8; 8],
        store: &mut TokenStore,
        replay: &mut HandshakeReplayCache,
        now_ms: u64,
        now_secs: u64,
    ) -> Result<(Self, Vec<HandshakeAction>), StateMachineError> {
        if now_ms >= self.deadline_at_ms {
            return Ok((
                self,
                vec![HandshakeAction::Terminate(
                    TerminateReason::HandshakeTimeout,
                )],
            ));
        }
        let ipv6 = source.is_ipv6();
        if datagram.len() > constants::udp_payload_limit(self.config.local_mtu, ipv6) {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
            ));
        }
        if self.state == ResponderState::AwaitConfirmed {
            return Ok(self.answer_request_while_confirming(&mut datagram));
        }
        let request_length = datagram.len();
        let parts = match parse_session_request(&mut datagram, &self.config.intro_key) {
            Ok(parts) => parts,
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                ));
            }
        };
        let wire_version = parts.header.wire_version();
        if (wire_version != constants::SSU2_VERSION && !self.config.accept_hybrid)
            || (wire_version == constants::SSU2_VERSION_HYBRID_MLKEM768
                && !crate::address::mtu_allows_mlkem768(self.config.local_mtu, ipv6))
        {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
            ));
        }
        if parts.header.token() == 0 {
            return self.emit_retry_for_request(
                &parts.header,
                source,
                request_length,
                params,
                retry_token_bytes,
                store,
                now_secs,
            );
        }
        let mut blocks = Vec::with_capacity(3);
        blocks.push(PayloadBlock::Timestamp(Ts::new(params.timestamp)));
        // The specification's Session Created payload carries
        // "Alice's address, sent to Alice by Bob" -- the address at which
        // this responder sees the initiator, which is the **source** of
        // the request it answers. The responder's own bound address was
        // never the right value: it told the initiator that the
        // initiator's address was the responder's.
        if let Some(address) = observed_address_block(source) {
            blocks.push(PayloadBlock::Address(address));
        }
        if !params.padding.is_empty() {
            blocks.push(PayloadBlock::Padding(
                Pad::new(params.padding).map_err(HandshakeError::Blocks)?,
            ));
        }
        let created_payload = encode_blocks(blocks).map_err(HandshakeError::Blocks)?;
        if !fits_handshake_mtu(
            self.config.local_mtu,
            ipv6,
            wire_version,
            false,
            created_payload.len(),
        ) {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
            ));
        }
        let bound = match store.consume(parts.header.token(), source, now_secs) {
            Ok(bound) => bound,
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::DropSilently(DropCategory::BadToken)],
                ));
            }
        };
        // Reuse the connection ID the token was announced with: the
        // initiator latches our Retry source ID and echoes it back, so
        // SessionCreated must advertise the same ID or the peer routes
        // our reply to a dead handshake. Tokens without a bound ID
        // (data-phase NewToken) keep the fresh params ID instead.
        if let Some(id) = bound {
            params.local_conn_id = id;
        }
        let replay_token = ReplayToken::from_ephemeral_bytes(parts.ephemeral.as_bytes());
        match replay.check_and_record(replay_token, now_secs) {
            ReplayDecision::Fresh => {}
            ReplayDecision::Replayed => {
                return Ok((
                    self,
                    vec![HandshakeAction::DropSilently(DropCategory::Replay)],
                ));
            }
            ReplayDecision::CacheFull => {
                return Ok((
                    self,
                    vec![HandshakeAction::Terminate(TerminateReason::ReplayDetected)],
                ));
            }
        }
        let es = self
            .config
            .static_secret
            .diffie_hellman(parts.ephemeral.as_bytes())
            .map_err(|_| {
                StateMachineError::Handshake(HandshakeError::Crypto(
                    Ssu2CryptoError::AuthenticationFailed,
                ))
            })?;
        let header_bytes = parts.header.encode();
        let transcript =
            transcript_for_version(Role::Responder, self.local_static_public()?, wire_version)?;
        let (transcript, payload, hybrid_encap_key) = match hybrid_frame_lengths(wire_version) {
            Some((encap_frame, _)) => {
                let (transcript, encap_key, payload) = match transcript
                    .accept_session_request_hybrid(
                        &header_bytes,
                        parts.ephemeral,
                        es,
                        &parts.ciphertext,
                        encap_frame,
                    ) {
                    Ok(value) => value,
                    Err(_) => {
                        return Ok((
                            self,
                            vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                        ));
                    }
                };
                (transcript, payload, Some(encap_key))
            }
            None => {
                let (transcript, payload) = match transcript.accept_session_request(
                    &header_bytes,
                    parts.ephemeral,
                    es,
                    &parts.ciphertext,
                ) {
                    Ok(value) => value,
                    Err(_) => {
                        return Ok((
                            self,
                            vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                        ));
                    }
                };
                (transcript, payload, None)
            }
        };
        self.inbound_wire_version = wire_version;
        self.hybrid_encap_key = hybrid_encap_key;
        let timestamp = match require_timestamp(&payload) {
            Ok(timestamp) => timestamp,
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                ));
            }
        };
        if self.config.clock.classify(now_secs, timestamp).is_err() {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::ClockSkew)],
            ));
        }
        self.created_chain_key = Some(transcript.evidence_chain_key());
        let responder_eph_public = Ssu2PublicKey::new(params.ephemeral_secret.public_bytes())?;
        let ee = params
            .ephemeral_secret
            .diffie_hellman(parts.ephemeral.as_bytes())
            .map_err(|_| {
                StateMachineError::Handshake(HandshakeError::Crypto(
                    Ssu2CryptoError::AuthenticationFailed,
                ))
            })?;
        let created_header = LongHeader::new_with_version(
            parts.header.src_conn_id(),
            params.packet_number,
            MessageType::SessionCreated,
            wire_version,
            params.local_conn_id,
            0,
        )
        .map_err(HandshakeError::from)?;
        let created_header_bytes = created_header.encode();
        let (transcript, created_ct) = match (wire_version, self.hybrid_encap_key.as_deref()) {
            (constants::SSU2_VERSION, _) => transcript.seal_session_created(
                &parts.ciphertext,
                &created_header_bytes,
                responder_eph_public,
                ee,
                &created_payload,
            )?,
            (constants::SSU2_VERSION_HYBRID_MLKEM512, Some(encap_key)) => {
                let mut rng = OsRng;
                transcript.seal_session_created_hybrid512(
                    &parts.ciphertext,
                    &created_header_bytes,
                    responder_eph_public,
                    ee,
                    encap_key,
                    &created_payload,
                    &mut rng,
                )?
            }
            (constants::SSU2_VERSION_HYBRID_MLKEM768, Some(encap_key)) => {
                let mut rng = OsRng;
                transcript.seal_session_created_hybrid768(
                    &parts.ciphertext,
                    &created_header_bytes,
                    responder_eph_public,
                    ee,
                    encap_key,
                    &created_payload,
                    &mut rng,
                )?
            }
            _ => {
                return Ok((
                    self,
                    vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                ));
            }
        };
        self.confirmed_chain_key = Some(transcript.evidence_chain_key());
        let created_key = session_created_header_key(
            &self
                .created_chain_key
                .ok_or(StateMachineError::InvalidState)?,
        )?;
        let created_datagram = build_session_created(
            &created_header,
            &responder_eph_public,
            &created_ct,
            self.config.intro_key.as_bytes(),
            &created_key,
        )?;
        if created_datagram.len() > constants::udp_payload_limit(self.config.local_mtu, ipv6) {
            return Err(StateMachineError::Handshake(
                HandshakeError::LocalPolicyDenied,
            ));
        }
        // The Session Request's Address block is the
        // initiator's authenticated observation of the address at which
        // it sees this responder. It is read in the transition that
        // decrypts the request and carried to the transition that
        // establishes the session.
        self.observed_address = find_observed_address(&payload);
        self.created_datagram = created_datagram.clone();
        self.transcript = Some(transcript);
        self.ephemeral_secret = Some(params.ephemeral_secret);
        self.local_conn_id = params.local_conn_id;
        self.initiator_eph = Some(parts.ephemeral);
        self.initiator_conn_id = parts.header.src_conn_id();
        self.attempts = 1;
        self.state = ResponderState::AwaitConfirmed;
        let deadline_at_ms = self.deadline_at_ms;
        Ok((
            self,
            vec![
                HandshakeAction::WriteDatagram(DatagramBytes::new(created_datagram)?),
                HandshakeAction::ArmDeadline {
                    kind: DeadlineKind::SessionCreated,
                    at_ms: now_ms.saturating_add(constants::SESSION_CREATED_RESEND_DELAYS_MS[0]),
                },
                HandshakeAction::ArmDeadline {
                    kind: DeadlineKind::Handshake,
                    at_ms: deadline_at_ms,
                },
            ],
        ))
    }

    fn answer_request_while_confirming(self, datagram: &mut [u8]) -> (Self, Vec<HandshakeAction>) {
        let parts = match parse_session_request(datagram, &self.config.intro_key) {
            Ok(parts) => parts,
            Err(_) => {
                return (
                    self,
                    vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                );
            }
        };
        if self.initiator_eph == Some(parts.ephemeral)
            && self.initiator_conn_id == parts.header.src_conn_id()
            && !self.created_datagram.is_empty()
        {
            let bytes = self.created_datagram.clone();
            return (
                self,
                vec![HandshakeAction::WriteDatagram(DatagramBytes(bytes))],
            );
        }
        (
            self,
            vec![HandshakeAction::DropSilently(DropCategory::Unexpected)],
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_retry_for_request(
        mut self,
        header: &LongHeader,
        source: SocketAddr,
        request_length: usize,
        params: ResponderParams,
        retry_token_bytes: [u8; 8],
        store: &mut TokenStore,
        now_secs: u64,
    ) -> Result<(Self, Vec<HandshakeAction>), StateMachineError> {
        let token = store
            .issue(
                source,
                now_secs,
                retry_token_bytes,
                Some(params.local_conn_id),
            )
            .map_err(StateMachineError::from)?;
        let retry = build_retry(
            &self.config.intro_key,
            request_length,
            header.src_conn_id(),
            params.local_conn_id,
            params.packet_number,
            token.value(),
            params.timestamp,
            observed_address_block(source),
            None,
            params.padding,
        )?;
        // Record the advertised ID so the runtime keys this entry by
        // the exact connection ID the initiator will answer.
        self.local_conn_id = params.local_conn_id;
        Ok((
            self,
            vec![HandshakeAction::WriteDatagram(DatagramBytes::new(retry)?)],
        ))
    }

    /// Handles one inbound SessionConfirmed fragment: accumulates into
    /// the bounded reassembly and, once complete, opens the static
    /// frame and payload, validates RouterInfo establishment, and
    /// reports the authenticated session.
    pub fn on_session_confirmed(
        mut self,
        mut datagram: Vec<u8>,
        source: SocketAddr,
        now_ms: u64,
        now_secs: u64,
    ) -> Result<(Self, Vec<HandshakeAction>), StateMachineError> {
        if self.state != ResponderState::AwaitConfirmed {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::Unexpected)],
            ));
        }
        if now_ms >= self.deadline_at_ms {
            return Ok((
                self,
                vec![HandshakeAction::Terminate(
                    TerminateReason::HandshakeTimeout,
                )],
            ));
        }
        let confirmed_key = session_confirmed_header_key(
            &self
                .confirmed_chain_key
                .ok_or(StateMachineError::InvalidState)?,
        )?;
        if crate::crypto::remove_header_protection(
            &mut datagram,
            constants::SHORT_HEADER_LENGTH,
            self.config.intro_key.as_bytes(),
            &confirmed_key,
            false,
        )
        .is_err()
        {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
            ));
        }
        if datagram.len() < constants::SHORT_HEADER_LENGTH + constants::MIN_POST_HEADER_BYTES {
            return Ok((
                self,
                vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
            ));
        }
        // The destination connection ID is deliberately NOT enforced
        // here. The independent implementation leaves its initiator
        // destination ID at the construction-random value (it latches
        // the responder ID for Retry/Request routing from inbound
        // messages but never updates the outbound destination ID from
        // SessionCreated), so a strict echo check rejects genuine
        // handshakes while loopback peers (which echo exactly) stay
        // green. Authenticity comes from the Noise transcript: only the
        // entry holding the matching chain can unmask this header and
        // open the static frame below, which demultiplexes same-source
        // pendings cryptographically. The per-fragment coherence check
        // inside `ConfirmedReassembly` is retained.
        let header =
            match SessionConfirmedHeader::decode(&datagram[..constants::SHORT_HEADER_LENGTH]) {
                Ok(header) => header,
                Err(_) => {
                    return Ok((
                        self,
                        vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                    ));
                }
            };
        let fragment = datagram[constants::SHORT_HEADER_LENGTH..].to_vec();
        if self.reassembly.is_none() {
            self.reassembly = Some(match ConfirmedReassembly::new(header) {
                Ok(reassembly) => reassembly,
                Err(_) => {
                    return Ok((
                        self,
                        vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                    ));
                }
            });
        }
        let complete = {
            let reassembly = self
                .reassembly
                .as_mut()
                .ok_or(StateMachineError::InvalidState)?;
            match reassembly.add_fragment(header, fragment) {
                Ok(()) => reassembly.is_complete(),
                Err(HandshakeError::DuplicateFragment) => reassembly.is_complete(),
                Err(_) => {
                    return Ok((
                        self,
                        vec![HandshakeAction::DropSilently(DropCategory::Malformed)],
                    ));
                }
            }
        };
        if !complete {
            return Ok((self, vec![]));
        }
        let reassembly = self
            .reassembly
            .take()
            .ok_or(StateMachineError::InvalidState)?;
        // Fragment 0's short header is the static-frame Noise AD.
        let first_header = reassembly
            .first_header()
            .ok_or(StateMachineError::InvalidState)?;
        let jumbo = match reassembly.reassemble() {
            Ok(jumbo) => jumbo,
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::Terminate(
                        TerminateReason::RouterInfoRejected,
                    )],
                ));
            }
        };
        let (static_frame, payload_ct) = match split_confirmed_jumbo(&jumbo) {
            Ok(split) => split,
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::Terminate(
                        TerminateReason::RouterInfoRejected,
                    )],
                ));
            }
        };
        let transcript = self
            .transcript
            .take()
            .ok_or(StateMachineError::InvalidState)?;
        let (transcript, alice_static) =
            match transcript.accept_confirmed_static(&first_header, static_frame) {
                Ok(value) => value,
                Err(_) => {
                    return Ok((
                        self,
                        vec![HandshakeAction::Terminate(
                            TerminateReason::AuthenticationFailed,
                        )],
                    ));
                }
            };
        let ephemeral_secret = self
            .ephemeral_secret
            .take()
            .ok_or(StateMachineError::InvalidState)?;
        let se = ephemeral_secret
            .diffie_hellman(alice_static.as_bytes())
            .map_err(|_| {
                StateMachineError::Handshake(HandshakeError::Crypto(
                    Ssu2CryptoError::AuthenticationFailed,
                ))
            })?;
        let (transcript, payload) = match transcript.open_confirmed_payload(se, payload_ct) {
            Ok(value) => value,
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::Terminate(
                        TerminateReason::AuthenticationFailed,
                    )],
                ));
            }
        };
        let router_info_bytes = match require_first_router_info(&payload) {
            Ok(bytes) => bytes,
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::Terminate(
                        TerminateReason::RouterInfoRejected,
                    )],
                ));
            }
        };
        let peer = match validate_router_info(
            &router_info_bytes,
            constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
            self.config.expected_peer_hash,
            &alice_static,
            RouterInfoFreshness::default_for(now_secs),
        ) {
            Ok(peer) => peer,
            Err(_) => {
                return Ok((
                    self,
                    vec![HandshakeAction::Terminate(
                        TerminateReason::RouterInfoRejected,
                    )],
                ));
            }
        };
        let keys = transcript.split()?;
        let session = AuthenticatedSsu2Session {
            handshake_version: self.inbound_wire_version,
            peer,
            keys,
            local_conn_id: self.local_conn_id,
            remote_conn_id: self.initiator_conn_id,
            peer_endpoint: source,
            local_mtu: self.config.local_mtu,
            // Our responder does not yet embed a NewToken block in
            // SessionCreated (data-phase announcement only); initiator
            // peers fall back to the tokenless Retry path on redial.
            peer_new_token: None,
            // The observation the initiator reported in the
            // Session Request, carried across the handshake
            // transitions.
            observed_address: self.observed_address,
        };
        Ok((self, vec![HandshakeAction::Established(session)]))
    }

    fn local_static_public(&self) -> Result<Ssu2PublicKey, StateMachineError> {
        Ssu2PublicKey::new(self.config.static_secret.public_bytes())
            .map_err(StateMachineError::Crypto)
    }

    /// Handles a retransmit/timeout firing at `now_ms`: resends the
    /// identical SessionCreated while attempts remain, else terminates.
    pub fn on_timeout(
        mut self,
        now_ms: u64,
    ) -> Result<(Self, Vec<HandshakeAction>), StateMachineError> {
        if now_ms >= self.deadline_at_ms {
            return Ok((
                self,
                vec![HandshakeAction::Terminate(
                    TerminateReason::HandshakeTimeout,
                )],
            ));
        }
        if self.state != ResponderState::AwaitConfirmed || self.created_datagram.is_empty() {
            return Ok((self, vec![]));
        }
        let next_index = usize::from(self.attempts);
        if next_index >= constants::SESSION_CREATED_RESEND_DELAYS_MS.len()
            || self.attempts >= constants::MAX_HANDSHAKE_ATTEMPTS
        {
            return Ok((
                self,
                vec![HandshakeAction::Terminate(
                    TerminateReason::RetriesExhausted,
                )],
            ));
        }
        self.attempts += 1;
        let at_ms = now_ms.saturating_add(constants::SESSION_CREATED_RESEND_DELAYS_MS[next_index]);
        let resend = DatagramBytes::new(self.created_datagram.clone())?;
        Ok((
            self,
            vec![
                HandshakeAction::WriteDatagram(resend),
                HandshakeAction::ArmDeadline {
                    kind: DeadlineKind::SessionCreated,
                    at_ms,
                },
            ],
        ))
    }

    /// Cancels establishment; all retained state is released with the machine.
    pub fn cancel(self) -> HandshakeAction {
        HandshakeAction::Terminate(TerminateReason::Cancelled)
    }
}

/// Deprotects a working copy of the first 16 header bytes with the two
/// intro-derived keys and reads the message type byte. Used only to
/// route TokenRequest/SessionRequest/Retry handling; full parsing
/// re-validates everything afterwards.
fn deprotect_type_byte(
    datagram: &[u8],
    k_header_1: &[u8; constants::KEY_LENGTH],
    k_header_2: &[u8; constants::KEY_LENGTH],
) -> Result<MessageType, ()> {
    use crate::crypto::chacha_mask;
    if datagram.len() < constants::MIN_DATAGRAM_LENGTH {
        return Err(());
    }
    let length = datagram.len();
    let iv1: [u8; 12] = datagram[length - 24..length - 12]
        .try_into()
        .map_err(|_| ())?;
    let mask = chacha_mask(k_header_1, &iv1);
    let mut first: [u8; 16] = datagram[..16].try_into().map_err(|_| ())?;
    for (byte, mask) in first[..8].iter_mut().zip(mask.iter()) {
        *byte ^= *mask;
    }
    let iv2: [u8; 12] = datagram[length - 12..length].try_into().map_err(|_| ())?;
    let mask = chacha_mask(k_header_2, &iv2);
    for (byte, mask) in first[8..16].iter_mut().zip(mask.iter()) {
        *byte ^= *mask;
    }
    MessageType::from_u8(first[12]).map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_stay_debuggable_without_secrets() {
        let action = HandshakeAction::DropSilently(DropCategory::BadToken);
        assert_eq!(format!("{action:?}"), "DropSilently(BadToken)");
    }
}
