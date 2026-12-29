//! Typed counters and the pure oracle for the return-path boundary.
//!
//! The boundary is what this router can observe: every inbound I2NP message
//! presented to the trial destination, the typed inbound `TunnelData`
//! dispatch outcome or error class, the recovered garlic dispatch report and
//! its typed rejection class, the trial streaming SYN-ACK stages per
//! destination prefix, the per-probe reply attribution, and one bounded
//! own-inbound-tunnel echo. Nothing here observes a remote router's internal
//! state, and no log line alone names a cause.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex as StdMutex;

use i2pr_client::{InboundEciesForm, InboundTagProvenance};

use crate::gateway_boundary::{
    GatewayBoundaryOutcome, GatewayBoundarySnapshot, GatewayBoundarySubReason,
    GatewayRejectionLabel, TrialStage,
};
use crate::inbound_dispatch::{InboundDispatchError, InboundDispatchOutcome};
use crate::sam::streams::{RouterGarlicRejection, RouterInboundDispatchReport};

/// Maximum distinct 8-character destination prefixes one window tracks.
pub(crate) const MAX_RETURN_PATH_DESTINATION_PREFIXES: usize = 8;
/// Maximum concurrent accepted-probe reply waits.
pub(crate) const MAX_PROBE_REPLY_WAITS: usize = 8;
/// Bounded reply wait for the trial streaming SYN-ACK after accepted delivery.
/// Covers the trial page deadline.
pub(crate) const RETURN_PATH_REPLY_WAIT_MS: u64 = 180_000;
/// Maximum remembered stage SYN-ACK events per destination prefix waiting
/// for their dispatch-report pair.
const MAX_PROBE_SYNACK_PAIRING_EVENTS: usize = 8;

/// Returns the first four bytes of a 32-byte hash.
pub(crate) fn prefix_of_bytes(bytes: &[u8; 32]) -> [u8; 4] {
    [bytes[0], bytes[1], bytes[2], bytes[3]]
}

/// Returns the 8-character lowercase hex label of a prefix.
pub(crate) fn prefix_label(prefix: [u8; 4]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        prefix[0], prefix[1], prefix[2], prefix[3]
    )
}

/// One typed inbound dispatch outcome class.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InboundOutcomeClass {
    CellAccepted,
    DatabaseStoreComplete,
    DatabaseSearchReplyComplete,
    DeliveryStatusComplete,
    GarlicComplete,
}

impl InboundOutcomeClass {
    /// Every outcome class in one fixed order.
    pub(crate) const ALL: [Self; 5] = [
        Self::CellAccepted,
        Self::DatabaseStoreComplete,
        Self::DatabaseSearchReplyComplete,
        Self::DeliveryStatusComplete,
        Self::GarlicComplete,
    ];

    fn from_outcome(outcome: &InboundDispatchOutcome) -> Self {
        match outcome {
            InboundDispatchOutcome::CellAccepted => Self::CellAccepted,
            InboundDispatchOutcome::DatabaseStoreComplete { .. } => Self::DatabaseStoreComplete,
            InboundDispatchOutcome::DatabaseSearchReplyComplete { .. } => {
                Self::DatabaseSearchReplyComplete
            }
            InboundDispatchOutcome::DeliveryStatusComplete { .. } => Self::DeliveryStatusComplete,
            InboundDispatchOutcome::GarlicComplete { .. } => Self::GarlicComplete,
        }
    }

    /// Returns the sanitized class label.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::CellAccepted => "cell_accepted",
            Self::DatabaseStoreComplete => "database_store_complete",
            Self::DatabaseSearchReplyComplete => "database_search_reply_complete",
            Self::DeliveryStatusComplete => "delivery_status_complete",
            Self::GarlicComplete => "garlic_complete",
        }
    }
}

/// One typed inbound dispatch error class.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InboundErrorClass {
    UnknownTunnel,
    InvalidTunnel,
    EndpointRole,
    Codec,
    UnsupportedBody,
    Expired,
    NoActiveInbound,
}

impl InboundErrorClass {
    /// Every error class in one fixed order.
    pub(crate) const ALL: [Self; 7] = [
        Self::UnknownTunnel,
        Self::InvalidTunnel,
        Self::EndpointRole,
        Self::Codec,
        Self::UnsupportedBody,
        Self::Expired,
        Self::NoActiveInbound,
    ];

    fn from_error(error: &InboundDispatchError) -> Self {
        match error {
            InboundDispatchError::UnknownTunnelId(_) => Self::UnknownTunnel,
            InboundDispatchError::InvalidTunnelId => Self::InvalidTunnel,
            InboundDispatchError::EndpointRole(_) => Self::EndpointRole,
            InboundDispatchError::Codec(_) => Self::Codec,
            InboundDispatchError::UnsupportedBodyType { .. } => Self::UnsupportedBody,
            InboundDispatchError::Expired => Self::Expired,
            InboundDispatchError::NoActiveInbound(_) => Self::NoActiveInbound,
        }
    }

    /// Returns the sanitized class label.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::UnknownTunnel => "unknown_tunnel",
            Self::InvalidTunnel => "invalid_tunnel",
            Self::EndpointRole => "endpoint_role",
            Self::Codec => "codec",
            Self::UnsupportedBody => "unsupported_body",
            Self::Expired => "expired",
            Self::NoActiveInbound => "no_active_inbound",
        }
    }
}

/// Bounded counters for every inbound message presented to the trial
/// destination.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct InboundBoundaryCounts {
    pub(crate) inbound_considered: u64,
    pub(crate) inbound_phase_gated: u64,
    pub(crate) inbound_non_tunnel_body: u64,
    pub(crate) inbound_outcome_cell_accepted: u64,
    pub(crate) inbound_outcome_database_store_complete: u64,
    pub(crate) inbound_outcome_database_search_reply_complete: u64,
    pub(crate) inbound_outcome_delivery_status_complete: u64,
    pub(crate) inbound_outcome_garlic_complete: u64,
    pub(crate) inbound_error_unknown_tunnel: u64,
    pub(crate) inbound_error_invalid_tunnel: u64,
    pub(crate) inbound_error_endpoint_role: u64,
    pub(crate) inbound_error_codec: u64,
    pub(crate) inbound_error_unsupported_body: u64,
    pub(crate) inbound_error_expired: u64,
    pub(crate) inbound_error_no_active_inbound: u64,
}

impl InboundBoundaryCounts {
    fn add_outcome(&mut self, class: InboundOutcomeClass) {
        match class {
            InboundOutcomeClass::CellAccepted => {
                self.inbound_outcome_cell_accepted =
                    self.inbound_outcome_cell_accepted.saturating_add(1);
            }
            InboundOutcomeClass::DatabaseStoreComplete => {
                self.inbound_outcome_database_store_complete = self
                    .inbound_outcome_database_store_complete
                    .saturating_add(1);
            }
            InboundOutcomeClass::DatabaseSearchReplyComplete => {
                self.inbound_outcome_database_search_reply_complete = self
                    .inbound_outcome_database_search_reply_complete
                    .saturating_add(1);
            }
            InboundOutcomeClass::DeliveryStatusComplete => {
                self.inbound_outcome_delivery_status_complete = self
                    .inbound_outcome_delivery_status_complete
                    .saturating_add(1);
            }
            InboundOutcomeClass::GarlicComplete => {
                self.inbound_outcome_garlic_complete =
                    self.inbound_outcome_garlic_complete.saturating_add(1);
            }
        }
    }

    fn add_error(&mut self, class: InboundErrorClass) {
        match class {
            InboundErrorClass::UnknownTunnel => {
                self.inbound_error_unknown_tunnel =
                    self.inbound_error_unknown_tunnel.saturating_add(1);
            }
            InboundErrorClass::InvalidTunnel => {
                self.inbound_error_invalid_tunnel =
                    self.inbound_error_invalid_tunnel.saturating_add(1);
            }
            InboundErrorClass::EndpointRole => {
                self.inbound_error_endpoint_role =
                    self.inbound_error_endpoint_role.saturating_add(1);
            }
            InboundErrorClass::Codec => {
                self.inbound_error_codec = self.inbound_error_codec.saturating_add(1);
            }
            InboundErrorClass::UnsupportedBody => {
                self.inbound_error_unsupported_body =
                    self.inbound_error_unsupported_body.saturating_add(1);
            }
            InboundErrorClass::Expired => {
                self.inbound_error_expired = self.inbound_error_expired.saturating_add(1);
            }
            InboundErrorClass::NoActiveInbound => {
                self.inbound_error_no_active_inbound =
                    self.inbound_error_no_active_inbound.saturating_add(1);
            }
        }
    }

    /// Returns the total of every outcome class counter.
    pub(crate) fn outcome_total(&self) -> u64 {
        [
            self.inbound_outcome_cell_accepted,
            self.inbound_outcome_database_store_complete,
            self.inbound_outcome_database_search_reply_complete,
            self.inbound_outcome_delivery_status_complete,
            self.inbound_outcome_garlic_complete,
        ]
        .into_iter()
        .fold(0_u64, u64::saturating_add)
    }

    /// Returns the total of every error class counter.
    pub(crate) fn error_total(&self) -> u64 {
        [
            self.inbound_error_unknown_tunnel,
            self.inbound_error_invalid_tunnel,
            self.inbound_error_endpoint_role,
            self.inbound_error_codec,
            self.inbound_error_unsupported_body,
            self.inbound_error_expired,
            self.inbound_error_no_active_inbound,
        ]
        .into_iter()
        .fold(0_u64, u64::saturating_add)
    }

    /// Returns the sum of every mutually exclusive terminal partition.
    pub(crate) fn partition_total(&self) -> u64 {
        [
            self.inbound_phase_gated,
            self.inbound_non_tunnel_body,
            self.outcome_total(),
            self.error_total(),
        ]
        .into_iter()
        .fold(0_u64, u64::saturating_add)
    }

    /// Returns the outcome class count.
    pub(crate) fn outcome_count(&self, class: InboundOutcomeClass) -> u64 {
        match class {
            InboundOutcomeClass::CellAccepted => self.inbound_outcome_cell_accepted,
            InboundOutcomeClass::DatabaseStoreComplete => {
                self.inbound_outcome_database_store_complete
            }
            InboundOutcomeClass::DatabaseSearchReplyComplete => {
                self.inbound_outcome_database_search_reply_complete
            }
            InboundOutcomeClass::DeliveryStatusComplete => {
                self.inbound_outcome_delivery_status_complete
            }
            InboundOutcomeClass::GarlicComplete => self.inbound_outcome_garlic_complete,
        }
    }

    /// Returns the error class count.
    pub(crate) fn error_count(&self, class: InboundErrorClass) -> u64 {
        match class {
            InboundErrorClass::UnknownTunnel => self.inbound_error_unknown_tunnel,
            InboundErrorClass::InvalidTunnel => self.inbound_error_invalid_tunnel,
            InboundErrorClass::EndpointRole => self.inbound_error_endpoint_role,
            InboundErrorClass::Codec => self.inbound_error_codec,
            InboundErrorClass::UnsupportedBody => self.inbound_error_unsupported_body,
            InboundErrorClass::Expired => self.inbound_error_expired,
            InboundErrorClass::NoActiveInbound => self.inbound_error_no_active_inbound,
        }
    }

    /// Returns the counters keyed by their stable sanitized field names.
    #[cfg(test)]
    pub(crate) fn counts_by_field(&self) -> BTreeMap<&'static str, u64> {
        let mut counts = BTreeMap::new();
        counts.insert("inbound_considered", self.inbound_considered);
        counts.insert("inbound_phase_gated", self.inbound_phase_gated);
        counts.insert("inbound_non_tunnel_body", self.inbound_non_tunnel_body);
        counts.insert(
            "inbound_outcome_cell_accepted",
            self.inbound_outcome_cell_accepted,
        );
        counts.insert(
            "inbound_outcome_database_store_complete",
            self.inbound_outcome_database_store_complete,
        );
        counts.insert(
            "inbound_outcome_database_search_reply_complete",
            self.inbound_outcome_database_search_reply_complete,
        );
        counts.insert(
            "inbound_outcome_delivery_status_complete",
            self.inbound_outcome_delivery_status_complete,
        );
        counts.insert(
            "inbound_outcome_garlic_complete",
            self.inbound_outcome_garlic_complete,
        );
        counts.insert(
            "inbound_error_unknown_tunnel",
            self.inbound_error_unknown_tunnel,
        );
        counts.insert(
            "inbound_error_invalid_tunnel",
            self.inbound_error_invalid_tunnel,
        );
        counts.insert(
            "inbound_error_endpoint_role",
            self.inbound_error_endpoint_role,
        );
        counts.insert("inbound_error_codec", self.inbound_error_codec);
        counts.insert(
            "inbound_error_unsupported_body",
            self.inbound_error_unsupported_body,
        );
        counts.insert("inbound_error_expired", self.inbound_error_expired);
        counts.insert(
            "inbound_error_no_active_inbound",
            self.inbound_error_no_active_inbound,
        );
        counts
    }
}

/// One typed garlic rejection class mirroring the bounded router rejection
/// classes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GarlicRejectionClass {
    Structural,
    SessionTag,
    EciesAuthentication,
    EciesOther,
    Payload,
    MissingSenderLeaseSet2,
    LeaseSet2Signature,
    LeaseSet2Freshness,
    LeaseSet2Destination,
    LeaseSet2KeyPolicy,
    LeaseSet2BlindedPolicy,
    LeaseSet2Crypto,
    LeaseSet2CryptoProtocol,
    LeaseSet2UnsupportedSignatureType,
    LeaseSet2CryptoKey,
    LeaseSet2Size,
    SenderKeyMismatch,
    UnknownDestination,
    Other,
}

impl GarlicRejectionClass {
    /// Every rejection class in one fixed order.
    pub(crate) const ALL: [Self; 19] = [
        Self::Structural,
        Self::SessionTag,
        Self::EciesAuthentication,
        Self::EciesOther,
        Self::Payload,
        Self::MissingSenderLeaseSet2,
        Self::LeaseSet2Signature,
        Self::LeaseSet2Freshness,
        Self::LeaseSet2Destination,
        Self::LeaseSet2KeyPolicy,
        Self::LeaseSet2BlindedPolicy,
        Self::LeaseSet2Crypto,
        Self::LeaseSet2CryptoProtocol,
        Self::LeaseSet2UnsupportedSignatureType,
        Self::LeaseSet2CryptoKey,
        Self::LeaseSet2Size,
        Self::SenderKeyMismatch,
        Self::UnknownDestination,
        Self::Other,
    ];

    /// Maps the router rejection class to this class.
    pub(crate) fn from_router(rejection: &RouterGarlicRejection) -> Self {
        match rejection {
            RouterGarlicRejection::Structural => Self::Structural,
            RouterGarlicRejection::SessionTag => Self::SessionTag,
            RouterGarlicRejection::EciesAuthentication => Self::EciesAuthentication,
            RouterGarlicRejection::EciesOther => Self::EciesOther,
            RouterGarlicRejection::Payload => Self::Payload,
            RouterGarlicRejection::MissingSenderLeaseSet2 => Self::MissingSenderLeaseSet2,
            RouterGarlicRejection::LeaseSet2Signature => Self::LeaseSet2Signature,
            RouterGarlicRejection::LeaseSet2Freshness => Self::LeaseSet2Freshness,
            RouterGarlicRejection::LeaseSet2Destination => Self::LeaseSet2Destination,
            RouterGarlicRejection::LeaseSet2KeyPolicy => Self::LeaseSet2KeyPolicy,
            RouterGarlicRejection::LeaseSet2BlindedPolicy => Self::LeaseSet2BlindedPolicy,
            RouterGarlicRejection::LeaseSet2Crypto => Self::LeaseSet2Crypto,
            RouterGarlicRejection::LeaseSet2CryptoProtocol => Self::LeaseSet2CryptoProtocol,
            RouterGarlicRejection::LeaseSet2UnsupportedSignatureType(_) => {
                Self::LeaseSet2UnsupportedSignatureType
            }
            RouterGarlicRejection::LeaseSet2CryptoKey => Self::LeaseSet2CryptoKey,
            RouterGarlicRejection::LeaseSet2Size => Self::LeaseSet2Size,
            RouterGarlicRejection::SenderKeyMismatch => Self::SenderKeyMismatch,
            RouterGarlicRejection::UnknownDestination => Self::UnknownDestination,
            RouterGarlicRejection::Other => Self::Other,
        }
    }

    /// Returns the sanitized class label.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Structural => "structural",
            Self::SessionTag => "session_tag",
            Self::EciesAuthentication => "ecies_authentication",
            Self::EciesOther => "ecies_other",
            Self::Payload => "payload",
            Self::MissingSenderLeaseSet2 => "missing_sender_leaseset2",
            Self::LeaseSet2Signature => "leaseset2_signature",
            Self::LeaseSet2Freshness => "leaseset2_freshness",
            Self::LeaseSet2Destination => "leaseset2_destination",
            Self::LeaseSet2KeyPolicy => "leaseset2_key_policy",
            Self::LeaseSet2BlindedPolicy => "leaseset2_blinded_policy",
            Self::LeaseSet2Crypto => "leaseset2_crypto",
            Self::LeaseSet2CryptoProtocol => "leaseset2_crypto_protocol",
            Self::LeaseSet2UnsupportedSignatureType => "leaseset2_unsupported_signature_type",
            Self::LeaseSet2CryptoKey => "leaseset2_crypto_key",
            Self::LeaseSet2Size => "leaseset2_size",
            Self::SenderKeyMismatch => "sender_key_mismatch",
            Self::UnknownDestination => "unknown_destination",
            Self::Other => "other",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Structural => 0,
            Self::SessionTag => 1,
            Self::EciesAuthentication => 2,
            Self::EciesOther => 3,
            Self::Payload => 4,
            Self::MissingSenderLeaseSet2 => 5,
            Self::LeaseSet2Signature => 6,
            Self::LeaseSet2Freshness => 7,
            Self::LeaseSet2Destination => 8,
            Self::LeaseSet2KeyPolicy => 9,
            Self::LeaseSet2BlindedPolicy => 10,
            Self::LeaseSet2Crypto => 11,
            Self::LeaseSet2CryptoProtocol => 12,
            Self::LeaseSet2UnsupportedSignatureType => 13,
            Self::LeaseSet2CryptoKey => 14,
            Self::LeaseSet2Size => 15,
            Self::SenderKeyMismatch => 16,
            Self::UnknownDestination => 17,
            Self::Other => 18,
        }
    }
}

