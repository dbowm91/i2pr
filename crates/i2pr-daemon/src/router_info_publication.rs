//! The router's **own** RouterInfo publication.
//!
//! Until this plan the router published its own RouterInfo **once**, from
//! the service-tunnel provisioning path, and never again. A record that is
//! never refreshed ages out of the network's view, so no peer can find the
//! router however long it has been running — and a router with no service
//! tunnels never published at all.
//!
//! The reference republishes on a timer
//! (`ROUTER_INFO_PUBLISH_INTERVAL = 39 * 60` seconds,
//! `libi2pd/RouterContext.h:34`) to the **closest** floodfill it has not
//! already asked this cycle (`libi2pd/RouterContext.cpp:1502`).
//!
//! This module owns three things:
//!
//! 1. the **schedule** — a period, a due test, and the counted outcomes.
//!    It is runtime-neutral: it takes `now_ms` from its caller and never
//!    reads a clock, which is what makes it testable without a wall
//!    clock, a socket, or a sleep;
//! 2. the **selection** — the closest version-gated floodfills, which is
//!    the **same** rule the destination coordinator applies
//!    (`i2pr_netdb::select_version_gated_floodfills`), so the
//!    API-version floor holds for every publication;
//! 3. the **delivery** — the one path that puts the store on the wire,
//!    shared by the service product's one-shot publication and by the
//!    router-level refresh, so there is one publication and one set of
//!    rules rather than two.
//!
//! Adds the **acknowledgement**. The store message carries the
//! correlator's minted reply token, in the reference's direct-reply form,
//! so the floodfill answers with a `DeliveryStatus` that carries the token
//! back. The publication's outcome stays a **delivery** outcome; the
//! acknowledgement is a separate fact, counted separately, and it arrives
//! on the inbound path rather than inside the publication's own call.
//!
//! Adds the **retry**. One publication is a **cycle**: a bounded
//! ladder of **batches**, each batch being the closest eligible targets the
//! cycle has not already asked. A batch the network does not acknowledge
//! within the reference's `ROUTER_INFO_CONFIRMATION_TIMEOUT` is followed by
//! the next one, and a confirmation ends the cycle. The deadline rides the
//! composition root's existing tick, so no new timer is introduced.
//!
//! Adds the publication's **execution context**. The publication
//! used to run inside the SSU2 service's `select!` loop, where its
//! delivery awaited a session establishment and stalled the loop's relay
//! drain and its inbound acknowledgement owner. The publication now runs
//! on its **own task**, with its own bounded delivery timeout, and the
//! selection **prefers** a peer the router is already connected to.
//!
//! Nothing here advertises anything: `router.version` stays `0.9.62`, the
//! published RouterInfo's content is unchanged, and the inventory's
//! advertised count stays zero.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use i2pr_netdb::{
    LookupPolicy, PublicationCoordinator, PublicationLocalRecord, RouterHash, RouterInfoStore,
    ValidatedRouterInfo, VersionGatedFloodfillSelection, select_version_gated_floodfills,
    select_version_gated_lab_targets,
};
use i2pr_proto::Hash;
use rand_core::RngCore;

/// The reference's publication interval: `39 * 60` seconds
/// (`libi2pd/RouterContext.h:34`).
///
/// The reference adds up to `105` seconds of variance to it
/// (`libi2pd/RouterContext.h:36`). This plan does **not**: a deterministic
/// period is testable, and the variance exists to de-synchronise a
/// floodfill with the network, which a router that is not a floodfill has
/// no need for.
pub const PUBLICATION_INTERVAL_MS: u64 = 39 * 60 * 1_000;

/// The reference's initial publish interval, in milliseconds.
///
/// `ROUTER_INFO_INITIAL_PUBLISH_INTERVAL` is 10 seconds
/// (`libi2pd/RouterContext.h`). It applies only while the installed
/// record has no direct SSU2 address. Once a direct address is
/// installed, [`PUBLICATION_INTERVAL_MS`] is the period.
pub const PUBLICATION_INITIAL_INTERVAL_MS: u64 = 10_000;

/// The number of nearest floodfills that receive one publication.
///
/// The reference asks one floodfill per publish and then, every
/// `ROUTER_INFO_CONFIRMATION_TIMEOUT` milliseconds, the next closest ones
/// — up to `ROUTER_INFO_MAX_PUBLISH_EXCLUDED_FLOODFILLS` (`15`,
/// `libi2pd/RouterContext.h:38`). This plan asks the closest few in one
/// pass, which is not weaker: it reaches several peers immediately where
/// the reference reaches one and then waits.
pub const PUBLICATION_FLOODFILLS: usize = 3;

/// The netdb's acceptance window for a published record, in milliseconds.
///
/// This is the netdb's **own** window
/// (`i2pr_netdb::DEFAULT_MAX_AGE`), not a second constant. The refusal must
/// fire exactly when a peer would refuse the record, so the two may not
/// drift apart.
pub const PUBLICATION_MAX_RECORD_AGE_MS: u64 = i2pr_netdb::DEFAULT_MAX_AGE.as_secs() * 1_000;

/// The netdb's tolerated clock skew, in milliseconds.
///
/// A record dated too far in the future is refused for the same
/// reason a stale one is: the netdb rejects it too
/// (`i2pr_netdb::DEFAULT_MAX_FUTURE_SKEW`).
pub const PUBLICATION_MAX_FUTURE_SKEW_MS: u64 =
    i2pr_netdb::DEFAULT_MAX_FUTURE_SKEW.as_secs() * 1_000;

/// The reference's confirmation timeout:
/// `ROUTER_INFO_CONFIRMATION_TIMEOUT` milliseconds
/// (`libi2pd/RouterContext.h:37`).
///
/// The reference waits this long for a floodfill's `DeliveryStatus` before
/// it asks the next closest one
/// (`libi2pd/RouterContext.cpp:1560`).
pub const PUBLICATION_CONFIRMATION_TIMEOUT_MS: u64 = 1_600;

/// The reference's bound on the targets one cycle may ask:
/// `ROUTER_INFO_MAX_PUBLISH_EXCLUDED_FLOODFILLS`
/// (`libi2pd/RouterContext.h:38`).
///
/// The reference clears its exclusion set and starts again when the set
/// grows past this (`libi2pd/RouterContext.cpp:1495-1498`), so a cycle
/// never asks more than this many targets.
pub const PUBLICATION_CYCLE_TARGETS: usize = 15;

/// The publication's own bounded delivery timeout, in milliseconds.
///
/// The timeout belongs to the **publication**, not to the
/// transport's service loop. The reference bounds one store attempt the
/// same way -- Java's `PUBLISH_TIMEOUT` is 90 seconds
/// (`router/java/src/net/i2p/router/networkdb/FloodfillNetworkDatabaseFacade.java:174`),
/// and the store it bounds is handed to a `FloodfillStoreJob` of its own
/// (`:246-257`).
///
/// A delivery that did not finish inside this window is refused under **its
/// own reason** and counted, so a hung handshake holds neither the
/// transport's loop nor the publication's task.
pub const PUBLICATION_DELIVERY_TIMEOUT_MS: u64 = 90_000;

