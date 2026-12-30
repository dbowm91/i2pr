//! Bounded runtime-owned NTCP2 socket and link lifecycle helpers.
//!
//! This module is deliberately an adapter boundary. It owns Tokio TCP
//! objects, admission counters, deadlines, bounded queues, and supervised
//! reader/writer children; protocol codecs and handshake/data state remain in
//! `i2pr-transport-ntcp2`.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use i2pr_core::CancellationReason;
use i2pr_crypto::{X25519PrivateKey, router_identity_hash, verify_router_info};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use crate::ntcp2_driver::{
    HandshakeDriverConfig, HandshakeDriverError, HandshakeRun, drive_initiator_handshake,
    drive_responder_handshake_observed,
};
use crate::ntcp2_link::{AuthenticatedLink, AuthenticatedLinkStartError};
use crate::{
    BandwidthGovernor, BandwidthPeerKey, CancellationToken, ChildScope, ChildScopeError,
    ChildTaskFailure, HandshakeProgressObserver, HandshakeStageObservation,
};
use i2pr_proto::{Hash as RouterHash, RouterInfo};
use i2pr_transport_ntcp2::address::Ntcp2RouterAddress;
use i2pr_transport_ntcp2::frame::{ReceiveState, TransmitState};
use i2pr_transport_ntcp2::handshake::ClockSkewPolicy;
use i2pr_transport_ntcp2::state_machine::{InitiatorState, ResponderState};

/// Maps a handshake failure to a closed, non-secret diagnostic stage.
/// Protocol details, peer-controlled bytes, keys, and socket addresses stay
/// out of logs.
fn ntcp2_handshake_failure_stage(error: &HandshakeDriverError) -> &'static str {
    use i2pr_transport_ntcp2::handshake::HandshakeError;
    match error {
        HandshakeDriverError::Io(error) => match error.kind {
            IoErrorKind::Closed => "io_closed",
            IoErrorKind::Deadline => "io_deadline",
            IoErrorKind::Cancelled => "io_cancelled",
            IoErrorKind::Failed => "io_failed",
        },
        HandshakeDriverError::Protocol(error) => match error {
            HandshakeError::Truncated => "truncated",
            HandshakeError::InvalidFixedLength => "invalid_length",
            HandshakeError::ExcessivePadding => "excessive_padding",
            HandshakeError::MalformedOptions => "malformed_options",
            HandshakeError::DeobfuscationFailure => "deobfuscation",
            HandshakeError::AuthenticationFailure => "authentication",
            HandshakeError::TranscriptMismatch => "transcript",
            HandshakeError::InvalidKeyAgreement => "key_agreement",
            HandshakeError::WrongNetwork => "network_id",
            HandshakeError::StaleTimestamp => "stale_timestamp",
            HandshakeError::FutureTimestamp => "future_timestamp",
            HandshakeError::ReplayDetected => "replay",
            HandshakeError::ReplayCacheUnavailable => "replay_capacity",
            HandshakeError::PeerIdentityMismatch => "peer_identity",
            HandshakeError::TransportStaticKeyMismatch => "static_key",
            HandshakeError::RouterInfoMalformed => "router_info_malformed",
            HandshakeError::RouterInfoSignatureInvalid => "router_info_signature",
            HandshakeError::UnsupportedPeerKey => "unsupported_key",
            HandshakeError::StateViolation => "state_violation",
            HandshakeError::Cancelled => "cancelled",
            HandshakeError::DeadlineExpired => "deadline",
            HandshakeError::Disconnected => "disconnected",
            HandshakeError::LocalPolicyDenied => "local_policy",
            HandshakeError::HybridDisabled => "hybrid_disabled",
            HandshakeError::Codec(_) => "codec",
            HandshakeError::Crypto(_) => "crypto",
        },
        HandshakeDriverError::InvalidAction => "invalid_action",
        HandshakeDriverError::PaddingOutOfRange => "padding_out_of_range",
        HandshakeDriverError::RouterInfoTooLarge => "router_info_too_large",
        HandshakeDriverError::ResponderStage { phase_label, .. } => phase_label,
    }
}

/// Hard maximum for one NTCP2 runtime duration.
pub const MAX_NTCP2_RUNTIME_DURATION: Duration = Duration::from_secs(3_600);
/// Maximum accepted inbound-stream queue retained by one listener.
pub const MAX_NTCP2_ACCEPT_QUEUE: usize = 256;
/// Maximum bytes retained by one link queue item.
pub const MAX_NTCP2_LINK_MESSAGE_BYTES: usize = 65_535;

/// Local link identifier type used by runtime-only correlation.
pub type LinkId = u64;

/// A bounded category for runtime limit validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimeLimitKind {
    /// All pending inbound handshakes.
    PendingInbound,
    /// Pending attempts from one exact address.
    PendingPerIp,
    /// Pending attempts from one subnet prefix.
    PendingPerSubnet,
    /// Authenticated links owned by the runtime.
    ActiveLinks,
    /// Entries in the replay owner.
    ReplayEntries,
    /// Expiring dial backoff records.
    BackoffEntries,
    /// Entries waiting for one link writer.
    LinkQueueItems,
    /// Bytes waiting for one link writer.
    LinkQueueBytes,
}

/// Runtime resource limits for controlled NTCP2 services.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ntcp2RuntimeLimits {
    /// Maximum pending inbound handshakes.
    pub max_pending_inbound: usize,
    /// Maximum pending handshakes for one exact IP.
    pub max_pending_per_ip: usize,
    /// Maximum pending handshakes for one subnet prefix.
    pub max_pending_per_subnet: usize,
    /// Maximum active links.
    pub max_active_links: usize,
    /// Maximum replay entries.
    pub max_replay_entries: usize,
    /// Maximum expiring dial-backoff entries.
    pub max_backoff_entries: usize,
    /// Maximum queued writer items per link.
    pub max_link_queue_items: usize,
    /// Maximum queued writer bytes per link.
    pub max_link_queue_bytes: usize,
    /// Maximum accepted sockets waiting for the manager.
    pub max_accept_queue: usize,
}

impl Default for Ntcp2RuntimeLimits {
    fn default() -> Self {
        Self {
            max_pending_inbound: 64,
            max_pending_per_ip: 4,
            max_pending_per_subnet: 16,
            max_active_links: 128,
            max_replay_entries: 256,
            max_backoff_entries: 256,
            max_link_queue_items: 32,
            max_link_queue_bytes: 1 << 20,
            max_accept_queue: 32,
        }
    }
}

impl Ntcp2RuntimeLimits {
    /// Validates all nonzero, ordered limits.
    pub fn validate(self) -> Result<Self, Ntcp2RuntimeConfigError> {
        let values = [
            (RuntimeLimitKind::PendingInbound, self.max_pending_inbound),
            (RuntimeLimitKind::PendingPerIp, self.max_pending_per_ip),
            (
                RuntimeLimitKind::PendingPerSubnet,
                self.max_pending_per_subnet,
            ),
            (RuntimeLimitKind::ActiveLinks, self.max_active_links),
            (RuntimeLimitKind::ReplayEntries, self.max_replay_entries),
            (RuntimeLimitKind::BackoffEntries, self.max_backoff_entries),
            (RuntimeLimitKind::LinkQueueItems, self.max_link_queue_items),
            (RuntimeLimitKind::LinkQueueBytes, self.max_link_queue_bytes),
            (RuntimeLimitKind::PendingInbound, self.max_accept_queue),
        ];
        for (kind, value) in values {
            if value == 0 {
                return Err(Ntcp2RuntimeConfigError::ZeroLimit { kind });
            }
        }
        if self.max_accept_queue > MAX_NTCP2_ACCEPT_QUEUE {
            return Err(Ntcp2RuntimeConfigError::LimitTooLarge {
                kind: RuntimeLimitKind::PendingInbound,
                maximum: MAX_NTCP2_ACCEPT_QUEUE,
            });
        }
        if self.max_pending_per_ip > self.max_pending_inbound
            || self.max_pending_per_subnet > self.max_pending_inbound
        {
            return Err(Ntcp2RuntimeConfigError::InconsistentLimits);
        }
        Ok(self)
    }
}

/// Bounded timing policy for connect, handshake, I/O, queue, and drain work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ntcp2RuntimeDeadlines {
    /// TCP connect timeout.
    pub connect: Duration,
    /// Total handshake timeout.
    pub handshake: Duration,
    /// Read-idle timeout.
    pub read_idle: Duration,
    /// Write timeout.
    pub write: Duration,
    /// Queue admission timeout.
    pub queue_wait: Duration,
    /// Graceful duplicate/link drain timeout.
    pub drain: Duration,
}

impl Default for Ntcp2RuntimeDeadlines {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(5),
            handshake: Duration::from_secs(30),
            read_idle: Duration::from_secs(120),
            write: Duration::from_secs(30),
            queue_wait: Duration::from_secs(5),
            drain: Duration::from_secs(5),
        }
    }
}

impl Ntcp2RuntimeDeadlines {
    /// Validates all configured durations.
    pub fn validate(self) -> Result<Self, Ntcp2RuntimeConfigError> {
        let values = [
            ("connect", self.connect),
            ("handshake", self.handshake),
            ("read_idle", self.read_idle),
            ("write", self.write),
            ("queue_wait", self.queue_wait),
            ("drain", self.drain),
        ];
        for (field, value) in values {
            if value.is_zero() {
                return Err(Ntcp2RuntimeConfigError::ZeroDeadline { field });
            }
            if value > MAX_NTCP2_RUNTIME_DURATION {
                return Err(Ntcp2RuntimeConfigError::DeadlineTooLong { field });
            }
        }
        Ok(self)
    }
}

/// IPv4/IPv6 subnet prefixes used only for bounded admission accounting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpPrefixPolicy {
    /// IPv4 prefix width, normally `/24`.
    pub ipv4_prefix: u8,
    /// IPv6 prefix width, normally `/64`.
    pub ipv6_prefix: u8,
}

impl Default for IpPrefixPolicy {
    fn default() -> Self {
        Self {
            ipv4_prefix: 24,
            ipv6_prefix: 64,
        }
    }
}

impl IpPrefixPolicy {
    /// Validates family-specific prefix widths.
    pub const fn new(ipv4_prefix: u8, ipv6_prefix: u8) -> Result<Self, Ntcp2RuntimeConfigError> {
        if ipv4_prefix > 32 || ipv6_prefix > 128 {
            Err(Ntcp2RuntimeConfigError::InvalidPrefix)
        } else {
            Ok(Self {
                ipv4_prefix,
                ipv6_prefix,
            })
        }
    }

    fn key(self, ip: IpAddr) -> PrefixKey {
        match ip {
            IpAddr::V4(value) => PrefixKey::V4(mask_v4(value, self.ipv4_prefix)),
            IpAddr::V6(value) => PrefixKey::V6(mask_v6(value, self.ipv6_prefix)),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
enum PrefixKey {
    V4(Ipv4Addr),
    V6(Ipv6Addr),
}

fn mask_v4(value: Ipv4Addr, prefix: u8) -> Ipv4Addr {
    let bits = u32::from(value);
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    Ipv4Addr::from(bits & mask)
}

fn mask_v6(value: Ipv6Addr, prefix: u8) -> Ipv6Addr {
    let bits = u128::from(value);
    let mask = if prefix == 0 {
        0
    } else {
        u128::MAX << (128 - prefix)
    };
    Ipv6Addr::from(bits & mask)
}

/// Configuration validation failure for the runtime NTCP2 adapter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ntcp2RuntimeConfigError {
    /// A limit was zero.
    ZeroLimit { kind: RuntimeLimitKind },
    /// A limit exceeded an infrastructure ceiling.
    LimitTooLarge {
        /// Limit category.
        kind: RuntimeLimitKind,
        /// Maximum permitted value.
        maximum: usize,
    },
    /// Per-scope values cannot be satisfied by their global ceiling.
    InconsistentLimits,
    /// A deadline was zero.
    ZeroDeadline { field: &'static str },
    /// A deadline exceeded the runtime horizon.
    DeadlineTooLong { field: &'static str },
    /// A prefix was outside its address-family width.
    InvalidPrefix,
    /// The shared shaper cannot admit one maximum-size encrypted NTCP2 frame.
    BandwidthBurstTooSmall { minimum: usize },
}

impl fmt::Display for Ntcp2RuntimeConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroLimit { kind } => write!(formatter, "zero NTCP2 runtime limit: {kind:?}"),
            Self::LimitTooLarge { kind, maximum } => {
                write!(formatter, "NTCP2 runtime limit {kind:?} exceeds {maximum}")
            }
            Self::InconsistentLimits => formatter.write_str("inconsistent NTCP2 runtime limits"),
            Self::ZeroDeadline { field } => write!(formatter, "zero NTCP2 deadline: {field}"),
            Self::DeadlineTooLong { field } => {
                write!(formatter, "NTCP2 deadline exceeds its bound: {field}")
            }
            Self::InvalidPrefix => formatter.write_str("invalid IP prefix width"),
            Self::BandwidthBurstTooSmall { minimum } => write!(
                formatter,
                "NTCP2 bandwidth burst is too small; at least {minimum} bytes are required"
            ),
        }
    }
}

impl std::error::Error for Ntcp2RuntimeConfigError {}

/// Complete validated runtime policy.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Ntcp2RuntimeConfig {
    /// Resource limits.
    pub limits: Ntcp2RuntimeLimits,
    /// Timing limits.
    pub deadlines: Ntcp2RuntimeDeadlines,
    /// Subnet accounting policy.
    pub prefixes: IpPrefixPolicy,
    /// Operator opt-in for Proposal 169 NTCP2 hybrid ML-KEM-768.
    ///
    /// When false, handshakes stay classical and inbound hybrid MSB is refused.
    pub pq_hybrid_enabled: bool,
}

/// Borrowed local responder material for one controlled inbound handshake.
pub struct Ntcp2ResponderIdentity<'a> {
    static_secret: &'a [u8; 32],
    router_hash: [u8; 32],
    obfuscation_iv: [u8; 16],
    network_id: u8,
    router_info: &'a [u8],
}

