//! Shared daemon Streaming runtime.
//!
//! The proven SAM-specific socket pump from `sam::raw_stream` is
//! separated from SAM protocol state here. This module owns the
//! protocol-agnostic bounded socket <-> Streaming byte pump; SAM
//! adapts it through a narrow capability rather than retaining a
//! second duplicate pump.
//!
//! ```text
//! local TCP/Unix socket
//!        <-> bounded supervised byte pump (this module)
//!        <-> StreamingManager (via StreamPumpEndpoint)
//!        <-> StreamingDestinationAdapter
//!        <-> existing DestinationRuntime / routing
//! ```
//!
//! Ownership:
//! - the pump owns one local socket after handoff;
//! - the endpoint capability owns exactly one Streaming connection
//!   (sibling isolation is enforced by draining only that
//!   connection's bytes);
//! - cancellation, EOF, and remote-terminal convergence terminate
//!   the pump; terminal CLOSE/RESET packet emission and SAM
//!   attachment release remain with the protocol adapter
//!   (`sam::raw_stream::finish_raw_stream`).
//!
//! Properties retained from Plans 147/151:
//! - bounded per-read chunk;
//! - negotiated Streaming segmentation;
//! - send-window backpressure without busy spin;
//! - sibling-stream isolation;
//! - fair opportunity for ACK/delivery driver progress;
//! - cancellation/EOF/remote terminal close convergence;
//! - no command parser retains the raw socket after handoff.

#![forbid(unsafe_code)]

pub use crate::stream_probe::{
    STREAM_PROBE_PAYLOAD, StreamProbeOutcome, StreamProbeTarget, log_stream_probe_idle_armed,
    log_stream_probe_success, parse_stream_probe_destination, stream_probe_armed,
    stream_probe_refuses_local_destination,
};

use std::sync::Arc;
use std::time::{Duration, Instant};

use i2pr_client::DestinationId;
use i2pr_client::lease_selection::LeaseSelectionPolicy;
use i2pr_client::streaming::connection::ConnectionId;
use i2pr_client::streaming::manager::{
    ConnectOutcome, DEFAULT_ADVERTISED_MAX_PAYLOAD, RebindDroppedLeaseOutcome,
    StreamingManagerError,
};
use i2pr_crypto::OsRng;
use i2pr_netdb::DestinationHash;
use i2pr_netdb::ValidatedLeaseSet2;

use crate::gateway_boundary::TrialStage;
use crate::sam::streaming_now_ms;
use crate::sam::streams::SamDestinationHandle;
use crate::stream_probe::{
    STREAM_PROBE_LOCAL_PORT, STREAM_PROBE_REMOTE_PORT, StreamProbeTunnelDelivery,
    log_stream_probe_data_acked, log_stream_probe_lookup, log_stream_probe_syn_ack,
    log_stream_probe_syn_sent, remote_destination_from_lease_set2, stream_probe_may_log_data_acked,
    stream_probe_payload_acked, stream_probe_syn_ack_observed,
};

const STREAM_PROBE_HANDSHAKE_DEADLINE: Duration = Duration::from_secs(60);
const STREAM_PROBE_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Runs one optional in-process streaming probe against a configured remote
/// destination. The caller supplies router-backed destination material through
/// `bridge` and tunneled delivery through `delivery`.
pub(crate) async fn run_stream_probe<D: StreamProbeTunnelDelivery>(
    target: Option<StreamProbeTarget>,
    local_destination_hash: DestinationHash,
    local_destination_id: DestinationId,
    delivery: &mut D,
    bridge: Option<&SamDestinationHandle>,
    cancellation: &i2pr_runtime::CancellationToken,
) -> StreamProbeOutcome {
    let Some(target) = target else {
        return StreamProbeOutcome::Idle;
    };
    if stream_probe_refuses_local_destination(target.destination_hash(), local_destination_hash) {
        return StreamProbeOutcome::RefusedLocalDestination;
    }
    let Some(bridge) = bridge else {
        return StreamProbeOutcome::NotReady;
    };
    if !delivery.router_material_ready() {
        return StreamProbeOutcome::NotReady;
    }

    let remote_prefix = target.destination_prefix();
    let remote_hash = target.destination_hash();
    if !delivery.remote_lease_available(remote_hash) {
        delivery.begin_remote_lease_lookup(remote_hash);
    }
    let deadline = Instant::now() + STREAM_PROBE_HANDSHAKE_DEADLINE;
    let mut lookup_logged = false;
    while !delivery.remote_lease_available(remote_hash) {
        if cancellation.is_cancelled() || Instant::now() >= deadline {
            if !cancellation.is_cancelled() {
                delivery.note_trial_stage(TrialStage::Deadline);
            }
            return StreamProbeOutcome::LookupFailed;
        }
        let advance = delivery.advance(local_destination_id).await;
        if advance.lookup_fulfilled {
            lookup_logged = true;
            log_stream_probe_lookup(&remote_prefix);
        }
        sleep_or_cancel(cancellation, STREAM_PROBE_POLL_INTERVAL).await;
        if cancellation.is_cancelled() {
            return StreamProbeOutcome::TimedOut;
        }
    }
    if !lookup_logged {
        log_stream_probe_lookup(&remote_prefix);
    }

    let Some(validated) = delivery.cached_remote_lease(remote_hash) else {
        return StreamProbeOutcome::LookupFailed;
    };
    let remote = match remote_destination_from_lease_set2(remote_hash, &validated) {
        Ok(remote) => remote,
        Err(_) => return StreamProbeOutcome::LookupFailed,
    };
    if let Err(_error) = bridge.with(|local_bridge| {
        local_bridge
            .routing_mut()
            .install_remote_lease_set2(validated)
            .map(|_| ())
    }) {
        return StreamProbeOutcome::NotReady;
    }

    let now_ms = streaming_now_ms();
    let connection_id = match queue_stream_probe_syn(bridge, &remote, now_ms) {
        Ok(connection_id) => connection_id,
        Err(_) => return StreamProbeOutcome::NotReady,
    };
    let syn_ack_before =
        bridge.with(|local_bridge| local_bridge.streaming().syn_response_ingress());
    let mut first_hop_transport: Option<&'static str> = None;
    let mut syn_logged = false;
    let mut syn_ack_logged = false;
    let mut probe_sequence: Option<u32> = None;
    let mut payload_sent = false;

    while Instant::now() < deadline {
        if cancellation.is_cancelled() {
            return StreamProbeOutcome::TimedOut;
        }
        let advance = delivery.advance(local_destination_id).await;
        if first_hop_transport.is_none() {
            first_hop_transport = advance.outbound_tunnel_transport;
        }
        if !syn_logged && let Some(transport) = advance.outbound_tunnel_transport {
            log_stream_probe_syn_sent(transport, &remote_prefix);
            delivery.note_trial_stage(TrialStage::SynSent);
            syn_logged = true;
        }
        bridge.with(|local_bridge| {
            local_bridge.poll_streaming_timers(streaming_now_ms());
        });
        if !syn_ack_logged
            && bridge.with(|local_bridge| {
                stream_probe_syn_ack_observed(
                    local_bridge.streaming(),
                    connection_id,
                    syn_ack_before,
                )
            })
        {
            let transport = first_hop_transport.unwrap_or("unspecified");
            log_stream_probe_syn_ack(transport, &remote_prefix);
            delivery.note_trial_stage(TrialStage::SynAckSeen);
            syn_ack_logged = true;
        }
        if syn_ack_logged && !payload_sent {
            match send_stream_probe_payload(bridge, connection_id, &remote, streaming_now_ms()) {
                Ok(sequence) => {
                    probe_sequence = Some(sequence);
                    payload_sent = true;
                    delivery.note_trial_stage(TrialStage::RequestSent);
                }
                Err(_) => return StreamProbeOutcome::TimedOut,
            }
        }
        if payload_sent
            && stream_probe_may_log_data_acked(syn_ack_logged)
            && probe_sequence.is_some_and(|sequence| {
                bridge.with(|local_bridge| {
                    stream_probe_payload_acked(local_bridge.streaming(), connection_id, sequence)
                })
            })
        {
            let transport = first_hop_transport.unwrap_or("unspecified");
            log_stream_probe_data_acked(transport, &remote_prefix);
            return StreamProbeOutcome::Completed;
        }
        sleep_or_cancel(cancellation, STREAM_PROBE_POLL_INTERVAL).await;
    }

    delivery.note_trial_stage(TrialStage::Deadline);
    StreamProbeOutcome::TimedOut
}

