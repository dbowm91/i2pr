//! Conservative router-level reachability and publication policy.
//!
//! This module owns the transport-neutral reachability state machine
//! that sits outside every protocol codec. Packet code (SSU2 or
//! otherwise) emits privacy-safe typed [`ReachabilitySignal`] values;
//! this policy accumulates them into one [`ReachabilityState`] that
//! publication snapshots consume. The machine never sees mutable
//! packet/session objects — publication consumes [`ReachabilitySnapshot`]
//! copies only.
//!
//! States:
//!
//! ```text
//! Unknown -> ObservedUnconfirmed -> CandidateReachable -> Reachable
//!                                          ↘ Firewalled / Unreachable
//! ```
//!
//! Conservative rules:
//!
//! - one peer's external-address observation can never reach
//!   `Reachable` (structural: [`ReachabilityPolicy`] requires at least
//!   two corroborating signal kinds, and `PeerObservedExternalAddress`
//!   contributes at most one);
//! - a locally configured public endpoint follows explicit
//!   configuration policy ([`ReachabilityPolicy::configured_direct_allowed`]),
//!   never inference;
//! - contradictory observations reduce confidence and keep the state
//!   unconfirmed;
//! - observations expire; the snapshot carries the expiry so direct
//!   addresses withdraw when evidence lapses.
//!
//! Feeds typed peer-test outcomes
//! ([`PeerTestOutcomeKind::Confirmed`] supports, `AddressMismatch` /
//! `FirewalledLikely` contradict, `Inconclusive` / `Rejected` stay
//! neutral) and relay firewalled signals into these same variants.
//! Relay success never proves direct reachability.
//!
//! No sockets, no Tokio, no async; every contract is a concrete
//! struct/enum.

use std::collections::VecDeque;
use std::fmt;
use std::time::Duration;

use crate::snapshot::ReachabilityObservation;
use crate::types::{
    AddressFamily, AddressOrigin, Confidence, MAX_DEADLINE, MAX_REACHABILITY_OBSERVATIONS,
    Reachability, TransportKind, ValidationState,
};

/// Maximum corroborating observations retained by one tracker.
///
/// Reuses the manager observation bound so router-wide accounting stays
/// comparable; over-bound signals evict the oldest, exactly like
/// [`crate::TransportManager::record_reachability`].
pub const MAX_TRACKED_OBSERVATIONS: usize = MAX_REACHABILITY_OBSERVATIONS;

/// Default observation lifetime before evidence expires.
pub const DEFAULT_OBSERVATION_TTL: Duration = Duration::from_secs(30 * 60);

/// Minimum corroborating signal kinds required by policy validation.
///
/// Values below two are rejected: a single observation class must never
/// be sufficient for `Reachable`.
pub const MIN_CORROBORATION_FLOOR: usize = 2;

/// The smallest number of distinct contradicting classes that may take the
/// router off `ObservedUnconfirmed`.
///
/// The contradiction floor is **separate** from the
/// corroboration floor. The specification's peer-test result table
/// concludes FIREWALLED from **one** peer test, and the pinned reference
/// does the same, so one contradicting fact is enough. The corroboration
/// floor is untouched, so the **positive** claim -- three distinct
/// supporting classes for `Reachable` -- is not weakened.
pub const MIN_CONTRADICTION_FLOOR: usize = 1;

/// Conservative router-level reachability state.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ReachabilityState {
    /// No observation has been recorded.
    #[default]
    Unknown,
    /// Evidence exists but corroboration, configuration, or freshness
    /// policy does not support a reachability claim.
    ObservedUnconfirmed,
    /// Corroborated evidence supports reachability, but full
    /// confirmation (peer-test or configured binding) is pending.
    CandidateReachable,
    /// Corroborated evidence plus confirmation supports publication.
    Reachable,
    /// Corroborated evidence indicates a firewall/NAT without direct
    /// reachability.
    Firewalled,
    /// Corroborated evidence indicates unreachability.
    Unreachable,
}

/// Privacy-safe typed peer-test outcome kind.
///
/// Family-only so snapshots stay redacted; the full
/// `PeerTestOutcome` (with endpoints) lives in
/// `i2pr-transport-ssu2::peer_test` and maps onto this kind at the
/// runtime boundary. `Confirmed` supports reachability;
/// `AddressMismatch`/`FirewalledLikely` contradict it;
/// `Inconclusive`/`Rejected` are neutral (they never confirm, and
/// they never flip state arbitrarily — see `contradicts_reachability`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerTestOutcomeKind {
    /// Corroborated direct reachability with address agreement.
    Confirmed,
    /// Authenticated observations disagree on the external address.
    AddressMismatch,
    /// Corroborated evidence indicates NAT/firewall.
    FirewalledLikely,
    /// Refusal/timeout/insufficient evidence: neither claim may be made.
    Inconclusive,
    /// Explicit protocol refusal/malformation.
    Rejected,
}

/// Privacy-safe typed reachability signal.
///
/// Variants carry only the address family — never a literal endpoint —
/// so snapshots stay redacted by construction. Peer-test outcomes are
/// typed (never a single boolean); relay success feeds
/// `RelayFirewalledSignal` and never proves direct reachability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReachabilitySignal {
    /// A locally configured bind address exists for the family.
    LocalConfiguredBind {
        /// The configured address family.
        family: AddressFamily,
    },
    /// An authenticated peer reported seeing us at an external address.
    AuthenticatedPeerObservedExternalAddress {
        /// The observed address family.
        family: AddressFamily,
    },
    /// A path completed authenticated validation for the family.
    ValidatedPath {
        /// The validated path family.
        family: AddressFamily,
    },
    /// A peer-test round completed with a typed outcome.
    PeerTestResult {
        /// The tested address family.
        family: AddressFamily,
        /// The typed outcome kind.
        outcome: PeerTestOutcomeKind,
    },
    /// A relay/firewalled indication arrived.
    /// Relay success never proves direct inbound reachability.
    RelayFirewalledSignal {
        /// The affected address family.
        family: AddressFamily,
    },
}

