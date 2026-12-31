//! The outbound peer-session pool's **own** task.
//!
//! ## Why the pool has a task
//!
//! A session establishment is an **await**. The router's own
//! publication has its own task for exactly this reason, and the same rule
//! applies here: the daemon's `select!` loop must never block on a
//! handshake, and a blocked loop would stall the inbound drain, the relay
//! drain and every other service arm it carries.
//!
//! Neither pinned reference blocks its transport's loop on a handshake:
//! i2pd 2.61.0 posts the send and ignores the returned future
//! (`libi2pd/Transports.cpp:483-496`) and Java I2P 2.13.0 runs the
//! publication as a **job on its own pool** (`PublishLocalRouterInfoJob`,
//! `JobQueue.java:163`).
//!
//! The task owns the pool owner, the narrow transport capability, the
//! bootstrap's store, the local router hash, the dial timeout and the
//! counter cell. The daemon's `select!` loop holds **none** of it, and the
//! pool's task never blocks it.
//!
//! ## The lock order
//!
//! The bootstrap's lock is taken to read the population and is **released**
//! before any dial. The dial is awaited with **no** lock held, so a slow
//! handshake can never hold the router's NetDB.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use i2pr_netdb::RouterHash;

use crate::peer_pool::{PeerPoolDialOutcome, PeerPoolOwner};

/// The pool's task.
///
/// The task is spawned under the service's own child scope, so it is
/// owned, cancelled and joined with the service: there is no ownerless
/// task and no detached one.
pub struct PeerPoolTask {
    /// The pool owner.
    pub owner: PeerPoolOwner,
    /// The narrow transport capability the pool dials through.
    pub handle: crate::router_i2np::Ssu2PublicationHandle,
    /// The live bootstrap store the pool reads its population from.
    pub bootstrap: Option<Arc<StdMutex<crate::bootstrap::Bootstrap>>>,
    /// The router's own hash, excluded from the population.
    pub local_hash: Option<RouterHash>,
    /// The bounded dial timeout.
    pub dial_timeout: Duration,
    /// The qualification profile the dial target is built under.
    pub qualification_profile: crate::config::Ssu2QualificationProfile,
    /// Whether the operator authorized public SSU2 dials.
    pub public_dial: bool,
    /// NTCP2 lookup-registration ceiling shared with the authenticated link owner.
    pub ntcp2_lookup_capacity: usize,
    /// Whether the process enabled NTCP2. With NTCP2 off, participant I2NP
    /// uses the established SSU2 session rather than waiting for an NTCP2 dial.
    pub ntcp2_enabled: bool,
    /// The live counter cell the composition publishes into the
    /// inspection plane.
    pub counters_cell: Arc<crate::i2pcontrol_inspection::PeerPoolCounterCell>,
    /// Cleared when the router is shutting down. A cleared flag skips new
    /// dials so the sessions already open can close.
    pub admit_new_sessions: Arc<AtomicBool>,
}

/// Publishes the owner's counters into the shared cell.
///
/// The cell holds counts only. It names no peer, no address and no key.
fn publish_counters(
    owner: &PeerPoolOwner,
    cell: &Arc<crate::i2pcontrol_inspection::PeerPoolCounterCell>,
) {
    if let Ok(mut guard) = cell.lock() {
        *guard = *owner.counters();
    }
}

enum PlannedDial {
    Absent,
    Stop,
    Outcome(PeerPoolDialOutcome),
}

async fn drive_planned_dials<F>(
    owner: &mut PeerPoolOwner,
    planned: Vec<RouterHash>,
    admission: &AtomicBool,
    cancellation: &i2pr_runtime::CancellationToken,
    mut dial: impl FnMut(RouterHash) -> F,
    mut lookup: impl FnMut(RouterHash),
) where
    F: std::future::Future<Output = PlannedDial>,
{
    for peer in planned {
        if cancellation.is_cancelled() || !admission.load(Ordering::Acquire) {
            owner.record_dial_outcome(&peer, PeerPoolDialOutcome::Cancelled);
            continue;
        }
        match dial(peer).await {
            PlannedDial::Absent => owner.record_peer_absent(&peer),
            PlannedDial::Stop => break,
            PlannedDial::Outcome(outcome) => {
                if outcome == PeerPoolDialOutcome::Established
                    && admission.load(Ordering::Acquire)
                    && !cancellation.is_cancelled()
                {
                    lookup(peer);
                }
                tracing::info!(outcome = ?outcome, "ssu2 peer pool dial outcome");
                owner.record_dial_outcome(&peer, outcome);
            }
        }
    }
}

