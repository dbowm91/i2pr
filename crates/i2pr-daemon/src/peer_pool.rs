//! The bounded outbound peer-session pool.
//!
//! ## The gap
//!
//! The router dials per need and holds no session between needs. The
//! publication's period is `39 * 60` seconds
//! (`crates/i2pr-daemon/src/router_info_publication.rs:72`) and a session's
//! idle timeout is `300_000` milliseconds
//! (`crates/i2pr-daemon/src/config.rs:1475`), so a session established by one
//! publication is always gone before the next and the publication's
//! ordinary path is the handshake path.
//!
//! ## What this module owns
//!
//! One bounded decision: **which peers the router wants to hold a session
//! to**, and **which of them need a dial right now**.
//!
//! - The population is the router's **own** version-gated floodfill
//!   selection -- the same `select_version_gated_floodfills` the
//!   publication uses
//!   (`crates/i2pr-daemon/src/router_info_publication.rs:544`) -- so the
//!   pool never names a peer the version floor would refuse.
//! - The population is bounded by [`MAX_POOLED_PEERS`].
//! - At most [`MAX_DIALS_PER_PERIOD`] dials are planned per period.
//! - A peer that already holds a session is never dialled again.
//! - A peer whose session lapsed is planned again, and the lapse is
//!   counted.
//! - Every refusal is counted by reason. Nothing is skipped silently.
//!
//! ## What this module does not own
//!
//! The owner holds **no** session, **no** socket, **no** task and **no**
//! timer. The transport owns the sessions; the daemon's composition owns
//! the task that awaits the dials, exactly as the router's own
//! publication has its own task. The owner itself is runtime-neutral and
//! takes its clock from its caller.
//!
//! ## The peer profile
//!
//! The pool touches **no** peer-profile store. A dial outcome is this
//! router's condition as often as the peer's, and the pool cannot tell
//! them apart, so the pool counts its outcomes in its own counters and
//! nowhere else. A local condition must never be written into a peer's
//! profile.

use std::collections::{BTreeMap, BTreeSet};

use i2pr_netdb::{LookupPolicy, RouterHash, RouterInfoStore, select_version_gated_floodfills};

/// The pool's ceiling: one publication cycle's worth of peers.
///
/// A publication cycle names fifteen floodfills
/// (`PUBLICATION_CYCLE_TARGETS`,
/// `crates/i2pr-daemon/src/router_info_publication.rs:116`), so a pool of
/// fifteen serves **every** batch of a cycle from an established session
/// and the cycle's next round finds the same fifteen still held. A
/// smaller pool would leave the later batches of every cycle on the
/// handshake path, which is the defect this module removes.
///
/// The ceiling is well under the runtime's own active-session ceiling of
/// sixty-four (`crates/i2pr-daemon/src/config.rs:1447`).
pub const MAX_POOLED_PEERS: usize = crate::router_info_publication::PUBLICATION_CYCLE_TARGETS;

/// The pool's cadence, in milliseconds.
///
/// The pool reads its population and plans its dials on this cadence. The
/// period is well under the transport's keepalive interval, so a pooled
/// session that lapses is replaced promptly.
pub const POOL_PERIOD_MS: u64 = 30_000;

/// The pool's per-period dial budget.
///
/// The pool never starts more than this many dials in one period, so a
/// population that is entirely unreachable cannot turn the pool into a
/// handshake storm.
pub const MAX_DIALS_PER_PERIOD: usize = 2;

/// Maximum retained lifetime admission identities (128 KiB of raw hashes).
/// The count freezes as a lower bound on the first new admission beyond it.
pub const MAX_ADMITTED_HISTORY: usize = 4096;

/// The pool's selection policy.
///
/// The pool reads the **default** policy -- the same one the
/// publication's owner holds
/// (`crates/i2pr-daemon/src/router_info_publication.rs:694`) -- so the two
/// selections agree about the candidate ceiling, the version floor and
/// the deadlines, and there is no second policy to disagree with.
///
/// The version-gated selection returns every **eligible** candidate among
/// the ones it considered, so the pool's own ceiling
/// ([`MAX_POOLED_PEERS`]) is the binding one, and a candidate beyond it
/// is **refused** and counted rather than silently dropped.
fn pool_policy() -> LookupPolicy {
    LookupPolicy::default()
}

/// The outcome of one pool dial.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerPoolDialOutcome {
    /// The session was established.
    Established,
    /// The transport refused the dial.
    Refused,
    /// The dial failed.
    Failed,
    /// The dial was cancelled before it finished.
    Cancelled,
}

/// One peer's state inside the pool.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PeerPoolPeerState {
    /// The number of dial attempts made during this peer's tracked tenure.
    pub attempts: u32,
    /// Whether a dial is in flight for this peer.
    pub dialing: bool,
    /// Whether the peer held a session when the pool last saw it.
    pub had_session: bool,
    /// Whether a failed dial is waiting until other candidates are offered.
    pub deferred: bool,
    /// Whether this peer was admitted during its tracked tenure or is
    /// known in the bounded lifetime admission history.
    pub admitted: bool,
}