impl ReachabilitySignal {
    /// Returns the signal family.
    pub const fn family(self) -> AddressFamily {
        match self {
            Self::LocalConfiguredBind { family }
            | Self::AuthenticatedPeerObservedExternalAddress { family }
            | Self::ValidatedPath { family }
            | Self::PeerTestResult { family, .. }
            | Self::RelayFirewalledSignal { family } => family,
        }
    }

    /// Returns whether the signal supports direct reachability.
    const fn supports_reachability(self) -> bool {
        match self {
            Self::LocalConfiguredBind { .. }
            | Self::AuthenticatedPeerObservedExternalAddress { .. }
            | Self::ValidatedPath { .. } => true,
            Self::PeerTestResult { outcome, .. } => {
                matches!(outcome, PeerTestOutcomeKind::Confirmed)
            }
            Self::RelayFirewalledSignal { .. } => false,
        }
    }

    /// Returns whether the signal contradicts direct reachability.
    ///
    /// Only `AddressMismatch`/`FirewalledLikely` (plus relay signals)
    /// contradict; `Inconclusive`/`Rejected` are neutral so an
    /// inconclusive test never flips state arbitrarily.
    const fn contradicts_reachability(self) -> bool {
        match self {
            Self::PeerTestResult { outcome, .. } => matches!(
                outcome,
                PeerTestOutcomeKind::AddressMismatch | PeerTestOutcomeKind::FirewalledLikely
            ),
            Self::RelayFirewalledSignal { .. } => true,
            _ => false,
        }
    }

    /// Returns whether the signal is a **firewalled verdict**.
    ///
    /// A peer test that concludes the router is not directly
    /// reachable, and a relay-success indication, are both facts about the
    /// router's **own** inbound reachability. They put the router in
    /// `Firewalled`; a bare disagreement between two observations is not a
    /// firewalled verdict and puts it in `Unreachable` instead.
    pub const fn is_firewalled_verdict(self) -> bool {
        match self {
            Self::PeerTestResult { outcome, .. } => {
                matches!(outcome, PeerTestOutcomeKind::FirewalledLikely)
            }
            Self::RelayFirewalledSignal { .. } => true,
            _ => false,
        }
    }

    /// Returns the corroboration class: signals in the same class from
    /// the same family do not corroborate each other, so one peer's
    /// repeated external-address observation can never reach
    /// `Reachable` alone.
    const fn corroboration_class(self) -> u8 {
        match self {
            Self::LocalConfiguredBind { .. } => 0,
            Self::AuthenticatedPeerObservedExternalAddress { .. } => 1,
            Self::ValidatedPath { .. } => 2,
            Self::PeerTestResult { .. } => 3,
            Self::RelayFirewalledSignal { .. } => 4,
        }
    }
}

/// Evidence that this router completed a peer-test round trip with a peer.
///
/// The type is **sealed** on purpose. There is no constructor that takes a
/// boolean, a count or a claim: the only way to obtain one is
/// [`ConfirmedPeerTest::attest_matched_round_trip`], which takes the elapsed
/// local time a **matched** echo produced. A tracker that did not match has
/// no elapsed time to pass, so the unmatched and timed-out paths cannot mint
/// a proof at all.
///
/// This is the ordinary router's evidence, and it is about **this** router.
/// It is never written into a peer's profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConfirmedPeerTest {
    elapsed_ms: u64,
    _sealed: (),
}

impl ConfirmedPeerTest {
    /// Mints the proof of a matched round trip.
    ///
    /// The caller passes the elapsed local time the **match** produced. The
    /// value is a measurement, never a claim: the repository's guard pins the
    /// production call sites to the code that matched an echoed identifier.
    pub const fn attest_matched_round_trip(elapsed_ms: u64) -> Self {
        Self {
            elapsed_ms,
            _sealed: (),
        }
    }

    /// The measured local round-trip time of the matched exchange.
    pub const fn elapsed_ms(self) -> u64 {
        self.elapsed_ms
    }
}

/// Tunable corroboration/expiry policy with a structural safety floor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReachabilityPolicy {
    min_corroboration: usize,
    min_contradiction: usize,
    observation_ttl: Duration,
    configured_direct_allowed: bool,
}

impl ReachabilityPolicy {
    /// Builds an explicit policy.
    ///
    /// `min_corroboration` counts distinct supporting signal classes
    /// and must be at least two; `min_contradiction` counts distinct
    /// contradicting classes and must be at least one; `observation_ttl`
    /// bounds evidence freshness; `configured_direct_allowed` lets an
    /// explicit local configuration (never inference) corroborate direct
    /// reachability.
    ///
    /// The two floors are **separate**. The corroboration floor
    /// keeps the positive claim conservative; the contradiction floor
    /// follows the specification's own single-peer-test rule.
    pub const fn new(
        min_corroboration: usize,
        min_contradiction: usize,
        observation_ttl: Duration,
        configured_direct_allowed: bool,
    ) -> Self {
        Self {
            min_corroboration,
            min_contradiction,
            observation_ttl,
            configured_direct_allowed,
        }
    }

    /// Returns the corroboration threshold.
    pub const fn min_corroboration(self) -> usize {
        self.min_corroboration
    }

    /// Returns the contradiction threshold.
    pub const fn min_contradiction(self) -> usize {
        self.min_contradiction
    }

    /// Returns the observation lifetime.
    pub const fn observation_ttl(self) -> Duration {
        self.observation_ttl
    }

