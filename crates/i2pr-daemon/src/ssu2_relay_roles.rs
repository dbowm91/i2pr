//! SSU2 relay role setup for the daemon service.
//!
//! Constructs the introducer, requester, and target owners when the
//! operator opted in, and spawns the relay establishment task under the
//! service's child scope. The service loop keeps the owners and drives
//! them on its existing tick.

#![forbid(unsafe_code)]

use std::sync::Arc;

use rand_core::SeedableRng;

use crate::ssu2_supervision::NormalSsu2Owner;

/// Introducer owner, the NetDB signer resolver, and the carriage that
/// puts a produced block on the session it is for.
pub(crate) type IntroducerRole = (
    crate::ssu2_introducer::Ssu2IntroducerService,
    crate::ssu2_introducer::NetDbSignerResolver,
    crate::ssu2_relay_drain::RuntimeRelayCarriage,
);

/// The relay owners the service loop drives.
///
/// Each owner is `None` unless the operator opted into that role. The
/// establishment sender always exists; the task that receives from it is
/// spawned only with the requester role.
pub(crate) struct Ssu2RelayRoles {
    pub introducer: Option<IntroducerRole>,
    pub requester_signers: Option<crate::ssu2_introducer::NetDbSignerResolver>,
    pub requester_rng: Option<rand_chacha::ChaCha8Rng>,
    pub requester: Option<crate::relay_requester::RelayRequesterOwner>,
    pub target: Option<crate::relay_target::RelayTargetOwner>,
    pub establishment_tx: tokio::sync::mpsc::Sender<crate::relay_requester::RelayEstablishment>,
}

/// Inputs copied into the role owners and the establishment task.
pub(crate) struct Ssu2RelayRoleInputs<'a> {
    pub ssu2_config: &'a crate::config::Ssu2Config,
    pub bootstrap: &'a Option<Arc<std::sync::Mutex<crate::bootstrap::Bootstrap>>>,
    pub owner: NormalSsu2Owner,
    pub bundle: &'a Arc<i2pr_crypto::RouterIdentityBundle>,
    pub local_router_hash: [u8; 32],
    pub inspection: &'a crate::i2pcontrol_inspection::InspectionHandles,
    pub children: &'a i2pr_runtime::ChildScope,
    pub live_bootstrap: Option<Arc<std::sync::Mutex<crate::bootstrap::Bootstrap>>>,
    pub relay_sessions: Option<crate::relay_session_peer::RelaySessionPeerHandle>,
}