/// A reading of the current time, in milliseconds.
///
/// The confirmation deadline is measured from the moment the
/// batch went **out**, exactly as the reference arms its resend timer after
/// the publish returns (`libi2pd/RouterContext.cpp:1476`). The module
/// therefore asks its **caller** for the reading rather than reading a
/// clock itself, so the whole ladder stays provable without a wall clock, a
/// socket or a sleep.
///
/// The clock is `Sync` so the composition root's future stays `Send`: the
/// reading is taken across an `await`, and a shared reference is only
/// `Send` when its referent is `Sync`.
pub type PublicationClock = dyn Fn() -> u64 + Sync;

/// The outcome of one publication attempt.
///
/// Every outcome is named and counted. A publication that was refused is
/// never counted as a publication.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouterInfoPublicationOutcome {
    /// The store reached at least one target.
    Published {
        /// The number of targets the publication named.
        targets: usize,
        /// The number of targets that accepted the store.
        accepted: usize,
        /// First four bytes of the primary floodfill target hash (lowercase hex when logged).
        floodfill_prefix: Option<[u8; 4]>,
    },
    /// The router holds no local RouterInfo to publish.
    RefusedNoLocalRecord,
    /// No floodfill was eligible: the store held none that advertise the
    /// floodfill capability, or every one of them was refused by the
    /// API-version floor.
    RefusedNoTarget,
    /// The record was older than the netdb's acceptance window, so it was
    /// not published.
    ///
    /// Publishing a record the network would refuse wastes a
    /// delivery and hides the fault, so the record is refused and counted
    /// under its own reason.
    RefusedStaleRecord,
    /// The transport refused every delivery.
    DeliveryRefused {
        /// The number of targets the publication named.
        targets: usize,
        /// First four bytes of the primary floodfill target hash (lowercase hex when logged).
        floodfill_prefix: Option<[u8; 4]>,
    },
    /// The delivery did not finish inside the publication's own timeout.
    ///
    /// The timeout belongs to the publication, so a hung
    /// handshake ends the attempt under **its own reason** and the ladder
    /// moves to the next target.
    DeliveryTimedOut {
        /// The number of targets the publication named.
        targets: usize,
        /// The number of deliveries that timed out.
        timed_out: usize,
        /// First four bytes of the primary floodfill target hash (lowercase hex when logged).
        floodfill_prefix: Option<[u8; 4]>,
    },
    /// The publication was cancelled before it completed.
    Cancelled,
}

impl RouterInfoPublicationOutcome {
    /// Whether the outcome is a publication that reached a peer.
    pub const fn is_published(&self) -> bool {
        matches!(self, Self::Published { .. })
    }

    /// The first floodfill target prefix when a store attempt was begun.
    pub const fn floodfill_prefix(&self) -> Option<[u8; 4]> {
        match self {
            Self::Published {
                floodfill_prefix, ..
            }
            | Self::DeliveryRefused {
                floodfill_prefix, ..
            }
            | Self::DeliveryTimedOut {
                floodfill_prefix, ..
            } => *floodfill_prefix,
            _ => None,
        }
    }
}

/// Formats the first four bytes of a router hash as eight lowercase hex digits.
pub fn floodfill_prefix_hex(prefix: [u8; 4]) -> String {
    let mut output = String::with_capacity(8);
    for byte in prefix {
        output.push_str(&format!("{byte:02x}"));
    }
    output
}

fn floodfill_prefix_from_target(target: RouterHash) -> [u8; 4] {
    let bytes = target.as_bytes();
    [bytes[0], bytes[1], bytes[2], bytes[3]]
}

/// The counted publication outcomes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RouterInfoPublicationCounters {
    /// The number of publication attempts.
    pub attempts: u64,
    /// The number of attempts that reached a peer.
    pub published: u64,
    /// The number of attempts refused because the router held no local
    /// RouterInfo.
    pub refused_no_local_record: u64,
    /// The number of attempts refused because no target was eligible.
    pub refused_no_target: u64,
    /// The number of attempts refused because the record was older than the
    /// netdb's acceptance window.
    ///
    pub refused_stale_record: u64,
    /// The number of attempts refused by the transport.
    pub deliveries_refused: u64,
    /// The number of attempts whose delivery did not finish inside the
    /// publication's own timeout.
    ///
    pub deliveries_timed_out: u64,
    /// The number of targets the publication skipped for want of an
    /// established session.
    ///
    /// The publication prefers a peer it is already connected
    /// to, and the targets it skipped for want of one are counted here,
    /// so the preference is visible rather than silent.
    pub skipped_no_session: u64,
    /// The number of attempts cancelled before they completed.
    pub cancelled: u64,
    /// The number of publications the network acknowledged.
    ///
    /// An acknowledgement is a **separate** fact from a delivery.
    /// A store the transport accepted is not a record the network holds.
    pub confirmed: u64,
    /// The number of acknowledgements that matched no live attempt.
    ///
    /// An unmatched acknowledgement is refused and counted under
    /// its own reason. It never confirms anything and is never dropped
    /// silently.
    pub unmatched: u64,
    /// The number of publication batches asked beyond the first.
    ///
    /// A batch that the network did not acknowledge within the
    /// reference's confirmation timeout is followed by the next batch.
    pub retries: u64,
    /// The number of cycles that reached the reference's bound without an
    /// acknowledgement.
    ///
    /// The cycle ends and the next period starts a fresh one.
    pub cycles_exhausted: u64,
}

/// The outcome of one inbound acknowledgement.
///
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PublicationConfirmation {
    /// The acknowledgement matched a live attempt.
    Confirmed {
        /// The request identifier of the confirmed attempt.
        request_id: u64,
    },
    /// The acknowledgement matched no live attempt, and was refused.
    Unmatched,
}

/// Correlates one inbound `DeliveryStatus` with the live attempts.
///
/// This is the runtime-neutral seam between the inbound path
/// and the correlator. An acknowledgement whose token matches no live
/// attempt is **refused** — it confirms nothing, and it is reported as
/// [`PublicationConfirmation::Unmatched`] so the caller can count it under
/// its own reason rather than drop it.
pub fn confirm_publication(
    coordinator: &mut PublicationCoordinator,
    message_id: u32,
) -> PublicationConfirmation {
    match coordinator.correlate_delivery_status(message_id) {
        Ok(correlation) => PublicationConfirmation::Confirmed {
            request_id: correlation.request_id,
        },
        Err(_) => PublicationConfirmation::Unmatched,
    }
}

/// One publication cycle: the ladder of batches a single publication
/// makes.
///
/// The reference asks one floodfill at a time, waits
/// `ROUTER_INFO_CONFIRMATION_TIMEOUT` milliseconds for the answer, and asks
/// the next closest one if the answer has not arrived
/// (`libi2pd/RouterContext.cpp:1560`). This tree asks a **batch** at a
/// time -- the fan-out of three -- so the batch is the ladder's
/// rung. The targets already asked are the cycle's **exclusion set**, and
/// a target is never asked twice in one cycle.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RouterInfoPublicationCycle {
    asked: Vec<RouterHash>,
    deadline_ms: Option<u64>,
    /// The number of batches the cycle has asked.
    batches: usize,
    /// Whether a cycle is running.
    ///
    /// A running cycle holds the publication: the periodic tick does not
    /// start a second one over it, and a cycle that is halted keeps its
    /// exclusion set so the targets it asked can be counted.
    active: bool,
}

impl RouterInfoPublicationCycle {
    /// The targets the cycle has already asked.
    pub fn asked(&self) -> &[RouterHash] {
        &self.asked
    }

    /// The confirmation deadline, if a batch is awaited.
    pub const fn deadline_ms(&self) -> Option<u64> {
        self.deadline_ms
    }