    /// Returns whether explicit local configuration corroborates.
    pub const fn configured_direct_allowed(self) -> bool {
        self.configured_direct_allowed
    }

    /// Validates ceilings and the corroboration safety floor.
    pub fn validate(self) -> Result<Self, ReachabilityPolicyError> {
        if self.min_corroboration < MIN_CORROBORATION_FLOOR {
            return Err(ReachabilityPolicyError::CorroborationTooLow);
        }
        if self.min_corroboration > MAX_TRACKED_OBSERVATIONS {
            return Err(ReachabilityPolicyError::CorroborationTooHigh);
        }
        if self.min_contradiction < MIN_CONTRADICTION_FLOOR {
            return Err(ReachabilityPolicyError::ContradictionTooLow);
        }
        if self.min_contradiction > MAX_TRACKED_OBSERVATIONS {
            return Err(ReachabilityPolicyError::ContradictionTooHigh);
        }
        if self.observation_ttl.is_zero() || self.observation_ttl > MAX_DEADLINE {
            return Err(ReachabilityPolicyError::InvalidTtl);
        }
        Ok(self)
    }
}

impl Default for ReachabilityPolicy {
    fn default() -> Self {
        Self {
            min_corroboration: 2,
            min_contradiction: MIN_CONTRADICTION_FLOOR,
            observation_ttl: DEFAULT_OBSERVATION_TTL,
            configured_direct_allowed: false,
        }
    }
}

/// Policy construction failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReachabilityPolicyError {
    /// Fewer than two corroborating classes were required.
    CorroborationTooLow,
    /// The threshold exceeds the bounded observation budget.
    CorroborationTooHigh,
    /// Fewer than one contradicting class was required.
    ///
    /// Zero would make every observation a contradiction.
    ContradictionTooLow,
    /// The contradiction threshold exceeds the bounded observation budget.
    ContradictionTooHigh,
    /// The TTL is zero or beyond the monotonic horizon.
    InvalidTtl,
}

impl std::fmt::Display for ReachabilityPolicyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CorroborationTooLow => {
                formatter.write_str("reachability corroboration must require at least two classes")
            }
            Self::CorroborationTooHigh => {
                formatter.write_str("reachability corroboration exceeds its observation bound")
            }
            Self::ContradictionTooLow => {
                formatter.write_str("reachability contradiction must require at least one class")
            }
            Self::ContradictionTooHigh => {
                formatter.write_str("reachability contradiction exceeds its observation bound")
            }
            Self::InvalidTtl => formatter.write_str("reachability observation TTL is out of range"),
        }
    }
}

impl std::error::Error for ReachabilityPolicyError {}

/// One retained signal with its monotonic observation time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TrackedSignal {
    signal: ReachabilitySignal,
    observed_at: Duration,
}

/// Five-bit mask naming which corroboration classes are behind a snapshot.
///
/// The snapshot used to carry only the **count** of distinct
/// supporting classes, so a withdrawal could say "two classes" but never
/// **which** -- and the two causes it could not distinguish (a peer test
/// that lapsed versus a validated path that lapsed) have opposite
/// remedies. Bit `n` is set when a retained signal of the snapshot's
/// family contributes corroboration class `n`. The field is a fixed
/// five-bit value by construction, because the only builder iterates the
/// same `[bool; 5]` the count was already derived from.
///
/// The mask is **evidence, not a verdict**. A class that is absent may be
/// a class this router never had: class 1 needs a peer to send an Address
/// block, class 0 counts only under the explicit-configuration policy,
/// and class 4 never supports a reachability claim at all.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReachabilityClassMask(u8);

impl ReachabilityClassMask {
    /// Number of corroboration classes the model defines.
    pub const CLASS_COUNT: u8 = 5;
    /// No class present.
    pub const EMPTY: Self = Self(0);
    /// Every class present.
    pub const ALL: Self = Self((1 << Self::CLASS_COUNT) - 1);

    /// Builds a mask from the model's five-slot class vector.
    const fn from_classes(classes: [bool; Self::CLASS_COUNT as usize]) -> Self {
        let mut bits = 0_u8;
        let mut index = 0;
        while index < Self::CLASS_COUNT as usize {
            if classes[index] {
                bits |= 1 << index;
            }
            index += 1;
        }
        Self(bits)
    }

    /// Builds a mask from raw bits, discarding anything past the model's
    /// five classes so a forged value cannot name a sixth.
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Returns the raw five-bit field.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns whether class `class` is present. Out-of-range classes are
    /// never present, so the mask cannot panic on a forged value.
    pub const fn contains(self, class: u8) -> bool {
        class < Self::CLASS_COUNT && (self.0 & (1 << class)) != 0
    }

    /// Returns the number of present classes.
    pub const fn count(self) -> usize {
        self.0.count_ones() as usize
    }

    /// Returns whether no class is present.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns the classes that are **absent**.
    ///
    /// This names absence, not a defect. It is what makes a lapse
    /// explainable from one line: the reader sees which corroboration the
    /// model was missing at the evaluating instant.
    pub const fn missing(self) -> Self {
        Self(Self::ALL.0 & !self.0)
    }

    /// Returns the stable label for one class, or `None` past the model.
    pub const fn class_label(class: u8) -> Option<&'static str> {
        match class {
            0 => Some("local-configured-bind"),
            1 => Some("authenticated-peer-observed-address"),
            2 => Some("validated-path"),
            3 => Some("peer-test-result"),
            4 => Some("relay-firewalled-signal"),
            _ => None,
        }
    }
}

impl fmt::Display for ReachabilityClassMask {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return formatter.write_str("none");
        }
        let mut first = true;
        for class in 0..Self::CLASS_COUNT {
            if !self.contains(class) {
                continue;
            }
            if !first {
                formatter.write_str(",")?;
            }
            first = false;
            formatter.write_str(Self::class_label(class).unwrap_or("unknown"))?;
        }
        Ok(())
    }
}