impl<'a> Ntcp2ResponderIdentity<'a> {
    /// Binds static material and signed local RouterInfo for one handshake.
    pub const fn new(
        static_secret: &'a [u8; 32],
        router_hash: [u8; 32],
        obfuscation_iv: [u8; 16],
        network_id: u8,
        router_info: &'a [u8],
    ) -> Self {
        Self {
            static_secret,
            router_hash,
            obfuscation_iv,
            network_id,
            router_info,
        }
    }
}

impl fmt::Debug for Ntcp2ResponderIdentity<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Ntcp2ResponderIdentity")
            .field("static_secret", &"<redacted>")
            .field("router_hash", &self.router_hash)
            .field("obfuscation_iv", &"<redacted>")
            .field("network_id", &self.network_id)
            .field("router_info_length", &self.router_info.len())
            .finish()
    }
}

impl Ntcp2RuntimeConfig {
    /// Validates and returns this configuration.
    pub fn validate(self) -> Result<Self, Ntcp2RuntimeConfigError> {
        self.limits.validate()?;
        self.deadlines.validate()?;
        let _ = IpPrefixPolicy::new(self.prefixes.ipv4_prefix, self.prefixes.ipv6_prefix)?;
        Ok(self)
    }
}

/// Absolute monotonic runtime deadline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ntcp2Deadline(tokio::time::Instant);

impl Ntcp2Deadline {
    /// Creates a deadline after a bounded nonzero duration.
    pub fn after(duration: Duration) -> Result<Self, Ntcp2DeadlineError> {
        if duration.is_zero() {
            return Err(Ntcp2DeadlineError::Zero);
        }
        if duration > MAX_NTCP2_RUNTIME_DURATION {
            return Err(Ntcp2DeadlineError::TooLong);
        }
        Ok(Self(tokio::time::Instant::now() + duration))
    }

    /// Returns the remaining duration, or zero after expiry.
    pub fn remaining(self) -> Duration {
        self.0
            .saturating_duration_since(tokio::time::Instant::now())
    }
}

/// Deadline construction failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ntcp2DeadlineError {
    /// Zero durations are not useful for an I/O operation.
    Zero,
    /// Duration exceeds the runtime bound.
    TooLong,
}

impl fmt::Display for Ntcp2DeadlineError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Zero => "NTCP2 deadline must be nonzero",
            Self::TooLong => "NTCP2 deadline exceeds its bound",
        })
    }
}

impl std::error::Error for Ntcp2DeadlineError {}

/// Privacy-safe I/O categories.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IoErrorKind {
    /// The peer closed the stream.
    Closed,
    /// The operation exceeded its deadline.
    Deadline,
    /// The owner cancelled the operation.
    Cancelled,
    /// The operating system rejected the operation.
    Failed,
}

/// Exact read/write failure without retained OS error text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExactIoError {
    /// Fixed category of failure.
    pub kind: IoErrorKind,
}

impl fmt::Display for ExactIoError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "bounded NTCP2 I/O failed: {:?}", self.kind)
    }
}

impl std::error::Error for ExactIoError {}

/// Reads exactly the requested bytes under cancellation and a deadline.
pub async fn read_exact<R>(
    reader: &mut R,
    buffer: &mut [u8],
    deadline: Ntcp2Deadline,
    cancellation: &CancellationToken,
) -> Result<(), ExactIoError>
where
    R: AsyncRead + Unpin,
{
    if buffer.is_empty() {
        return Ok(());
    }
    if cancellation.is_cancelled() {
        return Err(ExactIoError {
            kind: IoErrorKind::Cancelled,
        });
    }
    let remaining = deadline.remaining();
    if remaining.is_zero() {
        return Err(ExactIoError {
            kind: IoErrorKind::Deadline,
        });
    }
    tokio::select! {
        biased;
        _ = cancellation.cancelled() => Err(ExactIoError { kind: IoErrorKind::Cancelled }),
        result = tokio::time::timeout(remaining, reader.read_exact(buffer)) => {
            match result {
                Ok(Ok(_)) => Ok(()),
                Ok(Err(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                    Err(ExactIoError { kind: IoErrorKind::Closed })
                }
                Ok(Err(_)) => Err(ExactIoError { kind: IoErrorKind::Failed }),
                Err(_) => Err(ExactIoError { kind: IoErrorKind::Deadline }),
            }
        }
    }
}

/// Writes all requested bytes under cancellation and a deadline.
pub async fn write_all_exact<W>(
    writer: &mut W,
    buffer: &[u8],
    deadline: Ntcp2Deadline,
    cancellation: &CancellationToken,
) -> Result<(), ExactIoError>
where
    W: AsyncWrite + Unpin,
{
    if buffer.is_empty() {
        return Ok(());
    }
    if cancellation.is_cancelled() {
        return Err(ExactIoError {
            kind: IoErrorKind::Cancelled,
        });
    }
    let remaining = deadline.remaining();
    if remaining.is_zero() {
        return Err(ExactIoError {
            kind: IoErrorKind::Deadline,
        });
    }
    tokio::select! {
        biased;
        _ = cancellation.cancelled() => Err(ExactIoError { kind: IoErrorKind::Cancelled }),
        result = tokio::time::timeout(remaining, writer.write_all(buffer)) => {
            match result {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                    Err(ExactIoError { kind: IoErrorKind::Closed })
                }
                Ok(Err(_)) => Err(ExactIoError { kind: IoErrorKind::Failed }),
                Err(_) => Err(ExactIoError { kind: IoErrorKind::Deadline }),
            }
        }
    }
}

/// Address-family category for privacy-safe observations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AddressFamily {
    /// IPv4.
    Ipv4,
    /// IPv6.
    Ipv6,
}

impl AddressFamily {
    fn of(address: IpAddr) -> Self {
        match address {
            IpAddr::V4(_) => Self::Ipv4,
            IpAddr::V6(_) => Self::Ipv6,
        }
    }
}

#[derive(Default)]
struct AdmissionState {
    total: usize,
    ips: HashMap<IpAddr, usize>,
    subnets: HashMap<PrefixKey, usize>,
}

/// A bounded pre-cryptography inbound admission owner.
#[derive(Clone)]
pub struct InboundAdmission {
    limits: Ntcp2RuntimeLimits,
    prefixes: IpPrefixPolicy,
    state: Arc<Mutex<AdmissionState>>,
}

impl fmt::Debug for InboundAdmission {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("InboundAdmission(..)")
    }
}

impl InboundAdmission {
    /// Creates a bounded admission owner.
    pub fn new(config: Ntcp2RuntimeConfig) -> Result<Self, Ntcp2RuntimeConfigError> {
        config.validate()?;
        Ok(Self {
            limits: config.limits,
            prefixes: config.prefixes,
            state: Arc::new(Mutex::new(AdmissionState::default())),
        })
    }

    /// Grants one exact inbound attempt or returns a typed denial.
    pub fn admit(&self, address: SocketAddr) -> Result<InboundPermit, AdmissionDenied> {
        let ip = address.ip();
        let subnet = self.prefixes.key(ip);
        let mut state = self
            .state
            .lock()
            .map_err(|_| AdmissionDenied::new(AdmissionRejection::StatePoisoned))?;
        if state.total >= self.limits.max_pending_inbound {
            return Err(AdmissionDenied::new(AdmissionRejection::GlobalLimit));
        }
        if state.ips.get(&ip).copied().unwrap_or(0) >= self.limits.max_pending_per_ip {
            return Err(AdmissionDenied::new(AdmissionRejection::IpLimit));
        }
        if state.subnets.get(&subnet).copied().unwrap_or(0) >= self.limits.max_pending_per_subnet {
            return Err(AdmissionDenied::new(AdmissionRejection::SubnetLimit));
        }
        state.total += 1;
        *state.ips.entry(ip).or_default() += 1;
        *state.subnets.entry(subnet).or_default() += 1;
        Ok(InboundPermit {
            state: Arc::clone(&self.state),
            ip,
            subnet,
        })
    }

    /// Returns privacy-safe admission counters.
    pub fn snapshot(&self) -> AdmissionSnapshot {
        let Ok(state) = self.state.lock() else {
            return AdmissionSnapshot {
                pending: 0,
                distinct_ips: 0,
                distinct_subnets: 0,
            };
        };
        AdmissionSnapshot {
            pending: state.total,
            distinct_ips: state.ips.len(),
            distinct_subnets: state.subnets.len(),
        }
    }
}

/// Typed admission rejection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionRejection {
    /// The global pending limit is full.
    GlobalLimit,
    /// The exact-IP limit is full.
    IpLimit,
    /// The subnet limit is full.
    SubnetLimit,
    /// State could not be inspected safely.
    StatePoisoned,
}

/// Privacy-safe admission denial.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdmissionDenied {
    /// Typed reason for denial.
    pub rejection: AdmissionRejection,
}

impl AdmissionDenied {
    const fn new(rejection: AdmissionRejection) -> Self {
        Self { rejection }
    }
}

impl fmt::Display for AdmissionDenied {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "NTCP2 inbound admission denied: {:?}",
            self.rejection
        )
    }
}

impl std::error::Error for AdmissionDenied {}

/// Exact inbound admission counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdmissionSnapshot {
    /// Current pending attempts.
    pub pending: usize,
    /// Number of exact IP buckets currently occupied.
    pub distinct_ips: usize,
    /// Number of subnet buckets currently occupied.
    pub distinct_subnets: usize,
}

/// One exact inbound admission lease.
pub struct InboundPermit {
    state: Arc<Mutex<AdmissionState>>,
    ip: IpAddr,
    subnet: PrefixKey,
}

impl fmt::Debug for InboundPermit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("InboundPermit(..)")
    }
}

impl Drop for InboundPermit {
    fn drop(&mut self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.total = state.total.saturating_sub(1);
        decrement(&mut state.ips, self.ip);
        decrement(&mut state.subnets, self.subnet);
    }
}

fn decrement<K: Eq + std::hash::Hash>(map: &mut HashMap<K, usize>, key: K) {
    if let Some(value) = map.get_mut(&key) {
        *value = value.saturating_sub(1);
        if *value == 0 {
            map.remove(&key);
        }
    }
}

/// A received stream waiting for a supervised link handoff.
pub struct InboundChunk {
    stream: TcpStream,
    permit: InboundPermit,
    family: AddressFamily,
}

impl fmt::Debug for InboundChunk {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InboundChunk")
            .field("family", &self.family)
            .field("stream", &"<owned>")
            .finish()
    }
}

impl InboundChunk {
    /// Returns its coarse address family.
    pub const fn family(&self) -> AddressFamily {
        self.family
    }

    /// Transfers the accepted stream and its admission lease together.
    ///
    /// The returned wrapper must remain owned by the handshake driver until
    /// authentication or a terminal failure. Dropping it releases admission.
    pub fn into_stream(self) -> AdmittedInboundStream {
        AdmittedInboundStream {
            stream: self.stream,
            permit: self.permit,
            family: self.family,
        }
    }
}

/// An accepted stream whose pending-handshake admission lease is still held.
pub struct AdmittedInboundStream {
    stream: TcpStream,
    permit: InboundPermit,
    family: AddressFamily,
}

impl fmt::Debug for AdmittedInboundStream {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AdmittedInboundStream")
            .field("family", &self.family)
            .field("stream", &"<owned>")
            .field("permit", &"<held>")
            .finish()
    }
}

impl AdmittedInboundStream {
    /// Returns the coarse address family.
    pub const fn family(&self) -> AddressFamily {
        self.family
    }

    /// Splits the stream from its still-held admission lease.
    pub fn into_parts(self) -> (TcpStream, InboundPermit, AddressFamily) {
        let Self {
            stream,
            permit,
            family,
        } = self;
        (stream, permit, family)
    }

    /// Drives a responder handshake while retaining this stream's pending
    /// admission permit. A failed handshake drops the permit; success returns
    /// an authenticated stream owner that still carries it until handoff.
    pub async fn drive_responder_handshake(
        self,
        state: i2pr_transport_ntcp2::state_machine::ResponderState,
        local_router_info: &[u8],
        replay: &ReplayCache,
        config: HandshakeDriverConfig,
        cancellation: &CancellationToken,
    ) -> Result<(AuthenticatedInboundStream, HandshakeRun), HandshakeDriverError> {
        self.drive_responder_handshake_observed(
            state,
            local_router_info,
            replay,
            config,
            cancellation,
            &crate::NoopHandshakeObserver,
        )
        .await
    }

    /// Drives a responder handshake while reporting only bounded phase and
    /// byte-count observations to a caller-owned observer.
    pub async fn drive_responder_handshake_observed(
        self,
        state: i2pr_transport_ntcp2::state_machine::ResponderState,
        local_router_info: &[u8],
        replay: &ReplayCache,
        config: HandshakeDriverConfig,
        cancellation: &CancellationToken,
        observer: &dyn HandshakeProgressObserver,
    ) -> Result<(AuthenticatedInboundStream, HandshakeRun), HandshakeDriverError> {
        let (mut stream, permit, family) = self.into_parts();
        let outcome = drive_responder_handshake_observed(
            state,
            &mut stream,
            local_router_info,
            replay,
            config,
            cancellation,
            observer,
        )
        .await;
        let run = outcome.result?;
        Ok((
            AuthenticatedInboundStream {
                stream,
                permit,
                family,
            },
            run,
        ))
    }
}

/// An authenticated inbound stream that still owns its pending admission
/// permit until the caller starts or rejects its active link.
pub struct AuthenticatedInboundStream {
    stream: TcpStream,
    permit: InboundPermit,
    family: AddressFamily,
}

impl fmt::Debug for AuthenticatedInboundStream {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AuthenticatedInboundStream")
            .field("family", &self.family)
            .field("stream", &"<owned>")
            .field("permit", &"<held>")
            .finish()
    }
}