    /// The number of batches the cycle has asked.
    pub const fn batches(&self) -> usize {
        self.batches
    }

    /// Whether a cycle is running.
    pub const fn active(&self) -> bool {
        self.active
    }
}

/// The cycle's next step.
///
/// The decision is **runtime-neutral**. It reads the store and
/// the cycle's own state and never a clock, so the whole retry decision is
/// provable without a socket, a wall clock or a sleep.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RouterInfoPublicationStep {
    /// The batch to ask: the closest eligible targets the cycle has not
    /// already asked.
    Ask(Vec<RouterHash>),
    /// The cycle reached the reference's bound of asked targets.
    ///
    /// The cycle ends, and the next period starts a fresh one.
    Exhausted,
    /// No eligible target is left that the cycle has not already asked.
    ///
    /// The cycle ends, and the next period starts a fresh one.
    NoTarget,
}

/// Whether a record may be published.
///
/// A record older than the netdb's acceptance window is refused.
/// The network would not accept it, so publishing it wastes a delivery and
/// hides the fault. A record dated too far in the future is refused for the
/// same reason: the netdb rejects it too.
///
/// The rule is **runtime-neutral**: it takes the record's bytes and a clock
/// reading, and never reads a clock itself.
pub fn record_is_publishable(encoded: &[u8], now_ms: u64) -> bool {
    let Ok(info) = i2pr_proto::RouterInfo::decode(encoded, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
    else {
        return false;
    };
    let published = info.published().as_millis();
    now_ms.saturating_sub(published) <= PUBLICATION_MAX_RECORD_AGE_MS
        && published <= now_ms.saturating_add(PUBLICATION_MAX_FUTURE_SKEW_MS)
}

/// Whether the record carries a direct SSU2 address.
///
/// A direct address has a host and a port. An introducer-only address
/// and an address-less record do not, and the publisher waits on the
/// 10-second initial interval instead of walking fifteen floodfills.
pub fn record_has_direct_ssu2_address(encoded: &[u8]) -> bool {
    direct_ssu2_hosts(encoded)
        .iter()
        .any(|host| !host.is_empty())
}

/// Whether the record may be sent as a direct-address store.
///
/// A globally routable host is publishable: that is the peer-test
/// observation. A loopback or private host is publishable only when the
/// operator set `publish_bound_address`. Until one of those is true the
/// publisher waits on the 10-second initial interval.
pub fn record_has_publishable_direct_address(encoded: &[u8], publish_bound_address: bool) -> bool {
    direct_ssu2_hosts(encoded)
        .iter()
        .any(|host| match host.parse::<std::net::IpAddr>() {
            Ok(ip) if i2pr_runtime::is_globally_routable_unicast(ip) => true,
            Ok(_) => publish_bound_address,
            Err(_) => false,
        })
}

fn direct_ssu2_hosts(encoded: &[u8]) -> Vec<String> {
    let Ok(info) = i2pr_proto::RouterInfo::decode(encoded, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
    else {
        return Vec::new();
    };
    info.addresses()
        .iter()
        .filter(|address| address.transport_style() == "SSU2")
        .filter_map(|address| {
            let host = address.options().get("host")?;
            let port = address.options().get("port")?;
            if host.is_empty() || port.is_empty() {
                None
            } else {
                Some(host.to_owned())
            }
        })
        .collect()
}

/// The runtime-neutral publication schedule.
///
/// The schedule owns the period, the last attempt's clock reading, and the
/// counters. It never reads a clock: the caller passes `now_ms`, so the
/// whole schedule is provable with an explicit time.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RouterInfoPublicationSchedule {
    period_ms: u64,
    last_attempt_ms: Option<u64>,
    /// Set while the installed record has no direct SSU2 address.
    ///
    /// The next check is then [`PUBLICATION_INITIAL_INTERVAL_MS`], and
    /// the fifteen-target cycle is not started.
    awaiting_direct_address: bool,
    counters: RouterInfoPublicationCounters,
}

impl RouterInfoPublicationSchedule {
    /// Constructs a schedule with the given period.
    pub fn new(period_ms: u64) -> Self {
        Self {
            period_ms,
            last_attempt_ms: None,
            awaiting_direct_address: false,
            counters: RouterInfoPublicationCounters::default(),
        }
    }

    /// The schedule's period, in milliseconds.
    pub const fn period_ms(&self) -> u64 {
        self.period_ms
    }

    /// Whether a publication is due at `now_ms`.
    ///
    /// The first publication is due at the schedule's own start: a router
    /// that has a record to publish should publish it, not sit on it for a
    /// period. After that, a publication is due exactly one period after
    /// the last attempt.
    pub fn is_due(&self, now_ms: u64) -> bool {
        let period = if self.awaiting_direct_address {
            PUBLICATION_INITIAL_INTERVAL_MS
        } else {
            self.period_ms
        };
        match self.last_attempt_ms {
            None => true,
            Some(last) => now_ms.saturating_sub(last) >= period,
        }
    }

    /// Remembers that the installed record has no direct SSU2 address.
    ///
    /// The fifteen-target cycle is not started. The next check is the
    /// 10-second initial interval.
    pub fn note_awaiting_direct_address(&mut self, now_ms: u64) {
        self.last_attempt_ms = Some(now_ms);
        self.awaiting_direct_address = true;
    }

    /// Whether the schedule is waiting for a direct SSU2 address.
    pub const fn awaiting_direct_address(&self) -> bool {
        self.awaiting_direct_address
    }

    /// The schedule's counters, mutably.
    pub const fn counters_mut(&mut self) -> &mut RouterInfoPublicationCounters {
        &mut self.counters
    }

    /// Records one inbound acknowledgement.
    ///
    /// A confirmed acknowledgement and an unmatched one are
    /// counted under their own reasons, and neither is counted as a
    /// publication.
    pub fn record_confirmation(&mut self, outcome: PublicationConfirmation) {
        match outcome {
            PublicationConfirmation::Confirmed { .. } => {
                self.counters.confirmed = self.counters.confirmed.saturating_add(1);
            }
            PublicationConfirmation::Unmatched => self.record_unmatched(),
        }
    }

    /// Records one acknowledgement that matched no live attempt.
    ///
    /// An acknowledgement the publication's task could not even
    /// hand over -- because the bounded channel was full -- is refused and
    /// counted under the **same** reason, so it is never dropped
    /// silently.
    pub fn record_unmatched(&mut self) {
        self.counters.unmatched = self.counters.unmatched.saturating_add(1);
    }

    /// Records a count of acknowledgements that matched no live attempt.
    ///
    /// The publication's task folds in the acknowledgements the
    /// bounded handoff could not take, and they are refused under the
    /// **same** reason as one that names no live attempt.
    pub fn record_unmatched_count(&mut self, count: u64) {
        self.counters.unmatched = self.counters.unmatched.saturating_add(count);
    }

    /// Records the targets the publication skipped for want of an
    /// established session.
    ///
    pub fn record_skipped_no_session(&mut self, skipped: usize) {
        let skipped = u64::try_from(skipped).unwrap_or(u64::MAX);
        self.counters.skipped_no_session = self.counters.skipped_no_session.saturating_add(skipped);
    }

    /// Records a cancelled publication.
    ///
    /// The cancellation is counted under its own reason, and it
    /// is **not** an attempt -- the period is not moved by a cancellation.
    pub fn record_cancelled(&mut self) {
        self.count_attempt(RouterInfoPublicationOutcome::Cancelled);
    }

    /// Records one attempt and its outcome.
    ///
    /// The attempt is counted whatever its outcome, so a refusal is
    /// visible rather than silent, and the next attempt is one period
    /// after this one.
    pub fn record(&mut self, now_ms: u64, outcome: RouterInfoPublicationOutcome) {
        self.last_attempt_ms = Some(now_ms);
        self.awaiting_direct_address = false;
        self.count_attempt(outcome);
    }

    /// Records one **retry** and its outcome.
    ///
    /// A retry is an attempt, so it is counted under its own
    /// outcome like any other. The **period is not moved**: the reference
    /// arms its publish timer once, at the cycle's start
    /// (`libi2pd/RouterContext.cpp:1470-1476`), so the next period is
    /// anchored to the cycle and not to the last rung of the ladder.
    pub fn record_retry(&mut self, outcome: RouterInfoPublicationOutcome) {
        self.count_attempt(outcome);
    }

    /// Counts one attempt under its own outcome.
    fn count_attempt(&mut self, outcome: RouterInfoPublicationOutcome) {
        self.counters.attempts = self.counters.attempts.saturating_add(1);
        match outcome {
            RouterInfoPublicationOutcome::Published { .. } => {
                self.counters.published = self.counters.published.saturating_add(1);
            }
            RouterInfoPublicationOutcome::RefusedNoLocalRecord => {
                self.counters.refused_no_local_record =
                    self.counters.refused_no_local_record.saturating_add(1);
            }
            RouterInfoPublicationOutcome::RefusedNoTarget => {
                self.counters.refused_no_target = self.counters.refused_no_target.saturating_add(1);
            }
            RouterInfoPublicationOutcome::RefusedStaleRecord => {
                self.counters.refused_stale_record =
                    self.counters.refused_stale_record.saturating_add(1);
            }
            RouterInfoPublicationOutcome::DeliveryRefused { .. } => {
                self.counters.deliveries_refused =
                    self.counters.deliveries_refused.saturating_add(1);
            }
            RouterInfoPublicationOutcome::DeliveryTimedOut { .. } => {
                self.counters.deliveries_timed_out =
                    self.counters.deliveries_timed_out.saturating_add(1);
            }
            RouterInfoPublicationOutcome::Cancelled => {
                self.counters.cancelled = self.counters.cancelled.saturating_add(1);
            }
        }
    }

    /// The counted outcomes.
    pub const fn counters(&self) -> RouterInfoPublicationCounters {
        self.counters
    }

    /// The clock reading of the last attempt, if there was one.
    pub const fn last_attempt_ms(&self) -> Option<u64> {
        self.last_attempt_ms
    }
}

/// The closest floodfills that may receive one publication.
///
/// The rule is the reference's and the coordinator's: the routing key is
/// **our own** hash, our own hash is excluded, and every candidate goes
/// through the API-version floor. The refusal counts travel with
/// the answer, so a publication that was refused by the version gate is
/// distinguishable from one that found no floodfill at all.
pub fn publication_targets(
    store: &RouterInfoStore,
    local_hash: &RouterHash,
    policy: &LookupPolicy,
) -> VersionGatedFloodfillSelection {
    select_version_gated_floodfills(store, local_hash, &[*local_hash], policy)
}

/// The publication's selection, with the cycle's exclusion set.
///
/// The targets a cycle has already asked are excluded, so a
/// target is never asked twice in one cycle. The version gate is the same
/// function, so the API-version floor holds for every target of
/// every batch.
pub fn publication_targets_excluding(
    store: &RouterInfoStore,
    local_hash: &RouterHash,
    excluded: &[RouterHash],
    policy: &LookupPolicy,
) -> VersionGatedFloodfillSelection {
    let mut exclusions = Vec::with_capacity(excluded.len() + 1);
    exclusions.push(*local_hash);
    exclusions.extend_from_slice(excluded);
    select_version_gated_floodfills(store, local_hash, &exclusions, policy)
}

/// The publication's selection drawn from the operator's lab set.
///
/// Same exclusions, same policy ceiling, same API-version gate as the floodfill
/// form; only the candidate set differs, and it is the operator's own list.
pub fn publication_lab_targets_excluding(
    store: &RouterInfoStore,
    local_hash: &RouterHash,
    excluded: &[RouterHash],
    policy: &LookupPolicy,
    allowed: &[RouterHash],
) -> VersionGatedFloodfillSelection {
    let mut exclusions = Vec::with_capacity(excluded.len() + 1);
    exclusions.push(*local_hash);
    exclusions.extend_from_slice(excluded);
    select_version_gated_lab_targets(store, local_hash, &exclusions, policy, allowed)
}

/// The publication's batch, with the established-session preference
/// applied.
///
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RouterInfoPublicationPreference {
    /// The targets to ask: the ones holding an established session, in the
    /// selection's own order.
    pub targets: Vec<RouterHash>,
    /// The number of targets skipped for want of an established session.
    pub skipped: usize,
}

/// Applies the established-session preference to one batch.
///
/// I2pd's `IsConnected`
/// (`libi2pd/RouterContext.cpp:1502-1521`) and Java's `isEstablished`
/// (`router/java/src/net/i2p/router/networkdb/kademlia/StoreJob.java:392-410`)
/// both prefer a peer the router is already connected to, because that is
/// the peer whose send needs no handshake. i2pr applies the same
/// preference **on top of** the version-gated closeness selection, so the
/// selection's own rule is unchanged.
///
/// The rule is runtime-neutral: it reads the batch and the established set
/// and never a clock, a socket or a session.
pub fn prefer_established_sessions(
    targets: &[RouterHash],
    established: &[Hash],
) -> RouterInfoPublicationPreference {
    let mut preferred = Vec::with_capacity(targets.len());
    let mut skipped = 0usize;
    for target in targets {
        if established.contains(target.as_hash()) {
            preferred.push(*target);
        } else {
            skipped = skipped.saturating_add(1);
        }
    }
    RouterInfoPublicationPreference {
        targets: preferred,
        skipped,
    }
}

/// The plan for one publication: the targets and the store, or the refusal.
///
/// The plan is built **before** anything is sent, so a publication that
/// cannot happen is refused rather than half-performed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RouterInfoPublicationPlan {
    /// The publication may go ahead.
    Publish {
        /// The targets, nearest first, bounded by [`PUBLICATION_FLOODFILLS`].
        targets: Vec<RouterHash>,
        /// The encoded RouterInfo the publication publishes.
        ///
        /// The plan names the **record**, not the store message.
        /// The store message is composed by the correlator, once per
        /// target, with that target's own minted reply token.
        record: Vec<u8>,
    },
    /// The publication is refused, with the reason.
    Refused(RouterInfoPublicationOutcome),
}