/// Privacy-safe publication input: the reachability snapshot.
///
/// Publication consumes this copy, never mutable packet/session state.
/// `corroboration` counts distinct supporting classes; `expires_at` is
/// the earliest supporting-evidence expiry, after which direct
/// addresses must withdraw.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReachabilitySnapshot {
    /// The current conservative state.
    pub state: ReachabilityState,
    /// Distinct supporting signal classes behind the state.
    pub corroboration: usize,
    /// The set of supporting classes behind `corroboration`.
    ///
    /// `Corroboration` is this mask's count, so the two fields
    /// can never disagree; the mask exists so a reader can name the class
    /// that is present or lapsed instead of only how many there were.
    pub supporting_classes: ReachabilityClassMask,
    /// Monotonic time the supporting evidence expires.
    pub expires_at: Duration,
    /// The most recently observed family, if any.
    pub family: AddressFamily,
}

/// The conservative router-level reachability tracker.
#[derive(Clone, Debug)]
pub struct ReachabilityTracker {
    policy: ReachabilityPolicy,
    signals: VecDeque<TrackedSignal>,
    state: ReachabilityState,
    state_since: Duration,
}

impl ReachabilityTracker {
    /// Creates a tracker with an explicitly validated policy.
    pub fn new(policy: ReachabilityPolicy) -> Result<Self, ReachabilityPolicyError> {
        Ok(Self {
            policy: policy.validate()?,
            signals: VecDeque::new(),
            state: ReachabilityState::Unknown,
            state_since: Duration::ZERO,
        })
    }

    /// Returns the current state.
    pub const fn state(&self) -> ReachabilityState {
        self.state
    }

    /// Returns the tracker policy.
    pub const fn policy(&self) -> ReachabilityPolicy {
        self.policy
    }

    /// Returns the number of retained signals.
    pub fn signal_count(&self) -> usize {
        self.signals.len()
    }

    /// Records one typed signal and recomputes the state.
    ///
    /// Over-bound signals evict the oldest first. Unknown-family
    /// signals are ignored without mutating state.
    pub fn record(&mut self, signal: ReachabilitySignal, now: Duration) -> ReachabilityState {
        if signal.family() == AddressFamily::Unknown {
            return self.state;
        }
        self.expire_locked(now);
        if self.signals.len() >= MAX_TRACKED_OBSERVATIONS {
            self.signals.pop_front();
        }
        self.signals.push_back(TrackedSignal {
            signal,
            observed_at: now,
        });
        self.recompute(now);
        self.state
    }

    /// Drops expired signals and downgrades the state when evidence
    /// lapses. Returns whether the state changed.
    pub fn poll_expiry(&mut self, now: Duration) -> bool {
        let before = self.state;
        self.expire_locked(now);
        self.recompute(now);
        self.state != before
    }

    /// Returns the publication snapshot copy for this tracker.
    pub fn snapshot(&self, now: Duration) -> ReachabilitySnapshot {
        let expires_at = self
            .signals
            .iter()
            .filter(|entry| entry.signal.supports_reachability())
            .map(|entry| {
                entry
                    .observed_at
                    .saturating_add(self.policy.observation_ttl)
            })
            .min()
            .unwrap_or(now);
        let family = self
            .signals
            .back()
            .map(|entry| entry.signal.family())
            .unwrap_or(AddressFamily::Unknown);
        let supporting_classes = self.supporting_class_mask();
        ReachabilitySnapshot {
            state: self.state,
            corroboration: supporting_classes.count(),
            supporting_classes,
            expires_at,
            family,
        }
    }

    /// Maps the current state to the transport-neutral manager
    /// observation vocabulary so runtimes can retain it with
    /// [`crate::TransportManager::record_reachability`].
    pub fn as_transport_observation(
        &self,
        transport: TransportKind,
        observed_at: Duration,
    ) -> ReachabilityObservation {
        let family = self
            .signals
            .back()
            .map(|entry| entry.signal.family())
            .unwrap_or(AddressFamily::Unknown);
        let (reachability, validation) = match self.state {
            ReachabilityState::Unknown => (Reachability::Unknown, ValidationState::Unvalidated),
            ReachabilityState::ObservedUnconfirmed => {
                (Reachability::Unconfirmed, ValidationState::Unvalidated)
            }
            ReachabilityState::CandidateReachable => {
                (Reachability::Unconfirmed, ValidationState::Validated)
            }
            ReachabilityState::Reachable => (Reachability::Reachable, ValidationState::Validated),
            ReachabilityState::Firewalled | ReachabilityState::Unreachable => {
                (Reachability::Unreachable, ValidationState::Validated)
            }
        };
        let origin = if self
            .signals
            .iter()
            .any(|entry| matches!(entry.signal, ReachabilitySignal::LocalConfiguredBind { .. }))
        {
            AddressOrigin::Configured
        } else {
            AddressOrigin::Observed
        };
        ReachabilityObservation {
            transport,
            origin,
            family,
            reachability,
            observed_at,
            validation,
            confidence: None,
        }
    }

    fn expire_locked(&mut self, now: Duration) {
        while let Some(front) = self.signals.front() {
            if front
                .observed_at
                .saturating_add(self.policy.observation_ttl)
                > now
            {
                break;
            }
            self.signals.pop_front();
        }
    }

    /// Counts distinct supporting signal classes for the latest family.
    ///
    /// The count is derived from the mask rather than computed
    /// beside it, so the snapshot's `corroboration` and its
    /// `supporting_classes` can never disagree. The signature is kept
    /// because the boundary guards pin it.
    fn supporting_classes(&self) -> usize {
        self.supporting_class_mask().count()
    }