async fn sleep_or_cancel(cancellation: &i2pr_runtime::CancellationToken, duration: Duration) {
    tokio::select! {
        biased;
        _ = cancellation.cancelled() => {}
        _ = tokio::time::sleep(duration) => {}
    }
}

fn queue_stream_probe_syn(
    bridge: &SamDestinationHandle,
    remote: &i2pr_client::streaming::manager::RemoteDestination,
    now_ms: u64,
) -> Result<ConnectionId, StreamingManagerError> {
    let mut os_rng = OsRng;
    bridge.with(|local_bridge| {
        let identity = local_bridge.identity();
        let mut rng = rand_core::UnwrapMut(&mut os_rng);
        let outcome = local_bridge.streaming_mut().connect(
            identity.as_ref(),
            remote,
            STREAM_PROBE_LOCAL_PORT,
            STREAM_PROBE_REMOTE_PORT,
            DEFAULT_ADVERTISED_MAX_PAYLOAD,
            now_ms,
            &mut rng,
        )?;
        let ConnectOutcome::SynSent { connection_id, .. } = outcome else {
            return Err(StreamingManagerError::ConnectionTableFull);
        };
        Ok(connection_id)
    })
}

fn send_stream_probe_payload(
    bridge: &SamDestinationHandle,
    connection_id: ConnectionId,
    remote: &i2pr_client::streaming::manager::RemoteDestination,
    now_ms: u64,
) -> Result<u32, StreamingManagerError> {
    send_stream_bytes(bridge, connection_id, remote, STREAM_PROBE_PAYLOAD, now_ms)
}

fn rebind_indexer_stream_after_tunnel_drop(
    bridge: &SamDestinationHandle,
    connection_id: ConnectionId,
    remote_hash: DestinationHash,
    validated: &ValidatedLeaseSet2,
    failed_tunnel_id: u32,
    now_ms: u64,
) -> Result<(), StreamingManagerError> {
    let now_seconds = u32::try_from(now_ms / 1_000).unwrap_or(u32::MAX);
    bridge.with(|local_bridge| {
        let policy = LeaseSelectionPolicy::try_new(
            remote_hash.as_hash().copy(),
            local_bridge
                .routing()
                .config()
                .lease_safety_margin_seconds(),
        )
        .map_err(|_| StreamingManagerError::NoAlternateLease)?;
        let outcome = local_bridge.streaming_mut().rebind_dropped_lease(
            connection_id,
            validated.lease_set2(),
            &policy,
            failed_tunnel_id,
            now_seconds,
            now_ms,
        )?;
        if let RebindDroppedLeaseOutcome::Rebound {
            selected_lease,
            resend_count: _,
        } = outcome
        {
            local_bridge
                .routing()
                .pin_outbound_lease(validated.key(), selected_lease);
        }
        Ok(())
    })
}

fn send_stream_bytes(
    bridge: &SamDestinationHandle,
    connection_id: ConnectionId,
    remote: &i2pr_client::streaming::manager::RemoteDestination,
    payload: &[u8],
    now_ms: u64,
) -> Result<u32, StreamingManagerError> {
    bridge.with(|local_bridge| {
        let identity = local_bridge.identity();
        let _request = local_bridge.streaming_mut().send_data(
            connection_id,
            identity.as_ref(),
            remote,
            STREAM_PROBE_LOCAL_PORT,
            STREAM_PROBE_REMOTE_PORT,
            payload,
            now_ms,
        )?;
        let sequence = local_bridge
            .streaming()
            .get_connection(connection_id)
            .map(|connection| connection.send_window().next_sequence().wrapping_sub(1))
            .unwrap_or(1);
        Ok(sequence)
    })
}

const INDEXER_FETCH_DEADLINE: Duration = Duration::from_secs(180);
const INDEXER_RESPONSE_IDLE: Duration = Duration::from_secs(2);