impl RouterInfoPublicationPlan {
    /// Builds the publication plan for a named target set and record.
    ///
    /// The plan names the **record**, not the store message. The
    /// store message is composed by the correlator, once per target, with
    /// that target's own minted reply token.
    pub fn publish(targets: Vec<RouterHash>, record: Vec<u8>) -> Self {
        Self::Publish { targets, record }
    }
}

impl RouterInfoPublicationPlan {
    /// The plan's refusal, if it is a refusal.
    pub const fn refusal(&self) -> Option<RouterInfoPublicationOutcome> {
        match self {
            Self::Publish { .. } => None,
            Self::Refused(outcome) => Some(*outcome),
        }
    }

    /// The plan's targets, if it may go ahead.
    pub fn targets(&self) -> &[RouterHash] {
        match self {
            Self::Publish { targets, .. } => targets,
            Self::Refused(_) => &[],
        }
    }
}

/// The router's own publication owner.
///
/// The owner holds the schedule, the router's own hash, and the policy
/// the selection uses. It builds a **plan**; putting the plan on the wire
/// is [`publish_router_info`]'s job, so the same owner serves the
/// service product's one-shot publication and the router-level refresh.
#[derive(Clone, Debug)]
pub struct RouterInfoPublicationOwner {
    schedule: RouterInfoPublicationSchedule,
    local_hash: RouterHash,
    policy: LookupPolicy,
    /// The correlator that mints the reply token, composes the
    /// store message and holds the bounded attempt book.
    coordinator: PublicationCoordinator,
    /// The cycle -- the exclusion set of the targets already
    /// asked, and the confirmation deadline.
    cycle: RouterInfoPublicationCycle,
    /// The **cycle's record** -- the bytes every rung of the cycle
    /// publishes.
    ///
    /// The record is set once, at the cycle's start, by the composition
    /// root, which re-dates and re-signs it before the first batch goes out
    /// (decision **D1**). Every rung then publishes *this* record rather
    /// than reading a copy back out of the runtime, so the cycle's record
    /// cannot change under it -- and the correlator's registered record
    /// stays the record the acknowledgement names.
    cycle_record: Option<Vec<u8>>,
    /// The operator's authorized lab peers, used as a publication
    /// target **fallback** when the network supplied no floodfill at all.
    ///
    /// Empty on every router that has not listed peers, which is every router
    /// outside an authorized lab, and the fallback is not consulted then.
    lab_targets: Vec<RouterHash>,
}

