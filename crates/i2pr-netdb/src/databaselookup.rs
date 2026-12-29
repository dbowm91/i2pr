//! Standards-conformant `DatabaseLookup` construction.
//!
//! The lookup state machine asks the builder for a typed
//! [`DatabaseLookupMessage`] for one query attempt. The on-wire key
//! is the raw RouterHash (not the daily routing key); the lookup
//! kind is the wire-encoded `lookup_type` byte; the `from`/`reply_*`
//! fields come from the supplied exploratory reply path.

use i2pr_proto::{DatabaseLookupMessage, ReplyEncryption};
use thiserror::Error;

use crate::lookup_action::LOOKUP_EXCLUDED_PEER_BUDGET;
use crate::lookup_id::{LookupKind, ReplyPath};
use crate::router_info::RouterHash;

/// Diagnostics describing why a `DatabaseLookup` cannot be built.
#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum DatabaseLookupBuildError {
    /// The reply path was missing. A direct peer link alone is not
    /// equivalent to a complete reply path.
    #[error("database lookup requires an exploratory reply path")]
    ReplyPathMissing,
    /// The excluded peer list exceeded the lookup state-machine
    /// ceiling.
    #[error("excluded peer list {actual} exceeds {maximum}-entry budget")]
    ExcludedPeersTooLarge {
        /// Actual number of excluded peers.
        actual: usize,
        /// Maximum number of excluded peers accepted.
        maximum: usize,
    },
    /// The I2P codec rejected the constructed message.
    #[error("database lookup codec rejected the constructed message: {context}")]
    CodecRejected {
        /// Codec context string.
        context: &'static str,
    },
    /// A direct lookup was requested for a lookup kind that stays
    /// reply-tunnel-only under ADR 0052.
    #[error("direct DatabaseLookup is not permitted for {kind:?}")]
    DirectKindUnsupported {
        /// The refused lookup kind.
        kind: LookupKind,
    },
    /// The direct lookup's target key was empty (all zero).
    #[error("direct DatabaseLookup target key must be non-zero")]
    EmptyTarget,
    /// The direct lookup carried no `from` hash.
    #[error("direct DatabaseLookup requires the router's own hash in `from`")]
    DirectFromMissing,
    /// The direct lookup's `from` named another hash, not the
    /// router's own hash.
    #[error("direct DatabaseLookup `from` must be the router's own hash")]
    DirectFromNotSelf,
    /// The direct lookup set the delivery flag.
    #[error("direct DatabaseLookup must not set delivery_flag")]
    DirectDeliveryFlagSet,
    /// The direct lookup carried a reply tunnel id.
    #[error("direct DatabaseLookup must not carry a reply tunnel id")]
    DirectReplyTunnelForbidden,
    /// The direct lookup carried reply encryption material.
    #[error("direct DatabaseLookup must not carry reply encryption")]
    DirectReplyEncryptionForbidden,
    /// The direct lookup carried a duplicate excluded peer.
    #[error("direct DatabaseLookup excluded peer list must be unique")]
    DuplicateExcludedPeer,
}

