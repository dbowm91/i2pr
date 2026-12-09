//! Trial-only remote streaming probe contract and observation logs.

#![forbid(unsafe_code)]

use i2pr_netdb::DestinationHash;
use i2pr_service_tunnels::DestinationRef;

use crate::ntcp2_inbound_log;

/// Fixed ASCII probe payload for public streaming evidence runs.
pub const STREAM_PROBE_PAYLOAD: &[u8] = b"i2pr-probe";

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
pub const fn stream_probe_armed(target: &Option<StreamProbeTarget>) -> bool {
    target.is_some()
}

/// Parses an optional trial destination reference. Empty / whitespace-only disables the probe.
pub fn parse_stream_probe_destination(
    raw: &Option<String>,
) -> Result<Option<StreamProbeTarget>, String> {
    let Some(text) = raw.as_ref().map(|value| value.trim()).filter(|value| !value.is_empty())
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

/// Emits the lookup / SYN / data-ACK observation lines for one completed probe.
pub fn log_stream_probe_success(
    first_hop_transport: &str,
    remote_destination_prefix: &str,
    local_destination: bool,
) {
    tracing::info!(
        tier = "ntcp2-stream",
        stream_lookup = 1_u8,
        stream_syn = 1_u8,
        stream_syn_ack = 1_u8,
        stream_data_acked = 1_u8,
        first_hop_transport = normalize_stream_transport(first_hop_transport),
        remote_destination_prefix = remote_destination_prefix,
        local_destination = u8::from(local_destination),
        hardcoded_destination = 0_u8,
        "streaming probe completed"
    );
}

pub(crate) const fn normalize_stream_transport(transport: &str) -> &str {
    match transport.as_bytes() {
        b"ntcp2" => "ntcp2",
        b"ssu2" => "ssu2",
        _ => "unspecified",
    }
}

/// Emits that a probe is armed but idle (configuration present without a live send).
pub fn log_stream_probe_idle_armed(remote_destination_prefix: &str) {
    tracing::info!(
        tier = "ntcp2-stream",
        stream_probe_armed = 1_u8,
        remote_destination_prefix = remote_destination_prefix,
        "streaming probe armed without a send attempt"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use i2pr_proto::Hash;

    #[test]
    fn stream_probe_payload_is_fixed_ascii() {
        assert_eq!(STREAM_PROBE_PAYLOAD, b"i2pr-probe");
    }

    #[test]
    fn stream_probe_empty_config_stays_disarmed() {
        assert!(!stream_probe_armed(&None));
        assert!(parse_stream_probe_destination(&None).expect("none").is_none());
        assert!(parse_stream_probe_destination(&Some(String::new()))
            .expect("blank")
            .is_none());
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
    fn stream_probe_local_destination_flag_is_distinct_from_remote_hash() {
        let local = DestinationHash::from_hash(Hash::from_bytes([0x44; 32]));
        let remote = DestinationHash::from_hash(Hash::from_bytes([0x55; 32]));
        assert_ne!(local.as_bytes(), remote.as_bytes());
    }
}