/// Fixed-size rejection counters, one per typed class.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct GarlicRejectionCounts {
    counts: [u64; 19],
}

impl GarlicRejectionCounts {
    fn add(&mut self, class: GarlicRejectionClass, amount: u64) {
        let slot = &mut self.counts[class.index()];
        *slot = slot.saturating_add(amount);
    }

    /// Adds every counter of another set, saturating.
    pub(crate) fn add_counts(&mut self, other: &Self) {
        for (slot, value) in self.counts.iter_mut().zip(other.counts.iter()) {
            *slot = slot.saturating_add(*value);
        }
    }

    /// Returns the count for one class.
    pub(crate) fn count(&self, class: GarlicRejectionClass) -> u64 {
        self.counts[class.index()]
    }

    /// Returns the total across every class.
    pub(crate) fn total(&self) -> u64 {
        self.counts.iter().copied().fold(0_u64, u64::saturating_add)
    }

    /// Returns the first class with a positive count in fixed order.
    pub(crate) fn first_class(&self) -> Option<GarlicRejectionClass> {
        GarlicRejectionClass::ALL
            .into_iter()
            .find(|class| self.count(*class) > 0)
    }
}

/// Fixed-size inbound ECIES authentication-failure form counters, one per
/// structure-driven form.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct GarlicRejectionFormCounts {
    counts: [u64; 3],
}

impl GarlicRejectionFormCounts {
    const fn index(form: InboundEciesForm) -> usize {
        match form {
            InboundEciesForm::NewSessionReply => 0,
            InboundEciesForm::ExistingSession => 1,
            InboundEciesForm::CandidateNewSession => 2,
        }
    }

    fn add(&mut self, form: InboundEciesForm, amount: u64) {
        let slot = &mut self.counts[Self::index(form)];
        *slot = slot.saturating_add(amount);
    }

    /// Adds every counter of another set, saturating.
    pub(crate) fn add_counts(&mut self, other: &Self) {
        for (slot, value) in self.counts.iter_mut().zip(other.counts.iter()) {
            *slot = slot.saturating_add(*value);
        }
    }

    /// Returns the count for one form.
    pub(crate) fn count(&self, form: InboundEciesForm) -> u64 {
        self.counts[Self::index(form)]
    }

    /// Returns the total across every form.
    pub(crate) fn total(&self) -> u64 {
        self.counts.iter().copied().fold(0_u64, u64::saturating_add)
    }
}

/// Fixed-size inbound ECIES authentication-failure provenance counters,
/// one per local tag-state label.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct GarlicRejectionProvenanceCounts {
    counts: [u64; 9],
}

impl GarlicRejectionProvenanceCounts {
    const fn index(provenance: InboundTagProvenance) -> usize {
        match provenance {
            InboundTagProvenance::PendingReplyLive => 0,
            InboundTagProvenance::PendingReplyExpired => 1,
            InboundTagProvenance::PendingReplyAccepted => 2,
            InboundTagProvenance::PendingReplyFailed => 3,
            InboundTagProvenance::PairedInboundLive => 4,
            InboundTagProvenance::PairedInboundOpened => 5,
            InboundTagProvenance::PairedInboundFailed => 6,
            InboundTagProvenance::PairedInboundEvicted => 7,
            InboundTagProvenance::Unmatched => 8,
        }
    }

    fn add(&mut self, provenance: InboundTagProvenance, amount: u64) {
        let slot = &mut self.counts[Self::index(provenance)];
        *slot = slot.saturating_add(amount);
    }

    /// Adds every counter of another set, saturating.
    pub(crate) fn add_counts(&mut self, other: &Self) {
        for (slot, value) in self.counts.iter_mut().zip(other.counts.iter()) {
            *slot = slot.saturating_add(*value);
        }
    }

    /// Returns the count for one provenance label.
    pub(crate) fn count(&self, provenance: InboundTagProvenance) -> u64 {
        self.counts[Self::index(provenance)]
    }

    /// Returns the total across every provenance label.
    pub(crate) fn total(&self) -> u64 {
        self.counts.iter().copied().fold(0_u64, u64::saturating_add)
    }
}

/// Bounded counters for recovered garlic and its Streaming dispatch.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct GarlicStreamingCounts {
    pub(crate) garlic_recovered: u64,
    pub(crate) garlic_dispatch_unavailable: u64,
    pub(crate) garlic_queue_full: u64,
    pub(crate) garlic_discarded_before_dispatch: u64,
    pub(crate) garlic_dispatch_reports: u64,
    pub(crate) garlic_dispatch_refused: u64,
    pub(crate) garlic_authenticated: u64,
    pub(crate) garlic_rejected_by_class: GarlicRejectionCounts,
    pub(crate) garlic_rejected_by_form: GarlicRejectionFormCounts,
    pub(crate) garlic_rejected_by_provenance: GarlicRejectionProvenanceCounts,
    pub(crate) payloads_dequeued: u64,
    pub(crate) streaming_packets_accepted: u64,
    pub(crate) streaming_rejected: u64,
    pub(crate) synack_observed: u64,
    pub(crate) synack_accepted: u64,
    pub(crate) datagrams_accepted: u64,
}

impl GarlicStreamingCounts {
    fn record_report(&mut self, report: &RouterInboundDispatchReport) {
        self.garlic_dispatch_reports = self.garlic_dispatch_reports.saturating_add(1);
        if report.garlic_authenticated {
            self.garlic_authenticated = self.garlic_authenticated.saturating_add(1);
        }
        if let Some(rejection) = &report.garlic_rejection {
            self.garlic_rejected_by_class
                .add(GarlicRejectionClass::from_router(rejection), 1);
        }
        if let Some(form) = report.garlic_rejection_form {
            self.garlic_rejected_by_form.add(form, 1);
        }
        if let Some(provenance) = report.garlic_rejection_provenance {
            self.garlic_rejected_by_provenance.add(provenance, 1);
        }
        self.payloads_dequeued = self
            .payloads_dequeued
            .saturating_add(u64::try_from(report.payloads_dequeued).unwrap_or(u64::MAX));
        self.streaming_packets_accepted = self
            .streaming_packets_accepted
            .saturating_add(u64::try_from(report.streaming_packets_accepted).unwrap_or(u64::MAX));
        self.streaming_rejected = self
            .streaming_rejected
            .saturating_add(u64::try_from(report.streaming_rejected).unwrap_or(u64::MAX));
        self.synack_observed = self
            .synack_observed
            .saturating_add(u64::try_from(report.synack_observed).unwrap_or(u64::MAX));
        self.synack_accepted = self
            .synack_accepted
            .saturating_add(u64::try_from(report.synack_accepted).unwrap_or(u64::MAX));
        self.datagrams_accepted = self
            .datagrams_accepted
            .saturating_add(u64::try_from(report.datagrams_accepted).unwrap_or(u64::MAX));
    }

    /// Returns the total rejected garlic count across all classes.
    pub(crate) fn garlic_rejected_total(&self) -> u64 {
        self.garlic_rejected_by_class.total()
    }

    /// Returns the counters keyed by their stable sanitized field names.
    #[cfg(test)]
    pub(crate) fn counts_by_field(&self) -> BTreeMap<&'static str, u64> {
        let mut counts = BTreeMap::new();
        counts.insert("garlic_recovered", self.garlic_recovered);
        counts.insert(
            "garlic_dispatch_unavailable",
            self.garlic_dispatch_unavailable,
        );
        counts.insert("garlic_queue_full", self.garlic_queue_full);
        counts.insert(
            "garlic_discarded_before_dispatch",
            self.garlic_discarded_before_dispatch,
        );
        counts.insert("garlic_dispatch_reports", self.garlic_dispatch_reports);
        counts.insert("garlic_dispatch_refused", self.garlic_dispatch_refused);
        counts.insert("garlic_authenticated", self.garlic_authenticated);
        counts.insert("payloads_dequeued", self.payloads_dequeued);
        counts.insert(
            "streaming_packets_accepted",
            self.streaming_packets_accepted,
        );
        counts.insert("streaming_rejected", self.streaming_rejected);
        counts.insert("synack_observed", self.synack_observed);
        counts.insert("synack_accepted", self.synack_accepted);
        counts.insert("datagrams_accepted", self.datagrams_accepted);
        for class in GarlicRejectionClass::ALL {
            let name = match class {
                GarlicRejectionClass::Structural => "garlic_rejected_structural",
                GarlicRejectionClass::SessionTag => "garlic_rejected_session_tag",
                GarlicRejectionClass::EciesAuthentication => "garlic_rejected_ecies_authentication",
                GarlicRejectionClass::EciesOther => "garlic_rejected_ecies_other",
                GarlicRejectionClass::Payload => "garlic_rejected_payload",
                GarlicRejectionClass::MissingSenderLeaseSet2 => {
                    "garlic_rejected_missing_sender_leaseset2"
                }
                GarlicRejectionClass::LeaseSet2Signature => "garlic_rejected_leaseset2_signature",
                GarlicRejectionClass::LeaseSet2Freshness => "garlic_rejected_leaseset2_freshness",
                GarlicRejectionClass::LeaseSet2Destination => {
                    "garlic_rejected_leaseset2_destination"
                }
                GarlicRejectionClass::LeaseSet2KeyPolicy => "garlic_rejected_leaseset2_key_policy",
                GarlicRejectionClass::LeaseSet2BlindedPolicy => {
                    "garlic_rejected_leaseset2_blinded_policy"
                }
                GarlicRejectionClass::LeaseSet2Crypto => "garlic_rejected_leaseset2_crypto",
                GarlicRejectionClass::LeaseSet2CryptoProtocol => {
                    "garlic_rejected_leaseset2_crypto_protocol"
                }
                GarlicRejectionClass::LeaseSet2UnsupportedSignatureType => {
                    "garlic_rejected_leaseset2_unsupported_signature_type"
                }
                GarlicRejectionClass::LeaseSet2CryptoKey => "garlic_rejected_leaseset2_crypto_key",
                GarlicRejectionClass::LeaseSet2Size => "garlic_rejected_leaseset2_size",
                GarlicRejectionClass::SenderKeyMismatch => "garlic_rejected_sender_key_mismatch",
                GarlicRejectionClass::UnknownDestination => "garlic_rejected_unknown_destination",
                GarlicRejectionClass::Other => "garlic_rejected_other",
            };
            counts.insert(name, self.garlic_rejected_by_class.count(class));
        }
        counts.insert(
            "garlic_rejected_form_new_session_reply",
            self.garlic_rejected_by_form
                .count(InboundEciesForm::NewSessionReply),
        );
        counts.insert(
            "garlic_rejected_form_existing_session",
            self.garlic_rejected_by_form
                .count(InboundEciesForm::ExistingSession),
        );
        counts.insert(
            "garlic_rejected_form_candidate_new_session",
            self.garlic_rejected_by_form
                .count(InboundEciesForm::CandidateNewSession),
        );
        for provenance in InboundTagProvenance::ALL {
            let name = match provenance {
                InboundTagProvenance::PendingReplyLive => {
                    "garlic_rejected_provenance_pending_reply_live"
                }
                InboundTagProvenance::PendingReplyExpired => {
                    "garlic_rejected_provenance_pending_reply_expired"
                }
                InboundTagProvenance::PendingReplyAccepted => {
                    "garlic_rejected_provenance_pending_reply_accepted"
                }
                InboundTagProvenance::PendingReplyFailed => {
                    "garlic_rejected_provenance_pending_reply_failed"
                }
                InboundTagProvenance::PairedInboundLive => {
                    "garlic_rejected_provenance_paired_inbound_live"
                }
                InboundTagProvenance::PairedInboundOpened => {
                    "garlic_rejected_provenance_paired_inbound_opened"
                }
                InboundTagProvenance::PairedInboundFailed => {
                    "garlic_rejected_provenance_paired_inbound_failed"
                }
                InboundTagProvenance::PairedInboundEvicted => {
                    "garlic_rejected_provenance_paired_inbound_evicted"
                }
                InboundTagProvenance::Unmatched => "garlic_rejected_provenance_unmatched",
            };
            counts.insert(name, self.garlic_rejected_by_provenance.count(provenance));
        }
        counts
    }
}

/// One destination's trial stage and inbound arrival counters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ReturnPathStageCounts {
    pub(crate) syn_sent: u64,
    pub(crate) syn_ack_seen: u64,
    pub(crate) request_sent: u64,
    pub(crate) deadline: u64,
}

impl ReturnPathStageCounts {
    fn add(&mut self, stage: TrialStage) {
        match stage {
            TrialStage::SynSent => self.syn_sent = self.syn_sent.saturating_add(1),
            TrialStage::SynAckSeen => self.syn_ack_seen = self.syn_ack_seen.saturating_add(1),
            TrialStage::RequestSent => self.request_sent = self.request_sent.saturating_add(1),
            TrialStage::Deadline => self.deadline = self.deadline.saturating_add(1),
        }
    }
}

/// The token returned when one accepted probe begins its reply wait.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ReplyWaitBaseline {
    prefix: [u8; 4],
    wait_id: u64,
}

/// How one distinct same-destination SYN-ACK event was attributed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SameDestinationSynackKind {
    /// The event matched a waiting probe's stream id, or a legacy wait
    /// without a probe stream id.
    Matched,
    /// The event carried a same-destination originator that matched no
    /// waiting probe stream id.
    OtherStream,
    /// The event carried no originator while probe-id waits were active.
    Unidentified,
}

/// One stage-only SYN-ACK event remembered for pairing with its dispatch
/// report.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PendingStageSynack {
    wait_id: Option<u64>,
    kind: Option<SameDestinationSynackKind>,
}

/// One active accepted-probe reply wait.
#[derive(Clone, Debug)]
struct ActiveReplyWait {
    wait_id: u64,
    prefix: [u8; 4],
    probe_stream_id: Option<u32>,
    matched: bool,
    same_destination_synack_matched: u64,
    same_destination_synack_other_stream: u64,
    same_destination_synack_unidentified: u64,
    inbound_arrivals: u64,
    rejected: GarlicRejectionCounts,
    rejected_by_form: GarlicRejectionFormCounts,
    rejected_by_provenance: GarlicRejectionProvenanceCounts,
}

/// Terminal state of one accepted-probe reply wait.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProbeReplyTerminal {
    /// A new same-destination SYN-ACK was observed after acceptance within
    /// the reply deadline.
    Proven,
    /// The bounded reply deadline elapsed with no new same-destination
    /// SYN-ACK.
    Deadline,
    /// Shutdown or cancellation ended the wait before its deadline.
    Cancelled,
}

/// Bounded counters for per-probe reply attribution.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ProbeReplyCounts {
    pub(crate) probe_reply_accepted_deliveries: u64,
    pub(crate) probe_reply_accepted_valid_lease: u64,
    pub(crate) probe_reply_lease_expired_at_delivery: u64,
    pub(crate) probe_reply_wait_starts: u64,
    pub(crate) probe_reply_wait_refused: u64,
    pub(crate) probe_reply_proven: u64,
    pub(crate) probe_reply_unproven_deadline: u64,
    pub(crate) probe_reply_cancelled: u64,
    pub(crate) probe_reply_same_destination_synack_seen: u64,
    pub(crate) probe_reply_same_destination_synack_matched: u64,
    pub(crate) probe_reply_same_destination_synack_other_stream: u64,
    pub(crate) probe_reply_same_destination_synack_unidentified: u64,
    pub(crate) probe_reply_other_destination_synack_ignored: u64,
    pub(crate) probe_reply_pre_delivery_synack_ignored: u64,
    pub(crate) probe_reply_same_destination_inbound_arrivals: u64,
    pub(crate) probe_reply_same_destination_inbound_rejected: u64,
    pub(crate) probe_reply_rejected_by_class: GarlicRejectionCounts,
    pub(crate) probe_reply_rejected_by_form: GarlicRejectionFormCounts,
    pub(crate) probe_reply_rejected_by_provenance: GarlicRejectionProvenanceCounts,
    pub(crate) probe_reply_writer_accepted: u64,
    pub(crate) probe_reply_writer_refused: u64,
    pub(crate) probe_reply_writer_unobserved: u64,
}

impl ProbeReplyCounts {
    /// Returns the terminal counter total of accepted deliveries.
    pub(crate) fn terminal_total(&self) -> u64 {
        [
            self.probe_reply_lease_expired_at_delivery,
            self.probe_reply_wait_refused,
            self.probe_reply_proven,
            self.probe_reply_unproven_deadline,
            self.probe_reply_cancelled,
        ]
        .into_iter()
        .fold(0_u64, u64::saturating_add)
    }

    /// Returns the accepted-delivery total over valid and expired leases.
    pub(crate) fn accepted_total(&self) -> u64 {
        self.probe_reply_accepted_valid_lease
            .saturating_add(self.probe_reply_lease_expired_at_delivery)
    }

    /// Returns whether any accepted probe delivery carried a valid lease.
    pub(crate) fn has_valid_lease_delivery(&self) -> bool {
        self.probe_reply_accepted_valid_lease > 0
    }