impl AuthenticatedInboundStream {
    /// Returns the coarse address family.
    pub const fn family(&self) -> AddressFamily {
        self.family
    }

    /// Transfers the socket, pending permit, and family to an active-link
    /// composition root.
    pub fn into_parts(self) -> (TcpStream, InboundPermit, AddressFamily) {
        let Self {
            stream,
            permit,
            family,
        } = self;
        (stream, permit, family)
    }
}

impl AsyncRead for AdmittedInboundStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for AdmittedInboundStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(context, buffer)
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

/// A bounded listener handle receiving admitted streams.
pub struct ListenerHandle {
    receiver: mpsc::Receiver<InboundChunk>,
    cancellation: CancellationToken,
    local_addr: SocketAddr,
}

/// Privacy-safe listener counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListenerSnapshot {
    /// Number of queued stream slots represented by the handle.
    pub queued: usize,
    /// Bound address family.
    pub family: AddressFamily,
}

impl fmt::Debug for ListenerHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ListenerHandle")
            .field("local_addr", &"<redacted>")
            .finish()
    }
}

impl ListenerHandle {
    /// Receives the next admitted stream, or `None` after shutdown.
    pub async fn next(&mut self) -> Option<InboundChunk> {
        self.receiver.recv().await
    }

    /// Requests listener shutdown. The owning service scope still joins the
    /// accept task.
    pub fn shutdown(&self) {
        let _ = self
            .cancellation
            .cancel(CancellationReason::OperatorRequest);
    }

    /// Returns the bound address for controlled test setup.
    pub const fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }
}

impl Drop for ListenerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// A listener before it is attached to a supervised child scope.
pub struct BoundNtcp2Listener {
    listener: Arc<TcpListener>,
    admission: InboundAdmission,
    queue: usize,
}

impl fmt::Debug for BoundNtcp2Listener {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("BoundNtcp2Listener(..)")
    }
}

impl BoundNtcp2Listener {
    /// Binds a listener; this is the only socket-opening constructor.
    pub async fn bind(
        address: SocketAddr,
        admission: InboundAdmission,
    ) -> Result<Self, IoErrorKind> {
        let listener = TcpListener::bind(address)
            .await
            .map_err(|_| IoErrorKind::Failed)?;
        let queue = admission.limits.max_accept_queue;
        Ok(Self {
            listener: Arc::new(listener),
            admission,
            queue,
        })
    }

    /// Attaches the accept loop to an existing supervised child scope.
    pub fn start(self, scope: &ChildScope) -> Result<ListenerHandle, ChildScopeError> {
        let (sender, receiver) = mpsc::channel(self.queue);
        let cancellation = CancellationToken::new();
        let task_cancellation = cancellation.clone();
        let listener = Arc::clone(&self.listener);
        let admission = self.admission.clone();
        let local_addr = listener.local_addr().map_err(|_| ChildScopeError::Closed)?;
        scope.spawn(move |child| async move {
            loop {
                tokio::select! {
                    _ = child.cancelled() => return Ok(()),
                    _ = task_cancellation.cancelled() => return Ok(()),
                    accepted = listener.accept() => {
                        let (stream, address) = match accepted {
                            Ok(value) => value,
                            Err(_) => return Err(ChildTaskFailure::Explicit),
                        };
                        let Ok(permit) = admission.admit(address) else {
                            drop(stream);
                            continue;
                        };
                        let chunk = InboundChunk {
                            stream,
                            permit,
                            family: AddressFamily::of(address.ip()),
                        };
                        tokio::select! {
                            biased;
                            _ = child.cancelled() => return Ok(()),
                            _ = task_cancellation.cancelled() => return Ok(()),
                            result = sender.send(chunk) => {
                                if result.is_err() {
                                    return Ok(());
                                }
                            }
                        }
                    }
                }
            }
        })?;
        Ok(ListenerHandle {
            receiver,
            cancellation,
            local_addr,
        })
    }
}

/// A bounded replay-cache decision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplayCacheDecision {
    /// The token was absent and has been retained.
    Fresh,
    /// The token was already present and has been rejected.
    Replayed,
    /// The cache was full and fails closed.
    Full,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ReplayEntry {
    expires_at: u64,
}

/// Bounded runtime owner for handshake replay tokens.
#[derive(Clone)]
pub struct ReplayCache {
    maximum: usize,
    entries: Arc<Mutex<BTreeMap<[u8; 32], ReplayEntry>>>,
}

impl fmt::Debug for ReplayCache {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ReplayCache(..)")
    }
}

impl ReplayCache {
    /// Creates an empty cache with a fixed positive capacity.
    pub fn new(maximum: usize) -> Result<Self, Ntcp2RuntimeConfigError> {
        if maximum == 0 {
            return Err(Ntcp2RuntimeConfigError::ZeroLimit {
                kind: RuntimeLimitKind::ReplayEntries,
            });
        }
        Ok(Self {
            maximum,
            entries: Arc::new(Mutex::new(BTreeMap::new())),
        })
    }

    /// Checks and records a fixed-size token, expiring old entries first.
    pub fn check_and_record(
        &self,
        token: [u8; 32],
        now: u64,
        retention: u64,
    ) -> ReplayCacheDecision {
        let Ok(mut entries) = self.entries.lock() else {
            return ReplayCacheDecision::Full;
        };
        entries.retain(|_, entry| entry.expires_at > now);
        if entries.contains_key(&token) {
            return ReplayCacheDecision::Replayed;
        }
        if entries.len() >= self.maximum {
            return ReplayCacheDecision::Full;
        }
        entries.insert(
            token,
            ReplayEntry {
                expires_at: now.saturating_add(retention),
            },
        );
        ReplayCacheDecision::Fresh
    }

    /// Removes all entries during explicit runtime teardown.
    pub fn clear(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
        }
    }

    /// Returns a redacted cache snapshot.
    pub fn snapshot(&self) -> ReplayCacheSnapshot {
        let len = self
            .entries
            .lock()
            .map(|entries| entries.len())
            .unwrap_or(0);
        ReplayCacheSnapshot {
            entries: len,
            capacity: self.maximum,
        }
    }
}

/// Redacted replay-cache counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReplayCacheSnapshot {
    /// Current entries.
    pub entries: usize,
    /// Fixed capacity.
    pub capacity: usize,
}

/// Stable, redacted key for dial backoff.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct DialKey([u8; 32]);

/// Dial-key construction failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DialKeyError {
    /// A zero digest is reserved as an invalid sentinel.
    Zero,
}

impl DialKey {
    /// Creates a key from an opaque peer/address digest.
    pub const fn new(value: [u8; 32]) -> Self {
        Self(value)
    }

    /// Creates a key while rejecting the reserved all-zero value.
    pub fn try_new(value: [u8; 32]) -> Result<Self, DialKeyError> {
        if value == [0; 32] {
            Err(DialKeyError::Zero)
        } else {
            Ok(Self(value))
        }
    }
}

impl fmt::Debug for DialKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("DialKey(<redacted>)")
    }
}

/// Dial-backoff policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DialBackoffConfig {
    /// Initial delay.
    pub initial: Duration,
    /// Maximum delay.
    pub maximum: Duration,
    /// Maximum attempts retained per key.
    pub max_attempts: u16,
}

impl Default for DialBackoffConfig {
    fn default() -> Self {
        Self {
            initial: Duration::from_millis(100),
            maximum: Duration::from_secs(60),
            max_attempts: 8,
        }
    }
}

/// Result of consulting bounded backoff state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DialBackoffDecision {
    /// A dial may be attempted immediately.
    Allowed,
    /// A retry must wait for this bounded duration.
    Wait(Duration),
    /// No further retry is admitted for this key.
    Exhausted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct BackoffEntry {
    until: tokio::time::Instant,
    attempts: u16,
}

/// A bounded, expiring dial-backoff owner.
#[derive(Clone)]
pub struct DialAdmission {
    config: DialBackoffConfig,
    maximum: usize,
    entries: Arc<Mutex<HashMap<DialKey, BackoffEntry>>>,
}

impl fmt::Debug for DialAdmission {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("DialAdmission(..)")
    }
}

impl DialAdmission {
    /// Creates a bounded backoff owner.
    pub fn new(config: DialBackoffConfig, maximum: usize) -> Result<Self, Ntcp2RuntimeConfigError> {
        if config.initial.is_zero() || config.maximum.is_zero() || config.initial > config.maximum {
            return Err(Ntcp2RuntimeConfigError::ZeroDeadline { field: "backoff" });
        }
        if config.maximum > MAX_NTCP2_RUNTIME_DURATION || config.max_attempts == 0 {
            return Err(Ntcp2RuntimeConfigError::DeadlineTooLong { field: "backoff" });
        }
        if maximum == 0 {
            return Err(Ntcp2RuntimeConfigError::ZeroLimit {
                kind: RuntimeLimitKind::BackoffEntries,
            });
        }
        Ok(Self {
            config,
            maximum,
            entries: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// Checks whether a key may be attempted now.
    pub fn check(&self, key: DialKey) -> DialBackoffDecision {
        let Ok(mut entries) = self.entries.lock() else {
            return DialBackoffDecision::Exhausted;
        };
        let now = tokio::time::Instant::now();
        entries.retain(|_, entry| entry.until > now);
        let Some(entry) = entries.get(&key) else {
            return DialBackoffDecision::Allowed;
        };
        if entry.attempts >= self.config.max_attempts {
            DialBackoffDecision::Exhausted
        } else {
            DialBackoffDecision::Wait(entry.until.saturating_duration_since(now))
        }
    }

    /// Records a failed attempt with bounded exponential delay.
    pub fn record_failure(&self, key: DialKey) -> DialBackoffDecision {
        let Ok(mut entries) = self.entries.lock() else {
            return DialBackoffDecision::Exhausted;
        };
        let now = tokio::time::Instant::now();
        entries.retain(|_, entry| entry.until > now);
        if !entries.contains_key(&key) && entries.len() >= self.maximum {
            return DialBackoffDecision::Exhausted;
        }
        let entry = entries.entry(key).or_insert(BackoffEntry {
            until: now,
            attempts: 0,
        });
        entry.attempts = entry.attempts.saturating_add(1);
        let exponent = u32::from(entry.attempts.saturating_sub(1).min(15));
        let delay = self
            .config
            .initial
            .checked_mul(1_u32 << exponent)
            .unwrap_or(self.config.maximum)
            .min(self.config.maximum);
        entry.until = now + delay;
        DialBackoffDecision::Wait(delay)
    }

    /// Clears a successful key.
    pub fn clear(&self, key: DialKey) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.remove(&key);
        }
    }

    /// Returns bounded backoff entry count.
    pub fn snapshot(&self) -> DialBackoffSnapshot {
        let entries = self.entries.lock().map(|value| value.len()).unwrap_or(0);
        DialBackoffSnapshot {
            entries,
            capacity: self.maximum,
        }
    }
}

/// Redacted backoff counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DialBackoffSnapshot {
    /// Current entries.
    pub entries: usize,
    /// Capacity.
    pub capacity: usize,
}

/// The address scope an outbound NTCP2 dial may reach.
///
/// A scope is only an address admission rule for an already authorized
/// outbound dial. It never widens the router's reachability, never publishes
/// an address, and never selects a peer: it decides which literal addresses
/// an authorized dial may connect to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ntcp2DialScope {
    /// Only loopback addresses are admissible (the controlled qualification profile).
    Loopback,
    /// Only RFC1918 IPv4 literals are admissible (the guarded operator profile).
    PrivateLan,
    /// Only globally routable unicast literals are admissible (the
    /// operator public-dial authority).
    Public,
}

impl Ntcp2DialScope {
    /// Returns the stable scope name used in tracing stages and receipts.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Loopback => "loopback",
            Self::PrivateLan => "private_lan",
            Self::Public => "public",
        }
    }

    /// Returns the refusal stage name for a scope that admitted no address.
    fn no_address_stage(&self) -> &'static str {
        match self {
            Self::Loopback => "no_loopback_ntcp2_address",
            Self::PrivateLan => "no_private_lan_ntcp2_address",
            Self::Public => "no_public_ntcp2_address",
        }
    }

    /// Returns whether one literal peer address is admissible in this scope.
    ///
    /// The loopback rule is exactly the runtime's historical clamp. The
    /// private-LAN rule accepts RFC1918 IPv4 literals only: loopback, the
    /// unspecified address, public IPv4, IPv6 (including unique-local and
    /// IPv4-mapped forms) are all refused.
    pub fn admits(&self, ip: IpAddr) -> bool {
        match self {
            Self::Loopback => ip.is_loopback(),
            Self::PrivateLan => matches!(ip, IpAddr::V4(address) if address.is_private()),
            Self::Public => is_globally_routable_unicast(ip),
        }
    }
}

/// Whether one literal is a globally routable unicast address.
///
/// This is the admission rule of the operator public-dial authority. It
/// refuses every address another scope owns — loopback and RFC1918 — and
/// every address that is never a peer: the unspecified address, multicast,
/// broadcast, link-local, carrier-grade NAT, benchmarking, documentation and
/// reserved space, unique-local IPv6 and IPv4-mapped forms. A public-dial
/// scope therefore admits strictly more than the loopback and private-LAN
/// scopes, and never an address either of them already owns.
pub fn is_globally_routable_unicast(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(address) => {
            let octets = address.octets();
            !(address.is_loopback()
                || address.is_private()
                || address.is_unspecified()
                || address.is_multicast()
                || address.is_link_local()
                || address.is_broadcast()
                || address.is_documentation()
                || (octets[0] == 100 && (octets[1] & 0xC0) == 64)
                || (octets[0] == 198 && (octets[1] & 0xFE) == 18)
                || octets[0] >= 240)
        }
        IpAddr::V6(address) => {
            let segments = address.segments();
            !(address.is_loopback()
                || address.is_unspecified()
                || address.is_multicast()
                || (segments[0] & 0xFE00) == 0xFC00
                || (segments[0] & 0xFFC0) == 0xFE80
                || (segments[0] == 0x2001 && segments[1] == 0x0DB8)
                || address.to_ipv4_mapped().is_some())
        }
    }
}

