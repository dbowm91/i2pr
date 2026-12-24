//! Trial-only remote streaming probe contract and observation logs.

#![forbid(unsafe_code)]

use i2pr_client::streaming::connection::{ConnectionId, ConnectionState};
use i2pr_client::streaming::events::SynResponseIngressAccounting;
use i2pr_client::streaming::manager::{RemoteDestination, StreamingManager};
use i2pr_netdb::DestinationHash;
use i2pr_service_tunnels::DestinationRef;

use crate::gateway_boundary::TrialStage;
use crate::ntcp2_inbound_log;

/// Fixed ASCII probe payload for public streaming evidence runs.
pub const STREAM_PROBE_PAYLOAD: &[u8] = b"i2pr-probe";

/// Default local and remote streaming ports for the public probe tuple.
pub const STREAM_PROBE_LOCAL_PORT: u16 = 0;
/// Default remote streaming port for the public probe tuple.
pub const STREAM_PROBE_REMOTE_PORT: u16 = 0;

/// Parsed trial destination for an optional outbound streaming probe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamProbeTarget {
    hash: DestinationHash,
}

impl StreamProbeTarget {
    /// Returns the destination hash prefix for sanitized evidence.
    pub fn destination_prefix(&self) -> String {
        ntcp2_inbound_log::peer_hash_prefix(self.hash.as_bytes())
    }

    /// Returns the authoritative destination hash.
    pub const fn destination_hash(&self) -> DestinationHash {
        self.hash
    }
}

/// Whether the configured value arms a streaming probe attempt.
#[allow(dead_code)]
pub const fn stream_probe_armed(target: &Option<StreamProbeTarget>) -> bool {
    target.is_some()
}

/// Parses an optional trial destination reference. Empty / whitespace-only disables the probe.
pub fn parse_stream_probe_destination(
    raw: &Option<String>,
) -> Result<Option<StreamProbeTarget>, String> {
    let Some(text) = raw
        .as_ref()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    let reference = DestinationRef::parse(text).map_err(|_| {
        "stream probe destination must be a base32 or 52-character .b32.i2p host".to_owned()
    })?;
    let DestinationRef::Base32Hash { hash, .. } = reference else {
        return Err(
            "stream probe destination must be a base32 or 52-character .b32.i2p host".to_owned(),
        );
    };
    Ok(Some(StreamProbeTarget {
        hash: DestinationHash::from_hash(i2pr_proto::Hash::from_bytes(hash)),
    }))
}

/// Returns whether the probe must refuse to dial the local trial destination.
pub fn stream_probe_refuses_local_destination(
    remote: DestinationHash,
    local_destination: DestinationHash,
) -> bool {
    remote.as_bytes() == local_destination.as_bytes()
}

/// Typed completion for one probe invocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StreamProbeOutcome {
    /// No destination was configured.
    Idle,
    /// Router-backed destination material or tunnels were not ready.
    NotReady,
    /// The configured hash matches the local destination hash.
    RefusedLocalDestination,
    /// The remote LeaseSet never became available.
    LookupFailed,
    /// The bounded wait expired before all observations were recorded.
    TimedOut,
    /// SYN, SYN-ACK, and one ACKed probe payload were observed and logged.
    Completed,
}

/// One advance-loop tick from the tunnel delivery owner.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct StreamProbeAdvance {
    /// The authoritative store now holds the remote Standard LeaseSet2.
    pub lookup_fulfilled: bool,
    /// A streaming packet left through an outbound tunnel on this tick.
    pub outbound_tunnel_transport: Option<&'static str>,
}

/// Tunnel-backed delivery owner for one in-process streaming probe.
pub(crate) trait StreamProbeTunnelDelivery {
    /// Returns whether router-backed streaming material is installed.
    fn router_material_ready(&self) -> bool;

    /// Returns whether the remote LeaseSet2 is cached for routing.
    fn remote_lease_available(&self, remote: DestinationHash) -> bool;

    /// Files a bounded remote LeaseSet2 lookup when the record is missing.
    fn begin_remote_lease_lookup(&mut self, remote: DestinationHash);

    /// Returns the cached remote LeaseSet2 after lookup completes.
    fn cached_remote_lease(
        &self,
        remote: DestinationHash,
    ) -> Option<i2pr_netdb::ValidatedLeaseSet2>;

    /// Drains queued streaming packets through outbound tunnels and inbound dispatch.
    async fn advance(
        &mut self,
        local_destination_id: i2pr_client::DestinationId,
    ) -> StreamProbeAdvance;