impl RouterInfoPublicationOwner {
    /// Constructs an owner for the router's own hash.
    pub fn new(local_hash: RouterHash, period_ms: u64) -> Self {
        Self {
            schedule: RouterInfoPublicationSchedule::new(period_ms),
            local_hash,
            policy: LookupPolicy::default(),
            coordinator: PublicationCoordinator::new(LookupPolicy::default()),
            cycle: RouterInfoPublicationCycle::default(),
            cycle_record: None,
            lab_targets: Vec::new(),
        }
    }

    /// Installs the operator's authorized lab peers.
    ///
    /// The set is a **fallback** target list, not a preference: a real
    /// version-gated floodfill always wins, and the set is consulted only when
    /// the network supplied no target. A listed peer that this router holds no
    /// record for is not a candidate, so the key never fabricates a target.
    #[must_use]
    pub fn with_lab_targets(mut self, lab_targets: Vec<RouterHash>) -> Self {
        self.lab_targets = lab_targets;
        self
    }

    /// The lab peers this owner was given.
    pub fn lab_targets(&self) -> &[RouterHash] {
        &self.lab_targets
    }

    /// Sets the **cycle's record**: the bytes every rung of the cycle
    /// publishes.
    ///
    /// The composition root calls this once, at the cycle's start,
    /// with the record it has just re-dated and re-signed. The rungs read it
    /// back through `cycle_record`, so the cycle's record is decided once
    /// and cannot change under the cycle.
    ///
    /// `None` is a real answer: a router with no record has nothing to
    /// publish, and the publication is refused under its own reason rather
    /// than an empty record being sent.
    pub fn set_cycle_record(&mut self, record: Option<Vec<u8>>) {
        self.cycle_record = record;
    }

    /// The **cycle's record**, if the cycle has one.
    ///
    /// This is what every rung of the cycle publishes. It is
    /// `None` before the cycle's first batch, and a publication with no
    /// cycle record is refused under its own reason rather than published
    /// from some other copy.
    pub fn cycle_record(&self) -> Option<&[u8]> {
        self.cycle_record.as_deref()
    }

    /// The owner's correlator, mutably.
    ///
    /// The correlator owns the minted tokens and the bounded
    /// attempt book, so the publication's delivery outcomes and the
    /// inbound acknowledgements are recorded in one place.
    pub fn coordinator_mut(&mut self) -> &mut PublicationCoordinator {
        &mut self.coordinator
    }

    /// Correlates one inbound acknowledgement with the live attempts.
    ///
    /// An acknowledgement that matches no live attempt is
    /// refused and counted under its own reason. It never confirms
    /// anything, and it is never dropped silently.
    pub fn confirm(&mut self, message_id: u32) -> PublicationConfirmation {
        let outcome = confirm_publication(&mut self.coordinator, message_id);
        self.schedule.record_confirmation(outcome);
        if matches!(outcome, PublicationConfirmation::Confirmed { .. }) {
            // A confirmation ends the cycle. The reference clears
            // its exclusion set and schedules the next publish at the full
            // interval (`libi2pd/RouterContext.cpp:1321-1328`).
            self.end_cycle();
        }
        outcome
    }

    /// The owner's schedule.
    pub const fn schedule(&self) -> &RouterInfoPublicationSchedule {
        &self.schedule
    }

    /// The owner's schedule, mutably, so an outcome can be recorded.
    pub fn schedule_mut(&mut self) -> &mut RouterInfoPublicationSchedule {
        &mut self.schedule
    }

    /// The router's own hash.
    pub const fn local_hash(&self) -> &RouterHash {
        &self.local_hash
    }

    /// Whether a publication is due at `now_ms`.
    pub fn is_due(&self, now_ms: u64) -> bool {
        self.schedule.is_due(now_ms)
    }

    /// Starts a publication cycle, if none is in progress.
    ///
    /// A cycle is the ladder of batches one publication makes.
    /// Only one cycle is in progress at a time, and a cycle that is already
    /// running is **left alone** -- the periodic tick must not start a
    /// second one over the first.
    pub fn begin_cycle(&mut self) -> bool {
        if self.cycle_in_progress() {
            return false;
        }
        self.cycle = RouterInfoPublicationCycle::default();
        self.cycle.active = true;
        true
    }

    /// Whether a cycle is in progress.
    pub const fn cycle_in_progress(&self) -> bool {
        self.cycle.active
    }

    /// The cycle's state.
    pub const fn cycle(&self) -> &RouterInfoPublicationCycle {
        &self.cycle
    }

    /// Whether the cycle reached the reference's bound of asked targets.
    pub fn cycle_reached_bound(&self) -> bool {
        self.cycle.asked.len() >= PUBLICATION_CYCLE_TARGETS
    }

    /// The cycle's next step.
    ///
    /// The step is runtime-neutral -- it reads the store and the
    /// cycle's own state, and never a clock -- so the whole retry decision
    /// is provable without a socket, a wall clock or a sleep.
    pub fn cycle_step(&self, store: &RouterInfoStore) -> RouterInfoPublicationStep {
        if self.cycle_reached_bound() {
            return RouterInfoPublicationStep::Exhausted;
        }
        match self.cycle_batch(store) {
            Some(targets) => RouterInfoPublicationStep::Ask(targets),
            None => RouterInfoPublicationStep::NoTarget,
        }
    }

