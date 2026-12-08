//! SSU2 admission for peers a version gate has already accepted.
//!
//! The version gate answers "is this peer new enough to receive a
//! DatabaseStore". It does not answer "can this router dial it". Production
//! sessions are SSU2-only, so a floodfill that publishes only NTCP2 is a
//! counted skip and not a dial or publication target. A record that names a
//! `netId` other than production network 2 is not a candidate either. A
//! record that omits `netId` is left to the version gate: private-lab
//! fixtures predate the option, and this filter does not invent a rejection
//! for them.
//!
//! A dialable address is one the transport parser accepts and that carries
//! a direct endpoint. A published direct address carries the peer-test and
//! introducer letters, may omit `mtu`, and may carry `pq`. The netdb
//! publication rule is a different question: it decides what this router
//! may sign about itself, and it is not applied here.

use i2pr_netdb::{RouterHash, RouterInfoStore};

/// The version-gated targets this router will actually dial over SSU2.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ssu2DialAdmission {
    /// Targets that carry a qualified SSU2 address, in the selection's order.
    pub targets: Vec<RouterHash>,
    /// Floodfill advertisers, and any other selected peer, with no qualified
    /// SSU2 address. Distinct from a profile refusal at dial time.
    pub skipped_no_ssu2: u64,
}

/// Drops targets this router cannot dial over SSU2.
///
/// A target whose `netId` is present and not `"2"` is omitted and is not a
/// skip: it is not a production-network candidate. A remaining target whose
/// addresses the transport parser cannot turn into a direct endpoint is
/// counted in `skipped_no_ssu2`. An introducer-only address has no endpoint
/// and is a skip. The profile that may dial the resulting literal is applied
/// later, at the dial.
pub fn admit_ssu2_dial_targets(
    store: &RouterInfoStore,
    targets: &[RouterHash],
) -> Ssu2DialAdmission {
    let mut admitted = Vec::with_capacity(targets.len());
    let mut skipped_no_ssu2 = 0u64;
    for hash in targets {
        let Some(record) = store.get(hash) else {
            continue;
        };
        if record
            .router_info()
            .options()
            .get("netId")
            .is_some_and(|net_id| net_id != "2")
        {
            continue;
        }
        let dialable = record.router_info().addresses().iter().any(|address| {
            let Ok(parsed) = i2pr_runtime::Ssu2RouterAddress::parse(address) else {
                return false;
            };
            parsed.endpoint().is_some() && parsed.intro_key().is_some()
        });
        if dialable {
            admitted.push(*hash);
        } else {
            skipped_no_ssu2 = skipped_no_ssu2.saturating_add(1);
        }
    }
    Ssu2DialAdmission {
        targets: admitted,
        skipped_no_ssu2,
    }
}
