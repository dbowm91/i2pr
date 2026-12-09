//! SSU2 service supervision helpers extracted from the composition root.
//!
//! Owns the inbound queue facade the live SSU2 loop drives, without
//! starting transport or listeners.

use std::sync::Arc;

use crate::transit_owner::TransitLiveOwner;
use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use tokio::sync::Mutex;

/// Installs the coordinator correlation facts the transit owner must
/// bypass so the router's own traffic is never claimed as transit work.
///
/// The sets only grow: a fact that was true stays true for the router's
/// lifetime, and the number of facts is bounded by the coordinator's
/// pending-build and tunnel-retention ceilings times the number of builds
/// the router performs.
pub(crate) fn install_transit_creator_correlation(
    transit: &mut TransitLiveOwner<ChaCha8Rng>,
    owner: &NormalSsu2Owner,
    now_ms: u64,
) {
    let (builds, tunnel_ids) = owner.transit_creator_correlation();
    for (peer, message_id) in builds {
        transit.install_creator_build(peer, message_id, now_ms);
    }
    for tunnel_id in tunnel_ids {
        transit.install_creator_data(tunnel_id, now_ms);
        transit.install_creator_gateway(tunnel_id, now_ms);
    }
    // The sweep rides this tick, so the owner gains no second
    // timer and the facts stay bounded over the router's lifetime.
    transit.expire_creator_correlation(now_ms);
}

/// One exploratory tunnel lane on a router that has no destination groups.
///
/// The build goes through [`crate::exploratory_driver::ExploratoryDriver`]
/// and [`crate::exploratory_build::ExploratoryBuildCoordinator`]. The lane
/// exists only when `netdb.exploration_enabled` is set for that process.
pub(crate) struct RouterExploratory {
    driver: crate::exploratory_driver::ExploratoryDriver,
    coordinator: crate::exploratory_build::ExploratoryBuildCoordinator,
    local_router_hash: Option<i2pr_proto::Hash>,
}

impl RouterExploratory {
    pub(crate) fn new(
        profiles: crate::netdb_participation::PeerParticipationHandle,
        resolver: Arc<dyn crate::exploratory_driver::PeerBuildIdentityResolver + Send + Sync>,
        relay_sessions: Option<crate::relay_session_peer::RelaySessionPeerHandle>,
        local_router_hash: i2pr_proto::Hash,
    ) -> Self {
        let mut coordinator = crate::exploratory_build::ExploratoryBuildCoordinator::new(
            i2pr_tunnel::config::ExploratoryPoolConfig::balanced(),
        );
        coordinator.advance_time(wall_ms());
        Self {
            driver: crate::exploratory_driver::ExploratoryDriver::with_relay_sessions(
                true,
                profiles,
                resolver,
                relay_sessions,
            ),
            coordinator,
            local_router_hash: Some(local_router_hash),
        }
    }

    pub(crate) fn advance(&mut self, delivery: &crate::router_i2np::RouterDeliveryService) {
        let now_ms = wall_ms();
        self.coordinator.advance_time(now_ms);
        let expired = self.coordinator.expire_pending();
        if !expired.is_empty() {
            self.driver.observe_outcomes(&expired);
        }
        let Ok(mut rng) = ChaCha8Rng::try_from_os_rng() else {
            return;
        };
        let bridge = i2pr_tunnel::bridge::ShortBuildI2npBridge::new();
        let _action = self.driver.drive(
            now_ms,
            &mut self.coordinator,
            delivery,
            &bridge,
            self.local_router_hash,
            &mut rng,
        );
    }

    pub(crate) fn process_inbound(
        &mut self,
        inbound: &i2pr_runtime::Ssu2InboundI2np,
        outcome: crate::router_i2np::RouterI2npOutcome,
    ) {
        let routed = self
            .coordinator
            .route_inbound_i2np_classified(inbound, outcome);
        if !routed.coordinator.is_empty() {
            self.driver.observe_outcomes(&routed.coordinator);
        }
    }

    pub(crate) fn creator_correlation(&self) -> (Vec<(i2pr_transport::PeerId, u32)>, Vec<u32>) {
        (
            self.coordinator.reserved_creator_builds(),
            self.coordinator.reserved_tunnel_ids(),
        )
    }
}

fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

/// Router-only owner that may optionally carry the public-trial destination lane.
pub(crate) struct RouterOnlyOwner {
    pub(crate) handle: crate::router_i2np::Ssu2DaemonHandle,
    pub(crate) trial: Option<Arc<Mutex<crate::trial_destination::TrialDestinationRunner>>>,
    pub(crate) exploratory: Option<RouterExploratory>,
    pub(crate) children: i2pr_runtime::ChildScope,
}

/// One inbound queue owner for the normal daemon. The group product wraps
/// the same SSU2 handle; it never starts another transport or receiver.
pub(crate) enum NormalSsu2Owner {
    Router(RouterOnlyOwner),
    Groups(Box<crate::service_product::ServiceProduct>),
}

impl NormalSsu2Owner {
    pub(crate) fn handle(&self) -> &crate::router_i2np::Ssu2DaemonHandle {
        match self {
            Self::Router(owner) => &owner.handle,
            Self::Groups(product) => product.ssu2_handle(),
        }
    }

