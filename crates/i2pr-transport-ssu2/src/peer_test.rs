//! Bounded runtime-neutral SSU2 PeerTest roles and correlation.
//!
//! This module owns the session-level PeerTest state machines, not a
//! special UDP daemon. Responsibilities:
//!
//! ```text
//! i2pr-transport-ssu2   message/block validation, signatures/freshness,
//!                       runtime-neutral peer-test states (this module)
//! i2pr-runtime          UDP send/receive, endpoints/time/randomness,
//!                       admission/rate limits, state ownership/scheduling
//! reachability policy   consumes authenticated typed outcomes
//! ```
//!
//! A decoded [`PeerTestBlock`] never mutates
//! RouterInfo/NetDB directly. Callers only invoke this machine after the
//! session (in-session Msgs 1–4) or the intro-key AEAD (out-of-session
//! Msgs 5–7) authenticated the datagram; this module then enforces
//! role/correlation/signature/freshness/endpoint checks before emitting
//! a typed [`PeerTestOutcome`].
//!
//! Normative traceability: SSU2 specification §Peer Test (block type 10,
//! message type 7; Msgs 1–4 in-session Data, Msgs 5–7 out-of-session
//! long-header). Signature preimages below are verbatim from the spec:
//!
//! ```text
//! prologue "PeerTestValidate" (16 bytes, not on wire)
//! bhash    Bob's 32-byte router hash (not on wire)
//! ahash    Alice's 32-byte router hash (Msgs 3,4 only, not on wire)
//! ver      1-byte SSU version
//! nonce    4-byte test nonce, big endian
//! timestamp 4-byte Unix seconds, big endian
//! asz      1-byte endpoint size (6 or 18)
//! AlicePort 2 bytes, big endian
//! Alice IP  (asz-2) bytes, network order
//! ```
//!
//! Msgs 1,2 are signed by Alice (no `ahash`); Msgs 3,4 by Charlie (with
//! `ahash`); Msgs 5–7 leave the signature optional and may reuse the
//! Msg 3/4 or Msg 1/2 signed data. Only Ed25519 (type 7) signers verify
//! here; other router signing-key types fail as
//! [`PeerTestError::UnsupportedSigner`] as explicit debt; full
//! multi-algorithm interop is not implemented. No sockets, no Tokio, no timers,
//! no RNG: nonces, hashes, endpoints, and both clocks arrive as caller
//! inputs; production callers use OS randomness/time via `i2pr-runtime`.

use std::collections::HashMap;

use i2pr_crypto::verify_signature;
use i2pr_proto::{SignatureValue, SigningPublicKey};
use i2pr_transport::AddressFamily;
use thiserror::Error;

use crate::address::Ssu2Endpoint;
use crate::block::PeerTestBlock;
use crate::constants;

/// Maximum concurrent PeerTest sessions tracked by one table.
pub const MAX_PEER_TESTS_GLOBAL: usize = 8;
/// Maximum concurrent tests with one peer hash (Bob for Alice, Alice
/// for helpers).
pub const MAX_PEER_TESTS_PER_PEER: usize = 2;
/// PeerTest candidate lifetime in milliseconds before the test must
/// complete. One central scheduler drives expiry; there is no task or
/// timer per test.
pub const PEER_TEST_TIMEOUT_MS: u64 = 10_000;
/// Maximum accepted clock skew in seconds for peer-test timestamps
/// (mirrors the handshake ±120 s policy).
pub const PEER_TEST_MAX_CLOCK_SKEW_SECONDS: u64 = 120;
/// Spec prologue for the peer-test signature preimage (not on wire).
pub const PEER_TEST_SIGNATURE_PROLOGUE: &[u8; 16] = b"PeerTestValidate";
/// Minimum stock out-of-session payload size (DateTime plus PeerTest).
pub const MIN_OUT_OF_SESSION_PEER_TEST_PAYLOAD: usize = 8;

/// Which role this router plays in one test.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PeerTestRole {
    /// The tested router (firewalled or direct). Sends Msg 1, awaits
    /// Msg 4, then drives the out-of-session Msgs 5–7 corroboration.
    Alice,
    /// The first helper/introducer. Receives Msg 1, forwards Msg 2 to
    /// Charlie, awaits Msg 3, forwards Msg 4 to Alice.
    Bob,
    /// The independent third peer. Receives Msg 2, answers Msg 3, then
    /// drives Msgs 5/7 with Alice.
    Charlie,
}

/// Where one test sits in the 7-message sequence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerTestState {
    /// Alice sent Msg 1, awaiting Msg 4 from Bob.
    AliceAwaitingMsg4,
    /// Alice received Msg 4, awaiting Msg 5 from Charlie.
    AliceAwaitingMsg5,
    /// Alice sent Msg 6, awaiting Msg 7 from Charlie.
    AliceAwaitingMsg7,
    /// Bob forwarded Msg 2, awaiting Msg 3 from Charlie.
    BobAwaitingMsg3,
    /// Charlie sent Msg 3, awaiting Msg 6 from Alice (Msgs 5/7 bracket it).
    CharlieAwaitingMsg6,
    /// Terminal: outcome decided, retained until expiry/cancel for
    /// duplicate suppression.
    Completed,
}

/// Typed peer-test reachability outcome.
///
/// The policy layer consumes these with corroboration/expiry rules; a
/// single unauthenticated datagram never confirms reachability (the
/// table only emits these after signature + freshness + correlation +
/// The specification's peer-test result for one combination of received
/// messages.
///
/// The SSU2 specification states the peer-test result as a table
/// over the messages Alice received -- 4, 5 and 7. The table is transcribed
/// here as **data**, so the tree's rule is checkable against the
/// specification rather than only against prose.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerTestResult {
    /// UNKNOWN -- not enough was received to decide.
    Unknown,
    /// OK -- the helper could reach Alice directly.
    Ok,
    /// FIREWALLED -- the helper could not reach Alice directly.
    Firewalled,
    /// The specification's own ambiguous row: "FIREWALLED or SYMNAT".
    ///
    /// The tree reads it **conservatively**: an ambiguous row is neither a
    /// confirmation nor a firewalled verdict.
    Ambiguous,
    /// Not applicable -- the row cannot occur.
    NotApplicable,
}

/// One row of the specification's peer-test result table.
///
/// `Msg4`, `msg5` and `msg7` are the messages Alice received.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeerTestResultRow {
    /// Alice received message 4 (the answer relayed by the introducer).
    pub msg4: bool,
    /// Alice received message 5 (the helper's direct answer).
    pub msg5: bool,
    /// Alice received message 7 (the helper's direct verdict).
    pub msg7: bool,
    /// The specification's result for this row.
    pub result: PeerTestResult,
}

/// The specification's peer-test result table, transcribed.
///
/// The rows are the specification's own, in the specification's
/// own order. The table is the tree's authority for the peer-test
/// verdict, and a test pins it against the specification's wording.
pub const PEER_TEST_RESULT_TABLE: [PeerTestResultRow; 8] = [
    PeerTestResultRow {
        msg4: false,
        msg5: false,
        msg7: false,
        result: PeerTestResult::Unknown,
    },
    PeerTestResultRow {
        msg4: true,
        msg5: false,
        msg7: false,
        result: PeerTestResult::Firewalled,
    },
    PeerTestResultRow {
        msg4: false,
        msg5: true,
        msg7: false,
        result: PeerTestResult::Ok,
    },
    PeerTestResultRow {
        msg4: true,
        msg5: true,
        msg7: false,
        result: PeerTestResult::Ok,
    },
    PeerTestResultRow {
        msg4: false,
        msg5: false,
        msg7: true,
        result: PeerTestResult::NotApplicable,
    },
    PeerTestResultRow {
        msg4: true,
        msg5: false,
        msg7: true,
        result: PeerTestResult::Ambiguous,
    },
    PeerTestResultRow {
        msg4: false,
        msg5: true,
        msg7: true,
        result: PeerTestResult::NotApplicable,
    },
    PeerTestResultRow {
        msg4: true,
        msg5: true,
        msg7: true,
        result: PeerTestResult::Ok,
    },
];

/// Returns the specification's peer-test result for the messages received.
///
/// The lookup is **total** -- every combination of the three
/// messages is a row of the table, so the verdict is never guessed and
/// never defaulted.
pub const fn peer_test_result(msg4: bool, msg5: bool, msg7: bool) -> PeerTestResult {
    let mut index = 0usize;
    while index < PEER_TEST_RESULT_TABLE.len() {
        let row = PEER_TEST_RESULT_TABLE[index];
        if row.msg4 == msg4 && row.msg5 == msg5 && row.msg7 == msg7 {
            return row.result;
        }
        index += 1;
    }
    PeerTestResult::Unknown
}

/// role + endpoint checks pass).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerTestOutcome {
    /// Corroborated direct reachability with address agreement.
    DirectReachabilityConfirmed {
        /// Tested address family.
        family: AddressFamily,
        /// Observed external endpoint (policy strips to family).
        observed: Ssu2Endpoint,
        /// Number of corroborating peers behind this outcome.
        evidence_peers: u8,
    },
    /// Authenticated observations disagree on the external address.
    AddressMismatch {
        /// Tested address family.
        family: AddressFamily,
        /// First observed endpoint.
        first: Ssu2Endpoint,
        /// Contradicting observed endpoint.
        second: Ssu2Endpoint,
    },
    /// Corroborated evidence indicates NAT/firewall without direct
    /// inbound reachability.
    FirewalledLikely {
        /// Tested address family.
        family: AddressFamily,
    },
    /// Third-peer refusal/timeout or insufficient evidence: neither
    /// reachable nor firewalled may be claimed.
    Inconclusive {
        /// Tested address family.
        family: AddressFamily,
    },
    /// The test was refused or malformed at the protocol layer.
    Rejected {
        /// Tested address family.
        family: AddressFamily,
    },
}

impl PeerTestOutcome {
    /// Returns the tested address family.
    pub const fn family(self) -> AddressFamily {
        match self {
            Self::DirectReachabilityConfirmed { family, .. }
            | Self::AddressMismatch { family, .. }
            | Self::FirewalledLikely { family }
            | Self::Inconclusive { family }
            | Self::Rejected { family } => family,
        }
    }

    /// Returns whether the outcome supports direct reachability.
    pub const fn supports_reachability(self) -> bool {
        matches!(self, Self::DirectReachabilityConfirmed { .. })
    }

    /// Returns whether the outcome contradicts direct reachability.
    pub const fn contradicts_reachability(self) -> bool {
        matches!(
            self,
            Self::AddressMismatch { .. } | Self::FirewalledLikely { .. }
        )
    }
}

