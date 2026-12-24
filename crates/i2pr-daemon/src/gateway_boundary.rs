//! Typed counters and the pure oracle for the OBEP-to-gateway boundary.
//!
//! The probe owns only boundaries this router can observe: the trial lease
//! gateway's validated RouterInfo presence in the local netdb, the public
//! NTCP2 admission, one bounded outbound dial, the authenticated link, the
//! typed `RouterDeliveryOutcome` of the canonical `TunnelGateway` envelope,
//! and the bounded reply wait for the trial streaming SYN-ACK. No counter
//! observes the remote OBEP or another router's state.
//!
//! Every probe attempt ends in exactly one terminal counter, so the terminal
//! counters sum to `probe_attempts`. The oracle names a cause only from a
//! counter that produced it. A snapshot that proves nothing is `Unresolved`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::Mutex as StdMutex;

use i2pr_netdb::RouterHash;

/// Maximum distinct 8-character gateway prefixes one window tracks.
pub(crate) const MAX_GATEWAY_PROBE_PREFIXES: usize = 8;
/// Maximum queued gateway probe samples in one window.
pub(crate) const MAX_GATEWAY_PROBE_SAMPLES: usize = MAX_GATEWAY_PROBE_PREFIXES;
/// Bounded wait for one requested authenticated NTCP2 link.
pub(crate) const GATEWAY_LINK_WAIT_MS: u64 = 30_000;
/// Bounded reply wait for the trial streaming SYN-ACK after accepted delivery.
pub(crate) const GATEWAY_REPLY_WAIT_MS: u64 = 60_000;

/// One exposed NTCP2 termination class.
///
/// The classes mirror the exposed `TerminationReason` classes as labels:
/// the daemon does not depend on the transport crate, so a class is recorded
/// only from a typed signal the daemon actually observes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GatewayTerminationClass {
    /// Normal or unspecified close.
    Normal,
    /// The peer was banned.
    Banned,
    /// Clock skew.
    ClockSkew,
    /// Incompatible options.
    IncompatibleOptions,
    /// Incompatible signature type.
    IncompatibleSignatureType,
    /// RouterInfo signature verification failure.
    RouterInfoSignatureFailure,
    /// RouterInfo static-key binding failure.
    RouterInfoStaticKeyFailure,
    /// Any other exposed class.
    Other,
}

impl GatewayTerminationClass {
    /// Every class in one fixed order.
    pub(crate) const ALL: [Self; 8] = [
        Self::Normal,
        Self::Banned,
        Self::ClockSkew,
        Self::IncompatibleOptions,
        Self::IncompatibleSignatureType,
        Self::RouterInfoSignatureFailure,
        Self::RouterInfoStaticKeyFailure,
        Self::Other,
    ];

    /// Returns the sanitized class label.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Banned => "banned",
            Self::ClockSkew => "clock_skew",
            Self::IncompatibleOptions => "incompatible_options",
            Self::IncompatibleSignatureType => "incompatible_signature_type",
            Self::RouterInfoSignatureFailure => "router_info_signature_failure",
            Self::RouterInfoStaticKeyFailure => "router_info_static_key_failure",
            Self::Other => "other",
        }
    }
}

/// One typed counter of the gateway-boundary probe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GatewayBoundaryCounter {
    /// One started probe attempt.
    ProbeAttempt,
    /// No validated RouterInfo for the gateway in the local netdb.
    RouterInfoMissing,
    /// A record is present but no usable public NTCP2 address is admitted.
    Ntcp2AddressUnusable,
    /// The bounded dial queue accepted one request.
    DialRequested,
    /// The bounded dial queue refused the request.
    DialRequestRefused,
    /// An authenticated NTCP2 link to the gateway became live.
    LinkEstablished,
    /// The bounded link wait ended with no link.
    DialDeadlineElapsed,
    /// A typed peer termination was received.
    ///
    /// The exposed termination seam is not reachable from the daemon
    /// today, so the counter stays zero in a window; the oracle tests
    /// still prove its mapping.
    #[cfg_attr(not(test), allow(dead_code))]
    Termination(GatewayTerminationClass),
    /// A live link ended without a typed termination or typed refusal.
    #[cfg_attr(not(test), allow(dead_code))]
    TerminationUnobserved,
    /// The typed delivery accepted the canonical envelope.
    DeliveryAccepted,
    /// The delivery queue was full.
    DeliveryQueueFull,
    /// A shared resource budget denied admission.
    DeliveryResourceDenied,
    /// No active authenticated session existed at delivery time.
    DeliveryNoActiveSession,
    /// The encoded envelope exceeded the transport boundary.
    DeliveryTooLarge,
    /// The delivery deadline had already elapsed.
    DeliveryDeadlineElapsed,
    /// The caller cancelled before admission.
    DeliveryCancelled,
    /// The trial streaming SYN-ACK was observed after accepted delivery.
    InboundAckSeen,
    /// The bounded reply wait ended with no SYN-ACK.
    ReplyDeadlineElapsed,
    /// No typed outcome was produced; a cause is never forced from it.
    ProbeUnresolved,
}

/// Bounded, sanitized counters of the gateway-boundary probe.
///
/// The struct carries counts only: no peer identity, address, key or payload.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct GatewayBoundaryCounts {
    pub(crate) probe_attempts: u64,
    pub(crate) gateway_router_info_missing: u64,
    pub(crate) gateway_ntcp2_address_unusable: u64,
    pub(crate) gateway_dial_requested: u64,
    pub(crate) gateway_dial_request_refused: u64,
    pub(crate) gateway_link_established: u64,
    pub(crate) gateway_dial_deadline_elapsed: u64,
    pub(crate) gateway_termination_received: u64,
    pub(crate) gateway_termination_normal: u64,
    pub(crate) gateway_termination_banned: u64,
    pub(crate) gateway_termination_clock_skew: u64,
    pub(crate) gateway_termination_incompatible_options: u64,
    pub(crate) gateway_termination_incompatible_signature_type: u64,
    pub(crate) gateway_termination_router_info_signature_failure: u64,
    pub(crate) gateway_termination_router_info_static_key_failure: u64,
    pub(crate) gateway_termination_other: u64,
    pub(crate) gateway_termination_unobserved: u64,
    pub(crate) gateway_delivery_accepted: u64,
    pub(crate) gateway_delivery_queue_full: u64,
    pub(crate) gateway_delivery_resource_denied: u64,
    pub(crate) gateway_delivery_no_active_session: u64,
    pub(crate) gateway_delivery_too_large: u64,
    pub(crate) gateway_delivery_deadline_elapsed: u64,
    pub(crate) gateway_delivery_cancelled: u64,
    pub(crate) gateway_inbound_ack_seen: u64,
    pub(crate) gateway_reply_deadline_elapsed: u64,
    pub(crate) gateway_probe_unresolved: u64,
}