/// Typed result of an outbound dial.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DialOutcome {
    /// A TCP stream was connected.
    Connected,
    /// Backoff or global admission rejected the attempt.
    ResourceDenied,
    /// The caller cancelled.
    Cancelled,
    /// The deadline elapsed.
    Deadline,
    /// The socket operation failed.
    Failed,
    /// No advertised address fell inside the caller's permitted scope.
    AddressOutOfScope,
}

/// An admitted outbound TCP attempt.
pub struct DialAttempt {
    stream: TcpStream,
    family: AddressFamily,
    key: DialKey,
    backoff: DialAdmission,
}

impl fmt::Debug for DialAttempt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DialAttempt")
            .field("family", &self.family)
            .field("stream", &"<owned>")
            .finish()
    }
}

impl DialAttempt {
    /// Returns the coarse family of the connected target.
    pub const fn family(&self) -> AddressFamily {
        self.family
    }

    /// Transfers the socket to a link owner.
    pub fn into_stream(self) -> TcpStream {
        self.stream
    }

    /// Marks the attempt authenticated and clears its retry backoff.
    ///
    /// A successful TCP connect alone is not sufficient to clear backoff;
    /// callers must invoke this only after the NTCP2 handshake authenticates.
    pub fn mark_authenticated(&self) {
        self.backoff.clear(self.key);
    }

    /// Drives an initiator handshake while retaining this dial attempt's
    /// socket and backoff owner. The caller must mark the returned attempt
    /// authenticated only after this method succeeds.
    pub async fn drive_initiator_handshake(
        mut self,
        state: i2pr_transport_ntcp2::state_machine::InitiatorState,
        local_router_info: &[u8],
        replay: &ReplayCache,
        config: HandshakeDriverConfig,
        cancellation: &CancellationToken,
    ) -> Result<(Self, HandshakeRun), HandshakeDriverError> {
        let result = drive_initiator_handshake(
            state,
            &mut self.stream,
            local_router_info,
            replay,
            config,
            cancellation,
        )
        .await;
        match result {
            Ok(handshake) => Ok((self, handshake)),
            Err(error) => {
                let _ = self.backoff.record_failure(self.key);
                Err(error)
            }
        }
    }

    /// Drives an initiator handshake and emits bounded stage metadata for a
    /// controlled qualification path. No handshake bytes or peer text enter
    /// the observer.
    async fn drive_initiator_handshake_observed(
        mut self,
        state: i2pr_transport_ntcp2::state_machine::InitiatorState,
        local_router_info: &[u8],
        replay: &ReplayCache,
        config: HandshakeDriverConfig,
        cancellation: &CancellationToken,
    ) -> Result<(Self, HandshakeRun), HandshakeDriverError> {
        let observer = TracingHandshakeObserver;
        let outcome = crate::drive_initiator_handshake_observed(
            state,
            &mut self.stream,
            local_router_info,
            replay,
            config,
            cancellation,
            &observer,
        )
        .await;
        match outcome.result {
            Ok(handshake) => Ok((self, handshake)),
            Err(error) => {
                let _ = self.backoff.record_failure(self.key);
                Err(error)
            }
        }
    }
}

struct TracingHandshakeObserver;

impl HandshakeProgressObserver for TracingHandshakeObserver {
    fn observe(&self, observation: HandshakeStageObservation) {
        tracing::info!(
            stage = observation.stage,
            io_result = observation.io_result.as_str(),
            expected_octets = observation.expected_octets,
            completed_octets = observation.completed_octets,
            elapsed_millis = observation.elapsed_millis,
            "controlled NTCP2 outbound handshake stage"
        );
    }
}

struct TracingResponderHandshakeObserver;

impl HandshakeProgressObserver for TracingResponderHandshakeObserver {
    fn observe(&self, observation: HandshakeStageObservation) {
        tracing::info!(
            stage = observation.stage,
            io_result = observation.io_result.as_str(),
            expected_octets = observation.expected_octets,
            completed_octets = observation.completed_octets,
            elapsed_millis = observation.elapsed_millis,
            "controlled NTCP2 inbound handshake stage"
        );
    }
}

/// A bounded outcome for link writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteOutcome {
    /// The bytes entered the bounded writer queue.
    Accepted,
    /// The link queue is full.
    QueueFull,
    /// The caller cancelled or exceeded its deadline.
    Cancelled,
    /// The link is closed.
    Closed,
}

/// Typed link send failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkSendError {
    /// Message exceeded the fixed runtime bound.
    TooLarge,
    /// The link queue was full at its deadline.
    QueueFull,
    /// Caller cancellation won.
    Cancelled,
    /// Link was closed.
    Closed,
}

/// Terminal link category.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkTermination {
    /// Owner requested shutdown.
    Cancelled,
    /// Reader observed EOF.
    PeerClosed,
    /// A bounded I/O operation failed.
    IoFailure,
    /// A sibling task failed.
    SiblingFailure,
}

/// Redacted link counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkSnapshot {
    /// Local link identifier.
    pub id: u64,
    /// Coarse family.
    pub family: AddressFamily,
    /// Current queued item count.
    pub queued_items: usize,
    /// Current queued bytes.
    pub queued_bytes: usize,
    /// Bytes read by the supervised reader.
    pub read_bytes: u64,
    /// Bytes written by the supervised writer.
    pub written_bytes: u64,
    /// Whether link teardown has started.
    pub closed: bool,
    /// Number of attempted queue releases that found no matching reservation.
    pub queue_release_underflows: u64,
}

/// A bounded runtime owner for authenticated link slots.
#[derive(Clone)]
pub struct ActiveLinkAdmission {
    maximum: usize,
    used: Arc<AtomicUsize>,
}

impl fmt::Debug for ActiveLinkAdmission {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ActiveLinkAdmission(..)")
    }
}

impl ActiveLinkAdmission {
    /// Creates an active-link owner with a positive capacity.
    pub fn new(maximum: usize) -> Result<Self, Ntcp2RuntimeConfigError> {
        if maximum == 0 {
            return Err(Ntcp2RuntimeConfigError::ZeroLimit {
                kind: RuntimeLimitKind::ActiveLinks,
            });
        }
        Ok(Self {
            maximum,
            used: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// Attempts to reserve one active-link slot.
    pub fn admit(&self) -> Result<ActiveLinkPermit, ActiveLinkAdmissionError> {
        let mut used = self.used.load(Ordering::Acquire);
        loop {
            if used >= self.maximum {
                return Err(ActiveLinkAdmissionError::LimitReached {
                    maximum: self.maximum,
                });
            }
            match self.used.compare_exchange_weak(
                used,
                used + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Ok(ActiveLinkPermit {
                        used: Arc::clone(&self.used),
                    });
                }
                Err(current) => used = current,
            }
        }
    }

    /// Returns the privacy-safe active-link count and capacity.
    pub fn snapshot(&self) -> ActiveLinkSnapshot {
        ActiveLinkSnapshot {
            active: self.used.load(Ordering::Acquire),
            capacity: self.maximum,
        }
    }
}

/// Typed active-link admission failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActiveLinkAdmissionError {
    /// The configured active-link limit is full.
    LimitReached { maximum: usize },
}

impl fmt::Display for ActiveLinkAdmissionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LimitReached { maximum } => {
                write!(formatter, "active NTCP2 link limit reached: {maximum}")
            }
        }
    }
}

impl std::error::Error for ActiveLinkAdmissionError {}

/// One non-cloneable active-link slot lease.
pub struct ActiveLinkPermit {
    used: Arc<AtomicUsize>,
}

impl fmt::Debug for ActiveLinkPermit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ActiveLinkPermit(..)")
    }
}

impl Drop for ActiveLinkPermit {
    fn drop(&mut self) {
        let _ = self
            .used
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |value| {
                value.checked_sub(1)
            });
    }
}

/// Privacy-safe active-link counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActiveLinkSnapshot {
    /// Current active-link leases.
    pub active: usize,
    /// Configured active-link capacity.
    pub capacity: usize,
}

/// Failure while creating a resource-owned link.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkStartError {
    /// No active-link slot was available.
    ActiveLink(ActiveLinkAdmissionError),
    /// The child scope could not retain a reader or writer child.
    ChildScope(ChildScopeError),
}

impl fmt::Display for LinkStartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ActiveLink(error) => error.fmt(formatter),
            Self::ChildScope(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for LinkStartError {}

struct LinkState {
    closed: AtomicBool,
    queued_items: AtomicUsize,
    queued_bytes: AtomicUsize,
    read_bytes: AtomicU64,
    written_bytes: AtomicU64,
    queue_release_underflows: AtomicU64,
}

struct QueuedFrame {
    bytes: Vec<u8>,
    state: Arc<LinkState>,
}

impl Drop for QueuedFrame {
    fn drop(&mut self) {
        release_counter(
            &self.state.queued_items,
            1,
            &self.state.queue_release_underflows,
        );
        release_counter(
            &self.state.queued_bytes,
            self.bytes.len(),
            &self.state.queue_release_underflows,
        );
    }
}

fn release_counter(counter: &AtomicUsize, amount: usize, underflows: &AtomicU64) {
    let result = counter.fetch_update(Ordering::AcqRel, Ordering::Acquire, |value| {
        value.checked_sub(amount)
    });
    if result.is_err() {
        underflows.fetch_add(1, Ordering::Relaxed);
        counter.store(0, Ordering::Release);
    }
}

fn reserve_queue(
    state: &LinkState,
    length: usize,
    maximum_items: usize,
    maximum_bytes: usize,
) -> bool {
    if length > maximum_bytes {
        return false;
    }
    let mut items = state.queued_items.load(Ordering::Acquire);
    loop {
        if items >= maximum_items {
            return false;
        }
        match state.queued_items.compare_exchange_weak(
            items,
            items + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => break,
            Err(current) => items = current,
        }
    }

    let mut bytes = state.queued_bytes.load(Ordering::Acquire);
    loop {
        let Some(next) = bytes.checked_add(length) else {
            state.queued_items.fetch_sub(1, Ordering::AcqRel);
            return false;
        };
        if next > maximum_bytes {
            state.queued_items.fetch_sub(1, Ordering::AcqRel);
            return false;
        }
        match state.queued_bytes.compare_exchange_weak(
            bytes,
            next,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return true,
            Err(current) => bytes = current,
        }
    }
}

async fn read_once_bounded<R>(
    reader: &mut R,
    buffer: &mut [u8],
    idle: Duration,
    cancellation: &CancellationToken,
) -> Result<usize, ExactIoError>
where
    R: AsyncRead + Unpin,
{
    if cancellation.is_cancelled() {
        return Err(ExactIoError {
            kind: IoErrorKind::Cancelled,
        });
    }
    if idle.is_zero() {
        return Err(ExactIoError {
            kind: IoErrorKind::Deadline,
        });
    }
    tokio::select! {
        biased;
        _ = cancellation.cancelled() => Err(ExactIoError { kind: IoErrorKind::Cancelled }),
        result = tokio::time::timeout(idle, reader.read(buffer)) => match result {
            Ok(Ok(length)) => Ok(length),
            Ok(Err(_)) => Err(ExactIoError { kind: IoErrorKind::Failed }),
            Err(_) => Err(ExactIoError { kind: IoErrorKind::Deadline }),
        },
    }
}

/// An owned link façade backed by supervised reader/writer children.
pub struct LinkHandle {
    id: u64,
    family: AddressFamily,
    cancellation: CancellationToken,
    sender: mpsc::Sender<QueuedFrame>,
    state: Arc<LinkState>,
    maximum_items: usize,
    maximum_bytes: usize,
    _active_permit: Option<ActiveLinkPermit>,
}

impl fmt::Debug for LinkHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LinkHandle")
            .field("id", &self.id)
            .field("family", &self.family)
            .field("snapshot", &self.snapshot())
            .finish()
    }
}

impl LinkHandle {
    /// Starts a reader and writer child for one connected stream.
    pub fn start(
        scope: &ChildScope,
        stream: TcpStream,
        family: AddressFamily,
        id: u64,
        limits: Ntcp2RuntimeLimits,
    ) -> Result<Self, ChildScopeError> {
        Self::start_with_deadlines(
            scope,
            stream,
            family,
            id,
            limits,
            Ntcp2RuntimeDeadlines::default(),
        )
    }

    /// Starts a link whose actual child I/O uses the supplied deadlines.
    pub fn start_with_deadlines(
        scope: &ChildScope,
        stream: TcpStream,
        family: AddressFamily,
        id: u64,
        limits: Ntcp2RuntimeLimits,
        deadlines: Ntcp2RuntimeDeadlines,
    ) -> Result<Self, ChildScopeError> {
        Self::start_inner(scope, stream, family, id, limits, deadlines, None)
    }

    /// Starts a link while retaining an active-link lease until link drop.
    pub fn start_with_admission(
        scope: &ChildScope,
        stream: TcpStream,
        family: AddressFamily,
        id: u64,
        limits: Ntcp2RuntimeLimits,
        deadlines: Ntcp2RuntimeDeadlines,
        admission: &ActiveLinkAdmission,
    ) -> Result<Self, LinkStartError> {
        let permit = admission.admit().map_err(LinkStartError::ActiveLink)?;
        Self::start_inner(scope, stream, family, id, limits, deadlines, Some(permit))
            .map_err(LinkStartError::ChildScope)
    }