    /// Builds the five-slot corroboration mask for the latest family.
    ///
    /// This is the one place the class set is computed. A signal counts
    /// only for the latest family, only when it supports reachability, and
    /// -- for the configured-bind class -- only under the explicit
    /// configuration policy.
    fn supporting_class_mask(&self) -> ReachabilityClassMask {
        let Some(latest) = self.signals.back().map(|entry| entry.signal.family()) else {
            return ReachabilityClassMask::EMPTY;
        };
        let mut classes = [false; ReachabilityClassMask::CLASS_COUNT as usize];
        for entry in &self.signals {
            if entry.signal.family() != latest || !entry.signal.supports_reachability() {
                continue;
            }
            if matches!(entry.signal, ReachabilitySignal::LocalConfiguredBind { .. })
                && !self.policy.configured_direct_allowed
            {
                continue;
            }
            classes[entry.signal.corroboration_class() as usize] = true;
        }
        ReachabilityClassMask::from_classes(classes)
    }

    /// Returns the newest retained `PeerTestResult::Confirmed` time for the
    /// latest family.
    ///
    /// ADR 0053: a fresh confirmation supersedes contradictions strictly
    /// older than this observation. Equal-time and later contradictions stay
    /// active, so ties remain conservative.
    fn latest_confirmation_at(&self) -> Option<Duration> {
        let latest = self.signals.back()?.signal.family();
        self.signals
            .iter()
            .filter(|entry| {
                entry.signal.family() == latest
                    && matches!(
                        entry.signal,
                        ReachabilitySignal::PeerTestResult {
                            outcome: PeerTestOutcomeKind::Confirmed,
                            ..
                        }
                    )
            })
            .map(|entry| entry.observed_at)
            .max()
    }

    fn contradiction_is_active(
        &self,
        entry: &TrackedSignal,
        latest: AddressFamily,
        confirmation_at: Option<Duration>,
    ) -> bool {
        if entry.signal.family() != latest || !entry.signal.contradicts_reachability() {
            return false;
        }
        confirmation_at.is_none_or(|confirmed_at| entry.observed_at >= confirmed_at)
    }

    fn contradicting_classes(&self) -> usize {
        let Some(latest) = self.signals.back().map(|entry| entry.signal.family()) else {
            return 0;
        };
        let confirmation_at = self.latest_confirmation_at();
        let mut classes = [false; 5];
        for entry in &self.signals {
            if !self.contradiction_is_active(entry, latest, confirmation_at) {
                continue;
            }
            classes[entry.signal.corroboration_class() as usize] = true;
        }
        classes.iter().filter(|present| **present).count()
    }

    fn active_firewalled_verdict(&self) -> bool {
        let Some(latest) = self.signals.back().map(|entry| entry.signal.family()) else {
            return false;
        };
        let confirmation_at = self.latest_confirmation_at();
        self.signals.iter().any(|entry| {
            self.contradiction_is_active(entry, latest, confirmation_at)
                && entry.signal.is_firewalled_verdict()
        })
    }

    fn recompute(&mut self, now: Duration) {
        if self.signals.is_empty() {
            self.transition(ReachabilityState::Unknown, now);
            return;
        }
        // Contradictory evidence keeps the router unconfirmed: it takes
        // precedence over corroboration until the contradiction expires.
        // A contradiction strictly older than the latest confirmed peer test
        // for the same family is inactive (ADR 0053); equal-time and newer
        // contradictions stay active.
        //
        // The contradiction floor is **separate** from the
        // corroboration floor. One distinct contradicting class is enough,
        // which is the specification's own single-peer-test rule; the
        // corroboration floor is untouched, so the positive claim is not
        // weakened. A **firewalled verdict** puts the router in
        // `Firewalled`; a contradiction that is not one puts it in
        // `Unreachable`.
        if self.contradicting_classes() >= self.policy.min_contradiction {
            let firewalled = self.active_firewalled_verdict();
            self.transition(
                if firewalled {
                    ReachabilityState::Firewalled
                } else {
                    ReachabilityState::Unreachable
                },
                now,
            );
            return;
        }
        if self.contradicting_classes() > 0 {
            self.transition(ReachabilityState::ObservedUnconfirmed, now);
            return;
        }
        let supporting = self.supporting_classes();
        if supporting > self.policy.min_corroboration {
            self.transition(ReachabilityState::Reachable, now);
        } else if supporting >= self.policy.min_corroboration {
            self.transition(ReachabilityState::CandidateReachable, now);
        } else {
            self.transition(ReachabilityState::ObservedUnconfirmed, now);
        }
    }

    fn transition(&mut self, next: ReachabilityState, now: Duration) {
        if self.state != next {
            self.state = next;
            self.state_since = now;
        }
    }
}