    /// Returns the counters keyed by their stable sanitized field names.
    #[cfg(test)]
    pub(crate) fn counts_by_field(&self) -> BTreeMap<&'static str, u64> {
        let mut counts = BTreeMap::new();
        counts.insert(
            "probe_reply_accepted_deliveries",
            self.probe_reply_accepted_deliveries,
        );
        counts.insert(
            "probe_reply_accepted_valid_lease",
            self.probe_reply_accepted_valid_lease,
        );
        counts.insert(
            "probe_reply_lease_expired_at_delivery",
            self.probe_reply_lease_expired_at_delivery,
        );
        counts.insert("probe_reply_wait_starts", self.probe_reply_wait_starts);
        counts.insert("probe_reply_wait_refused", self.probe_reply_wait_refused);
        counts.insert("probe_reply_proven", self.probe_reply_proven);
        counts.insert(
            "probe_reply_unproven_deadline",
            self.probe_reply_unproven_deadline,
        );
        counts.insert("probe_reply_cancelled", self.probe_reply_cancelled);
        counts.insert(
            "probe_reply_same_destination_synack_seen",
            self.probe_reply_same_destination_synack_seen,
        );
        counts.insert(
            "probe_reply_same_destination_synack_matched",
            self.probe_reply_same_destination_synack_matched,
        );
        counts.insert(
            "probe_reply_same_destination_synack_other_stream",
            self.probe_reply_same_destination_synack_other_stream,
        );
        counts.insert(
            "probe_reply_same_destination_synack_unidentified",
            self.probe_reply_same_destination_synack_unidentified,
        );
        counts.insert(
            "probe_reply_other_destination_synack_ignored",
            self.probe_reply_other_destination_synack_ignored,
        );
        counts.insert(
            "probe_reply_pre_delivery_synack_ignored",
            self.probe_reply_pre_delivery_synack_ignored,
        );
        counts.insert(
            "probe_reply_same_destination_inbound_arrivals",
            self.probe_reply_same_destination_inbound_arrivals,
        );
        counts.insert(
            "probe_reply_same_destination_inbound_rejected",
            self.probe_reply_same_destination_inbound_rejected,
        );
        counts.insert(
            "probe_reply_writer_accepted",
            self.probe_reply_writer_accepted,
        );
        counts.insert(
            "probe_reply_writer_refused",
            self.probe_reply_writer_refused,
        );
        counts.insert(
            "probe_reply_writer_unobserved",
            self.probe_reply_writer_unobserved,
        );
        counts.insert(
            "probe_reply_rejected_form_new_session_reply",
            self.probe_reply_rejected_by_form
                .count(InboundEciesForm::NewSessionReply),
        );
        counts.insert(
            "probe_reply_rejected_form_existing_session",
            self.probe_reply_rejected_by_form
                .count(InboundEciesForm::ExistingSession),
        );
        counts.insert(
            "probe_reply_rejected_form_candidate_new_session",
            self.probe_reply_rejected_by_form
                .count(InboundEciesForm::CandidateNewSession),
        );
        for provenance in InboundTagProvenance::ALL {
            let name = match provenance {
                InboundTagProvenance::PendingReplyLive => {
                    "probe_reply_rejected_provenance_pending_reply_live"
                }
                InboundTagProvenance::PendingReplyExpired => {
                    "probe_reply_rejected_provenance_pending_reply_expired"
                }
                InboundTagProvenance::PendingReplyAccepted => {
                    "probe_reply_rejected_provenance_pending_reply_accepted"
                }
                InboundTagProvenance::PendingReplyFailed => {
                    "probe_reply_rejected_provenance_pending_reply_failed"
                }
                InboundTagProvenance::PairedInboundLive => {
                    "probe_reply_rejected_provenance_paired_inbound_live"
                }
                InboundTagProvenance::PairedInboundOpened => {
                    "probe_reply_rejected_provenance_paired_inbound_opened"
                }
                InboundTagProvenance::PairedInboundFailed => {
                    "probe_reply_rejected_provenance_paired_inbound_failed"
                }
                InboundTagProvenance::PairedInboundEvicted => {
                    "probe_reply_rejected_provenance_paired_inbound_evicted"
                }
                InboundTagProvenance::Unmatched => "probe_reply_rejected_provenance_unmatched",
            };
            counts.insert(
                name,
                self.probe_reply_rejected_by_provenance.count(provenance),
            );
        }
        counts.insert("probe_reply_terminal_total", self.terminal_total());
        counts
    }
}

/// One typed echo counter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EchoCounter {
    Attempt,
    DialRequested,
    LinkEstablished,
    DeliveryAccepted,
    RouterInfoMissing,
    Ntcp2AddressUnusable,
    DialRefused,
    DialDeadlineElapsed,
    DeliveryQueueFull,
    DeliveryResourceDenied,
    DeliveryNoActiveSession,
    DeliveryTooLarge,
    DeliveryDeadlineElapsed,
    DeliveryCancelled,
    InboundReceived,
    LateDropped,
    InboundMismatch,
    ReplyDeadlineElapsed,
    Cancelled,
    Unresolved,
}

impl EchoCounter {
    /// Returns the sanitized counter label.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Attempt => "attempt",
            Self::DialRequested => "dial_requested",
            Self::LinkEstablished => "link_established",
            Self::DeliveryAccepted => "delivery_accepted",
            Self::RouterInfoMissing => "router_info_missing",
            Self::Ntcp2AddressUnusable => "ntcp2_address_unusable",
            Self::DialRefused => "dial_refused",
            Self::DialDeadlineElapsed => "dial_deadline_elapsed",
            Self::DeliveryQueueFull => "delivery_queue_full",
            Self::DeliveryResourceDenied => "delivery_resource_denied",
            Self::DeliveryNoActiveSession => "delivery_no_active_session",
            Self::DeliveryTooLarge => "delivery_too_large",
            Self::DeliveryDeadlineElapsed => "delivery_deadline_elapsed",
            Self::DeliveryCancelled => "delivery_cancelled",
            Self::InboundReceived => "inbound_received",
            Self::LateDropped => "late_dropped",
            Self::InboundMismatch => "inbound_mismatch",
            Self::ReplyDeadlineElapsed => "reply_deadline_elapsed",
            Self::Cancelled => "cancelled",
            Self::Unresolved => "unresolved",
        }
    }

    /// Every terminal counter in one fixed order.
    pub(crate) const TERMINALS: [Self; 14] = [
        Self::RouterInfoMissing,
        Self::Ntcp2AddressUnusable,
        Self::DialRefused,
        Self::DialDeadlineElapsed,
        Self::DeliveryQueueFull,
        Self::DeliveryResourceDenied,
        Self::DeliveryNoActiveSession,
        Self::DeliveryTooLarge,
        Self::DeliveryDeadlineElapsed,
        Self::DeliveryCancelled,
        Self::InboundReceived,
        Self::ReplyDeadlineElapsed,
        Self::Cancelled,
        Self::Unresolved,
    ];
}

/// Bounded counters for the own-inbound-tunnel echo control.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct EchoCounts {
    pub(crate) echo_attempts: u64,
    pub(crate) echo_dial_requested: u64,
    pub(crate) echo_link_established: u64,
    pub(crate) echo_delivery_accepted: u64,
    pub(crate) echo_router_info_missing: u64,
    pub(crate) echo_ntcp2_address_unusable: u64,
    pub(crate) echo_dial_refused: u64,
    pub(crate) echo_dial_deadline_elapsed: u64,
    pub(crate) echo_delivery_queue_full: u64,
    pub(crate) echo_delivery_resource_denied: u64,
    pub(crate) echo_delivery_no_active_session: u64,
    pub(crate) echo_delivery_too_large: u64,
    pub(crate) echo_delivery_deadline_elapsed: u64,
    pub(crate) echo_delivery_cancelled: u64,
    pub(crate) echo_inbound_received: u64,
    pub(crate) echo_late_dropped: u64,
    pub(crate) echo_inbound_mismatch: u64,
    pub(crate) echo_reply_deadline_elapsed: u64,
    pub(crate) echo_cancelled: u64,
    pub(crate) echo_unresolved: u64,
}

impl EchoCounts {
    fn add(&mut self, counter: EchoCounter) {
        match counter {
            EchoCounter::Attempt => {
                self.echo_attempts = self.echo_attempts.saturating_add(1);
            }
            EchoCounter::DialRequested => {
                self.echo_dial_requested = self.echo_dial_requested.saturating_add(1);
            }
            EchoCounter::LinkEstablished => {
                self.echo_link_established = self.echo_link_established.saturating_add(1);
            }
            EchoCounter::DeliveryAccepted => {
                self.echo_delivery_accepted = self.echo_delivery_accepted.saturating_add(1);
            }
            EchoCounter::RouterInfoMissing => {
                self.echo_router_info_missing = self.echo_router_info_missing.saturating_add(1);
            }
            EchoCounter::Ntcp2AddressUnusable => {
                self.echo_ntcp2_address_unusable =
                    self.echo_ntcp2_address_unusable.saturating_add(1);
            }
            EchoCounter::DialRefused => {
                self.echo_dial_refused = self.echo_dial_refused.saturating_add(1);
            }
            EchoCounter::DialDeadlineElapsed => {
                self.echo_dial_deadline_elapsed = self.echo_dial_deadline_elapsed.saturating_add(1);
            }
            EchoCounter::DeliveryQueueFull => {
                self.echo_delivery_queue_full = self.echo_delivery_queue_full.saturating_add(1);
            }
            EchoCounter::DeliveryResourceDenied => {
                self.echo_delivery_resource_denied =
                    self.echo_delivery_resource_denied.saturating_add(1);
            }
            EchoCounter::DeliveryNoActiveSession => {
                self.echo_delivery_no_active_session =
                    self.echo_delivery_no_active_session.saturating_add(1);
            }
            EchoCounter::DeliveryTooLarge => {
                self.echo_delivery_too_large = self.echo_delivery_too_large.saturating_add(1);
            }
            EchoCounter::DeliveryDeadlineElapsed => {
                self.echo_delivery_deadline_elapsed =
                    self.echo_delivery_deadline_elapsed.saturating_add(1);
            }
            EchoCounter::DeliveryCancelled => {
                self.echo_delivery_cancelled = self.echo_delivery_cancelled.saturating_add(1);
            }
            EchoCounter::InboundReceived => {
                self.echo_inbound_received = self.echo_inbound_received.saturating_add(1);
            }
            EchoCounter::LateDropped => {
                self.echo_late_dropped = self.echo_late_dropped.saturating_add(1);
            }
            EchoCounter::InboundMismatch => {
                self.echo_inbound_mismatch = self.echo_inbound_mismatch.saturating_add(1);
            }
            EchoCounter::ReplyDeadlineElapsed => {
                self.echo_reply_deadline_elapsed =
                    self.echo_reply_deadline_elapsed.saturating_add(1);
            }
            EchoCounter::Cancelled => {
                self.echo_cancelled = self.echo_cancelled.saturating_add(1);
            }
            EchoCounter::Unresolved => {
                self.echo_unresolved = self.echo_unresolved.saturating_add(1);
            }
        }
    }

    /// Returns the terminal counter of one class.
    pub(crate) fn terminal_count(&self, counter: EchoCounter) -> u64 {
        match counter {
            EchoCounter::RouterInfoMissing => self.echo_router_info_missing,
            EchoCounter::Ntcp2AddressUnusable => self.echo_ntcp2_address_unusable,
            EchoCounter::DialRefused => self.echo_dial_refused,
            EchoCounter::DialDeadlineElapsed => self.echo_dial_deadline_elapsed,
            EchoCounter::DeliveryQueueFull => self.echo_delivery_queue_full,
            EchoCounter::DeliveryResourceDenied => self.echo_delivery_resource_denied,
            EchoCounter::DeliveryNoActiveSession => self.echo_delivery_no_active_session,
            EchoCounter::DeliveryTooLarge => self.echo_delivery_too_large,
            EchoCounter::DeliveryDeadlineElapsed => self.echo_delivery_deadline_elapsed,
            EchoCounter::DeliveryCancelled => self.echo_delivery_cancelled,
            EchoCounter::InboundReceived => self.echo_inbound_received,
            EchoCounter::ReplyDeadlineElapsed => self.echo_reply_deadline_elapsed,
            EchoCounter::Cancelled => self.echo_cancelled,
            EchoCounter::Unresolved => self.echo_unresolved,
            EchoCounter::Attempt
            | EchoCounter::DialRequested
            | EchoCounter::LinkEstablished
            | EchoCounter::DeliveryAccepted
            | EchoCounter::LateDropped
            | EchoCounter::InboundMismatch => 0,
        }
    }

    /// Returns the sum of every terminal counter.
    pub(crate) fn terminal_total(&self) -> u64 {
        [
            self.echo_router_info_missing,
            self.echo_ntcp2_address_unusable,
            self.echo_dial_refused,
            self.echo_dial_deadline_elapsed,
            self.echo_delivery_queue_full,
            self.echo_delivery_resource_denied,
            self.echo_delivery_no_active_session,
            self.echo_delivery_too_large,
            self.echo_delivery_deadline_elapsed,
            self.echo_delivery_cancelled,
            self.echo_inbound_received,
            self.echo_reply_deadline_elapsed,
            self.echo_cancelled,
            self.echo_unresolved,
        ]
        .into_iter()
        .fold(0_u64, u64::saturating_add)
    }

    /// Returns whether the echo delivery was accepted at the NTCP2 seam.
    pub(crate) fn delivered(&self) -> bool {
        self.echo_delivery_accepted > 0
    }

    /// Returns the counters keyed by their stable sanitized field names.
    #[cfg(test)]
    pub(crate) fn counts_by_field(&self) -> BTreeMap<&'static str, u64> {
        let mut counts = BTreeMap::new();
        counts.insert("echo_attempts", self.echo_attempts);
        counts.insert("echo_dial_requested", self.echo_dial_requested);
        counts.insert("echo_link_established", self.echo_link_established);
        counts.insert("echo_delivery_accepted", self.echo_delivery_accepted);
        counts.insert("echo_router_info_missing", self.echo_router_info_missing);
        counts.insert(
            "echo_ntcp2_address_unusable",
            self.echo_ntcp2_address_unusable,
        );
        counts.insert("echo_dial_refused", self.echo_dial_refused);
        counts.insert(
            "echo_dial_deadline_elapsed",
            self.echo_dial_deadline_elapsed,
        );
        counts.insert("echo_delivery_queue_full", self.echo_delivery_queue_full);
        counts.insert(
            "echo_delivery_resource_denied",
            self.echo_delivery_resource_denied,
        );
        counts.insert(
            "echo_delivery_no_active_session",
            self.echo_delivery_no_active_session,
        );
        counts.insert("echo_delivery_too_large", self.echo_delivery_too_large);
        counts.insert(
            "echo_delivery_deadline_elapsed",
            self.echo_delivery_deadline_elapsed,
        );
        counts.insert("echo_delivery_cancelled", self.echo_delivery_cancelled);
        counts.insert("echo_inbound_received", self.echo_inbound_received);
        counts.insert("echo_late_dropped", self.echo_late_dropped);
        counts.insert("echo_inbound_mismatch", self.echo_inbound_mismatch);
        counts.insert(
            "echo_reply_deadline_elapsed",
            self.echo_reply_deadline_elapsed,
        );
        counts.insert("echo_cancelled", self.echo_cancelled);
        counts.insert("echo_unresolved", self.echo_unresolved);
        counts.insert("echo_terminal_total", self.terminal_total());
        counts
    }
}

/// One destination prefix row in the snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ReturnPathDestinationSnapshot {
    pub(crate) prefix: String,
    pub(crate) syn_sent: u64,
    pub(crate) syn_ack_seen: u64,
    pub(crate) request_sent: u64,
    pub(crate) deadline: u64,
    pub(crate) inbound_arrivals: u64,
    pub(crate) rejected_by_class: GarlicRejectionCounts,
}

impl ReturnPathDestinationSnapshot {
    /// Returns the total rejected garlic count for this destination.
    pub(crate) fn rejected_total(&self) -> u64 {
        self.rejected_by_class.total()
    }
}

/// The sanitized snapshot the return-path oracle reads.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ReturnPathBoundarySnapshot {
    pub(crate) inbound: InboundBoundaryCounts,
    pub(crate) garlic: GarlicStreamingCounts,
    pub(crate) probe_reply: ProbeReplyCounts,
    pub(crate) echo: EchoCounts,
    pub(crate) trial_stages: ReturnPathStageCounts,
    pub(crate) destinations: Vec<ReturnPathDestinationSnapshot>,
}

impl ReturnPathBoundarySnapshot {
    /// Returns whether a new same-destination inbound arrival was recorded
    /// after acceptance.
    pub(crate) fn has_new_same_destination_arrival(&self) -> bool {
        self.probe_reply.probe_reply_same_destination_synack_seen > 0
            || self
                .probe_reply
                .probe_reply_same_destination_inbound_arrivals
                > 0
            || self
                .probe_reply
                .probe_reply_same_destination_inbound_rejected
                > 0
    }
}

#[derive(Clone, Debug, Default)]
struct DestinationState {
    stages: ReturnPathStageCounts,
    inbound_arrivals: u64,
    rejected: GarlicRejectionCounts,
    unclaimed_synack_events: u64,
    unpaired_report_events: u64,
    pending_stage_synacks: VecDeque<PendingStageSynack>,
}

struct ReturnPathBoundaryState {
    inbound: InboundBoundaryCounts,
    garlic: GarlicStreamingCounts,
    probe_reply: ProbeReplyCounts,
    echo: EchoCounts,
    trial_stages: ReturnPathStageCounts,
    destinations: BTreeMap<[u8; 4], DestinationState>,
    active_reply_waits: Vec<ActiveReplyWait>,
    next_reply_wait_id: u64,
}

fn ensure_destination(state: &mut ReturnPathBoundaryState, prefix: [u8; 4]) -> bool {
    if state.destinations.contains_key(&prefix) {
        return true;
    }
    if state.destinations.len() >= MAX_RETURN_PATH_DESTINATION_PREFIXES {
        return false;
    }
    state
        .destinations
        .insert(prefix, DestinationState::default());
    true
}

fn allocate_reply_wait_id(state: &mut ReturnPathBoundaryState) -> u64 {
    loop {
        let candidate = state.next_reply_wait_id;
        state.next_reply_wait_id = candidate.wrapping_add(1);
        if candidate != 0
            && !state
                .active_reply_waits
                .iter()
                .any(|wait| wait.wait_id == candidate)
        {
            return candidate;
        }
    }
}