/// Runs the pool's task until the cancellation arrives.
///
/// The task's period is the pool's own cadence. Every outcome is counted
/// by reason, and a refusal never stops the router.
pub async fn run_peer_pool_task(
    task: PeerPoolTask,
    cancellation: i2pr_runtime::CancellationToken,
) -> Result<(), i2pr_runtime::ChildTaskFailure> {
    let PeerPoolTask {
        mut owner,
        handle,
        bootstrap,
        local_hash,
        dial_timeout,
        qualification_profile,
        public_dial,
        ntcp2_lookup_capacity,
        ntcp2_enabled,
        counters_cell,
        admit_new_sessions,
    } = task;
    let mut tick = tokio::time::interval(Duration::from_millis(crate::peer_pool::POOL_PERIOD_MS));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = cancellation.cancelled() => break,
            _ = tick.tick() => {
                if !admit_new_sessions.load(Ordering::Acquire) {
                    tracing::info!(
                        "ssu2 peer pool is not opening sessions during graceful shutdown"
                    );
                    continue;
                }
                let Some(bootstrap) = bootstrap.as_ref() else {
                    break;
                };
                let Some(local_hash) = local_hash else {
                    break;
                };
                // The population is read under the bootstrap's lock and the
                // lock is **released** before any dial: the dial is awaited
                // with no lock held, so a slow handshake can never hold the
                // router's NetDB.
                let planned = {
                    let Ok(guard) = bootstrap.lock() else {
                        break;
                    };
                    let established = handle.service().active_peer_hashes();
                    let planned = owner.plan(guard.store(), &local_hash, &established);
                    // Diagnostic: the pool's own counters, so an empty
                    // population can never be mistaken for a silent exit.
                    tracing::info!(
                        planned = planned.len(),
                        examined = owner.counters().candidates_examined,
                        refused = owner.counters().candidates_refused,
                        skipped_no_ssu2 = owner.counters().skipped_no_ssu2,
                        population_reads = owner.counters().population_reads,
                        dials_started = owner.counters().dials_started,
                        "ssu2 peer pool tick"
                    );
                    planned
                };
                let handle = &handle;
                let cancellation = &cancellation;
                let admit_new_sessions = &admit_new_sessions;
                drive_planned_dials(
                    &mut owner,
                    planned,
                    admit_new_sessions,
                    cancellation,
                    |peer| async move {
                        let record = {
                            let Ok(guard) = bootstrap.lock() else {
                                return PlannedDial::Stop;
                            };
                            guard.store().get(&peer).cloned()
                        };
                        let Some(record) = record else {
                            return PlannedDial::Absent;
                        };
                        if !admit_new_sessions.load(Ordering::Acquire)
                            || cancellation.is_cancelled()
                        {
                            return PlannedDial::Outcome(PeerPoolDialOutcome::Cancelled);
                        }
                        let outcome = match crate::service_product::ensure_peer_session_for_record(
                            &record,
                            handle,
                            *peer.as_hash(),
                            crate::service_product::DestinationDialPurpose::PeerPoolMaintenance,
                            dial_timeout,
                            qualification_profile,
                            public_dial,
                            cancellation,
                        )
                        .await
                        {
                            Ok(()) => PeerPoolDialOutcome::Established,
                            Err(error) => {
                                if cancellation.is_cancelled() {
                                    PeerPoolDialOutcome::Cancelled
                                } else if matches!(
                                    error,
                                    crate::service_product::ServiceProductError::ControlledProfile(_)
                                ) {
                                    PeerPoolDialOutcome::Refused
                                } else {
                                    PeerPoolDialOutcome::Failed
                                }
                            }
                        };
                        PlannedDial::Outcome(outcome)
                    },
                    |peer| {
                        if public_dial {
                            crate::router_i2np::hand_participant_lookup(
                                handle.delivery(),
                                bootstrap,
                                local_hash,
                                peer,
                                public_dial,
                                ntcp2_lookup_capacity,
                                ntcp2_enabled,
                            );
                        }
                    },
                )
                .await;
                publish_counters(&owner, &counters_cell);
            }
        }
    }
    publish_counters(&owner, &counters_cell);
    Ok(())
}