impl GatewayBoundaryCounts {
    /// Adds one typed counter, saturating at the `u64` ceiling.
    ///
    /// A typed termination increments the received total and exactly one
    /// class counter, so the class counters partition the received total.
    /// `DeliveryAccepted` is not terminal: the attempt continues into the
    /// bounded reply wait.
    fn add(&mut self, counter: GatewayBoundaryCounter) {
        match counter {
            GatewayBoundaryCounter::ProbeAttempt => {
                self.probe_attempts = self.probe_attempts.saturating_add(1);
            }
            GatewayBoundaryCounter::RouterInfoMissing => {
                self.gateway_router_info_missing =
                    self.gateway_router_info_missing.saturating_add(1);
            }
            GatewayBoundaryCounter::Ntcp2AddressUnusable => {
                self.gateway_ntcp2_address_unusable =
                    self.gateway_ntcp2_address_unusable.saturating_add(1);
            }
            GatewayBoundaryCounter::DialRequested => {
                self.gateway_dial_requested = self.gateway_dial_requested.saturating_add(1);
            }
            GatewayBoundaryCounter::DialRequestRefused => {
                self.gateway_dial_request_refused =
                    self.gateway_dial_request_refused.saturating_add(1);
            }
            GatewayBoundaryCounter::LinkEstablished => {
                self.gateway_link_established = self.gateway_link_established.saturating_add(1);
            }
            GatewayBoundaryCounter::DialDeadlineElapsed => {
                self.gateway_dial_deadline_elapsed =
                    self.gateway_dial_deadline_elapsed.saturating_add(1);
            }
            GatewayBoundaryCounter::Termination(class) => {
                self.gateway_termination_received =
                    self.gateway_termination_received.saturating_add(1);
                match class {
                    GatewayTerminationClass::Normal => {
                        self.gateway_termination_normal =
                            self.gateway_termination_normal.saturating_add(1);
                    }
                    GatewayTerminationClass::Banned => {
                        self.gateway_termination_banned =
                            self.gateway_termination_banned.saturating_add(1);
                    }
                    GatewayTerminationClass::ClockSkew => {
                        self.gateway_termination_clock_skew =
                            self.gateway_termination_clock_skew.saturating_add(1);
                    }
                    GatewayTerminationClass::IncompatibleOptions => {
                        self.gateway_termination_incompatible_options = self
                            .gateway_termination_incompatible_options
                            .saturating_add(1);
                    }
                    GatewayTerminationClass::IncompatibleSignatureType => {
                        self.gateway_termination_incompatible_signature_type = self
                            .gateway_termination_incompatible_signature_type
                            .saturating_add(1);
                    }
                    GatewayTerminationClass::RouterInfoSignatureFailure => {
                        self.gateway_termination_router_info_signature_failure = self
                            .gateway_termination_router_info_signature_failure
                            .saturating_add(1);
                    }
                    GatewayTerminationClass::RouterInfoStaticKeyFailure => {
                        self.gateway_termination_router_info_static_key_failure = self
                            .gateway_termination_router_info_static_key_failure
                            .saturating_add(1);
                    }
                    GatewayTerminationClass::Other => {
                        self.gateway_termination_other =
                            self.gateway_termination_other.saturating_add(1);
                    }
                }
            }
            GatewayBoundaryCounter::TerminationUnobserved => {
                self.gateway_termination_unobserved =
                    self.gateway_termination_unobserved.saturating_add(1);
            }
            GatewayBoundaryCounter::DeliveryAccepted => {
                self.gateway_delivery_accepted = self.gateway_delivery_accepted.saturating_add(1);
            }
            GatewayBoundaryCounter::DeliveryQueueFull => {
                self.gateway_delivery_queue_full =
                    self.gateway_delivery_queue_full.saturating_add(1);
            }
            GatewayBoundaryCounter::DeliveryResourceDenied => {
                self.gateway_delivery_resource_denied =
                    self.gateway_delivery_resource_denied.saturating_add(1);
            }
            GatewayBoundaryCounter::DeliveryNoActiveSession => {
                self.gateway_delivery_no_active_session =
                    self.gateway_delivery_no_active_session.saturating_add(1);
            }
            GatewayBoundaryCounter::DeliveryTooLarge => {
                self.gateway_delivery_too_large = self.gateway_delivery_too_large.saturating_add(1);
            }
            GatewayBoundaryCounter::DeliveryDeadlineElapsed => {
                self.gateway_delivery_deadline_elapsed =
                    self.gateway_delivery_deadline_elapsed.saturating_add(1);
            }
            GatewayBoundaryCounter::DeliveryCancelled => {
                self.gateway_delivery_cancelled = self.gateway_delivery_cancelled.saturating_add(1);
            }
            GatewayBoundaryCounter::InboundAckSeen => {
                self.gateway_inbound_ack_seen = self.gateway_inbound_ack_seen.saturating_add(1);
            }
            GatewayBoundaryCounter::ReplyDeadlineElapsed => {
                self.gateway_reply_deadline_elapsed =
                    self.gateway_reply_deadline_elapsed.saturating_add(1);
            }
            GatewayBoundaryCounter::ProbeUnresolved => {
                self.gateway_probe_unresolved = self.gateway_probe_unresolved.saturating_add(1);
            }
        }
    }

    /// Sums the terminal counters of the probe attempts.
    ///
    /// The termination class counters are subdivisions of
    /// `gateway_termination_received` and are not added a second time.
    pub(crate) fn terminal_total(&self) -> u64 {
        [
            self.gateway_router_info_missing,
            self.gateway_ntcp2_address_unusable,
            self.gateway_dial_request_refused,
            self.gateway_dial_deadline_elapsed,
            self.gateway_termination_received,
            self.gateway_termination_unobserved,
            self.gateway_delivery_queue_full,
            self.gateway_delivery_resource_denied,
            self.gateway_delivery_no_active_session,
            self.gateway_delivery_too_large,
            self.gateway_delivery_deadline_elapsed,
            self.gateway_delivery_cancelled,
            self.gateway_inbound_ack_seen,
            self.gateway_reply_deadline_elapsed,
            self.gateway_probe_unresolved,
        ]
        .into_iter()
        .fold(0_u64, |total, count| total.saturating_add(count))
    }