/// Attributes one new SYN-ACK event to at most one active wait, or counts
/// it unclaimed for its prefix.
fn attribute_new_synack_event(
    state: &mut ReturnPathBoundaryState,
    prefix: [u8; 4],
    originator: Option<u32>,
) -> (Option<u64>, Option<SameDestinationSynackKind>) {
    let waits_for_prefix = state
        .active_reply_waits
        .iter()
        .any(|wait| wait.prefix == prefix);
    if !waits_for_prefix {
        if let Some(destination) = state.destinations.get_mut(&prefix) {
            destination.unclaimed_synack_events =
                destination.unclaimed_synack_events.saturating_add(1);
        }
        if !state.active_reply_waits.is_empty() {
            state
                .probe_reply
                .probe_reply_other_destination_synack_ignored = state
                .probe_reply
                .probe_reply_other_destination_synack_ignored
                .saturating_add(1);
        }
        return (None, None);
    }
    let target = if let Some(originator) = originator {
        let probe_match = state
            .active_reply_waits
            .iter()
            .find(|wait| {
                wait.prefix == prefix && wait.probe_stream_id == Some(originator) && !wait.matched
            })
            .map(|wait| wait.wait_id)
            .or_else(|| {
                state
                    .active_reply_waits
                    .iter()
                    .find(|wait| wait.prefix == prefix && wait.probe_stream_id == Some(originator))
                    .map(|wait| wait.wait_id)
            });
        if let Some(wait_id) = probe_match {
            Some((wait_id, SameDestinationSynackKind::Matched))
        } else if let Some(wait_id) = state
            .active_reply_waits
            .iter()
            .find(|wait| wait.prefix == prefix && wait.probe_stream_id.is_none())
            .map(|wait| wait.wait_id)
        {
            Some((wait_id, SameDestinationSynackKind::Matched))
        } else {
            state
                .active_reply_waits
                .iter()
                .find(|wait| wait.prefix == prefix)
                .map(|wait| (wait.wait_id, SameDestinationSynackKind::OtherStream))
        }
    } else {
        state
            .active_reply_waits
            .iter()
            .find(|wait| wait.prefix == prefix && wait.probe_stream_id.is_none())
            .map(|wait| (wait.wait_id, SameDestinationSynackKind::Matched))
            .or_else(|| {
                state
                    .active_reply_waits
                    .iter()
                    .find(|wait| wait.prefix == prefix)
                    .map(|wait| (wait.wait_id, SameDestinationSynackKind::Unidentified))
            })
    };
    let Some((wait_id, kind)) = target else {
        return (None, None);
    };
    if let Some(wait) = state
        .active_reply_waits
        .iter_mut()
        .find(|wait| wait.wait_id == wait_id)
    {
        match kind {
            SameDestinationSynackKind::Matched => {
                wait.matched = true;
                wait.same_destination_synack_matched =
                    wait.same_destination_synack_matched.saturating_add(1);
            }
            SameDestinationSynackKind::OtherStream => {
                wait.same_destination_synack_other_stream =
                    wait.same_destination_synack_other_stream.saturating_add(1);
            }
            SameDestinationSynackKind::Unidentified => {
                wait.same_destination_synack_unidentified =
                    wait.same_destination_synack_unidentified.saturating_add(1);
            }
        }
    }
    (Some(wait_id), Some(kind))
}

/// Refines an event attributed without an originator once its dispatch
/// report supplies one.
fn upgrade_paired_stage_event(
    state: &mut ReturnPathBoundaryState,
    prefix: [u8; 4],
    pending: PendingStageSynack,
    originator: u32,
) {
    let Some(old_wait_id) = pending.wait_id else {
        return;
    };
    if pending.kind != Some(SameDestinationSynackKind::Unidentified) {
        return;
    }
    let old_active = state
        .active_reply_waits
        .iter()
        .any(|wait| wait.wait_id == old_wait_id && wait.prefix == prefix);
    if !old_active {
        return;
    }
    let target_id = state
        .active_reply_waits
        .iter()
        .find(|wait| {
            wait.prefix == prefix && wait.probe_stream_id == Some(originator) && !wait.matched
        })
        .map(|wait| wait.wait_id)
        .or_else(|| {
            state
                .active_reply_waits
                .iter()
                .find(|wait| wait.prefix == prefix && wait.probe_stream_id == Some(originator))
                .map(|wait| wait.wait_id)
        });
    if let Some(target_id) = target_id {
        if let Some(old) = state
            .active_reply_waits
            .iter_mut()
            .find(|wait| wait.wait_id == old_wait_id)
        {
            old.same_destination_synack_unidentified =
                old.same_destination_synack_unidentified.saturating_sub(1);
        }
        if let Some(target) = state
            .active_reply_waits
            .iter_mut()
            .find(|wait| wait.wait_id == target_id)
        {
            target.matched = true;
            target.same_destination_synack_matched =
                target.same_destination_synack_matched.saturating_add(1);
        }
        return;
    }
    if let Some(old) = state
        .active_reply_waits
        .iter_mut()
        .find(|wait| wait.wait_id == old_wait_id)
    {
        old.same_destination_synack_unidentified =
            old.same_destination_synack_unidentified.saturating_sub(1);
        old.same_destination_synack_other_stream =
            old.same_destination_synack_other_stream.saturating_add(1);
    }
}

fn record_report_synack_event(
    state: &mut ReturnPathBoundaryState,
    prefix: [u8; 4],
    originator: Option<u32>,
) {
    if !ensure_destination(state, prefix) {
        return;
    }
    let pending = state
        .destinations
        .get_mut(&prefix)
        .and_then(|destination| destination.pending_stage_synacks.pop_front());
    if let Some(pending) = pending {
        if let Some(originator) = originator {
            upgrade_paired_stage_event(state, prefix, pending, originator);
        }
        return;
    }
    let waits_for_prefix = state
        .active_reply_waits
        .iter()
        .any(|wait| wait.prefix == prefix);
    if waits_for_prefix && let Some(destination) = state.destinations.get_mut(&prefix) {
        destination.unpaired_report_events = destination.unpaired_report_events.saturating_add(1);
    }
    let _ = attribute_new_synack_event(state, prefix, originator);
}

fn record_stage_synack_event(state: &mut ReturnPathBoundaryState, prefix: [u8; 4]) {
    if !ensure_destination(state, prefix) {
        return;
    }
    let paired = state
        .destinations
        .get_mut(&prefix)
        .is_some_and(|destination| {
            if destination.unpaired_report_events > 0 {
                destination.unpaired_report_events -= 1;
                true
            } else {
                false
            }
        });
    if paired {
        return;
    }
    let (wait_id, kind) = attribute_new_synack_event(state, prefix, None);
    if let Some(destination) = state.destinations.get_mut(&prefix) {
        if destination.pending_stage_synacks.len() >= MAX_PROBE_SYNACK_PAIRING_EVENTS {
            destination.pending_stage_synacks.pop_front();
        }
        destination
            .pending_stage_synacks
            .push_back(PendingStageSynack { wait_id, kind });
    }
}

/// Shared, bounded counters for the return-path boundary.
///
/// The trial runner, the streaming delivery owners and the supervisor's
/// shutdown snapshot share one instance. The lock is a leaf lock: no other
/// lock is taken while it is held and no I/O runs under it.
pub(crate) struct ReturnPathBoundaryCounters {
    state: StdMutex<ReturnPathBoundaryState>,
}

impl Default for ReturnPathBoundaryCounters {
    fn default() -> Self {
        Self::new()
    }
}

impl ReturnPathBoundaryCounters {
    /// Constructs zero counters.
    pub(crate) fn new() -> Self {
        Self {
            state: StdMutex::new(ReturnPathBoundaryState {
                inbound: InboundBoundaryCounts::default(),
                garlic: GarlicStreamingCounts::default(),
                probe_reply: ProbeReplyCounts::default(),
                echo: EchoCounts::default(),
                trial_stages: ReturnPathStageCounts::default(),
                destinations: BTreeMap::new(),
                active_reply_waits: Vec::new(),
                next_reply_wait_id: 1,
            }),
        }
    }

    /// Records that one parsed inbound I2NP message was presented to the
    /// trial destination.
    pub(crate) fn note_inbound_considered(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.inbound.inbound_considered = state.inbound.inbound_considered.saturating_add(1);
    }

    /// Records that the trial-phase gate did not admit an inbound message.
    pub(crate) fn note_inbound_phase_gated(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.inbound.inbound_phase_gated = state.inbound.inbound_phase_gated.saturating_add(1);
    }

    /// Records that an admitted inbound message did not carry a
    /// `TunnelData` body.
    pub(crate) fn note_inbound_non_tunnel_body(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.inbound.inbound_non_tunnel_body =
            state.inbound.inbound_non_tunnel_body.saturating_add(1);
    }