/// The pool's counters.
///
/// Every refusal has its own reason, so a peer the pool could not reach
/// is distinguishable from a peer the pool never tried.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PeerPoolCounters {
    /// The number of times the pool read its population.
    pub population_reads: u64,
    /// The number of candidates the version gate examined.
    pub candidates_examined: u64,
    /// The number of candidates the version gate refused.
    pub candidates_refused: u64,
    /// The number of candidates the pool's ceiling refused.
    pub ceiling_refused: u64,
    /// The number of distinct peers the pool admitted to its population.
    ///
    /// A peer is admitted when the pool holds a session with it, whether
    /// the pool dialled it or found the session already there. A peer is
    /// counted once until the bounded history saturates. Subsequently this
    /// value is a frozen lower bound, never an estimate or episode count.
    pub peers_admitted: u64,
    /// True after an untracked distinct admission exceeds the history cap.
    pub admission_history_saturated: bool,
    /// The number of peers that already held a session.
    pub sessions_reused: u64,
    /// The number of tracked peers whose session lapsed and were planned again.
    pub sessions_lapsed: u64,
    /// The number of peers refused because a dial was already in flight.
    pub dial_in_flight: u64,
    /// The number of peers refused by the pool's per-period dial budget.
    pub budget_refused: u64,
    /// The number of dials the pool started.
    pub dials_started: u64,
    /// The number of dials that established a session.
    pub dials_established: u64,
    /// The number of dials the transport refused.
    pub dials_refused: u64,
    /// The number of dials that failed.
    pub dials_failed: u64,
    /// Failed dials skipped so another admitted candidate is offered first.
    pub dials_deferred: u64,
    /// The number of dials that were cancelled.
    pub dials_cancelled: u64,
    /// The number of peers the selection named that were no longer
    /// in the store when the dial was resolved.
    pub peers_absent: u64,
    /// Selected peers with no qualified SSU2 address.
    ///
    /// Distinct from a profile refusal (`ControlledProfile`): the peer was
    /// not dialled, so the transport's scope never saw it.
    pub skipped_no_ssu2: u64,
}

impl PeerPoolCounters {
    /// The counts keyed by their stable reason labels.
    pub fn counts_by_reason(&self) -> BTreeMap<&'static str, u64> {
        let mut counts = BTreeMap::new();
        counts.insert("population-reads", self.population_reads);
        counts.insert("candidates-examined", self.candidates_examined);
        counts.insert("candidates-refused", self.candidates_refused);
        counts.insert("ceiling-refused", self.ceiling_refused);
        counts.insert("peers-admitted", self.peers_admitted);
        counts.insert(
            "admission-history-saturated",
            u64::from(self.admission_history_saturated),
        );
        counts.insert("sessions-reused", self.sessions_reused);
        counts.insert("sessions-lapsed", self.sessions_lapsed);
        counts.insert("dial-in-flight", self.dial_in_flight);
        counts.insert("budget-refused", self.budget_refused);
        counts.insert("dials-started", self.dials_started);
        counts.insert("dials-established", self.dials_established);
        counts.insert("dials-refused", self.dials_refused);
        counts.insert("dials-failed", self.dials_failed);
        counts.insert("dials-deferred", self.dials_deferred);
        counts.insert("dials-cancelled", self.dials_cancelled);
        counts.insert("peers-absent", self.peers_absent);
        counts.insert("skipped-no-ssu2", self.skipped_no_ssu2);
        counts
    }
}

/// The bounded outbound peer-session pool.
///
/// The owner is runtime-neutral: it owns no session, no socket, no task
/// and no timer, and it reads its clock from its caller.
pub struct PeerPoolOwner {
    enabled: bool,
    policy: LookupPolicy,
    /// Current selected population plus outstanding dial ownership.
    peers: BTreeMap<RouterHash, PeerPoolPeerState>,
    admitted_history: BTreeSet<RouterHash>,
    counters: PeerPoolCounters,
}