    fn start_inner(
        scope: &ChildScope,
        stream: TcpStream,
        family: AddressFamily,
        id: u64,
        limits: Ntcp2RuntimeLimits,
        deadlines: Ntcp2RuntimeDeadlines,
        active_permit: Option<ActiveLinkPermit>,
    ) -> Result<Self, ChildScopeError> {
        let (sender, mut receiver): (mpsc::Sender<QueuedFrame>, mpsc::Receiver<QueuedFrame>) =
            mpsc::channel(limits.max_link_queue_items);
        let cancellation = CancellationToken::new();
        let shared = Arc::new(LinkState {
            closed: AtomicBool::new(false),
            queued_items: AtomicUsize::new(0),
            queued_bytes: AtomicUsize::new(0),
            read_bytes: AtomicU64::new(0),
            written_bytes: AtomicU64::new(0),
            queue_release_underflows: AtomicU64::new(0),
        });
        let (mut reader, mut writer) = stream.into_split();
        let reader_cancel = cancellation.clone();
        let reader_state = Arc::clone(&shared);
        let writer_cancel = cancellation.clone();
        let writer_state = Arc::clone(&shared);
        scope.spawn(move |child| async move {
            let mut buffer = [0_u8; 4096];
            loop {
                tokio::select! {
                    biased;
                    _ = child.cancelled() => break,
                    _ = reader_cancel.cancelled() => break,
                    result = read_once_bounded(
                        &mut reader,
                        &mut buffer,
                        deadlines.read_idle,
                        &reader_cancel,
                    ) => match result {
                        Ok(0) => {
                            reader_state.closed.store(true, Ordering::Release);
                            let _ = reader_cancel.cancel(CancellationReason::ParentScope);
                            break;
                        }
                        Ok(length) => {
                            reader_state.read_bytes.fetch_add(length as u64, Ordering::Relaxed);
                        }
                        Err(_) => {
                            reader_state.closed.store(true, Ordering::Release);
                            let _ = reader_cancel.cancel(CancellationReason::ParentScope);
                            break;
                        }
                    }
                }
            }
            Ok(())
        })?;
        if let Err(error) = scope.spawn(move |child| async move {
            loop {
                tokio::select! {
                    biased;
                    _ = child.cancelled() => break,
                    _ = writer_cancel.cancelled() => break,
                    item = receiver.recv() => match item {
                        Some(entry) => {
                            let length = entry.bytes.len();
                            let write_result = match Ntcp2Deadline::after(deadlines.write) {
                                Ok(deadline) => write_all_exact(
                                    &mut writer,
                                    &entry.bytes,
                                    deadline,
                                    &writer_cancel,
                                ).await,
                                Err(_) => Err(ExactIoError { kind: IoErrorKind::Deadline }),
                            };
                            if write_result.is_err() {
                                writer_state.closed.store(true, Ordering::Release);
                                let _ = writer_cancel.cancel(CancellationReason::ParentScope);
                                break;
                            }
                            writer_state.written_bytes.fetch_add(length as u64, Ordering::Relaxed);
                        }
                        None => break,
                    }
                }
            }
            Ok(())
        }) {
            let _ = cancellation.cancel(CancellationReason::ParentScope);
            return Err(error);
        }
        Ok(Self {
            id,
            family,
            cancellation,
            sender,
            state: shared,
            maximum_items: limits.max_link_queue_items,
            maximum_bytes: limits.max_link_queue_bytes,
            _active_permit: active_permit,
        })
    }

    /// Attempts to queue one bounded write under a caller deadline.
    pub async fn send(
        &self,
        bytes: Vec<u8>,
        deadline: Ntcp2Deadline,
        cancellation: &CancellationToken,
    ) -> Result<WriteOutcome, LinkSendError> {
        if bytes.is_empty() || bytes.len() > MAX_NTCP2_LINK_MESSAGE_BYTES {
            return Err(LinkSendError::TooLarge);
        }
        if self.state.closed.load(Ordering::Acquire) {
            return Err(LinkSendError::Closed);
        }
        let length = bytes.len();
        if !reserve_queue(&self.state, length, self.maximum_items, self.maximum_bytes) {
            return Err(LinkSendError::QueueFull);
        }
        let entry = QueuedFrame {
            bytes,
            state: Arc::clone(&self.state),
        };
        let send = tokio::select! {
            biased;
            _ = cancellation.cancelled() => Err(LinkSendError::Cancelled),
            _ = self.cancellation.cancelled() => Err(LinkSendError::Closed),
            result = tokio::time::timeout(deadline.remaining(), self.sender.send(entry)) => {
                match result {
                    Ok(Ok(())) => Ok(WriteOutcome::Accepted),
                    Ok(Err(_)) => Err(LinkSendError::Closed),
                    Err(_) => Err(LinkSendError::QueueFull),
                }
            }
        };
        send
    }

    /// Queues one bounded write using the configured queue-wait deadline.
    pub async fn send_with_deadlines(
        &self,
        bytes: Vec<u8>,
        deadlines: Ntcp2RuntimeDeadlines,
        cancellation: &CancellationToken,
    ) -> Result<WriteOutcome, LinkSendError> {
        let deadline =
            Ntcp2Deadline::after(deadlines.queue_wait).map_err(|_| LinkSendError::QueueFull)?;
        self.send(bytes, deadline, cancellation).await
    }

    /// Requests cancellation; the service scope remains responsible for join.
    pub fn close(&self) {
        let _ = self
            .cancellation
            .cancel(CancellationReason::OperatorRequest);
        self.state.closed.store(true, Ordering::Release);
    }

    /// Returns privacy-safe counters.
    pub fn snapshot(&self) -> LinkSnapshot {
        LinkSnapshot {
            id: self.id,
            family: self.family,
            queued_items: self.state.queued_items.load(Ordering::Acquire),
            queued_bytes: self.state.queued_bytes.load(Ordering::Acquire),
            read_bytes: self.state.read_bytes.load(Ordering::Acquire),
            written_bytes: self.state.written_bytes.load(Ordering::Acquire),
            closed: self.state.closed.load(Ordering::Acquire),
            queue_release_underflows: self.state.queue_release_underflows.load(Ordering::Acquire),
        }
    }
}

impl Drop for LinkHandle {
    fn drop(&mut self) {
        self.close();
    }
}

/// Fixed runtime event categories.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ntcp2EventKind {
    /// Listener accepted an admitted stream.
    Accepted,
    /// Admission rejected a stream.
    AdmissionDenied,
    /// Dial completed.
    DialCompleted,
    /// Link was replaced or drained.
    LinkReplaced,
    /// Link closed.
    LinkClosed,
    /// The bounded handshake deadline elapsed.
    HandshakeTimeout,
    /// Replay admission rejected the handshake token.
    ReplayRejected,
    /// Peer timestamp was outside the configured skew window.
    SkewRejected,
    /// Authenticated peer identity, static key, or network did not match.
    PeerMismatch,
    /// A handshake message was malformed or outside its bounds.
    MalformedHandshake,
    /// Handshake or frame authentication failed.
    AuthenticationFailed,
    /// An authenticated frame or block was malformed.
    FrameRejected,
    /// A bounded queue or resource could not admit work.
    QueueDenied,
    /// A read-idle deadline elapsed.
    ReadDeadline,
    /// A write deadline elapsed.
    WriteDeadline,
    /// The link closed through a typed orderly termination.
    OrderlyTermination,
    /// Cleanup did not complete within the owning scope.
    CleanupFailure,
}

/// Privacy-safe runtime event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ntcp2Event {
    /// Fixed category.
    pub kind: Ntcp2EventKind,
    /// Optional local link ID.
    pub link_id: Option<u64>,
    /// Coarse address family.
    pub family: Option<AddressFamily>,
}

/// Aggregate runtime snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuntimeSnapshot {
    /// Admission counters.
    pub admission: AdmissionSnapshot,
    /// Active-link lease counters.
    pub active_links: ActiveLinkSnapshot,
    /// Replay counters.
    pub replay: ReplayCacheSnapshot,
    /// Backoff counters.
    pub backoff: DialBackoffSnapshot,
}

/// Small runtime service owner for controlled NTCP2 socket setup.
#[derive(Clone)]
pub struct Ntcp2RuntimeService {
    config: Ntcp2RuntimeConfig,
    admission: InboundAdmission,
    active_links: ActiveLinkAdmission,
    replay: ReplayCache,
    backoff: DialAdmission,
    bandwidth: Option<BandwidthGovernor>,
}

impl fmt::Debug for Ntcp2RuntimeService {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Ntcp2RuntimeService(..)")
    }
}

impl Ntcp2RuntimeService {
    /// Creates a bounded runtime service without opening a socket.
    pub fn new(config: Ntcp2RuntimeConfig) -> Result<Self, Ntcp2RuntimeConfigError> {
        Self::new_with_bandwidth(config, None)
    }

    /// Creates a dormant or controlled NTCP2 service with a shared process governor.
    pub fn new_with_bandwidth(
        config: Ntcp2RuntimeConfig,
        bandwidth: Option<BandwidthGovernor>,
    ) -> Result<Self, Ntcp2RuntimeConfigError> {
        config.validate()?;
        if let Some(governor) = &bandwidth {
            let shaper = governor.config();
            let usable_percent = 100_u64 - u64::from(shaper.control_reserve_percent);
            let maximum_wire = i2pr_transport_ntcp2::constants::MAX_WIRE_FRAME_LENGTH as u64;
            let minimum_burst = maximum_wire
                .saturating_mul(100)
                .div_ceil(usable_percent)
                .min(usize::MAX as u64) as usize;
            if shaper.burst_bytes < minimum_burst {
                return Err(Ntcp2RuntimeConfigError::BandwidthBurstTooSmall {
                    minimum: minimum_burst,
                });
            }
        }
        Ok(Self {
            admission: InboundAdmission::new(config)?,
            active_links: ActiveLinkAdmission::new(config.limits.max_active_links)?,
            replay: ReplayCache::new(config.limits.max_replay_entries)?,
            backoff: DialAdmission::new(
                DialBackoffConfig::default(),
                config.limits.max_backoff_entries,
            )?,
            bandwidth,
            config,
        })
    }

    /// Creates a supervised child scope for a controlled composition root.
    pub fn child_scope(&self, parent: &CancellationToken) -> ChildScope {
        ChildScope::new(
            parent,
            crate::ChildFailurePolicy::FailParent,
            crate::observability::TaskCounters::new(),
        )
    }

    /// Starts a bounded listener under a caller-owned service scope.
    pub async fn listen(
        &self,
        address: SocketAddr,
        scope: &ChildScope,
    ) -> Result<ListenerHandle, IoErrorKind> {
        BoundNtcp2Listener::bind(address, self.admission.clone())
            .await?
            .start(scope)
            .map_err(|_| IoErrorKind::Failed)
    }

    /// Authenticates one admitted inbound socket using this service's
    /// configured handshake deadline and replay owner.
    pub async fn authenticate_inbound(
        &self,
        inbound: InboundChunk,
        identity: Ntcp2ResponderIdentity<'_>,
        cancellation: &CancellationToken,
    ) -> Result<(AuthenticatedInboundStream, HandshakeRun), HandshakeDriverError> {
        let local_static = X25519PrivateKey::from_bytes(*identity.static_secret);
        let ephemeral = X25519PrivateKey::generate(&mut i2pr_crypto::OsRng)
            .map_err(i2pr_transport_ntcp2::handshake::HandshakeError::from)
            .map_err(HandshakeDriverError::Protocol)?;
        let responder = if self.config.pq_hybrid_enabled {
            ResponderState::new_hybrid_acceptor(
                local_static,
                ephemeral,
                None,
                identity.router_hash,
                identity.obfuscation_iv,
                identity.network_id,
                ClockSkewPolicy::default_compatibility(),
            )
        } else {
            ResponderState::new(
                local_static,
                ephemeral,
                None,
                identity.router_hash,
                identity.obfuscation_iv,
                identity.network_id,
                ClockSkewPolicy::default_compatibility(),
            )
        }
        .map_err(HandshakeDriverError::Protocol)?;
        let config = HandshakeDriverConfig {
            deadlines: self.config.deadlines,
            ..HandshakeDriverConfig::default()
        };
        inbound
            .into_stream()
            .drive_responder_handshake_observed(
                responder,
                identity.router_info,
                &self.replay,
                config,
                cancellation,
                &TracingResponderHandshakeObserver,
            )
            .await
    }

    /// Selects and dials one literal loopback NTCP2 address from a
    /// signature-verified RouterInfo, authenticates the advertised peer, and
    /// promotes the socket into the ordinary bounded link owner.
    ///
    /// Loopback restriction is intentional for the daemon's controlled
    /// qualification profile. Public routing policy belongs to a separately
    /// qualified profile and cannot be enabled by this helper.
    ///
    /// This is the [`Ntcp2DialScope::Loopback`] form of
    /// [`Self::dial_authenticated_peer_in_scope`].
    #[allow(clippy::too_many_arguments)]
    pub async fn dial_authenticated_loopback_peer(
        &self,
        scope: &ChildScope,
        peer_info: &RouterInfo,
        expected_peer_hash: [u8; 32],
        local_static: X25519PrivateKey,
        local_router_info: &[u8],
        network_id: u8,
        id: u64,
        cancellation: &CancellationToken,
    ) -> Result<AuthenticatedLink, DialOutcome> {
        self.dial_authenticated_peer_in_scope(
            Ntcp2DialScope::Loopback,
            scope,
            peer_info,
            expected_peer_hash,
            local_static,
            local_router_info,
            network_id,
            id,
            cancellation,
        )
        .await
    }

