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
use i2pr_client::streaming::connection::ConnectionId;
use i2pr_client::streaming::manager::{
    ConnectOutcome, DEFAULT_ADVERTISED_MAX_PAYLOAD, StreamingManagerError,
};
use i2pr_crypto::OsRng;
use i2pr_netdb::DestinationHash;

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
            syn_ack_logged = true;
        }
        if syn_ack_logged && !payload_sent {
            match send_stream_probe_payload(bridge, connection_id, &remote, streaming_now_ms()) {
                Ok(sequence) => {
                    probe_sequence = Some(sequence);
                    payload_sent = true;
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
    let Some(validated) = delivery.cached_remote_lease(remote_hash) else {
        return None;
    };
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
    let mut quiet_since: Option<Instant> = None;

    while Instant::now() < deadline {
        if cancellation.is_cancelled() {
            return None;
        }
        let advance = delivery.advance(local_destination_id).await;
        if transport.is_none() {
            transport = advance.outbound_tunnel_transport;
        }
        bridge.with(|local_bridge| {
            local_bridge.poll_streaming_timers(streaming_now_ms());
        });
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
        }
        if syn_ack_seen && !request_sent {
            if send_stream_bytes(bridge, connection_id, &remote, &request, streaming_now_ms())
                .is_err()
            {
                return None;
            }
            request_sent = true;
        }
        if request_sent {
            let chunk = delivery.drain_application_bytes(connection_id);
            if chunk.is_empty() {
                if quiet_since.is_none() {
                    quiet_since = Some(Instant::now());
                }
            } else {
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
                IndexerHttpView::Unusable => return None,
                IndexerHttpView::Complete { status, body } => {
                    if status != 200 {
                        return None;
                    }
                    let (ingest, entries) =
                        bounded_subscription_body(&body, MAX_INDEXER_INGEST_LINES);
                    if entries == 0 {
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