/// Build a standards-conformant `DatabaseLookup` for the supplied
/// target and reply path. Excluded peers are deduplicated by the
/// caller; the builder does not mutate them.
pub fn build_databaselookup(
    target: &RouterHash,
    kind: LookupKind,
    reply_path: Option<&ReplyPath>,
    excluded_peers: &[RouterHash],
) -> Result<DatabaseLookupMessage, DatabaseLookupBuildError> {
    if excluded_peers.len() > LOOKUP_EXCLUDED_PEER_BUDGET {
        return Err(DatabaseLookupBuildError::ExcludedPeersTooLarge {
            actual: excluded_peers.len(),
            maximum: LOOKUP_EXCLUDED_PEER_BUDGET,
        });
    }
    let Some(path) = reply_path else {
        return Err(DatabaseLookupBuildError::ReplyPathMissing);
    };
    let delivery_flag = true;
    let reply_tunnel_id = Some(path.tunnel_id());
    let from_hash = path.gateway();
    let message = DatabaseLookupMessage {
        key: i2pr_proto::Hash::from_bytes(*target.as_bytes()),
        from: i2pr_proto::Hash::from_bytes(*from_hash.as_bytes()),
        delivery_flag,
        reply_tunnel_id,
        lookup_type: kind.wire_code(),
        excluded_peers: excluded_peers
            .iter()
            .map(|hash| i2pr_proto::Hash::from_bytes(*hash.as_bytes()))
            .collect(),
        reply_encryption: ReplyEncryption::None,
    };
    // Round-trip through the codec to ensure structural invariants
    // hold before the state machine hands the body to the runtime
    // adapter.
    let body = i2pr_proto::I2npBody::DatabaseLookup(Box::new(DatabaseLookupMessage {
        key: message.key,
        from: message.from,
        delivery_flag: message.delivery_flag,
        reply_tunnel_id: message.reply_tunnel_id,
        lookup_type: message.lookup_type,
        excluded_peers: message.excluded_peers.clone(),
        reply_encryption: match &message.reply_encryption {
            ReplyEncryption::None => ReplyEncryption::None,
            _ => unreachable!("builder only emits None"),
        },
    }));
    body.encode_to_vec(i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
        .map_err(|_| DatabaseLookupBuildError::CodecRejected { context: "encode" })?;
    Ok(message)
}

/// Build a stock-shaped direct `DatabaseLookup` for a lookup that has
/// no inbound exploratory reply path (ADR 0052).
///
/// The message carries `from = self_hash` (the router's own hash),
/// `delivery_flag = false`, `reply_tunnel_id = None`,
/// `ReplyEncryption::None` and no reply tunnel. It has no placeholder
/// gateway, no invented tunnel id and no extra field.
///
/// Only [`LookupKind::RouterInfo`] (wire type `2`) and
/// [`LookupKind::Exploratory`] (wire type `3`) may use direct mode;
/// `LeaseSet2` stays reply-tunnel-only and i2pd's type-2 downgrade of
/// an exploration is refused. The builder validates every field and
/// exact-consumes the body through the standard I2NP codec, so an extra,
/// missing or re-ordered field fails with a typed error.
pub fn build_databaselookup_direct(
    target: &RouterHash,
    kind: LookupKind,
    self_hash: &RouterHash,
    excluded_peers: &[RouterHash],
) -> Result<DatabaseLookupMessage, DatabaseLookupBuildError> {
    if !kind.supports_direct_lookup() {
        return Err(DatabaseLookupBuildError::DirectKindUnsupported { kind });
    }
    let message = DatabaseLookupMessage {
        key: i2pr_proto::Hash::from_bytes(*target.as_bytes()),
        from: i2pr_proto::Hash::from_bytes(*self_hash.as_bytes()),
        delivery_flag: false,
        reply_tunnel_id: None,
        lookup_type: kind.wire_code(),
        excluded_peers: excluded_peers
            .iter()
            .map(|hash| i2pr_proto::Hash::from_bytes(*hash.as_bytes()))
            .collect(),
        reply_encryption: ReplyEncryption::None,
    };
    validate_direct_databaselookup(&message, kind, self_hash)?;
    // Exact consumption: encode the body through the standard I2NP
    // codec, decode it back, and prove every wire field round-trips
    // unchanged. An extra, missing or re-ordered field fails the build
    // with a typed codec error instead of reaching the wire.
    let wrapped = i2pr_proto::I2npMessage::new_standard(
        1,
        i2pr_proto::Date::from_millis(0),
        i2pr_proto::I2npBody::DatabaseLookup(Box::new(message.clone())),
    )
    .map_err(|_| DatabaseLookupBuildError::CodecRejected {
        context: "direct-envelope",
    })?;
    let encoded = wrapped
        .encode_standard_to_vec(i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
        .map_err(|_| DatabaseLookupBuildError::CodecRejected {
            context: "direct-encode",
        })?;
    let decoded =
        i2pr_proto::I2npMessage::decode_standard(&encoded, i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
            .map_err(|_| DatabaseLookupBuildError::CodecRejected {
                context: "direct-decode",
            })?;
    let i2pr_proto::I2npBody::DatabaseLookup(round_tripped) = decoded.body() else {
        return Err(DatabaseLookupBuildError::CodecRejected {
            context: "direct-body",
        });
    };
    if round_tripped.as_ref() != &message {
        return Err(DatabaseLookupBuildError::CodecRejected {
            context: "direct-exact-consumption",
        });
    }
    Ok(message)
}

/// Validate the stock direct wire shape of a `DatabaseLookup`
/// against ADR 0052.
///
/// The validator enforces: `RouterInfo`/`Exploratory` kind only; a
/// non-empty target key; a non-empty `from` equal to `self_hash`;
/// `delivery_flag = false`; no reply tunnel id; `ReplyEncryption::None`;
/// no excluded list above [`LOOKUP_EXCLUDED_PEER_BUDGET`]; and no
/// duplicate excluded peer. Every failure is a typed error.
pub fn validate_direct_databaselookup(
    message: &DatabaseLookupMessage,
    kind: LookupKind,
    self_hash: &RouterHash,
) -> Result<(), DatabaseLookupBuildError> {
    if !kind.supports_direct_lookup() {
        return Err(DatabaseLookupBuildError::DirectKindUnsupported { kind });
    }
    if message.lookup_type != kind.wire_code() {
        return Err(DatabaseLookupBuildError::CodecRejected {
            context: "direct-lookup-type",
        });
    }
    if message.key.as_bytes().iter().all(|byte| *byte == 0) {
        return Err(DatabaseLookupBuildError::EmptyTarget);
    }
    if message.from.as_bytes().iter().all(|byte| *byte == 0) {
        return Err(DatabaseLookupBuildError::DirectFromMissing);
    }
    if message.from.as_bytes() != self_hash.as_bytes() {
        return Err(DatabaseLookupBuildError::DirectFromNotSelf);
    }
    if message.delivery_flag {
        return Err(DatabaseLookupBuildError::DirectDeliveryFlagSet);
    }
    if message.reply_tunnel_id.is_some() {
        return Err(DatabaseLookupBuildError::DirectReplyTunnelForbidden);
    }
    if !matches!(message.reply_encryption, ReplyEncryption::None) {
        return Err(DatabaseLookupBuildError::DirectReplyEncryptionForbidden);
    }
    if message.excluded_peers.len() > LOOKUP_EXCLUDED_PEER_BUDGET {
        return Err(DatabaseLookupBuildError::ExcludedPeersTooLarge {
            actual: message.excluded_peers.len(),
            maximum: LOOKUP_EXCLUDED_PEER_BUDGET,
        });
    }
    for (index, peer) in message.excluded_peers.iter().enumerate() {
        if message.excluded_peers[..index].contains(peer) {
            return Err(DatabaseLookupBuildError::DuplicateExcludedPeer);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_lookups_without_a_reply_path() {
        let target = RouterHash::from_bytes([0x11u8; 32]);
        let error = build_databaselookup(&target, LookupKind::RouterInfo, None, &[]).unwrap_err();
        assert_eq!(error, DatabaseLookupBuildError::ReplyPathMissing);
    }

    #[test]
    fn rejects_oversized_excluded_peer_list() {
        let target = RouterHash::from_bytes([0x22u8; 32]);
        let gateway = RouterHash::from_bytes([0x33u8; 32]);
        let path = ReplyPath::new(gateway, 1).expect("path");
        let excluded = vec![RouterHash::from_bytes([0x77u8; 32]); LOOKUP_EXCLUDED_PEER_BUDGET + 1];
        let error = build_databaselookup(&target, LookupKind::RouterInfo, Some(&path), &excluded)
            .unwrap_err();
        assert!(matches!(
            error,
            DatabaseLookupBuildError::ExcludedPeersTooLarge { .. }
        ));
    }

    #[test]
    fn builds_databaselookup_with_routerinfo_kind() {
        let target = RouterHash::from_bytes([0x44u8; 32]);
        let gateway = RouterHash::from_bytes([0x55u8; 32]);
        let path = ReplyPath::new(gateway, 7).expect("path");
        let excluded = vec![RouterHash::from_bytes([0x66u8; 32])];
        let lookup = build_databaselookup(&target, LookupKind::RouterInfo, Some(&path), &excluded)
            .expect("lookup");
        assert_eq!(lookup.lookup_type, 2);
        assert_eq!(lookup.key, i2pr_proto::Hash::from_bytes(*target.as_bytes()));
        assert_eq!(
            lookup.from,
            i2pr_proto::Hash::from_bytes(*gateway.as_bytes())
        );
        assert!(lookup.delivery_flag);
        assert_eq!(lookup.reply_tunnel_id, Some(7));
        assert_eq!(lookup.excluded_peers.len(), 1);
        assert_eq!(lookup.reply_encryption, ReplyEncryption::None);
    }

    #[test]
    fn built_lookup_round_trips_through_i2np_codec() {
        let target = RouterHash::from_bytes([0x77u8; 32]);
        let gateway = RouterHash::from_bytes([0x88u8; 32]);
        let path = ReplyPath::new(gateway, 42).expect("path");
        let lookup = build_databaselookup(&target, LookupKind::RouterInfo, Some(&path), &[])
            .expect("lookup");
        let body = i2pr_proto::I2npBody::DatabaseLookup(Box::new(DatabaseLookupMessage {
            key: lookup.key,
            from: lookup.from,
            delivery_flag: lookup.delivery_flag,
            reply_tunnel_id: lookup.reply_tunnel_id,
            lookup_type: lookup.lookup_type,
            excluded_peers: lookup.excluded_peers.clone(),
            reply_encryption: ReplyEncryption::None,
        }));
        let encoded = body
            .encode_to_vec(i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
            .expect("encode");
        let message = i2pr_proto::I2npMessage::new_standard(
            1,
            i2pr_proto::Date::from_millis(0),
            i2pr_proto::I2npBody::DatabaseLookup(Box::new(DatabaseLookupMessage {
                key: lookup.key,
                from: lookup.from,
                delivery_flag: lookup.delivery_flag,
                reply_tunnel_id: lookup.reply_tunnel_id,
                lookup_type: lookup.lookup_type,
                excluded_peers: lookup.excluded_peers.clone(),
                reply_encryption: ReplyEncryption::None,
            })),
        )
        .expect("message");
        let encoded_with_header = message
            .encode_standard_to_vec(i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
            .expect("encode-with-header");
        assert!(!encoded_with_header.is_empty());
        let decoded = i2pr_proto::I2npMessage::decode_standard(
            &encoded_with_header,
            i2pr_proto::MAX_I2NP_PAYLOAD_SIZE,
        )
        .expect("decode");
        let i2pr_proto::I2npBody::DatabaseLookup(round_tripped) = decoded.body() else {
            panic!("unexpected body variant");
        };
        assert_eq!(round_tripped.lookup_type, lookup.lookup_type);
        assert_eq!(round_tripped.key, lookup.key);
        assert_eq!(round_tripped.from, lookup.from);
        assert_eq!(round_tripped.reply_tunnel_id, lookup.reply_tunnel_id);
        let _ = encoded;
    }

    fn direct_peer(index: u16) -> RouterHash {
        let mut bytes = [0u8; 32];
        bytes[0] = 0xD0;
        bytes[1] = (index >> 8) as u8;
        bytes[2] = index as u8;
        RouterHash::from_bytes(bytes)
    }

    #[test]
    fn direct_builder_emits_stock_shape_for_both_supported_kinds() {
        let self_hash = RouterHash::from_bytes([0xA1u8; 32]);
        let target = RouterHash::from_bytes([0xB2u8; 32]);
        let excluded = vec![direct_peer(1), direct_peer(2)];
        for (kind, wire) in [
            (LookupKind::RouterInfo, 2u8),
            (LookupKind::Exploratory, 3u8),
        ] {
            let lookup = build_databaselookup_direct(&target, kind, &self_hash, &excluded)
                .expect("direct lookup");
            assert_eq!(lookup.lookup_type, wire);
            assert_eq!(lookup.key, i2pr_proto::Hash::from_bytes(*target.as_bytes()));
            assert_eq!(
                lookup.from,
                i2pr_proto::Hash::from_bytes(*self_hash.as_bytes())
            );
            assert!(!lookup.delivery_flag);
            assert_eq!(lookup.reply_tunnel_id, None);
            assert_eq!(lookup.reply_encryption, ReplyEncryption::None);
            assert_eq!(lookup.excluded_peers.len(), 2);
        }
    }

    #[test]
    fn direct_builder_rejects_leaseset2_kind() {
        let self_hash = RouterHash::from_bytes([0xA2u8; 32]);
        let target = RouterHash::from_bytes([0xB3u8; 32]);
        let error = build_databaselookup_direct(&target, LookupKind::LeaseSet2, &self_hash, &[])
            .unwrap_err();
        assert_eq!(
            error,
            DatabaseLookupBuildError::DirectKindUnsupported {
                kind: LookupKind::LeaseSet2
            }
        );
    }

    #[test]
    fn direct_builder_rejects_missing_self_and_empty_target() {
        let self_hash = RouterHash::from_bytes([0xA3u8; 32]);
        let target = RouterHash::from_bytes([0xB4u8; 32]);
        let zero = RouterHash::from_bytes([0u8; 32]);
        assert_eq!(
            build_databaselookup_direct(&target, LookupKind::RouterInfo, &zero, &[]).unwrap_err(),
            DatabaseLookupBuildError::DirectFromMissing
        );
        assert_eq!(
            build_databaselookup_direct(&zero, LookupKind::RouterInfo, &self_hash, &[])
                .unwrap_err(),
            DatabaseLookupBuildError::EmptyTarget
        );
    }

    #[test]
    fn direct_builder_accepts_exact_budget_and_refuses_capacity_plus_one() {
        let self_hash = RouterHash::from_bytes([0xA4u8; 32]);
        let target = RouterHash::from_bytes([0xB5u8; 32]);
        let exact: Vec<RouterHash> = (0..LOOKUP_EXCLUDED_PEER_BUDGET as u16)
            .map(direct_peer)
            .collect();
        assert_eq!(exact.len(), 256);
        let lookup =
            build_databaselookup_direct(&target, LookupKind::RouterInfo, &self_hash, &exact)
                .expect("exact capacity is allowed");
        assert_eq!(lookup.excluded_peers.len(), 256);
        let over: Vec<RouterHash> = (0..=LOOKUP_EXCLUDED_PEER_BUDGET as u16)
            .map(direct_peer)
            .collect();
        assert_eq!(over.len(), 257);
        let error = build_databaselookup_direct(&target, LookupKind::RouterInfo, &self_hash, &over)
            .unwrap_err();
        assert_eq!(
            error,
            DatabaseLookupBuildError::ExcludedPeersTooLarge {
                actual: 257,
                maximum: LOOKUP_EXCLUDED_PEER_BUDGET
            }
        );
    }

    #[test]
    fn direct_builder_rejects_duplicate_excluded_peer() {
        let self_hash = RouterHash::from_bytes([0xA5u8; 32]);
        let target = RouterHash::from_bytes([0xB6u8; 32]);
        let excluded = vec![direct_peer(7), direct_peer(7)];
        let error =
            build_databaselookup_direct(&target, LookupKind::Exploratory, &self_hash, &excluded)
                .unwrap_err();
        assert_eq!(error, DatabaseLookupBuildError::DuplicateExcludedPeer);
    }

    #[test]
    fn direct_validator_rejects_non_stock_fields() {
        let self_hash = RouterHash::from_bytes([0xA6u8; 32]);
        let other = RouterHash::from_bytes([0xA7u8; 32]);
        let target = RouterHash::from_bytes([0xB7u8; 32]);
        let stock = build_databaselookup_direct(&target, LookupKind::RouterInfo, &self_hash, &[])
            .expect("stock direct lookup");
        assert_eq!(
            validate_direct_databaselookup(&stock, LookupKind::RouterInfo, &self_hash),
            Ok(())
        );
        let mut wrong_from = stock.clone();
        wrong_from.from = i2pr_proto::Hash::from_bytes(*other.as_bytes());
        assert_eq!(
            validate_direct_databaselookup(&wrong_from, LookupKind::RouterInfo, &self_hash),
            Err(DatabaseLookupBuildError::DirectFromNotSelf)
        );
        let mut flagged = stock.clone();
        flagged.delivery_flag = true;
        assert_eq!(
            validate_direct_databaselookup(&flagged, LookupKind::RouterInfo, &self_hash),
            Err(DatabaseLookupBuildError::DirectDeliveryFlagSet)
        );
        let mut tunneled = stock.clone();
        tunneled.reply_tunnel_id = Some(7);
        assert_eq!(
            validate_direct_databaselookup(&tunneled, LookupKind::RouterInfo, &self_hash),
            Err(DatabaseLookupBuildError::DirectReplyTunnelForbidden)
        );
        let mut encrypted = stock.clone();
        encrypted.reply_encryption = ReplyEncryption::ElGamal {
            reply_key: i2pr_proto::ReplySecret::from_bytes([0x11u8; 32]),
            reply_tags: Vec::new(),
        };
        assert_eq!(
            validate_direct_databaselookup(&encrypted, LookupKind::RouterInfo, &self_hash),
            Err(DatabaseLookupBuildError::DirectReplyEncryptionForbidden)
        );
        assert_eq!(
            validate_direct_databaselookup(&stock, LookupKind::LeaseSet2, &self_hash),
            Err(DatabaseLookupBuildError::DirectKindUnsupported {
                kind: LookupKind::LeaseSet2
            })
        );
    }
}