    /// Returns the class counter for one termination class.
    pub(crate) const fn termination_class_count(&self, class: GatewayTerminationClass) -> u64 {
        match class {
            GatewayTerminationClass::Normal => self.gateway_termination_normal,
            GatewayTerminationClass::Banned => self.gateway_termination_banned,
            GatewayTerminationClass::ClockSkew => self.gateway_termination_clock_skew,
            GatewayTerminationClass::IncompatibleOptions => {
                self.gateway_termination_incompatible_options
            }
            GatewayTerminationClass::IncompatibleSignatureType => {
                self.gateway_termination_incompatible_signature_type
            }
            GatewayTerminationClass::RouterInfoSignatureFailure => {
                self.gateway_termination_router_info_signature_failure
            }
            GatewayTerminationClass::RouterInfoStaticKeyFailure => {
                self.gateway_termination_router_info_static_key_failure
            }
            GatewayTerminationClass::Other => self.gateway_termination_other,
        }
    }

    /// Returns the first termination class with a positive count.
    fn first_termination_class(&self) -> GatewayTerminationClass {
        for class in GatewayTerminationClass::ALL {
            if self.termination_class_count(class) > 0 {
                return class;
            }
        }
        GatewayTerminationClass::Other
    }

    /// Returns the counts keyed by their stable sanitized field names.
    ///
    /// The log lines name the same fields explicitly; the map is the
    /// testable form of that field set.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn counts_by_field(&self) -> BTreeMap<&'static str, u64> {
        let mut counts = BTreeMap::new();
        counts.insert("probe_attempts", self.probe_attempts);
        counts.insert(
            "gateway_router_info_missing",
            self.gateway_router_info_missing,
        );
        counts.insert(
            "gateway_ntcp2_address_unusable",
            self.gateway_ntcp2_address_unusable,
        );
        counts.insert("gateway_dial_requested", self.gateway_dial_requested);
        counts.insert(
            "gateway_dial_request_refused",
            self.gateway_dial_request_refused,
        );
        counts.insert("gateway_link_established", self.gateway_link_established);
        counts.insert(
            "gateway_dial_deadline_elapsed",
            self.gateway_dial_deadline_elapsed,
        );
        counts.insert(
            "gateway_termination_received",
            self.gateway_termination_received,
        );
        counts.insert(
            "gateway_termination_normal",
            self.gateway_termination_normal,
        );
        counts.insert(
            "gateway_termination_banned",
            self.gateway_termination_banned,
        );
        counts.insert(
            "gateway_termination_clock_skew",
            self.gateway_termination_clock_skew,
        );
        counts.insert(
            "gateway_termination_incompatible_options",
            self.gateway_termination_incompatible_options,
        );
        counts.insert(
            "gateway_termination_incompatible_signature_type",
            self.gateway_termination_incompatible_signature_type,
        );
        counts.insert(
            "gateway_termination_router_info_signature_failure",
            self.gateway_termination_router_info_signature_failure,
        );
        counts.insert(
            "gateway_termination_router_info_static_key_failure",
            self.gateway_termination_router_info_static_key_failure,
        );
        counts.insert("gateway_termination_other", self.gateway_termination_other);
        counts.insert(
            "gateway_termination_unobserved",
            self.gateway_termination_unobserved,
        );
        counts.insert("gateway_delivery_accepted", self.gateway_delivery_accepted);
        counts.insert(
            "gateway_delivery_queue_full",
            self.gateway_delivery_queue_full,
        );
        counts.insert(
            "gateway_delivery_resource_denied",
            self.gateway_delivery_resource_denied,
        );
        counts.insert(
            "gateway_delivery_no_active_session",
            self.gateway_delivery_no_active_session,
        );
        counts.insert(
            "gateway_delivery_too_large",
            self.gateway_delivery_too_large,
        );
        counts.insert(
            "gateway_delivery_deadline_elapsed",
            self.gateway_delivery_deadline_elapsed,
        );
        counts.insert(
            "gateway_delivery_cancelled",
            self.gateway_delivery_cancelled,
        );
        counts.insert("gateway_inbound_ack_seen", self.gateway_inbound_ack_seen);
        counts.insert(
            "gateway_reply_deadline_elapsed",
            self.gateway_reply_deadline_elapsed,
        );
        counts.insert("gateway_probe_unresolved", self.gateway_probe_unresolved);
        counts
    }
}

/// One typed stage of the unchanged trial path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TrialStage {
    /// The trial page SYN left over an outbound tunnel.
    SynSent,
    /// The trial streaming SYN-ACK was observed.
    SynAckSeen,
    /// The trial request bytes were sent.
    RequestSent,
    /// The trial page fetch ended at its deadline.
    Deadline,
}

/// Stage counts of the unchanged trial path.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct TrialStageCounts {
    pub(crate) trial_syn_sent: u64,
    pub(crate) trial_syn_ack_seen: u64,
    pub(crate) trial_request_sent: u64,
    pub(crate) trial_deadline: u64,
}

impl TrialStageCounts {
    fn add(&mut self, stage: TrialStage) {
        match stage {
            TrialStage::SynSent => {
                self.trial_syn_sent = self.trial_syn_sent.saturating_add(1);
            }
            TrialStage::SynAckSeen => {
                self.trial_syn_ack_seen = self.trial_syn_ack_seen.saturating_add(1);
            }
            TrialStage::RequestSent => {
                self.trial_request_sent = self.trial_request_sent.saturating_add(1);
            }
            TrialStage::Deadline => {
                self.trial_deadline = self.trial_deadline.saturating_add(1);
            }
        }
    }
}

/// One 8-character gateway prefix with its own counters.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GatewayPrefixSnapshot {
    pub(crate) prefix: String,
    pub(crate) counts: GatewayBoundaryCounts,
}

/// The sanitized snapshot the oracle reads.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct GatewayBoundarySnapshot {
    pub(crate) probe: GatewayBoundaryCounts,
    pub(crate) trial: TrialStageCounts,
    pub(crate) prefixes: Vec<GatewayPrefixSnapshot>,
}

struct GatewayBoundaryState {
    aggregate: GatewayBoundaryCounts,
    prefixes: BTreeMap<[u8; 4], GatewayBoundaryCounts>,
    trial: TrialStageCounts,
}