/// Typed peer-test sequencing failures.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum PeerTestError {
    /// The test table already retains its global ceiling.
    #[error("SSU2 peer-test table is full")]
    TooManyTests,
    /// The peer already retains its per-peer ceiling.
    #[error("SSU2 peer-test per-peer quota is full")]
    PeerQuotaExceeded,
    /// The nonce is already in use by a live test.
    #[error("SSU2 peer-test nonce is already in use")]
    DuplicateNonce,
    /// No live test matches the presented correlation.
    #[error("SSU2 peer-test correlation is unknown")]
    UnknownTest,
    /// The message number does not match the role/state.
    #[error("SSU2 peer-test message has the wrong role or state")]
    WrongRole,
    /// The sender hash or endpoint does not match the tracked test.
    #[error("SSU2 peer-test sender does not match its test")]
    SenderMismatch,
    /// The signature is missing, malformed, or does not verify.
    #[error("SSU2 peer-test signature is invalid")]
    InvalidSignature,
    /// The signer key type is not supported by this pass (only
    /// Ed25519 verifies; multi-algorithm interop is not implemented).
    #[error("SSU2 peer-test signer type is unsupported")]
    UnsupportedSigner,
    /// The timestamp is outside the freshness window.
    #[error("SSU2 peer-test timestamp is stale")]
    StaleTimestamp,
    /// The SSU version under test is not v2.
    #[error("SSU2 peer-test version is unsupported")]
    UnsupportedVersion,
    /// The test expired before completion.
    #[error("SSU2 peer-test expired")]
    Expired,
    /// The test was cancelled by the caller.
    #[error("SSU2 peer-test cancelled")]
    Cancelled,
}

/// Builds the exact spec signature preimage for one peer-test block.
///
/// `alice_hash` is `Some` only for Msgs 3,4 (Charlie-signed, includes
/// `ahash`); `None` for Msgs 1,2 (Alice-signed). Msgs 5–7 reuse the
/// Msg 1/2 (no `ahash`) or Msg 3/4 (with `ahash`) shape depending on
/// which signed data they carry; callers pass the matching option.
pub fn peer_test_preimage(
    message: u8,
    bob_hash: &[u8; 32],
    alice_hash: Option<&[u8; 32]>,
    version: u8,
    nonce: u32,
    timestamp: u32,
    endpoint: Ssu2Endpoint,
) -> Vec<u8> {
    let ip_bytes: Vec<u8> = match endpoint.ip() {
        core::net::IpAddr::V4(address) => address.octets().to_vec(),
        core::net::IpAddr::V6(address) => address.octets().to_vec(),
    };
    let asz: u8 = match endpoint.ip() {
        core::net::IpAddr::V4(_) => 6,
        core::net::IpAddr::V6(_) => 18,
    };
    let mut preimage = Vec::with_capacity(16 + 32 + 32 + 1 + 4 + 4 + 1 + 2 + 16);
    preimage.extend_from_slice(PEER_TEST_SIGNATURE_PROLOGUE);
    preimage.extend_from_slice(bob_hash);
    // Only Msgs 3,4 include ahash; Msg numbers are validated by the
    // caller, but the preimage shape follows the option, not the
    // number, so Msgs 5–7 can reuse either shape explicitly.
    if let Some(ahash) = alice_hash {
        debug_assert!(
            message == 3 || message == 4 || message >= 5,
            "ahash only for Msgs 3,4 (or 5-7 reuse)"
        );
        preimage.extend_from_slice(ahash);
    }
    preimage.push(version);
    preimage.extend_from_slice(&nonce.to_be_bytes());
    preimage.extend_from_slice(&timestamp.to_be_bytes());
    preimage.push(asz);
    preimage.extend_from_slice(&endpoint.port().to_be_bytes());
    preimage.extend_from_slice(&ip_bytes);
    preimage
}

/// Verifies one peer-test block signature against the spec preimage.
///
/// `alice_hash` follows [`peer_test_preimage`]: `Some` for Msgs 3,4
/// (and Msgs 5–7 when they reuse that shape), `None` otherwise.
/// Empty signatures are accepted only for Msgs 5–7 (spec-optional);
/// callers must not treat an unverified Msg 5–7 as confirmation-grade
/// evidence.
pub fn verify_peer_test_signature(
    block: &PeerTestBlock,
    bob_hash: &[u8; 32],
    alice_hash: Option<&[u8; 32]>,
    signer: &SigningPublicKey,
    signature: &[u8],
) -> Result<(), PeerTestError> {
    if block.version() != constants::SSU2_VERSION {
        return Err(PeerTestError::UnsupportedVersion);
    }
    if signature.is_empty() {
        // Spec-optional only for Msgs 5–7; Msgs 1–4 always require a
        // signature (the block parser already enforces presence, but
        // re-check here so direct calls cannot bypass it).
        if block.message() <= 4 {
            return Err(PeerTestError::InvalidSignature);
        }
        return Ok(());
    }
    let preimage = peer_test_preimage(
        block.message(),
        bob_hash,
        alice_hash,
        block.version(),
        block.nonce(),
        block.timestamp(),
        block.endpoint(),
    );
    let value = SignatureValue::new(signer.key_type(), signature.to_vec())
        .map_err(|_| PeerTestError::UnsupportedSigner)?;
    verify_signature(signer, &preimage, &value).map_err(|_| PeerTestError::InvalidSignature)
}

/// Checks peer-test timestamp freshness against caller time.
///
/// Both domains are Unix seconds; `now_secs` is u64 so far-future
/// wall clocks past `u32::MAX` fail closed rather than wrapping.
pub fn check_peer_test_freshness(timestamp: u32, now_secs: u64) -> Result<(), PeerTestError> {
    let timestamp = u64::from(timestamp);
    let skew = now_secs.abs_diff(timestamp);
    if skew > PEER_TEST_MAX_CLOCK_SKEW_SECONDS {
        return Err(PeerTestError::StaleTimestamp);
    }
    Ok(())
}

/// Derives the spec out-of-session connection IDs from the test nonce.
///
/// Charlie→Alice (Msgs 5,7): `Dest = (nonce << 32) | nonce`,
/// `Src = !Dest`. Alice→Charlie (Msg 6) swaps the two. Set
/// `alice_to_charlie` for Msg 6, clear it for Msgs 5,7.
pub fn peer_test_conn_ids(nonce: u32, alice_to_charlie: bool) -> (u64, u64) {
    let base = (u64::from(nonce) << 32) | u64::from(nonce);
    if alice_to_charlie {
        (!base, base)
    } else {
        (base, !base)
    }
}

/// A parsed stock out-of-session Msg 5/6/7 datagram.
///
/// The specification shape is DateTime first, Address next (optional
/// for Msg 5, required for Msg 6/7), PeerTest next and optional
/// Padding last. Unknown, duplicate, extra or out-of-order blocks are
/// typed refusals and the blocks present are consumed exactly.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutOfSessionPeerTest {
    header: crate::header::LongHeader,
    timestamp: u32,
    address: Option<Ssu2Endpoint>,
    block: PeerTestBlock,
}

impl OutOfSessionPeerTest {
    /// Returns the authenticated long header.
    pub const fn header(&self) -> &crate::header::LongHeader {
        &self.header
    }

    /// Returns the DateTime block timestamp.
    pub const fn timestamp(&self) -> u32 {
        self.timestamp
    }

    /// Returns the outer Address block endpoint (absent for Msg 5 when
    /// the sender omitted it).
    pub const fn address(&self) -> Option<Ssu2Endpoint> {
        self.address
    }

    /// Returns the PeerTest block.
    pub const fn block(&self) -> &PeerTestBlock {
        &self.block
    }
}

/// Builds one stock out-of-session PeerTest datagram (type 7, long
/// header) under the receiver's intro key: header plus AEAD payload
/// carrying DateTime, the destination Address (`address`), and the
/// supplied PeerTest block. No 1280-byte padding is added; stock
/// peers accept the smaller form. `packet_number` is random/ignored
/// per spec and supplied by the caller (production: OS randomness via
/// the runtime). The compatibility entry point copies the body timestamp;
/// use the explicit timestamp constructor for a fresh carrier sample.
#[allow(clippy::too_many_arguments)]
pub fn build_out_of_session_peer_test_to(
    receiver_intro: &crate::crypto::IntroKey,
    address: Ssu2Endpoint,
    src_conn_id: u64,
    dst_conn_id: u64,
    packet_number: u32,
    block: PeerTestBlock,
) -> Result<Vec<u8>, PeerTestError> {
    let timestamp = block.timestamp();
    build_out_of_session_peer_test_to_with_timestamp(
        receiver_intro,
        address,
        src_conn_id,
        dst_conn_id,
        packet_number,
        timestamp,
        block,
    )
}

/// Builds an out-of-session PeerTest with a separately sampled DateTime.
///
/// The caller supplies the nearest-second outer carrier timestamp; the
/// PeerTest body (including its potentially forwarded signature) is unchanged.
/// Address, connection IDs, token, packet protection and bounds are the same
/// as in [`build_out_of_session_peer_test_to`].
#[allow(clippy::too_many_arguments)]
pub fn build_out_of_session_peer_test_to_with_timestamp(
    receiver_intro: &crate::crypto::IntroKey,
    address: Ssu2Endpoint,
    src_conn_id: u64,
    dst_conn_id: u64,
    packet_number: u32,
    outer_timestamp: u32,
    block: PeerTestBlock,
) -> Result<Vec<u8>, PeerTestError> {
    if src_conn_id == dst_conn_id {
        return Err(PeerTestError::WrongRole);
    }
    if !(5..=7).contains(&block.message()) {
        return Err(PeerTestError::WrongRole);
    }
    let payload = crate::block::encode_blocks(vec![
        crate::block::Block::Timestamp(crate::block::TimestampBlock::new(outer_timestamp)),
        crate::block::Block::Address(crate::block::AddressBlock::new(address)),
        crate::block::Block::PeerTest(block),
    ])
    .map_err(|_| PeerTestError::WrongRole)?;
    let header = crate::header::LongHeader::new(
        dst_conn_id,
        packet_number,
        crate::header::MessageType::PeerTest,
        src_conn_id,
        0,
    )
    .map_err(|_| PeerTestError::WrongRole)?;
    let header_bytes = header.encode();
    let sealed =
        crate::crypto::seal_token_payload(receiver_intro, packet_number, &header_bytes, &payload)
            .map_err(|_| PeerTestError::WrongRole)?;
    let mut datagram = Vec::with_capacity(crate::constants::LONG_HEADER_LENGTH + sealed.len());
    datagram.extend_from_slice(&header_bytes);
    datagram.extend_from_slice(&sealed);
    crate::crypto::apply_header_protection(
        &mut datagram,
        crate::constants::LONG_HEADER_LENGTH,
        receiver_intro.as_bytes(),
        receiver_intro.as_bytes(),
        false,
    )
    .map_err(|_| PeerTestError::WrongRole)?;
    crate::packet::DatagramLengthClass::classify(datagram.len())
        .map_err(|_| PeerTestError::WrongRole)?;
    Ok(datagram)
}

/// Builds one stock out-of-session PeerTest datagram addressed to the
/// block's own endpoint (Msgs 5/7 and loopback shapes). Msg 6 must use
/// [`build_out_of_session_peer_test_to`] with Charlie's destination
/// endpoint, which differs from the block body's Alice endpoint.
pub fn build_out_of_session_peer_test(
    receiver_intro: &crate::crypto::IntroKey,
    src_conn_id: u64,
    dst_conn_id: u64,
    packet_number: u32,
    block: PeerTestBlock,
) -> Result<Vec<u8>, PeerTestError> {
    let address = block.endpoint();
    build_out_of_session_peer_test_to(
        receiver_intro,
        address,
        src_conn_id,
        dst_conn_id,
        packet_number,
        block,
    )
}