    /// The next batch of targets for the cycle.
    ///
    /// `None` when the cycle has reached the reference's bound, or when no
    /// eligible target is left that the cycle has not already asked.
    pub fn cycle_batch(&self, store: &RouterInfoStore) -> Option<Vec<RouterHash>> {
        if self.cycle_reached_bound() {
            return None;
        }
        let remaining = PUBLICATION_CYCLE_TARGETS - self.cycle.asked.len();
        let selection =
            publication_targets_excluding(store, &self.local_hash, &self.cycle.asked, &self.policy);
        let admission = crate::ssu2_admission::admit_ssu2_dial_targets(store, selection.targets());
        let mut targets: Vec<RouterHash> = admission
            .targets
            .into_iter()
            .take(PUBLICATION_FLOODFILLS)
            .take(remaining)
            .collect();
        // The lab set is a **fallback**, never a displacement. It is
        // consulted only when the network supplied no target at all, so a real
        // floodfill always wins and this rule cannot narrow the search. Every
        // lab candidate still passes the same API-version gate.
        if targets.is_empty() && !self.lab_targets.is_empty() {
            targets = publication_lab_targets_excluding(
                store,
                &self.local_hash,
                &self.cycle.asked,
                &self.policy,
                &self.lab_targets,
            )
            .targets()
            .iter()
            .copied()
            .take(PUBLICATION_FLOODFILLS)
            .take(remaining)
            .collect();
        }
        if targets.is_empty() {
            None
        } else {
            Some(targets)
        }
    }

    /// Records a batch that was sent, and arms the confirmation deadline.
    ///
    /// The deadline is the reference's
    /// `ROUTER_INFO_CONFIRMATION_TIMEOUT` from the moment the batch went
    /// out (`libi2pd/RouterContext.h:37`).
    pub fn record_batch(&mut self, now_ms: u64, targets: &[RouterHash]) {
        if targets.is_empty() {
            // Nothing was asked, so nothing is awaited.
            return;
        }
        for target in targets {
            if !self.cycle.asked.contains(target) {
                self.cycle.asked.push(*target);
            }
        }
        if self.cycle.batches > 0 {
            let retries = self.schedule.counters().retries.saturating_add(1);
            self.schedule.counters_mut().retries = retries;
        }
        self.cycle.batches = self.cycle.batches.saturating_add(1);
        self.cycle.deadline_ms = Some(now_ms.saturating_add(PUBLICATION_CONFIRMATION_TIMEOUT_MS));
        self.cycle.active = true;
    }

    /// Whether the awaited confirmation's deadline has passed.
    pub fn cycle_expired(&self, now_ms: u64) -> bool {
        match self.cycle.deadline_ms {
            Some(deadline) => now_ms >= deadline,
            None => false,
        }
    }

    /// Abandons the awaited batch, so the next one may be asked.
    ///
    /// A batch the network did not acknowledge within the
    /// reference's timeout is followed by the next batch, and a batch the
    /// transport refused is followed at once. The **retry** itself is
    /// counted when the next batch is asked, not here, so the counter
    /// counts batches and not abandonments.
    pub fn abandon_batch(&mut self, now_ms: u64) -> bool {
        if self.cycle.deadline_ms.is_none() {
            return false;
        }
        self.cycle.deadline_ms = Some(now_ms);
        true
    }

    /// Ends the cycle: the next period starts a fresh one.
    ///
    /// A confirmation ends the cycle -- the reference clears its
    /// exclusion set and schedules the next publish at the full interval
    /// (`libi2pd/RouterContext.cpp:1321-1328`).
    pub fn end_cycle(&mut self) {
        self.cycle = RouterInfoPublicationCycle::default();
    }

    /// Halts the cycle, keeping the targets it asked for the record.
    ///
    /// A cycle that reached the reference's bound, or one with
    /// no eligible target left, is over. Its exclusion set is **kept** so
    /// the targets it asked can be counted, and the next period starts a
    /// fresh cycle.
    pub fn halt_cycle(&mut self) {
        self.cycle.deadline_ms = None;
        self.cycle.active = false;
    }

    /// Records that a cycle reached the reference's bound without an
    /// acknowledgement.
    pub fn record_cycle_exhausted(&mut self) {
        self.schedule.counters_mut().cycles_exhausted =
            self.schedule.counters().cycles_exhausted.saturating_add(1);
    }

    /// Plans one publication.
    ///
    /// `local_record` is the router's own installed RouterInfo. Without it
    /// there is nothing to publish, and the plan says so.
    pub fn plan(
        &self,
        store: &RouterInfoStore,
        local_record: Option<&[u8]>,
    ) -> RouterInfoPublicationPlan {
        let Some(record) = local_record else {
            return RouterInfoPublicationPlan::Refused(
                RouterInfoPublicationOutcome::RefusedNoLocalRecord,
            );
        };
        let selection = publication_targets(store, &self.local_hash, &self.policy);
        let admission = crate::ssu2_admission::admit_ssu2_dial_targets(store, selection.targets());
        let targets: Vec<RouterHash> = admission
            .targets
            .into_iter()
            .take(PUBLICATION_FLOODFILLS)
            .collect();
        if targets.is_empty() {
            return RouterInfoPublicationPlan::Refused(
                RouterInfoPublicationOutcome::RefusedNoTarget,
            );
        }
        RouterInfoPublicationPlan::Publish {
            targets,
            record: record.to_vec(),
        }
    }
}

/// Republishes the router's own RouterInfo, once, and records the outcome.
///
/// This is the router-level refresh: it does **not** depend on a service
/// tunnel being provisioned, so a router whose only job is to be a DHT
/// member is still findable.
///
/// The selection and the records are read under the bootstrap's lock and
/// the lock is **released** before anything is sent: a publication that
/// dials a peer can take seconds, and the bootstrap must not be held for
/// that long.
#[allow(clippy::too_many_arguments)]
pub async fn refresh_router_info<R: RngCore>(
    owner: &mut RouterInfoPublicationOwner,
    ssu2_handle: &crate::router_i2np::Ssu2PublicationHandle,
    bootstrap: Option<&Arc<Mutex<crate::bootstrap::Bootstrap>>>,
    dial_timeout: Duration,
    qualification_profile: crate::config::Ssu2QualificationProfile,
    public_dial: bool,
    rng: &mut R,
    cancellation: &i2pr_runtime::CancellationToken,
    clock: &PublicationClock,
) -> RouterInfoPublicationOutcome {
    // The attempt's clock reading is taken **before** the send,
    // so the period stays anchored to the attempt and not to the moment
    // the delivery finished.
    let attempt_ms = clock();
    // The record is the **cycle's** record, read from the owner,
    // so the first batch and every rung publish the same bytes.
    let local_record = owner.cycle_record().map(<[u8]>::to_vec);
    let outcome = publish_once(
        owner,
        ssu2_handle,
        bootstrap,
        local_record,
        dial_timeout,
        qualification_profile,
        public_dial,
        rng,
        cancellation,
        clock,
    )
    .await;
    owner.schedule_mut().record(attempt_ms, outcome);
    outcome
}