/// Shared, bounded counters for the gateway-boundary probe.
///
/// The trial runner starts attempts, the streaming delivery owner adds
/// samples, and the supervisor snapshots the counters at shutdown. The lock
/// is a leaf lock: no other lock is taken while it is held and no I/O runs
/// under it.
pub(crate) struct GatewayBoundaryCounters {
    state: StdMutex<GatewayBoundaryState>,
}

impl Default for GatewayBoundaryCounters {
    fn default() -> Self {
        Self::new()
    }
}

impl GatewayBoundaryCounters {
    /// Constructs zero counters.
    pub(crate) fn new() -> Self {
        Self {
            state: StdMutex::new(GatewayBoundaryState {
                aggregate: GatewayBoundaryCounts::default(),
                prefixes: BTreeMap::new(),
                trial: TrialStageCounts::default(),
            }),
        }
    }

    /// Starts one attempt for a gateway prefix.
    ///
    /// Returns `false` when the prefix was already attempted or the
    /// bounded prefix set is full; a refused start adds no attempt counter,
    /// so the terminal-sum invariant cannot be broken by a bounded refusal.
    pub(crate) fn begin_attempt(&self, gateway: &RouterHash) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let prefix = gateway_prefix(gateway);
        if state.prefixes.contains_key(&prefix) {
            return false;
        }
        if state.prefixes.len() >= MAX_GATEWAY_PROBE_PREFIXES {
            return false;
        }
        let mut counts = GatewayBoundaryCounts::default();
        counts.add(GatewayBoundaryCounter::ProbeAttempt);
        state.aggregate.add(GatewayBoundaryCounter::ProbeAttempt);
        state.prefixes.insert(prefix, counts);
        true
    }

    /// Returns whether the gateway prefix was already attempted.
    pub(crate) fn prefix_attempted(&self, gateway: &RouterHash) -> bool {
        let Ok(state) = self.state.lock() else {
            return false;
        };
        state.prefixes.contains_key(&gateway_prefix(gateway))
    }

    /// Records one typed counter for a gateway prefix and the aggregate.
    pub(crate) fn note(&self, gateway: &RouterHash, counter: GatewayBoundaryCounter) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let prefix = gateway_prefix(gateway);
        state.aggregate.add(counter);
        if let Some(counts) = state.prefixes.get_mut(&prefix) {
            counts.add(counter);
        }
    }

    /// Records one typed stage of the unchanged trial path.
    pub(crate) fn note_trial_stage(&self, stage: TrialStage) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.trial.add(stage);
    }

    /// Returns how many trial streaming SYN-ACK observations were recorded.
    pub(crate) fn trial_syn_ack_seen(&self) -> u64 {
        self.state
            .lock()
            .map(|state| state.trial.trial_syn_ack_seen)
            .unwrap_or(0)
    }

    /// Returns the sanitized snapshot.
    pub(crate) fn snapshot(&self) -> GatewayBoundarySnapshot {
        let Ok(state) = self.state.lock() else {
            return GatewayBoundarySnapshot::default();
        };
        GatewayBoundarySnapshot {
            probe: state.aggregate.clone(),
            trial: state.trial,
            prefixes: state
                .prefixes
                .iter()
                .map(|(prefix, counts)| GatewayPrefixSnapshot {
                    prefix: prefix_label(*prefix),
                    counts: counts.clone(),
                })
                .collect(),
        }
    }

    /// Emits the per-gateway-prefix counters for one terminal attempt.
    ///
    /// The line carries the 8-character prefix and counts only.
    pub(crate) fn log_prefix(&self, gateway: &RouterHash) {
        let prefix = gateway_prefix(gateway);
        let counts = self
            .state
            .lock()
            .ok()
            .and_then(|state| state.prefixes.get(&prefix).cloned());
        if let Some(counts) = counts {
            log_prefix_counts(&prefix_label(prefix), &counts);
        }
    }

    /// Emits the aggregate snapshot, the trial stage counts and one line
    /// per gateway prefix.
    pub(crate) fn log_snapshot(&self) {
        let snapshot = self.snapshot();
        let outcome = classify_gateway_boundary(&snapshot);
        let c = &snapshot.probe;
        tracing::info!(
            probe_attempts = c.probe_attempts,
            gateway_router_info_missing = c.gateway_router_info_missing,
            gateway_ntcp2_address_unusable = c.gateway_ntcp2_address_unusable,
            gateway_dial_requested = c.gateway_dial_requested,
            gateway_dial_request_refused = c.gateway_dial_request_refused,
            gateway_link_established = c.gateway_link_established,
            gateway_dial_deadline_elapsed = c.gateway_dial_deadline_elapsed,
            gateway_termination_received = c.gateway_termination_received,
            gateway_termination_normal = c.gateway_termination_normal,
            gateway_termination_banned = c.gateway_termination_banned,
            gateway_termination_clock_skew = c.gateway_termination_clock_skew,
            gateway_termination_incompatible_options =
                c.gateway_termination_incompatible_options,
            gateway_termination_incompatible_signature_type =
                c.gateway_termination_incompatible_signature_type,
            gateway_termination_router_info_signature_failure =
                c.gateway_termination_router_info_signature_failure,
            gateway_termination_router_info_static_key_failure =
                c.gateway_termination_router_info_static_key_failure,
            gateway_termination_other = c.gateway_termination_other,
            gateway_termination_unobserved = c.gateway_termination_unobserved,
            gateway_delivery_accepted = c.gateway_delivery_accepted,
            gateway_delivery_queue_full = c.gateway_delivery_queue_full,
            gateway_delivery_resource_denied = c.gateway_delivery_resource_denied,
            gateway_delivery_no_active_session = c.gateway_delivery_no_active_session,
            gateway_delivery_too_large = c.gateway_delivery_too_large,
            gateway_delivery_deadline_elapsed = c.gateway_delivery_deadline_elapsed,
            gateway_delivery_cancelled = c.gateway_delivery_cancelled,
            gateway_inbound_ack_seen = c.gateway_inbound_ack_seen,
            gateway_reply_deadline_elapsed = c.gateway_reply_deadline_elapsed,
            gateway_probe_unresolved = c.gateway_probe_unresolved,
            terminal_total = c.terminal_total(),
            trial_syn_sent = snapshot.trial.trial_syn_sent,
            trial_syn_ack_seen = snapshot.trial.trial_syn_ack_seen,
            trial_request_sent = snapshot.trial.trial_request_sent,
            trial_deadline = snapshot.trial.trial_deadline,
            oracle_cause = outcome.cause(),
            oracle_label = %outcome.label(),
            "gateway boundary snapshot"
        );
        for prefix in &snapshot.prefixes {
            log_prefix_counts(&prefix.prefix, &prefix.counts);
        }
    }
}