impl PeerPoolOwner {
    /// Constructs the pool.
    ///
    /// `enabled` is the operator's explicit opt-in. A pool that is not
    /// enabled plans nothing and reads nothing.
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            policy: pool_policy(),
            peers: BTreeMap::new(),
            admitted_history: BTreeSet::new(),
            counters: PeerPoolCounters::default(),
        }
    }

    /// Returns whether the pool is enabled.
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    /// Returns the pool's counters.
    pub const fn counters(&self) -> &PeerPoolCounters {
        &self.counters
    }

    /// Returns tracked peers in router-hash order, not transport sessions.
    /// A peer leaving the selection retains state only for an outstanding dial.
    pub fn peers(&self) -> Vec<RouterHash> {
        self.peers.keys().copied().collect()
    }

    /// Returns current tracked state, not lifetime history.
    pub fn peer_state(&self, peer: &RouterHash) -> Option<PeerPoolPeerState> {
        self.peers.get(peer).copied()
    }

    /// Reads the population and plans the dials that are due.
    ///
    /// `established` is the set of peers holding at least one live
    /// session, read from the runtime. A peer that holds one is never
    /// dialled again; a peer whose session lapsed is planned again.
    ///
    /// The returned peers are the ones to dial, in the selection's own
    /// order, and never more than [`MAX_DIALS_PER_PERIOD`] of them. Across
    /// overlapping calls, at most [`MAX_POOLED_PEERS`] dials remain outstanding. A peer
    /// that is planned is marked as dialling, so a second plan in the same
    /// period never starts a second dial for it.
    pub fn plan(
        &mut self,
        store: &RouterInfoStore,
        local_hash: &RouterHash,
        established: &[i2pr_proto::Hash],
    ) -> Vec<RouterHash> {
        if !self.enabled {
            return Vec::new();
        }
        self.counters.population_reads = self.counters.population_reads.saturating_add(1);
        // Prefer transport-admitted floodfills. A version-eligible
        // floodfill without a direct SSU2 endpoint cannot serve this pool.
        let mut selection =
            select_version_gated_floodfills(store, local_hash, &[*local_hash], &self.policy);
        let mut admission =
            crate::ssu2_admission::admit_ssu2_dial_targets(store, selection.targets());
        if admission.targets.is_empty() {
            let mut excluded = vec![*local_hash];
            if !selection.targets().is_empty() {
                // Every selected floodfill was refused by transport admission.
                // Count this pass and do not consider those same hashes twice.
                excluded.extend_from_slice(selection.targets());
                self.counters.skipped_no_ssu2 = self
                    .counters
                    .skipped_no_ssu2
                    .saturating_add(admission.skipped_no_ssu2);
                self.counters.candidates_examined = self
                    .counters
                    .candidates_examined
                    .saturating_add(u64::from(selection.examined()));
                self.counters.candidates_refused = self
                    .counters
                    .candidates_refused
                    .saturating_add(u64::from(selection.refusals().total()));
            }
            selection =
                i2pr_netdb::select_version_gated_peers(store, local_hash, &excluded, &self.policy);
            admission = crate::ssu2_admission::admit_ssu2_dial_targets(store, selection.targets());
        }
        self.counters.skipped_no_ssu2 = self
            .counters
            .skipped_no_ssu2
            .saturating_add(admission.skipped_no_ssu2);
        self.counters.candidates_examined = self
            .counters
            .candidates_examined
            .saturating_add(u64::from(selection.examined()));
        self.counters.candidates_refused = self
            .counters
            .candidates_refused
            .saturating_add(u64::from(selection.refusals().total()));
        let selected = &admission.targets[..admission.targets.len().min(MAX_POOLED_PEERS)];
        self.peers
            .retain(|peer, state| state.dialing || selected.contains(peer));
        let mut outstanding = self.peers.values().filter(|state| state.dialing).count();
        let mut planned = Vec::new();
        for (index, peer) in admission.targets.iter().enumerate() {
            if index >= MAX_POOLED_PEERS {
                // Refuse surplus candidates without closing transport sessions.
                self.counters.ceiling_refused = self.counters.ceiling_refused.saturating_add(1);
                continue;
            }
            let holds_session = established.contains(peer.as_hash());
            if !holds_session
                && self.peers.get(peer).is_some_and(|state| state.deferred)
                && self.other_candidates_unoffered(&admission.targets, peer, established)
            {
                self.counters.dials_deferred = self.counters.dials_deferred.saturating_add(1);
                continue;
            }
            let admitted = self.admitted_history.contains(peer);
            let state = self.peers.entry(*peer).or_insert(PeerPoolPeerState {
                admitted,
                ..PeerPoolPeerState::default()
            });
            if holds_session {
                self.counters.sessions_reused = self.counters.sessions_reused.saturating_add(1);
                if !state.admitted {
                    account_admission(&mut self.admitted_history, &mut self.counters, *peer);
                    state.admitted = true;
                }
                state.had_session = true;
                continue;
            }
            if state.had_session {
                // The session the pool was holding is gone.
                self.counters.sessions_lapsed = self.counters.sessions_lapsed.saturating_add(1);
            }
            state.had_session = false;
            if state.dialing {
                self.counters.dial_in_flight = self.counters.dial_in_flight.saturating_add(1);
                continue;
            }
            if planned.len() >= MAX_DIALS_PER_PERIOD || outstanding >= MAX_POOLED_PEERS {
                self.counters.budget_refused = self.counters.budget_refused.saturating_add(1);
                continue;
            }
            state.deferred = false;
            state.dialing = true;
            outstanding += 1;
            state.attempts = state.attempts.saturating_add(1);
            self.counters.dials_started = self.counters.dials_started.saturating_add(1);
            planned.push(*peer);
        }
        planned
    }

    /// Whether some other candidate inside the ceiling has not been offered a dial.
    ///
    /// A peer that holds a session, or that already has an attempt, has been
    /// offered. Peers past the ceiling have been refused and do not keep a
    /// failed dial deferred.
    fn other_candidates_unoffered(
        &self,
        targets: &[RouterHash],
        peer: &RouterHash,
        established: &[i2pr_proto::Hash],
    ) -> bool {
        targets.iter().take(MAX_POOLED_PEERS).any(|other| {
            if other == peer {
                return false;
            }
            if established.contains(other.as_hash()) {
                return false;
            }
            !self
                .peers
                .get(other)
                .is_some_and(|state| state.attempts > 0 || state.dialing)
        })
    }

    /// Records the outcome of one planned dial.
    ///
    /// The peer is released whether the dial succeeded or not, so a failed
    /// dial cannot wedge the pool.
    pub fn record_dial_outcome(&mut self, peer: &RouterHash, outcome: PeerPoolDialOutcome) {
        let Some(state) = self.peers.get_mut(peer) else {
            return;
        };
        if !state.dialing {
            return;
        }
        state.dialing = false;
        match outcome {
            PeerPoolDialOutcome::Established => {
                // The pool now holds a session with the peer, so the peer is
                // admitted. The admission is counted once, whether the
                // session was established by the pool's own dial or found
                // already there.
                state.deferred = false;
                if !state.admitted {
                    account_admission(&mut self.admitted_history, &mut self.counters, *peer);
                    state.admitted = true;
                }
                state.had_session = true;
                self.counters.dials_established = self.counters.dials_established.saturating_add(1);
            }
            PeerPoolDialOutcome::Refused => {
                self.counters.dials_refused = self.counters.dials_refused.saturating_add(1);
            }
            PeerPoolDialOutcome::Failed => {
                state.deferred = true;
                self.counters.dials_failed = self.counters.dials_failed.saturating_add(1);
            }
            PeerPoolDialOutcome::Cancelled => {
                self.counters.dials_cancelled = self.counters.dials_cancelled.saturating_add(1);
            }
        }
    }

    /// Records that a peer the selection named was no longer in the
    /// store.
    ///
    /// The peer is released, so the absence is retried on the next
    /// period rather than wedging the pool.
    pub fn record_peer_absent(&mut self, peer: &RouterHash) {
        self.counters.peers_absent = self.counters.peers_absent.saturating_add(1);
        if let Some(state) = self.peers.get_mut(peer) {
            state.dialing = false;
        }
    }
}