    /// Selects and dials one literal NTCP2 address from a signature-verified
    /// RouterInfo under the caller's address scope, authenticates the
    /// advertised peer, and promotes the socket into the ordinary bounded link
    /// owner.
    ///
    /// The scope decides which advertised addresses may be selected. Every
    /// other check is unchanged: the peer signature, the network id, the
    /// expected router hash, the address expiry, the admission and backoff
    /// rules, the deadline, the cancellation, and the link promotion.
    ///
    /// [`Ntcp2DialScope::Loopback`] reproduces the historical loopback clamp
    /// exactly. [`Ntcp2DialScope::PrivateLan`] admits only RFC1918 IPv4
    /// literals, for a guarded operator qualification profile that never
    /// publishes or advertises its endpoint.
    #[allow(clippy::too_many_arguments)]
    pub async fn dial_authenticated_peer_in_scope(
        &self,
        scope: Ntcp2DialScope,
        child_scope: &ChildScope,
        peer_info: &RouterInfo,
        expected_peer_hash: [u8; 32],
        local_static: X25519PrivateKey,
        local_router_info: &[u8],
        network_id: u8,
        id: u64,
        cancellation: &CancellationToken,
    ) -> Result<AuthenticatedLink, DialOutcome> {
        if verify_router_info(peer_info).is_err() {
            tracing::info!(
                stage = "router_info_signature",
                "controlled NTCP2 outbound dial rejected"
            );
            return Err(DialOutcome::Failed);
        }
        if peer_info.options().get("netId") != Some(network_id.to_string().as_str()) {
            tracing::info!(
                stage = "network_id",
                "controlled NTCP2 outbound dial rejected"
            );
            return Err(DialOutcome::Failed);
        }
        let peer_hash = match router_identity_hash(peer_info.router_identity()) {
            Ok(hash) => hash,
            Err(_) => {
                tracing::info!(
                    stage = "router_hash",
                    "controlled NTCP2 outbound dial rejected"
                );
                return Err(DialOutcome::Failed);
            }
        };
        if peer_hash.as_bytes() != &expected_peer_hash {
            tracing::info!(
                stage = "router_hash_mismatch",
                "controlled NTCP2 outbound dial rejected"
            );
            return Err(DialOutcome::Failed);
        }
        let now_ms = match std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|duration| u64::try_from(duration.as_millis()).ok())
        {
            Some(now_ms) => now_ms,
            None => {
                tracing::info!(
                    stage = "clock_unavailable",
                    "controlled NTCP2 outbound dial rejected"
                );
                return Err(DialOutcome::Failed);
            }
        };
        let mut target = None;
        let mut scope_refused = false;
        for address in peer_info.addresses() {
            let Ok(address) = Ntcp2RouterAddress::parse(address) else {
                continue;
            };
            let expiration_ms = address.expiration().as_millis();
            if expiration_ms != 0 && expiration_ms <= now_ms {
                continue;
            }
            let Some(endpoint) = address.endpoint() else {
                continue;
            };
            if !scope.admits(endpoint.ip()) {
                scope_refused = true;
                continue;
            }
            let Ok(target_value) = address.resolved_dial_target(endpoint.socket_addr()) else {
                continue;
            };
            target = Some(target_value);
            break;
        }
        let target = match target {
            Some(target) => target,
            None => {
                tracing::info!(
                    stage = scope.no_address_stage(),
                    dial_scope = scope.name(),
                    "controlled NTCP2 outbound dial rejected"
                );
                return Err(if scope_refused {
                    DialOutcome::AddressOutOfScope
                } else {
                    DialOutcome::Failed
                });
            }
        };
        let attempt = match self.dial(target.socket_addr(), cancellation).await {
            Ok(attempt) => attempt,
            Err(outcome) => {
                tracing::info!(
                    stage = "tcp_connect",
                    ?outcome,
                    "controlled NTCP2 outbound dial rejected"
                );
                return Err(outcome);
            }
        };
        let ephemeral = match X25519PrivateKey::generate(&mut i2pr_crypto::OsRng) {
            Ok(key) => key,
            Err(_) => {
                tracing::info!(
                    stage = "ephemeral_key",
                    "controlled NTCP2 outbound dial rejected"
                );
                return Err(DialOutcome::Failed);
            }
        };
        let state = match if self.config.pq_hybrid_enabled && target.peer_offers_mlkem768() {
            InitiatorState::new_hybrid_outbound(
                local_static,
                ephemeral,
                target.expected_static_public_key(),
                Some(RouterHash::from_bytes(expected_peer_hash)),
                expected_peer_hash,
                *target.obfuscation_iv().as_bytes(),
                network_id,
                ClockSkewPolicy::default_compatibility(),
            )
        } else {
            InitiatorState::new(
                local_static,
                ephemeral,
                target.expected_static_public_key(),
                Some(RouterHash::from_bytes(expected_peer_hash)),
                expected_peer_hash,
                *target.obfuscation_iv().as_bytes(),
                network_id,
                ClockSkewPolicy::default_compatibility(),
            )
        } {
            Ok(state) => state,
            Err(_) => {
                tracing::info!(
                    stage = "initiator_state",
                    "controlled NTCP2 outbound dial rejected"
                );
                return Err(DialOutcome::Failed);
            }
        };
        let handshake_config = HandshakeDriverConfig {
            deadlines: self.config.deadlines,
            padding: crate::PaddingProfile::Representative,
            ..HandshakeDriverConfig::default()
        };
        let (attempt, handshake) = match attempt
            .drive_initiator_handshake_observed(
                state,
                local_router_info,
                &self.replay,
                handshake_config,
                cancellation,
            )
            .await
        {
            Ok(result) => result,
            Err(error) => {
                tracing::info!(
                    stage = "noise_handshake",
                    failure_stage = ntcp2_handshake_failure_stage(&error),
                    "controlled NTCP2 outbound dial rejected"
                );
                return Err(DialOutcome::Failed);
            }
        };
        if handshake.authenticated.peer().router_hash.as_bytes() != &expected_peer_hash {
            tracing::info!(
                stage = "authenticated_peer_mismatch",
                "controlled NTCP2 outbound dial rejected"
            );
            return Err(DialOutcome::Failed);
        }
        self.promote_authenticated_dial(child_scope, attempt, handshake, id)
            .map_err(|_| {
                tracing::info!(
                    stage = "link_promotion",
                    "controlled NTCP2 outbound dial rejected"
                );
                DialOutcome::ResourceDenied
            })
    }

    /// Dials one resolved literal target under the configured deadline.
    pub async fn dial(
        &self,
        address: SocketAddr,
        cancellation: &CancellationToken,
    ) -> Result<DialAttempt, DialOutcome> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        address.hash(&mut hasher);
        let digest = hasher.finish().to_be_bytes();
        let mut key_bytes = [0_u8; 32];
        for chunk in key_bytes.chunks_exact_mut(digest.len()) {
            chunk.copy_from_slice(&digest);
        }
        self.dial_with_key(address, DialKey::new(key_bytes), cancellation)
            .await
    }

    /// Dials one target after consulting the caller-supplied retry key.
    ///
    /// A connected [`DialAttempt`] retains the key and backoff owner. The
    /// caller must call [`DialAttempt::mark_authenticated`] after the
    /// complete handshake; TCP connect alone never clears retry state.
    pub async fn dial_with_key(
        &self,
        address: SocketAddr,
        key: DialKey,
        cancellation: &CancellationToken,
    ) -> Result<DialAttempt, DialOutcome> {
        if !matches!(self.backoff.check(key), DialBackoffDecision::Allowed) {
            return Err(DialOutcome::ResourceDenied);
        }
        let deadline = Ntcp2Deadline::after(self.config.deadlines.connect)
            .map_err(|_| DialOutcome::Deadline)?;
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => Err(DialOutcome::Cancelled),
            result = tokio::time::timeout(deadline.remaining(), TcpStream::connect(address)) => {
                match result {
                    Ok(Ok(stream)) => Ok(DialAttempt {
                        stream,
                        family: AddressFamily::of(address.ip()),
                        key,
                        backoff: self.backoff.clone(),
                    }),
                    Ok(Err(_)) => {
                        let _ = self.backoff.record_failure(key);
                        Err(DialOutcome::Failed)
                    }
                    Err(_) => {
                        let _ = self.backoff.record_failure(key);
                        Err(DialOutcome::Deadline)
                    }
                }
            }
        }
    }

    /// Returns the admission owner for callers that perform explicit accept.
    pub fn admission(&self) -> &InboundAdmission {
        &self.admission
    }

    /// Returns the replay owner.
    pub fn replay_cache(&self) -> &ReplayCache {
        &self.replay
    }

    /// Returns the backoff owner.
    pub fn dial_admission(&self) -> &DialAdmission {
        &self.backoff
    }

    /// Starts a supervised link while enforcing the configured active-link
    /// limit. The supplied socket must already have completed authentication
    /// in the caller's runtime-owned handshake driver.
    pub fn start_link(
        &self,
        scope: &ChildScope,
        stream: TcpStream,
        family: AddressFamily,
        id: u64,
    ) -> Result<LinkHandle, LinkStartError> {
        LinkHandle::start_with_admission(
            scope,
            stream,
            family,
            id,
            self.config.limits,
            self.config.deadlines,
            &self.active_links,
        )
    }

    /// Starts a supervised authenticated NTCP2 frame owner after handshake.
    ///
    /// Unlike [`Self::start_link`], this path retains protocol frame state and
    /// exposes parsed authenticated frames rather than raw byte counters.
    #[allow(clippy::too_many_arguments)]
    pub fn start_authenticated_link(
        &self,
        scope: &ChildScope,
        stream: TcpStream,
        family: AddressFamily,
        id: u64,
        transmit: TransmitState,
        receive: ReceiveState,
        peer_key: BandwidthPeerKey,
    ) -> Result<AuthenticatedLink, AuthenticatedLinkStartError> {
        AuthenticatedLink::start_with_admission(
            scope,
            stream,
            family,
            id,
            transmit,
            receive,
            self.config.limits,
            self.config.deadlines,
            &self.active_links,
            self.bandwidth.clone(),
            peer_key,
        )
    }

    /// Promotes an authenticated inbound stream into the frame owner while
    /// releasing pending admission only after active-link admission succeeds.
    pub fn promote_authenticated_inbound(
        &self,
        scope: &ChildScope,
        inbound: AuthenticatedInboundStream,
        handshake: HandshakeRun,
        id: u64,
    ) -> Result<AuthenticatedLink, AuthenticatedLinkStartError> {
        let (stream, permit, family) = inbound.into_parts();
        let peer_key =
            BandwidthPeerKey::from_hash(*handshake.authenticated.peer().router_hash.as_bytes());
        let key_agreement = handshake.authenticated.key_agreement();
        let (transmit, receive) = handshake.authenticated.into_data_phase();
        let link =
            self.start_authenticated_link(scope, stream, family, id, transmit, receive, peer_key)?;
        tracing::info!(
            direction = "inbound",
            link_generation = id,
            key_agreement = key_agreement.as_str(),
            "NTCP2 authenticated key agreement completed"
        );
        drop(permit);
        Ok(link)
    }

    /// Promotes a successfully authenticated outbound dial into the frame
    /// owner and clears retry backoff only at that same authenticated gate.
    pub fn promote_authenticated_dial(
        &self,
        scope: &ChildScope,
        attempt: DialAttempt,
        handshake: HandshakeRun,
        id: u64,
    ) -> Result<AuthenticatedLink, AuthenticatedLinkStartError> {
        attempt.mark_authenticated();
        let family = attempt.family();
        let stream = attempt.into_stream();
        let peer_key =
            BandwidthPeerKey::from_hash(*handshake.authenticated.peer().router_hash.as_bytes());
        let key_agreement = handshake.authenticated.key_agreement();
        let (transmit, receive) = handshake.authenticated.into_data_phase();
        let link =
            self.start_authenticated_link(scope, stream, family, id, transmit, receive, peer_key)?;
        tracing::info!(
            direction = "outbound",
            link_generation = id,
            key_agreement = key_agreement.as_str(),
            "NTCP2 authenticated key agreement completed"
        );
        Ok(link)
    }

    /// Returns active-link lease counters.
    pub fn active_link_snapshot(&self) -> ActiveLinkSnapshot {
        self.active_links.snapshot()
    }

    /// Returns aggregate privacy-safe counters.
    pub fn snapshot(&self) -> RuntimeSnapshot {
        RuntimeSnapshot {
            admission: self.admission.snapshot(),
            active_links: self.active_links.snapshot(),
            replay: self.replay.snapshot(),
            backoff: self.backoff.snapshot(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn i2p_base64(bytes: &[u8]) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-~";
        let mut output = String::new();
        for chunk in bytes.chunks(3) {
            let mut value = 0_u32;
            for byte in chunk {
                value = (value << 8) | u32::from(*byte);
            }
            value <<= 8 * (3 - chunk.len());
            let digits = if chunk.len() == 1 {
                2
            } else if chunk.len() == 2 {
                3
            } else {
                4
            };
            for index in 0..digits {
                output.push(ALPHABET[((value >> (18 - 6 * index)) & 0x3f) as usize] as char);
            }
            for _ in digits..4 {
                output.push('=');
            }
        }
        output
    }

    fn signed_peer_info(
        bundle: &i2pr_crypto::RouterIdentityBundle,
        static_key: [u8; 32],
        iv: [u8; 16],
        endpoint: SocketAddr,
        network_id: u8,
    ) -> RouterInfo {
        signed_peer_info_with_expiration(
            bundle,
            static_key,
            iv,
            endpoint,
            network_id,
            i2pr_proto::Date::from_millis(0),
        )
    }

    fn signed_peer_info_with_expiration(
        bundle: &i2pr_crypto::RouterIdentityBundle,
        static_key: [u8; 32],
        iv: [u8; 16],
        endpoint: SocketAddr,
        network_id: u8,
        address_expiration: i2pr_proto::Date,
    ) -> RouterInfo {
        signed_peer_info_with_profile(
            bundle,
            static_key,
            iv,
            endpoint,
            network_id,
            address_expiration,
            false,
        )
    }

    fn signed_peer_info_with_profile(
        bundle: &i2pr_crypto::RouterIdentityBundle,
        static_key: [u8; 32],
        iv: [u8; 16],
        endpoint: SocketAddr,
        network_id: u8,
        address_expiration: i2pr_proto::Date,
        hybrid: bool,
    ) -> RouterInfo {
        let mut options = vec![
            ("host".to_owned(), endpoint.ip().to_string()),
            ("port".to_owned(), endpoint.port().to_string()),
            ("v".to_owned(), "2".to_owned()),
            ("s".to_owned(), i2p_base64(&static_key)),
            ("i".to_owned(), i2p_base64(&iv)),
        ];
        if hybrid {
            options.push(("pq".to_owned(), "4".to_owned()));
        }
        let address = i2pr_proto::RouterAddress::new(
            1,
            address_expiration,
            "NTCP2".to_owned(),
            i2pr_proto::Mapping::from_entries(options).expect("address options"),
        )
        .expect("address");
        bundle
            .sign_router_info(
                i2pr_proto::Date::from_millis(1_000),
                vec![address],
                Vec::new(),
                i2pr_proto::Mapping::from_entries(vec![(
                    "netId".to_owned(),
                    network_id.to_string(),
                )])
                .expect("router options"),
            )
            .expect("signed RouterInfo")
    }

    #[tokio::test]
    async fn outbound_selection_rejects_expired_router_address_before_connect() {
        use i2pr_crypto::{OsRng, RouterIdentityBundle, X25519PrivateKey};

        let bundle = RouterIdentityBundle::from_private_bytes([0x31; 32], [0x32; 32], &mut OsRng)
            .expect("peer identity");
        let static_key = X25519PrivateKey::from_bytes([0x51; 32]);
        let endpoint = "127.0.0.1:1".parse().expect("loopback endpoint");
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("wall clock")
            .as_millis() as u64;
        let peer_info = signed_peer_info_with_expiration(
            &bundle,
            static_key.public_bytes(),
            [0x71; 16],
            endpoint,
            2,
            i2pr_proto::Date::from_millis(now_ms.saturating_sub(1)),
        );
        let peer_hash = bundle.identity().hash().expect("peer hash");
        let runtime = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).expect("runtime");
        let cancellation = CancellationToken::new();
        let scope = runtime.child_scope(&cancellation);
        let local_bundle =
            RouterIdentityBundle::from_private_bytes([0x41; 32], [0x42; 32], &mut OsRng)
                .expect("local identity");
        let local_info = signed_peer_info(
            &local_bundle,
            X25519PrivateKey::from_bytes([0x61; 32]).public_bytes(),
            [0x72; 16],
            endpoint,
            2,
        )
        .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
        .expect("local RouterInfo");

        assert!(matches!(
            runtime
                .dial_authenticated_loopback_peer(
                    &scope,
                    &peer_info,
                    *peer_hash.as_bytes(),
                    X25519PrivateKey::from_bytes([0x62; 32]),
                    &local_info,
                    2,
                    1,
                    &cancellation,
                )
                .await,
            Err(DialOutcome::Failed)
        ));
        assert_eq!(runtime.snapshot().admission.pending, 0);
        let _ = scope.shutdown().await;
    }

    #[test]
    fn limits_and_prefixes_are_bounded() {
        assert!(IpPrefixPolicy::new(33, 64).is_err());
        assert!(Ntcp2RuntimeConfig::default().validate().is_ok());
        let limits = Ntcp2RuntimeLimits {
            max_pending_per_ip: 0,
            ..Default::default()
        };
        assert!(matches!(
            limits.validate(),
            Err(Ntcp2RuntimeConfigError::ZeroLimit { .. })
        ));
    }

    #[tokio::test]
    async fn outbound_loopback_selection_completes_authenticated_session() {
        check_outbound_loopback_session(false, false).await;
    }

    #[tokio::test]
    async fn outbound_signed_pq_hint_and_local_policy_select_authenticated_key_agreement() {
        check_outbound_loopback_session(false, false).await;
        check_outbound_loopback_session(false, true).await;
        check_outbound_loopback_session(true, false).await;
        check_outbound_loopback_session(true, true).await;
    }

    async fn check_outbound_loopback_session(initiator_hybrid: bool, responder_hybrid: bool) {
        use i2pr_crypto::{OsRng, RouterIdentityBundle, X25519PrivateKey};
        use i2pr_proto::{
            Date, DeliveryStatusMessage, I2npBody, I2npMessage, MAX_I2NP_PAYLOAD_SIZE,
        };
        use i2pr_transport_ntcp2::state_machine::KeyAgreement;

        fn status_bytes(envelope_id: u32, body_id: u32) -> Vec<u8> {
            I2npMessage::new_short_transport(
                envelope_id,
                1_800_000_000,
                I2npBody::DeliveryStatus(DeliveryStatusMessage::new(
                    body_id,
                    Date::from_millis(1_000),
                )),
            )
            .expect("status message")
            .encode_short_transport_to_vec(MAX_I2NP_PAYLOAD_SIZE)
            .expect("status encoding")
        }

        let responder_bundle =
            RouterIdentityBundle::from_private_bytes([0x31; 32], [0x32; 32], &mut OsRng)
                .expect("responder identity");
        let initiator_bundle =
            RouterIdentityBundle::from_private_bytes([0x41; 32], [0x42; 32], &mut OsRng)
                .expect("initiator identity");
        let responder_static = X25519PrivateKey::from_bytes([0x51; 32]);
        let initiator_static = X25519PrivateKey::from_bytes([0x61; 32]);
        let responder_iv = [0x71; 16];
        let cancellation = CancellationToken::new();
        let responder_scope = ChildScope::new(
            &cancellation,
            crate::ChildFailurePolicy::FailParent,
            crate::observability::TaskCounters::new(),
        );
        let initiator_scope = ChildScope::new(
            &cancellation,
            crate::ChildFailurePolicy::FailParent,
            crate::observability::TaskCounters::new(),
        );
        let responder = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig {
            pq_hybrid_enabled: responder_hybrid,
            ..Ntcp2RuntimeConfig::default()
        })
        .expect("runtime");
        let initiator = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig {
            pq_hybrid_enabled: initiator_hybrid,
            ..Ntcp2RuntimeConfig::default()
        })
        .expect("runtime");
        let mut listener = responder
            .listen(
                "127.0.0.1:0".parse().expect("loopback address"),
                &responder_scope,
            )
            .await
            .expect("listener");
        let endpoint = listener.local_addr();
        let peer_info = signed_peer_info_with_profile(
            &responder_bundle,
            responder_static.public_bytes(),
            responder_iv,
            endpoint,
            2,
            Date::from_millis(0),
            responder_hybrid,
        );
        let peer_hash = responder_bundle.identity().hash().expect("peer hash");
        let peer_info_bytes = peer_info
            .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .expect("peer RouterInfo bytes");
        let local_address = i2pr_proto::RouterAddress::new(
            1,
            i2pr_proto::Date::from_millis(86_400_000),
            "NTCP2".to_owned(),
            i2pr_proto::Mapping::from_entries(vec![
                ("v".to_owned(), "2".to_owned()),
                ("s".to_owned(), i2p_base64(&initiator_static.public_bytes())),
            ])
            .expect("local address options"),
        )
        .expect("local address");
        let local_info = initiator_bundle
            .sign_router_info(
                i2pr_proto::Date::from_millis(1_000),
                vec![local_address],
                Vec::new(),
                i2pr_proto::Mapping::from_entries(vec![("netId".to_owned(), "2".to_owned())])
                    .expect("router options"),
            )
            .expect("local signed RouterInfo")
            .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .expect("local RouterInfo bytes");
        let wrong_network_info = signed_peer_info(
            &responder_bundle,
            responder_static.public_bytes(),
            responder_iv,
            endpoint,
            3,
        );
        assert!(matches!(
            initiator
                .dial_authenticated_loopback_peer(
                    &initiator_scope,
                    &wrong_network_info,
                    *peer_hash.as_bytes(),
                    X25519PrivateKey::from_bytes([0x62; 32]),
                    &local_info,
                    2,
                    10,
                    &cancellation,
                )
                .await,
            Err(DialOutcome::Failed)
        ));
        let dial = initiator.dial_authenticated_loopback_peer(
            &initiator_scope,
            &peer_info,
            *peer_hash.as_bytes(),
            initiator_static,
            &local_info,
            2,
            11,
            &cancellation,
        );
        let accept = async {
            let inbound = listener.next().await.expect("accepted stream");
            let responder_hash = responder_bundle.identity().hash().expect("responder hash");
            let responder_identity = Ntcp2ResponderIdentity::new(
                responder_static.secret_bytes(),
                *responder_hash.as_bytes(),
                responder_iv,
                2,
                &peer_info_bytes,
            );
            let (inbound, handshake) = responder
                .authenticate_inbound(inbound, responder_identity, &cancellation)
                .await
                .expect("authenticated inbound");
            let expected = if initiator_hybrid && responder_hybrid {
                KeyAgreement::X25519MlKem768
            } else {
                KeyAgreement::X25519
            };
            assert_eq!(handshake.authenticated.key_agreement(), expected);
            responder
                .promote_authenticated_inbound(&responder_scope, inbound, handshake, 12)
                .expect("inbound link")
        };
        let (outbound, inbound) = tokio::join!(dial, accept);
        let mut outbound = outbound.expect("authenticated outbound link");
        let mut inbound = inbound;
        let request = status_bytes(1, 2);
        outbound
            .send_i2np_message(request.clone(), Duration::from_secs(2), &cancellation)
            .await
            .expect("outbound send");
        let messages = tokio::time::timeout(
            Duration::from_secs(2),
            inbound.recv_i2np_messages(&cancellation),
        )
        .await
        .expect("bounded inbound receipt")
        .expect("receive")
        .expect("frame");
        assert_eq!(messages, vec![request]);
        let reply = status_bytes(3, 4);
        inbound
            .send_i2np_message(reply.clone(), Duration::from_secs(2), &cancellation)
            .await
            .expect("inbound send");
        let messages = tokio::time::timeout(
            Duration::from_secs(2),
            outbound.recv_i2np_messages(&cancellation),
        )
        .await
        .expect("bounded outbound receipt")
        .expect("receive")
        .expect("frame");
        assert_eq!(messages, vec![reply]);
        outbound.close();
        inbound.close();
    }

    /// The address table shared by the dial-scope tests: one literal address
    /// with the loopback, private-LAN and public-scope decisions.
    const DIAL_SCOPE_ADDRESS_TABLE: [(IpAddr, bool, bool, bool); 15] = [
        (IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), true, false, false),
        (IpAddr::V6(Ipv6Addr::LOCALHOST), true, false, false),
        (
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)),
            false,
            true,
            false,
        ),
        (IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), false, true, false),
        (IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)), false, true, false),
        (IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), false, false, false),
        (IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), false, false, true),
        (IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), false, false, true),
        (IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)), false, false, false),
        (
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
            false,
            false,
            false,
        ),
        (
            IpAddr::V4(Ipv4Addr::new(169, 254, 1, 1)),
            false,
            false,
            false,
        ),
        (IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1)), false, false, false),
        (
            IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1)),
            false,
            false,
            false,
        ),
        (
            IpAddr::V6(Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0xc0a8, 0x010a)),
            false,
            false,
            false,
        ),
        (
            IpAddr::V6(Ipv6Addr::new(0x2606, 0x4700, 0, 0, 0, 0, 0, 0x1111)),
            false,
            false,
            true,
        ),
    ];

    /// Builds a signed peer RouterInfo that advertises exactly one literal
    /// endpoint, together with the peer's expected router hash.
    fn peer_info_for_endpoint(
        bundle: &i2pr_crypto::RouterIdentityBundle,
        endpoint: SocketAddr,
    ) -> (RouterInfo, [u8; 32]) {
        let static_key = X25519PrivateKey::from_bytes([0x51; 32]);
        let peer_info =
            signed_peer_info(bundle, static_key.public_bytes(), [0x71; 16], endpoint, 2);
        let peer_hash = bundle.identity().hash().expect("peer hash");
        (peer_info, *peer_hash.as_bytes())
    }

    #[test]
    fn dial_scope_admits_only_its_profile_addresses() {
        for (ip, loopback_admits, private_lan_admits, public_admits) in DIAL_SCOPE_ADDRESS_TABLE {
            assert_eq!(
                Ntcp2DialScope::Loopback.admits(ip),
                loopback_admits,
                "loopback scope decision for {ip}"
            );
            assert_eq!(
                Ntcp2DialScope::PrivateLan.admits(ip),
                private_lan_admits,
                "private-LAN scope decision for {ip}"
            );
            assert_eq!(
                Ntcp2DialScope::Public.admits(ip),
                public_admits,
                "public scope decision for {ip}"
            );
        }
    }

    /// The inverted probe for both scope rules: the admitted set is compared
    /// exactly, so weakening `admits` to always-true — or to any superset of
    /// the profile's own set — fails this test instead of passing silently.
    #[test]
    fn dial_scope_admission_set_is_exactly_the_profile_set() {
        let admitted_loopback: Vec<IpAddr> = DIAL_SCOPE_ADDRESS_TABLE
            .iter()
            .map(|(ip, _, _, _)| *ip)
            .filter(|ip| Ntcp2DialScope::Loopback.admits(*ip))
            .collect();
        assert_eq!(
            admitted_loopback,
            vec![
                IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
                IpAddr::V6(Ipv6Addr::LOCALHOST),
            ],
            "the loopback scope must admit exactly the loopback literals"
        );
        let admitted_private_lan: Vec<IpAddr> = DIAL_SCOPE_ADDRESS_TABLE
            .iter()
            .map(|(ip, _, _, _)| *ip)
            .filter(|ip| Ntcp2DialScope::PrivateLan.admits(*ip))
            .collect();
        assert_eq!(
            admitted_private_lan,
            vec![
                IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)),
                IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
                IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)),
            ],
            "the private-LAN scope must admit exactly the RFC1918 IPv4 literals"
        );
        let admitted_public: Vec<IpAddr> = DIAL_SCOPE_ADDRESS_TABLE
            .iter()
            .map(|(ip, _, _, _)| *ip)
            .filter(|ip| Ntcp2DialScope::Public.admits(*ip))
            .collect();
        assert_eq!(
            admitted_public,
            vec![
                IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
                IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
                IpAddr::V6(Ipv6Addr::new(0x2606, 0x4700, 0, 0, 0, 0, 0, 0x1111)),
            ],
            "the public scope must admit exactly the globally routable unicast literals"
        );
        // The probe must be able to observe a rejection: no scope may admit
        // every address in the table.
        assert!(
            !Ntcp2DialScope::Loopback.admits(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10))),
            "the loopback scope must refuse a private-LAN literal"
        );
        assert!(
            !Ntcp2DialScope::PrivateLan.admits(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))),
            "the private-LAN scope must refuse a public literal"
        );
        assert!(
            !Ntcp2DialScope::Public.admits(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10))),
            "the public scope must refuse a private-LAN literal"
        );
        assert!(
            !Ntcp2DialScope::Public.admits(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))),
            "the public scope must refuse a loopback literal"
        );
    }

    /// The loopback scope still refuses a private-LAN address through the
    /// scope-taking dial path. The refusal happens before any socket activity,
    /// so no connection is attempted.
    #[tokio::test]
    async fn loopback_scope_refuses_a_private_lan_address() {
        use i2pr_crypto::{OsRng, RouterIdentityBundle, X25519PrivateKey};

        let bundle = RouterIdentityBundle::from_private_bytes([0x31; 32], [0x32; 32], &mut OsRng)
            .expect("peer identity");
        let endpoint: SocketAddr = "192.168.1.10:8448".parse().expect("private-LAN endpoint");
        let (peer_info, peer_hash) = peer_info_for_endpoint(&bundle, endpoint);
        let runtime = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).expect("runtime");
        let cancellation = CancellationToken::new();
        let scope = runtime.child_scope(&cancellation);
        let local_bundle =
            RouterIdentityBundle::from_private_bytes([0x41; 32], [0x42; 32], &mut OsRng)
                .expect("local identity");
        let local_info = signed_peer_info(
            &local_bundle,
            X25519PrivateKey::from_bytes([0x61; 32]).public_bytes(),
            [0x72; 16],
            endpoint,
            2,
        )
        .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
        .expect("local RouterInfo");

        assert!(matches!(
            runtime
                .dial_authenticated_peer_in_scope(
                    Ntcp2DialScope::Loopback,
                    &scope,
                    &peer_info,
                    peer_hash,
                    X25519PrivateKey::from_bytes([0x62; 32]),
                    &local_info,
                    2,
                    1,
                    &cancellation,
                )
                .await,
            Err(DialOutcome::AddressOutOfScope)
        ));
        assert_eq!(runtime.snapshot().admission.pending, 0);
        let _ = scope.shutdown().await;
    }

    /// The private-LAN scope still refuses a public address through the
    /// scope-taking dial path. The refusal happens before any socket activity,
    /// so no connection is attempted.
    #[tokio::test]
    async fn private_lan_scope_refuses_a_public_address() {
        use i2pr_crypto::{OsRng, RouterIdentityBundle, X25519PrivateKey};

        let bundle = RouterIdentityBundle::from_private_bytes([0x31; 32], [0x32; 32], &mut OsRng)
            .expect("peer identity");
        // A public literal from the documentation range: it is not RFC1918, so
        // the private-LAN scope must refuse it, and a regression cannot cause
        // a real outbound connection to a routable host.
        let endpoint: SocketAddr = "192.0.2.1:8448".parse().expect("public endpoint");
        let (peer_info, peer_hash) = peer_info_for_endpoint(&bundle, endpoint);
        let runtime = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).expect("runtime");
        let cancellation = CancellationToken::new();
        let scope = runtime.child_scope(&cancellation);
        let local_bundle =
            RouterIdentityBundle::from_private_bytes([0x41; 32], [0x42; 32], &mut OsRng)
                .expect("local identity");
        let local_info = signed_peer_info(
            &local_bundle,
            X25519PrivateKey::from_bytes([0x61; 32]).public_bytes(),
            [0x72; 16],
            endpoint,
            2,
        )
        .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
        .expect("local RouterInfo");

        assert!(matches!(
            runtime
                .dial_authenticated_peer_in_scope(
                    Ntcp2DialScope::PrivateLan,
                    &scope,
                    &peer_info,
                    peer_hash,
                    X25519PrivateKey::from_bytes([0x62; 32]),
                    &local_info,
                    2,
                    1,
                    &cancellation,
                )
                .await,
            Err(DialOutcome::AddressOutOfScope)
        ));
        assert_eq!(runtime.snapshot().admission.pending, 0);
        let _ = scope.shutdown().await;
    }

    #[tokio::test]
    async fn failed_initiator_handshake_records_bounded_backoff() {
        use i2pr_crypto::X25519PrivateKey;
        use i2pr_transport_ntcp2::crypto::PublicKeyBytes;
        use i2pr_transport_ntcp2::handshake::ClockSkewPolicy;
        use i2pr_transport_ntcp2::state_machine::InitiatorState;

        let runtime = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).expect("runtime");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("listener endpoint");
        let cancellation = CancellationToken::new();
        let (attempt, accepted) =
            tokio::join!(runtime.dial(address, &cancellation), listener.accept(),);
        let attempt = attempt.expect("connected attempt");
        let (_stream, _) = accepted.expect("accepted connection");
        let cancelled = CancellationToken::new();
        cancelled.cancel(CancellationReason::OperatorRequest);
        let state = InitiatorState::new(
            X25519PrivateKey::from_bytes([0x11; 32]),
            X25519PrivateKey::from_bytes([0x12; 32]),
            PublicKeyBytes::new([0x13; 32]).expect("peer key"),
            Some(RouterHash::from_bytes([0x14; 32])),
            [0x14; 32],
            [0x15; 16],
            2,
            ClockSkewPolicy::default_compatibility(),
        )
        .expect("initiator state");
        assert!(
            attempt
                .drive_initiator_handshake(
                    state,
                    &[],
                    runtime.replay_cache(),
                    HandshakeDriverConfig::default(),
                    &cancelled,
                )
                .await
                .is_err()
        );
        assert_eq!(runtime.dial_admission().snapshot().entries, 1);
    }

    #[test]
    fn shared_shaper_must_fit_a_maximum_data_frame_above_the_control_reserve() {
        let make_governor = |burst_bytes| {
            BandwidthGovernor::new(crate::BandwidthGovernorConfig {
                inbound_bytes_per_second: 1024,
                outbound_bytes_per_second: 1024,
                burst_bytes,
                control_reserve_percent: 10,
                max_pending_requests: 8,
                max_pending_per_peer: 2,
            })
            .expect("valid governor")
        };
        assert!(matches!(
            Ntcp2RuntimeService::new_with_bandwidth(
                Ntcp2RuntimeConfig::default(),
                Some(make_governor(64 * 1024)),
            ),
            Err(Ntcp2RuntimeConfigError::BandwidthBurstTooSmall { minimum: 72_819 })
        ));
        assert!(
            Ntcp2RuntimeService::new_with_bandwidth(
                Ntcp2RuntimeConfig::default(),
                Some(make_governor(128 * 1024)),
            )
            .is_ok()
        );
    }

    #[test]
    fn admission_is_global_ip_and_subnet_bounded_and_releases() {
        let limits = Ntcp2RuntimeLimits {
            max_pending_inbound: 2,
            max_pending_per_ip: 1,
            max_pending_per_subnet: 1,
            ..Default::default()
        };
        let admission = InboundAdmission::new(Ntcp2RuntimeConfig {
            limits,
            ..Default::default()
        })
        .expect("admission");
        let first = admission
            .admit("192.0.2.1:12345".parse().unwrap())
            .expect("first");
        assert!(matches!(
            admission.admit("192.0.2.1:12346".parse().unwrap()),
            Err(AdmissionDenied {
                rejection: AdmissionRejection::IpLimit
            })
        ));
        assert!(matches!(
            admission.admit("192.0.2.2:12345".parse().unwrap()),
            Err(AdmissionDenied {
                rejection: AdmissionRejection::SubnetLimit
            })
        ));
        assert_eq!(admission.snapshot().pending, 1);
        drop(first);
        assert_eq!(admission.snapshot().pending, 0);
    }

    #[test]
    fn replay_cache_fails_closed_and_expires_deterministically() {
        let cache = ReplayCache::new(1).expect("cache");
        assert_eq!(
            cache.check_and_record([1; 32], 10, 5),
            ReplayCacheDecision::Fresh
        );
        assert_eq!(
            cache.check_and_record([1; 32], 11, 5),
            ReplayCacheDecision::Replayed
        );
        assert_eq!(
            cache.check_and_record([2; 32], 11, 5),
            ReplayCacheDecision::Full
        );
        assert_eq!(
            cache.check_and_record([2; 32], 15, 5),
            ReplayCacheDecision::Fresh
        );
        assert_eq!(cache.snapshot().entries, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn loopback_listener_and_exact_io_use_supervised_scope() {
        let service = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).expect("service");
        let token = CancellationToken::new();
        let children = ChildScope::new(
            &token,
            crate::ChildFailurePolicy::FailParent,
            crate::observability::TaskCounters::new(),
        );
        let mut listener = service
            .listen("127.0.0.1:0".parse().unwrap(), &children)
            .await
            .expect("listener");
        let address = listener.local_addr();
        let client = TcpStream::connect(address);
        let (client, _) = tokio::join!(client, async { tokio::task::yield_now().await });
        let mut client = client.expect("connect");
        let incoming = listener.next().await.expect("incoming");
        let mut server = incoming.into_stream();
        assert_eq!(service.snapshot().admission.pending, 1);
        let deadline = Ntcp2Deadline::after(Duration::from_secs(5)).expect("deadline");
        client.write_all(b"ok").await.expect("write");
        let mut bytes = [0; 2];
        read_exact(&mut server, &mut bytes, deadline, &CancellationToken::new())
            .await
            .expect("read");
        assert_eq!(&bytes, b"ok");
        drop(server);
        listener.shutdown();
        let _ = children.shutdown().await;
        assert_eq!(service.snapshot().admission.pending, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn link_reader_and_writer_are_joined_after_close() {
        let token = CancellationToken::new();
        let children = ChildScope::new(
            &token,
            crate::ChildFailurePolicy::FailParent,
            crate::observability::TaskCounters::new(),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("local address");
        let (client, accepted) = tokio::join!(TcpStream::connect(address), listener.accept());
        let mut client = client.expect("connect");
        let (server, _) = accepted.expect("accept");
        let link = LinkHandle::start(
            &children,
            server,
            AddressFamily::Ipv4,
            7,
            Ntcp2RuntimeLimits::default(),
        )
        .expect("link");
        let deadline = Ntcp2Deadline::after(Duration::from_secs(5)).expect("deadline");
        link.send(b"ok".to_vec(), deadline, &CancellationToken::new())
            .await
            .expect("queue write");
        let mut bytes = [0_u8; 2];
        read_exact(&mut client, &mut bytes, deadline, &CancellationToken::new())
            .await
            .expect("read queued bytes");
        assert_eq!(&bytes, b"ok");

        client.write_all(b"peer").await.expect("peer write");
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let snapshot = link.snapshot();
                if snapshot.read_bytes >= 4 && snapshot.written_bytes >= 2 {
                    break;
                }
                tokio::task::yield_now().await;
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("reader and writer counters");

        link.close();
        let report = children.shutdown().await;
        assert_eq!(report.joined(), 2);
        assert!(link.snapshot().closed);
        assert_eq!(link.snapshot().queued_items, 0);
        assert_eq!(link.snapshot().queued_bytes, 0);
        assert_eq!(link.snapshot().queue_release_underflows, 0);
    }

    #[test]
    fn queue_entry_drop_releases_exactly_once() {
        let state = Arc::new(LinkState {
            closed: AtomicBool::new(false),
            queued_items: AtomicUsize::new(0),
            queued_bytes: AtomicUsize::new(0),
            read_bytes: AtomicU64::new(0),
            written_bytes: AtomicU64::new(0),
            queue_release_underflows: AtomicU64::new(0),
        });
        assert!(reserve_queue(&state, 7, 1, 7));
        let entry = QueuedFrame {
            bytes: vec![0; 7],
            state: Arc::clone(&state),
        };
        assert_eq!(state.queued_items.load(Ordering::Acquire), 1);
        assert_eq!(state.queued_bytes.load(Ordering::Acquire), 7);
        drop(entry);
        assert_eq!(state.queued_items.load(Ordering::Acquire), 0);
        assert_eq!(state.queued_bytes.load(Ordering::Acquire), 0);
        assert_eq!(state.queue_release_underflows.load(Ordering::Acquire), 0);
    }

    #[test]
    fn active_link_admission_is_exact_and_raii() {
        let admission = ActiveLinkAdmission::new(1).expect("admission");
        let permit = admission.admit().expect("first link");
        assert_eq!(admission.snapshot().active, 1);
        assert!(matches!(
            admission.admit(),
            Err(ActiveLinkAdmissionError::LimitReached { maximum: 1 })
        ));
        drop(permit);
        assert_eq!(admission.snapshot().active, 0);
        let _replacement = admission.admit().expect("replacement link");
    }

    #[test]
    fn queue_and_active_link_teardown_repeat_without_underflow() {
        let active = ActiveLinkAdmission::new(1).expect("active admission");
        let state = Arc::new(LinkState {
            closed: AtomicBool::new(false),
            queued_items: AtomicUsize::new(0),
            queued_bytes: AtomicUsize::new(0),
            read_bytes: AtomicU64::new(0),
            written_bytes: AtomicU64::new(0),
            queue_release_underflows: AtomicU64::new(0),
        });
        for _ in 0..100 {
            let permit = active.admit().expect("active slot");
            assert!(reserve_queue(&state, 3, 1, 3));
            drop(QueuedFrame {
                bytes: vec![0; 3],
                state: Arc::clone(&state),
            });
            drop(permit);
        }
        assert_eq!(active.snapshot().active, 0);
        assert_eq!(state.queued_items.load(Ordering::Acquire), 0);
        assert_eq!(state.queued_bytes.load(Ordering::Acquire), 0);
        assert_eq!(state.queue_release_underflows.load(Ordering::Acquire), 0);
    }
}