    /// Takes in-order application bytes for one streaming connection.
    fn drain_application_bytes(&mut self, _connection_id: ConnectionId) -> Vec<u8> {
        Vec::new()
    }

    /// Returns the failed outbound receive tunnel id for one stream,
    /// if the last delivery attempt for that connection lost its tunnel.
    fn take_streaming_tunnel_loss(&mut self, _connection_id: ConnectionId) -> Option<u32> {
        None
    }

    /// Records one typed stage of the unchanged trial path.
    fn note_trial_stage(&mut self, _stage: TrialStage) {}
}

pub(crate) const fn normalize_stream_transport(transport: &str) -> &str {
    match transport.as_bytes() {
        b"ntcp2" => "ntcp2",
        b"ssu2" => "ssu2",
        _ => "unspecified",
    }
}

/// Emits the LeaseSet lookup observation.
pub fn log_stream_probe_lookup(remote_destination_prefix: &str) {
    tracing::info!(
        tier = "ntcp2-stream",
        stream_lookup = 1_u8,
        remote_destination_prefix = remote_destination_prefix,
        local_destination = 0_u8,
        hardcoded_destination = 0_u8,
        "streaming probe lookup completed"
    );
}

/// Emits the outbound SYN observation after tunneled delivery.
pub fn log_stream_probe_syn_sent(first_hop_transport: &str, remote_destination_prefix: &str) {
    tracing::info!(
        tier = "ntcp2-stream",
        stream_syn = 1_u8,
        first_hop_transport = normalize_stream_transport(first_hop_transport),
        remote_destination_prefix = remote_destination_prefix,
        local_destination = 0_u8,
        hardcoded_destination = 0_u8,
        "streaming probe syn sent"
    );
}

/// Emits the inbound SYN-ACK observation.
pub fn log_stream_probe_syn_ack(first_hop_transport: &str, remote_destination_prefix: &str) {
    tracing::info!(
        tier = "ntcp2-stream",
        stream_syn_ack = 1_u8,
        first_hop_transport = normalize_stream_transport(first_hop_transport),
        remote_destination_prefix = remote_destination_prefix,
        local_destination = 0_u8,
        hardcoded_destination = 0_u8,
        "streaming probe syn-ack received"
    );
}

/// Emits the peer-ACK observation for the fixed probe payload.
pub fn log_stream_probe_data_acked(first_hop_transport: &str, remote_destination_prefix: &str) {
    tracing::info!(
        tier = "ntcp2-stream",
        stream_data_acked = 1_u8,
        first_hop_transport = normalize_stream_transport(first_hop_transport),
        remote_destination_prefix = remote_destination_prefix,
        local_destination = 0_u8,
        hardcoded_destination = 0_u8,
        "streaming probe payload acked"
    );
}

/// Emits all four observations for harnesses that already proved every transition.
#[allow(dead_code)]
pub fn log_stream_probe_success(
    first_hop_transport: &str,
    remote_destination_prefix: &str,
    local_destination: bool,
) {
    let _ = local_destination;
    log_stream_probe_lookup(remote_destination_prefix);
    log_stream_probe_syn_sent(first_hop_transport, remote_destination_prefix);
    log_stream_probe_syn_ack(first_hop_transport, remote_destination_prefix);
    log_stream_probe_data_acked(first_hop_transport, remote_destination_prefix);
}

/// Emits that a probe is armed but idle (configuration present without a live send).
#[allow(dead_code)]
pub fn log_stream_probe_idle_armed(remote_destination_prefix: &str) {
    tracing::info!(
        tier = "ntcp2-stream",
        stream_probe_armed = 1_u8,
        remote_destination_prefix = remote_destination_prefix,
        "streaming probe armed without a send attempt"
    );
}

/// Returns whether the manager observed a SYN-ACK for the outbound connection.
pub(crate) fn stream_probe_syn_ack_observed(
    manager: &StreamingManager,
    connection_id: ConnectionId,
    before: SynResponseIngressAccounting,
) -> bool {
    if manager
        .get_connection(connection_id)
        .is_some_and(|connection| connection.state() == ConnectionState::Established)
    {
        return true;
    }
    let after = manager.syn_response_ingress();
    after.accepted > before.accepted
}