fn log_prefix_counts(prefix: &str, c: &GatewayBoundaryCounts) {
    tracing::info!(
        gateway_prefix = %prefix,
        probe_attempts = c.probe_attempts,
        gateway_router_info_missing = c.gateway_router_info_missing,
        gateway_ntcp2_address_unusable = c.gateway_ntcp2_address_unusable,
        gateway_dial_requested = c.gateway_dial_requested,
        gateway_dial_request_refused = c.gateway_dial_request_refused,
        gateway_link_established = c.gateway_link_established,
        gateway_dial_deadline_elapsed = c.gateway_dial_deadline_elapsed,
        gateway_termination_received = c.gateway_termination_received,
        gateway_termination_normal = c.gateway_termination_normal,
        gateway_termination_banned = c.gateway_termination_banned,
        gateway_termination_clock_skew = c.gateway_termination_clock_skew,
        gateway_termination_incompatible_options = c.gateway_termination_incompatible_options,
        gateway_termination_incompatible_signature_type =
            c.gateway_termination_incompatible_signature_type,
        gateway_termination_router_info_signature_failure =
            c.gateway_termination_router_info_signature_failure,
        gateway_termination_router_info_static_key_failure =
            c.gateway_termination_router_info_static_key_failure,
        gateway_termination_other = c.gateway_termination_other,
        gateway_termination_unobserved = c.gateway_termination_unobserved,
        gateway_delivery_accepted = c.gateway_delivery_accepted,
        gateway_delivery_queue_full = c.gateway_delivery_queue_full,
        gateway_delivery_resource_denied = c.gateway_delivery_resource_denied,
        gateway_delivery_no_active_session = c.gateway_delivery_no_active_session,
        gateway_delivery_too_large = c.gateway_delivery_too_large,
        gateway_delivery_deadline_elapsed = c.gateway_delivery_deadline_elapsed,
        gateway_delivery_cancelled = c.gateway_delivery_cancelled,
        gateway_inbound_ack_seen = c.gateway_inbound_ack_seen,
        gateway_reply_deadline_elapsed = c.gateway_reply_deadline_elapsed,
        gateway_probe_unresolved = c.gateway_probe_unresolved,
        terminal_total = c.terminal_total(),
        "gateway boundary prefix"
    );
}

/// Why no NTCP2 link to the lease gateway was established.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GatewayBoundarySubReason {
    /// No validated RouterInfo for the gateway in the local netdb.
    RouterInfoMissing,
    /// A record is present but no usable public NTCP2 address is admitted.
    Ntcp2AddressUnusable,
    /// The bounded dial queue refused the request.
    DialRequestRefused,
    /// The bounded link wait ended with no link.
    DialDeadlineElapsed,
}

impl GatewayBoundarySubReason {
    /// Returns the sanitized sub-reason label.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::RouterInfoMissing => "router_info_missing",
            Self::Ntcp2AddressUnusable => "ntcp2_address_unusable",
            Self::DialRequestRefused => "dial_request_refused",
            Self::DialDeadlineElapsed => "dial_deadline_elapsed",
        }
    }
}

/// The typed rejection recorded for (b).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GatewayRejectionLabel {
    /// A typed peer termination of the given class.
    Termination(GatewayTerminationClass),
    /// The delivery queue was full.
    QueueFull,
    /// A shared resource budget denied admission.
    ResourceDenied,
    /// The encoded envelope exceeded the transport boundary.
    TooLarge,
    /// The delivery deadline had already elapsed.
    DeadlineElapsed,
}

impl GatewayRejectionLabel {
    /// Returns the sanitized rejection label.
    pub(crate) fn label(self) -> String {
        match self {
            Self::Termination(class) => format!("termination_{}", class.label()),
            Self::QueueFull => "queue_full".to_owned(),
            Self::ResourceDenied => "resource_denied".to_owned(),
            Self::TooLarge => "too_large".to_owned(),
            Self::DeadlineElapsed => "deadline_elapsed".to_owned(),
        }
    }
}

/// The oracle result over one snapshot.
///
/// `RemoteObepLeg` is the only positive outcome: a delivery accepted at
/// i2pr's own OBEP boundary and a SYN-ACK observed after it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GatewayBoundaryOutcome {
    /// (a) no NTCP2 link to the lease gateway, with its typed sub-reason.
    NoNtcp2Link(GatewayBoundarySubReason),
    /// (b) the gateway rejected the outbound link, with its typed label.
    GatewayRejected(GatewayRejectionLabel),
    /// (c) accepted delivery with no SYN-ACK at the reply deadline.
    NoInboundSynAck,
    /// Positive at i2pr's own OBEP boundary.
    RemoteObepLeg,
    /// The snapshot proves no cause.
    Unresolved,
}

impl GatewayBoundaryOutcome {
    /// Returns the sanitized cause label.
    pub(crate) const fn cause(self) -> &'static str {
        match self {
            Self::NoNtcp2Link(_) => "no_ntcp2_link",
            Self::GatewayRejected(_) => "gateway_rejected",
            Self::NoInboundSynAck => "no_inbound_syn_ack",
            Self::RemoteObepLeg => "remote_obep_leg",
            Self::Unresolved => "unresolved",
        }
    }

    /// Returns the sanitized outcome label.
    pub(crate) fn label(self) -> String {
        match self {
            Self::NoNtcp2Link(reason) => format!("no_ntcp2_link_{}", reason.label()),
            Self::GatewayRejected(label) => format!("gateway_rejected_{}", label.label()),
            Self::NoInboundSynAck => "no_inbound_syn_ack".to_owned(),
            Self::RemoteObepLeg => "remote_obep_leg".to_owned(),
            Self::Unresolved => "unresolved".to_owned(),
        }
    }

    /// Returns whether the outcome is the positive own-OBEP result.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) const fn is_positive(self) -> bool {
        matches!(self, Self::RemoteObepLeg)
    }
}

