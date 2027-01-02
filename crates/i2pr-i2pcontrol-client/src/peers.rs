//! Selected NetDB hash views and truthful active-statistics coverage.
use std::collections::BTreeSet;

use i2pr_i2pcontrol::MAX_LIST_ITEMS;
use serde_json::Value;

use crate::{
    Client, ReadIntent, ReadReply, RouterField,
    read::{ReadResult, ReadStep, TypedRead},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerSet {
    Known,
    Active,
}

/// Canonical I2P Base64 router hash. No Debug: a local router's known
/// and connected peer sets should not be logged or exposed by default.
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct PeerHash(String);

impl PeerHash {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn parse(text: &str) -> Option<Self> {
        // 32 bytes encode to 43 I2P Base64 characters plus one optional pad.
        // Only the high four bits of the final sextet carry data.
        let core = text.strip_suffix('=').unwrap_or(text);
        if core.len() != 43
            || !core
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'~'))
            || !b"AEIMQUYcgkosw048".contains(core.as_bytes().last()?)
        {
            return None;
        }
        Some(Self(format!("{core}=")))
    }
}

pub type PeerHashesResult = ReadResult<Vec<PeerHash>>;
pub type PeerHashesRead<'a> = TypedRead<'a, Vec<PeerHash>, PeerSet>;
pub type PeerHashesStep<'a> = ReadStep<'a, Vec<PeerHash>, PeerSet>;

/// Only an explicit empty active-statistics list has a qualified projection
/// today. Populated rows are not interpreted or exposed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerStats {
    Empty,
}

pub type PeerStatsResult = ReadResult<PeerStats>;
pub type PeerStatsRead<'a> = TypedRead<'a, PeerStats, ()>;
pub type PeerStatsStep<'a> = ReadStep<'a, PeerStats, ()>;

fn selector(set: PeerSet) -> RouterField {
    match set {
        PeerSet::Known => RouterField::KnownPeerHashes,
        PeerSet::Active => RouterField::ActivePeerHashes,
    }
}

// Source-bound exact owner gaps: current field must match; no broad error
// substring matching or retry for unsupported peers.
pub(crate) fn owner_gap(field: RouterField) -> Option<&'static str> {
    Some(match field {
        RouterField::KnownPeers | RouterField::KnownPeerHashes => {
            "netdb.known_peers not available (Plan 295: i2pr-netdb unpublished)"
        }
        RouterField::ActivePeers | RouterField::ActivePeerHashes => {
            "netdb.active_peers not available (Plan 295: i2pr-netdb unpublished)"
        }
        RouterField::ActivePeerStats => {
            "i2p.router.netdb.activepeers.stats not available (Plan 322: serialized RouterInfo snapshot for known peers unpublished)"
        }
        _ => return None,
    })
}

fn hashes(set: PeerSet, reply: ReadReply) -> PeerHashesResult {
    let mut map = reply.into_result();
    let Some(Value::Array(rows)) = map.remove(selector(set).key()) else {
        return ReadResult::Unknown;
    };
    if rows.len() > MAX_LIST_ITEMS {
        return ReadResult::Unknown;
    }
    let mut seen = BTreeSet::new();
    for row in &rows {
        let Some(hash) = row.as_str().and_then(PeerHash::parse) else {
            return ReadResult::Unknown;
        };
        if !seen.insert(hash) {
            return ReadResult::Unknown;
        }
    }
    ReadResult::Returned(seen.into_iter().collect())
}

fn stats(_: (), reply: ReadReply) -> PeerStatsResult {
    let mut map = reply.into_result();
    match map.remove(RouterField::ActivePeerStats.key()) {
        Some(Value::Array(rows)) if rows.is_empty() => ReadResult::Returned(PeerStats::Empty),
        Some(Value::Array(_)) => ReadResult::Unsupported,
        _ => ReadResult::Unknown,
    }
}

impl Client {
    /// Reads one attested hash list without requesting serialized RouterInfo.
    pub fn read_peer_hashes(&mut self, set: PeerSet) -> PeerHashesStep<'_> {
        self.read_typed(ReadIntent::RouterInfo(selector(set)), set, hashes)
    }

    /// Requests active-peer statistics coverage. Nonempty rows require a
    /// future typed, qualified projection rather than an inferred statistic.
    pub fn read_active_peer_stats(&mut self) -> PeerStatsStep<'_> {
        self.read_typed(
            ReadIntent::RouterInfo(RouterField::ActivePeerStats),
            (),
            stats,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EndpointIntent;
    use serde_json::json;
    use zeroize::Zeroizing;

    #[test]
    fn peer_hash_lists_reject_partial_and_stats_distinguish_empty_from_unsupported() {
        let mut client = Client::new(
            EndpointIntent::http_loopback("127.0.0.1", 7650, "/").unwrap(),
            Zeroizing::new("fixture-password".into()),
        )
        .unwrap();
        let complete = |id, result| {
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"result":result})).unwrap()
        };
        let PeerHashesStep::Send(auth) = client.read_peer_hashes(PeerSet::Known) else {
            panic!()
        };
        let id = auth.request().id();
        let PeerHashesStep::Send(read) =
            auth.complete(&complete(id, json!({"API":1,"Token":"fixture-token"})))
        else {
            panic!()
        };
        let id = read.request().id();
        assert!(
            matches!(read.complete(&complete(id,json!({"i2p.router.netdb.peers.list":[]}))),PeerHashesStep::Returned(ReadResult::Returned(rows)) if rows.is_empty())
        );
        let hash = format!("{}=", "A".repeat(43));
        let unpadded = "A".repeat(43);
        for (rows, valid) in [
            (json!([hash.clone()]), true),
            (json!([hash.clone(), unpadded]), false),
            (json!([format!("{}B=", "A".repeat(42))]), false),
        ] {
            let PeerHashesStep::Send(read) = client.read_peer_hashes(PeerSet::Active) else {
                panic!()
            };
            let id = read.request().id();
            let result = read.complete(&complete(
                id,
                json!({"i2p.router.netdb.activepeers.list":rows}),
            ));
            if valid {
                assert!(
                    matches!(result, PeerHashesStep::Returned(ReadResult::Returned(rows)) if rows.len()==1&&rows[0].as_str()==hash)
                );
            } else {
                assert!(matches!(
                    result,
                    PeerHashesStep::Returned(ReadResult::Unknown)
                ));
            }
        }
        for (rows, empty) in [(json!([]), true), (json!([{"unknown":42}]), false)] {
            let PeerStatsStep::Send(read) = client.read_active_peer_stats() else {
                panic!()
            };
            let id = read.request().id();
            let result = read.complete(&complete(
                id,
                json!({"i2p.router.netdb.activepeers.stats":rows}),
            ));
            if empty {
                assert!(matches!(
                    result,
                    PeerStatsStep::Returned(ReadResult::Returned(PeerStats::Empty))
                ));
            } else {
                assert!(matches!(
                    result,
                    PeerStatsStep::Returned(ReadResult::Unsupported)
                ));
            }
        }
        let PeerHashesStep::Send(read) = client.read_peer_hashes(PeerSet::Active) else {
            panic!()
        };
        let id = read.request().id();
        let error = |message| {
            serde_json::to_vec(
                &json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":message}}),
            )
            .unwrap()
        };
        assert!(matches!(
            read.complete(&error(owner_gap(RouterField::ActivePeerHashes).unwrap())),
            PeerHashesStep::Returned(ReadResult::Unavailable)
        ));
    }
}