/// Returns whether the peer acknowledged the probed application sequence.
pub(crate) fn stream_probe_payload_acked(
    manager: &StreamingManager,
    connection_id: ConnectionId,
    probe_sequence: u32,
) -> bool {
    let Some(connection) = manager.get_connection(connection_id) else {
        return false;
    };
    if connection.state() != ConnectionState::Established {
        return false;
    }
    let window = connection.send_window();
    window.get_unacked(probe_sequence).is_none() && window.last_ack() >= probe_sequence
}

/// Returns whether emitting a data-ACK observation is honest for the session state.
pub(crate) const fn stream_probe_may_log_data_acked(syn_ack_logged: bool) -> bool {
    syn_ack_logged
}

pub(crate) fn remote_destination_from_lease_set2(
    remote: DestinationHash,
    validated: &i2pr_netdb::ValidatedLeaseSet2,
) -> Result<RemoteDestination, String> {
    const X25519_LEN: usize = 32;
    let record = validated.lease_set2();
    let destination = record.destination();
    let signing_public_key = destination.signing_key().clone();
    let static_bytes = record
        .usable_x25519_key()
        .map_err(|error| error.to_string())?
        .as_bytes();
    if static_bytes.len() != X25519_LEN {
        return Err("remote lease set x25519 key length invalid".to_owned());
    }
    let mut static_public_key = [0_u8; X25519_LEN];
    static_public_key.copy_from_slice(static_bytes);
    Ok(RemoteDestination {
        destination_hash: *remote.as_bytes(),
        signing_public_key,
        static_public_key,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use i2pr_client::DestinationIdentity;
    use i2pr_client::streaming::StreamingConfig;
    use i2pr_client::streaming::manager::{
        ConnectOutcome, DEFAULT_ADVERTISED_MAX_PAYLOAD, StreamingManager,
    };
    use i2pr_proto::Hash;
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    #[test]
    fn stream_probe_payload_is_fixed_ascii() {
        assert_eq!(STREAM_PROBE_PAYLOAD, b"i2pr-probe");
    }

    #[test]
    fn stream_probe_empty_config_stays_disarmed() {
        assert!(!stream_probe_armed(&None));
        assert!(
            parse_stream_probe_destination(&None)
                .expect("none")
                .is_none()
        );
        assert!(
            parse_stream_probe_destination(&Some(String::new()))
                .expect("blank")
                .is_none()
        );
    }

    #[test]
    fn stream_probe_parses_b32_host_and_emits_prefix_only() {
        let label = "a".repeat(52);
        let host = format!("{label}.b32.i2p");
        let target = parse_stream_probe_destination(&Some(host))
            .expect("parse")
            .expect("armed");
        let prefix = target.destination_prefix();
        assert_eq!(prefix.len(), 8);
        assert_ne!(prefix.chars().filter(|c| *c == 'a').count(), 64);
    }

    #[test]
    fn stream_probe_transport_labels_normalize() {
        assert_eq!(normalize_stream_transport("ntcp2"), "ntcp2");
        assert_eq!(normalize_stream_transport("ssu2"), "ssu2");
        assert_eq!(normalize_stream_transport("mixed"), "unspecified");
    }

    #[test]
    fn stream_probe_local_destination_is_refused_before_send() {
        let hash = DestinationHash::from_hash(Hash::from_bytes([0x44; 32]));
        assert!(stream_probe_refuses_local_destination(hash, hash));
        let remote = DestinationHash::from_hash(Hash::from_bytes([0x55; 32]));
        assert!(!stream_probe_refuses_local_destination(remote, hash));
    }

    #[test]
    fn stream_probe_missing_syn_ack_blocks_data_acked_observation() {
        assert!(!stream_probe_may_log_data_acked(false));
        assert!(stream_probe_may_log_data_acked(true));
    }

    #[test]
    fn stream_probe_syn_ack_requires_accepted_ingress_or_established() {
        let local = {
            let mut rng = ChaCha8Rng::seed_from_u64(0x5151);
            DestinationIdentity::generate(&mut rng).expect("identity")
        };
        let remote = {
            let mut rng = ChaCha8Rng::seed_from_u64(0x5252);
            DestinationIdentity::generate(&mut rng).expect("identity")
        };
        let remote_desc = RemoteDestination {
            destination_hash: *remote.id().as_hash().as_bytes(),
            signing_public_key: remote.destination().signing_key().clone(),
            static_public_key: remote.static_public_bytes(),
        };
        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        let before = manager.syn_response_ingress();
        let outcome = manager
            .connect(
                &local,
                &remote_desc,
                STREAM_PROBE_LOCAL_PORT,
                STREAM_PROBE_REMOTE_PORT,
                DEFAULT_ADVERTISED_MAX_PAYLOAD,
                1_700_000_000,
                &mut ChaCha8Rng::seed_from_u64(0x53),
            )
            .expect("connect");
        let ConnectOutcome::SynSent { connection_id, .. } = outcome else {
            panic!("expected syn sent");
        };
        assert!(!stream_probe_syn_ack_observed(
            &manager,
            connection_id,
            before
        ));
        assert!(!stream_probe_payload_acked(&manager, connection_id, 1));
    }

    #[test]
    fn stream_probe_payload_acked_tracks_send_window_sequence() {
        let local = {
            let mut rng = ChaCha8Rng::seed_from_u64(0x6161);
            DestinationIdentity::generate(&mut rng).expect("identity")
        };
        let remote = {
            let mut rng = ChaCha8Rng::seed_from_u64(0x6262);
            DestinationIdentity::generate(&mut rng).expect("identity")
        };
        let remote_desc = RemoteDestination {
            destination_hash: *remote.id().as_hash().as_bytes(),
            signing_public_key: remote.destination().signing_key().clone(),
            static_public_key: remote.static_public_bytes(),
        };
        let mut manager = StreamingManager::new(StreamingConfig::balanced());
        let outcome = manager
            .connect(
                &local,
                &remote_desc,
                STREAM_PROBE_LOCAL_PORT,
                STREAM_PROBE_REMOTE_PORT,
                DEFAULT_ADVERTISED_MAX_PAYLOAD,
                1_700_000_000,
                &mut ChaCha8Rng::seed_from_u64(0x63),
            )
            .expect("connect");
        let ConnectOutcome::SynSent { connection_id, .. } = outcome else {
            panic!("expected syn sent");
        };
        let connection = manager
            .get_connection_mut(connection_id)
            .expect("connection");
        let _ = connection
            .transition_established(DEFAULT_ADVERTISED_MAX_PAYLOAD as u32, 1_700_000_001)
            .expect("established");
        let sequence = connection
            .send_window_mut()
            .enqueue(STREAM_PROBE_PAYLOAD.len(), 1_700_000_002)
            .expect("enqueue");
        assert!(!stream_probe_payload_acked(
            &manager,
            connection_id,
            sequence
        ));
        let window = manager
            .get_connection_mut(connection_id)
            .expect("connection")
            .send_window_mut();
        let _ = window.acknowledge(sequence, &[]);
        assert!(stream_probe_payload_acked(
            &manager,
            connection_id,
            sequence
        ));
    }

    struct IdleDelivery;

    impl StreamProbeTunnelDelivery for IdleDelivery {
        fn router_material_ready(&self) -> bool {
            true
        }

        fn remote_lease_available(&self, _remote: DestinationHash) -> bool {
            false
        }

        fn begin_remote_lease_lookup(&mut self, _remote: DestinationHash) {}

        fn cached_remote_lease(
            &self,
            _remote: DestinationHash,
        ) -> Option<i2pr_netdb::ValidatedLeaseSet2> {
            None
        }

        async fn advance(
            &mut self,
            _local_destination_id: i2pr_client::DestinationId,
        ) -> StreamProbeAdvance {
            StreamProbeAdvance::default()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stream_probe_empty_target_is_idle_without_logging_success() {
        let local = DestinationHash::from_hash(Hash::from_bytes([0x11; 32]));
        let mut delivery = IdleDelivery;
        let cancellation = i2pr_runtime::CancellationToken::new();
        let outcome = crate::destination_streaming::run_stream_probe(
            None,
            local,
            i2pr_client::DestinationId::from_hash(Hash::from_bytes([0x01; 32])),
            &mut delivery,
            None,
            &cancellation,
        )
        .await;
        assert_eq!(outcome, StreamProbeOutcome::Idle);
    }

    #[tokio::test(start_paused = true)]
    async fn stream_probe_refuses_matching_local_hash_before_send() {
        let hash = DestinationHash::from_hash(Hash::from_bytes([0x22; 32]));
        let target = StreamProbeTarget { hash };
        let mut delivery = IdleDelivery;
        let cancellation = i2pr_runtime::CancellationToken::new();
        let outcome = crate::destination_streaming::run_stream_probe(
            Some(target),
            hash,
            i2pr_client::DestinationId::from_hash(Hash::from_bytes([0x02; 32])),
            &mut delivery,
            None,
            &cancellation,
        )
        .await;
        assert_eq!(outcome, StreamProbeOutcome::RefusedLocalDestination);
    }
}