/// Classifies one snapshot.
///
/// The order is the oracle table: no attempt yields `Unresolved`; a snapshot
/// with no established link yields (a) from the first recorded sub-reason;
/// a typed termination or a refusal on a live link yields (b); accepted
/// delivery yields `RemoteObepLeg` with a SYN-ACK, `NoInboundSynAck` at the
/// reply deadline, and `Unresolved` otherwise. `NoActiveSession`,
/// `Cancelled` and `TerminationUnobserved` never yield (b).
pub(crate) fn classify_gateway_boundary(
    snapshot: &GatewayBoundarySnapshot,
) -> GatewayBoundaryOutcome {
    classify_gateway_boundary_counts(&snapshot.probe)
}

/// Classifies one counter set by the oracle table.
pub(crate) fn classify_gateway_boundary_counts(
    counts: &GatewayBoundaryCounts,
) -> GatewayBoundaryOutcome {
    if counts.probe_attempts == 0 {
        return GatewayBoundaryOutcome::Unresolved;
    }
    if counts.gateway_link_established == 0 {
        if counts.gateway_router_info_missing > 0 {
            return GatewayBoundaryOutcome::NoNtcp2Link(
                GatewayBoundarySubReason::RouterInfoMissing,
            );
        }
        if counts.gateway_ntcp2_address_unusable > 0 {
            return GatewayBoundaryOutcome::NoNtcp2Link(
                GatewayBoundarySubReason::Ntcp2AddressUnusable,
            );
        }
        if counts.gateway_dial_request_refused > 0 {
            return GatewayBoundaryOutcome::NoNtcp2Link(
                GatewayBoundarySubReason::DialRequestRefused,
            );
        }
        if counts.gateway_dial_deadline_elapsed > 0 {
            return GatewayBoundaryOutcome::NoNtcp2Link(
                GatewayBoundarySubReason::DialDeadlineElapsed,
            );
        }
        return GatewayBoundaryOutcome::Unresolved;
    }
    if counts.gateway_termination_received > 0 {
        let class = counts.first_termination_class();
        return GatewayBoundaryOutcome::GatewayRejected(GatewayRejectionLabel::Termination(class));
    }
    if counts.gateway_delivery_queue_full > 0 {
        return GatewayBoundaryOutcome::GatewayRejected(GatewayRejectionLabel::QueueFull);
    }
    if counts.gateway_delivery_resource_denied > 0 {
        return GatewayBoundaryOutcome::GatewayRejected(GatewayRejectionLabel::ResourceDenied);
    }
    if counts.gateway_delivery_too_large > 0 {
        return GatewayBoundaryOutcome::GatewayRejected(GatewayRejectionLabel::TooLarge);
    }
    if counts.gateway_delivery_deadline_elapsed > 0 {
        return GatewayBoundaryOutcome::GatewayRejected(GatewayRejectionLabel::DeadlineElapsed);
    }
    if counts.gateway_delivery_accepted > 0 {
        if counts.gateway_inbound_ack_seen > 0 {
            return GatewayBoundaryOutcome::RemoteObepLeg;
        }
        if counts.gateway_reply_deadline_elapsed > 0 {
            return GatewayBoundaryOutcome::NoInboundSynAck;
        }
    }
    GatewayBoundaryOutcome::Unresolved
}

/// Returns the 8-character lowercase hex label of a gateway prefix.
fn prefix_label(prefix: [u8; 4]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        prefix[0], prefix[1], prefix[2], prefix[3]
    )
}