/// Opens one stream to an address-book indexer and reads its subscription page.
///
/// `Some` is a hosts page: HTTP 200 and at least one valid hosts line. `None`
/// means this indexer did not return one inside the deadline.
pub(crate) async fn run_indexer_page<D: StreamProbeTunnelDelivery>(
    target: &crate::indexer_page::IndexerPageTarget,
    local_destination_hash: DestinationHash,
    local_destination_id: DestinationId,
    delivery: &mut D,
    bridge: &SamDestinationHandle,
    cancellation: &i2pr_runtime::CancellationToken,
) -> Option<(Vec<u8>, usize)> {
    use crate::indexer_page::{
        IndexerHttpView, IndexerResponseBuffer, MAX_INDEXER_INGEST_LINES,
        bounded_subscription_body, indexer_http_request, log_indexer_page_retrieved,
    };

    if stream_probe_refuses_local_destination(target.destination, local_destination_hash)
        || !delivery.router_material_ready()
    {
        tracing::info!(
            indexer = %target.label,
            "indexer page fetch had no local tunnel"
        );
        return None;
    }
    tracing::info!(indexer = %target.label, "indexer page fetch opening");
    let remote_hash = target.destination;
    let remote_prefix = crate::ntcp2_inbound_log::peer_hash_prefix(target.destination.as_bytes());
    if !delivery.remote_lease_available(remote_hash) {
        delivery.begin_remote_lease_lookup(remote_hash);
    }
    let deadline = Instant::now() + INDEXER_FETCH_DEADLINE;
    let mut lookup_logged = false;
    while !delivery.remote_lease_available(remote_hash) {
        if cancellation.is_cancelled() || Instant::now() >= deadline {
            if !cancellation.is_cancelled() {
                delivery.note_trial_stage(TrialStage::Deadline);
            }
            return None;
        }
        let advance = delivery.advance(local_destination_id).await;
        if advance.lookup_fulfilled {
            lookup_logged = true;
            log_stream_probe_lookup(&remote_prefix);
        }
        sleep_or_cancel(cancellation, STREAM_PROBE_POLL_INTERVAL).await;
    }
    if !lookup_logged {
        log_stream_probe_lookup(&remote_prefix);
    }
    let validated = delivery.cached_remote_lease(remote_hash)?;
    let cached_lease = validated.clone();
    let remote = match remote_destination_from_lease_set2(remote_hash, &validated) {
        Ok(remote) => remote,
        Err(_) => return None,
    };
    if bridge
        .with(|local_bridge| {
            local_bridge
                .routing_mut()
                .install_remote_lease_set2(validated)
                .map(|_| ())
        })
        .is_err()
    {
        return None;
    }
    let connection_id = match queue_stream_probe_syn(bridge, &remote, streaming_now_ms()) {
        Ok(connection_id) => connection_id,
        Err(_) => return None,
    };
    let syn_ack_before =
        bridge.with(|local_bridge| local_bridge.streaming().syn_response_ingress());
    let request = indexer_http_request(&target.host, &target.path);
    let mut transport: Option<&'static str> = None;
    let mut syn_ack_seen = false;
    let mut request_sent = false;
    let mut response = IndexerResponseBuffer::default();
    let mut response_bytes = 0usize;
    let mut quiet_since: Option<Instant> = None;

    while Instant::now() < deadline {
        if cancellation.is_cancelled() {
            break;
        }
        let advance = delivery.advance(local_destination_id).await;
        if transport.is_none()
            && let Some(first_hop) = advance.outbound_tunnel_transport
        {
            transport = Some(first_hop);
            delivery.note_trial_stage(TrialStage::SynSent);
            tracing::info!(
                indexer = %target.label,
                first_hop_transport = crate::stream_probe::normalize_stream_transport(first_hop),
                destination_prefix = %remote_prefix,
                "indexer page syn sent"
            );
        }
        bridge.with(|local_bridge| {
            local_bridge.poll_streaming_timers(streaming_now_ms());
        });
        if let Some(failed_tunnel_id) = delivery.take_streaming_tunnel_loss(connection_id)
            && rebind_indexer_stream_after_tunnel_drop(
                bridge,
                connection_id,
                remote_hash,
                &cached_lease,
                failed_tunnel_id,
                streaming_now_ms(),
            )
            .is_err()
        {
            tracing::info!(
                indexer = %target.label,
                failed_tunnel_id,
                "indexer page tunnel rebind refused"
            );
            return None;
        }
        if !syn_ack_seen
            && bridge.with(|local_bridge| {
                stream_probe_syn_ack_observed(
                    local_bridge.streaming(),
                    connection_id,
                    syn_ack_before,
                )
            })
        {
            syn_ack_seen = true;
            delivery.note_trial_stage(TrialStage::SynAckSeen);
            tracing::info!(
                indexer = %target.label,
                first_hop_transport =
                    crate::stream_probe::normalize_stream_transport(transport.unwrap_or("unspecified")),
                "indexer page syn-ack received"
            );
        }
        if syn_ack_seen && !request_sent {
            match send_stream_bytes(bridge, connection_id, &remote, &request, streaming_now_ms()) {
                Ok(_) => {
                    request_sent = true;
                    delivery.note_trial_stage(TrialStage::RequestSent);
                    tracing::info!(
                        indexer = %target.label,
                        request_bytes = request.len(),
                        "indexer page request sent"
                    );
                }
                Err(StreamingManagerError::LeaseReplacementsExhausted) => {
                    tracing::info!(
                        indexer = %target.label,
                        reason = "lease-replacements-exhausted",
                        "indexer page request refused"
                    );
                    return None;
                }
                Err(error) => {
                    tracing::info!(
                        indexer = %target.label,
                        reason = %error,
                        "indexer page request refused"
                    );
                    return None;
                }
            }
        }
        if request_sent {
            let chunk = delivery.drain_application_bytes(connection_id);
            if chunk.is_empty() {
                if quiet_since.is_none() {
                    quiet_since = Some(Instant::now());
                }
            } else {
                response_bytes = response_bytes.saturating_add(chunk.len());
                response.push(&chunk);
                quiet_since = None;
            }
            let idle = quiet_since.is_some_and(|since| since.elapsed() >= INDEXER_RESPONSE_IDLE);
            let view = if idle && response.has_body() {
                response.finish()
            } else {
                response.view()
            };
            match view {
                IndexerHttpView::Incomplete => {}
                IndexerHttpView::Unusable => {
                    tracing::info!(
                        indexer = %target.label,
                        response_bytes,
                        reason = "http-unusable",
                        "indexer page response refused"
                    );
                    return None;
                }
                IndexerHttpView::Complete { status, body } => {
                    if status != 200 {
                        tracing::info!(
                            indexer = %target.label,
                            http_status = status,
                            response_bytes,
                            reason = "http-status",
                            "indexer page response refused"
                        );
                        return None;
                    }
                    let (ingest, entries) =
                        bounded_subscription_body(&body, MAX_INDEXER_INGEST_LINES);
                    if entries == 0 {
                        tracing::info!(
                            indexer = %target.label,
                            response_bytes,
                            reason = "no-hosts-entries",
                            "indexer page response refused"
                        );
                        return None;
                    }
                    let hop = transport.unwrap_or("unspecified");
                    if hop != "ntcp2" {
                        tracing::info!(
                            tier = "ntcp2-indexer",
                            indexer = %target.label,
                            http_status = status,
                            first_hop_transport = hop,
                            "indexer page hop was not ntcp2"
                        );
                        return None;
                    }
                    log_indexer_page_retrieved(target, status, body.len(), entries, hop);
                    return Some((ingest, entries));
                }
            }
        }
        sleep_or_cancel(cancellation, STREAM_PROBE_POLL_INTERVAL).await;
    }
    let cancelled = cancellation.is_cancelled();
    if !cancelled {
        delivery.note_trial_stage(TrialStage::Deadline);
    }
    tracing::info!(
        indexer = %target.label,
        syn_sent = transport.is_some(),
        syn_ack_seen,
        request_sent,
        response_bytes,
        reason = if cancelled { "cancelled" } else { "deadline" },
        "indexer page fetch ended"
    );
    None
}

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Direction of the underlying Streaming connection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PumpDirection {
    /// Local endpoint originated the connection.
    Outbound,
    /// Local endpoint accepted the connection.
    Inbound,
}

/// Disposition of one `try_send` segment admission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PumpSendDisposition {
    /// The Streaming send window accepted the segment.
    Accepted,
    /// The Streaming send window is full; the caller must park the
    /// remainder and retry after a bounded sleep.
    Backpressured,
}

/// Typed endpoint failure.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum PumpEndpointError {
    /// The Streaming connection is unknown (already released).
    #[error("unknown streaming connection")]
    UnknownConnection,
    /// The Streaming connection is in a state that rejects data.
    #[error("invalid streaming connection state")]
    InvalidState,
    /// The Streaming manager rejected the segment.
    #[error("streaming manager: {0}")]
    Streaming(String),
}

/// Narrow capability for exactly one Streaming connection.
///
/// Implementations must:
/// - report the negotiated maximum payload size;
/// - admit one bounded segment at a time, returning
///   [`PumpSendDisposition::Backpressured`] instead of blocking or
///   growing memory when the send window is full;
/// - drain only the owning connection's delivered bytes (sibling
///   isolation);
/// - report terminal state for convergence;
/// - wake the destination delivery driver after admission.
///
/// The trait carries no `SamServiceState`, no command parser, and no
/// global context object. Socket ownership stays with the pump
/// caller (daemon-side).
pub trait StreamPumpEndpoint: Send + Sync {
    /// Returns the negotiated maximum Streaming payload size in
    /// bytes (at least 1).
    fn max_payload_bytes(&self) -> usize;
    /// Attempts to admit one bounded segment into the Streaming
    /// send window.
    fn try_send(&self, segment: &[u8]) -> Result<PumpSendDisposition, PumpEndpointError>;
    /// Drains only the owning connection's delivered application
    /// bytes, retaining sibling bytes in arrival order.
    fn drain_delivered(&self) -> Vec<Vec<u8>>;
    /// Returns `true` when the owning connection is terminal
    /// (closing-remote, closed, reset, or released).
    fn is_terminal(&self) -> bool;
    /// Wakes the per-destination delivery driver so admitted
    /// Streaming packets are routed without waiting for a poll.
    fn notify_outbound(&self);
    /// Emits an orderly Streaming CLOSE for the owning connection
    /// after the local socket reached EOF. Returns `true` when a
    /// CLOSE was queued; the pump then lingers (drain only, no
    /// admission) for the peer close up to its deadline so
    /// in-flight responses still reach the half-closed socket.
    /// The default no-op returns `false` and the pump exits on EOF
    /// exactly as before (the SAM endpoint keeps this default).
    fn shutdown_write(&self) -> bool {
        false
    }
}

/// Bounded linger after an orderly CLOSE so a half-closed socket
/// still receives in-flight responses. Only endpoints whose
/// `shutdown_write` queued a CLOSE linger; the default path exits
/// on EOF exactly as before.
const PUMP_EOF_LINGER: Duration = Duration::from_secs(15);
/// Park between linger drain polls.
const PUMP_EOF_PARK: Duration = Duration::from_millis(5);

/// Bounded pump configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PumpConfig {
    /// Maximum bytes per TCP read chunk (clamped to 1..=32768 by
    /// callers).
    pub max_chunk_bytes: usize,
    /// Read-side poll timeout that guarantees periodic drain
    /// progress even when no TCP byte arrives.
    pub read_timeout: Duration,
    /// Bounded park while backpressured (avoids a ready-loop while
    /// the peer's delayed ACK timer runs).
    pub backpressure_sleep: Duration,
}