    /// Records one typed inbound dispatch outcome.
    pub(crate) fn note_inbound_outcome(&self, outcome: &InboundDispatchOutcome) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state
            .inbound
            .add_outcome(InboundOutcomeClass::from_outcome(outcome));
    }

    /// Records one typed inbound dispatch error.
    pub(crate) fn note_inbound_error(&self, error: &InboundDispatchError) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state
            .inbound
            .add_error(InboundErrorClass::from_error(error));
    }

    /// Records one recovered garlic envelope.
    pub(crate) fn note_garlic_recovered(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.garlic.garlic_recovered = state.garlic.garlic_recovered.saturating_add(1);
    }

    /// Records that a recovered garlic could not enter the trial dispatch
    /// because no streaming bridge was installed.
    pub(crate) fn note_garlic_dispatch_unavailable(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.garlic.garlic_dispatch_unavailable =
            state.garlic.garlic_dispatch_unavailable.saturating_add(1);
    }

    /// Records that the bounded recovered-garlic queue was full.
    pub(crate) fn note_garlic_queue_full(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.garlic.garlic_queue_full = state.garlic.garlic_queue_full.saturating_add(1);
    }

    /// Records recovered garlic bytes discarded before dispatch.
    pub(crate) fn note_garlic_discarded_before_dispatch(&self, count: usize) {
        if count == 0 {
            return;
        }
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.garlic.garlic_discarded_before_dispatch = state
            .garlic
            .garlic_discarded_before_dispatch
            .saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
    }

    /// Records one typed garlic/streaming dispatch report for a destination
    /// prefix.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn note_garlic_dispatch_report(
        &self,
        prefix: [u8; 4],
        report: &RouterInboundDispatchReport,
    ) {
        self.note_garlic_dispatch_report_with_originator_ids(prefix, report, &[]);
    }

    /// Records one typed garlic/streaming dispatch report together with the
    /// originator stream ids observed during that dispatch.
    ///
    /// Stream ids are matched internally and never logged.
    pub(crate) fn note_garlic_dispatch_report_with_originator_ids(
        &self,
        prefix: [u8; 4],
        report: &RouterInboundDispatchReport,
        originator_ids: &[u32],
    ) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.garlic.record_report(report);
        if ensure_destination(&mut state, prefix) {
            if let Some(destination) = state.destinations.get_mut(&prefix) {
                destination.inbound_arrivals = destination.inbound_arrivals.saturating_add(1);
                if let Some(rejection) = &report.garlic_rejection {
                    destination
                        .rejected
                        .add(GarlicRejectionClass::from_router(rejection), 1);
                }
            }
            if let Some(wait) = state
                .active_reply_waits
                .iter_mut()
                .find(|wait| wait.prefix == prefix)
            {
                wait.inbound_arrivals = wait.inbound_arrivals.saturating_add(1);
                if let Some(rejection) = &report.garlic_rejection {
                    wait.rejected
                        .add(GarlicRejectionClass::from_router(rejection), 1);
                }
                if let Some(form) = report.garlic_rejection_form {
                    wait.rejected_by_form.add(form, 1);
                }
                if let Some(provenance) = report.garlic_rejection_provenance {
                    wait.rejected_by_provenance.add(provenance, 1);
                }
            }
            let events = report.synack_observed;
            if events > 0 {
                let known = originator_ids.len().min(events);
                let unknown = events - known;
                for index in 0..events {
                    let originator = if index < unknown {
                        None
                    } else {
                        Some(originator_ids[index - unknown])
                    };
                    record_report_synack_event(&mut state, prefix, originator);
                }
            }
        }
    }

    /// Records one refused garlic dispatch.
    pub(crate) fn note_garlic_dispatch_refused(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.garlic.garlic_dispatch_refused =
            state.garlic.garlic_dispatch_refused.saturating_add(1);
    }

    /// Records one trial stage for a destination prefix and the aggregate.
    pub(crate) fn note_destination_stage(&self, prefix: [u8; 4], stage: TrialStage) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.trial_stages.add(stage);
        if ensure_destination(&mut state, prefix)
            && let Some(destination) = state.destinations.get_mut(&prefix)
        {
            destination.stages.add(stage);
        }
        if matches!(stage, TrialStage::SynAckSeen) {
            record_stage_synack_event(&mut state, prefix);
        }
    }

    /// Records one accepted probe delivery, separating valid from expired
    /// leases at delivery.
    pub(crate) fn note_probe_delivery_accepted(&self, lease_expired: bool) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.probe_reply.probe_reply_accepted_deliveries = state
            .probe_reply
            .probe_reply_accepted_deliveries
            .saturating_add(1);
        if lease_expired {
            state.probe_reply.probe_reply_lease_expired_at_delivery = state
                .probe_reply
                .probe_reply_lease_expired_at_delivery
                .saturating_add(1);
        } else {
            state.probe_reply.probe_reply_accepted_valid_lease = state
                .probe_reply
                .probe_reply_accepted_valid_lease
                .saturating_add(1);
        }
    }

    /// Records one refused reply wait (bounded capacity or destination row
    /// capacity).
    pub(crate) fn note_probe_wait_refused(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.probe_reply.probe_reply_wait_refused =
            state.probe_reply.probe_reply_wait_refused.saturating_add(1);
    }

    /// Records one settled delivery-writer observation for an accepted
    /// valid-lease probe delivery.
    pub(crate) fn note_probe_reply_writer(&self, outcome: Option<bool>) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        match outcome {
            Some(true) => {
                state.probe_reply.probe_reply_writer_accepted = state
                    .probe_reply
                    .probe_reply_writer_accepted
                    .saturating_add(1);
            }
            Some(false) => {
                state.probe_reply.probe_reply_writer_refused = state
                    .probe_reply
                    .probe_reply_writer_refused
                    .saturating_add(1);
            }
            None => {
                state.probe_reply.probe_reply_writer_unobserved = state
                    .probe_reply
                    .probe_reply_writer_unobserved
                    .saturating_add(1);
            }
        }
    }

    /// Captures the reply baseline at acceptance and starts one legacy reply
    /// wait without a probe stream id.
    ///
    /// Returns `None` when the bounded destination-prefix set or the active
    /// wait set is full; the refused wait is counted so the terminal sum stays
    /// exact.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn begin_probe_reply_wait(&self, prefix: [u8; 4]) -> Option<ReplyWaitBaseline> {
        self.begin_probe_reply_wait_with_probe(prefix, None)
    }

    /// Captures the reply baseline at acceptance and starts one reply wait,
    /// optionally bound to the probe's allocated receive stream id.
    pub(crate) fn begin_probe_reply_wait_with_probe(
        &self,
        prefix: [u8; 4],
        probe_stream_id: Option<u32>,
    ) -> Option<ReplyWaitBaseline> {
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        if !ensure_destination(&mut state, prefix)
            || state.active_reply_waits.len() >= MAX_PROBE_REPLY_WAITS
        {
            state.probe_reply.probe_reply_wait_refused =
                state.probe_reply.probe_reply_wait_refused.saturating_add(1);
            return None;
        }
        let unclaimed = state
            .destinations
            .get(&prefix)
            .map(|destination| destination.unclaimed_synack_events)
            .unwrap_or(0);
        if unclaimed > 0 {
            if let Some(destination) = state.destinations.get_mut(&prefix) {
                destination.unclaimed_synack_events = 0;
            }
            state.probe_reply.probe_reply_pre_delivery_synack_ignored = state
                .probe_reply
                .probe_reply_pre_delivery_synack_ignored
                .saturating_add(unclaimed);
        }
        let wait_id = allocate_reply_wait_id(&mut state);
        state.probe_reply.probe_reply_wait_starts =
            state.probe_reply.probe_reply_wait_starts.saturating_add(1);
        state.active_reply_waits.push(ActiveReplyWait {
            wait_id,
            prefix,
            probe_stream_id,
            matched: false,
            same_destination_synack_matched: 0,
            same_destination_synack_other_stream: 0,
            same_destination_synack_unidentified: 0,
            inbound_arrivals: 0,
            rejected: GarlicRejectionCounts::default(),
            rejected_by_form: GarlicRejectionFormCounts::default(),
            rejected_by_provenance: GarlicRejectionProvenanceCounts::default(),
        });
        Some(ReplyWaitBaseline { prefix, wait_id })
    }

    /// Returns whether a matching same-destination SYN-ACK was attributed to
    /// the wait after it began.
    pub(crate) fn reply_wait_synack_new(&self, baseline: &ReplyWaitBaseline) -> bool {
        let Ok(state) = self.state.lock() else {
            return false;
        };
        state
            .active_reply_waits
            .iter()
            .find(|wait| wait.wait_id == baseline.wait_id && wait.prefix == baseline.prefix)
            .is_some_and(|wait| wait.matched)
    }

    /// Ends one reply wait with its typed terminal and moves its attributed
    /// observations into the aggregate counters.
    pub(crate) fn finish_probe_reply_wait(
        &self,
        baseline: &ReplyWaitBaseline,
        terminal: ProbeReplyTerminal,
    ) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let removed = state
            .active_reply_waits
            .iter()
            .position(|wait| wait.wait_id == baseline.wait_id && wait.prefix == baseline.prefix)
            .map(|index| state.active_reply_waits.remove(index));
        if let Some(wait) = removed {
            let matched = wait.same_destination_synack_matched;
            let other_stream = wait.same_destination_synack_other_stream;
            let unidentified = wait.same_destination_synack_unidentified;
            let seen = matched
                .saturating_add(other_stream)
                .saturating_add(unidentified);
            state.probe_reply.probe_reply_same_destination_synack_seen = state
                .probe_reply
                .probe_reply_same_destination_synack_seen
                .saturating_add(seen);
            state
                .probe_reply
                .probe_reply_same_destination_synack_matched = state
                .probe_reply
                .probe_reply_same_destination_synack_matched
                .saturating_add(matched);
            state
                .probe_reply
                .probe_reply_same_destination_synack_other_stream = state
                .probe_reply
                .probe_reply_same_destination_synack_other_stream
                .saturating_add(other_stream);
            state
                .probe_reply
                .probe_reply_same_destination_synack_unidentified = state
                .probe_reply
                .probe_reply_same_destination_synack_unidentified
                .saturating_add(unidentified);
            state
                .probe_reply
                .probe_reply_same_destination_inbound_arrivals = state
                .probe_reply
                .probe_reply_same_destination_inbound_arrivals
                .saturating_add(wait.inbound_arrivals);
            let rejected_new = wait.rejected.total();
            if rejected_new > 0 {
                state
                    .probe_reply
                    .probe_reply_rejected_by_class
                    .add_counts(&wait.rejected);
                state
                    .probe_reply
                    .probe_reply_same_destination_inbound_rejected = state
                    .probe_reply
                    .probe_reply_same_destination_inbound_rejected
                    .saturating_add(rejected_new);
            }
            if wait.rejected_by_form.total() > 0 {
                state
                    .probe_reply
                    .probe_reply_rejected_by_form
                    .add_counts(&wait.rejected_by_form);
            }
            if wait.rejected_by_provenance.total() > 0 {
                state
                    .probe_reply
                    .probe_reply_rejected_by_provenance
                    .add_counts(&wait.rejected_by_provenance);
            }
        }
        match terminal {
            ProbeReplyTerminal::Proven => {
                state.probe_reply.probe_reply_proven =
                    state.probe_reply.probe_reply_proven.saturating_add(1);
            }
            ProbeReplyTerminal::Deadline => {
                state.probe_reply.probe_reply_unproven_deadline = state
                    .probe_reply
                    .probe_reply_unproven_deadline
                    .saturating_add(1);
            }
            ProbeReplyTerminal::Cancelled => {
                state.probe_reply.probe_reply_cancelled =
                    state.probe_reply.probe_reply_cancelled.saturating_add(1);
            }
        }
    }

    /// Records one echo counter.
    pub(crate) fn note_echo(&self, counter: EchoCounter) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.echo.add(counter);
    }

    /// Returns the sanitized snapshot.
    pub(crate) fn snapshot(&self) -> ReturnPathBoundarySnapshot {
        let Ok(state) = self.state.lock() else {
            return ReturnPathBoundarySnapshot::default();
        };
        ReturnPathBoundarySnapshot {
            inbound: state.inbound.clone(),
            garlic: state.garlic.clone(),
            probe_reply: state.probe_reply.clone(),
            echo: state.echo.clone(),
            trial_stages: state.trial_stages,
            destinations: state
                .destinations
                .iter()
                .map(|(prefix, destination)| ReturnPathDestinationSnapshot {
                    prefix: prefix_label(*prefix),
                    syn_sent: destination.stages.syn_sent,
                    syn_ack_seen: destination.stages.syn_ack_seen,
                    request_sent: destination.stages.request_sent,
                    deadline: destination.stages.deadline,
                    inbound_arrivals: destination.inbound_arrivals,
                    rejected_by_class: destination.rejected,
                })
                .collect(),
        }
    }

    /// Emits the aggregate, per-destination and typed class counters and the
    /// oracle outcome. Every field is a count, a boolean, a typed label or an
    /// 8-character prefix.
    pub(crate) fn log_snapshot(&self, gateway: &GatewayBoundarySnapshot) {
        let snapshot = self.snapshot();
        let outcome = classify_return_path_boundary(&snapshot, gateway);
        let inbound = &snapshot.inbound;
        let garlic = &snapshot.garlic;
        let probe = &snapshot.probe_reply;
        let echo = &snapshot.echo;
        tracing::info!(
            inbound_considered = inbound.inbound_considered,
            inbound_phase_gated = inbound.inbound_phase_gated,
            inbound_non_tunnel_body = inbound.inbound_non_tunnel_body,
            inbound_outcome_cell_accepted = inbound.inbound_outcome_cell_accepted,
            inbound_outcome_database_store_complete =
                inbound.inbound_outcome_database_store_complete,
            inbound_outcome_database_search_reply_complete =
                inbound.inbound_outcome_database_search_reply_complete,
            inbound_outcome_delivery_status_complete =
                inbound.inbound_outcome_delivery_status_complete,
            inbound_outcome_garlic_complete = inbound.inbound_outcome_garlic_complete,
            inbound_error_unknown_tunnel = inbound.inbound_error_unknown_tunnel,
            inbound_error_invalid_tunnel = inbound.inbound_error_invalid_tunnel,
            inbound_error_endpoint_role = inbound.inbound_error_endpoint_role,
            inbound_error_codec = inbound.inbound_error_codec,
            inbound_error_unsupported_body = inbound.inbound_error_unsupported_body,
            inbound_error_expired = inbound.inbound_error_expired,
            inbound_error_no_active_inbound = inbound.inbound_error_no_active_inbound,
            inbound_outcome_total = inbound.outcome_total(),
            inbound_error_total = inbound.error_total(),
            inbound_partition_total = inbound.partition_total(),
            "return path boundary snapshot"
        );
        tracing::info!(
            garlic_recovered = garlic.garlic_recovered,
            garlic_dispatch_unavailable = garlic.garlic_dispatch_unavailable,
            garlic_queue_full = garlic.garlic_queue_full,
            garlic_discarded_before_dispatch = garlic.garlic_discarded_before_dispatch,
            garlic_dispatch_reports = garlic.garlic_dispatch_reports,
            garlic_dispatch_refused = garlic.garlic_dispatch_refused,
            garlic_authenticated = garlic.garlic_authenticated,
            garlic_rejected_total = garlic.garlic_rejected_total(),
            garlic_rejected_form_new_session_reply = garlic
                .garlic_rejected_by_form
                .count(InboundEciesForm::NewSessionReply),
            garlic_rejected_form_existing_session = garlic
                .garlic_rejected_by_form
                .count(InboundEciesForm::ExistingSession),
            garlic_rejected_form_candidate_new_session = garlic
                .garlic_rejected_by_form
                .count(InboundEciesForm::CandidateNewSession),
            garlic_rejected_provenance_pending_reply_live = garlic
                .garlic_rejected_by_provenance
                .count(InboundTagProvenance::PendingReplyLive),
            garlic_rejected_provenance_pending_reply_expired = garlic
                .garlic_rejected_by_provenance
                .count(InboundTagProvenance::PendingReplyExpired),
            garlic_rejected_provenance_pending_reply_accepted = garlic
                .garlic_rejected_by_provenance
                .count(InboundTagProvenance::PendingReplyAccepted),
            garlic_rejected_provenance_pending_reply_failed = garlic
                .garlic_rejected_by_provenance
                .count(InboundTagProvenance::PendingReplyFailed),
            garlic_rejected_provenance_paired_inbound_live = garlic
                .garlic_rejected_by_provenance
                .count(InboundTagProvenance::PairedInboundLive),
            garlic_rejected_provenance_paired_inbound_opened = garlic
                .garlic_rejected_by_provenance
                .count(InboundTagProvenance::PairedInboundOpened),
            garlic_rejected_provenance_paired_inbound_failed = garlic
                .garlic_rejected_by_provenance
                .count(InboundTagProvenance::PairedInboundFailed),
            garlic_rejected_provenance_paired_inbound_evicted = garlic
                .garlic_rejected_by_provenance
                .count(InboundTagProvenance::PairedInboundEvicted),
            garlic_rejected_provenance_unmatched = garlic
                .garlic_rejected_by_provenance
                .count(InboundTagProvenance::Unmatched),
            payloads_dequeued = garlic.payloads_dequeued,
            streaming_packets_accepted = garlic.streaming_packets_accepted,
            streaming_rejected = garlic.streaming_rejected,
            synack_observed = garlic.synack_observed,
            synack_accepted = garlic.synack_accepted,
            datagrams_accepted = garlic.datagrams_accepted,
            trial_syn_sent = snapshot.trial_stages.syn_sent,
            trial_syn_ack_seen = snapshot.trial_stages.syn_ack_seen,
            trial_request_sent = snapshot.trial_stages.request_sent,
            trial_deadline = snapshot.trial_stages.deadline,
            "return path garlic snapshot"
        );
        tracing::info!(
            probe_reply_accepted_deliveries = probe.probe_reply_accepted_deliveries,
            probe_reply_accepted_valid_lease = probe.probe_reply_accepted_valid_lease,
            probe_reply_lease_expired_at_delivery = probe.probe_reply_lease_expired_at_delivery,
            probe_reply_wait_starts = probe.probe_reply_wait_starts,
            probe_reply_wait_refused = probe.probe_reply_wait_refused,
            probe_reply_proven = probe.probe_reply_proven,
            probe_reply_unproven_deadline = probe.probe_reply_unproven_deadline,
            probe_reply_cancelled = probe.probe_reply_cancelled,
            probe_reply_same_destination_synack_seen =
                probe.probe_reply_same_destination_synack_seen,
            probe_reply_same_destination_synack_matched =
                probe.probe_reply_same_destination_synack_matched,
            probe_reply_same_destination_synack_other_stream =
                probe.probe_reply_same_destination_synack_other_stream,
            probe_reply_same_destination_synack_unidentified =
                probe.probe_reply_same_destination_synack_unidentified,
            probe_reply_other_destination_synack_ignored =
                probe.probe_reply_other_destination_synack_ignored,
            probe_reply_pre_delivery_synack_ignored = probe.probe_reply_pre_delivery_synack_ignored,
            probe_reply_same_destination_inbound_arrivals =
                probe.probe_reply_same_destination_inbound_arrivals,
            probe_reply_same_destination_inbound_rejected =
                probe.probe_reply_same_destination_inbound_rejected,
            probe_reply_rejected_form_new_session_reply = probe
                .probe_reply_rejected_by_form
                .count(InboundEciesForm::NewSessionReply),
            probe_reply_rejected_form_existing_session = probe
                .probe_reply_rejected_by_form
                .count(InboundEciesForm::ExistingSession),
            probe_reply_rejected_form_candidate_new_session = probe
                .probe_reply_rejected_by_form
                .count(InboundEciesForm::CandidateNewSession),
            probe_reply_rejected_provenance_pending_reply_live = probe
                .probe_reply_rejected_by_provenance
                .count(InboundTagProvenance::PendingReplyLive),
            probe_reply_rejected_provenance_pending_reply_expired = probe
                .probe_reply_rejected_by_provenance
                .count(InboundTagProvenance::PendingReplyExpired),
            probe_reply_rejected_provenance_pending_reply_accepted = probe
                .probe_reply_rejected_by_provenance
                .count(InboundTagProvenance::PendingReplyAccepted),
            probe_reply_rejected_provenance_pending_reply_failed = probe
                .probe_reply_rejected_by_provenance
                .count(InboundTagProvenance::PendingReplyFailed),
            probe_reply_rejected_provenance_paired_inbound_live = probe
                .probe_reply_rejected_by_provenance
                .count(InboundTagProvenance::PairedInboundLive),
            probe_reply_rejected_provenance_paired_inbound_opened = probe
                .probe_reply_rejected_by_provenance
                .count(InboundTagProvenance::PairedInboundOpened),
            probe_reply_rejected_provenance_paired_inbound_failed = probe
                .probe_reply_rejected_by_provenance
                .count(InboundTagProvenance::PairedInboundFailed),
            probe_reply_rejected_provenance_paired_inbound_evicted = probe
                .probe_reply_rejected_by_provenance
                .count(InboundTagProvenance::PairedInboundEvicted),
            probe_reply_rejected_provenance_unmatched = probe
                .probe_reply_rejected_by_provenance
                .count(InboundTagProvenance::Unmatched),
            probe_reply_writer_accepted = probe.probe_reply_writer_accepted,
            probe_reply_writer_refused = probe.probe_reply_writer_refused,
            probe_reply_writer_unobserved = probe.probe_reply_writer_unobserved,
            probe_reply_terminal_total = probe.terminal_total(),
            "return path probe reply snapshot"
        );
        tracing::info!(
            echo_attempts = echo.echo_attempts,
            echo_dial_requested = echo.echo_dial_requested,
            echo_link_established = echo.echo_link_established,
            echo_delivery_accepted = echo.echo_delivery_accepted,
            echo_router_info_missing = echo.echo_router_info_missing,
            echo_ntcp2_address_unusable = echo.echo_ntcp2_address_unusable,
            echo_dial_refused = echo.echo_dial_refused,
            echo_dial_deadline_elapsed = echo.echo_dial_deadline_elapsed,
            echo_delivery_queue_full = echo.echo_delivery_queue_full,
            echo_delivery_resource_denied = echo.echo_delivery_resource_denied,
            echo_delivery_no_active_session = echo.echo_delivery_no_active_session,
            echo_delivery_too_large = echo.echo_delivery_too_large,
            echo_delivery_deadline_elapsed = echo.echo_delivery_deadline_elapsed,
            echo_delivery_cancelled = echo.echo_delivery_cancelled,
            echo_inbound_received = echo.echo_inbound_received,
            echo_late_dropped = echo.echo_late_dropped,
            echo_inbound_mismatch = echo.echo_inbound_mismatch,
            echo_reply_deadline_elapsed = echo.echo_reply_deadline_elapsed,
            echo_cancelled = echo.echo_cancelled,
            echo_unresolved = echo.echo_unresolved,
            echo_terminal_total = echo.terminal_total(),
            "return path echo snapshot"
        );
        for destination in &snapshot.destinations {
            tracing::info!(
                destination_prefix = %destination.prefix,
                syn_sent = destination.syn_sent,
                syn_ack_seen = destination.syn_ack_seen,
                request_sent = destination.request_sent,
                deadline = destination.deadline,
                inbound_arrivals = destination.inbound_arrivals,
                rejected_total = destination.rejected_total(),
                "return path destination prefix"
            );
        }
        for class in InboundOutcomeClass::ALL {
            tracing::info!(
                inbound_outcome_class = class.label(),
                count = inbound.outcome_count(class),
                "return path inbound outcome class"
            );
        }
        for class in InboundErrorClass::ALL {
            tracing::info!(
                inbound_error_class = class.label(),
                count = inbound.error_count(class),
                "return path inbound error class"
            );
        }
        for counter in EchoCounter::TERMINALS {
            tracing::info!(
                echo_terminal_class = counter.label(),
                count = echo.terminal_count(counter),
                "return path echo terminal class"
            );
        }
        for class in GarlicRejectionClass::ALL {
            tracing::info!(
                garlic_rejection_class = class.label(),
                count = garlic.garlic_rejected_by_class.count(class),
                "return path garlic rejection class"
            );
        }
        for class in GarlicRejectionClass::ALL {
            tracing::info!(
                probe_reply_rejection_class = class.label(),
                count = probe.probe_reply_rejected_by_class.count(class),
                "return path probe reply rejection class"
            );
        }
        tracing::info!(
            oracle_outcome = %outcome.label(),
            oracle_positive = outcome.is_positive(),
            "return path boundary outcome"
        );
    }
}

/// The return-path oracle result over one snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReturnPathBoundaryOutcome {
    /// The accepted delivery already carried a lease past its expiration.
    LeaseExpiredAtDelivery,
    /// No probe delivery was accepted; the link/delivery rows apply.
    ProbeNoDelivery(GatewayBoundaryOutcome),
    /// A new same-destination SYN-ACK arrived after acceptance and the own
    /// echo returned in-window.
    OwnObepLegObserved,
    /// A new same-destination inbound garlic was rejected after acceptance.
    InboundRejected(GarlicRejectionClass),
    /// The own echo returned and the accepted probe had no new
    /// same-destination inbound arrival before its deadline.
    NoInboundWithOwnReturnPathProven,
    /// The own echo did not return, while the trial path recorded an
    /// authenticated inbound SYN-ACK acceptance.
    OwnGatewayControlUnprovenWithTrialReturn,
    /// The own echo returned in-window.
    OwnGatewayReturnPathProven,
    /// The own echo did not return and a valid-lease accepted probe had no
    /// new same-destination inbound arrival before its deadline.
    NoInboundReturnPathUnproven,
    /// The snapshot proves no cause.
    Unresolved,
}

impl ReturnPathBoundaryOutcome {
    /// Returns the sanitized outcome label.
    pub(crate) fn label(self) -> String {
        match self {
            Self::LeaseExpiredAtDelivery => "lease-expired-at-delivery".to_owned(),
            Self::ProbeNoDelivery(outcome) => outcome.label(),
            Self::OwnObepLegObserved => "own-obep-leg-observed".to_owned(),
            Self::InboundRejected(class) => {
                format!("inbound-rejected-{}", class.label())
            }
            Self::NoInboundWithOwnReturnPathProven => {
                "no-inbound-with-own-return-path-proven".to_owned()
            }
            Self::OwnGatewayControlUnprovenWithTrialReturn => {
                "own-gateway-control-unproven-with-trial-return".to_owned()
            }
            Self::OwnGatewayReturnPathProven => "own-gateway-return-path-proven".to_owned(),
            Self::NoInboundReturnPathUnproven => "no-inbound-return-path-unproven".to_owned(),
            Self::Unresolved => "unresolved".to_owned(),
        }
    }

    /// Returns whether the outcome is a positive return-path observation.
    pub(crate) const fn is_positive(self) -> bool {
        matches!(
            self,
            Self::OwnObepLegObserved | Self::OwnGatewayReturnPathProven
        )
    }
}

