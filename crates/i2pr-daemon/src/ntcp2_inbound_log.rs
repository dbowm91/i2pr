//! Pure helpers for inbound NTCP2 promotion and ingress log fields.

use i2pr_proto::{I2npMessage, MessageType};

use crate::router_i2np::MAX_ROUTER_I2NP_BYTES;

/// First eight lowercase hex characters of a 32-byte router hash.
pub fn peer_hash_prefix(bytes: &[u8; 32]) -> String {
    let mut prefix = String::with_capacity(8);
    for byte in bytes.iter().take(4) {
        use std::fmt::Write as _;
        let _ = write!(prefix, "{byte:02x}");
    }
    prefix
}

/// Decodes the I2NP type label for logging without exposing the payload.
pub fn i2np_type_label(bytes: &[u8]) -> &'static str {
    if bytes.is_empty() || bytes.len() > MAX_ROUTER_I2NP_BYTES {
        return "undecoded";
    }
    let message = match I2npMessage::decode_standard(bytes, MAX_ROUTER_I2NP_BYTES) {
        Ok(message) => message,
        Err(_) => match I2npMessage::decode_short_transport(bytes, MAX_ROUTER_I2NP_BYTES) {
            Ok(message) => message,
            Err(_) => return "undecoded",
        },
    };
    message_type_label(message.body().message_type())
}

const fn message_type_label(message_type: MessageType) -> &'static str {
    match message_type {
        MessageType::DatabaseStore => "DatabaseStore",
        MessageType::DatabaseLookup => "DatabaseLookup",
        MessageType::DatabaseSearchReply => "DatabaseSearchReply",
        MessageType::DeliveryStatus => "DeliveryStatus",
        MessageType::Garlic => "Garlic",
        MessageType::TunnelData => "TunnelData",
        MessageType::TunnelGateway => "TunnelGateway",
        MessageType::Data => "Data",
        MessageType::TunnelBuild => "TunnelBuild",
        MessageType::TunnelBuildReply => "TunnelBuildReply",
        MessageType::VariableTunnelBuild => "VariableTunnelBuild",
        MessageType::VariableTunnelBuildReply => "VariableTunnelBuildReply",
        MessageType::ShortTunnelBuild => "ShortTunnelBuild",
        MessageType::OutboundTunnelBuildReply => "OutboundTunnelBuildReply",
        MessageType::TunnelTest => "TunnelTest",
        MessageType::Unknown(_) => "undecoded",
    }
}

/// Returns whether one sanitized observation would count toward inbound NTCP2 evidence.
pub fn inbound_i2np_counts(
    direction: &str,
    accepting: bool,
    i2np_type: &str,
    peer_prefix: &str,
) -> bool {
    if direction != "inbound" || !accepting {
        return false;
    }
    if peer_prefix.len() != 8 {
        return false;
    }
    if !peer_prefix
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return false;
    }
    matches!(
        i2np_type,
        "DatabaseLookup"
            | "DatabaseStore"
            | "DatabaseSearchReply"
            | "DeliveryStatus"
            | "TunnelData"
            | "VariableTunnelBuild"
            | "VariableTunnelBuildReply"
            | "ShortTunnelBuild"
            | "OutboundTunnelBuildReply"
            | "TunnelBuild"
            | "TunnelBuildReply"
    )
}

#[cfg(test)]
mod tests {
    use i2pr_proto::{
        DatabaseStoreData, DatabaseStoreMessage, Date, DeferredPayload, Hash, I2npBody,
        I2npMessage,
    };

    use super::*;

    fn sample_database_store_bytes() -> Vec<u8> {
        let gzip: Vec<u8> = vec![0x1F, 0x8B, 0x08, 0x00, 0, 0, 0, 0, 0, 0xFF, 3, 0];
        let payload =
            DeferredPayload::new(gzip, usize::from(u16::MAX)).expect("deferred payload");
        let store = DatabaseStoreMessage {
            key: Hash::from_bytes([0x22; 32]),
            reply_token: 0,
            reply_tunnel_id: None,
            reply_gateway: None,
            data: DatabaseStoreData::RouterInfoCompressed(payload),
        };
        let body = I2npBody::DatabaseStore(Box::new(store));
        let message =
            I2npMessage::new_short_transport(0xE1, 4_000_000_000, body).expect("store");
        message
            .encode_short_transport_to_vec(MAX_ROUTER_I2NP_BYTES)
            .expect("encode store")
    }

    #[test]
    fn ntcp2_inbound_accepting_database_store_counts_with_type_name() {
        let bytes = sample_database_store_bytes();
        let label = i2np_type_label(&bytes);
        assert_eq!(label, "DatabaseStore");
        let prefix = peer_hash_prefix(&[0xAB; 32]);
        assert_eq!(prefix, "abababab");
        assert!(inbound_i2np_counts(
            "inbound",
            true,
            label,
            prefix.as_str()
        ));
    }

    #[test]
    fn ntcp2_inbound_outbound_direction_does_not_count() {
        let bytes = sample_database_store_bytes();
        assert!(!inbound_i2np_counts(
            "outbound",
            true,
            i2np_type_label(&bytes),
            "0123abcd",
        ));
    }

    #[test]
    fn ntcp2_inbound_not_accepting_does_not_count() {
        let bytes = sample_database_store_bytes();
        assert!(!inbound_i2np_counts(
            "inbound",
            false,
            i2np_type_label(&bytes),
            "0123abcd",
        ));
    }

    #[test]
    fn ntcp2_inbound_garbage_is_undecoded_and_does_not_count() {
        let garbage = vec![0x0A_u8; 4];
        assert_eq!(i2np_type_label(&garbage), "undecoded");
        assert!(!inbound_i2np_counts(
            "inbound",
            true,
            "undecoded",
            "0123abcd",
        ));
    }

    #[test]
    fn ntcp2_inbound_peer_prefix_is_eight_lowercase_hex_not_full_hash() {
        let mut hash = [0_u8; 32];
        for (index, byte) in hash.iter_mut().enumerate().take(32) {
            *byte = index as u8;
        }
        let prefix = peer_hash_prefix(&hash);
        assert_eq!(prefix.len(), 8);
        assert_eq!(prefix, "00010203");
        assert_ne!(prefix.len(), 64);
    }

    #[test]
    fn ntcp2_inbound_delivery_status_encodes_and_labels() {
        let body = I2npBody::DeliveryStatus(i2pr_proto::DeliveryStatusMessage {
            message_id: 42,
            timestamp: Date::from_millis(4_000_000_000),
        });
        let message =
            I2npMessage::new_standard(0x10, Date::from_millis(4_060_000_000), body).expect("ds");
        let bytes = message
            .encode_standard_to_vec(MAX_ROUTER_I2NP_BYTES)
            .expect("encode delivery status");
        assert_eq!(i2np_type_label(&bytes), "DeliveryStatus");
    }
}