/// Advances the publication cycle: asks the next batch when the awaited
/// confirmation's deadline has passed.
///
/// The reference asks the next closest floodfill every
/// `ROUTER_INFO_CONFIRMATION_TIMEOUT` milliseconds
/// (`libi2pd/RouterContext.cpp:1560`) until one of them acknowledges
/// (`libi2pd/RouterContext.cpp:1321-1328`) or the exclusion set reaches
/// its bound (`libi2pd/RouterContext.h:38`).
#[allow(clippy::too_many_arguments)]
pub async fn advance_publication_cycle<R: RngCore>(
    owner: &mut RouterInfoPublicationOwner,
    ssu2_handle: &crate::router_i2np::Ssu2PublicationHandle,
    bootstrap: Option<&Arc<Mutex<crate::bootstrap::Bootstrap>>>,
    dial_timeout: Duration,
    qualification_profile: crate::config::Ssu2QualificationProfile,
    public_dial: bool,
    rng: &mut R,
    cancellation: &i2pr_runtime::CancellationToken,
    clock: &PublicationClock,
) -> Option<RouterInfoPublicationOutcome> {
    if !owner.cycle_in_progress() {
        // Nothing is awaited, so there is no ladder to advance, no attempt
        // is made, and no counter moves.
        return None;
    }
    let attempt_ms = clock();
    // The rung publishes the **cycle's** record, read from the
    // owner. A rung never reads a copy back out of the runtime, so the
    // record the correlator registered at the cycle's start is still the
    // record this rung publishes.
    let local_record = owner.cycle_record().map(<[u8]>::to_vec);
    // The awaited batch is abandoned; the next one is asked.
    owner.abandon_batch(attempt_ms);
    let outcome = publish_once(
        owner,
        ssu2_handle,
        bootstrap,
        local_record,
        dial_timeout,
        qualification_profile,
        public_dial,
        rng,
        cancellation,
        clock,
    )
    .await;
    // A retry is an attempt, but the **period is not moved**: the
    // reference arms its publish timer once, at the cycle's start
    // (`libi2pd/RouterContext.cpp:1470-1476`).
    owner.schedule_mut().record_retry(outcome);
    Some(outcome)
}

/// Publishes once, without touching the schedule.
///
/// This is where the cycle learns what the attempt's outcome
/// means for it. A batch that went **out** is awaited -- the confirmation
/// deadline is armed and the ladder waits for the answer. A **refused**
/// delivery is abandoned at once, so the next batch is asked without waiting
/// out the timeout. **Anything else** means the cycle cannot proceed, so it
/// is halted: a cycle that is running with nothing to await would never
/// advance, and it would hold the next period's cycle out.
#[allow(clippy::too_many_arguments)]
async fn publish_once<R: RngCore>(
    owner: &mut RouterInfoPublicationOwner,
    ssu2_handle: &crate::router_i2np::Ssu2PublicationHandle,
    bootstrap: Option<&Arc<Mutex<crate::bootstrap::Bootstrap>>>,
    local_record: Option<Vec<u8>>,
    dial_timeout: Duration,
    qualification_profile: crate::config::Ssu2QualificationProfile,
    public_dial: bool,
    rng: &mut R,
    cancellation: &i2pr_runtime::CancellationToken,
    clock: &PublicationClock,
) -> RouterInfoPublicationOutcome {
    // A record the network would refuse is never published. The
    // refusal is counted under its own reason, so the fault is visible
    // rather than silent, and it ends the cycle through the same decision
    // every other refusal uses.
    let stale = match local_record.as_ref() {
        Some(record) => !record_is_publishable(record, clock()),
        None => false,
    };
    let outcome = if stale {
        RouterInfoPublicationOutcome::RefusedStaleRecord
    } else {
        publish_once_inner(
            owner,
            ssu2_handle,
            bootstrap,
            local_record,
            dial_timeout,
            qualification_profile,
            public_dial,
            rng,
            cancellation,
            clock,
        )
        .await
    };
    match outcome {
        RouterInfoPublicationOutcome::Published { .. } => {}
        RouterInfoPublicationOutcome::DeliveryRefused { .. }
        | RouterInfoPublicationOutcome::DeliveryTimedOut { .. } => {
            // A delivery that was refused, or that did not
            // finish inside the publication's own timeout, is abandoned at
            // once, so the ladder moves to the next target.
            owner.abandon_batch(clock());
        }
        _ => owner.halt_cycle(),
    }
    outcome
}

/// The attempt itself, without touching the cycle's outcome.
#[allow(clippy::too_many_arguments)]
async fn publish_once_inner<R: RngCore>(
    owner: &mut RouterInfoPublicationOwner,
    ssu2_handle: &crate::router_i2np::Ssu2PublicationHandle,
    bootstrap: Option<&Arc<Mutex<crate::bootstrap::Bootstrap>>>,
    local_record: Option<Vec<u8>>,
    dial_timeout: Duration,
    qualification_profile: crate::config::Ssu2QualificationProfile,
    public_dial: bool,
    rng: &mut R,
    cancellation: &i2pr_runtime::CancellationToken,
    clock: &PublicationClock,
) -> RouterInfoPublicationOutcome {
    let Some(local_record) = local_record else {
        return RouterInfoPublicationOutcome::RefusedNoLocalRecord;
    };
    let Some(bootstrap) = bootstrap else {
        return RouterInfoPublicationOutcome::RefusedNoTarget;
    };
    let local_hash = *owner.local_hash();
    // The peers the router is already connected to are read
    // **outside** the store's lock: the reading is the runtime's own, and
    // the store must not be held for it.
    let established = ssu2_handle.established_peer_hashes();
    let (attempts, records, targets) = {
        let Ok(guard) = bootstrap.lock() else {
            return RouterInfoPublicationOutcome::RefusedNoTarget;
        };
        // The batch is the cycle's next set of targets, and the
        // targets the cycle has already asked are excluded from it.
        let targets = match owner.cycle_step(guard.store()) {
            RouterInfoPublicationStep::Ask(targets) => targets,
            // Either the cycle reached the reference's bound, or no
            // eligible target is left that the cycle has not already
            // asked. Either way the cycle is over, and the next period
            // starts a fresh one.
            RouterInfoPublicationStep::Exhausted => {
                owner.record_cycle_exhausted();
                return RouterInfoPublicationOutcome::RefusedNoTarget;
            }
            RouterInfoPublicationStep::NoTarget => {
                return RouterInfoPublicationOutcome::RefusedNoTarget;
            }
        };
        // The publication **prefers** a peer it is already
        // connected to, and counts the targets it skipped for want of
        // one.
        //
        // i2pr installs no exploratory tunnel, so the direct route is the
        // only route it has. When **no** target of the batch holds a
        // session, the batch is asked anyway and the direct route
        // establishes the session under the publication's own bounded
        // delivery timeout.
        let preference = prefer_established_sessions(&targets, &established);
        let (targets, skipped) = if preference.targets.is_empty() {
            (targets, 0usize)
        } else {
            (preference.targets, preference.skipped)
        };
        owner.schedule_mut().record_skipped_no_session(skipped);
        let plan = RouterInfoPublicationPlan::publish(targets.clone(), local_record.clone());
        let records = targets
            .iter()
            .filter_map(|hash| {
                guard
                    .store()
                    .get(hash)
                    .cloned()
                    .map(|record| (*hash, record))
            })
            .collect::<Vec<_>>();
        let attempts = begin_attempts(owner.coordinator_mut(), local_hash, &plan, guard.store());
        (attempts, records, targets)
    };
    let outcome = publish_router_info(
        owner.coordinator_mut(),
        &attempts,
        &records,
        ssu2_handle,
        dial_timeout,
        qualification_profile,
        public_dial,
        rng,
        cancellation,
    )
    .await;
    // The deadline is armed from the moment the batch went out.
    // The reading is the one taken **after** the send, exactly as the
    // reference arms its resend timer after the publish returns
    // (`libi2pd/RouterContext.cpp:1476`). A batch the transport refused is
    // abandoned at once rather than waiting out the timeout.
    owner.record_batch(clock(), &targets);
    outcome
}