/// Classifies one return-path snapshot together with the gateway-boundary
/// snapshot that carries the unchanged link and delivery counters.
///
/// Precedence is explicit: lease-expired, probe-no-delivery, positive
/// same-destination post-acceptance SYN-ACK, typed inbound rejection after
/// acceptance, echo-proven no-return, trial-return-with-echo-unobserved,
/// own-gateway-return-path-proven, return-path-unproven, unresolved.
pub(crate) fn classify_return_path_boundary(
    return_path: &ReturnPathBoundarySnapshot,
    gateway: &GatewayBoundarySnapshot,
) -> ReturnPathBoundaryOutcome {
    let probe = &return_path.probe_reply;
    let echo = &return_path.echo;
    if probe.probe_reply_lease_expired_at_delivery > 0 {
        return ReturnPathBoundaryOutcome::LeaseExpiredAtDelivery;
    }
    if gateway.probe.probe_attempts > 0
        && gateway.probe.gateway_delivery_accepted == 0
        && probe.accepted_total() == 0
    {
        let gateway_outcome = crate::gateway_boundary::classify_gateway_boundary(gateway);
        if matches!(
            gateway_outcome,
            GatewayBoundaryOutcome::NoNtcp2Link(
                GatewayBoundarySubReason::RouterInfoMissing
                    | GatewayBoundarySubReason::Ntcp2AddressUnusable
                    | GatewayBoundarySubReason::DialRequestRefused
                    | GatewayBoundarySubReason::DialDeadlineElapsed
            ) | GatewayBoundaryOutcome::GatewayRejected(
                GatewayRejectionLabel::Termination(_)
                    | GatewayRejectionLabel::QueueFull
                    | GatewayRejectionLabel::ResourceDenied
                    | GatewayRejectionLabel::TooLarge
                    | GatewayRejectionLabel::DeadlineElapsed
            )
        ) {
            return ReturnPathBoundaryOutcome::ProbeNoDelivery(gateway_outcome);
        }
    }
    let echo_received = echo.delivered() && echo.echo_inbound_received > 0;
    if probe.has_valid_lease_delivery() && probe.probe_reply_same_destination_synack_matched > 0 {
        return if echo_received {
            ReturnPathBoundaryOutcome::OwnObepLegObserved
        } else {
            ReturnPathBoundaryOutcome::OwnGatewayControlUnprovenWithTrialReturn
        };
    }
    if probe.probe_reply_same_destination_inbound_rejected > 0 {
        let class = probe
            .probe_reply_rejected_by_class
            .first_class()
            .unwrap_or(GarlicRejectionClass::Other);
        return ReturnPathBoundaryOutcome::InboundRejected(class);
    }
    if echo_received
        && probe.has_valid_lease_delivery()
        && !return_path.has_new_same_destination_arrival()
        && probe.probe_reply_unproven_deadline > 0
    {
        return ReturnPathBoundaryOutcome::NoInboundWithOwnReturnPathProven;
    }
    if echo.echo_inbound_received == 0 && return_path.garlic.synack_accepted > 0 {
        return ReturnPathBoundaryOutcome::OwnGatewayControlUnprovenWithTrialReturn;
    }
    if echo_received {
        return ReturnPathBoundaryOutcome::OwnGatewayReturnPathProven;
    }
    if echo.echo_inbound_received == 0
        && probe.has_valid_lease_delivery()
        && !return_path.has_new_same_destination_arrival()
        && probe.probe_reply_unproven_deadline > 0
    {
        return ReturnPathBoundaryOutcome::NoInboundReturnPathUnproven;
    }
    ReturnPathBoundaryOutcome::Unresolved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway_boundary::GatewayBoundaryCounters;
    use i2pr_netdb::RouterHash;

    fn router_hash(seed: u8) -> RouterHash {
        RouterHash::from_bytes([seed; 32])
    }

    fn destination_prefix(seed: u8) -> [u8; 4] {
        prefix_of_bytes(&[seed; 32])
    }

    fn gateway_snapshot_with_attempt() -> GatewayBoundarySnapshot {
        let counters = GatewayBoundaryCounters::new();
        assert!(counters.begin_attempt(&router_hash(0x11)));
        counters.snapshot()
    }

    fn snapshot_with_gateway_accepted() -> GatewayBoundarySnapshot {
        use crate::gateway_boundary::GatewayBoundaryCounter;
        let counters = GatewayBoundaryCounters::new();
        let gateway = router_hash(0x11);
        assert!(counters.begin_attempt(&gateway));
        counters.note(&gateway, GatewayBoundaryCounter::DialRequested);
        counters.note(&gateway, GatewayBoundaryCounter::LinkEstablished);
        counters.note(&gateway, GatewayBoundaryCounter::DeliveryAccepted);
        counters.snapshot()
    }

    #[test]
    fn zero_snapshot_is_unresolved_and_sanitized() {
        let counters = ReturnPathBoundaryCounters::new();
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.inbound.inbound_considered, 0);
        assert_eq!(snapshot.inbound.partition_total(), 0);
        assert_eq!(snapshot.garlic.garlic_recovered, 0);
        assert_eq!(snapshot.probe_reply.terminal_total(), 0);
        assert_eq!(snapshot.echo.echo_attempts, 0);
        assert_eq!(snapshot.echo.terminal_total(), 0);
        assert!(snapshot.destinations.is_empty());
        let gateway = gateway_snapshot_with_attempt();
        assert_eq!(
            classify_return_path_boundary(&snapshot, &gateway),
            ReturnPathBoundaryOutcome::Unresolved
        );
        for (name, _) in snapshot.inbound.counts_by_field() {
            assert!(!name.contains("secret"));
            assert!(!name.contains("seed"));
            assert!(!name.contains("address"));
        }
        for (name, _) in snapshot.garlic.counts_by_field() {
            assert!(!name.contains("secret"));
            assert!(!name.contains("seed"));
            assert!(!name.contains("address"));
        }
        for (name, _) in snapshot.probe_reply.counts_by_field() {
            assert!(!name.contains("secret"));
            assert!(!name.contains("seed"));
            assert!(!name.contains("address"));
        }
        for (name, _) in snapshot.echo.counts_by_field() {
            assert!(!name.contains("secret"));
            assert!(!name.contains("seed"));
            assert!(
                name == "echo_ntcp2_address_unusable" || !name.contains("address"),
                "unexpected address field: {name}"
            );
        }
    }

    #[test]
    fn every_inbound_outcome_and_error_class_is_one_terminal() {
        let outcomes = [
            InboundDispatchOutcome::CellAccepted,
            InboundDispatchOutcome::DatabaseStoreComplete { bytes: Vec::new() },
            InboundDispatchOutcome::DatabaseSearchReplyComplete { bytes: Vec::new() },
            InboundDispatchOutcome::DeliveryStatusComplete { bytes: Vec::new() },
            InboundDispatchOutcome::GarlicComplete { bytes: Vec::new() },
        ];
        for outcome in &outcomes {
            let counters = ReturnPathBoundaryCounters::new();
            counters.note_inbound_considered();
            counters.note_inbound_outcome(outcome);
            let snapshot = counters.snapshot();
            assert_eq!(snapshot.inbound.inbound_considered, 1);
            assert_eq!(snapshot.inbound.outcome_total(), 1);
            assert_eq!(snapshot.inbound.error_total(), 0);
            assert_eq!(snapshot.inbound.partition_total(), 1);
        }
        let errors = [
            InboundDispatchError::UnknownTunnelId(7),
            InboundDispatchError::InvalidTunnelId,
            InboundDispatchError::EndpointRole("role".to_owned()),
            InboundDispatchError::Codec("codec".to_owned()),
            InboundDispatchError::UnsupportedBodyType { type_byte: 4 },
            InboundDispatchError::Expired,
            InboundDispatchError::NoActiveInbound(7),
        ];
        for error in &errors {
            let counters = ReturnPathBoundaryCounters::new();
            counters.note_inbound_considered();
            counters.note_inbound_error(error);
            let snapshot = counters.snapshot();
            assert_eq!(snapshot.inbound.inbound_considered, 1);
            assert_eq!(snapshot.inbound.error_total(), 1);
            assert_eq!(snapshot.inbound.outcome_total(), 0);
            assert_eq!(snapshot.inbound.partition_total(), 1);
        }
        let counters = ReturnPathBoundaryCounters::new();
        counters.note_inbound_considered();
        counters.note_inbound_phase_gated();
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.inbound.partition_total(), 1);
        let counters = ReturnPathBoundaryCounters::new();
        counters.note_inbound_considered();
        counters.note_inbound_non_tunnel_body();
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.inbound.partition_total(), 1);
    }

    #[test]
    fn every_garlic_rejection_class_is_counted() {
        let classes = [
            RouterGarlicRejection::Structural,
            RouterGarlicRejection::SessionTag,
            RouterGarlicRejection::EciesAuthentication,
            RouterGarlicRejection::EciesOther,
            RouterGarlicRejection::Payload,
            RouterGarlicRejection::MissingSenderLeaseSet2,
            RouterGarlicRejection::LeaseSet2Signature,
            RouterGarlicRejection::LeaseSet2Freshness,
            RouterGarlicRejection::LeaseSet2Destination,
            RouterGarlicRejection::LeaseSet2KeyPolicy,
            RouterGarlicRejection::LeaseSet2BlindedPolicy,
            RouterGarlicRejection::LeaseSet2Crypto,
            RouterGarlicRejection::LeaseSet2CryptoProtocol,
            RouterGarlicRejection::LeaseSet2UnsupportedSignatureType(7),
            RouterGarlicRejection::LeaseSet2CryptoKey,
            RouterGarlicRejection::LeaseSet2Size,
            RouterGarlicRejection::SenderKeyMismatch,
            RouterGarlicRejection::UnknownDestination,
            RouterGarlicRejection::Other,
        ];
        assert_eq!(classes.len(), GarlicRejectionClass::ALL.len());
        for rejection in classes.iter() {
            let counters = ReturnPathBoundaryCounters::new();
            let prefix = destination_prefix(0x21);
            let report = RouterInboundDispatchReport {
                garlic_authenticated: false,
                garlic_rejection: Some(*rejection),
                garlic_rejection_form: None,
                garlic_rejection_provenance: None,
                payloads_dequeued: 0,
                streaming_packets_accepted: 0,
                synack_observed: 0,
                synack_accepted: 0,
                streaming_rejected: 0,
                datagrams_accepted: 0,
            };
            counters.note_garlic_dispatch_report(prefix, &report);
            let snapshot = counters.snapshot();
            assert_eq!(snapshot.garlic.garlic_rejected_total(), 1);
            assert_eq!(
                snapshot
                    .garlic
                    .garlic_rejected_by_class
                    .count(GarlicRejectionClass::from_router(rejection)),
                1
            );
            assert_eq!(snapshot.garlic.garlic_rejected_total(), 1);
            assert_eq!(snapshot.destinations.len(), 1);
            assert_eq!(
                snapshot.destinations[0]
                    .rejected_by_class
                    .count(GarlicRejectionClass::from_router(rejection)),
                1
            );
        }
    }

    #[test]
    fn garlic_streaming_report_totals_are_saturating_counts() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x31);
        let report = RouterInboundDispatchReport {
            garlic_authenticated: true,
            garlic_rejection: None,
            garlic_rejection_form: None,
            garlic_rejection_provenance: None,
            payloads_dequeued: 2,
            streaming_packets_accepted: 2,
            streaming_rejected: 1,
            synack_observed: 3,
            synack_accepted: 1,
            datagrams_accepted: 1,
        };
        counters.note_garlic_dispatch_report(prefix, &report);
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.garlic.garlic_dispatch_reports, 1);
        assert_eq!(snapshot.garlic.garlic_authenticated, 1);
        assert_eq!(snapshot.garlic.payloads_dequeued, 2);
        assert_eq!(snapshot.garlic.streaming_packets_accepted, 2);
        assert_eq!(snapshot.garlic.streaming_rejected, 1);
        assert_eq!(snapshot.garlic.synack_observed, 3);
        assert_eq!(snapshot.garlic.synack_accepted, 1);
        assert_eq!(snapshot.garlic.datagrams_accepted, 1);
        assert_eq!(snapshot.destinations[0].inbound_arrivals, 1);
    }

    #[test]
    fn destination_prefixes_are_bounded() {
        let counters = ReturnPathBoundaryCounters::new();
        for seed in 0..MAX_RETURN_PATH_DESTINATION_PREFIXES as u8 {
            counters.note_destination_stage(destination_prefix(seed), TrialStage::SynSent);
        }
        counters.note_destination_stage(destination_prefix(0x7f), TrialStage::SynSent);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot.destinations.len(),
            MAX_RETURN_PATH_DESTINATION_PREFIXES
        );
        assert_eq!(snapshot.trial_stages.syn_sent, 9);
    }

    fn accepted_valid_probe(counters: &ReturnPathBoundaryCounters) -> ReplyWaitBaseline {
        let prefix = destination_prefix(0x41);
        counters.note_probe_delivery_accepted(false);
        counters
            .begin_probe_reply_wait(prefix)
            .expect("reply baseline")
    }

    fn synack_only_report(synack_observed: usize) -> RouterInboundDispatchReport {
        RouterInboundDispatchReport {
            garlic_authenticated: true,
            garlic_rejection: None,
            garlic_rejection_form: None,
            garlic_rejection_provenance: None,
            payloads_dequeued: 0,
            streaming_packets_accepted: 0,
            streaming_rejected: 0,
            synack_observed,
            synack_accepted: 0,
            datagrams_accepted: 0,
        }
    }

    #[test]
    fn probe_reply_attribution_requires_new_same_destination_synack() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        counters.note_destination_stage(prefix, TrialStage::SynAckSeen);
        let baseline = accepted_valid_probe(&counters);
        assert!(!counters.reply_wait_synack_new(&baseline));
        counters.note_destination_stage(prefix, TrialStage::SynAckSeen);
        assert!(counters.reply_wait_synack_new(&baseline));
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Proven);
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.probe_reply.probe_reply_proven, 1);
        assert_eq!(
            snapshot.probe_reply.probe_reply_pre_delivery_synack_ignored,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            1
        );
        assert_eq!(snapshot.probe_reply.terminal_total(), 1);
        assert_eq!(
            snapshot.probe_reply.terminal_total(),
            snapshot.probe_reply.accepted_total()
        );
    }

    #[test]
    fn probe_reply_ignores_other_destination_synack() {
        let counters = ReturnPathBoundaryCounters::new();
        let other = destination_prefix(0x43);
        let baseline = accepted_valid_probe(&counters);
        counters.note_destination_stage(other, TrialStage::SynAckSeen);
        assert!(!counters.reply_wait_synack_new(&baseline));
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_other_destination_synack_ignored,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            0
        );
        assert_eq!(snapshot.probe_reply.probe_reply_unproven_deadline, 1);
        assert_eq!(
            snapshot.probe_reply.terminal_total(),
            snapshot.probe_reply.accepted_total()
        );
    }

    #[test]
    fn probe_reply_records_typed_rejection_and_inbound_arrival() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        let baseline = accepted_valid_probe(&counters);
        let report = RouterInboundDispatchReport {
            garlic_authenticated: false,
            garlic_rejection: Some(RouterGarlicRejection::EciesAuthentication),
            garlic_rejection_form: None,
            garlic_rejection_provenance: None,
            payloads_dequeued: 0,
            streaming_packets_accepted: 0,
            streaming_rejected: 0,
            synack_observed: 0,
            synack_accepted: 0,
            datagrams_accepted: 0,
        };
        counters.note_garlic_dispatch_report(prefix, &report);
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_inbound_arrivals,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_inbound_rejected,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_rejected_by_class
                .count(GarlicRejectionClass::EciesAuthentication),
            1
        );
    }

    #[test]
    fn garlic_and_probe_reply_rejection_forms_accumulate() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        counters.note_probe_delivery_accepted(false);
        let baseline = counters
            .begin_probe_reply_wait_with_probe(prefix, Some(7))
            .expect("probe wait");
        let rejected = RouterInboundDispatchReport {
            garlic_authenticated: false,
            garlic_rejection: Some(RouterGarlicRejection::EciesAuthentication),
            garlic_rejection_form: Some(InboundEciesForm::ExistingSession),
            garlic_rejection_provenance: None,
            payloads_dequeued: 0,
            streaming_packets_accepted: 0,
            streaming_rejected: 0,
            synack_observed: 0,
            synack_accepted: 0,
            datagrams_accepted: 0,
        };
        counters.note_garlic_dispatch_report(prefix, &rejected);
        let during = counters.snapshot();
        assert_eq!(
            during
                .garlic
                .garlic_rejected_by_form
                .count(InboundEciesForm::ExistingSession),
            1
        );
        assert_eq!(during.garlic.garlic_rejected_by_form.total(), 1);
        assert_eq!(during.garlic.garlic_rejected_total(), 1);
        assert_eq!(during.probe_reply.probe_reply_rejected_by_form.total(), 0);
        let garlic_fields = during.garlic.counts_by_field();
        for name in [
            "garlic_rejected_form_new_session_reply",
            "garlic_rejected_form_existing_session",
            "garlic_rejected_form_candidate_new_session",
        ] {
            assert!(garlic_fields.contains_key(name), "missing {name}");
        }
        let probe_fields = during.probe_reply.counts_by_field();
        for name in [
            "probe_reply_rejected_form_new_session_reply",
            "probe_reply_rejected_form_existing_session",
            "probe_reply_rejected_form_candidate_new_session",
        ] {
            assert!(probe_fields.contains_key(name), "missing {name}");
        }
        let none_form = RouterInboundDispatchReport {
            garlic_authenticated: false,
            garlic_rejection: Some(RouterGarlicRejection::SessionTag),
            garlic_rejection_form: None,
            garlic_rejection_provenance: None,
            payloads_dequeued: 0,
            streaming_packets_accepted: 0,
            streaming_rejected: 0,
            synack_observed: 0,
            synack_accepted: 0,
            datagrams_accepted: 0,
        };
        counters.note_garlic_dispatch_report(destination_prefix(0x42), &none_form);
        let unchanged = counters.snapshot();
        assert_eq!(unchanged.garlic.garlic_rejected_by_form.total(), 1);
        assert_eq!(
            unchanged
                .garlic
                .garlic_rejected_by_form
                .count(InboundEciesForm::ExistingSession),
            1
        );
        assert_eq!(unchanged.garlic.garlic_rejected_total(), 2);
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Deadline);
        let after = counters.snapshot();
        assert_eq!(
            after
                .probe_reply
                .probe_reply_rejected_by_form
                .count(InboundEciesForm::ExistingSession),
            1
        );
        assert_eq!(after.probe_reply.probe_reply_rejected_by_form.total(), 1);
        assert_eq!(
            after
                .probe_reply
                .probe_reply_rejected_by_class
                .count(GarlicRejectionClass::EciesAuthentication),
            1
        );
        let gateway = snapshot_with_gateway_accepted();
        let outcome = classify_return_path_boundary(&after, &gateway);
        assert_eq!(
            outcome,
            ReturnPathBoundaryOutcome::InboundRejected(GarlicRejectionClass::EciesAuthentication)
        );
        let probe_fields = after.probe_reply.counts_by_field();
        assert_eq!(
            probe_fields["probe_reply_rejected_form_existing_session"],
            1
        );
        assert_eq!(
            probe_fields["probe_reply_rejected_form_new_session_reply"],
            0
        );
        assert_eq!(
            probe_fields["probe_reply_rejected_form_candidate_new_session"],
            0
        );
        let garlic_fields = after.garlic.counts_by_field();
        assert_eq!(garlic_fields["garlic_rejected_form_existing_session"], 1);
        assert_eq!(garlic_fields["garlic_rejected_form_new_session_reply"], 0);
        assert_eq!(
            garlic_fields["garlic_rejected_form_candidate_new_session"],
            0
        );
    }

    #[test]
    fn garlic_and_probe_reply_rejection_provenance_accumulates() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        counters.note_probe_delivery_accepted(false);
        let baseline = counters
            .begin_probe_reply_wait_with_probe(prefix, Some(7))
            .expect("probe wait");
        let rejected = RouterInboundDispatchReport {
            garlic_authenticated: false,
            garlic_rejection: Some(RouterGarlicRejection::EciesAuthentication),
            garlic_rejection_form: Some(InboundEciesForm::CandidateNewSession),
            garlic_rejection_provenance: Some(InboundTagProvenance::PendingReplyAccepted),
            payloads_dequeued: 0,
            streaming_packets_accepted: 0,
            streaming_rejected: 0,
            synack_observed: 0,
            synack_accepted: 0,
            datagrams_accepted: 0,
        };
        counters.note_garlic_dispatch_report(prefix, &rejected);
        let during = counters.snapshot();
        assert_eq!(
            during
                .garlic
                .garlic_rejected_by_class
                .count(GarlicRejectionClass::EciesAuthentication),
            1
        );
        assert_eq!(
            during
                .garlic
                .garlic_rejected_by_form
                .count(InboundEciesForm::CandidateNewSession),
            1
        );
        assert_eq!(during.garlic.garlic_rejected_by_form.total(), 1);
        assert_eq!(
            during
                .garlic
                .garlic_rejected_by_provenance
                .count(InboundTagProvenance::PendingReplyAccepted),
            1
        );
        assert_eq!(during.garlic.garlic_rejected_by_provenance.total(), 1);
        assert_eq!(during.garlic.garlic_rejected_total(), 1);
        assert_eq!(during.garlic.garlic_dispatch_reports, 1);
        assert_eq!(during.garlic.garlic_authenticated, 0);
        assert_eq!(during.garlic.garlic_recovered, 0);
        assert_eq!(during.destinations[0].inbound_arrivals, 1);
        assert_eq!(during.probe_reply.probe_reply_rejected_by_form.total(), 0);
        assert_eq!(
            during
                .probe_reply
                .probe_reply_rejected_by_provenance
                .total(),
            0
        );

        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Deadline);
        let after = counters.snapshot();
        assert_eq!(
            after
                .probe_reply
                .probe_reply_rejected_by_class
                .count(GarlicRejectionClass::EciesAuthentication),
            1
        );
        assert_eq!(
            after
                .probe_reply
                .probe_reply_rejected_by_form
                .count(InboundEciesForm::CandidateNewSession),
            1
        );
        assert_eq!(after.probe_reply.probe_reply_rejected_by_form.total(), 1);
        assert_eq!(
            after
                .probe_reply
                .probe_reply_rejected_by_provenance
                .count(InboundTagProvenance::PendingReplyAccepted),
            1
        );
        assert_eq!(
            after.probe_reply.probe_reply_rejected_by_provenance.total(),
            1
        );
        assert_eq!(
            after
                .probe_reply
                .probe_reply_same_destination_inbound_rejected,
            1
        );
        assert_eq!(
            after
                .probe_reply
                .probe_reply_same_destination_inbound_arrivals,
            1
        );
        assert_eq!(
            after.garlic.garlic_rejected_by_provenance.total(),
            after.garlic.garlic_rejected_by_form.total()
        );
        assert_eq!(
            after.probe_reply.probe_reply_rejected_by_provenance.total(),
            after.probe_reply.probe_reply_rejected_by_form.total()
        );
        assert_eq!(
            after.probe_reply.terminal_total(),
            after.probe_reply.accepted_total()
        );
        let gateway = snapshot_with_gateway_accepted();
        assert_eq!(
            classify_return_path_boundary(&after, &gateway),
            ReturnPathBoundaryOutcome::InboundRejected(GarlicRejectionClass::EciesAuthentication)
        );

        let garlic_fields = after.garlic.counts_by_field();
        let garlic_expected = [
            ("garlic_rejected_provenance_pending_reply_live", 0_u64),
            ("garlic_rejected_provenance_pending_reply_expired", 0),
            ("garlic_rejected_provenance_pending_reply_accepted", 1),
            ("garlic_rejected_provenance_pending_reply_failed", 0),
            ("garlic_rejected_provenance_paired_inbound_live", 0),
            ("garlic_rejected_provenance_paired_inbound_opened", 0),
            ("garlic_rejected_provenance_paired_inbound_failed", 0),
            ("garlic_rejected_provenance_paired_inbound_evicted", 0),
            ("garlic_rejected_provenance_unmatched", 0),
        ];
        for (name, expected) in garlic_expected {
            assert_eq!(
                garlic_fields.get(name),
                Some(&expected),
                "missing or wrong {name}"
            );
        }
        let probe_fields = after.probe_reply.counts_by_field();
        let probe_expected = [
            ("probe_reply_rejected_provenance_pending_reply_live", 0_u64),
            ("probe_reply_rejected_provenance_pending_reply_expired", 0),
            ("probe_reply_rejected_provenance_pending_reply_accepted", 1),
            ("probe_reply_rejected_provenance_pending_reply_failed", 0),
            ("probe_reply_rejected_provenance_paired_inbound_live", 0),
            ("probe_reply_rejected_provenance_paired_inbound_opened", 0),
            ("probe_reply_rejected_provenance_paired_inbound_failed", 0),
            ("probe_reply_rejected_provenance_paired_inbound_evicted", 0),
            ("probe_reply_rejected_provenance_unmatched", 0),
        ];
        for (name, expected) in probe_expected {
            assert_eq!(
                probe_fields.get(name),
                Some(&expected),
                "missing or wrong {name}"
            );
        }

        let provenance_none = RouterInboundDispatchReport {
            garlic_authenticated: false,
            garlic_rejection: Some(RouterGarlicRejection::SessionTag),
            garlic_rejection_form: None,
            garlic_rejection_provenance: None,
            payloads_dequeued: 0,
            streaming_packets_accepted: 0,
            streaming_rejected: 0,
            synack_observed: 0,
            synack_accepted: 0,
            datagrams_accepted: 0,
        };
        counters.note_garlic_dispatch_report(destination_prefix(0x42), &provenance_none);
        let unchanged = counters.snapshot();
        assert_eq!(
            unchanged.garlic.garlic_rejected_by_provenance,
            after.garlic.garlic_rejected_by_provenance
        );
        assert_eq!(
            unchanged.probe_reply.probe_reply_rejected_by_provenance,
            after.probe_reply.probe_reply_rejected_by_provenance
        );
        assert_eq!(unchanged.garlic.garlic_rejected_by_provenance.total(), 1);
        assert_eq!(unchanged.garlic.garlic_rejected_by_form.total(), 1);
        assert_eq!(
            unchanged.garlic.garlic_rejected_by_provenance.total(),
            unchanged.garlic.garlic_rejected_by_form.total()
        );
        assert_eq!(
            unchanged
                .garlic
                .garlic_rejected_by_class
                .count(GarlicRejectionClass::SessionTag),
            1
        );
        assert_eq!(
            unchanged
                .garlic
                .garlic_rejected_by_class
                .count(GarlicRejectionClass::EciesAuthentication),
            1
        );
        assert_eq!(unchanged.garlic.garlic_rejected_total(), 2);
        assert_eq!(
            classify_return_path_boundary(&unchanged, &gateway),
            ReturnPathBoundaryOutcome::InboundRejected(GarlicRejectionClass::EciesAuthentication)
        );
    }

    #[test]
    fn probe_reply_report_observed_synack_after_acceptance_proves() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        let baseline = accepted_valid_probe(&counters);
        counters.note_garlic_dispatch_report(prefix, &synack_only_report(1));
        assert!(counters.reply_wait_synack_new(&baseline));
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Proven);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            1
        );
        assert_eq!(snapshot.probe_reply.probe_reply_proven, 1);
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_other_destination_synack_ignored,
            0
        );
    }

    #[test]
    fn probe_reply_ignores_pre_delivery_report_synack() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        counters.note_garlic_dispatch_report(prefix, &synack_only_report(1));
        let baseline = accepted_valid_probe(&counters);
        assert!(!counters.reply_wait_synack_new(&baseline));
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            0
        );
        assert_eq!(snapshot.probe_reply.probe_reply_unproven_deadline, 1);
    }

    #[test]
    fn probe_reply_ignores_other_destination_report_synack() {
        let counters = ReturnPathBoundaryCounters::new();
        let other = destination_prefix(0x43);
        let baseline = accepted_valid_probe(&counters);
        counters.note_garlic_dispatch_report(other, &synack_only_report(1));
        assert!(!counters.reply_wait_synack_new(&baseline));
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            0
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_other_destination_synack_ignored,
            1
        );
        assert_eq!(snapshot.probe_reply.probe_reply_unproven_deadline, 1);
    }

    #[test]
    fn probe_reply_counts_stage_and_report_for_same_synack_once() {
        for report_first in [true, false] {
            let counters = ReturnPathBoundaryCounters::new();
            let prefix = destination_prefix(0x41);
            let baseline = accepted_valid_probe(&counters);
            if report_first {
                counters.note_garlic_dispatch_report(prefix, &synack_only_report(1));
                counters.note_destination_stage(prefix, TrialStage::SynAckSeen);
            } else {
                counters.note_destination_stage(prefix, TrialStage::SynAckSeen);
                counters.note_garlic_dispatch_report(prefix, &synack_only_report(1));
            }
            assert!(counters.reply_wait_synack_new(&baseline));
            counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Proven);
            let snapshot = counters.snapshot();
            assert_eq!(
                snapshot
                    .probe_reply
                    .probe_reply_same_destination_synack_seen,
                1
            );
            assert_eq!(
                snapshot
                    .probe_reply
                    .probe_reply_other_destination_synack_ignored,
                0
            );
            assert_eq!(snapshot.probe_reply.probe_reply_proven, 1);
        }
    }

    #[test]
    fn lease_expired_at_delivery_is_typed_and_terminal() {
        let counters = ReturnPathBoundaryCounters::new();
        counters.note_probe_delivery_accepted(true);
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.probe_reply.probe_reply_accepted_deliveries, 1);
        assert_eq!(snapshot.probe_reply.probe_reply_accepted_valid_lease, 0);
        assert_eq!(
            snapshot.probe_reply.probe_reply_lease_expired_at_delivery,
            1
        );
        assert_eq!(snapshot.probe_reply.terminal_total(), 1);
        assert_eq!(
            snapshot.probe_reply.terminal_total(),
            snapshot.probe_reply.accepted_total()
        );
        let gateway = snapshot_with_gateway_accepted();
        assert_eq!(
            classify_return_path_boundary(&snapshot, &gateway),
            ReturnPathBoundaryOutcome::LeaseExpiredAtDelivery
        );
    }

    #[test]
    fn bounded_reply_wait_refusal_keeps_terminal_sum_exact() {
        let counters = ReturnPathBoundaryCounters::new();
        for seed in 0..MAX_RETURN_PATH_DESTINATION_PREFIXES as u8 {
            counters.note_destination_stage(destination_prefix(seed), TrialStage::SynSent);
        }
        counters.note_probe_delivery_accepted(false);
        assert!(
            counters
                .begin_probe_reply_wait(destination_prefix(0x7f))
                .is_none()
        );
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.probe_reply.probe_reply_wait_refused, 1);
        assert_eq!(snapshot.probe_reply.probe_reply_wait_starts, 0);
        assert_eq!(snapshot.probe_reply.terminal_total(), 1);
        assert_eq!(
            snapshot.probe_reply.terminal_total(),
            snapshot.probe_reply.accepted_total()
        );
    }

    #[test]
    fn probe_reply_cancelled_is_a_terminal() {
        let counters = ReturnPathBoundaryCounters::new();
        let baseline = accepted_valid_probe(&counters);
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Cancelled);
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.probe_reply.probe_reply_cancelled, 1);
        assert_eq!(snapshot.probe_reply.probe_reply_proven, 0);
        assert_eq!(
            snapshot.probe_reply.terminal_total(),
            snapshot.probe_reply.accepted_total()
        );
    }

    #[test]
    fn every_echo_terminal_sums_to_the_attempts() {
        for counter in EchoCounter::TERMINALS {
            let counters = ReturnPathBoundaryCounters::new();
            counters.note_echo(EchoCounter::Attempt);
            counters.note_echo(counter);
            let snapshot = counters.snapshot();
            assert_eq!(
                snapshot.echo.terminal_total(),
                snapshot.echo.echo_attempts,
                "counter {counter:?} must be terminal exactly once"
            );
            assert_eq!(snapshot.echo.terminal_total(), 1);
        }
        let counters = ReturnPathBoundaryCounters::new();
        counters.note_echo(EchoCounter::Attempt);
        counters.note_echo(EchoCounter::DialRequested);
        counters.note_echo(EchoCounter::LinkEstablished);
        counters.note_echo(EchoCounter::DeliveryAccepted);
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.echo.terminal_total(), 0);
    }

    #[test]
    fn non_terminal_echo_counters_do_not_end_the_attempt() {
        let counters = ReturnPathBoundaryCounters::new();
        counters.note_echo(EchoCounter::Attempt);
        for counter in [
            EchoCounter::DialRequested,
            EchoCounter::LinkEstablished,
            EchoCounter::DeliveryAccepted,
            EchoCounter::LateDropped,
            EchoCounter::InboundMismatch,
        ] {
            counters.note_echo(counter);
            assert_eq!(
                counters.snapshot().echo.terminal_total(),
                0,
                "counter {counter:?}"
            );
        }
    }

    fn echo_received_snapshot() -> ReturnPathBoundarySnapshot {
        let counters = ReturnPathBoundaryCounters::new();
        counters.note_echo(EchoCounter::Attempt);
        counters.note_echo(EchoCounter::DialRequested);
        counters.note_echo(EchoCounter::LinkEstablished);
        counters.note_echo(EchoCounter::DeliveryAccepted);
        counters.note_echo(EchoCounter::InboundReceived);
        counters.snapshot()
    }

    fn accepted_deadline_snapshot() -> ReturnPathBoundarySnapshot {
        let counters = ReturnPathBoundaryCounters::new();
        let baseline = accepted_valid_probe(&counters);
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Deadline);
        counters.snapshot()
    }

    #[test]
    fn oracle_row_own_gateway_return_path_proven() {
        let snapshot = echo_received_snapshot();
        let gateway = gateway_snapshot_with_attempt();
        let outcome = classify_return_path_boundary(&snapshot, &gateway);
        assert_eq!(
            outcome,
            ReturnPathBoundaryOutcome::OwnGatewayReturnPathProven
        );
        assert_eq!(outcome.label(), "own-gateway-return-path-proven");
        assert!(outcome.is_positive());
    }

    #[test]
    fn oracle_row_own_obep_leg_observed() {
        let mut snapshot = echo_received_snapshot();
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        let baseline = accepted_valid_probe(&counters);
        counters.note_destination_stage(prefix, TrialStage::SynAckSeen);
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Proven);
        snapshot.probe_reply = counters.snapshot().probe_reply;
        let gateway = snapshot_with_gateway_accepted();
        let outcome = classify_return_path_boundary(&snapshot, &gateway);
        assert_eq!(outcome, ReturnPathBoundaryOutcome::OwnObepLegObserved);
        assert_eq!(outcome.label(), "own-obep-leg-observed");
        assert!(outcome.is_positive());
    }

    #[test]
    fn oracle_row_no_inbound_with_own_return_path_proven() {
        let mut snapshot = accepted_deadline_snapshot();
        snapshot.echo = echo_received_snapshot().echo;
        let gateway = snapshot_with_gateway_accepted();
        let outcome = classify_return_path_boundary(&snapshot, &gateway);
        assert_eq!(
            outcome,
            ReturnPathBoundaryOutcome::NoInboundWithOwnReturnPathProven
        );
        assert_eq!(outcome.label(), "no-inbound-with-own-return-path-proven");
        assert!(!outcome.is_positive());
    }

    #[test]
    fn oracle_row_inbound_rejected_with_typed_class() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        let baseline = accepted_valid_probe(&counters);
        let report = RouterInboundDispatchReport {
            garlic_authenticated: false,
            garlic_rejection: Some(RouterGarlicRejection::SessionTag),
            garlic_rejection_form: None,
            garlic_rejection_provenance: None,
            payloads_dequeued: 0,
            streaming_packets_accepted: 0,
            streaming_rejected: 0,
            synack_observed: 0,
            synack_accepted: 0,
            datagrams_accepted: 0,
        };
        counters.note_garlic_dispatch_report(prefix, &report);
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        let gateway = snapshot_with_gateway_accepted();
        let outcome = classify_return_path_boundary(&snapshot, &gateway);
        assert_eq!(
            outcome,
            ReturnPathBoundaryOutcome::InboundRejected(GarlicRejectionClass::SessionTag)
        );
        assert_eq!(outcome.label(), "inbound-rejected-session_tag");
    }

    #[test]
    fn oracle_row_no_inbound_return_path_unproven() {
        let snapshot = accepted_deadline_snapshot();
        let gateway = snapshot_with_gateway_accepted();
        let outcome = classify_return_path_boundary(&snapshot, &gateway);
        assert_eq!(
            outcome,
            ReturnPathBoundaryOutcome::NoInboundReturnPathUnproven
        );
        assert_eq!(outcome.label(), "no-inbound-return-path-unproven");
    }

    #[test]
    fn oracle_row_lease_expired_takes_precedence_over_all() {
        let mut snapshot = echo_received_snapshot();
        snapshot.probe_reply.probe_reply_accepted_deliveries = 1;
        snapshot.probe_reply.probe_reply_lease_expired_at_delivery = 1;
        snapshot
            .probe_reply
            .probe_reply_same_destination_synack_seen = 1;
        let gateway = snapshot_with_gateway_accepted();
        let outcome = classify_return_path_boundary(&snapshot, &gateway);
        assert_eq!(outcome, ReturnPathBoundaryOutcome::LeaseExpiredAtDelivery);
        assert_eq!(outcome.label(), "lease-expired-at-delivery");
    }

    #[test]
    fn oracle_row_probe_no_delivery_applies_plan_624_rows() {
        let counters = GatewayBoundaryCounters::new();
        let gateway = router_hash(0x61);
        assert!(counters.begin_attempt(&gateway));
        counters.note(
            &gateway,
            crate::gateway_boundary::GatewayBoundaryCounter::RouterInfoMissing,
        );
        let gateway_snapshot = counters.snapshot();
        let snapshot = ReturnPathBoundaryCounters::new().snapshot();
        let outcome = classify_return_path_boundary(&snapshot, &gateway_snapshot);
        assert_eq!(
            outcome,
            ReturnPathBoundaryOutcome::ProbeNoDelivery(GatewayBoundaryOutcome::NoNtcp2Link(
                GatewayBoundarySubReason::RouterInfoMissing
            ))
        );
        assert_eq!(outcome.label(), "no_ntcp2_link_router_info_missing");
    }

    #[test]
    fn oracle_row_own_gateway_control_unproven_with_trial_return() {
        let mut snapshot = accepted_deadline_snapshot();
        snapshot.garlic.synack_accepted = 1;
        let gateway = snapshot_with_gateway_accepted();
        let outcome = classify_return_path_boundary(&snapshot, &gateway);
        assert_eq!(
            outcome,
            ReturnPathBoundaryOutcome::OwnGatewayControlUnprovenWithTrialReturn
        );
        assert_eq!(
            outcome.label(),
            "own-gateway-control-unproven-with-trial-return"
        );
    }

    #[test]
    fn oracle_row_positive_without_echo_is_control_unproven() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        let baseline = accepted_valid_probe(&counters);
        counters.note_destination_stage(prefix, TrialStage::SynAckSeen);
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Proven);
        let snapshot = counters.snapshot();
        let gateway = snapshot_with_gateway_accepted();
        let outcome = classify_return_path_boundary(&snapshot, &gateway);
        assert_eq!(
            outcome,
            ReturnPathBoundaryOutcome::OwnGatewayControlUnprovenWithTrialReturn
        );
        assert!(!outcome.is_positive());
    }

    #[test]
    fn oracle_row_unresolved_without_attempt_delivery_or_echo() {
        let snapshot = ReturnPathBoundaryCounters::new().snapshot();
        let gateway = gateway_snapshot_with_attempt();
        let outcome = classify_return_path_boundary(&snapshot, &gateway);
        assert_eq!(outcome, ReturnPathBoundaryOutcome::Unresolved);
        assert_eq!(outcome.label(), "unresolved");
        assert!(!outcome.is_positive());
    }

    #[test]
    fn oracle_cancelled_wait_never_forces_no_inbound() {
        let counters = ReturnPathBoundaryCounters::new();
        let baseline = accepted_valid_probe(&counters);
        counters.finish_probe_reply_wait(&baseline, ProbeReplyTerminal::Cancelled);
        let snapshot = counters.snapshot();
        let gateway = snapshot_with_gateway_accepted();
        let outcome = classify_return_path_boundary(&snapshot, &gateway);
        assert_eq!(outcome, ReturnPathBoundaryOutcome::Unresolved);
    }

    #[test]
    fn probe_reply_overlapping_same_destination_waits_prove_once() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        counters.note_probe_delivery_accepted(false);
        let first = counters.begin_probe_reply_wait(prefix).expect("first wait");
        counters.note_probe_delivery_accepted(false);
        let second = counters
            .begin_probe_reply_wait(prefix)
            .expect("second wait");
        counters.note_destination_stage(prefix, TrialStage::SynAckSeen);
        assert!(counters.reply_wait_synack_new(&first));
        assert!(!counters.reply_wait_synack_new(&second));
        counters.finish_probe_reply_wait(&first, ProbeReplyTerminal::Proven);
        counters.finish_probe_reply_wait(&second, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            1
        );
        assert_eq!(snapshot.probe_reply.probe_reply_proven, 1);
        assert_eq!(snapshot.probe_reply.probe_reply_unproven_deadline, 1);
        assert_eq!(
            snapshot.probe_reply.terminal_total(),
            snapshot.probe_reply.accepted_total()
        );
    }

    #[test]
    fn probe_reply_pre_delivery_synack_counted_once() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        counters.note_destination_stage(prefix, TrialStage::SynAckSeen);
        counters.note_probe_delivery_accepted(false);
        let first = counters.begin_probe_reply_wait(prefix).expect("first wait");
        counters.finish_probe_reply_wait(&first, ProbeReplyTerminal::Deadline);
        counters.note_probe_delivery_accepted(false);
        let second = counters
            .begin_probe_reply_wait(prefix)
            .expect("second wait");
        counters.finish_probe_reply_wait(&second, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot.probe_reply.probe_reply_pre_delivery_synack_ignored,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            0
        );
        assert_eq!(
            snapshot.probe_reply.terminal_total(),
            snapshot.probe_reply.accepted_total()
        );
    }

    #[test]
    fn probe_reply_other_destination_counted_once_across_waits() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        let other = destination_prefix(0x43);
        counters.note_probe_delivery_accepted(false);
        let first = counters.begin_probe_reply_wait(prefix).expect("first wait");
        counters.note_probe_delivery_accepted(false);
        let second = counters
            .begin_probe_reply_wait(prefix)
            .expect("second wait");
        counters.note_destination_stage(other, TrialStage::SynAckSeen);
        assert!(!counters.reply_wait_synack_new(&first));
        assert!(!counters.reply_wait_synack_new(&second));
        counters.finish_probe_reply_wait(&first, ProbeReplyTerminal::Deadline);
        counters.finish_probe_reply_wait(&second, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_other_destination_synack_ignored,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            0
        );
        assert_eq!(
            snapshot.probe_reply.terminal_total(),
            snapshot.probe_reply.accepted_total()
        );
    }

    #[test]
    fn probe_reply_inbound_arrival_and_rejection_counted_once() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        counters.note_probe_delivery_accepted(false);
        let first = counters.begin_probe_reply_wait(prefix).expect("first wait");
        counters.note_probe_delivery_accepted(false);
        let second = counters
            .begin_probe_reply_wait(prefix)
            .expect("second wait");
        let report = RouterInboundDispatchReport {
            garlic_authenticated: false,
            garlic_rejection: Some(RouterGarlicRejection::EciesAuthentication),
            garlic_rejection_form: None,
            garlic_rejection_provenance: None,
            payloads_dequeued: 0,
            streaming_packets_accepted: 0,
            streaming_rejected: 0,
            synack_observed: 0,
            synack_accepted: 0,
            datagrams_accepted: 0,
        };
        counters.note_garlic_dispatch_report(prefix, &report);
        counters.finish_probe_reply_wait(&first, ProbeReplyTerminal::Deadline);
        counters.finish_probe_reply_wait(&second, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_inbound_arrivals,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_inbound_rejected,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_rejected_by_class
                .count(GarlicRejectionClass::EciesAuthentication),
            1
        );
    }

    #[test]
    fn probe_reply_matches_only_probe_stream_id() {
        let prefix = destination_prefix(0x41);
        let gateway = snapshot_with_gateway_accepted();

        let counters = ReturnPathBoundaryCounters::new();
        counters.note_probe_delivery_accepted(false);
        let wait = counters
            .begin_probe_reply_wait_with_probe(prefix, Some(7))
            .expect("probe wait");
        counters.note_garlic_dispatch_report_with_originator_ids(
            prefix,
            &synack_only_report(1),
            &[7],
        );
        assert!(counters.reply_wait_synack_new(&wait));
        counters.finish_probe_reply_wait(&wait, ProbeReplyTerminal::Proven);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_matched,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_other_stream,
            0
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_unidentified,
            0
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            1
        );
        assert_eq!(snapshot.probe_reply.probe_reply_proven, 1);
        assert_eq!(
            classify_return_path_boundary(&snapshot, &gateway),
            ReturnPathBoundaryOutcome::OwnGatewayControlUnprovenWithTrialReturn
        );

        let counters = ReturnPathBoundaryCounters::new();
        counters.note_probe_delivery_accepted(false);
        let wait = counters
            .begin_probe_reply_wait_with_probe(prefix, Some(7))
            .expect("probe wait");
        counters.note_garlic_dispatch_report_with_originator_ids(
            prefix,
            &synack_only_report(1),
            &[9],
        );
        assert!(!counters.reply_wait_synack_new(&wait));
        counters.finish_probe_reply_wait(&wait, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_other_stream,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_matched,
            0
        );
        assert_eq!(snapshot.probe_reply.probe_reply_unproven_deadline, 1);
        assert_eq!(
            classify_return_path_boundary(&snapshot, &gateway),
            ReturnPathBoundaryOutcome::Unresolved
        );

        let counters = ReturnPathBoundaryCounters::new();
        counters.note_probe_delivery_accepted(false);
        let wait = counters
            .begin_probe_reply_wait_with_probe(prefix, Some(7))
            .expect("probe wait");
        counters.note_garlic_dispatch_report(prefix, &synack_only_report(1));
        assert!(!counters.reply_wait_synack_new(&wait));
        counters.finish_probe_reply_wait(&wait, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_unidentified,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_matched,
            0
        );
        assert_eq!(
            classify_return_path_boundary(&snapshot, &gateway),
            ReturnPathBoundaryOutcome::Unresolved
        );

        let counters = ReturnPathBoundaryCounters::new();
        counters.note_probe_delivery_accepted(false);
        let wait = counters
            .begin_probe_reply_wait_with_probe(prefix, Some(7))
            .expect("probe wait");
        counters.note_garlic_dispatch_report_with_originator_ids(
            prefix,
            &synack_only_report(1),
            &[7],
        );
        counters.note_garlic_dispatch_report_with_originator_ids(
            prefix,
            &synack_only_report(1),
            &[9],
        );
        counters.note_garlic_dispatch_report(prefix, &synack_only_report(1));
        assert!(counters.reply_wait_synack_new(&wait));
        counters.finish_probe_reply_wait(&wait, ProbeReplyTerminal::Proven);
        let snapshot = counters.snapshot();
        let matched = snapshot
            .probe_reply
            .probe_reply_same_destination_synack_matched;
        let other = snapshot
            .probe_reply
            .probe_reply_same_destination_synack_other_stream;
        let unidentified = snapshot
            .probe_reply
            .probe_reply_same_destination_synack_unidentified;
        let seen = snapshot
            .probe_reply
            .probe_reply_same_destination_synack_seen;
        assert_eq!((matched, other, unidentified, seen), (1, 1, 1, 3));
        assert_eq!(matched + other + unidentified, seen);

        let mut snapshot = echo_received_snapshot();
        snapshot.probe_reply = counters.snapshot().probe_reply;
        assert_eq!(
            classify_return_path_boundary(&snapshot, &gateway),
            ReturnPathBoundaryOutcome::OwnObepLegObserved
        );
        let counters = ReturnPathBoundaryCounters::new();
        counters.note_probe_delivery_accepted(false);
        let wait = counters
            .begin_probe_reply_wait_with_probe(prefix, Some(7))
            .expect("probe wait");
        counters.note_garlic_dispatch_report_with_originator_ids(
            prefix,
            &synack_only_report(1),
            &[9],
        );
        counters.finish_probe_reply_wait(&wait, ProbeReplyTerminal::Deadline);
        let mut snapshot = echo_received_snapshot();
        snapshot.probe_reply = counters.snapshot().probe_reply;
        assert_eq!(
            classify_return_path_boundary(&snapshot, &gateway),
            ReturnPathBoundaryOutcome::OwnGatewayReturnPathProven
        );
    }

    #[test]
    fn probe_reply_stage_and_report_pair_with_originator_id_upgrade() {
        let prefix = destination_prefix(0x41);

        let counters = ReturnPathBoundaryCounters::new();
        counters.note_probe_delivery_accepted(false);
        let wait = counters
            .begin_probe_reply_wait_with_probe(prefix, Some(7))
            .expect("probe wait");
        counters.note_garlic_dispatch_report_with_originator_ids(
            prefix,
            &synack_only_report(1),
            &[7],
        );
        counters.note_destination_stage(prefix, TrialStage::SynAckSeen);
        assert!(counters.reply_wait_synack_new(&wait));
        counters.finish_probe_reply_wait(&wait, ProbeReplyTerminal::Proven);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_matched,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_unidentified,
            0
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            1
        );

        let counters = ReturnPathBoundaryCounters::new();
        counters.note_probe_delivery_accepted(false);
        let wait = counters
            .begin_probe_reply_wait_with_probe(prefix, Some(7))
            .expect("probe wait");
        counters.note_destination_stage(prefix, TrialStage::SynAckSeen);
        assert!(!counters.reply_wait_synack_new(&wait));
        counters.note_garlic_dispatch_report_with_originator_ids(
            prefix,
            &synack_only_report(1),
            &[7],
        );
        assert!(counters.reply_wait_synack_new(&wait));
        counters.finish_probe_reply_wait(&wait, ProbeReplyTerminal::Proven);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_matched,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_unidentified,
            0
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            1
        );
        assert_eq!(snapshot.probe_reply.probe_reply_proven, 1);

        let counters = ReturnPathBoundaryCounters::new();
        counters.note_probe_delivery_accepted(false);
        let wait = counters
            .begin_probe_reply_wait_with_probe(prefix, Some(7))
            .expect("probe wait");
        counters.note_destination_stage(prefix, TrialStage::SynAckSeen);
        counters.note_garlic_dispatch_report_with_originator_ids(
            prefix,
            &synack_only_report(1),
            &[9],
        );
        assert!(!counters.reply_wait_synack_new(&wait));
        counters.finish_probe_reply_wait(&wait, ProbeReplyTerminal::Deadline);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_other_stream,
            1
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_unidentified,
            0
        );
        assert_eq!(
            snapshot
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            1
        );
        assert_eq!(snapshot.probe_reply.probe_reply_unproven_deadline, 1);
    }

    #[test]
    fn probe_reply_wait_registry_capacity_refuses_extra_wait() {
        let counters = ReturnPathBoundaryCounters::new();
        let prefix = destination_prefix(0x41);
        let mut waits = Vec::new();
        for _ in 0..MAX_PROBE_REPLY_WAITS {
            counters.note_probe_delivery_accepted(false);
            waits.push(
                counters
                    .begin_probe_reply_wait_with_probe(prefix, Some(7))
                    .expect("wait within capacity"),
            );
        }
        counters.note_probe_delivery_accepted(false);
        assert!(
            counters
                .begin_probe_reply_wait_with_probe(prefix, Some(7))
                .is_none()
        );
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.probe_reply.probe_reply_wait_refused, 1);
        assert_eq!(
            snapshot.probe_reply.probe_reply_wait_starts,
            u64::try_from(MAX_PROBE_REPLY_WAITS).expect("bound fits")
        );
        for wait in &waits {
            counters.finish_probe_reply_wait(wait, ProbeReplyTerminal::Deadline);
        }
        let snapshot = counters.snapshot();
        assert_eq!(snapshot.probe_reply.probe_reply_unproven_deadline, 8);
        assert_eq!(snapshot.probe_reply.terminal_total(), 9);
        assert_eq!(
            snapshot.probe_reply.terminal_total(),
            snapshot.probe_reply.accepted_total()
        );
    }

    #[test]
    fn probe_reply_writer_outcome_is_counted_once() {
        for (outcome, accepted, refused, unobserved) in [
            (Some(true), 1, 0, 0),
            (Some(false), 0, 1, 0),
            (None, 0, 0, 1),
        ] {
            let counters = ReturnPathBoundaryCounters::new();
            counters.note_probe_reply_writer(outcome);
            let snapshot = counters.snapshot();
            assert_eq!(snapshot.probe_reply.probe_reply_writer_accepted, accepted);
            assert_eq!(snapshot.probe_reply.probe_reply_writer_refused, refused);
            assert_eq!(
                snapshot.probe_reply.probe_reply_writer_unobserved,
                unobserved
            );
        }
        let counters = ReturnPathBoundaryCounters::new();
        counters.note_probe_reply_writer(Some(true));
        counters.note_probe_reply_writer(Some(false));
        counters.note_probe_reply_writer(None);
        let snapshot = counters.snapshot();
        assert_eq!(
            snapshot.probe_reply.probe_reply_writer_accepted
                + snapshot.probe_reply.probe_reply_writer_refused
                + snapshot.probe_reply.probe_reply_writer_unobserved,
            3
        );
    }
}