/// Returns the first four bytes of a gateway router hash.
fn gateway_prefix(gateway: &RouterHash) -> [u8; 4] {
    let bytes = gateway.as_bytes();
    [bytes[0], bytes[1], bytes[2], bytes[3]]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gateway(seed: u8) -> RouterHash {
        RouterHash::from_bytes([seed; 32])
    }

    fn counts_with(counters: &[GatewayBoundaryCounter]) -> GatewayBoundaryCounts {
        let mut counts = GatewayBoundaryCounts::default();
        for counter in counters {
            counts.add(*counter);
        }
        counts
    }

    #[test]
    fn zero_snapshot_is_unresolved() {
        let counters = GatewayBoundaryCounters::new();
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.probe.probe_attempts, 0);
        assert_eq!(snapshot.probe.terminal_total(), 0);
        assert!(snapshot.prefixes.is_empty());
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::Unresolved
        );
        assert_eq!(snapshot.probe.counts_by_field().len(), FIELD_COUNT);
    }

    const FIELD_COUNT: usize = 27;

    #[test]
    fn every_terminal_counter_sums_to_the_attempts() {
        let terminal = [
            GatewayBoundaryCounter::RouterInfoMissing,
            GatewayBoundaryCounter::Ntcp2AddressUnusable,
            GatewayBoundaryCounter::DialRequestRefused,
            GatewayBoundaryCounter::DialDeadlineElapsed,
            GatewayBoundaryCounter::Termination(GatewayTerminationClass::Normal),
            GatewayBoundaryCounter::TerminationUnobserved,
            GatewayBoundaryCounter::DeliveryQueueFull,
            GatewayBoundaryCounter::DeliveryResourceDenied,
            GatewayBoundaryCounter::DeliveryNoActiveSession,
            GatewayBoundaryCounter::DeliveryTooLarge,
            GatewayBoundaryCounter::DeliveryDeadlineElapsed,
            GatewayBoundaryCounter::DeliveryCancelled,
            GatewayBoundaryCounter::InboundAckSeen,
            GatewayBoundaryCounter::ReplyDeadlineElapsed,
            GatewayBoundaryCounter::ProbeUnresolved,
        ];
        for counter in terminal {
            let counters = GatewayBoundaryCounters::new();
            assert!(counters.begin_attempt(&gateway(0x11)));
            counters.note(&gateway(0x11), counter);
            let snapshot = counters.snapshot();
            assert_eq!(
                snapshot.probe.terminal_total(),
                snapshot.probe.probe_attempts,
                "counter {counter:?} must be terminal exactly once"
            );
            assert_eq!(snapshot.probe.terminal_total(), 1);
            assert_eq!(snapshot.prefixes[0].counts.terminal_total(), 1);
        }
    }

    #[test]
    fn every_termination_class_is_one_terminal_with_its_class_counter() {
        for class in GatewayTerminationClass::ALL {
            let counters = GatewayBoundaryCounters::new();
            assert!(counters.begin_attempt(&gateway(0x22)));
            counters.note(&gateway(0x22), GatewayBoundaryCounter::Termination(class));
            let snapshot = counters.snapshot();
            assert_eq!(snapshot.probe.gateway_termination_received, 1);
            assert_eq!(snapshot.probe.termination_class_count(class), 1);
            assert_eq!(snapshot.probe.terminal_total(), 1);
            assert_eq!(
                classify_gateway_boundary_counts(&counts_with(&[
                    GatewayBoundaryCounter::ProbeAttempt,
                    GatewayBoundaryCounter::LinkEstablished,
                    GatewayBoundaryCounter::Termination(class),
                ])),
                GatewayBoundaryOutcome::GatewayRejected(GatewayRejectionLabel::Termination(class))
            );
        }
    }

    #[test]
    fn non_terminal_counters_do_not_end_an_attempt() {
        for counter in [
            GatewayBoundaryCounter::DialRequested,
            GatewayBoundaryCounter::LinkEstablished,
            GatewayBoundaryCounter::DeliveryAccepted,
        ] {
            let counts = counts_with(&[GatewayBoundaryCounter::ProbeAttempt, counter]);
            assert_eq!(counts.terminal_total(), 0, "counter {counter:?}");
        }
    }

    #[test]
    fn one_attempt_per_prefix_and_bounded_prefix_set() {
        let counters = GatewayBoundaryCounters::new();
        assert!(counters.begin_attempt(&gateway(0x31)));
        assert!(!counters.begin_attempt(&gateway(0x31)));
        assert!(counters.prefix_attempted(&gateway(0x31)));
        assert!(!counters.prefix_attempted(&gateway(0x32)));
        for seed in 0x32..0x39 {
            assert!(counters.begin_attempt(&gateway(seed)));
        }
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.prefixes.len(), MAX_GATEWAY_PROBE_PREFIXES);
        assert_eq!(
            snapshot.probe.probe_attempts,
            MAX_GATEWAY_PROBE_PREFIXES as u64
        );
        assert!(!counters.begin_attempt(&gateway(0x39)));
        assert!(!counters.begin_attempt(&gateway(0x7f)));
        assert_eq!(
            counters.snapshot().probe.probe_attempts,
            MAX_GATEWAY_PROBE_PREFIXES as u64
        );
    }

    #[test]
    fn snapshot_prefix_labels_are_eight_hex_characters() {
        let counters = GatewayBoundaryCounters::new();
        let gateway = RouterHash::from_bytes([
            0xab, 0xcd, 0x01, 0x23, 0x45, 0x67, 0x89, 0x01, 0x23, 0x45, 0x67, 0x89, 0x01, 0x23,
            0x45, 0x67, 0x89, 0x01, 0x23, 0x45, 0x67, 0x89, 0x01, 0x23, 0x45, 0x67, 0x89, 0x01,
            0x23, 0x45, 0x67, 0x89,
        ]);
        assert!(counters.begin_attempt(&gateway));
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.prefixes[0].prefix, "abcd0123");
        assert_eq!(snapshot.prefixes[0].prefix.len(), 8);
        assert!(
            snapshot.prefixes[0]
                .prefix
                .chars()
                .all(|c| c.is_ascii_hexdigit())
        );
    }

    #[test]
    fn field_names_are_the_documented_typed_set() {
        let names: Vec<&'static str> = GatewayBoundaryCounts::default()
            .counts_by_field()
            .into_keys()
            .collect();
        for expected in [
            "probe_attempts",
            "gateway_router_info_missing",
            "gateway_ntcp2_address_unusable",
            "gateway_dial_requested",
            "gateway_dial_request_refused",
            "gateway_link_established",
            "gateway_dial_deadline_elapsed",
            "gateway_termination_received",
            "gateway_termination_normal",
            "gateway_termination_banned",
            "gateway_termination_clock_skew",
            "gateway_termination_incompatible_options",
            "gateway_termination_incompatible_signature_type",
            "gateway_termination_router_info_signature_failure",
            "gateway_termination_router_info_static_key_failure",
            "gateway_termination_other",
            "gateway_termination_unobserved",
            "gateway_delivery_accepted",
            "gateway_delivery_queue_full",
            "gateway_delivery_resource_denied",
            "gateway_delivery_no_active_session",
            "gateway_delivery_too_large",
            "gateway_delivery_deadline_elapsed",
            "gateway_delivery_cancelled",
            "gateway_inbound_ack_seen",
            "gateway_reply_deadline_elapsed",
            "gateway_probe_unresolved",
        ] {
            assert!(names.contains(&expected), "missing field {expected}");
        }
        assert_eq!(names.len(), FIELD_COUNT);
        assert!(
            names
                .iter()
                .all(|name| name.starts_with("gateway_") || *name == "probe_attempts")
        );
    }

    #[test]
    fn oracle_names_each_link_sub_reason() {
        for (counter, reason) in [
            (
                GatewayBoundaryCounter::RouterInfoMissing,
                GatewayBoundarySubReason::RouterInfoMissing,
            ),
            (
                GatewayBoundaryCounter::Ntcp2AddressUnusable,
                GatewayBoundarySubReason::Ntcp2AddressUnusable,
            ),
            (
                GatewayBoundaryCounter::DialRequestRefused,
                GatewayBoundarySubReason::DialRequestRefused,
            ),
            (
                GatewayBoundaryCounter::DialDeadlineElapsed,
                GatewayBoundarySubReason::DialDeadlineElapsed,
            ),
        ] {
            let outcome = classify_gateway_boundary_counts(&counts_with(&[
                GatewayBoundaryCounter::ProbeAttempt,
                GatewayBoundaryCounter::DialRequested,
                counter,
            ]));
            assert_eq!(
                outcome,
                GatewayBoundaryOutcome::NoNtcp2Link(reason),
                "counter {counter:?}"
            );
            assert_eq!(outcome.cause(), "no_ntcp2_link");
        }
    }

    #[test]
    fn oracle_silent_or_untyped_attempt_is_unresolved() {
        for counters in [
            vec![
                GatewayBoundaryCounter::ProbeAttempt,
                GatewayBoundaryCounter::DialRequested,
            ],
            vec![
                GatewayBoundaryCounter::ProbeAttempt,
                GatewayBoundaryCounter::DialRequested,
                GatewayBoundaryCounter::ProbeUnresolved,
            ],
            vec![
                GatewayBoundaryCounter::ProbeAttempt,
                GatewayBoundaryCounter::LinkEstablished,
                GatewayBoundaryCounter::TerminationUnobserved,
            ],
            vec![
                GatewayBoundaryCounter::ProbeAttempt,
                GatewayBoundaryCounter::LinkEstablished,
                GatewayBoundaryCounter::DeliveryNoActiveSession,
            ],
            vec![
                GatewayBoundaryCounter::ProbeAttempt,
                GatewayBoundaryCounter::LinkEstablished,
                GatewayBoundaryCounter::DeliveryCancelled,
            ],
            vec![
                GatewayBoundaryCounter::ProbeAttempt,
                GatewayBoundaryCounter::LinkEstablished,
                GatewayBoundaryCounter::DeliveryAccepted,
            ],
            vec![
                GatewayBoundaryCounter::ProbeAttempt,
                GatewayBoundaryCounter::LinkEstablished,
                GatewayBoundaryCounter::DeliveryAccepted,
                GatewayBoundaryCounter::ProbeUnresolved,
            ],
        ] {
            let outcome = classify_gateway_boundary_counts(&counts_with(&counters));
            assert_eq!(
                outcome,
                GatewayBoundaryOutcome::Unresolved,
                "counters {counters:?}"
            );
            assert!(!matches!(
                outcome,
                GatewayBoundaryOutcome::GatewayRejected(_)
            ));
        }
    }

    #[test]
    fn oracle_delivery_refusals_on_a_live_link_are_gateway_rejected() {
        for (counter, label) in [
            (
                GatewayBoundaryCounter::DeliveryQueueFull,
                GatewayRejectionLabel::QueueFull,
            ),
            (
                GatewayBoundaryCounter::DeliveryResourceDenied,
                GatewayRejectionLabel::ResourceDenied,
            ),
            (
                GatewayBoundaryCounter::DeliveryTooLarge,
                GatewayRejectionLabel::TooLarge,
            ),
            (
                GatewayBoundaryCounter::DeliveryDeadlineElapsed,
                GatewayRejectionLabel::DeadlineElapsed,
            ),
        ] {
            let outcome = classify_gateway_boundary_counts(&counts_with(&[
                GatewayBoundaryCounter::ProbeAttempt,
                GatewayBoundaryCounter::LinkEstablished,
                counter,
            ]));
            assert_eq!(outcome, GatewayBoundaryOutcome::GatewayRejected(label));
            assert_eq!(outcome.cause(), "gateway_rejected");
        }
    }

    #[test]
    fn oracle_accepted_reply_deadline_is_no_inbound_syn_ack() {
        let outcome = classify_gateway_boundary_counts(&counts_with(&[
            GatewayBoundaryCounter::ProbeAttempt,
            GatewayBoundaryCounter::LinkEstablished,
            GatewayBoundaryCounter::DeliveryAccepted,
            GatewayBoundaryCounter::ReplyDeadlineElapsed,
        ]));
        assert_eq!(outcome, GatewayBoundaryOutcome::NoInboundSynAck);
        assert_eq!(outcome.cause(), "no_inbound_syn_ack");
        assert!(!outcome.is_positive());
    }

    #[test]
    fn oracle_accepted_ack_is_remote_obep_leg() {
        let outcome = classify_gateway_boundary_counts(&counts_with(&[
            GatewayBoundaryCounter::ProbeAttempt,
            GatewayBoundaryCounter::LinkEstablished,
            GatewayBoundaryCounter::DeliveryAccepted,
            GatewayBoundaryCounter::InboundAckSeen,
        ]));
        assert_eq!(outcome, GatewayBoundaryOutcome::RemoteObepLeg);
        assert_eq!(outcome.cause(), "remote_obep_leg");
        assert!(outcome.is_positive());
    }

    #[test]
    fn terminated_attempt_first_link_gate_wins_only_without_a_link() {
        let counts = counts_with(&[
            GatewayBoundaryCounter::ProbeAttempt,
            GatewayBoundaryCounter::DialDeadlineElapsed,
            GatewayBoundaryCounter::LinkEstablished,
            GatewayBoundaryCounter::DeliveryQueueFull,
        ]);
        assert_eq!(
            classify_gateway_boundary_counts(&counts),
            GatewayBoundaryOutcome::GatewayRejected(GatewayRejectionLabel::QueueFull)
        );
    }

    #[test]
    fn per_prefix_verdicts_do_not_mask_each_other() {
        let counters = GatewayBoundaryCounters::new();
        let missing = gateway(0x41);
        let accepted = gateway(0x42);
        assert!(counters.begin_attempt(&missing));
        counters.note(&missing, GatewayBoundaryCounter::RouterInfoMissing);
        assert!(counters.begin_attempt(&accepted));
        counters.note(&accepted, GatewayBoundaryCounter::LinkEstablished);
        counters.note(&accepted, GatewayBoundaryCounter::DeliveryAccepted);
        counters.note(&accepted, GatewayBoundaryCounter::InboundAckSeen);
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.prefixes.len(), 2);
        let missing_prefix = snapshot
            .prefixes
            .iter()
            .find(|prefix| prefix.prefix == "41414141")
            .expect("missing prefix");
        let accepted_prefix = snapshot
            .prefixes
            .iter()
            .find(|prefix| prefix.prefix == "42424242")
            .expect("accepted prefix");
        assert_eq!(
            classify_gateway_boundary_counts(&missing_prefix.counts),
            GatewayBoundaryOutcome::NoNtcp2Link(GatewayBoundarySubReason::RouterInfoMissing)
        );
        assert_eq!(
            classify_gateway_boundary_counts(&accepted_prefix.counts),
            GatewayBoundaryOutcome::RemoteObepLeg
        );
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::RemoteObepLeg
        );
    }

    #[test]
    fn trial_stage_counts_are_typed_and_separate() {
        let counters = GatewayBoundaryCounters::new();
        counters.note_trial_stage(TrialStage::SynSent);
        counters.note_trial_stage(TrialStage::SynSent);
        counters.note_trial_stage(TrialStage::SynAckSeen);
        counters.note_trial_stage(TrialStage::RequestSent);
        counters.note_trial_stage(TrialStage::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.trial.trial_syn_sent, 2);
        assert_eq!(snapshot.trial.trial_syn_ack_seen, 1);
        assert_eq!(snapshot.trial.trial_request_sent, 1);
        assert_eq!(snapshot.trial.trial_deadline, 1);
        assert_eq!(counters.trial_syn_ack_seen(), 1);
        assert_eq!(snapshot.probe.probe_attempts, 0);
    }
}