/// The attempts of one publication, begun against the store.
///
/// The correlator composes each target's `DatabaseStore`, with
/// that target's own minted reply token on the wire. The attempts are
/// begun under the store's lock and sent outside it, because a publication
/// that dials a peer can take seconds and the store must not be held for
/// that long.
pub fn begin_attempts(
    coordinator: &mut PublicationCoordinator,
    local_hash: RouterHash,
    plan: &RouterInfoPublicationPlan,
    store: &RouterInfoStore,
) -> Vec<i2pr_netdb::PublicationAttemptRecord> {
    let RouterInfoPublicationPlan::Publish { targets, record } = plan else {
        return Vec::new();
    };
    // The plan's record is the record that is published, so the store
    // message's key, its reply gateway and its payload are one record by
    // construction.
    coordinator.register_record(PublicationLocalRecord::new(local_hash, record.clone()));
    targets
        .iter()
        .filter_map(|target| coordinator.begin_attempt(*target, store).ok())
        .collect()
}

/// Puts a publication on the wire.
///
/// This is the **one** delivery path: the service product's one-shot
/// publication and the router-level refresh both come through here, so
/// they cannot disagree about the envelope, the freshness, or the
/// counting.
///
/// `records` are the peers' own validated RouterInfos, paired with the
/// target they belong to — the coordinator's records for the one-shot
/// publication, the router-wide bootstrap's records for the refresh. A
/// peer that already has a session needs no record at all.
#[allow(clippy::too_many_arguments)]
pub async fn publish_router_info<R: RngCore>(
    coordinator: &mut PublicationCoordinator,
    attempts: &[i2pr_netdb::PublicationAttemptRecord],
    records: &[(RouterHash, ValidatedRouterInfo)],
    ssu2_handle: &crate::router_i2np::Ssu2PublicationHandle,
    dial_timeout: Duration,
    qualification_profile: crate::config::Ssu2QualificationProfile,
    public_dial: bool,
    rng: &mut R,
    cancellation: &i2pr_runtime::CancellationToken,
) -> RouterInfoPublicationOutcome {
    let mut accepted = 0usize;
    let mut timed_out = 0usize;
    let floodfill_prefix = attempts
        .first()
        .map(|attempt| floodfill_prefix_from_target(attempt.attempt.peer()));
    for attempt in attempts {
        if cancellation.is_cancelled() {
            return RouterInfoPublicationOutcome::Cancelled;
        }
        // The delivery timeout belongs to the **publication**.
        // The whole attempt -- the session establishment and the send --
        // is bounded by it, so a hung handshake holds neither the
        // transport's loop nor the publication's task.
        let attempt_result = tokio::time::timeout(
            Duration::from_millis(PUBLICATION_DELIVERY_TIMEOUT_MS),
            deliver_publication_attempt(
                coordinator,
                attempt,
                records,
                ssu2_handle,
                dial_timeout,
                qualification_profile,
                public_dial,
                rng,
                cancellation,
            ),
        )
        .await;
        let request_id = attempt.attempt.request_id();
        match attempt_result {
            Ok(true) => {
                // A **delivery** admission, not an acknowledgement. The
                // attempt is delivered; only the network's
                // `DeliveryStatus` makes it acknowledged.
                let _ = coordinator.mark_delivered(request_id);
                accepted = accepted.saturating_add(1);
            }
            Ok(false) => {
                let _ = coordinator.mark_delivery_failed(request_id);
            }
            Err(_) => {
                // The attempt did not finish inside the
                // publication's own timeout. It is refused under its own
                // reason and counted, and the ladder moves on.
                let _ = coordinator.mark_delivery_failed(request_id);
                timed_out = timed_out.saturating_add(1);
            }
        }
    }
    if accepted > 0 {
        RouterInfoPublicationOutcome::Published {
            targets: attempts.len(),
            accepted,
            floodfill_prefix,
        }
    } else if timed_out > 0 {
        RouterInfoPublicationOutcome::DeliveryTimedOut {
            targets: attempts.len(),
            timed_out,
            floodfill_prefix,
        }
    } else {
        RouterInfoPublicationOutcome::DeliveryRefused {
            targets: attempts.len(),
            floodfill_prefix,
        }
    }
}

/// Delivers one attempt's store message to its target.
///
/// The store message was composed by the correlator, so the
/// wire message carries this target's own minted reply token and the
/// attempt was already in the bounded book before anything was sent.
///
/// The attempt is bounded by the publication's own delivery
/// timeout, so it can never hold the publication's task.
#[allow(clippy::too_many_arguments)]
async fn deliver_publication_attempt<R: RngCore>(
    coordinator: &mut PublicationCoordinator,
    attempt: &i2pr_netdb::PublicationAttemptRecord,
    records: &[(RouterHash, ValidatedRouterInfo)],
    ssu2_handle: &crate::router_i2np::Ssu2PublicationHandle,
    dial_timeout: Duration,
    qualification_profile: crate::config::Ssu2QualificationProfile,
    public_dial: bool,
    rng: &mut R,
    cancellation: &i2pr_runtime::CancellationToken,
) -> bool {
    let target = &attempt.attempt.peer();
    let request_id = attempt.attempt.request_id();
    let peer_id = i2pr_transport::PeerId::from_hash(*target.as_hash());
    if ssu2_handle.service().session_peer_links(peer_id).is_empty() {
        let Some((_, record)) = records.iter().find(|(hash, _)| hash == target) else {
            let _ = coordinator.mark_delivery_failed(request_id);
            return false;
        };
        if crate::service_product::ensure_peer_session_for_record(
            record,
            ssu2_handle,
            *target.as_hash(),
            crate::service_product::DestinationDialPurpose::CreatorRouterInfoPublication,
            dial_timeout,
            qualification_profile,
            public_dial,
            cancellation,
        )
        .await
        .is_err()
        {
            let _ = coordinator.mark_delivery_failed(request_id);
            return false;
        }
    }
    let Some(message_id) = fresh_message_id(rng) else {
        let _ = coordinator.mark_delivery_failed(request_id);
        return false;
    };
    let Ok(wire) = crate::outbound_lookup::encode_store_envelope_short(
        &attempt.store_message,
        message_id,
        // The same 60-second lifetime policy the one-shot publication
        // carries, in the seconds the direct short envelope holds.
        publication_expiry_seconds(),
    ) else {
        return false;
    };
    let Ok(request) = crate::router_i2np::RouterDeliveryRequest::new(peer_id, wire, dial_timeout)
    else {
        let _ = coordinator.mark_delivery_failed(request_id);
        return false;
    };
    matches!(
        ssu2_handle.delivery().deliver(request, cancellation),
        crate::router_i2np::RouterDeliveryOutcome::Accepted
    )
}

/// The publication envelope's expiry, in seconds.
///
/// The envelope is a short-lived announcement; the *record* is what the
/// network keeps, and the record's freshness is the RouterInfo's own
/// publication date.
fn publication_expiry_seconds() -> u32 {
    let now = crate::service_product::wall_secs();
    now.saturating_add(60).min(u64::from(u32::MAX)) as u32
}

/// Allocates a fresh message id.
///
/// The id is never zero, and the search is bounded: a router that cannot
/// find one in 32 tries refuses the publication rather than looping.
fn fresh_message_id<R: RngCore>(rng: &mut R) -> Option<u32> {
    for _ in 0..32 {
        let candidate = rng.next_u32();
        if candidate != 0 {
            return Some(candidate);
        }
    }
    None
}