/// Spawns the pool's task when the operator opted in.
///
/// The pool is default-off. A router that has not asked for it spawns
/// no task and generates no handshake traffic. The task is spawned under
/// the service's own child scope, so it is owned, cancelled and joined
/// with the service.
///
/// The seam takes each subsystem's already-built handle plus the three
/// policy facts the pool reads once at startup; a params struct would add
/// a one-use type across one call site.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_ssu2_peer_pool(
    ssu2_config: &crate::config::Ssu2Config,
    inspection: &crate::i2pcontrol_inspection::InspectionHandles,
    publication: crate::router_i2np::Ssu2PublicationHandle,
    live_bootstrap: Option<Arc<StdMutex<crate::bootstrap::Bootstrap>>>,
    router_hash: i2pr_proto::Hash,
    children: &i2pr_runtime::ChildScope,
    admit_new_sessions: Arc<AtomicBool>,
    ntcp2_lookup_capacity: usize,
    ntcp2_enabled: bool,
) -> Result<(), i2pr_runtime::ServiceResult> {
    if ssu2_config.peer_pool {
        let peer_pool_counters: Arc<crate::i2pcontrol_inspection::PeerPoolCounterCell> = Arc::new(
            std::sync::Mutex::new(crate::peer_pool::PeerPoolCounters::default()),
        );
        inspection.publish_peer_pool_counters(Arc::clone(&peer_pool_counters));
        let peer_pool_task = PeerPoolTask {
            owner: crate::peer_pool::PeerPoolOwner::new(true),
            handle: publication,
            bootstrap: live_bootstrap,
            local_hash: Some(RouterHash::from_hash(router_hash)),
            dial_timeout: crate::service_product::ServiceProductOptions::default().dial_timeout,
            qualification_profile: ssu2_config.qualification_profile,
            public_dial: ssu2_config.public_dial,
            ntcp2_lookup_capacity,
            ntcp2_enabled,
            counters_cell: peer_pool_counters,
            admit_new_sessions,
        };
        if children
            .spawn(move |cancellation| async move {
                run_peer_pool_task(peer_pool_task, cancellation).await
            })
            .is_err()
        {
            let detail = i2pr_core::HealthDetail::new(
                "the outbound peer-session pool task could not be spawned",
            )
            .ok();
            return Err(i2pr_runtime::ServiceResult::Failed(
                i2pr_core::ServiceFailure::new(i2pr_core::ServiceFailureCategory::Internal, detail),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peer_pool::tests::{local_hash, store_with};
    use crate::service_lifecycle::ServiceLifecycleController;
    use std::cell::RefCell;

    #[tokio::test]
    async fn grace_during_first_dial_releases_remaining_plan_without_lookup() {
        let lifecycle = ServiceLifecycleController::new();
        let gate = lifecycle.admit_new_sessions_flag();
        let cancellation = i2pr_runtime::CancellationToken::new();
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store_with(4), &local_hash(), &[]);
        assert_eq!(planned.len(), 2);
        let dialled = RefCell::new(Vec::new());
        let looked_up = RefCell::new(Vec::new());
        drive_planned_dials(
            &mut owner,
            planned.clone(),
            &gate,
            &cancellation,
            |peer| {
                dialled.borrow_mut().push(peer);
                let lifecycle = &lifecycle;
                async move {
                    tokio::task::yield_now().await;
                    lifecycle.request_graceful();
                    PlannedDial::Outcome(PeerPoolDialOutcome::Established)
                }
            },
            |peer| looked_up.borrow_mut().push(peer),
        )
        .await;
        assert_eq!(*dialled.borrow(), vec![planned[0]]);
        assert!(looked_up.borrow().is_empty());
        assert_eq!(owner.counters().dials_started, 2);
        assert_eq!(owner.counters().dials_established, 1);
        assert_eq!(owner.counters().dials_cancelled, 1);
        assert_eq!(owner.counters().peers_admitted, 1);
        assert!(owner.peer_state(&planned[0]).unwrap().had_session);
        assert!(!owner.peer_state(&planned[0]).unwrap().dialing);
        assert!(!owner.peer_state(&planned[1]).unwrap().dialing);
        assert!(!owner.peer_state(&planned[1]).unwrap().admitted);
    }

    #[tokio::test]
    async fn open_admission_drives_both_planned_dials_and_lookups() {
        let gate = AtomicBool::new(true);
        let cancellation = i2pr_runtime::CancellationToken::new();
        let mut owner = PeerPoolOwner::new(true);
        let planned = owner.plan(&store_with(4), &local_hash(), &[]);
        assert_eq!(planned.len(), 2);
        let dialled = RefCell::new(Vec::new());
        let looked_up = RefCell::new(Vec::new());
        drive_planned_dials(
            &mut owner,
            planned.clone(),
            &gate,
            &cancellation,
            |peer| {
                dialled.borrow_mut().push(peer);
                std::future::ready(PlannedDial::Outcome(PeerPoolDialOutcome::Established))
            },
            |peer| looked_up.borrow_mut().push(peer),
        )
        .await;
        assert_eq!(*dialled.borrow(), planned);
        assert_eq!(*looked_up.borrow(), planned);
        assert_eq!(owner.counters().dials_established, 2);
        assert_eq!(owner.counters().dials_cancelled, 0);
        assert_eq!(owner.counters().peers_admitted, 2);
    }
}
