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
        if record_has_direct_ssu2(record) {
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

/// Whether the record carries a direct SSU2 endpoint the pool can dial.
///
/// An NTCP2 address, an introducer-only address, and a record the transport
/// parser rejects are not direct. The NTCP2 dial loop uses this to recognise
/// a peer the SSU2 pool will not dial.
pub fn record_has_direct_ssu2(record: &i2pr_netdb::ValidatedRouterInfo) -> bool {
    record.router_info().addresses().iter().any(|address| {
        let Ok(parsed) = i2pr_runtime::Ssu2RouterAddress::parse(address) else {
            return false;
        };
        parsed.endpoint().is_some() && parsed.intro_key().is_some()
    })
}

/// Why a peer was not admitted as a public NTCP2 dial target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ntcp2DialSkipReason {
    /// `transport.ntcp2.public_dial` is false.
    DialNotGranted,
    /// No transport-parsable NTCP2 address carries a direct endpoint.
    NoNtcp2Address,
    /// Every parsed NTCP2 endpoint names a non-globally-routable host.
    HostNotGloballyRoutable,
    /// `router.version` is unknown, uncomparable, or below the DSM floor.
    RouterVersionBelowFloor,
    /// `netId` is present and not production network `2`.
    NetIdNotProduction,
}

/// Counts for each distinct NTCP2 public-dial skip reason.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Ntcp2DialSkipCounts {
    pub skipped_dial_not_granted: u64,
    pub skipped_no_ntcp2: u64,
    pub skipped_host_not_globally_routable: u64,
    pub skipped_router_version_below_floor: u64,
    pub skipped_net_id_not_production: u64,
}

impl Ntcp2DialSkipCounts {
    fn record(&mut self, reason: Ntcp2DialSkipReason) {
        match reason {
            Ntcp2DialSkipReason::DialNotGranted => {
                self.skipped_dial_not_granted = self.skipped_dial_not_granted.saturating_add(1);
            }
            Ntcp2DialSkipReason::NoNtcp2Address => {
                self.skipped_no_ntcp2 = self.skipped_no_ntcp2.saturating_add(1);
            }
            Ntcp2DialSkipReason::HostNotGloballyRoutable => {
                self.skipped_host_not_globally_routable =
                    self.skipped_host_not_globally_routable.saturating_add(1);
            }
            Ntcp2DialSkipReason::RouterVersionBelowFloor => {
                self.skipped_router_version_below_floor =
                    self.skipped_router_version_below_floor.saturating_add(1);
            }
            Ntcp2DialSkipReason::NetIdNotProduction => {
                self.skipped_net_id_not_production =
                    self.skipped_net_id_not_production.saturating_add(1);
            }
        }
    }
}

/// Hash targets this router will dial over public NTCP2 when the grant is set.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ntcp2DialAdmission {
    pub targets: Vec<RouterHash>,
    pub skips: Ntcp2DialSkipCounts,
}

/// Whether one validated record is a public NTCP2 dial candidate.
pub fn admit_ntcp2_dial_target(
    record: &i2pr_netdb::ValidatedRouterInfo,
    public_dial: bool,
) -> Result<(), Ntcp2DialSkipReason> {
    if !public_dial {
        return Err(Ntcp2DialSkipReason::DialNotGranted);
    }
    if record
        .router_info()
        .options()
        .get("netId")
        .is_some_and(|net_id| net_id != "2")
    {
        return Err(Ntcp2DialSkipReason::NetIdNotProduction);
    }
    let published = i2pr_netdb::published_version_of(record);
    if i2pr_netdb::dsm_target_eligibility(published) != i2pr_proto::VersionEligibility::Eligible {
        return Err(Ntcp2DialSkipReason::RouterVersionBelowFloor);
    }
    let mut saw_non_routable_host = false;
    for address in record.router_info().addresses() {
        let Ok(parsed) = i2pr_runtime::Ntcp2RouterAddress::parse(address) else {
            continue;
        };
        let Some(host) = parsed.host() else {
            continue;
        };
        if i2pr_runtime::is_globally_routable_unicast(host) {
            return Ok(());
        }
        saw_non_routable_host = true;
    }
    if saw_non_routable_host {
        return Err(Ntcp2DialSkipReason::HostNotGloballyRoutable);
    }
    Err(Ntcp2DialSkipReason::NoNtcp2Address)
}

/// Drops targets this router cannot dial over public NTCP2.
pub fn admit_ntcp2_dial_targets(
    store: &RouterInfoStore,
    targets: &[RouterHash],
    public_dial: bool,
) -> Ntcp2DialAdmission {
    let mut admitted = Vec::with_capacity(targets.len());
    let mut skips = Ntcp2DialSkipCounts::default();
    if !public_dial {
        return Ntcp2DialAdmission {
            targets: admitted,
            skips,
        };
    }
    for hash in targets {
        let Some(record) = store.get(hash) else {
            continue;
        };
        match admit_ntcp2_dial_target(&record, true) {
            Ok(()) => admitted.push(*hash),
            Err(reason) => skips.record(reason),
        }
    }
    Ntcp2DialAdmission {
        targets: admitted,
        skips,
    }
}

/// Filters a revalidated peer snapshot for public NTCP2 dial selection.
pub fn filter_ntcp2_public_dial_peers(
    peers: Vec<i2pr_netdb::ValidatedRouterInfo>,
    public_dial: bool,
) -> (Vec<i2pr_netdb::ValidatedRouterInfo>, Ntcp2DialSkipCounts) {
    if !public_dial {
        return (peers, Ntcp2DialSkipCounts::default());
    }
    let mut admitted = Vec::with_capacity(peers.len());
    let mut skips = Ntcp2DialSkipCounts::default();
    for peer in peers {
        match admit_ntcp2_dial_target(&peer, true) {
            Ok(()) => admitted.push(peer),
            Err(reason) => skips.record(reason),
        }
    }
    (admitted, skips)
}