/// Builds the opted-in relay roles and spawns the establishment task.
///
/// A missing validated store for the introducer role, or a child-scope
/// spawn that cannot start, shuts the SSU2 owner down and fails the
/// service. A role whose switch is off is not constructed.
pub(crate) async fn install_ssu2_relay_roles(
    inputs: Ssu2RelayRoleInputs<'_>,
) -> Result<(NormalSsu2Owner, Ssu2RelayRoles), i2pr_runtime::ServiceResult> {
    let Ssu2RelayRoleInputs {
        ssu2_config,
        bootstrap,
        owner,
        bundle,
        local_router_hash,
        inspection,
        children,
        live_bootstrap,
        relay_sessions,
    } = inputs;

    // The SSU2 introducer (Bob) role owner.
    //
    // The role is constructed only when the operator opted
    // in with `ssu2.introducer_service`; the key is default
    // off, so an ordinary deployment constructs no role
    // owner and drains nothing.
    //
    // The resolver answers a requester's signing key only
    // from the NetDB's validated store. A peer this NetDB
    // does not hold yields `None`, and the role owner then
    // refuses the block rather than guessing.
    let introducer = if ssu2_config.introducer_service {
        let Some(bootstrap) = bootstrap.as_ref() else {
            owner.shutdown().await;
            let detail = i2pr_core::HealthDetail::new(
                "validated bootstrap store unavailable for the SSU2 introducer role",
            )
            .ok();
            return Err(i2pr_runtime::ServiceResult::Failed(
                i2pr_runtime::ServiceFailure::new(
                    i2pr_runtime::ServiceFailureCategory::InvalidState,
                    detail,
                ),
            ));
        };
        let signers = crate::ssu2_introducer::NetDbSignerResolver::new(Arc::clone(bootstrap));
        let owner_handle = crate::ssu2_introducer::Ssu2IntroducerService::new(
            crate::ssu2_introducer::Ssu2IntroducerConfig {
                enabled: true,
                ..Default::default()
            },
            owner.handle().service().clone(),
            local_router_hash,
        );
        // The carriage puts the role owner's
        // produced block on the session with the peer it is
        // for. It holds the same runtime — the one that owns
        // the live sessions — so the block reaches the wire
        // through the runtime's own bounded control queue.
        let carriage =
            crate::ssu2_relay_drain::RuntimeRelayCarriage::new(owner.handle().service().clone());
        Some((owner_handle, signers, carriage))
    } else {
        None
    };
    // The SSU2 requester (Alice) role owner.
    //
    // The role is constructed only when the operator opted
    // in with `ssu2.relay_requester`; the key is default
    // off, so an ordinary deployment constructs no role
    // owner, sends no relay request and drains nothing.
    //
    // The resolver answers the **target's** signing key
    // only from the NetDB's validated store, exactly as
    // the introducer's resolver does. A target this
    // NetDB does not hold yields `None`, and the owner
    // refuses the event rather than guessing.
    let requester_signers = bootstrap
        .as_ref()
        .map(|bootstrap| crate::ssu2_introducer::NetDbSignerResolver::new(Arc::clone(bootstrap)));
    let mut requester_rng = if ssu2_config.relay_requester {
        rand_chacha::ChaCha8Rng::try_from_os_rng().ok()
    } else {
        None
    };
    let requester = match (
        ssu2_config.relay_requester,
        requester_signers.as_ref(),
        requester_rng.as_mut(),
    ) {
        (true, Some(_), Some(rng)) => {
            let signer = std::sync::Arc::new(crate::relay_requester::LocalIdentitySigner::new(
                Arc::clone(bundle),
            ));
            let _ = rng;
            Some(crate::relay_requester::RelayRequesterOwner::new(
                true,
                owner.handle().service().clone(),
                signer,
            ))
        }
        _ => None,
    };
    // The SSU2 target (Charlie) role owner.
    //
    // The role is constructed only when the operator opted
    // in with `ssu2.relay_target`; the key is default
    // off, so an ordinary deployment constructs no role
    // owner, answers no introduction and stages no hole
    // punch.
    //
    // The role needs no randomness of its own.
    // The accept's establishment token is issued by the
    // runtime's responder table, and the runtime owns both
    // the table and the entropy.
    let target = if ssu2_config.relay_target {
        // The router's **own** identity key signs the
        // accept, so the target owner and the
        // requester owner share one signer and one
        // implementation of the router's signing.
        let signer = std::sync::Arc::new(crate::relay_requester::LocalIdentitySigner::new(
            Arc::clone(bundle),
        ));
        Some(crate::relay_target::RelayTargetOwner::new(
            true,
            owner.handle().service().clone(),
            signer,
        ))
    } else {
        None
    };
    // The relay establishment's handoff.
    //
    // The requester owner publishes one establishment per
    // completed exchange and the establishment's task takes
    // them. The handoff is bounded, and a handoff that is
    // full returns the material to the owner rather than
    // dropping it.
    //
    // The task is spawned only when the requester role is
    // on: the establishment is part of that role, and a
    // router that has not asked to reach a peer through a
    // relay dials nothing.
    let (establishment_tx, establishment_rx) =
        tokio::sync::mpsc::channel(crate::relay_establishment::RELAY_ESTABLISHMENT_QUEUE);
    if ssu2_config.relay_requester {
        let establishment_counters: Arc<crate::relay_establishment::RelayEstablishmentCounterCell> =
            Arc::new(std::sync::Mutex::new(
                crate::relay_establishment::RelayEstablishmentCounters::default(),
            ));
        inspection.publish_relay_establishment_counters(Arc::clone(&establishment_counters));
        // The local observation table is published
        // so the running router's relayed-peer posture is
        // observable. The seam reads the counts only.
        if let Some(handle) = relay_sessions.as_ref() {
            inspection.publish_relay_session_peers(Arc::clone(handle));
        }
        let establishment_task = crate::relay_establishment_task::RelayEstablishmentTask {
            owner: crate::relay_establishment::RelayEstablishmentOwner::new(true),
            service: owner.handle().service().clone(),
            bootstrap: live_bootstrap.clone(),
            qualification_profile: ssu2_config.qualification_profile,
            public_dial: ssu2_config.public_dial,
            dial_timeout: crate::service_product::ServiceProductOptions::default().dial_timeout,
            receiver: establishment_rx,
            counters_cell: establishment_counters,
            relay_sessions: relay_sessions.clone(),
        };
        if children
            .spawn(move |cancellation| async move {
                crate::relay_establishment_task::run_relay_establishment_task(
                    establishment_task,
                    cancellation,
                )
                .await
            })
            .is_err()
        {
            owner.shutdown().await;
            let detail =
                i2pr_core::HealthDetail::new("the relay establishment task could not be spawned")
                    .ok();
            return Err(i2pr_runtime::ServiceResult::Failed(
                i2pr_runtime::ServiceFailure::new(
                    i2pr_runtime::ServiceFailureCategory::Internal,
                    detail,
                ),
            ));
        }
    }

    Ok((
        owner,
        Ssu2RelayRoles {
            introducer,
            requester_signers,
            requester_rng,
            requester,
            target,
            establishment_tx,
        },
    ))
}