impl PumpConfig {
    /// Returns the compatible defaults: 32 KiB chunk cap,
    /// 20 ms read timeout, 5 ms backpressure park.
    pub fn defaults(max_chunk_bytes: usize) -> Self {
        Self {
            max_chunk_bytes: max_chunk_bytes.clamp(1, 32 * 1024),
            read_timeout: Duration::from_millis(20),
            backpressure_sleep: Duration::from_millis(5),
        }
    }
}

/// Typed pump failure.
#[derive(Debug, thiserror::Error)]
pub enum PumpError {
    /// Local socket read or write failed.
    #[error("pump io: {0}")]
    Io(#[from] std::io::Error),
    /// The Streaming endpoint rejected application data.
    #[error("pump endpoint: {0}")]
    Endpoint(#[from] PumpEndpointError),
}

/// Runs one generic bounded socket <-> Streaming byte pump.
///
/// `socket` is owned for the duration of the pump; `initial_bytes`
/// carries same-read command+raw bytes preserved across the
/// command-to-raw handoff and is emitted first. `endpoint` is the
/// narrow capability for exactly one Streaming connection.
/// `cancellation` converges the pump on parent close, service
/// shutdown, or session teardown.
///
/// The pump terminates when the local socket reaches EOF or I/O
/// error, the endpoint reports terminal state, or cancellation
/// fires. It never retains a command parser reference to the socket.
pub async fn run_stream_pump<S>(
    mut socket: S,
    initial_bytes: Vec<u8>,
    endpoint: Arc<dyn StreamPumpEndpoint>,
    config: PumpConfig,
    cancellation: i2pr_runtime::CancellationToken,
) -> Result<(), PumpError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let max_chunk = config.max_chunk_bytes.clamp(1, 32 * 1024);
    let mut chunk = vec![0_u8; max_chunk];
    let mut carry: Vec<u8> = initial_bytes;
    let mut eof = false;
    let mut linger_deadline: Option<Instant> = None;
    let mut read_timeout = tokio::time::interval(config.read_timeout);
    read_timeout.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    read_timeout.tick().await;

    loop {
        // ----- Local -> Streaming: read bounded chunk and admit -----
        // After local EOF no more bytes are admitted; the loop only
        // drains until the peer close arrives or the linger deadline
        // fires.
        let mut timed_out = false;
        let mut backpressured = false;
        let mut read_size = 0_usize;
        if !eof {
            read_size = if carry.is_empty() {
                tokio::select! {
                    biased;
                    _ = cancellation.cancelled() => return Ok(()),
                    _ = read_timeout.tick() => {
                        timed_out = true;
                        0
                    }
                    result = socket.read(&mut chunk) => match result {
                        Ok(0) => 0,
                        Ok(n) => n,
                        Err(error) => return Err(PumpError::Io(error)),
                    },
                }
            } else {
                carry.len()
            };
            if timed_out {
                // No local byte, but Streaming->local data may be ready.
            } else if read_size == 0 && carry.is_empty() {
                eof = true;
                // Orderly half-close: endpoints that queued a CLOSE
                // linger for the peer close; the default no-op keeps
                // the historical exit-on-EOF behavior exactly.
                if endpoint.shutdown_write() {
                    linger_deadline = Some(Instant::now() + PUMP_EOF_LINGER);
                }
            }
        } else {
            timed_out = true;
        }
        if !eof && !timed_out {
            let payload: Vec<u8> = if carry.is_empty() {
                chunk[..read_size].to_vec()
            } else {
                std::mem::take(&mut carry)
            };
            let max_payload = endpoint.max_payload_bytes().max(1);
            let mut offset = 0_usize;
            while offset < payload.len() {
                let end = (offset + max_payload).min(payload.len());
                let segment = &payload[offset..end];
                match endpoint.try_send(segment) {
                    Ok(PumpSendDisposition::Accepted) => {
                        offset = end;
                        endpoint.notify_outbound();
                    }
                    Ok(PumpSendDisposition::Backpressured) => {
                        carry = payload[offset..].to_vec();
                        backpressured = true;
                        break;
                    }
                    Err(error) => return Err(PumpError::Endpoint(error)),
                }
            }
            // Give the runtime driver a chance to run delivery before
            // looping back to the socket read; otherwise a fast loop
            // can starve the driver task on a single-threaded runtime.
            tokio::task::yield_now().await;
        }

        // ----- Streaming -> Local: drain owned bytes, write socket -----
        // Sibling isolation lives in the endpoint: only the owning
        // connection's bytes are returned.
        for delivered in endpoint.drain_delivered() {
            if delivered.is_empty() {
                continue;
            }
            let write = tokio::select! {
                biased;
                _ = cancellation.cancelled() => return Ok(()),
                result = socket.write_all(&delivered) => result,
            };
            if let Err(error) = write {
                return Err(PumpError::Io(error));
            }
            if let Err(error) = socket.flush().await {
                return Err(PumpError::Io(error));
            }
        }
        // A peer CLOSE is answered with our own CLOSE response so
        // both directions converge promptly instead of leaving one
        // side lingering to its deadline. Endpoints without
        // orderly-close support return `false` (no-op) and behavior
        // is unchanged.
        if endpoint.is_terminal() {
            endpoint.shutdown_write();
            break;
        }
        if eof {
            match linger_deadline {
                None => break,
                Some(deadline) => {
                    if Instant::now() >= deadline {
                        break;
                    }
                    tokio::select! {
                        biased;
                        _ = cancellation.cancelled() => return Ok(()),
                        _ = tokio::time::sleep(PUMP_EOF_PARK) => {}
                    }
                }
            }
        }
        if backpressured && !carry.is_empty() {
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => return Ok(()),
                _ = tokio::time::sleep(config.backpressure_sleep) => {}
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::sync::Mutex;
    use tokio::io::duplex;

    /// Deterministic in-memory Streaming capability for pump tests.
    ///
    /// Models the two queues a real `StreamingManager` exposes per
    /// connection: `try_send` appends to `received` (local->I2P
    /// direction) subject to a bounded send window, and
    /// `drain_delivered` pops from `deliverable` (I2P->local
    /// direction) for exactly one connection id.
    struct MockEndpoint {
        state: Arc<Mutex<MockState>>,
        connection: u64,
        max_payload: usize,
    }

    struct MockState {
        received: HashMap<u64, Vec<u8>>,
        deliverable: HashMap<u64, VecDeque<Vec<u8>>>,
        terminal: HashSet<u64>,
        send_window_cap: usize,
        send_window_used: HashMap<u64, usize>,
        backpressure_once: HashSet<u64>,
        notify_count: usize,
    }

    impl MockState {
        fn new() -> Self {
            Self {
                received: HashMap::new(),
                deliverable: HashMap::new(),
                terminal: HashSet::new(),
                send_window_cap: usize::MAX,
                send_window_used: HashMap::new(),
                backpressure_once: HashSet::new(),
                notify_count: 0,
            }
        }
    }

    impl StreamPumpEndpoint for MockEndpoint {
        fn max_payload_bytes(&self) -> usize {
            self.max_payload
        }

        fn try_send(&self, segment: &[u8]) -> Result<PumpSendDisposition, PumpEndpointError> {
            let mut state = self.state.lock().expect("mock poisoned");
            if state.terminal.contains(&self.connection) {
                return Err(PumpEndpointError::InvalidState);
            }
            if state.backpressure_once.remove(&self.connection) {
                return Ok(PumpSendDisposition::Backpressured);
            }
            let used = state
                .send_window_used
                .get(&self.connection)
                .copied()
                .unwrap_or(0);
            if used.saturating_add(segment.len()) > state.send_window_cap {
                return Ok(PumpSendDisposition::Backpressured);
            }
            state
                .send_window_used
                .insert(self.connection, used.saturating_add(segment.len()));
            state
                .received
                .entry(self.connection)
                .or_default()
                .extend_from_slice(segment);
            Ok(PumpSendDisposition::Accepted)
        }

        fn drain_delivered(&self) -> Vec<Vec<u8>> {
            let mut state = self.state.lock().expect("mock poisoned");
            let mut out = Vec::new();
            if let Some(queue) = state.deliverable.get_mut(&self.connection) {
                while let Some(bytes) = queue.pop_front() {
                    out.push(bytes);
                }
            }
            out
        }

        fn is_terminal(&self) -> bool {
            self.state
                .lock()
                .expect("mock poisoned")
                .terminal
                .contains(&self.connection)
        }

        fn notify_outbound(&self) {
            self.state.lock().expect("mock poisoned").notify_count += 1;
        }
    }

    fn mock_pair(
        connection: u64,
        max_payload: usize,
    ) -> (Arc<Mutex<MockState>>, Arc<MockEndpoint>) {
        let state = Arc::new(Mutex::new(MockState::new()));
        let endpoint = Arc::new(MockEndpoint {
            state: Arc::clone(&state),
            connection,
            max_payload,
        });
        (state, endpoint)
    }

    #[tokio::test]
    async fn pump_moves_small_bidirectional_bytes_exact_once() {
        let (state, endpoint) = mock_pair(7, 1730);
        state
            .lock()
            .expect("mock")
            .deliverable
            .entry(7)
            .or_default()
            .push_back(b"pong".to_vec());

        let (mut local, pump_side) = duplex(64 * 1024);
        let cancel = i2pr_runtime::CancellationToken::new();
        let pump_cancel = cancel.clone();
        let pump = tokio::spawn(async move {
            run_stream_pump(
                pump_side,
                b"ping".to_vec(),
                endpoint,
                PumpConfig::defaults(32 * 1024),
                pump_cancel,
            )
            .await
            .expect("pump")
        });

        // I2P->local direction arrives first.
        let mut buf = [0_u8; 4];
        tokio::time::timeout(Duration::from_secs(5), local.read_exact(&mut buf))
            .await
            .expect("read timeout")
            .expect("read");
        assert_eq!(&buf, b"pong");
        // Local->I2P direction: the initial bytes plus one write.
        local.write_all(b"!").await.expect("write");
        // Give the pump a chance to admit, then cancel to converge.
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel(i2pr_core::CancellationReason::TestHarnessTeardown);
        tokio::time::timeout(Duration::from_secs(5), pump)
            .await
            .expect("join timeout")
            .expect("join");

        let received = state
            .lock()
            .expect("mock")
            .received
            .get(&7)
            .cloned()
            .unwrap_or_default();
        assert_eq!(received, b"ping!");
    }

    #[tokio::test]
    async fn pump_segments_multi_segment_payload() {
        let (state, endpoint) = mock_pair(9, 10);
        let (mut local, pump_side) = duplex(64 * 1024);
        let cancel = i2pr_runtime::CancellationToken::new();
        let pump_cancel = cancel.clone();
        let pump = tokio::spawn(async move {
            run_stream_pump(
                pump_side,
                Vec::new(),
                endpoint,
                PumpConfig::defaults(32 * 1024),
                pump_cancel,
            )
            .await
            .expect("pump")
        });

        let payload = vec![0xabu8; 100];
        local.write_all(&payload).await.expect("write");
        // Wait until all 100 bytes are admitted as ten 10-byte segments.
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let len = state
                    .lock()
                    .expect("mock")
                    .received
                    .get(&9)
                    .map(Vec::len)
                    .unwrap_or(0);
                if len >= 100 {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("admission timeout");
        cancel.cancel(i2pr_core::CancellationReason::TestHarnessTeardown);
        tokio::time::timeout(Duration::from_secs(5), pump)
            .await
            .expect("join")
            .expect("join");
        let received = state
            .lock()
            .expect("mock")
            .received
            .get(&9)
            .cloned()
            .unwrap_or_default();
        assert_eq!(received, payload);
    }

    #[tokio::test]
    async fn pump_backpressure_with_stalled_reader_parks_and_recovers() {
        let (state, endpoint) = mock_pair(11, 1730);
        // First admission attempt backpressures once; the pump must
        // park the remainder and retry rather than drop or spin.
        state.lock().expect("mock").backpressure_once.insert(11);
        let (_local, pump_side) = duplex(64 * 1024);
        let cancel = i2pr_runtime::CancellationToken::new();
        let pump_cancel = cancel.clone();
        let pump = tokio::spawn(async move {
            run_stream_pump(
                pump_side,
                b"backpressure-payload".to_vec(),
                endpoint,
                PumpConfig::defaults(32 * 1024),
                pump_cancel,
            )
            .await
            .expect("pump")
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let len = state
                    .lock()
                    .expect("mock")
                    .received
                    .get(&11)
                    .map(Vec::len)
                    .unwrap_or(0);
                if len == b"backpressure-payload".len() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("backpressure recovery timeout");
        cancel.cancel(i2pr_core::CancellationReason::TestHarnessTeardown);
        tokio::time::timeout(Duration::from_secs(5), pump)
            .await
            .expect("join")
            .expect("join");
    }

    #[tokio::test]
    async fn sibling_stream_a_cannot_drain_b() {
        let shared = Arc::new(Mutex::new(MockState::new()));
        shared
            .lock()
            .expect("mock")
            .deliverable
            .entry(1)
            .or_default()
            .push_back(b"for-a".to_vec());
        shared
            .lock()
            .expect("mock")
            .deliverable
            .entry(2)
            .or_default()
            .push_back(b"for-b".to_vec());
        let endpoint_a = Arc::new(MockEndpoint {
            state: Arc::clone(&shared),
            connection: 1,
            max_payload: 1730,
        });
        let endpoint_b = Arc::new(MockEndpoint {
            state: Arc::clone(&shared),
            connection: 2,
            max_payload: 1730,
        });

        let (mut local_a, pump_a_side) = duplex(64 * 1024);
        let (mut local_b, pump_b_side) = duplex(64 * 1024);
        let cancel = i2pr_runtime::CancellationToken::new();
        let (cancel_a, cancel_b) = (cancel.clone(), cancel.clone());
        let pump_a = tokio::spawn(async move {
            run_stream_pump(
                pump_a_side,
                Vec::new(),
                endpoint_a,
                PumpConfig::defaults(32 * 1024),
                cancel_a,
            )
            .await
            .expect("pump a")
        });
        let pump_b = tokio::spawn(async move {
            run_stream_pump(
                pump_b_side,
                Vec::new(),
                endpoint_b,
                PumpConfig::defaults(32 * 1024),
                cancel_b,
            )
            .await
            .expect("pump b")
        });

        let mut buf_a = [0_u8; 5];
        let mut buf_b = [0_u8; 5];
        tokio::time::timeout(Duration::from_secs(5), local_a.read_exact(&mut buf_a))
            .await
            .expect("a timeout")
            .expect("a read");
        tokio::time::timeout(Duration::from_secs(5), local_b.read_exact(&mut buf_b))
            .await
            .expect("b timeout")
            .expect("b read");
        assert_eq!(&buf_a, b"for-a");
        assert_eq!(&buf_b, b"for-b");
        cancel.cancel(i2pr_core::CancellationReason::TestHarnessTeardown);
        tokio::time::timeout(Duration::from_secs(5), pump_a)
            .await
            .expect("join a")
            .expect("join a");
        tokio::time::timeout(Duration::from_secs(5), pump_b)
            .await
            .expect("join b")
            .expect("join b");
    }

    #[tokio::test]
    async fn cancellation_and_half_close_release_resources() {
        let (_state, endpoint) = mock_pair(13, 1730);
        let (local, pump_side) = duplex(64 * 1024);
        let cancel = i2pr_runtime::CancellationToken::new();
        let pump_cancel = cancel.clone();
        let pump = tokio::spawn(async move {
            run_stream_pump(
                pump_side,
                Vec::new(),
                endpoint,
                PumpConfig::defaults(1024),
                pump_cancel,
            )
            .await
            .expect("pump")
        });
        // Half-close: drop the local write side; the pump must
        // observe EOF and converge without hanging.
        drop(local);
        tokio::time::timeout(Duration::from_secs(5), pump)
            .await
            .expect("half-close must converge")
            .expect("join");

        // Cancellation converges a parked pump.
        let (_state2, endpoint2) = mock_pair(14, 1730);
        let (_local2, pump_side2) = duplex(64 * 1024);
        let cancel2 = i2pr_runtime::CancellationToken::new();
        let pump_cancel2 = cancel2.clone();
        let pump2 = tokio::spawn(async move {
            run_stream_pump(
                pump_side2,
                Vec::new(),
                endpoint2,
                PumpConfig::defaults(1024),
                pump_cancel2,
            )
            .await
            .expect("pump2")
        });
        cancel2.cancel(i2pr_core::CancellationReason::TestHarnessTeardown);
        tokio::time::timeout(Duration::from_secs(5), pump2)
            .await
            .expect("cancel must converge")
            .expect("join");
    }
}

#[cfg(test)]
mod indexer_page {
    use super::*;
    use crate::sam::streams::SamDestinationHandle;
    use crate::sam::{SamDestinations, bridge_to_peer, build_sam_destination_bridge};
    use i2pr_client::DestinationIdentity;
    use i2pr_client::build_signed_lease_set2;
    use i2pr_client::lease_selection::SelectedLease;
    use i2pr_client::streaming::connection::ConnectionState;
    use i2pr_client::streaming::manager::DEFAULT_ADVERTISED_MAX_PAYLOAD;
    use i2pr_client::streaming::manager::RemoteDestination;
    use i2pr_client::streaming::transport::{OutboundPacketKind, TransportSendRequest};
    use i2pr_netdb::{LeaseSet2ValidationContext, ValidatedLeaseSet2};
    use i2pr_proto::{
        CryptoKeyType, Date32, Hash, Lease2, LeaseSet2, LeaseSet2EncryptionKey, LeaseSet2Flags,
        LeaseSet2Header, Mapping, SignatureValue,
    };
    use i2pr_tunnel::{
        EstablishedHop, EstablishedNextHop, EstablishedRole, EstablishedTunnel, LayerKeys,
        TunnelDirection, TunnelId, TunnelPeer,
    };
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    const NOW_MS: u64 = 1_700_000_000_000;
    const NOW_SECONDS: u32 = 1_700_000_000;
    fn outbound_tunnel_id(seed: u64) -> TunnelId {
        TunnelId::new(0x0200_0000_u32.wrapping_add(seed as u32)).expect("outbound tunnel id")
    }

    fn hop_hash(seed: u64, index: u8) -> Hash {
        let mut bytes = [0_u8; 32];
        for (offset, byte) in bytes.iter_mut().enumerate() {
            *byte = index.wrapping_add(offset as u8).wrapping_add(seed as u8);
        }
        Hash::from_bytes(bytes)
    }

    fn outbound_tunnel(seed: u64) -> EstablishedTunnel {
        let hops = vec![
            EstablishedHop::with_next(
                TunnelPeer::from_hash(hop_hash(seed, 1)),
                EstablishedRole::Participant,
                TunnelId::new(0x0100_0000_u32.wrapping_add(seed as u32)).expect("id"),
                LayerKeys::new([seed as u8; 32], [seed as u8; 32], [seed as u8; 32]),
                EstablishedNextHop::new(
                    TunnelPeer::from_hash(hop_hash(seed, 2)),
                    TunnelId::new(0x0100_0001_u32.wrapping_add(seed as u32)).expect("id"),
                ),
            ),
            EstablishedHop::terminal(
                TunnelPeer::from_hash(hop_hash(seed, 2)),
                EstablishedRole::OutboundEndpoint,
                TunnelId::new(0x0100_0001_u32.wrapping_add(seed as u32)).expect("id"),
                LayerKeys::new([seed as u8; 32], [seed as u8; 32], [seed as u8; 32]),
            ),
        ];
        EstablishedTunnel::new(
            TunnelDirection::Outbound,
            TunnelId::new(0x0200_0000_u32.wrapping_add(seed as u32)).expect("id"),
            hops,
            0,
            None,
            None,
        )
        .expect("outbound")
    }

    fn inbound_tunnel(seed: u64) -> EstablishedTunnel {
        let ibgw = TunnelId::new(0x0400_0000_u32.wrapping_add(seed as u32)).expect("id");
        inbound_tunnel_with_ibgw(seed, ibgw, local_receive_id(seed))
    }

    fn local_receive_id(seed: u64) -> TunnelId {
        TunnelId::new(0x0300_0000_u32.wrapping_add(seed as u32)).expect("id")
    }

    fn inbound_tunnel_with_ibgw(
        seed: u64,
        ibgw: TunnelId,
        local_receive: TunnelId,
    ) -> EstablishedTunnel {
        let hops = vec![
            EstablishedHop::with_next(
                TunnelPeer::from_hash(hop_hash(seed, 1)),
                EstablishedRole::InboundGateway,
                ibgw,
                LayerKeys::new([seed as u8; 32], [seed as u8; 32], [seed as u8; 32]),
                EstablishedNextHop::new(
                    TunnelPeer::from_hash(hop_hash(seed, 2)),
                    TunnelId::new(0x0400_0001_u32.wrapping_add(seed as u32)).expect("id"),
                ),
            ),
            EstablishedHop::with_next(
                TunnelPeer::from_hash(hop_hash(seed, 2)),
                EstablishedRole::Participant,
                TunnelId::new(0x0400_0001_u32.wrapping_add(seed as u32)).expect("id"),
                LayerKeys::new([seed as u8; 32], [seed as u8; 32], [seed as u8; 32]),
                EstablishedNextHop::new(TunnelPeer::from_hash(hop_hash(seed, 3)), local_receive),
            ),
        ];
        EstablishedTunnel::new(
            TunnelDirection::Inbound,
            TunnelId::new(0x0500_0000_u32.wrapping_add(seed as u32)).expect("id"),
            hops,
            0,
            Some((TunnelPeer::from_hash(hop_hash(seed, 1)), ibgw)),
            Some(local_receive),
        )
        .expect("inbound")
    }

    fn rebuild_inbound(tunnel: &EstablishedTunnel) -> EstablishedTunnel {
        let mut hops = Vec::with_capacity(tunnel.hops().len());
        for hop in tunnel.hops() {
            let role = hop.role();
            let peer_hash = hop.peer().hash();
            let receive_tunnel_id = hop.receive_tunnel();
            let layer_keys = hop.layer_keys().clone();
            if let Some(next) = hop.next() {
                hops.push(EstablishedHop::with_next(
                    TunnelPeer::from_hash(peer_hash),
                    role,
                    receive_tunnel_id,
                    layer_keys,
                    EstablishedNextHop::new(TunnelPeer::from_hash(next.router.hash()), next.tunnel),
                ));
            } else {
                hops.push(EstablishedHop::terminal(
                    TunnelPeer::from_hash(peer_hash),
                    role,
                    receive_tunnel_id,
                    layer_keys,
                ));
            }
        }
        EstablishedTunnel::new(
            tunnel.direction(),
            tunnel.creator_tunnel_id(),
            hops,
            tunnel.created_at_seconds(),
            Some(tunnel.inbound_gateway()),
            Some(tunnel.local_inbound_receive()),
        )
        .expect("rebuild inbound established tunnel")
    }

    fn dual_lease_validated(
        identity: &DestinationIdentity,
        primary_lease: &Lease2,
        replacement_tunnel: u32,
        replacement_gateway: Hash,
    ) -> ValidatedLeaseSet2 {
        let leases = vec![
            *primary_lease,
            Lease2::new(
                replacement_gateway,
                replacement_tunnel,
                Date32::from_seconds(NOW_SECONDS + 3_600),
            ),
        ];
        let encryption_keys = vec![
            LeaseSet2EncryptionKey::new(
                CryptoKeyType::X25519,
                identity.static_public_bytes().to_vec(),
            )
            .expect("key"),
        ];
        let placeholder =
            SignatureValue::new(i2pr_crypto::ROUTER_SIGNING_KEY_TYPE, vec![0u8; 64]).expect("sig");
        let header = LeaseSet2Header::new(
            identity.destination().clone(),
            NOW_SECONDS,
            3_600,
            LeaseSet2Flags::from_raw(0),
        )
        .expect("header");
        let unsigned = LeaseSet2::new(
            header.clone(),
            Mapping::empty(),
            encryption_keys.clone(),
            leases.clone(),
            placeholder,
        )
        .expect("unsigned ls2");
        let signature = identity
            .sign(&unsigned.signature_preimage())
            .expect("sign ls2");
        let ls2 = LeaseSet2::new(header, Mapping::empty(), encryption_keys, leases, signature)
            .expect("signed ls2");
        let context = LeaseSet2ValidationContext::new(NOW_SECONDS);
        ValidatedLeaseSet2::from_lease_set2(ls2, None, context).expect("validate")
    }

    fn validated_self_ls2(handle: &SamDestinationHandle) -> ValidatedLeaseSet2 {
        handle.with(|bridge| {
            let ls2 = bridge.lease_set2().expect("destination lease set").clone();
            let context = LeaseSet2ValidationContext::new(NOW_SECONDS);
            ValidatedLeaseSet2::from_lease_set2(ls2, Some(bridge.identity_netdb_key()), context)
                .expect("validate self lease set")
        })
    }

    fn bridge_for(seed: u64) -> (SamDestinationHandle, EstablishedTunnel) {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let identity = DestinationIdentity::generate(&mut rng).expect("id");
        let destination_id = identity.id();
        let outbound = outbound_tunnel(seed);
        let role = i2pr_client::DestinationOutboundRole::new(outbound, NOW_MS + 120_000);
        let inbound_for_ls2 = inbound_tunnel(seed);
        let mut pool =
            i2pr_client::DestinationTunnelPool::new(i2pr_client::DestinationConfig::balanced())
                .expect("pool");
        let inbound_mat = inbound_for_ls2.into_extracted();
        pool.register_inbound(inbound_mat, u64::from(NOW_SECONDS))
            .expect("register");
        let sources = pool.inbound_lease_sources(u64::from(NOW_SECONDS));
        let lease_set2 = build_signed_lease_set2(&identity, &sources, NOW_SECONDS).expect("ls2");
        let bridge =
            build_sam_destination_bridge(identity, lease_set2, role, NOW_SECONDS).expect("bridge");
        let mut destinations = SamDestinations::new();
        let handle = destinations.install(destination_id, bridge);
        (handle, inbound_tunnel(seed))
    }

    struct IndexerDelivery {
        local: SamDestinationHandle,
        remote: SamDestinationHandle,
        local_seed: u64,
        remote_seed: u64,
        validated: ValidatedLeaseSet2,
        remote_hash: DestinationHash,
        failed_tunnel_id: u32,
        replacement_tunnel_id: u32,
        primary_outbound_lease: SelectedLease,
        use_replacement_inbound: bool,
        arm_replacement_inbound_next_advance: bool,
        drop_next_http_outbound: bool,
        pending_tunnel_loss: Option<u32>,
        syn_accepted: bool,
        http_sent: bool,
        hosts_line: String,
    }

    impl IndexerDelivery {
        fn pump_one(
            drop_next_http_outbound: &mut bool,
            failed_tunnel_id: u32,
            sender: &SamDestinationHandle,
            peer: &SamDestinationHandle,
            sender_seed: u64,
            peer_inbound: EstablishedTunnel,
        ) -> Result<Option<u32>, crate::sam::BridgeDeliveryError> {
            let requests: Vec<TransportSendRequest> = sender.with(|bridge| {
                let mut queue = bridge.streaming_mut().drain_outbound();
                queue.extend(bridge.receiver_streaming_mut().drain_outbound());
                queue
            });
            let mut rng = ChaCha8Rng::seed_from_u64(sender_seed);
            let mut skipped = None;
            for request in requests {
                if *drop_next_http_outbound && request.kind == OutboundPacketKind::Data {
                    skipped = Some(failed_tunnel_id);
                    *drop_next_http_outbound = false;
                    continue;
                }
                bridge_to_peer(
                    sender,
                    peer,
                    hop_hash(sender_seed, 1),
                    hop_hash(sender_seed, 2),
                    &request,
                    NOW_SECONDS,
                    NOW_MS,
                    outbound_tunnel_id(sender_seed),
                    rebuild_inbound(&peer_inbound),
                    &mut rng,
                )?;
            }
            Ok(skipped)
        }

        fn peer_inbound_material(
            &self,
            peer_inbound_seed: u64,
            remote_destination_peer: bool,
        ) -> EstablishedTunnel {
            if remote_destination_peer && self.use_replacement_inbound {
                let ibgw =
                    TunnelId::new(self.replacement_tunnel_id).expect("replacement ibgw tunnel id");
                inbound_tunnel_with_ibgw(
                    peer_inbound_seed,
                    ibgw,
                    local_receive_id(peer_inbound_seed),
                )
            } else {
                inbound_tunnel(peer_inbound_seed)
            }
        }

        fn maybe_accept_inbound_syn(&mut self) {
            if self.syn_accepted {
                return;
            }
            let local_identity = self.local.with(|bridge| bridge.identity());
            let remote_destination = RemoteDestination {
                destination_hash: *local_identity.id().as_hash().as_bytes(),
                signing_public_key: local_identity.destination().signing_key().clone(),
                static_public_key: local_identity.static_public_bytes(),
            };
            let accepted = self.remote.with(|remote_bridge| {
                let Some(connection_id) = remote_bridge
                    .receiver_streaming_mut()
                    .accept(STREAM_PROBE_REMOTE_PORT, NOW_MS)
                else {
                    return false;
                };
                let identity = remote_bridge.identity();
                let mut rng = ChaCha8Rng::seed_from_u64(self.remote_seed);
                let request = remote_bridge.receiver_streaming_mut().accept_inbound_syn(
                    identity.as_ref(),
                    &remote_destination,
                    connection_id,
                    STREAM_PROBE_REMOTE_PORT,
                    STREAM_PROBE_LOCAL_PORT,
                    DEFAULT_ADVERTISED_MAX_PAYLOAD,
                    NOW_MS,
                    &mut rng,
                );
                if let Ok(request) = request {
                    remote_bridge
                        .receiver_streaming_mut()
                        .queue_outbound_packet(request);
                    true
                } else {
                    false
                }
            });
            if accepted {
                self.syn_accepted = true;
            }
        }

        fn maybe_pin_primary_for_next_http(&self) {
            if !self.drop_next_http_outbound {
                return;
            }
            let established = self.local.with(|bridge| {
                bridge
                    .streaming()
                    .iter_connections()
                    .any(|connection| connection.state() == ConnectionState::Established)
            });
            if established {
                let pin = self.primary_outbound_lease;
                self.local.with(|bridge| {
                    bridge.routing().pin_outbound_lease(self.remote_hash, pin);
                });
            }
        }

        fn maybe_answer_http(&mut self) {
            if self.http_sent {
                return;
            }
            let http = self.remote.with(|remote_bridge| {
                let delivered = remote_bridge.receiver_streaming_mut().drain_delivered();
                delivered
                    .into_iter()
                    .flat_map(|chunk| chunk.bytes)
                    .collect::<Vec<u8>>()
            });
            if http.windows(4).any(|window| window == b"GET ") {
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    self.hosts_line.len(),
                    self.hosts_line
                );
                let local_identity = self.local.with(|bridge| bridge.identity());
                let remote_to_local = RemoteDestination {
                    destination_hash: *local_identity.id().as_hash().as_bytes(),
                    signing_public_key: local_identity.destination().signing_key().clone(),
                    static_public_key: local_identity.static_public_bytes(),
                };
                self.remote.with(|remote_bridge| {
                    let identity = remote_bridge.identity();
                    let connections: Vec<ConnectionId> = remote_bridge
                        .receiver_streaming()
                        .iter_connections()
                        .filter(|conn| conn.state() == ConnectionState::Established)
                        .map(|conn| conn.id())
                        .collect();
                    if let Some(connection_id) = connections.into_iter().next() {
                        let _ = remote_bridge.receiver_streaming_mut().send_data(
                            connection_id,
                            identity.as_ref(),
                            &remote_to_local,
                            STREAM_PROBE_REMOTE_PORT,
                            STREAM_PROBE_LOCAL_PORT,
                            response.as_bytes(),
                            NOW_MS,
                        );
                    }
                });
                self.http_sent = true;
            }
        }
    }

    impl IndexerDelivery {
        fn hosts_line_bytes() -> String {
            let mut destination = vec![0u8; 384];
            destination.extend_from_slice(&[5u8, 0, 4, 0, 7, 0, 4]);
            let text = i2pr_api::sam::base64::encode(&destination);
            format!("notbob.i2p={text}\n")
        }
    }

    impl IndexerDelivery {
        fn with_hosts_line(hosts_line: String) -> Self {
            let local_seed = 0x0591_1001;
            let remote_seed = 0x0591_1002;
            let (remote, _) = bridge_for(remote_seed);
            remote.with(|bridge| {
                bridge
                    .receiver_streaming_mut()
                    .listen(STREAM_PROBE_REMOTE_PORT)
                    .expect("listen");
            });
            let (primary_lease, remote_arc) = remote.with(|bridge| {
                let lease = bridge
                    .lease_set2()
                    .and_then(|ls2| ls2.leases().first().cloned())
                    .expect("remote ls2 lease");
                (lease, std::sync::Arc::clone(&bridge.identity()))
            });
            let failed_tunnel_id = primary_lease.tunnel_id();
            let expected_ibgw = 0x0400_0000_u32.wrapping_add(remote_seed as u32);
            assert_eq!(
                failed_tunnel_id, expected_ibgw,
                "fixture lease tunnel id must match the remote inbound IBGW"
            );
            let replacement_tunnel_id = 0x0400_1000_u32.wrapping_add(remote_seed as u32);
            let validated = dual_lease_validated(
                remote_arc.as_ref(),
                &primary_lease,
                replacement_tunnel_id,
                hop_hash(remote_seed, 0xA2),
            );
            let remote_hash = validated.key();
            let (local, _) = bridge_for(local_seed);
            let identity_for_pin = remote_arc.as_ref();
            let primary_outbound_lease = SelectedLease {
                destination_hash: identity_for_pin.id().as_hash().copy(),
                gateway_router_hash: primary_lease.tunnel_gateway(),
                tunnel_id: failed_tunnel_id,
                lease_expiration_seconds: primary_lease.end_date().as_seconds(),
                lease_set2_published_seconds: NOW_SECONDS,
            };
            let local_validated = validated_self_ls2(&local);
            let remote_validated = validated_self_ls2(&remote);
            local.with(|bridge| {
                bridge
                    .routing()
                    .pin_outbound_lease(remote_hash, primary_outbound_lease);
            });
            remote.with(|bridge| {
                bridge
                    .routing_mut()
                    .install_remote_lease_set2(local_validated)
                    .expect("install local lease set on remote");
            });
            let _ = remote_validated;
            Self {
                local,
                remote,
                local_seed,
                remote_seed,
                validated,
                remote_hash,
                failed_tunnel_id,
                replacement_tunnel_id,
                primary_outbound_lease,
                use_replacement_inbound: false,
                arm_replacement_inbound_next_advance: false,
                drop_next_http_outbound: true,
                pending_tunnel_loss: None,
                syn_accepted: false,
                http_sent: false,
                hosts_line,
            }
        }
    }

    impl StreamProbeTunnelDelivery for IndexerDelivery {
        fn router_material_ready(&self) -> bool {
            true
        }

        fn remote_lease_available(&self, remote: DestinationHash) -> bool {
            remote == self.remote_hash
        }

        fn begin_remote_lease_lookup(&mut self, _remote: DestinationHash) {}

        fn cached_remote_lease(&self, remote: DestinationHash) -> Option<ValidatedLeaseSet2> {
            if remote == self.remote_hash {
                Some(self.validated.clone())
            } else {
                None
            }
        }

        async fn advance(
            &mut self,
            _local_destination_id: i2pr_client::DestinationId,
        ) -> crate::stream_probe::StreamProbeAdvance {
            let remote_validated = self.validated.clone();
            let local_validated = validated_self_ls2(&self.local);
            self.local.with(|bridge| {
                let _ = bridge
                    .routing_mut()
                    .install_remote_lease_set2(remote_validated);
            });
            self.remote.with(|bridge| {
                let _ = bridge
                    .routing_mut()
                    .install_remote_lease_set2(local_validated);
            });
            self.maybe_pin_primary_for_next_http();
            if self.arm_replacement_inbound_next_advance {
                self.use_replacement_inbound = true;
                self.arm_replacement_inbound_next_advance = false;
            }
            for _ in 0..16 {
                let remote_inbound = self.peer_inbound_material(self.remote_seed, true);
                if let Some(skipped) = Self::pump_one(
                    &mut self.drop_next_http_outbound,
                    self.failed_tunnel_id,
                    &self.local,
                    &self.remote,
                    self.local_seed,
                    remote_inbound,
                )
                .expect("local pump")
                {
                    self.pending_tunnel_loss = Some(skipped);
                    self.arm_replacement_inbound_next_advance = true;
                }
                let local_inbound = self.peer_inbound_material(self.local_seed, false);
                let _ = Self::pump_one(
                    &mut self.drop_next_http_outbound,
                    self.failed_tunnel_id,
                    &self.remote,
                    &self.local,
                    self.remote_seed,
                    local_inbound,
                );
                self.maybe_accept_inbound_syn();
                self.maybe_answer_http();
                let established = self.local.with(|bridge| {
                    bridge
                        .streaming()
                        .iter_connections()
                        .any(|connection| connection.state() == ConnectionState::Established)
                });
                if established && self.http_sent {
                    break;
                }
            }
            crate::stream_probe::StreamProbeAdvance {
                lookup_fulfilled: false,
                outbound_tunnel_transport: Some("ntcp2"),
            }
        }

        fn drain_application_bytes(&mut self, connection_id: ConnectionId) -> Vec<u8> {
            let delivered = self
                .local
                .with(|bridge| bridge.streaming_mut().drain_delivered_for(connection_id));
            let mut bytes = Vec::new();
            for item in delivered {
                bytes.extend_from_slice(&item.bytes);
            }
            bytes
        }

        fn take_streaming_tunnel_loss(&mut self, _connection_id: ConnectionId) -> Option<u32> {
            self.pending_tunnel_loss.take()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn indexer_page_survives_first_outbound_tunnel_drop() {
        let hosts_line = IndexerDelivery::hosts_line_bytes();
        let mut delivery = IndexerDelivery::with_hosts_line(hosts_line);
        let local_hash = delivery.local.with(|bridge| {
            i2pr_netdb::DestinationHash::from_hash(i2pr_proto::Hash::from_bytes(
                bridge.identity_destination_hash(),
            ))
        });
        let local_id = delivery.local.with(|bridge| bridge.identity().id());
        let target = crate::indexer_page::IndexerPageTarget {
            label: "notbob".to_owned(),
            host: "notbob.i2p".to_owned(),
            path: "/hosts.txt".to_owned(),
            destination: delivery.remote_hash,
        };
        let cancellation = i2pr_runtime::CancellationToken::new();
        let local_bridge = delivery.local.clone();
        let result = run_indexer_page(
            &target,
            local_hash,
            local_id,
            &mut delivery,
            &local_bridge,
            &cancellation,
        )
        .await;
        let (body, entries) = result.expect("indexer page after tunnel replacement");
        assert!(entries >= 1);
        assert!(
            body.windows(10)
                .any(|window| window.starts_with(b"notbob.i2p"))
        );
    }
}