fn account_admission(
    history: &mut BTreeSet<RouterHash>,
    counters: &mut PeerPoolCounters,
    peer: RouterHash,
) {
    if history.contains(&peer) {
        return;
    }
    if history.len() == MAX_ADMITTED_HISTORY {
        counters.admission_history_saturated = true;
    } else {
        history.insert(peer);
        counters.peers_admitted += 1;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use i2pr_crypto::RouterIdentityBundle;
    use i2pr_netdb::RouterInfoStoreConfig;
    use i2pr_proto::{Date, Mapping};
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    /// The DSM floor, as the version string a peer publishes.
    const FLOOR_VERSION: &str = "0.9.62";

    fn identity(seed: u64) -> RouterIdentityBundle {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        RouterIdentityBundle::generate(&mut rng).expect("deterministic identity")
    }

    /// A loopback SSU2 address that [`i2pr_netdb::is_qualified_ssu2_address`] accepts.
    fn qualified_loopback_ssu2(port: u16) -> i2pr_proto::RouterAddress {
        let options = Mapping::from_entries(vec![
            ("host".to_owned(), "127.0.0.1".to_owned()),
            ("port".to_owned(), port.to_string()),
            ("mtu".to_owned(), "1280".to_owned()),
            ("v".to_owned(), "2".to_owned()),
            ("caps".to_owned(), "4".to_owned()),
            (
                "s".to_owned(),
                i2pr_netdb::encode(&[0x31; 32]).expect("static key"),
            ),
            (
                "i".to_owned(),
                i2pr_netdb::encode(&[0x32; 32]).expect("intro key"),
            ),
        ])
        .expect("address options");
        i2pr_proto::RouterAddress::new(
            10,
            Date::from_millis(9_999_999_999_999),
            "SSU2".to_owned(),
            options,
        )
        .expect("address")
    }

    /// A validated floodfill record that publishes an explicit version.
    ///
    /// `version` is `None` for a record that publishes no version at all,
    /// which the version gate refuses under its own reason.
    fn floodfill(seed: u64, version: Option<&str>) -> i2pr_netdb::ValidatedRouterInfo {
        let bundle = identity(seed);
        let mut options = Mapping::builder();
        options
            .insert("caps".to_owned(), "f".to_owned())
            .expect("caps");
        options
            .insert("netId".to_owned(), "2".to_owned())
            .expect("netId");
        if let Some(version) = version {
            options
                .insert("router.version".to_owned(), version.to_owned())
                .expect("version");
        }
        let published = Date::from_millis(1_700_000_000_000);
        let info = bundle
            .sign_router_info(
                published,
                vec![qualified_loopback_ssu2(1)],
                Vec::new(),
                options.build().expect("options"),
            )
            .expect("sign");
        i2pr_netdb::ValidatedRouterInfo::from_router_info(
            info,
            None,
            i2pr_netdb::ValidationContext::new(published),
        )
        .expect("validate")
    }

    /// A store holding `count` eligible floodfills.
    pub(crate) fn store_with(count: usize) -> RouterInfoStore {
        let mut store =
            RouterInfoStore::with_config(RouterInfoStoreConfig::new(256, 16 * 1024 * 1024));
        for index in 0..count {
            store.insert(floodfill(9_000 + index as u64, Some(FLOOR_VERSION)));
        }
        store
    }

    /// The router's own hash, excluded from the population.
    pub(crate) fn local_hash() -> RouterHash {
        RouterHash::from_bytes([0x11; 32])
    }

    #[test]
    fn changing_selection_tracks_only_current_peers_and_outstanding_dials() {
        let mut owner = PeerPoolOwner::new(true);
        let first = store_with(MAX_POOLED_PEERS);
        let planned = owner.plan(&first, &local_hash(), &[]);
        let returning = planned[0];
        owner.record_dial_outcome(&returning, PeerPoolDialOutcome::Established);
        let pending = planned[1];
        for wave in 0..4 {
            let mut store = RouterInfoStore::default();
            for n in 0..MAX_POOLED_PEERS {
                store.insert(floodfill(
                    100_000 + (wave * MAX_POOLED_PEERS + n) as u64,
                    Some(FLOOR_VERSION),
                ));
            }
            let next = owner.plan(&store, &local_hash(), &[*returning.as_hash()]);
            assert_eq!(next.len(), MAX_DIALS_PER_PERIOD);
            assert_eq!(owner.peers().len(), MAX_POOLED_PEERS + 1);
            assert!(owner.peer_state(&returning).is_none());
            assert!(owner.peer_state(&pending).expect("pending dial").dialing);
            for peer in next {
                owner.record_dial_outcome(&peer, PeerPoolDialOutcome::Refused);
            }
        }
        owner.record_dial_outcome(&pending, PeerPoolDialOutcome::Established);
        assert_eq!(owner.counters().peers_admitted, 2);
        owner.plan(
            &first,
            &local_hash(),
            &[*returning.as_hash(), *pending.as_hash()],
        );
        assert_eq!(owner.counters().peers_admitted, 2);
        assert_eq!(owner.peers().len(), MAX_POOLED_PEERS);
        assert_eq!(owner.counters().dials_established, 2);
        assert_eq!(owner.counters().dials_refused, 8);
        assert!(!owner.counters().admission_history_saturated);
    }

    #[test]
    fn outstanding_dials_remain_bounded_across_overlapping_plans() {
        let mut owner = PeerPoolOwner::new(true);
        let mut outstanding = Vec::new();
        for wave in 0..MAX_POOLED_PEERS {
            let mut store = RouterInfoStore::default();
            for n in 0..MAX_POOLED_PEERS {
                store.insert(floodfill(
                    200_000 + (wave * MAX_POOLED_PEERS + n) as u64,
                    Some(FLOOR_VERSION),
                ));
            }
            outstanding.extend(owner.plan(&store, &local_hash(), &[]));
            assert!(owner.peers().len() <= 2 * MAX_POOLED_PEERS);
        }
        assert_eq!(outstanding.len(), MAX_POOLED_PEERS);
        for peer in outstanding {
            assert!(owner.peer_state(&peer).expect("owned dial").dialing);
            owner.record_dial_outcome(&peer, PeerPoolDialOutcome::Cancelled);
        }
        owner.plan(&RouterInfoStore::default(), &local_hash(), &[]);
        assert!(owner.peers().is_empty());
        assert_eq!(owner.counters().dials_cancelled, MAX_POOLED_PEERS as u64);
    }

    #[test]
    fn admission_history_is_exact_until_the_first_untracked_admission() {
        let mut owner = PeerPoolOwner::new(true);
        for n in 0..MAX_ADMITTED_HISTORY {
            let mut hash = [0u8; 32];
            hash[..8].copy_from_slice(&(n as u64).to_be_bytes());
            account_admission(
                &mut owner.admitted_history,
                &mut owner.counters,
                RouterHash::from_bytes(hash),
            );
        }
        assert!(!owner.counters().admission_history_saturated);
        account_admission(
            &mut owner.admitted_history,
            &mut owner.counters,
            RouterHash::from_bytes([0; 32]),
        );
        assert!(!owner.counters().admission_history_saturated);

        let record = floodfill(500_000, Some(FLOOR_VERSION));
        let peer = record.key();
        let mut store = RouterInfoStore::default();
        store.insert(record);
        assert_eq!(owner.plan(&store, &local_hash(), &[]), vec![peer]);
        owner.record_dial_outcome(&peer, PeerPoolDialOutcome::Established);
        assert!(owner.counters().admission_history_saturated);
        assert_eq!(owner.counters().peers_admitted, MAX_ADMITTED_HISTORY as u64);
        owner.plan(&RouterInfoStore::default(), &local_hash(), &[]);
        owner.plan(&store, &local_hash(), &[*peer.as_hash()]);
        assert_eq!(owner.counters().peers_admitted, MAX_ADMITTED_HISTORY as u64);
        assert_eq!(owner.admitted_history.len(), MAX_ADMITTED_HISTORY);
        assert_eq!(
            owner.counters().counts_by_reason()["admission-history-saturated"],
            1
        );
    }

    #[test]
    fn the_pool_is_off_by_default_and_plans_nothing() {
        let store = store_with(4);
        let mut owner = PeerPoolOwner::new(false);
        assert!(!owner.enabled());
        assert!(owner.plan(&store, &local_hash(), &[]).is_empty());
        assert_eq!(owner.counters().population_reads, 0);
    }

    #[test]
    fn the_ceiling_is_one_publication_cycle() {
        assert_eq!(
            MAX_POOLED_PEERS,
            crate::router_info_publication::PUBLICATION_CYCLE_TARGETS
        );
    }

    #[test]
    fn the_population_is_the_version_gated_floodfill_selection() {
        let store = store_with(4);
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store, &local_hash(), &[]);
        assert_eq!(
            planned.len(),
            MAX_DIALS_PER_PERIOD,
            "the pool plans at most its dial budget"
        );
        assert_eq!(owner.counters().peers_admitted, 0);
        assert_eq!(owner.counters().dials_started, 2);
        assert_eq!(owner.counters().candidates_examined, 4);
        assert_eq!(owner.counters().candidates_refused, 0);
    }

    #[test]
    fn a_peer_below_the_version_floor_is_never_admitted() {
        let mut store =
            RouterInfoStore::with_config(RouterInfoStoreConfig::new(256, 16 * 1024 * 1024));
        store.insert(floodfill(9_001, Some("0.9.61")));
        store.insert(floodfill(9_002, None));
        store.insert(floodfill(9_003, Some(FLOOR_VERSION)));
        let mut owner = PeerPoolOwner::new(true);
        owner.plan(&store, &local_hash(), &[]);
        assert_eq!(owner.counters().candidates_examined, 3);
        assert_eq!(
            owner.counters().candidates_refused,
            2,
            "both the below-floor and the version-less peer are refused"
        );
        assert_eq!(owner.counters().dials_started, 1);
    }

    #[test]
    fn the_pool_refuses_a_candidate_beyond_its_ceiling() {
        let store = store_with(MAX_POOLED_PEERS + 5);
        let mut owner = PeerPoolOwner::new(true);
        owner.plan(&store, &local_hash(), &[]);
        assert_eq!(
            owner.counters().ceiling_refused,
            5,
            "the ceiling refuses the surplus rather than evicting a peer"
        );
        assert_eq!(owner.peers().len(), MAX_POOLED_PEERS);
    }

    #[test]
    fn a_peer_that_holds_a_session_is_never_dialled_again() {
        let store = store_with(4);
        let mut owner = PeerPoolOwner::new(true);
        // The first plan names the peers; the established set then covers
        // all of them, so the second plan dials nothing.
        let planned = owner.plan(&store, &local_hash(), &[]);
        assert!(!planned.is_empty());
        let established: Vec<i2pr_proto::Hash> =
            owner.peers().iter().map(|peer| *peer.as_hash()).collect();
        owner.record_dial_outcome(&planned[0], PeerPoolDialOutcome::Established);
        let second = owner.plan(&store, &local_hash(), &established);
        assert!(second.is_empty(), "a peer with a session is not dialled");
        assert_eq!(
            owner.counters().sessions_reused,
            u64::try_from(store.len()).expect("count fits"),
            "every peer in the store holds a session"
        );
        assert_eq!(owner.counters().dials_started, 2);
    }

    #[test]
    fn a_peer_the_pool_dialled_is_admitted_when_the_dial_establishes() {
        let store = store_with(4);
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store, &local_hash(), &[]);
        assert_eq!(
            owner.counters().peers_admitted,
            0,
            "a planned dial is not an admission"
        );
        owner.record_dial_outcome(&planned[0], PeerPoolDialOutcome::Established);
        assert_eq!(
            owner.counters().peers_admitted,
            1,
            "the pool's own established dial admits the peer"
        );
        // The peer is seen again with its session held, and the admission is
        // not counted twice.
        let established = vec![*planned[0].as_hash()];
        owner.plan(&store, &local_hash(), &established);
        assert_eq!(
            owner.counters().peers_admitted,
            1,
            "an admission is counted once per peer"
        );
    }

    #[test]
    fn a_peer_whose_session_lapsed_is_planned_again() {
        let store = store_with(2);
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store, &local_hash(), &[]);
        assert_eq!(planned.len(), 2);
        for peer in &planned {
            owner.record_dial_outcome(peer, PeerPoolDialOutcome::Established);
        }
        // The sessions are gone: the pool notices the lapse and plans the
        // peers again.
        let again = owner.plan(&store, &local_hash(), &[]);
        assert_eq!(again.len(), 2);
        assert_eq!(owner.counters().sessions_lapsed, 2);
    }

    #[test]
    fn the_pool_never_exceeds_its_dial_budget() {
        let store = store_with(MAX_POOLED_PEERS);
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store, &local_hash(), &[]);
        assert_eq!(planned.len(), MAX_DIALS_PER_PERIOD);
        assert_eq!(
            owner.counters().budget_refused,
            u64::try_from(MAX_POOLED_PEERS - MAX_DIALS_PER_PERIOD).expect("count fits")
        );
    }

    #[test]
    fn a_peer_is_dialled_once_at_a_time() {
        let store = store_with(4);
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store, &local_hash(), &[]);
        assert_eq!(planned.len(), 2);
        // The peers are still dialling, so a second plan in the same
        // period starts no second dial for them.
        let second = owner.plan(&store, &local_hash(), &[]);
        assert!(
            second.iter().all(|peer| !planned.contains(peer)),
            "a peer that is dialling is not dialled again"
        );
        assert_eq!(owner.counters().dial_in_flight, 2);
        assert_eq!(owner.counters().dials_started, 4);
    }

    #[test]
    fn a_failed_dial_is_counted_under_its_own_reason_and_releases_the_peer() {
        let store = store_with(4);
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store, &local_hash(), &[]);
        owner.record_dial_outcome(&planned[0], PeerPoolDialOutcome::Failed);
        owner.record_dial_outcome(&planned[1], PeerPoolDialOutcome::Refused);
        assert_eq!(owner.counters().dials_failed, 1);
        assert_eq!(owner.counters().dials_refused, 1);
        // The failed peer is released. It is deferred while another
        // candidate inside the ceiling has not been offered a dial.
        let state = owner.peer_state(&planned[0]).expect("peer state");
        assert!(!state.dialing);
        assert!(state.deferred);
        assert_eq!(state.attempts, 1);
        let refused = owner.peer_state(&planned[1]).expect("peer state");
        assert!(!refused.deferred);
    }

    #[test]
    fn a_failed_dial_yields_until_every_other_candidate_has_been_offered() {
        let store = store_with(4);
        let mut owner = PeerPoolOwner::new(true);
        let first = owner.plan(&store, &local_hash(), &[]);
        assert_eq!(first.len(), 2);
        owner.record_dial_outcome(&first[0], PeerPoolDialOutcome::Established);
        owner.record_dial_outcome(&first[1], PeerPoolDialOutcome::Failed);
        let held = [*first[0].as_hash()];
        let second = owner.plan(&store, &local_hash(), &held);
        assert!(
            !second.contains(&first[1]),
            "the failed peer stays deferred while another candidate is unoffered"
        );
        assert_eq!(
            second.len(),
            2,
            "the third and fourth floodfills are planned"
        );
        assert!(owner.counters().dials_deferred >= 1);
        owner.record_dial_outcome(&second[0], PeerPoolDialOutcome::Established);
        owner.record_dial_outcome(&second[1], PeerPoolDialOutcome::Refused);
        let held = [*first[0].as_hash(), *second[0].as_hash()];
        let third = owner.plan(&store, &local_hash(), &held);
        assert!(
            third.contains(&first[1]),
            "once every other candidate has been offered, the failed peer is dialled again"
        );
        assert!(third.contains(&second[1]), "a refused dial is not deferred");
    }

    #[test]
    fn an_absent_peer_is_refused_under_its_own_reason() {
        let store = store_with(2);
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store, &local_hash(), &[]);
        owner.record_peer_absent(&planned[0]);
        assert_eq!(owner.counters().peers_absent, 1);
        let state = owner.peer_state(&planned[0]).expect("peer state");
        assert!(!state.dialing);
    }

    #[test]
    fn a_published_direct_address_is_dialable_without_the_publication_qualifier() {
        let published = published_direct_ssu2();
        assert!(
            !i2pr_netdb::is_qualified_ssu2_address(&published),
            "the publication rule refuses a role-letter address that omits mtu"
        );
        let mut store =
            RouterInfoStore::with_config(RouterInfoStoreConfig::new(256, 16 * 1024 * 1024));
        store.insert(floodfill_with_address(9_200, published));
        store.insert(floodfill_with_address(9_201, introducer_only_ssu2()));
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store, &local_hash(), &[]);
        assert_eq!(planned.len(), 1, "the published direct address is planned");
        assert_eq!(
            owner.counters().skipped_no_ssu2,
            1,
            "an introducer-only address has no endpoint and is a skip"
        );
        let record = store.get(&planned[0]).expect("planned record");
        assert_eq!(
            record.router_info().addresses()[0].options().get("caps"),
            Some("BC")
        );
        assert!(
            record.router_info().addresses()[0]
                .options()
                .get("mtu")
                .is_none()
        );
    }

    /// A direct SSU2 address in the form a published peer writes: role
    /// letters, no MTU, and a `pq` option. The static and intro bytes are
    /// test constants.
    fn published_direct_ssu2() -> i2pr_proto::RouterAddress {
        let options = Mapping::from_entries(vec![
            ("caps".to_owned(), "BC".to_owned()),
            ("host".to_owned(), "8.8.8.8".to_owned()),
            (
                "i".to_owned(),
                i2pr_netdb::encode(&[0x41; 32]).expect("intro key"),
            ),
            ("port".to_owned(), "12345".to_owned()),
            ("pq".to_owned(), "4,3".to_owned()),
            (
                "s".to_owned(),
                i2pr_netdb::encode(&[0x42; 32]).expect("static key"),
            ),
            ("v".to_owned(), "2".to_owned()),
        ])
        .expect("address options");
        i2pr_proto::RouterAddress::new(
            10,
            Date::from_millis(9_999_999_999_999),
            "SSU2".to_owned(),
            options,
        )
        .expect("address")
    }

    /// An introducer-only SSU2 address: the transport parser accepts it and
    /// it has no host, so it is not a dial target.
    fn introducer_only_ssu2() -> i2pr_proto::RouterAddress {
        let options = Mapping::from_entries(vec![
            ("caps".to_owned(), "4".to_owned()),
            (
                "i".to_owned(),
                i2pr_netdb::encode(&[0x24; 32]).expect("intro key"),
            ),
            ("iexp0".to_owned(), "1800000000".to_owned()),
            (
                "ih0".to_owned(),
                i2pr_netdb::encode(&[0x5A; 32]).expect("introducer hash"),
            ),
            ("itag0".to_owned(), "7".to_owned()),
            ("mtu".to_owned(), "1280".to_owned()),
            (
                "s".to_owned(),
                i2pr_netdb::encode(&[0x43; 32]).expect("static key"),
            ),
            ("v".to_owned(), "2".to_owned()),
        ])
        .expect("address options");
        i2pr_proto::RouterAddress::new(
            10,
            Date::from_millis(9_999_999_999_999),
            "SSU2".to_owned(),
            options,
        )
        .expect("address")
    }

    fn floodfill_with_address(
        seed: u64,
        address: i2pr_proto::RouterAddress,
    ) -> i2pr_netdb::ValidatedRouterInfo {
        let bundle = identity(seed);
        let mut options = Mapping::builder();
        options
            .insert("caps".to_owned(), "f".to_owned())
            .expect("caps");
        options
            .insert("netId".to_owned(), "2".to_owned())
            .expect("netId");
        options
            .insert("router.version".to_owned(), FLOOR_VERSION.to_owned())
            .expect("version");
        let published = Date::from_millis(1_700_000_000_000);
        let info = bundle
            .sign_router_info(
                published,
                vec![address],
                Vec::new(),
                options.build().expect("options"),
            )
            .expect("sign");
        i2pr_netdb::ValidatedRouterInfo::from_router_info(
            info,
            None,
            i2pr_netdb::ValidationContext::new(published),
        )
        .expect("validate")
    }

    #[test]
    fn an_ntcp2_only_floodfill_is_skipped_and_not_dialled() {
        let mut store = store_with(1);
        store.insert(ntcp2_only_floodfill(9_100));
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store, &local_hash(), &[]);
        assert_eq!(
            owner.counters().skipped_no_ssu2,
            1,
            "the NTCP2-only floodfill is a counted skip"
        );
        assert!(!crate::ssu2_admission::record_has_direct_ssu2(
            &ntcp2_only_floodfill(9_100)
        ));
        assert_eq!(
            planned.len(),
            1,
            "the qualified SSU2 floodfill is still planned"
        );
        assert_eq!(owner.counters().dials_refused, 0);
    }

    /// A floodfill whose only address is NTCP2.
    fn ntcp2_only_floodfill(seed: u64) -> i2pr_netdb::ValidatedRouterInfo {
        let bundle = identity(seed);
        let mut options = Mapping::builder();
        options
            .insert("caps".to_owned(), "f".to_owned())
            .expect("caps");
        options
            .insert("netId".to_owned(), "2".to_owned())
            .expect("netId");
        options
            .insert("router.version".to_owned(), FLOOR_VERSION.to_owned())
            .expect("version");
        let address_options = Mapping::from_entries(vec![
            ("host".to_owned(), "127.0.0.1".to_owned()),
            ("port".to_owned(), "1700".to_owned()),
        ])
        .expect("ntcp2 options");
        let address = i2pr_proto::RouterAddress::new(
            10,
            Date::from_millis(9_999_999_999_999),
            "NTCP2".to_owned(),
            address_options,
        )
        .expect("ntcp2 address");
        let published = Date::from_millis(1_700_000_000_000);
        let info = bundle
            .sign_router_info(
                published,
                vec![address],
                Vec::new(),
                options.build().expect("options"),
            )
            .expect("sign");
        i2pr_netdb::ValidatedRouterInfo::from_router_info(
            info,
            None,
            i2pr_netdb::ValidationContext::new(published),
        )
        .expect("validate")
    }

    fn ordinary_direct_peer(
        seed: u64,
        version: &str,
        net_id: &str,
    ) -> i2pr_netdb::ValidatedRouterInfo {
        let bundle = identity(seed);
        let options = Mapping::from_entries(vec![
            ("caps".to_owned(), "N".to_owned()),
            ("netId".to_owned(), net_id.to_owned()),
            ("router.version".to_owned(), version.to_owned()),
        ])
        .expect("options");
        let published = Date::from_millis(1_700_000_000_000);
        let info = bundle
            .sign_router_info(
                published,
                vec![qualified_loopback_ssu2(44_101)],
                Vec::new(),
                options,
            )
            .expect("sign peer");
        i2pr_netdb::ValidatedRouterInfo::from_router_info(
            info,
            None,
            i2pr_netdb::ValidationContext::new(published),
        )
        .expect("validate peer")
    }

    #[test]
    fn transport_eligible_fallback_uses_ordinary_peer_when_all_floodfills_are_ineligible() {
        let mut store = RouterInfoStore::default();
        let ntcp2 = ntcp2_only_floodfill(64601);
        let intro = floodfill_with_address(64602, introducer_only_ssu2());
        let peer = ordinary_direct_peer(64603, FLOOR_VERSION, "2");
        let below = ordinary_direct_peer(64604, "0.7.9", "2");
        let wrong_net = ordinary_direct_peer(64605, FLOOR_VERSION, "3");
        let peer_hash = peer.key();
        assert!(!crate::ssu2_admission::record_has_direct_ssu2(&ntcp2));
        assert!(!crate::ssu2_admission::record_has_direct_ssu2(&intro));
        assert!(crate::ssu2_admission::record_has_direct_ssu2(&peer));
        for ri in [ntcp2, intro, peer, below, wrong_net] {
            assert_eq!(store.insert(ri), i2pr_netdb::InsertOutcome::Inserted);
        }
        let mut owner = PeerPoolOwner::new(true);
        assert_eq!(owner.plan(&store, &local_hash(), &[]), vec![peer_hash]);
        assert_eq!(
            owner.counters().skipped_no_ssu2,
            2,
            "first-pass transport skips counted once"
        );
        assert_eq!(owner.counters().candidates_examined, 5);
        assert_eq!(owner.counters().candidates_refused, 1);
        assert_eq!(owner.counters().dials_started, 1);
    }

    #[test]
    fn transport_eligible_fallback_still_prefers_admitted_floodfill() {
        let mut store = RouterInfoStore::default();
        let ff = floodfill(64606, Some(FLOOR_VERSION));
        let ff_hash = ff.key();
        let ordinary = ordinary_direct_peer(64607, FLOOR_VERSION, "2");
        let bad = ntcp2_only_floodfill(64608);
        for ri in [ff, ordinary, bad] {
            assert_eq!(store.insert(ri), i2pr_netdb::InsertOutcome::Inserted);
        }
        let mut owner = PeerPoolOwner::new(true);
        assert_eq!(owner.plan(&store, &local_hash(), &[]), vec![ff_hash]);
        assert_eq!(owner.counters().skipped_no_ssu2, 1);
        assert_eq!(owner.counters().candidates_examined, 2);
        assert_eq!(owner.counters().dials_started, 1);
    }

    #[test]
    fn transport_eligible_fallback_stays_empty_when_no_admitted_peer_exists() {
        let mut store = RouterInfoStore::default();
        for ri in [
            ntcp2_only_floodfill(64609),
            ordinary_direct_peer(64610, "0.7.9", "2"),
            ordinary_direct_peer(64611, FLOOR_VERSION, "3"),
        ] {
            assert_eq!(store.insert(ri), i2pr_netdb::InsertOutcome::Inserted);
        }
        let mut owner = PeerPoolOwner::new(true);
        assert!(owner.plan(&store, &local_hash(), &[]).is_empty());
        assert_eq!(owner.counters().skipped_no_ssu2, 1);
        assert_eq!(owner.counters().dials_started, 0);
        assert_eq!(owner.counters().candidates_refused, 1);
        assert!(owner.peers().is_empty());
    }

    #[test]
    fn transport_eligible_fallback_excludes_own_signed_hash_on_both_passes() {
        let mut store = RouterInfoStore::default();
        let own = floodfill(64900, Some(FLOOR_VERSION));
        let local = own.key();
        let bad = ntcp2_only_floodfill(64901);
        let ordinary = ordinary_direct_peer(64902, FLOOR_VERSION, "2");
        let wanted = ordinary.key();
        for record in [own, bad, ordinary] {
            assert_eq!(store.insert(record), i2pr_netdb::InsertOutcome::Inserted);
        }
        let mut owner = PeerPoolOwner::new(true);
        assert_eq!(owner.plan(&store, &local, &[]), vec![wanted]);
        assert!(owner.peer_state(&local).is_none());
        assert_eq!(owner.counters().skipped_no_ssu2, 1);
        assert_eq!(owner.counters().candidates_examined, 2);
    }

    #[test]
    fn transport_eligible_fallback_does_not_reconsume_rejected_floodfill_window() {
        let mut store = RouterInfoStore::default();
        let local = local_hash();
        let ceiling = pool_policy().max_candidates_considered();
        for n in 0..ceiling {
            assert_eq!(
                store.insert(ntcp2_only_floodfill(64700 + n as u64)),
                i2pr_netdb::InsertOutcome::Inserted,
            );
        }
        let ordinary = ordinary_direct_peer(64800, FLOOR_VERSION, "2");
        let wanted = ordinary.key();
        assert_eq!(store.insert(ordinary), i2pr_netdb::InsertOutcome::Inserted);
        let mut owner = PeerPoolOwner::new(true);
        assert_eq!(owner.plan(&store, &local, &[]), vec![wanted]);
        assert_eq!(owner.counters().skipped_no_ssu2, ceiling as u64);
        assert_eq!(owner.counters().candidates_examined, ceiling as u64 + 1);
        assert_eq!(owner.counters().dials_started, 1);
    }

    #[test]
    fn transport_eligible_fallback_preserves_order_ceiling_and_dial_budget() {
        let mut store = RouterInfoStore::default();
        let bad = ntcp2_only_floodfill(64612);
        let rejected = bad.key();
        assert_eq!(store.insert(bad), i2pr_netdb::InsertOutcome::Inserted);
        for n in 0..MAX_POOLED_PEERS + 5 {
            assert_eq!(
                store.insert(ordinary_direct_peer(64620 + n as u64, FLOOR_VERSION, "2")),
                i2pr_netdb::InsertOutcome::Inserted,
            );
        }
        let local = local_hash();
        let selection = i2pr_netdb::select_version_gated_peers(
            &store,
            &local,
            &[local, rejected],
            &pool_policy(),
        );
        let admitted = crate::ssu2_admission::admit_ssu2_dial_targets(&store, selection.targets());
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store, &local, &[]);
        assert_eq!(planned, admitted.targets[..MAX_DIALS_PER_PERIOD]);
        assert_eq!(owner.peers().len(), MAX_POOLED_PEERS);
        assert_eq!(owner.counters().ceiling_refused, 5);
        assert_eq!(owner.counters().skipped_no_ssu2, 1);
        for peer in &planned {
            owner.record_dial_outcome(peer, PeerPoolDialOutcome::Failed);
        }
        let next = owner.plan(&store, &local, &[]);
        assert_eq!(
            next,
            admitted.targets[MAX_DIALS_PER_PERIOD..2 * MAX_DIALS_PER_PERIOD]
        );
        assert_eq!(
            owner.counters().dials_started,
            (MAX_DIALS_PER_PERIOD * 2) as u64
        );
    }

    #[test]
    fn the_counters_carry_a_stable_reason_for_every_outcome() {
        let counters = PeerPoolCounters::default();
        let reasons = counters.counts_by_reason();
        for expected in [
            "population-reads",
            "candidates-examined",
            "candidates-refused",
            "ceiling-refused",
            "peers-admitted",
            "admission-history-saturated",
            "sessions-reused",
            "sessions-lapsed",
            "dial-in-flight",
            "budget-refused",
            "dials-started",
            "dials-established",
            "dials-refused",
            "dials-failed",
            "dials-cancelled",
            "peers-absent",
            "skipped-no-ssu2",
        ] {
            assert!(reasons.contains_key(expected), "{expected} is a reason");
        }
    }
}