/// A bounded confidence annotation helper for snapshots.
///
/// Confidence stays optional in [`ReachabilityObservation`]; this
/// helper maps corroboration depth to a bounded score without
/// inventing per-peer precision.
pub const fn corroboration_confidence(corroboration: usize) -> Option<Confidence> {
    match corroboration {
        0 | 1 => None,
        2 => match Confidence::new(50) {
            Ok(value) => Some(value),
            Err(_) => None,
        },
        _ => match Confidence::new(75) {
            Ok(value) => Some(value),
            Err(_) => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker() -> ReachabilityTracker {
        ReachabilityTracker::new(ReachabilityPolicy::default()).expect("policy")
    }

    fn configured_tracker() -> ReachabilityTracker {
        ReachabilityTracker::new(ReachabilityPolicy::new(
            2,
            MIN_CONTRADICTION_FLOOR,
            DEFAULT_OBSERVATION_TTL,
            true,
        ))
        .expect("policy")
    }

    #[test]
    fn policy_rejects_single_observation_corroboration() {
        assert_eq!(
            ReachabilityPolicy::new(1, MIN_CONTRADICTION_FLOOR, DEFAULT_OBSERVATION_TTL, false)
                .validate(),
            Err(ReachabilityPolicyError::CorroborationTooLow)
        );
        assert_eq!(
            ReachabilityPolicy::new(0, MIN_CONTRADICTION_FLOOR, DEFAULT_OBSERVATION_TTL, false)
                .validate(),
            Err(ReachabilityPolicyError::CorroborationTooLow)
        );
        // A contradiction floor of zero would make every
        // observation a contradiction, so it is refused.
        assert_eq!(
            ReachabilityPolicy::new(2, 0, DEFAULT_OBSERVATION_TTL, false).validate(),
            Err(ReachabilityPolicyError::ContradictionTooLow)
        );
    }

    #[test]
    fn single_peer_observation_never_reaches_reachable() {
        let mut tracker = tracker();
        let now = Duration::from_secs(10);
        // One peer observation, then repeats of the same class: the
        // class contributes once, so the state stalls unconfirmed.
        for step in 0..6 {
            let state = tracker.record(
                ReachabilitySignal::AuthenticatedPeerObservedExternalAddress {
                    family: AddressFamily::Ipv4,
                },
                now + Duration::from_secs(step),
            );
            assert_eq!(state, ReachabilityState::ObservedUnconfirmed);
        }
        assert_eq!(tracker.supporting_classes(), 1);
    }

    #[test]
    fn corroborated_path_and_peer_observation_become_candidate() {
        let mut tracker = tracker();
        let now = Duration::from_secs(100);
        assert_eq!(
            tracker.record(
                ReachabilitySignal::AuthenticatedPeerObservedExternalAddress {
                    family: AddressFamily::Ipv4,
                },
                now,
            ),
            ReachabilityState::ObservedUnconfirmed
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::ValidatedPath {
                    family: AddressFamily::Ipv4,
                },
                now + Duration::from_secs(1),
            ),
            ReachabilityState::CandidateReachable
        );
    }

    #[test]
    fn configured_binding_corroborates_only_under_explicit_policy() {
        let mut tracker = tracker();
        let now = Duration::from_secs(200);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        // Inference is disabled: configuration alone is unconfirmed.
        assert_eq!(
            tracker.record(
                ReachabilitySignal::ValidatedPath {
                    family: AddressFamily::Ipv4,
                },
                now + Duration::from_secs(1),
            ),
            ReachabilityState::ObservedUnconfirmed
        );

        let mut allowed = configured_tracker();
        allowed.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        assert_eq!(
            allowed.record(
                ReachabilitySignal::ValidatedPath {
                    family: AddressFamily::Ipv4,
                },
                now + Duration::from_secs(1),
            ),
            ReachabilityState::CandidateReachable
        );
    }

    #[test]
    fn third_class_promotes_candidate_to_reachable() {
        let mut tracker = configured_tracker();
        let now = Duration::from_secs(300);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::Confirmed,
                },
                now + Duration::from_secs(2),
            ),
            ReachabilityState::Reachable
        );
    }

    #[test]
    fn one_contradiction_is_enough_to_leave_unconfirmed() {
        let mut tracker = configured_tracker();
        let now = Duration::from_secs(400);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        assert_eq!(tracker.state(), ReachabilityState::CandidateReachable);
        // The contradiction floor is separate from the
        // corroboration floor, so one distinct contradicting class takes
        // the router off `ObservedUnconfirmed`. A bare disagreement is not
        // a firewalled verdict, so the router is `Unreachable` -- it never
        // claims to be reachable, and it does not claim to be firewalled
        // either.
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::AddressMismatch,
                },
                now + Duration::from_secs(2),
            ),
            ReachabilityState::Unreachable
        );
    }

    #[test]
    fn older_confirmation_supersedes_an_older_address_mismatch() {
        let mut tracker = configured_tracker();
        let now = Duration::from_secs(410);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::AddressMismatch,
                },
                now + Duration::from_secs(2),
            ),
            ReachabilityState::Unreachable
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::Confirmed,
                },
                now + Duration::from_secs(3),
            ),
            ReachabilityState::Reachable
        );
    }

    #[test]
    fn older_confirmation_supersedes_older_firewalled_verdicts() {
        let mut tracker = configured_tracker();
        let now = Duration::from_secs(420);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        tracker.record(
            ReachabilitySignal::PeerTestResult {
                family: AddressFamily::Ipv4,
                outcome: PeerTestOutcomeKind::FirewalledLikely,
            },
            now + Duration::from_secs(2),
        );
        tracker.record(
            ReachabilitySignal::RelayFirewalledSignal {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(3),
        );
        assert_eq!(tracker.state(), ReachabilityState::Firewalled);
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::Confirmed,
                },
                now + Duration::from_secs(4),
            ),
            ReachabilityState::Reachable
        );
    }

    #[test]
    fn newer_contradiction_wins_over_older_confirmation() {
        let mut tracker = configured_tracker();
        let now = Duration::from_secs(430);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::Confirmed,
                },
                now + Duration::from_secs(2),
            ),
            ReachabilityState::Reachable
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::AddressMismatch,
                },
                now + Duration::from_secs(3),
            ),
            ReachabilityState::Unreachable
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::FirewalledLikely,
                },
                now + Duration::from_secs(4),
            ),
            ReachabilityState::Firewalled
        );
    }

    #[test]
    fn same_timestamp_contradiction_is_conservative() {
        let mut tracker = configured_tracker();
        let now = Duration::from_secs(440);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::Confirmed,
                },
                now + Duration::from_secs(2),
            ),
            ReachabilityState::Reachable
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::AddressMismatch,
                },
                now + Duration::from_secs(2),
            ),
            ReachabilityState::Unreachable
        );
    }

    #[test]
    fn neutral_outcomes_do_not_move_the_confirmation_cutoff() {
        let mut tracker = configured_tracker();
        let now = Duration::from_secs(450);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        tracker.record(
            ReachabilitySignal::PeerTestResult {
                family: AddressFamily::Ipv4,
                outcome: PeerTestOutcomeKind::AddressMismatch,
            },
            now + Duration::from_secs(2),
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::Confirmed,
                },
                now + Duration::from_secs(3),
            ),
            ReachabilityState::Reachable
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::Inconclusive,
                },
                now + Duration::from_secs(4),
            ),
            ReachabilityState::Reachable
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::Rejected,
                },
                now + Duration::from_secs(5),
            ),
            ReachabilityState::Reachable
        );
    }

    #[test]
    fn confirmation_for_another_family_does_not_supersede() {
        let mut tracker = configured_tracker();
        let now = Duration::from_secs(460);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        tracker.record(
            ReachabilitySignal::PeerTestResult {
                family: AddressFamily::Ipv4,
                outcome: PeerTestOutcomeKind::AddressMismatch,
            },
            now + Duration::from_secs(2),
        );
        // An IPv6 confirmation with a later timestamp must not supersede the
        // IPv4 contradiction. A neutral IPv4 outcome keeps IPv4 as the latest
        // family without contributing confirmation or contradiction itself.
        tracker.record(
            ReachabilitySignal::PeerTestResult {
                family: AddressFamily::Ipv6,
                outcome: PeerTestOutcomeKind::Confirmed,
            },
            now + Duration::from_secs(3),
        );
        tracker.record(
            ReachabilitySignal::PeerTestResult {
                family: AddressFamily::Ipv4,
                outcome: PeerTestOutcomeKind::Inconclusive,
            },
            now + Duration::from_secs(4),
        );
        assert_eq!(tracker.state(), ReachabilityState::Unreachable);
    }

    #[test]
    fn a_firewalled_verdict_alone_marks_the_router_firewalled() {
        let mut tracker = tracker();
        let now = Duration::from_secs(420);
        // The specification's peer-test result table concludes
        // FIREWALLED from one peer test, and so does the pinned
        // reference. One firewalled verdict is therefore enough.
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::FirewalledLikely,
                },
                now,
            ),
            ReachabilityState::Firewalled
        );
    }

    #[test]
    fn inconclusive_never_flips_state_arbitrarily() {
        let mut tracker = configured_tracker();
        let now = Duration::from_secs(450);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        assert_eq!(tracker.state(), ReachabilityState::CandidateReachable);
        // Inconclusive and Rejected are neutral: they neither support
        // nor contradict, so the candidate state survives.
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::Inconclusive,
                },
                now + Duration::from_secs(2),
            ),
            ReachabilityState::CandidateReachable
        );
        assert_eq!(
            tracker.record(
                ReachabilitySignal::PeerTestResult {
                    family: AddressFamily::Ipv4,
                    outcome: PeerTestOutcomeKind::Rejected,
                },
                now + Duration::from_secs(3),
            ),
            ReachabilityState::CandidateReachable
        );
    }

    #[test]
    fn corroborated_failures_mark_unreachable() {
        let mut tracker = tracker();
        let now = Duration::from_secs(500);
        tracker.record(
            ReachabilitySignal::PeerTestResult {
                family: AddressFamily::Ipv4,
                outcome: PeerTestOutcomeKind::FirewalledLikely,
            },
            now,
        );
        // Same class twice still contradicts once; add the relay class.
        tracker.record(
            ReachabilitySignal::RelayFirewalledSignal {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        assert_eq!(tracker.state(), ReachabilityState::Firewalled);
    }

    #[test]
    fn expiry_withdraws_support_and_downgrades() {
        let mut tracker = configured_tracker();
        let start = Duration::from_secs(600);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            start,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            start + Duration::from_secs(1),
        );
        assert_eq!(tracker.state(), ReachabilityState::CandidateReachable);
        let snapshot = tracker.snapshot(start + Duration::from_secs(1));
        assert_eq!(snapshot.state, ReachabilityState::CandidateReachable);
        assert_eq!(snapshot.corroboration, 2);
        // Past the TTL the evidence lapses back to unknown.
        let changed = tracker.poll_expiry(start + DEFAULT_OBSERVATION_TTL + Duration::from_secs(2));
        assert!(changed);
        assert_eq!(tracker.state(), ReachabilityState::Unknown);
    }

    #[test]
    fn snapshot_expiry_uses_earliest_supporting_evidence() {
        let mut tracker = configured_tracker();
        let start = Duration::from_secs(700);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            start,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            start + Duration::from_secs(60),
        );
        let snapshot = tracker.snapshot(start + Duration::from_secs(60));
        assert_eq!(snapshot.expires_at, start + DEFAULT_OBSERVATION_TTL);
    }

    #[test]
    fn unknown_family_signals_are_ignored() {
        let mut tracker = tracker();
        let state = tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Unknown,
            },
            Duration::from_secs(800),
        );
        assert_eq!(state, ReachabilityState::Unknown);
        assert_eq!(tracker.signal_count(), 0);
    }

    #[test]
    fn transport_observation_mapping_stays_redacted() {
        let mut tracker = configured_tracker();
        let now = Duration::from_secs(900);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv6,
            },
            now,
        );
        tracker.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv6,
            },
            now + Duration::from_secs(1),
        );
        let observation =
            tracker.as_transport_observation(TransportKind::Ssu2, now + Duration::from_secs(1));
        assert_eq!(observation.reachability, Reachability::Unconfirmed);
        assert_eq!(observation.validation, ValidationState::Validated);
        assert_eq!(observation.family, AddressFamily::Ipv6);
        assert_eq!(observation.origin, AddressOrigin::Configured);
        let debug = format!("{observation:?}");
        assert!(!debug.contains("127.0.0.1"));
    }

    #[test]
    fn model_vocabulary_and_floors_are_pinned() {
        // Guard: the mask observes the model, it does not change
        // it. A sixth signal kind, a sixth class, or a different floor must
        // fail here before it can reach a snapshot.
        assert_eq!(MIN_CORROBORATION_FLOOR, 2);
        assert_eq!(MIN_CONTRADICTION_FLOOR, 1);
        assert_eq!(DEFAULT_OBSERVATION_TTL, Duration::from_secs(30 * 60));
        assert_eq!(ReachabilityClassMask::CLASS_COUNT, 5);
        assert_eq!(ReachabilityClassMask::ALL.bits(), 0b1_1111);
        assert_eq!(ReachabilityClassMask::EMPTY.bits(), 0);

        // Exhaustive by construction: adding a variant breaks this match
        // (there is no wildcard arm) and fails the build.
        let signals = [
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            ReachabilitySignal::AuthenticatedPeerObservedExternalAddress {
                family: AddressFamily::Ipv4,
            },
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            ReachabilitySignal::PeerTestResult {
                family: AddressFamily::Ipv4,
                outcome: PeerTestOutcomeKind::Confirmed,
            },
            ReachabilitySignal::RelayFirewalledSignal {
                family: AddressFamily::Ipv4,
            },
        ];
        for signal in signals {
            let class = match signal {
                ReachabilitySignal::LocalConfiguredBind { .. } => 0_u8,
                ReachabilitySignal::AuthenticatedPeerObservedExternalAddress { .. } => 1,
                ReachabilitySignal::ValidatedPath { .. } => 2,
                ReachabilitySignal::PeerTestResult { .. } => 3,
                ReachabilitySignal::RelayFirewalledSignal { .. } => 4,
            };
            assert_eq!(signal.corroboration_class(), class);
            assert!(ReachabilityClassMask::class_label(class).is_some());
            let seen = ReachabilityClassMask::from_classes({
                let mut classes = [false; ReachabilityClassMask::CLASS_COUNT as usize];
                classes[class as usize] = true;
                classes
            });
            assert_eq!(seen.count(), 1);
            assert!(seen.contains(class));
            assert_eq!(seen.missing().count(), 4);
        }
        assert_eq!(ReachabilityClassMask::class_label(5), None);
        assert!(!ReachabilityClassMask::ALL.contains(5));
        assert_eq!(ReachabilityClassMask::EMPTY.to_string(), "none");
    }

    #[test]
    fn snapshot_mask_is_the_count_and_names_the_set() {
        let mut configured = configured_tracker();
        let now = Duration::from_secs(1_000);
        configured.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        configured.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        let snapshot = configured.snapshot(now + Duration::from_secs(1));
        assert_eq!(snapshot.corroboration, snapshot.supporting_classes.count());
        assert_eq!(snapshot.corroboration, 2);
        assert!(snapshot.supporting_classes.contains(0));
        assert!(snapshot.supporting_classes.contains(2));
        assert!(!snapshot.supporting_classes.contains(1));
        assert!(!snapshot.supporting_classes.contains(3));
        assert!(
            snapshot
                .supporting_classes
                .to_string()
                .contains("validated-path")
        );
        assert!(
            snapshot
                .supporting_classes
                .missing()
                .to_string()
                .contains("peer-test-result")
        );

        // An empty tracker yields the empty mask, never a fabricated class.
        let empty = tracker();
        let snapshot = empty.snapshot(now);
        assert!(snapshot.supporting_classes.is_empty());
        assert_eq!(snapshot.corroboration, 0);
    }

    #[test]
    fn lapsed_path_class_is_named_by_the_snapshot() {
        // 'S measured shape: the configured bind (class 0) and the
        // peer test (class 3) are present, the validated path (class 2)
        // lapsed, so the state sits exactly at the corroboration floor.
        let mut tracker = configured_tracker();
        let now = Duration::from_secs(2_000);
        tracker.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        tracker.record(
            ReachabilitySignal::PeerTestResult {
                family: AddressFamily::Ipv4,
                outcome: PeerTestOutcomeKind::Confirmed,
            },
            now + Duration::from_secs(1),
        );
        let snapshot = tracker.snapshot(now + Duration::from_secs(1));
        assert_eq!(snapshot.state, ReachabilityState::CandidateReachable);
        assert_eq!(snapshot.corroboration, 2);
        assert_eq!(
            snapshot.supporting_classes.to_string(),
            "local-configured-bind,peer-test-result"
        );
        assert!(!snapshot.supporting_classes.contains(2));
        assert!(snapshot.supporting_classes.missing().contains(2));
    }

    #[test]
    fn equal_counts_with_different_sets_are_distinguishable() {
        // Why the mask exists: two snapshots can carry the same count and
        // still have opposite causes. The count alone cannot name a lapse.
        let now = Duration::from_secs(3_000);
        let mut path = configured_tracker();
        path.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        path.record(
            ReachabilitySignal::ValidatedPath {
                family: AddressFamily::Ipv4,
            },
            now + Duration::from_secs(1),
        );
        let mut tested = configured_tracker();
        tested.record(
            ReachabilitySignal::LocalConfiguredBind {
                family: AddressFamily::Ipv4,
            },
            now,
        );
        tested.record(
            ReachabilitySignal::PeerTestResult {
                family: AddressFamily::Ipv4,
                outcome: PeerTestOutcomeKind::Confirmed,
            },
            now + Duration::from_secs(1),
        );
        let path = path.snapshot(now + Duration::from_secs(1));
        let tested = tested.snapshot(now + Duration::from_secs(1));
        assert_eq!(path.corroboration, tested.corroboration);
        assert_ne!(path.supporting_classes, tested.supporting_classes);
    }
}