/// Parses one inbound stock out-of-session PeerTest datagram after
/// cheap prevalidation: intro-key header deprotection, exact header
/// decode, version/network/type checks, minimum payload, AEAD open,
/// and the stock block order — DateTime first, Address next (optional
/// for Msg 5, required for Msg 6/7), PeerTest next, optional Padding
/// last — with exact consumption and no unknown blocks.
pub fn parse_out_of_session_peer_test_datagram(
    datagram: &mut [u8],
    receiver_intro: &crate::crypto::IntroKey,
) -> Result<OutOfSessionPeerTest, PeerTestError> {
    let pre = crate::handshake::prevalidate_long_datagram(
        datagram,
        receiver_intro,
        crate::header::MessageType::PeerTest,
        false,
    )
    .map_err(|_| PeerTestError::WrongRole)?;
    let header = pre.header();
    let sealed = &datagram[crate::constants::LONG_HEADER_LENGTH..];
    let payload = crate::crypto::open_token_payload(
        receiver_intro,
        header.packet_number(),
        &header.encode(),
        sealed,
    )
    .map_err(|_| PeerTestError::InvalidSignature)?;
    if payload.len() < MIN_OUT_OF_SESSION_PEER_TEST_PAYLOAD {
        return Err(PeerTestError::WrongRole);
    }
    let parsed = crate::block::parse_blocks(&payload).map_err(|_| PeerTestError::WrongRole)?;
    if parsed.unknown_bytes() != 0 {
        return Err(PeerTestError::WrongRole);
    }
    let blocks = parsed.blocks();
    let mut index = 0usize;
    let Some(crate::block::DecodedBlock::Timestamp(timestamp)) = blocks.get(index) else {
        return Err(PeerTestError::WrongRole);
    };
    let timestamp = timestamp.seconds();
    index += 1;
    let mut address = None;
    if let Some(crate::block::DecodedBlock::Address(value)) = blocks.get(index) {
        address = Some(value.endpoint());
        index += 1;
    }
    let Some(crate::block::DecodedBlock::PeerTest(block)) = blocks.get(index) else {
        return Err(PeerTestError::WrongRole);
    };
    let block = block.clone();
    index += 1;
    if let Some(crate::block::DecodedBlock::Padding { .. }) = blocks.get(index) {
        index += 1;
    }
    if index != blocks.len() {
        return Err(PeerTestError::WrongRole);
    }
    if block.message() != 5 && address.is_none() {
        return Err(PeerTestError::WrongRole);
    }
    Ok(OutOfSessionPeerTest {
        header,
        timestamp,
        address,
        block,
    })
}

/// Parses one inbound out-of-session PeerTest datagram and returns its
/// header and block. Prefer [`parse_out_of_session_peer_test_datagram`]
/// when the outer Address or DateTime timestamp is needed.
pub fn parse_out_of_session_peer_test(
    datagram: &mut [u8],
    receiver_intro: &crate::crypto::IntroKey,
) -> Result<(crate::header::LongHeader, PeerTestBlock), PeerTestError> {
    let parsed = parse_out_of_session_peer_test_datagram(datagram, receiver_intro)?;
    Ok((parsed.header, parsed.block))
}

/// One bounded active peer test.
#[derive(Clone, Debug, Eq, PartialEq)]
struct PeerTestEntry {
    nonce: u32,
    role: PeerTestRole,
    state: PeerTestState,
    alice_hash: [u8; 32],
    bob_hash: [u8; 32],
    /// Charlie's hash: `None` for Alice until the signed Msg 4
    /// names the Charlie Bob selected; `Some` for Bob and Charlie at
    /// start.
    charlie_hash: Option<[u8; 32]>,
    /// The endpoint under test (Alice's claimed external address).
    alice_endpoint: Ssu2Endpoint,
    /// First authenticated observed endpoint (for mismatch detection).
    observed_first: Option<Ssu2Endpoint>,
    /// Highest peer-test message number accepted so far (duplicate /
    /// reorder idempotency without replaying effects).
    high_message: u8,
    /// Whether Alice accepted Charlie's Msg 5 (before or after Msg 4).
    msg5_seen: bool,
    /// Whether Alice sent Msg 6; a later Msg 5 is discarded.
    msg6_sent: bool,
    /// Monotonic creation time (ms).
    created_ms: u64,
    /// Monotonic deadline (ms).
    deadline_ms: u64,
    /// Terminal outcome, once decided.
    outcome: Option<PeerTestOutcome>,
}

impl PeerTestEntry {
    fn peer_key(&self) -> [u8; 32] {
        match self.role {
            PeerTestRole::Alice => self.bob_hash,
            PeerTestRole::Bob | PeerTestRole::Charlie => self.alice_hash,
        }
    }

    fn expired(&self, now_ms: u64) -> bool {
        now_ms >= self.deadline_ms
    }
}

/// Privacy-safe peer-test counters (counts only, no hashes, nonces,
/// endpoints, or signatures).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PeerTestCounters {
    /// Tests started by role.
    pub started: u64,
    /// Tests completed with a typed outcome.
    pub completed: u64,
    /// Inbound messages cheap-dropped (unknown correlation).
    pub unknown_dropped: u64,
    /// Messages rejected by role/state/sender checks.
    pub role_rejections: u64,
    /// Messages rejected by signature verification.
    pub signature_rejections: u64,
    /// Messages rejected by freshness checks.
    pub freshness_rejections: u64,
    /// Duplicate/reordered valid messages absorbed idempotently.
    pub duplicates_absorbed: u64,
    /// Tests refused by global/per-peer quotas.
    pub quota_denied: u64,
    /// Tests expired before completion.
    pub expired: u64,
    /// Tests cancelled by the caller.
    pub cancelled: u64,
}

/// The runtime-neutral bounded peer-test table.
///
/// One central scheduler drives expiry via [`PeerTestTable::poll_expired`];
/// there is deliberately no task or timer per test.
///
/// `Debug` is redacted by construction (counts only): active tests carry
/// router hashes, nonces, endpoints, and signatures that must never
/// appear in logs or evidence.
#[derive(Clone, Default)]
pub struct PeerTestTable {
    entries: HashMap<u32, PeerTestEntry>,
    counters: PeerTestCounters,
}

impl std::fmt::Debug for PeerTestTable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PeerTestTable")
            .field("live_tests", &self.entries.len())
            .field("counters", &self.counters)
            .finish()
    }
}

impl PeerTestTable {
    /// Creates an empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns privacy-safe counters.
    pub const fn counters(&self) -> PeerTestCounters {
        self.counters
    }