    /// The router's own coordinator facts the transit owner
    /// must bypass.
    pub(crate) fn transit_creator_correlation(
        &self,
    ) -> (Vec<(i2pr_transport::PeerId, u32)>, Vec<u32>) {
        match self {
            Self::Router(owner) => owner
                .exploratory
                .as_ref()
                .map(RouterExploratory::creator_correlation)
                .unwrap_or_else(|| (Vec::new(), Vec::new())),
            Self::Groups(product) => (
                product.transit_creator_builds(),
                product.transit_creator_tunnel_ids(),
            ),
        }
    }

    pub(crate) fn qualification_observer(&self) -> Option<i2pr_runtime::Ssu2QualificationObserver> {
        self.handle().qualification_observer()
    }

    pub(crate) async fn next_inbound(&mut self) -> Option<i2pr_runtime::Ssu2InboundI2np> {
        match self {
            Self::Router(owner) => owner.handle.next_inbound().await,
            Self::Groups(product) => product.next_inbound().await,
        }
    }

    pub(crate) fn try_next_relay_event(&mut self) -> Option<i2pr_runtime::Ssu2InboundRelay> {
        match self {
            Self::Router(owner) => owner.handle.try_next_relay_event(),
            Self::Groups(product) => product.try_next_relay_event(),
        }
    }

    pub(crate) fn try_next_requester_event(
        &mut self,
    ) -> Option<i2pr_runtime::Ssu2InboundRequesterEvent> {
        match self {
            Self::Router(owner) => owner.handle.try_next_requester_event(),
            Self::Groups(product) => product.try_next_requester_event(),
        }
    }

    pub(crate) fn try_next_target_event(&mut self) -> Option<i2pr_runtime::Ssu2InboundTarget> {
        match self {
            Self::Router(owner) => owner.handle.try_next_target_event(),
            Self::Groups(product) => product.try_next_target_event(),
        }
    }

    pub(crate) async fn process_group_inbound(
        &mut self,
        inbound: &i2pr_runtime::Ssu2InboundI2np,
        outcome: crate::router_i2np::RouterI2npOutcome,
        message: Option<&i2pr_proto::I2npMessage>,
    ) -> Result<(), crate::service_product::ServiceProductError> {
        match self {
            Self::Groups(product) => {
                product.process_inbound(inbound, outcome, message).await;
                product.advance_destination_pools().await?;
            }
            Self::Router(owner) => {
                if let Some(trial) = owner.trial.as_ref() {
                    trial
                        .lock()
                        .await
                        .process_inbound(inbound, outcome, message)
                        .await;
                }
                if let Some(exploratory) = owner.exploratory.as_mut() {
                    exploratory.process_inbound(inbound, outcome);
                }
            }
        }
        Ok(())
    }

    pub(crate) async fn advance_groups(
        &mut self,
    ) -> Result<(), crate::service_product::ServiceProductError> {
        match self {
            Self::Groups(product) => product.advance_destination_pools().await?,
            Self::Router(owner) => {
                let delivery = owner.handle.delivery().clone();
                if let Some(exploratory) = owner.exploratory.as_mut() {
                    exploratory.advance(&delivery);
                }
                if let Some(trial) = owner.trial.as_ref() {
                    let launch = {
                        let mut runner = trial.lock().await;
                        runner.advance_tick(&owner.handle).await;
                        if runner.indexer_configured() {
                            Err(runner.prepare_indexer())
                        } else {
                            Ok(runner.prepare_probe())
                        }
                    };
                    match launch {
                        Err(Some(launch)) => {
                            let delivery = owner.handle.delivery().clone();
                            let runner = Arc::clone(trial);
                            match crate::trial_destination::spawn_indexer_fetch(
                                &owner.children,
                                runner,
                                launch,
                                delivery,
                            ) {
                                Ok(()) => trial.lock().await.mark_indexer_spawned(),
                                Err(error) => {
                                    tracing::warn!(
                                        reason = %error,
                                        "indexer page fetch was not started"
                                    );
                                }
                            }
                        }
                        Ok(Some(launch)) => {
                            let delivery = owner.handle.delivery().clone();
                            let runner = Arc::clone(trial);
                            match crate::trial_destination::spawn_trial_probe(
                                &owner.children,
                                runner,
                                launch,
                                delivery,
                            ) {
                                Ok(()) => trial.lock().await.mark_probe_spawned(),
                                Err(error) => {
                                    tracing::warn!(
                                        reason = %error,
                                        "streaming probe task was not started"
                                    );
                                }
                            }
                        }
                        Err(None) | Ok(None) => {}
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) async fn shutdown(self) {
        match self {
            Self::Router(owner) => owner.handle.shutdown(),
            Self::Groups(product) => {
                let _ = (*product).shutdown().await;
            }
        }
    }
}

impl crate::ssu2_relay_drain::RelayEventSource for NormalSsu2Owner {
    fn try_next_relay_event(&mut self) -> Option<i2pr_runtime::Ssu2InboundRelay> {
        NormalSsu2Owner::try_next_relay_event(self)
    }
}

impl crate::ssu2_relay_drain::RequesterEventSource for NormalSsu2Owner {
    fn try_next_requester_event(&mut self) -> Option<i2pr_runtime::Ssu2InboundRequesterEvent> {
        NormalSsu2Owner::try_next_requester_event(self)
    }
}

impl crate::ssu2_relay_drain::TargetEventSource for NormalSsu2Owner {
    fn try_next_target_event(&mut self) -> Option<i2pr_runtime::Ssu2InboundTarget> {
        NormalSsu2Owner::try_next_target_event(self)
    }
}
