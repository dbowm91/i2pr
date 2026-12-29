//! Transit owner and LOCAL consumer install for the SSU2 service.
//!
//! The owner is constructed only when the operator opted in and the
//! validated peer set admits participation. A refusal leaves the router
//! running without an owner: it never falls back to something that
//! implies participation.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rand_chacha::ChaCha8Rng;

use crate::transit_owner::TransitLiveOwner;

/// Inputs the SSU2 service already owns when it installs transit.
pub(crate) struct Ssu2TransitInputs<'a> {
    pub transit: crate::config::TransitConfig,
    pub bandwidth: crate::config::BandwidthConfig,
    pub governor: Option<&'a i2pr_runtime::BandwidthGovernor>,
    pub delivery: Option<crate::router_i2np::RouterDeliveryService>,
    pub cancellation: Option<i2pr_runtime::CancellationToken>,
    pub identity: Option<&'a i2pr_crypto::RouterIdentityBundle>,
    pub admit_new_sessions: Option<Arc<AtomicBool>>,
    pub bootstrap: &'a Option<Arc<std::sync::Mutex<crate::bootstrap::Bootstrap>>>,
    pub inspection: &'a crate::i2pcontrol_inspection::InspectionHandles,
}

/// The peer index and the installed owner.
///
/// `owner` is `None` when participation was not requested or was refused.
/// `peers` starts empty; the service loop fills it from the live sessions.
pub(crate) struct Ssu2TransitSetup {
    pub peers: BTreeSet<i2pr_proto::Hash>,
    pub owner: Option<TransitLiveOwner<ChaCha8Rng>>,
}

/// Installs the transit owner and its LOCAL consumer.
///
/// Construction failure is not fatal. The router keeps running, and a
/// router that installed no owner keeps the `Disabled` posture the
/// composition root already published.
pub(crate) fn install_ssu2_transit(inputs: Ssu2TransitInputs<'_>) -> Ssu2TransitSetup {
    let Ssu2TransitInputs {
        transit,
        bandwidth,
        governor,
        delivery,
        cancellation,
        identity,
        admit_new_sessions,
        bootstrap,
        inspection,
    } = inputs;

    // The router hashes the transit owner holds an
    // index entry for. The set is bounded by the live
    // session set and by the transit peer index's own
    // capacity.
    let peers: BTreeSet<i2pr_proto::Hash> = BTreeSet::new();
    // The transit data-plane owner.
    //
    // Every input is derived by the composition from the
    // normalized configuration, the router identity bundle,
    // and the transport seams this service already owns. The
    // owner is constructed **only** when the operator opted
    // in; the default product constructs nothing at all.
    //
    // A construction failure leaves the router running
    // **without** an owner: it never falls back to
    // something that implies participation.
    // Install the bounded read-only validated-target resolver
    // supplied by the composition root's existing `Bootstrap`
    // `RouterInfoStore` only when participation is requested and
    // both the delivery seam and the bootstrap handle exist.
    if transit.participation
        && let (Some(delivery), Some(handle)) = (delivery.as_ref(), bootstrap.as_ref())
    {
        let resolver = Arc::new(
            crate::transit_composition::BootstrapValidatedTargetResolver::new(Arc::clone(handle)),
        );
        if !delivery.install_validated_target_resolver(resolver) {
            tracing::warn!(
                "the transit validated-target resolver was not installed; pending delivery stays disabled"
            );
        }
    }
    let transit_inputs = crate::transit_composition::TransitCompositionInputs {
        transit,
        bandwidth,
        governor,
        delivery,
        cancellation,
        identity,
        admit_new_sessions,
    };
    // Transit participation is a **claim** about
    // this router's place in the network, so it is admitted
    // only when the validated peer set is non-empty. The
    // refusal is typed, counted in the log, and not fatal:
    // the router keeps running and keeps every listener it
    // was configured to bind.
    let transit_participation = bootstrap
        .as_ref()
        .and_then(|handle| {
            handle
                .lock()
                .ok()
                .map(|bootstrap| bootstrap.participation())
        })
        .unwrap_or(crate::bootstrap::ParticipationPosture::Refused(
            crate::bootstrap::ParticipationRefused::NoPeerSet,
        ));
    let mut transit_owner: Option<TransitLiveOwner<ChaCha8Rng>> = if transit.participation
        && transit_participation.refusal().is_some()
    {
        let reason = transit_participation
            .refusal()
            .map(crate::bootstrap::ParticipationRefused::label)
            .unwrap_or("no-peer-set");
        tracing::warn!(
            participation = "refused",
            reason,
            validated_peers = transit_participation.validated_peers(),
            "transit participation was requested but the validated peer set is empty; the router keeps running without transit"
        );
        None
    } else {
        match crate::transit_composition::build_transit_owner(&transit_inputs) {
            Ok(owner) => owner,
            Err(error) => {
                tracing::warn!(
                    reason = %error,
                    "the transit data-plane owner was not installed; the router \
                     keeps running without transit participation"
                );
                None
            }
        }
    };
    // The LOCAL consumer for an OBEP delivery
    // action.
    //
    // A LOCAL action is produced by any peer that reaches
    // this router's OBEP, so the consumer is installed on the
    // owner that already exists: no listener, no socket and
    // no task are added, and the delivery runs on the pump
    // that produced the action. Without it every LOCAL action
    // fell through to `TransitLiveError::NoLocalConsumer`,
    // which is one opaque refusal with no counter and no
    // statement about why.
    //
    // What it can deliver is bounded by what this
    // composition owns: a `DatabaseStore` carrying a
    // `RouterInfo` goes into the router's **own** validated
    // store. A destination-addressed delivery has no
    // router-owned dispatcher here, so it is a distinct
    // counted refusal, not a silent drop and not a fake
    // delivery.
    if let Some(owner) = transit_owner.as_mut()
        && let Some(handle) = bootstrap.as_ref()
    {
        let counters = Arc::new(crate::transit_local::LocalConsumerCounters::default());
        let mut consumer = crate::transit_local::TransitLocalConsumer::new(
            Arc::clone(handle),
            Arc::clone(&counters),
        );
        owner.install_local_sink(move |action| consumer.deliver(action));
        inspection.publish_transit_local_counters(Arc::clone(&counters));
    }
    // The participation posture is published only
    // when the owner exists, and it carries the **service's
    // own** volume handle. A router that installed no owner
    // keeps the `Disabled` posture the composition root
    // published: the Disabled posture owns no counters, so
    // the selectors report zeros because there is nothing to
    // read, not because a zero was substituted.
    if let Some(counters) = transit_owner
        .as_mut()
        .and_then(|owner| owner.volume_counters())
    {
        inspection.publish_transit_participation(
            crate::transit_volume::TransitParticipation::Enabled(counters),
        );
    }
    Ssu2TransitSetup {
        peers,
        owner: transit_owner,
    }
}