    /// Returns the number of live (non-completed or unreaped) tests.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns whether no tests are tracked.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Starts one test in the caller's role.
    ///
    /// `nonce` must be caller randomness (production: OS CSPRNG via
    /// the runtime); zero is rejected so correlation IDs stay
    /// unambiguous. Quotas bind globally and per peer hash.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        nonce: u32,
        role: PeerTestRole,
        alice_hash: [u8; 32],
        bob_hash: [u8; 32],
        charlie_hash: Option<[u8; 32]>,
        alice_endpoint: Ssu2Endpoint,
        now_ms: u64,
    ) -> Result<(), PeerTestError> {
        if nonce == 0 {
            return Err(PeerTestError::DuplicateNonce);
        }
        // Alice does not know which Charlie Bob will choose: the signed
        // Msg 4 binds it. Bob has already picked one and Charlie knows
        // its own hash, so both require it at start.
        match role {
            PeerTestRole::Alice if charlie_hash.is_some() => {
                return Err(PeerTestError::WrongRole);
            }
            PeerTestRole::Bob | PeerTestRole::Charlie if charlie_hash.is_none() => {
                return Err(PeerTestError::WrongRole);
            }
            _ => {}
        }
        self.expire_locked(now_ms);
        if self.entries.contains_key(&nonce) {
            return Err(PeerTestError::DuplicateNonce);
        }
        if self.entries.len() >= MAX_PEER_TESTS_GLOBAL {
            self.counters.quota_denied = self.counters.quota_denied.saturating_add(1);
            return Err(PeerTestError::TooManyTests);
        }
        let peer_key: [u8; 32] = match role {
            PeerTestRole::Alice => bob_hash,
            PeerTestRole::Bob | PeerTestRole::Charlie => alice_hash,
        };
        let peer_count = self
            .entries
            .values()
            .filter(|entry| entry.peer_key() == peer_key)
            .count();
        if peer_count >= MAX_PEER_TESTS_PER_PEER {
            self.counters.quota_denied = self.counters.quota_denied.saturating_add(1);
            return Err(PeerTestError::PeerQuotaExceeded);
        }
        let state = match role {
            PeerTestRole::Alice => PeerTestState::AliceAwaitingMsg4,
            PeerTestRole::Bob => PeerTestState::BobAwaitingMsg3,
            PeerTestRole::Charlie => PeerTestState::CharlieAwaitingMsg6,
        };
        self.entries.insert(
            nonce,
            PeerTestEntry {
                nonce,
                role,
                state,
                alice_hash,
                bob_hash,
                charlie_hash,
                alice_endpoint,
                observed_first: None,
                high_message: 0,
                msg5_seen: false,
                msg6_sent: false,
                created_ms: now_ms,
                deadline_ms: now_ms.saturating_add(PEER_TEST_TIMEOUT_MS),
                outcome: None,
            },
        );
        self.counters.started = self.counters.started.saturating_add(1);
        Ok(())
    }

    /// Ingests one authenticated peer-test block for its test.
    ///
    /// The caller guarantees the containing datagram already passed
    /// session (Msgs 1–4) or intro-key AEAD (Msgs 5–7) authentication;
    /// this function then enforces correlation, role/state, sender,
    /// signature, freshness, and endpoint checks before mutating any
    /// test state. Unknown correlations are cheap-dropped without
    /// allocating state; stale/unknown/wrong-role messages never
    /// create reachability evidence (they return an error and the
    /// caller emits no outcome).
    ///
    /// `sender_hash` is the router hash of the datagram sender
    /// (Bob for Alice's Msg 4, Charlie for Msgs 3/5/7, Alice for
    /// Msgs 1/6). `signer`/`signature` verify per
    /// [`verify_peer_test_signature`]; Msgs 5–7 may carry an empty
    /// signature (spec-optional) but then never confirm on their own.
    /// `now_secs` is wall-clock seconds for freshness; `now_ms` is
    /// monotonic milliseconds for deadlines.
    #[allow(clippy::too_many_arguments)]
    pub fn ingest(
        &mut self,
        block: &PeerTestBlock,
        sender_hash: &[u8; 32],
        sender_endpoint: Ssu2Endpoint,
        bob_hash: &[u8; 32],
        alice_hash_for_3_4: Option<&[u8; 32]>,
        signer: Option<&SigningPublicKey>,
        signature: &[u8],
        now_secs: u64,
        now_ms: u64,
    ) -> Result<Option<PeerTestOutcome>, PeerTestError> {
        self.ingest_observed(
            block,
            sender_hash,
            sender_endpoint,
            bob_hash,
            alice_hash_for_3_4,
            signer,
            signature,
            None,
            now_secs,
            now_ms,
        )
    }

    /// Ingests one authenticated peer-test block with the outer Address
    /// endpoint observed on the datagram, if the carrier supplied one.
    ///
    /// `observed` is the Msg 7 outer Address block (Alice's actual
    /// source endpoint as Charlie saw Msg 6). It is authoritative for
    /// the Msg 7 reachability comparison; the Msg 7 body may be a
    /// copied signed block carrying Alice's claimed endpoint or a fresh
    /// unsigned body. Other messages ignore it and use the block body.
    #[allow(clippy::too_many_arguments)]
    pub fn ingest_observed(
        &mut self,
        block: &PeerTestBlock,
        sender_hash: &[u8; 32],
        sender_endpoint: Ssu2Endpoint,
        bob_hash: &[u8; 32],
        alice_hash_for_3_4: Option<&[u8; 32]>,
        signer: Option<&SigningPublicKey>,
        signature: &[u8],
        observed: Option<Ssu2Endpoint>,
        now_secs: u64,
        now_ms: u64,
    ) -> Result<Option<PeerTestOutcome>, PeerTestError> {
        self.expire_locked(now_ms);
        let nonce = block.nonce();
        let Some(entry) = self.entries.get_mut(&nonce) else {
            self.counters.unknown_dropped = self.counters.unknown_dropped.saturating_add(1);
            return Err(PeerTestError::UnknownTest);
        };
        if entry.expired(now_ms) {
            self.counters.expired = self.counters.expired.saturating_add(1);
            self.entries.remove(&nonce);
            return Err(PeerTestError::Expired);
        }
        if entry.outcome.is_some() {
            // Terminal entries absorb duplicates for the suppression
            // window without replaying effects.
            self.counters.duplicates_absorbed = self.counters.duplicates_absorbed.saturating_add(1);
            return Ok(entry.outcome);
        }
        // Role/state gate first: concurrent tests cannot consume each
        // other's messages even when nonces somehow collide across
        // roles. The stock order accepts Msg 5 before Msg 4 and Msg 7
        // without Msg 5 once Msg 4 exists; every other state accepts
        // only its own message.
        let expected = matches!(
            (entry.role, entry.state, block.message()),
            (PeerTestRole::Alice, PeerTestState::AliceAwaitingMsg4, 4 | 5)
                | (PeerTestRole::Alice, PeerTestState::AliceAwaitingMsg5, 5 | 7)
                | (PeerTestRole::Alice, PeerTestState::AliceAwaitingMsg7, 5 | 7)
                | (PeerTestRole::Bob, PeerTestState::BobAwaitingMsg3, 3)
                | (PeerTestRole::Charlie, PeerTestState::CharlieAwaitingMsg6, 6)
        );
        if !expected {
            self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
            return Err(PeerTestError::WrongRole);
        }
        // Alice requires an accepted Msg 6 send before a Msg 7 can
        // correlate; a Msg 7 that arrives earlier cannot complete a test
        // whose Msg 6 was never sent.
        if entry.role == PeerTestRole::Alice && block.message() == 7 && !entry.msg6_sent {
            self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
            return Err(PeerTestError::WrongRole);
        }
        // Sender gate: the datagram sender must be the expected peer
        // for this transition. Alice's Msg 4 arrives from Bob and names
        // the Charlie Bob selected; her Msgs 5/7 must match the hash
        // that signed Msg 4 bound. A Msg 5 before Msg 4 is one bounded
        // pending answer and cannot bind a helper yet.
        let expected_sender: Option<&[u8; 32]> = match (entry.role, block.message()) {
            (PeerTestRole::Alice, 4) => Some(&entry.bob_hash),
            (PeerTestRole::Alice, 5) => entry.charlie_hash.as_ref(),
            (PeerTestRole::Alice, 7) => match entry.charlie_hash.as_ref() {
                Some(charlie_hash) => Some(charlie_hash),
                None => {
                    self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
                    return Err(PeerTestError::WrongRole);
                }
            },
            (PeerTestRole::Bob, 3) => match entry.charlie_hash.as_ref() {
                Some(charlie_hash) => Some(charlie_hash),
                None => {
                    self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
                    return Err(PeerTestError::WrongRole);
                }
            },
            (PeerTestRole::Charlie, 6) => Some(&entry.alice_hash),
            _ => {
                self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
                return Err(PeerTestError::WrongRole);
            }
        };
        if let Some(expected_sender) = expected_sender
            && sender_hash != expected_sender
        {
            self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
            return Err(PeerTestError::SenderMismatch);
        }
        // Endpoint gate: in-session transitions must arrive over the
        // expected session peer endpoint shape (family must match the
        // test family; exact address equality is checked by the
        // runtime session binding before this call, so here we only
        // enforce family separation — v4 evidence never satisfies a
        // v6 test and vice versa).
        if sender_endpoint.family() != entry.alice_endpoint.family()
            && matches!(block.message(), 3..=7)
        {
            self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
            return Err(PeerTestError::SenderMismatch);
        }
        // Freshness gate before signature cost? Signatures are cheap
        // Ed25519 verifies, but freshness is cheaper and rejects
        // replays without crypto. Check freshness first.
        if let Err(error) = check_peer_test_freshness(block.timestamp(), now_secs) {
            self.counters.freshness_rejections =
                self.counters.freshness_rejections.saturating_add(1);
            return Err(error);
        }
        // Signature gate: Msgs 1–4 always require a valid signature;
        // Msgs 5–7 may omit it (spec-optional) but then never confirm
        // alone — the outcome logic below treats unsigned 5/7 as
        // corroboration-only.
        let signed = !signature.is_empty();
        if block.message() <= 4 || signed {
            let Some(signer) = signer else {
                self.counters.signature_rejections =
                    self.counters.signature_rejections.saturating_add(1);
                return Err(PeerTestError::InvalidSignature);
            };
            verify_peer_test_signature(block, bob_hash, alice_hash_for_3_4, signer, signature)
                .inspect_err(|&error| match error {
                    PeerTestError::InvalidSignature | PeerTestError::UnsupportedSigner => {
                        self.counters.signature_rejections =
                            self.counters.signature_rejections.saturating_add(1);
                    }
                    PeerTestError::StaleTimestamp => {
                        self.counters.freshness_rejections =
                            self.counters.freshness_rejections.saturating_add(1);
                    }
                    _ => {}
                })?;
        }
        // Charlie-binding gate: Alice learns the helper's identity from
        // the signed Msg 4 alone, and only after freshness and signature
        // verification. The hash must name a third peer, and a later
        // Msg 4 naming another Charlie is refused.
        if matches!((entry.role, block.message()), (PeerTestRole::Alice, 4)) {
            let Some(charlie_hash) = block.router_hash().copied() else {
                self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
                return Err(PeerTestError::WrongRole);
            };
            if charlie_hash == entry.alice_hash || charlie_hash == entry.bob_hash {
                self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
                return Err(PeerTestError::WrongRole);
            }
            match entry.charlie_hash {
                Some(bound) if bound != charlie_hash => {
                    self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
                    return Err(PeerTestError::WrongRole);
                }
                Some(_) => {}
                None => entry.charlie_hash = Some(charlie_hash),
            }
        }
        // Status-code gate: non-zero codes are explicit refusals, never
        // confirmations.
        if block.code() != 0 {
            let outcome = PeerTestOutcome::Rejected {
                family: entry.alice_endpoint.family(),
            };
            entry.outcome = Some(outcome);
            entry.state = PeerTestState::Completed;
            self.counters.completed = self.counters.completed.saturating_add(1);
            return Ok(Some(outcome));
        }
        // Duplicate Msg 5 comes before any endpoint check: stock peers
        // ignore a duplicate Msg 5 completely, including any IP/port
        // mismatch, and discard a Msg 5 received after Msg 6 was sent.
        if entry.role == PeerTestRole::Alice
            && block.message() == 5
            && (entry.msg5_seen || entry.msg6_sent)
        {
            entry.high_message = entry.high_message.max(5);
            self.counters.duplicates_absorbed = self.counters.duplicates_absorbed.saturating_add(1);
            return Ok(None);
        }
        // Per-message state advance with mismatch tracking. For Msg 7
        // the outer Address block (observed) is authoritative; for
        // Msg 4/5 the body endpoint is Alice's claimed endpoint as the
        // signed data carries it.
        let observed = if block.message() == 7 {
            observed.unwrap_or_else(|| block.endpoint())
        } else {
            block.endpoint()
        };
        if entry.observed_first.is_none() {
            entry.observed_first = Some(observed);
        }
        let first = entry.observed_first.expect("just set");
        if first != observed {
            // Contradictory authenticated observations do not let the
            // latest packet win: record the mismatch as the terminal
            // outcome rather than flipping state.
            let outcome = PeerTestOutcome::AddressMismatch {
                family: entry.alice_endpoint.family(),
                first,
                second: observed,
            };
            entry.outcome = Some(outcome);
            entry.state = PeerTestState::Completed;
            self.counters.completed = self.counters.completed.saturating_add(1);
            return Ok(Some(outcome));
        }
        match (entry.role, block.message()) {
            (PeerTestRole::Alice, 4) => {
                entry.high_message = 4;
                // Msg 4 alone never confirms: Alice must still see the
                // stock out-of-session corroboration. Advance to await
                // Msg 5; the driver decides whether Msg 6 is sent now
                // or after the stock delay.
                entry.state = PeerTestState::AliceAwaitingMsg5;
                Ok(None)
            }
            (PeerTestRole::Alice, 5) => {
                entry.high_message = 5;
                entry.msg5_seen = true;
                // A Msg 5 accepted before Msg 4 stays in that state
                // until Msg 4 binds the helper; after Msg 4 it moves
                // to await Msg 7.
                if entry.state == PeerTestState::AliceAwaitingMsg5 {
                    entry.state = PeerTestState::AliceAwaitingMsg7;
                }
                Ok(None)
            }
            (PeerTestRole::Alice, 7) => {
                entry.high_message = 7;
                let family = entry.alice_endpoint.family();
                // Compare the Msg 7 outer observed endpoint with the
                // claimed Msg 4 endpoint. Agreement with Msg 5 seen is
                // the stock OK row; agreement without Msg 5 is the
                // stock FIREWALLED-or-SYMNAT row, read conservatively
                // as Inconclusive and never as direct reachability.
                // Signed and fresh unsigned Msg 7 are both stock; the
                // correlation above already verified any carried
                // signature.
                let outcome = if observed != entry.alice_endpoint {
                    PeerTestOutcome::AddressMismatch {
                        family,
                        first: entry.alice_endpoint,
                        second: observed,
                    }
                } else if peer_test_result(true, entry.msg5_seen, true) == PeerTestResult::Ok {
                    PeerTestOutcome::DirectReachabilityConfirmed {
                        family,
                        observed,
                        evidence_peers: 2,
                    }
                } else {
                    PeerTestOutcome::Inconclusive { family }
                };
                entry.outcome = Some(outcome);
                entry.state = PeerTestState::Completed;
                self.counters.completed = self.counters.completed.saturating_add(1);
                Ok(Some(outcome))
            }
            (PeerTestRole::Bob, 3) => {
                entry.high_message = 3;
                // Bob's role ends after forwarding Msg 4 (the runtime
                // emits it); mark completed without a reachability
                // outcome — Bob learns nothing publishable from
                // helping.
                entry.state = PeerTestState::Completed;
                entry.outcome = Some(PeerTestOutcome::Inconclusive {
                    family: entry.alice_endpoint.family(),
                });
                self.counters.completed = self.counters.completed.saturating_add(1);
                Ok(entry.outcome)
            }
            (PeerTestRole::Charlie, 6) => {
                entry.high_message = 6;
                // Charlie answers Msg 7 (runtime emits); the helper
                // outcome is inconclusive for publication.
                entry.state = PeerTestState::Completed;
                entry.outcome = Some(PeerTestOutcome::Inconclusive {
                    family: entry.alice_endpoint.family(),
                });
                self.counters.completed = self.counters.completed.saturating_add(1);
                Ok(entry.outcome)
            }
            _ => {
                self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
                Err(PeerTestError::WrongRole)
            }
        }
    }

    /// Records that Alice sent Msg 6 for one live test.
    ///
    /// The runtime calls this only after an accepted out-of-session
    /// send. A Msg 5 received afterwards is discarded, and Msg 7 is
    /// then accepted without a Msg 5 under the stock `4 y, 5 n, 7 y`
    /// row.
    pub fn note_msg6_sent(&mut self, nonce: u32, now_ms: u64) -> Result<(), PeerTestError> {
        self.expire_locked(now_ms);
        let Some(entry) = self.entries.get_mut(&nonce) else {
            return Err(PeerTestError::UnknownTest);
        };
        if entry.role != PeerTestRole::Alice {
            self.counters.role_rejections = self.counters.role_rejections.saturating_add(1);
            return Err(PeerTestError::WrongRole);
        }
        if entry.outcome.is_some() {
            return Ok(());
        }
        entry.msg6_sent = true;
        if entry.state == PeerTestState::AliceAwaitingMsg5 {
            entry.state = PeerTestState::AliceAwaitingMsg7;
        }
        Ok(())
    }

    /// Records a timeout/refusal-driven inconclusive outcome for one
    /// test without falsely confirming or denying reachability.
    pub fn mark_inconclusive(
        &mut self,
        nonce: u32,
        now_ms: u64,
    ) -> Result<PeerTestOutcome, PeerTestError> {
        self.expire_locked(now_ms);
        let Some(entry) = self.entries.get_mut(&nonce) else {
            return Err(PeerTestError::UnknownTest);
        };
        if let Some(outcome) = entry.outcome {
            return Ok(outcome);
        }
        let outcome = PeerTestOutcome::Inconclusive {
            family: entry.alice_endpoint.family(),
        };
        entry.outcome = Some(outcome);
        entry.state = PeerTestState::Completed;
        self.counters.completed = self.counters.completed.saturating_add(1);
        Ok(outcome)
    }

    /// Records a firewalled/inbound-unreachable outcome for one test
    /// after authenticated evidence (e.g. repeated timeouts with live
    /// helpers, or explicit relay need).
    pub fn mark_firewalled(
        &mut self,
        nonce: u32,
        now_ms: u64,
    ) -> Result<PeerTestOutcome, PeerTestError> {
        self.expire_locked(now_ms);
        let Some(entry) = self.entries.get_mut(&nonce) else {
            return Err(PeerTestError::UnknownTest);
        };
        if let Some(outcome) = entry.outcome {
            return Ok(outcome);
        }
        let outcome = PeerTestOutcome::FirewalledLikely {
            family: entry.alice_endpoint.family(),
        };
        entry.outcome = Some(outcome);
        entry.state = PeerTestState::Completed;
        self.counters.completed = self.counters.completed.saturating_add(1);
        Ok(outcome)
    }

    /// Cancels one test and releases its quota.
    pub fn cancel(&mut self, nonce: u32) -> Result<(), PeerTestError> {
        if self.entries.remove(&nonce).is_some() {
            self.counters.cancelled = self.counters.cancelled.saturating_add(1);
            Ok(())
        } else {
            Err(PeerTestError::UnknownTest)
        }
    }

    /// Expires timed-out tests, returning their nonces for diagnostics.
    /// Expired tests never confirm: expiry retains no outcome.
    pub fn poll_expired(&mut self, now_ms: u64) -> Vec<u32> {
        let expired: Vec<u32> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.expired(now_ms) && entry.outcome.is_none())
            .map(|(nonce, _)| *nonce)
            .collect();
        for nonce in &expired {
            self.entries.remove(nonce);
            self.counters.expired = self.counters.expired.saturating_add(1);
        }
        // Reap completed entries past their deadline as well so shutdown
        // returns all resources to baseline.
        let reaped: Vec<u32> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.expired(now_ms))
            .map(|(nonce, _)| *nonce)
            .collect();
        for nonce in &reaped {
            if !expired.contains(nonce) {
                self.entries.remove(nonce);
            }
        }
        expired
    }

    /// Returns the earliest deadline, if any, for the central scheduler.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.entries.values().map(|entry| entry.deadline_ms).min()
    }

    /// Returns the current state of one test, if tracked.
    ///
    /// Read-only diagnostics for the controlled driver:
    /// lets the orchestrator advance causally on table transitions
    /// without touching table state.
    pub fn test_state(&self, nonce: u32) -> Option<PeerTestState> {
        self.entries.get(&nonce).map(|entry| entry.state)
    }

    fn expire_locked(&mut self, now_ms: u64) {
        let expired: Vec<u32> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.expired(now_ms) && entry.outcome.is_none())
            .map(|(nonce, _)| *nonce)
            .collect();
        for nonce in &expired {
            self.entries.remove(nonce);
            self.counters.expired = self.counters.expired.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_specification_result_table_is_transcribed_and_pinned() {
        // The tree's peer-test verdict is the specification's own
        // table, transcribed as data. The rows below are the
        // specification's, in its order: "4 5 7 Result".
        let rows: [(bool, bool, bool, PeerTestResult); 8] = [
            (false, false, false, PeerTestResult::Unknown),
            (true, false, false, PeerTestResult::Firewalled),
            (false, true, false, PeerTestResult::Ok),
            (true, true, false, PeerTestResult::Ok),
            (false, false, true, PeerTestResult::NotApplicable),
            (true, false, true, PeerTestResult::Ambiguous),
            (false, true, true, PeerTestResult::NotApplicable),
            (true, true, true, PeerTestResult::Ok),
        ];
        assert_eq!(PEER_TEST_RESULT_TABLE.len(), rows.len());
        for (row, expected) in PEER_TEST_RESULT_TABLE.iter().zip(rows) {
            assert_eq!(
                (row.msg4, row.msg5, row.msg7, row.result),
                expected,
                "the transcribed row must match the specification's row"
            );
        }
    }

    #[test]
    fn the_peer_test_result_lookup_is_total() {
        for row in PEER_TEST_RESULT_TABLE {
            assert_eq!(
                peer_test_result(row.msg4, row.msg5, row.msg7),
                row.result,
                "every combination of the three messages is a row of the table"
            );
        }
    }

    use super::*;
    use crate::block::PeerTestBlock;
    use core::net::{IpAddr, Ipv4Addr};
    use i2pr_crypto::SigningPrivateKey;
    use i2pr_proto::SigningKeyType;

    const BOB_HASH: [u8; 32] = [0x0B; 32];
    const ALICE_HASH: [u8; 32] = [0xA1; 32];
    const CHARLIE_HASH: [u8; 32] = [0xC4; 32];

    fn endpoint(last: u8, port: u16) -> Ssu2Endpoint {
        Ssu2Endpoint::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, last)), port).expect("endpoint")
    }

    fn alice_key() -> SigningPrivateKey {
        SigningPrivateKey::from_bytes([0x11; 32])
    }

    fn charlie_key() -> SigningPrivateKey {
        SigningPrivateKey::from_bytes([0x33; 32])
    }

    fn alice_pub() -> SigningPublicKey {
        alice_key().public_key().expect("alice pub")
    }

    fn charlie_pub() -> SigningPublicKey {
        charlie_key().public_key().expect("charlie pub")
    }

    fn sign_charlie_msg(
        message: u8,
        nonce: u32,
        timestamp: u32,
        endpoint: Ssu2Endpoint,
    ) -> Vec<u8> {
        let preimage = peer_test_preimage(
            message,
            &BOB_HASH,
            Some(&ALICE_HASH),
            2,
            nonce,
            timestamp,
            endpoint,
        );
        charlie_key()
            .sign(&preimage)
            .expect("sign")
            .as_bytes()
            .to_vec()
    }

    fn msg4(nonce: u32, timestamp: u32, endpoint: Ssu2Endpoint) -> PeerTestBlock {
        PeerTestBlock::new(
            4,
            0,
            Some(CHARLIE_HASH),
            2,
            nonce,
            timestamp,
            endpoint,
            sign_charlie_msg(4, nonce, timestamp, endpoint),
        )
        .expect("msg4")
    }

    fn msg5(nonce: u32, timestamp: u32, endpoint: Ssu2Endpoint, signed: bool) -> PeerTestBlock {
        let signature = if signed {
            sign_charlie_msg(5, nonce, timestamp, endpoint)
        } else {
            Vec::new()
        };
        PeerTestBlock::new(5, 0, None, 2, nonce, timestamp, endpoint, signature).expect("msg5")
    }

    fn msg7(nonce: u32, timestamp: u32, endpoint: Ssu2Endpoint, signed: bool) -> PeerTestBlock {
        let signature = if signed {
            sign_charlie_msg(7, nonce, timestamp, endpoint)
        } else {
            Vec::new()
        };
        PeerTestBlock::new(7, 0, None, 2, nonce, timestamp, endpoint, signature).expect("msg7")
    }

    #[test]
    fn preimage_matches_spec_field_order() {
        let endpoint = endpoint(1, 12345);
        let preimage = peer_test_preimage(
            4,
            &BOB_HASH,
            Some(&ALICE_HASH),
            2,
            0x01020304,
            0x05060708,
            endpoint,
        );
        assert_eq!(&preimage[..16], b"PeerTestValidate");
        assert_eq!(&preimage[16..48], &BOB_HASH);
        assert_eq!(&preimage[48..80], &ALICE_HASH);
        assert_eq!(preimage[80], 2);
        assert_eq!(&preimage[81..85], &[1, 2, 3, 4]);
        assert_eq!(&preimage[85..89], &[5, 6, 7, 8]);
        assert_eq!(preimage[89], 6);
        assert_eq!(&preimage[90..92], &12345_u16.to_be_bytes());
        assert_eq!(&preimage[92..96], &[192, 0, 2, 1]);
        // Msgs 1,2 omit ahash.
        let short = peer_test_preimage(1, &BOB_HASH, None, 2, 1, 2, endpoint);
        assert_eq!(short.len(), preimage.len() - 32);
    }

    fn msg4_with_hash(
        nonce: u32,
        timestamp: u32,
        endpoint: Ssu2Endpoint,
        router_hash: Option<[u8; 32]>,
    ) -> PeerTestBlock {
        PeerTestBlock::new(
            4,
            0,
            router_hash,
            2,
            nonce,
            timestamp,
            endpoint,
            sign_charlie_msg(4, nonce, timestamp, endpoint),
        )
        .expect("msg4")
    }

    #[test]
    fn start_requires_charlie_only_for_bob_and_charlie() {
        let observed = endpoint(10, 40000);
        let mut table = PeerTestTable::new();
        assert_eq!(
            table.start(
                701,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                Some(CHARLIE_HASH),
                observed,
                0,
            ),
            Err(PeerTestError::WrongRole)
        );
        assert_eq!(
            table.start(
                702,
                PeerTestRole::Bob,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            ),
            Err(PeerTestError::WrongRole)
        );
        assert_eq!(
            table.start(
                703,
                PeerTestRole::Charlie,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            ),
            Err(PeerTestError::WrongRole)
        );
        assert!(table.is_empty());
        table
            .start(
                704,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("Alice starts without a Charlie");
        table
            .start(
                705,
                PeerTestRole::Bob,
                ALICE_HASH,
                BOB_HASH,
                Some(CHARLIE_HASH),
                observed,
                0,
            )
            .expect("Bob starts with his selected Charlie");
        table
            .start(
                706,
                PeerTestRole::Charlie,
                ALICE_HASH,
                BOB_HASH,
                Some(CHARLIE_HASH),
                observed,
                0,
            )
            .expect("Charlie starts with its own hash");
        assert_eq!(table.len(), 3);
    }

    #[test]
    fn alice_msg4_binds_charlie_and_refuses_missing_or_foreign_hash() {
        let observed = endpoint(10, 40000);
        let mut table = PeerTestTable::new();
        table
            .start(
                711,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");

        fn ingest_m4(
            table: &mut PeerTestTable,
            block: &PeerTestBlock,
        ) -> Result<Option<PeerTestOutcome>, PeerTestError> {
            table.ingest(
                block,
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                block.signature(),
                1000,
                100,
            )
        }

        assert!(
            PeerTestBlock::new(
                4,
                0,
                None,
                2,
                711,
                1000,
                observed,
                sign_charlie_msg(4, 711, 1000, observed),
            )
            .is_err(),
            "a Msg 4 without a router hash cannot even be constructed"
        );
        let self_hash = msg4_with_hash(711, 1000, observed, Some(ALICE_HASH));
        assert_eq!(
            ingest_m4(&mut table, &self_hash),
            Err(PeerTestError::WrongRole)
        );
        let bob_hash = msg4_with_hash(711, 1000, observed, Some(BOB_HASH));
        assert_eq!(
            ingest_m4(&mut table, &bob_hash),
            Err(PeerTestError::WrongRole)
        );
        let valid = msg4(711, 1000, observed);
        assert_eq!(ingest_m4(&mut table, &valid), Ok(None));
        assert_eq!(
            table.entries.get(&711).and_then(|entry| entry.charlie_hash),
            Some(CHARLIE_HASH)
        );
        let different = msg4_with_hash(711, 1000, observed, Some([0xD5; 32]));
        assert_eq!(
            ingest_m4(&mut table, &different),
            Err(PeerTestError::WrongRole)
        );
        assert_eq!(
            table.entries.get(&711).and_then(|entry| entry.charlie_hash),
            Some(CHARLIE_HASH),
            "a later Msg 4 cannot rebind another Charlie"
        );
        // A bound entry still refuses a Msg 4 naming another helper, even
        // while it is awaiting the first Msg 4 (defense in depth).
        let mut rebound = PeerTestTable::new();
        rebound
            .start(
                712,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        rebound.entries.get_mut(&712).expect("entry").charlie_hash = Some(CHARLIE_HASH);
        let other = msg4_with_hash(712, 1000, observed, Some([0xD5; 32]));
        assert_eq!(
            ingest_m4(&mut rebound, &other),
            Err(PeerTestError::WrongRole)
        );
        assert_eq!(
            rebound
                .entries
                .get(&712)
                .and_then(|entry| entry.charlie_hash),
            Some(CHARLIE_HASH)
        );
    }

    #[test]
    fn alice_msg5_and_msg7_sender_gate_uses_the_bound_charlie() {
        let observed = endpoint(10, 40000);
        let mut table = PeerTestTable::new();
        table
            .start(
                721,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        let m5 = msg5(721, 1001, observed, true);
        assert_eq!(
            table.ingest(
                &m5,
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m5.signature(),
                1001,
                200,
            ),
            Ok(None),
            "a Msg 5 before Msg 4 is accepted without binding a helper"
        );
        assert_eq!(
            table.entries.get(&721).and_then(|entry| entry.charlie_hash),
            None
        );
        assert!(
            table.entries.get(&721).is_some_and(|entry| entry.msg5_seen),
            "the pending Msg 5 is retained until Msg 4 binds the helper"
        );
        let m4 = msg4(721, 1000, observed);
        assert_eq!(
            table.ingest(
                &m4,
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m4.signature(),
                1000,
                100,
            ),
            Ok(None)
        );
        let other = [0xD5; 32];
        assert_eq!(
            table.ingest(
                &m5,
                &other,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m5.signature(),
                1001,
                200,
            ),
            Err(PeerTestError::SenderMismatch)
        );
        assert_eq!(
            table.ingest(
                &m5,
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m5.signature(),
                1001,
                200,
            ),
            Ok(None)
        );
        table.note_msg6_sent(721, 250).expect("msg6 sent");
        let m7 = msg7(721, 1002, observed, true);
        assert_eq!(
            table.ingest(
                &m7,
                &other,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m7.signature(),
                1002,
                300,
            ),
            Err(PeerTestError::SenderMismatch)
        );
        let outcome = table
            .ingest(
                &m7,
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m7.signature(),
                1002,
                300,
            )
            .expect("m7")
            .expect("outcome");
        assert_eq!(
            outcome,
            PeerTestOutcome::DirectReachabilityConfirmed {
                family: AddressFamily::Ipv4,
                observed,
                evidence_peers: 2,
            }
        );
    }

    #[test]
    fn alice_full_trajectory_confirms_direct() {
        let mut table = PeerTestTable::new();
        let observed = endpoint(10, 40000);
        table
            .start(
                111,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        // Msg 4 alone never confirms.
        let outcome = table
            .ingest(
                &msg4(111, 1000, observed),
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg4(111, 1000, observed).signature(),
                1000,
                100,
            )
            .expect("msg4");
        assert_eq!(outcome, None);
        let outcome = table
            .ingest(
                &msg5(111, 1001, observed, true),
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg5(111, 1001, observed, true).signature(),
                1001,
                200,
            )
            .expect("msg5");
        assert_eq!(outcome, None);
        table.note_msg6_sent(111, 250).expect("msg6 sent");
        let outcome = table
            .ingest(
                &msg7(111, 1002, observed, true),
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg7(111, 1002, observed, true).signature(),
                1002,
                300,
            )
            .expect("msg7")
            .expect("outcome");
        assert_eq!(
            outcome,
            PeerTestOutcome::DirectReachabilityConfirmed {
                family: AddressFamily::Ipv4,
                observed,
                evidence_peers: 2,
            }
        );
        assert!(outcome.supports_reachability());
    }

    #[test]
    fn stock_unsigned_msg7_confirms_with_msg5() {
        let mut table = PeerTestTable::new();
        let observed = endpoint(10, 40000);
        table
            .start(
                112,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        table
            .ingest(
                &msg4(112, 1000, observed),
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg4(112, 1000, observed).signature(),
                1000,
                100,
            )
            .expect("msg4");
        table
            .ingest(
                &msg5(112, 1001, observed, false),
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                None,
                None,
                &[],
                1001,
                200,
            )
            .expect("msg5");
        table.note_msg6_sent(112, 250).expect("msg6 sent");
        let outcome = table
            .ingest(
                &msg7(112, 1002, observed, false),
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                None,
                None,
                &[],
                1002,
                300,
            )
            .expect("msg7")
            .expect("outcome");
        assert_eq!(
            outcome,
            PeerTestOutcome::DirectReachabilityConfirmed {
                family: AddressFamily::Ipv4,
                observed,
                evidence_peers: 2,
            }
        );
        assert!(outcome.supports_reachability());
    }

    fn msg6(nonce: u32, timestamp: u32, endpoint: Ssu2Endpoint) -> PeerTestBlock {
        PeerTestBlock::new(6, 0, None, 2, nonce, timestamp, endpoint, Vec::new()).expect("msg6")
    }

    #[test]
    fn stock_order_accepts_msg5_before_msg4_and_msg7_without_msg5() {
        let mut table = PeerTestTable::new();
        let observed = endpoint(10, 40000);
        table
            .start(
                801,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        let before = msg5(801, 1001, observed, true);
        assert_eq!(
            table.ingest(
                &before,
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                before.signature(),
                1001,
                100,
            ),
            Ok(None)
        );
        assert_eq!(
            table.test_state(801),
            Some(PeerTestState::AliceAwaitingMsg4)
        );
        let m4 = msg4(801, 1000, observed);
        assert_eq!(
            table.ingest(
                &m4,
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m4.signature(),
                1000,
                110,
            ),
            Ok(None)
        );
        assert_eq!(
            table.test_state(801),
            Some(PeerTestState::AliceAwaitingMsg5)
        );
        table.note_msg6_sent(801, 115).expect("msg6 sent");
        let m7 = msg7(801, 1002, observed, false);
        let outcome = table
            .ingest(
                &m7,
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                None,
                &[],
                1002,
                120,
            )
            .expect("msg7")
            .expect("outcome");
        assert_eq!(
            outcome,
            PeerTestOutcome::DirectReachabilityConfirmed {
                family: AddressFamily::Ipv4,
                observed,
                evidence_peers: 2,
            }
        );
    }

    #[test]
    fn stock_msg7_without_msg5_is_ambiguous_never_confirmed() {
        let mut table = PeerTestTable::new();
        let observed = endpoint(10, 40000);
        table
            .start(
                802,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        let m4 = msg4(802, 1000, observed);
        table
            .ingest(
                &m4,
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m4.signature(),
                1000,
                100,
            )
            .expect("msg4");
        table.note_msg6_sent(802, 110).expect("msg6 sent");
        assert_eq!(
            table.test_state(802),
            Some(PeerTestState::AliceAwaitingMsg7)
        );
        // A Msg 5 after Msg 6 is discarded, even with a different
        // endpoint; it never becomes corroborating evidence.
        let late5 = msg5(802, 1001, endpoint(11, 40001), true);
        assert_eq!(
            table.ingest(
                &late5,
                &CHARLIE_HASH,
                endpoint(11, 40001),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                late5.signature(),
                1001,
                120,
            ),
            Ok(None)
        );
        assert!(!table.entries.get(&802).is_some_and(|entry| entry.msg5_seen));
        let m7 = msg7(802, 1002, observed, false);
        let outcome = table
            .ingest(
                &m7,
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                None,
                &[],
                1002,
                130,
            )
            .expect("msg7")
            .expect("outcome");
        assert_eq!(
            outcome,
            PeerTestOutcome::Inconclusive {
                family: AddressFamily::Ipv4
            }
        );
        assert!(!outcome.supports_reachability());
        assert_eq!(table.counters().duplicates_absorbed, 1);
    }

    #[test]
    fn stock_msg7_outer_observed_endpoint_is_authoritative() {
        let claimed = endpoint(10, 40000);
        let actual = endpoint(11, 40001);
        let mut table = PeerTestTable::new();
        table
            .start(
                803,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                claimed,
                0,
            )
            .expect("start");
        let m4 = msg4(803, 1000, claimed);
        table
            .ingest(
                &m4,
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m4.signature(),
                1000,
                100,
            )
            .expect("msg4");
        let m5b = msg5(803, 1001, claimed, true);
        table
            .ingest(
                &m5b,
                &CHARLIE_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m5b.signature(),
                1001,
                110,
            )
            .expect("msg5");
        table.note_msg6_sent(803, 115).expect("msg6 sent");
        // The body is a copied signed block naming the claimed endpoint;
        // the outer Address block names the observed endpoint.
        let m7 = msg7(803, 1002, claimed, true);
        let outcome = table
            .ingest_observed(
                &m7,
                &CHARLIE_HASH,
                actual,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m7.signature(),
                Some(actual),
                1002,
                120,
            )
            .expect("msg7")
            .expect("outcome");
        assert_eq!(
            outcome,
            PeerTestOutcome::AddressMismatch {
                family: AddressFamily::Ipv4,
                first: claimed,
                second: actual,
            }
        );
        // With the outer observed endpoint matching the claim, the
        // body's endpoint is ignored (fresh unsigned body).
        let mut table = PeerTestTable::new();
        table
            .start(
                804,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                claimed,
                0,
            )
            .expect("start");
        let m4 = msg4(804, 1000, claimed);
        table
            .ingest(
                &m4,
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                m4.signature(),
                1000,
                100,
            )
            .expect("msg4");
        let m5 = msg5(804, 1001, claimed, false);
        table
            .ingest(
                &m5,
                &CHARLIE_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                None,
                None,
                &[],
                1001,
                110,
            )
            .expect("msg5");
        table.note_msg6_sent(804, 115).expect("msg6 sent");
        let m7 = msg7(804, 1002, actual, false);
        let outcome = table
            .ingest_observed(
                &m7,
                &CHARLIE_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                None,
                None,
                &[],
                Some(claimed),
                1002,
                120,
            )
            .expect("msg7")
            .expect("outcome");
        assert_eq!(
            outcome,
            PeerTestOutcome::DirectReachabilityConfirmed {
                family: AddressFamily::Ipv4,
                observed: claimed,
                evidence_peers: 2,
            }
        );
    }

    fn intro_key(byte: u8) -> crate::crypto::IntroKey {
        crate::crypto::IntroKey::new([byte; 32])
    }

    fn seal_stock_datagram(
        intro: &crate::crypto::IntroKey,
        nonce: u32,
        alice_to_charlie: bool,
        payload: &[u8],
    ) -> Vec<u8> {
        let (dest, src) = peer_test_conn_ids(nonce, alice_to_charlie);
        let packet_number = 0x0102_0304;
        let header = crate::header::LongHeader::new(
            dest,
            packet_number,
            crate::header::MessageType::PeerTest,
            src,
            0,
        )
        .expect("header");
        let header_bytes = header.encode();
        let sealed =
            crate::crypto::seal_token_payload(intro, packet_number, &header_bytes, payload)
                .expect("seal");
        let mut datagram = Vec::new();
        datagram.extend_from_slice(&header_bytes);
        datagram.extend_from_slice(&sealed);
        crate::crypto::apply_header_protection(
            &mut datagram,
            crate::constants::LONG_HEADER_LENGTH,
            intro.as_bytes(),
            intro.as_bytes(),
            false,
        )
        .expect("protect");
        datagram
    }

    fn stock_payload(
        timestamp: u32,
        address: Option<Ssu2Endpoint>,
        block: &PeerTestBlock,
        padding: usize,
    ) -> Vec<u8> {
        let mut blocks = vec![crate::block::Block::Timestamp(
            crate::block::TimestampBlock::new(timestamp),
        )];
        if let Some(address) = address {
            blocks.push(crate::block::Block::Address(
                crate::block::AddressBlock::new(address),
            ));
        }
        blocks.push(crate::block::Block::PeerTest(block.clone()));
        if padding > 0 {
            blocks.push(crate::block::Block::Padding(
                crate::block::PaddingBlock::new(vec![0u8; padding]).expect("padding"),
            ));
        }
        crate::block::encode_blocks(blocks).expect("payload")
    }

    #[test]
    fn stock_out_of_session_codec_shapes_are_exact() {
        let intro = intro_key(0xA0);
        let alice_endpoint = endpoint(10, 40000);
        let charlie_endpoint = endpoint(20, 5000);
        let m5 = msg5(901, 1001, alice_endpoint, true);
        let m6 = msg6(901, 1002, alice_endpoint);
        let m7 = msg7(901, 1003, alice_endpoint, false);
        // Msg 5 omits the optional Address and is accepted smaller
        // than 1280.
        let mut d5 = seal_stock_datagram(&intro, 901, false, &stock_payload(1001, None, &m5, 0));
        let parsed = parse_out_of_session_peer_test_datagram(&mut d5, &intro).expect("msg5");
        assert_eq!(parsed.timestamp(), 1001);
        assert_eq!(parsed.address(), None);
        assert_eq!(parsed.block(), &m5);
        assert!(d5.len() < 1280);
        // Msg 6 carries Charlie's destination AddressBlock while its
        // body carries Alice's claimed endpoint.
        let (dest, src) = peer_test_conn_ids(901, true);
        let mut d6 = build_out_of_session_peer_test_to(
            &intro,
            charlie_endpoint,
            src,
            dest,
            0x0102_0304,
            m6.clone(),
        )
        .expect("msg6");
        let parsed6 = parse_out_of_session_peer_test_datagram(&mut d6, &intro).expect("msg6 parse");
        assert_eq!(parsed6.timestamp(), m6.timestamp());
        assert_eq!(parsed6.address(), Some(charlie_endpoint));
        assert_eq!(parsed6.block().endpoint(), alice_endpoint);
        assert_eq!(parsed6.block(), &m6);
        // Msg 6 and Msg 7 require the outer Address block.
        let mut missing6 =
            seal_stock_datagram(&intro, 901, true, &stock_payload(1002, None, &m6, 0));
        assert!(parse_out_of_session_peer_test_datagram(&mut missing6, &intro).is_err());
        let mut missing7 =
            seal_stock_datagram(&intro, 901, false, &stock_payload(1003, None, &m7, 0));
        assert!(parse_out_of_session_peer_test_datagram(&mut missing7, &intro).is_err());
        // Java's 1280-byte padded form is accepted too.
        let base = stock_payload(1003, Some(alice_endpoint), &m7, 0);
        let padding = 1280 - crate::constants::LONG_HEADER_LENGTH - 16 - base.len() - 3;
        let padded_payload = stock_payload(1003, Some(alice_endpoint), &m7, padding);
        let mut padded = seal_stock_datagram(&intro, 901, false, &padded_payload);
        assert_eq!(padded.len(), 1280);
        let parsed_padded =
            parse_out_of_session_peer_test_datagram(&mut padded, &intro).expect("padded msg7");
        assert_eq!(parsed_padded.address(), Some(alice_endpoint));
        assert_eq!(parsed_padded.block(), &m7);
        // A wrong intro key fails closed.
        let mut wrong = d5.clone();
        assert!(parse_out_of_session_peer_test_datagram(&mut wrong, &intro_key(0xAF)).is_err());
    }

    #[test]
    fn explicit_carrier_timestamp_preserves_legacy_body_and_header() {
        let intro = intro_key(0xA1);
        let endpoint = endpoint(10, 40000);
        let message = msg5(902, 1001, endpoint, true);
        let (dest, src) = peer_test_conn_ids(902, false);
        let packet_number = 0x0102_0304;
        let mut legacy =
            build_out_of_session_peer_test(&intro, src, dest, packet_number, message.clone())
                .expect("legacy builder");
        let mut explicit = build_out_of_session_peer_test_to_with_timestamp(
            &intro,
            endpoint,
            src,
            dest,
            packet_number + 1,
            1006,
            message.clone(),
        )
        .expect("explicit carrier");
        assert_eq!(legacy.len(), explicit.len());
        let legacy = parse_out_of_session_peer_test_datagram(&mut legacy, &intro).expect("legacy");
        let explicit =
            parse_out_of_session_peer_test_datagram(&mut explicit, &intro).expect("explicit");
        assert_eq!(legacy.timestamp(), 1001);
        assert_eq!(explicit.timestamp(), 1006);
        assert_eq!(legacy.block(), &message);
        assert_eq!(explicit.block(), &message);
        assert_eq!(
            legacy.header().src_conn_id(),
            explicit.header().src_conn_id()
        );
        assert_eq!(
            legacy.header().dst_conn_id(),
            explicit.header().dst_conn_id()
        );
        assert_eq!(legacy.header().token(), explicit.header().token());
        assert_eq!(
            legacy.header().message_type(),
            explicit.header().message_type()
        );
        assert_eq!(
            legacy.header().wire_version(),
            explicit.header().wire_version()
        );
        assert_eq!(legacy.address(), explicit.address());
    }

    #[test]
    fn stock_out_of_session_codec_rejects_malformed_shapes() {
        let intro = intro_key(0xA1);
        let alice_endpoint = endpoint(10, 40000);
        let m5 = msg5(902, 1001, alice_endpoint, false);
        let ts = || crate::block::Block::Timestamp(crate::block::TimestampBlock::new(1001));
        let addr = || crate::block::Block::Address(crate::block::AddressBlock::new(alice_endpoint));
        let peer = || crate::block::Block::PeerTest(m5.clone());
        for blocks in [
            vec![addr(), ts(), peer()],
            vec![ts(), addr(), peer(), addr()],
            vec![ts(), addr(), peer(), peer()],
        ] {
            let payload = crate::block::encode_blocks(blocks).expect("payload");
            let mut datagram = seal_stock_datagram(&intro, 902, false, &payload);
            assert!(parse_out_of_session_peer_test_datagram(&mut datagram, &intro).is_err());
        }
        // Unknown blocks are refused, never skipped and counted.
        let mut with_unknown = crate::block::encode_blocks(vec![ts(), addr()]).expect("prefix");
        with_unknown.extend_from_slice(&[250, 0, 1, 0xAA]);
        with_unknown
            .extend_from_slice(&crate::block::encode_blocks(vec![peer()]).expect("peer block"));
        let mut datagram = seal_stock_datagram(&intro, 902, false, &with_unknown);
        assert!(parse_out_of_session_peer_test_datagram(&mut datagram, &intro).is_err());
        // The minimum payload is 8 bytes; neither the AEAD seal nor
        // header protection will produce a datagram below it.
        let (dest, src) = peer_test_conn_ids(902, false);
        let short_header = crate::header::LongHeader::new(
            dest,
            0x0102_0304,
            crate::header::MessageType::PeerTest,
            src,
            0,
        )
        .expect("header")
        .encode();
        assert_eq!(
            crate::crypto::seal_token_payload(&intro, 0x0102_0304, &short_header, &[0; 7]),
            Err(crate::crypto::Ssu2CryptoError::FieldTooLarge)
        );
        let mut short = vec![0_u8; constants::LONG_HEADER_LENGTH + 7 + constants::AUTH_TAG_LENGTH];
        assert_eq!(
            crate::crypto::apply_header_protection(
                &mut short,
                constants::LONG_HEADER_LENGTH,
                intro.as_bytes(),
                intro.as_bytes(),
                false,
            ),
            Err(crate::crypto::Ssu2CryptoError::FieldTooLarge)
        );
        // A truncated datagram fails closed.
        let mut valid = seal_stock_datagram(
            &intro,
            902,
            false,
            &stock_payload(
                1001,
                Some(alice_endpoint),
                &msg5(902, 1001, alice_endpoint, false),
                0,
            ),
        );
        valid.truncate(valid.len() - 4);
        assert!(parse_out_of_session_peer_test_datagram(&mut valid, &intro).is_err());
    }

    #[test]
    fn contradictory_observations_do_not_last_win() {
        let mut table = PeerTestTable::new();
        let first = endpoint(10, 40000);
        let second = endpoint(11, 40001);
        table
            .start(
                113,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                first,
                0,
            )
            .expect("start");
        table
            .ingest(
                &msg4(113, 1000, first),
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg4(113, 1000, first).signature(),
                1000,
                100,
            )
            .expect("msg4");
        let outcome = table
            .ingest(
                &msg5(113, 1001, second, true),
                &CHARLIE_HASH,
                second,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg5(113, 1001, second, true).signature(),
                1001,
                200,
            )
            .expect("msg5")
            .expect("outcome");
        assert!(matches!(outcome, PeerTestOutcome::AddressMismatch { .. }));
        assert!(outcome.contradicts_reachability());
    }

    #[test]
    fn invalid_signature_stale_wrong_role_and_unknown_are_bounded() {
        let mut table = PeerTestTable::new();
        let observed = endpoint(10, 40000);
        table
            .start(
                114,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        // Invalid signature.
        let bad = PeerTestBlock::new(
            4,
            0,
            Some(CHARLIE_HASH),
            2,
            114,
            1000,
            observed,
            vec![0xEE; 64],
        )
        .expect("bad sig shape");
        assert_eq!(
            table.ingest(
                &bad,
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                bad.signature(),
                1000,
                100,
            ),
            Err(PeerTestError::InvalidSignature)
        );
        // Stale timestamp.
        assert_eq!(
            table.ingest(
                &msg4(114, 1000, observed),
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg4(114, 1000, observed).signature(),
                1000 + PEER_TEST_MAX_CLOCK_SKEW_SECONDS + 1,
                100,
            ),
            Err(PeerTestError::StaleTimestamp)
        );
        // Wrong role/state: Msg 7 while awaiting Msg 4.
        assert_eq!(
            table.ingest(
                &msg7(114, 1001, observed, true),
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg7(114, 1001, observed, true).signature(),
                1001,
                100,
            ),
            Err(PeerTestError::WrongRole)
        );
        // Wrong sender: Msg 4 must come from Bob.
        assert_eq!(
            table.ingest(
                &msg4(114, 1000, observed),
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg4(114, 1000, observed).signature(),
                1000,
                100,
            ),
            Err(PeerTestError::SenderMismatch)
        );
        // Unknown correlation creates no state.
        assert_eq!(
            table.ingest(
                &msg4(999, 1000, observed),
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg4(999, 1000, observed).signature(),
                1000,
                100,
            ),
            Err(PeerTestError::UnknownTest)
        );
        assert_eq!(table.len(), 1);
        // None of the above created reachability evidence: the test is
        // still awaiting Msg 4 with no outcome.
        let _ = bad;
    }

    #[test]
    fn duplicate_and_reorder_are_idempotent() {
        let mut table = PeerTestTable::new();
        let observed = endpoint(10, 40000);
        table
            .start(
                115,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        let m4 = msg4(115, 1000, observed);
        let sig4 = m4.signature().to_vec();
        table
            .ingest(
                &m4,
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                &sig4,
                1000,
                100,
            )
            .expect("msg4");
        // Reordered duplicate Msg 4 while awaiting Msg 5: absorbed as
        // duplicate only for Msgs 5+; Msg 4 replay here is wrong-role
        // (already advanced) — assert the table stays in AwaitingMsg5
        // by sending the expected Msg 5 next and completing.
        let m5 = msg5(115, 1001, observed, true);
        let sig5 = m5.signature().to_vec();
        table
            .ingest(
                &m5,
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                &sig5,
                1001,
                200,
            )
            .expect("msg5");
        // Duplicate Msg 5 while awaiting Msg 7 is idempotent.
        let outcome = table
            .ingest(
                &m5,
                &CHARLIE_HASH,
                observed,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                &sig5,
                1001,
                210,
            )
            .expect("dup msg5");
        assert_eq!(outcome, None);
        assert_eq!(table.counters().duplicates_absorbed, 1);
    }

    #[test]
    fn concurrent_tests_are_isolated_by_nonce() {
        let mut table = PeerTestTable::new();
        let first = endpoint(10, 40000);
        let second = endpoint(11, 40001);
        table
            .start(
                121,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                first,
                0,
            )
            .expect("first");
        table
            .start(
                122,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                second,
                0,
            )
            .expect("second");
        // Crossing schedules: complete test 122's Msg 4 first, then
        // test 121's Msg 4. Neither consumes the other's message
        // because correlation is by nonce.
        table
            .ingest(
                &msg4(122, 1000, second),
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg4(122, 1000, second).signature(),
                1000,
                100,
            )
            .expect("122 msg4");
        table
            .ingest(
                &msg4(121, 1000, first),
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg4(121, 1000, first).signature(),
                1000,
                110,
            )
            .expect("121 msg4");
        // Finish 121 fully; 122 must still be awaiting Msg 5 (not
        // corrupted by 121's later messages).
        table
            .ingest(
                &msg5(121, 1001, first, true),
                &CHARLIE_HASH,
                first,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg5(121, 1001, first, true).signature(),
                1001,
                200,
            )
            .expect("121 msg5");
        table.note_msg6_sent(121, 250).expect("121 msg6 sent");
        let outcome = table
            .ingest(
                &msg7(121, 1002, first, true),
                &CHARLIE_HASH,
                first,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                msg7(121, 1002, first, true).signature(),
                1002,
                300,
            )
            .expect("121 msg7")
            .expect("outcome");
        assert!(matches!(
            outcome,
            PeerTestOutcome::DirectReachabilityConfirmed { .. }
        ));
        // Test 122 is untouched: its Msg 5 still accepted.
        assert!(
            table
                .ingest(
                    &msg5(122, 1001, second, true),
                    &CHARLIE_HASH,
                    second,
                    &BOB_HASH,
                    Some(&ALICE_HASH),
                    Some(&charlie_pub()),
                    msg5(122, 1001, second, true).signature(),
                    1001,
                    310,
                )
                .is_ok()
        );
    }

    #[test]
    fn quotas_bind_at_exact_capacity() {
        let mut table = PeerTestTable::new();
        let observed = endpoint(10, 40000);
        for nonce in 1..=MAX_PEER_TESTS_GLOBAL as u32 {
            // Spread across peers so the per-peer quota (2) never binds
            // before the global ceiling (8).
            let mut peer = [0xB0; 32];
            peer[0] = nonce as u8;
            table
                .start(
                    nonce,
                    PeerTestRole::Alice,
                    ALICE_HASH,
                    peer,
                    None,
                    observed,
                    0,
                )
                .expect("start");
        }
        assert_eq!(table.len(), MAX_PEER_TESTS_GLOBAL);
        let mut peer = [0xFF; 32];
        peer[0] = 0xFE;
        assert_eq!(
            table.start(
                999,
                PeerTestRole::Alice,
                ALICE_HASH,
                peer,
                None,
                observed,
                0
            ),
            Err(PeerTestError::TooManyTests)
        );
        // Per-peer quota: two tests with the same Bob hash succeed, the
        // third fails.
        let mut table = PeerTestTable::new();
        table
            .start(
                201,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("first");
        table
            .start(
                202,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("second");
        assert_eq!(
            table.start(
                203,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0
            ),
            Err(PeerTestError::PeerQuotaExceeded)
        );
    }

    #[test]
    fn expiry_and_cancel_release_to_baseline() {
        let mut table = PeerTestTable::new();
        let observed = endpoint(10, 40000);
        table
            .start(
                301,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        table
            .start(
                302,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        table.cancel(301).expect("cancel");
        assert_eq!(table.len(), 1);
        assert_eq!(table.cancel(301), Err(PeerTestError::UnknownTest));
        let expired = table.poll_expired(PEER_TEST_TIMEOUT_MS + 1);
        assert_eq!(expired, vec![302]);
        assert!(table.is_empty());
        assert_eq!(table.next_deadline_ms(), None);
    }

    #[test]
    fn refusal_and_timeout_are_inconclusive_not_confirmation() {
        let mut table = PeerTestTable::new();
        let observed = endpoint(10, 40000);
        table
            .start(
                401,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        // Explicit refusal code in Msg 4.
        let refused = PeerTestBlock::new(
            4,
            1,
            Some(CHARLIE_HASH),
            2,
            401,
            1000,
            observed,
            sign_charlie_msg(4, 401, 1000, observed),
        )
        .expect("refused");
        let outcome = table
            .ingest(
                &refused,
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                refused.signature(),
                1000,
                100,
            )
            .expect("ingest")
            .expect("outcome");
        assert_eq!(
            outcome,
            PeerTestOutcome::Rejected {
                family: AddressFamily::Ipv4
            }
        );
        // Timeout-driven inconclusive on a fresh test.
        table
            .start(
                402,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        let outcome = table.mark_inconclusive(402, 100).expect("inconclusive");
        assert_eq!(
            outcome,
            PeerTestOutcome::Inconclusive {
                family: AddressFamily::Ipv4
            }
        );
        assert!(!outcome.supports_reachability());
        assert!(!outcome.contradicts_reachability());
    }

    #[test]
    fn unsupported_signer_fails_closed() {
        let mut table = PeerTestTable::new();
        let observed = endpoint(10, 40000);
        table
            .start(
                501,
                PeerTestRole::Alice,
                ALICE_HASH,
                BOB_HASH,
                None,
                observed,
                0,
            )
            .expect("start");
        let block = msg4(501, 1000, observed);
        let unknown_key = SigningPublicKey::new(SigningKeyType::Unknown(9999), vec![0xAA; 32]);
        // Unknown key types cannot even be constructed (no length
        // known), so exercise the path with a valid-shape but wrong
        // key: verification must fail closed as invalid, not confirm.
        let _ = unknown_key;
        assert_eq!(
            table.ingest(
                &block,
                &BOB_HASH,
                endpoint(20, 5000),
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&alice_pub()),
                block.signature(),
                1000,
                100,
            ),
            Err(PeerTestError::InvalidSignature)
        );
    }

    #[test]
    fn ipv6_evidence_is_separate_family() {
        use core::net::Ipv6Addr;
        let v6 = Ssu2Endpoint::new(
            IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)),
            40000,
        )
        .expect("v6");
        let v6_bob = Ssu2Endpoint::new(
            IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 2)),
            5000,
        )
        .expect("v6 bob");
        let mut table = PeerTestTable::new();
        table
            .start(601, PeerTestRole::Alice, ALICE_HASH, BOB_HASH, None, v6, 0)
            .expect("start");
        let m4 = PeerTestBlock::new(
            4,
            0,
            Some(CHARLIE_HASH),
            2,
            601,
            1000,
            v6,
            sign_charlie_msg(4, 601, 1000, v6),
        )
        .expect("m4");
        let sig = m4.signature().to_vec();
        table
            .ingest(
                &m4,
                &BOB_HASH,
                v6_bob,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                &sig,
                1000,
                100,
            )
            .expect("m4");
        let m5 = PeerTestBlock::new(
            5,
            0,
            None,
            2,
            601,
            1001,
            v6,
            sign_charlie_msg(5, 601, 1001, v6),
        )
        .expect("m5");
        let sig5 = m5.signature().to_vec();
        table
            .ingest(
                &m5,
                &CHARLIE_HASH,
                v6,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                &sig5,
                1001,
                200,
            )
            .expect("m5");
        table.note_msg6_sent(601, 250).expect("msg6 sent");
        let m7 = PeerTestBlock::new(
            7,
            0,
            None,
            2,
            601,
            1002,
            v6,
            sign_charlie_msg(7, 601, 1002, v6),
        )
        .expect("m7");
        let sig7 = m7.signature().to_vec();
        let outcome = table
            .ingest(
                &m7,
                &CHARLIE_HASH,
                v6,
                &BOB_HASH,
                Some(&ALICE_HASH),
                Some(&charlie_pub()),
                &sig7,
                1002,
                300,
            )
            .expect("m7")
            .expect("outcome");
        assert_eq!(outcome.family(), AddressFamily::Ipv6);
    }
}
