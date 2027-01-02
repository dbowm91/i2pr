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
    discovery: Option<Arc<crate::netdb_participation::NetDbDiscoverySpine>>,
    bootstrap: Option<Arc<std::sync::Mutex<crate::bootstrap::Bootstrap>>>,
    /// Earliest moment the next idle discovery step may start.
    ///
    /// The transport tick is much faster than a lookup's deadline. Starting
    /// the next step once a second lets an unanswered lookup expire and the
    /// cycle move on without waiting for the maintenance period.
    next_discovery_ms: u64,
    indexer_gate_announced: bool,
    cancellation: i2pr_runtime::CancellationToken,
}

impl RouterExploratory {
    pub(crate) fn new(
        profiles: crate::netdb_participation::PeerParticipationHandle,
        resolver: Arc<dyn crate::exploratory_driver::PeerBuildIdentityResolver + Send + Sync>,
        relay_sessions: Option<crate::relay_session_peer::RelaySessionPeerHandle>,
        local_router_hash: i2pr_proto::Hash,
        discovery: Option<Arc<crate::netdb_participation::NetDbDiscoverySpine>>,
        bootstrap: Option<Arc<std::sync::Mutex<crate::bootstrap::Bootstrap>>>,
        cancellation: i2pr_runtime::CancellationToken,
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
            discovery,
            bootstrap,
            next_discovery_ms: 0,
            indexer_gate_announced: false,
            cancellation,
        }
    }

    /// An indexer lookup waits until this process has reloaded its cache,
    /// installed an exploratory tunnel in both directions, and stored at
    /// least three floodfills that were not in that snapshot.
    pub(crate) fn indexer_integration_ready(&mut self) -> bool {
        let tunnel =
            self.coordinator.inbound_pool_len() > 0 && self.coordinator.outbound_pool_len() > 0;
        let Some(bootstrap) = self.bootstrap.as_ref() else {
            return false;
        };
        let Ok(guard) = bootstrap.try_lock() else {
            return false;
        };
        let growth = guard.integration_growth();
        let ready = tunnel && guard.integration_baseline_captured() && growth >= 3;
        drop(guard);
        if ready && !self.indexer_gate_announced {
            self.indexer_gate_announced = true;
            tracing::info!(
                integration_gate = 1_u8,
                new_floodfills = growth,
                exploratory_tunnel = 1_u8,
                "indexer integration gate open"
            );
        }
        ready
    }

    pub(crate) fn advance(
        &mut self,
        delivery: &crate::router_i2np::RouterDeliveryService,
        lifecycle: &crate::service_lifecycle::ServiceLifecycleController,
    ) {
        let now_ms = wall_ms();
        self.coordinator.advance_time(now_ms);
        let expired = self.coordinator.expire_pending();
        if !expired.is_empty() {
            self.driver.observe_outcomes(&expired);
        }
        if lifecycle.admission_open()
            && let Ok(mut rng) = ChaCha8Rng::try_from_os_rng()
        {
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
        // The participation owner composes the lookup. This lane owns the
        // inbound exploratory tunnel the reply travels, so the path has to
        // be published here before the composed request is handed to the
        // transport. A router with no destination groups never reaches the
        // group product's discovery step.
        self.publish_discovery_reply_path(now_ms);
        if let Some(spine) = self.discovery.as_ref() {
            let live_sessions: Vec<i2pr_netdb::RouterHash> = delivery
                .live_session_peers()
                .into_iter()
                .map(|peer| i2pr_netdb::RouterHash::from_hash(peer.hash()))
                .collect();
            spine.set_direct_live_sessions(&live_sessions);
        }
        self.drive_discovery_if_due(now_ms, lifecycle);
        if lifecycle.admission_open() {
            self.deliver_discovery(delivery, now_ms);
        } else if let Some(spine) = self.discovery.as_ref() {
            let _ = spine.take_dispatch();
        }
    }

    /// Expires an unanswered lookup and starts the next step.
    ///
    /// One step a second. The maintenance tick also starts a step; the
    /// spine's drive gate keeps the two from composing two requests.
    fn drive_discovery_if_due(
        &mut self,
        now_ms: u64,
        lifecycle: &crate::service_lifecycle::ServiceLifecycleController,
    ) {
        if now_ms < self.next_discovery_ms {
            return;
        }
        self.next_discovery_ms = now_ms.saturating_add(1_000);
        let Some(spine) = self.discovery.as_ref() else {
            return;
        };
        let Some(bootstrap) = self.bootstrap.as_ref() else {
            return;
        };
        spine.advance_time(now_ms);
        if lifecycle.admission_open() {
            crate::drive_live_discovery(spine, bootstrap, true, spine.routing_table_len(), now_ms);
        }
    }

    pub(crate) fn process_inbound(
        &mut self,
        inbound: &i2pr_runtime::Ssu2InboundI2np,
        outcome: crate::router_i2np::RouterI2npOutcome,
        message: Option<&i2pr_proto::I2npMessage>,
    ) {
        let routed = self
            .coordinator
            .route_inbound_i2np_classified(inbound, outcome);
        if !routed.coordinator.is_empty() {
            self.driver.observe_outcomes(&routed.coordinator);
        }
        if let Some(i2pr_proto::I2npBody::TunnelData(cell)) = message.map(|message| message.body())
        {
            self.ingest_tunnel_data(cell);
        }
    }

    /// Publishes the oldest established inbound exploratory tunnel as the
    /// reply path every discovery request carries.
    fn publish_discovery_reply_path(&self, now_ms: u64) {
        let Some(spine) = self.discovery.as_ref() else {
            return;
        };
        spine.set_routerinfo_now_seconds((now_ms / 1000) as u32);
        spine.set_reply_path(self.coordinator.exploratory_reply_path(now_ms / 1000));
    }

    /// Hands one composed discovery request to the transport.
    ///
    /// An exploratory lookup is delivered directly to the floodfill being
    /// asked. A RouterInfo lookup leaves through the outbound exploratory
    /// tunnel and is refused when that tunnel is not usable.
    fn deliver_discovery(&self, delivery: &crate::router_i2np::RouterDeliveryService, now_ms: u64) {
        let Some(spine) = self.discovery.as_ref() else {
            return;
        };
        let Some(dispatch) = spine.take_dispatch() else {
            return;
        };
        let crate::netdb_participation::DiscoveryDispatch::Send {
            peer,
            message,
            delivery: kind,
            ..
        } = dispatch
        else {
            return;
        };
        let delivered = match kind {
            crate::netdb_participation::DiscoveryDelivery::Direct => {
                self.deliver_discovery_direct(delivery, peer, &message, now_ms)
            }
            crate::netdb_participation::DiscoveryDelivery::OutboundExploratoryTunnel => {
                self.deliver_discovery_outbound(delivery, peer, &message, now_ms)
            }
        };
        spine.record_delivery(delivered);
    }

    fn deliver_discovery_direct(
        &self,
        delivery: &crate::router_i2np::RouterDeliveryService,
        peer: i2pr_netdb::RouterHash,
        message: &i2pr_proto::DatabaseLookupMessage,
        now_ms: u64,
    ) -> bool {
        let message_id = crate::outbound_lookup::fresh_session_message_id();
        let bytes = match crate::outbound_lookup::encode_lookup_envelope_short(
            message,
            message_id,
            crate::outbound_lookup::direct_lookup_expiration_seconds(now_ms),
        ) {
            Ok(bytes) => bytes,
            Err(_) => return false,
        };
        let request = match crate::router_i2np::RouterDeliveryRequest::new(
            i2pr_transport::PeerId::from_hash(*peer.as_hash()),
            bytes,
            DISCOVERY_DELIVERY_TIMEOUT,
        ) {
            Ok(request) => request,
            Err(_) => return false,
        };
        let outcome = delivery.deliver(request, &self.cancellation);
        if matches!(
            outcome,
            crate::router_i2np::RouterDeliveryOutcome::NoActiveSession
        ) {
            // A stock direct lookup (ADR 0052: `delivery_flag=false`,
            // no reply tunnel) is a direct attempt on an established
            // session. If the session disappeared it is a typed counted
            // refusal; it must never fall back to another peer as though
            // it still had a reply tunnel.
            let stock_direct = !message.delivery_flag && message.reply_tunnel_id.is_none();
            if stock_direct {
                tracing::info!(
                    reason = "no-active-session-direct",
                    message_id,
                    peer_hash_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(peer.as_bytes()),
                    "direct DatabaseLookup delivery refused"
                );
                return false;
            }
            tracing::info!(
                reason = "no-active-session",
                peer_hash_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(peer.as_bytes()),
                "exploratory DatabaseLookup delivery refused"
            );
            return self.deliver_to_reachable_floodfill(delivery, now_ms);
        }
        let delivered = matches!(outcome, crate::router_i2np::RouterDeliveryOutcome::Accepted);
        if delivered {
            tracing::info!(
                message_id,
                peer_hash_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(peer.as_bytes()),
                "exploratory DatabaseLookup delivered"
            );
        } else {
            tracing::info!(
                reason = ?outcome,
                message_id,
                peer_hash_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(peer.as_bytes()),
                "exploratory DatabaseLookup delivery refused"
            );
        }
        delivered
    }

    /// Asks the closest floodfill that already has a live session.
    ///
    /// The composed request named a floodfill with no session. Leaving that
    /// exploration active would block the next one until its deadline.
    fn deliver_to_reachable_floodfill(
        &self,
        delivery: &crate::router_i2np::RouterDeliveryService,
        now_ms: u64,
    ) -> bool {
        let Some(spine) = self.discovery.as_ref() else {
            return false;
        };
        spine.release_undelivered_exploration();
        let live: Vec<i2pr_netdb::RouterHash> = delivery
            .live_session_peers()
            .into_iter()
            .map(|peer| i2pr_netdb::RouterHash::from_bytes(*peer.hash().as_bytes()))
            .collect();
        if live.is_empty() {
            tracing::info!(
                reason = "no-live-session",
                "exploratory DatabaseLookup delivery refused"
            );
            return false;
        }
        let Some(bootstrap) = self.bootstrap.as_ref() else {
            return false;
        };
        let Ok(bootstrap) = bootstrap.lock() else {
            return false;
        };
        let mut bytes = [0_u8; 32];
        if rand_core::TryRngCore::try_fill_bytes(&mut i2pr_crypto::OsRng, &mut bytes).is_err() {
            return false;
        }
        let search_key = i2pr_netdb::RouterHash::from_hash(i2pr_proto::Hash::from_bytes(bytes));
        let routing_key =
            match i2pr_netdb::daily_routing_key(&search_key, i2pr_proto::Date::from_millis(now_ms))
            {
                Ok(hash) => i2pr_netdb::RouterHash::from_hash(hash),
                Err(_) => return false,
            };
        let dispatch =
            spine.begin_exploration_reachable(bootstrap.store(), search_key, routing_key, &live);
        let crate::netdb_participation::DiscoveryDispatch::Send { peer, message, .. } = dispatch
        else {
            tracing::info!(
                reason = "no-reachable-floodfill",
                "exploratory DatabaseLookup delivery refused"
            );
            return false;
        };
        drop(bootstrap);
        let message_id = crate::outbound_lookup::fresh_session_message_id();
        let bytes = match crate::outbound_lookup::encode_lookup_envelope_short(
            &message,
            message_id,
            crate::outbound_lookup::direct_lookup_expiration_seconds(now_ms),
        ) {
            Ok(bytes) => bytes,
            Err(_) => return false,
        };
        let request = match crate::router_i2np::RouterDeliveryRequest::new(
            i2pr_transport::PeerId::from_hash(*peer.as_hash()),
            bytes,
            DISCOVERY_DELIVERY_TIMEOUT,
        ) {
            Ok(request) => request,
            Err(_) => return false,
        };
        let outcome = delivery.deliver(request, &self.cancellation);
        let delivered = matches!(outcome, crate::router_i2np::RouterDeliveryOutcome::Accepted);
        if delivered {
            tracing::info!(
                message_id,
                peer_hash_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(peer.as_bytes()),
                "exploratory DatabaseLookup delivered"
            );
        } else {
            spine.release_undelivered_exploration();
            tracing::info!(
                reason = ?outcome,
                peer_hash_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(peer.as_bytes()),
                "exploratory DatabaseLookup delivery refused"
            );
        }
        delivered
    }

    fn deliver_discovery_outbound(
        &self,
        delivery: &crate::router_i2np::RouterDeliveryService,
        peer: i2pr_netdb::RouterHash,
        message: &i2pr_proto::DatabaseLookupMessage,
        now_ms: u64,
    ) -> bool {
        let Some(role) = self.coordinator.exploratory_outbound_role(now_ms) else {
            tracing::info!(
                reason = "no-outbound-tunnel",
                "RouterInfo lookup delivery refused"
            );
            return false;
        };
        let Ok(deadline) = i2pr_transport::Deadline::new(DISCOVERY_TUNNEL_DEADLINE) else {
            return false;
        };
        let Ok(mut rng) = ChaCha8Rng::try_from_os_rng() else {
            return false;
        };
        let action = i2pr_netdb::LookupAction::SendDatabaselookup {
            lookup_id: i2pr_netdb::LookupId::new(0, i2pr_netdb::LookupKind::RouterInfo, peer),
            peer,
            message: message.clone(),
        };
        let Ok((dispatch, _proof)) = crate::netdb_tunnels::compose_lookup_via_outbound_tunnel(
            &action,
            role,
            crate::outbound_lookup::fresh_session_message_id(),
            now_ms.saturating_add(DISCOVERY_MESSAGE_LIFETIME_MS),
            deadline,
            &mut rng,
            now_ms,
        ) else {
            tracing::info!(
                reason = "compose-failed",
                "RouterInfo lookup delivery refused"
            );
            return false;
        };
        let mut delivered = true;
        for cell_delivery in &dispatch.deliveries {
            let request = match crate::router_i2np::RouterDeliveryRequest::new(
                cell_delivery.target(),
                cell_delivery.message_bytes().to_vec(),
                DISCOVERY_DELIVERY_TIMEOUT,
            ) {
                Ok(request) => request,
                Err(_) => {
                    delivered = false;
                    break;
                }
            };
            let outcome = delivery.deliver(request, &self.cancellation);
            if !matches!(outcome, crate::router_i2np::RouterDeliveryOutcome::Accepted) {
                tracing::info!(
                    reason = ?outcome,
                    "RouterInfo lookup delivery refused"
                );
                delivered = false;
                break;
            }
        }
        if delivered {
            tracing::info!(
                peer_hash_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(peer.as_bytes()),
                "RouterInfo lookup delivered"
            );
        }
        delivered
    }

    fn ingest_tunnel_data(&mut self, cell: &i2pr_proto::TunnelDataMessage) {
        let now_ms = wall_ms();
        let recovered = crate::inbound_dispatch::dispatch_inbound_tunnel_data(
            self.coordinator.registry_mut(),
            cell,
            now_ms,
        );
        let bytes = match recovered {
            Ok(crate::inbound_dispatch::InboundDispatchOutcome::DatabaseStoreComplete {
                bytes,
            })
            | Ok(crate::inbound_dispatch::InboundDispatchOutcome::DatabaseSearchReplyComplete {
                bytes,
            }) => bytes,
            Ok(crate::inbound_dispatch::InboundDispatchOutcome::GarlicComplete { bytes }) => {
                tracing::info!(bytes = bytes.len(), "exploratory garlic message recovered");
                return;
            }
            Ok(crate::inbound_dispatch::InboundDispatchOutcome::CellAccepted) => {
                tracing::info!("exploratory tunnel fragment accepted");
                return;
            }
            Ok(crate::inbound_dispatch::InboundDispatchOutcome::DeliveryStatusComplete {
                ..
            }) => return,
            Err(error) => {
                tracing::info!(
                    reason = %error,
                    "exploratory tunnel data refused"
                );
                return;
            }
        };
        let Ok(envelope) =
            i2pr_proto::I2npMessage::decode_standard(&bytes, i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
        else {
            return;
        };
        match envelope.body() {
            i2pr_proto::I2npBody::DatabaseSearchReply(reply) => {
                if let Some(dispatch) = self.follow_routerinfo_referral(reply) {
                    match dispatch {
                        crate::netdb_participation::DiscoveryDispatch::Send { peer, .. } => {
                            tracing::info!(
                                peer_hash_prefix =
                                    %crate::ntcp2_inbound_log::peer_hash_prefix(peer.as_bytes()),
                                "RouterInfo lookup referral followed"
                            );
                        }
                        crate::netdb_participation::DiscoveryDispatch::NeedsReplyPath {
                            ..
                        } => {
                            tracing::info!(
                                reason = "no-reply-path",
                                "RouterInfo lookup walk ended"
                            );
                        }
                        crate::netdb_participation::DiscoveryDispatch::Terminal {
                            final_state,
                            ..
                        } => {
                            tracing::info!(
                                reason = ?final_state,
                                "RouterInfo lookup walk ended"
                            );
                        }
                    }
                } else {
                    self.ingest_search_reply(reply);
                }
            }
            i2pr_proto::I2npBody::DatabaseStore(store) => self.ingest_routerinfo(store),
            _ => {}
        }
    }

    /// Hands a RouterInfo lookup's search reply back to that lookup.
    ///
    /// The next query is queued for the transport tick. A reply for a
    /// different key is left for the exploratory path.
    fn follow_routerinfo_referral(
        &self,
        reply: &i2pr_proto::DatabaseSearchReplyMessage,
    ) -> Option<crate::netdb_participation::DiscoveryDispatch> {
        let spine = self.discovery.as_ref()?;
        let bootstrap = self.bootstrap.as_ref()?;
        let Ok(bootstrap) = bootstrap.lock() else {
            return None;
        };
        let target = i2pr_netdb::RouterHash::from_hash(reply.key);
        let routing_key = match i2pr_netdb::daily_routing_key(
            &target,
            i2pr_proto::Date::from_millis(wall_ms()),
        ) {
            Ok(hash) => i2pr_netdb::RouterHash::from_hash(hash),
            Err(_) => return None,
        };
        spine.follow_routerinfo_referral(bootstrap.store(), reply, &routing_key)
    }

    fn ingest_search_reply(&self, reply: &i2pr_proto::DatabaseSearchReplyMessage) {
        let Some(spine) = self.discovery.as_ref() else {
            return;
        };
        match spine.ingest_search_reply(reply) {
            Ok(_) => {
                tracing::info!(
                    peer_count = reply.peer_hashes.len(),
                    "exploratory search reply ingested"
                );
            }
            Err(error) => {
                tracing::info!(
                    reason = %error,
                    "an exploratory reply was refused"
                );
            }
        }
    }

    fn ingest_routerinfo(&self, store_message: &i2pr_proto::DatabaseStoreMessage) {
        let Some(spine) = self.discovery.as_ref() else {
            return;
        };
        let Some(bootstrap) = self.bootstrap.as_ref() else {
            return;
        };
        let Ok(mut bootstrap) = bootstrap.lock() else {
            return;
        };
        let key = i2pr_netdb::RouterHash::from_hash(store_message.key);
        match spine.ingest_routerinfo_store(bootstrap.store_mut(), store_message) {
            Ok(outcome) => {
                tracing::info!(
                    peer_hash_prefix =
                        %crate::ntcp2_inbound_log::peer_hash_prefix(key.as_bytes()),
                    resolved = outcome.resolved,
                    "RouterInfo store recovered"
                );
                if outcome.resolved {
                    bootstrap.note_discovery_routerinfo_resolved(key);
                }
            }
            Err(error) => {
                tracing::info!(
                    reason = %error,
                    "a RouterInfo reply was refused"
                );
            }
        }
    }

    pub(crate) fn creator_correlation(&self) -> (Vec<(i2pr_transport::PeerId, u32)>, Vec<u32>) {
        (
            self.coordinator.reserved_creator_builds(),
            self.coordinator.reserved_tunnel_ids(),
        )
    }
}

/// Lifetime of one discovery request.
const DISCOVERY_MESSAGE_LIFETIME_MS: u64 = 60_000;

/// Bound on one direct or tunneled discovery delivery.
const DISCOVERY_DELIVERY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Bound on composing one outbound exploratory lookup.
const DISCOVERY_TUNNEL_DEADLINE: std::time::Duration = std::time::Duration::from_secs(60);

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
///
/// The router variant carries the daemon's own handle, exploratory owner,
/// trial runner and child scope inline; the group product is already boxed
/// by its constructor. Boxing this variant would add an outer allocation
/// to the one owner the daemon builds at startup, so the size difference
/// is intentional.
#[allow(clippy::large_enum_variant)]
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
                    exploratory.process_inbound(inbound, outcome, message);
                }
            }
        }
        Ok(())
    }

    pub(crate) async fn advance_groups(
        &mut self,
        lifecycle: &crate::service_lifecycle::ServiceLifecycleController,
    ) -> Result<(), crate::service_product::ServiceProductError> {
        match self {
            Self::Groups(product) => product.advance_destination_pools().await?,
            Self::Router(owner) => {
                let delivery = owner.handle.delivery().clone();
                if let Some(exploratory) = owner.exploratory.as_mut() {
                    exploratory.advance(&delivery, lifecycle);
                }
                let indexer_ready = owner
                    .exploratory
                    .as_mut()
                    .is_some_and(RouterExploratory::indexer_integration_ready);
                if let Some(trial) = owner.trial.as_ref() {
                    let launch = {
                        let mut runner = trial.lock().await;
                        runner.advance_tick(&owner.handle, lifecycle).await;
                        if !lifecycle.admission_open() {
                            return Ok(());
                        }
                        if runner.indexer_configured() {
                            if indexer_ready {
                                Err(runner.prepare_indexer())
                            } else {
                                Err(None)
                            }
                        } else {
                            Ok(runner.prepare_probe())
                        }
                    };
                    if !lifecycle.admission_open() {
                        return Ok(());
                    }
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
            Self::Router(owner) => {
                // The probe and page tasks are joined before the snapshot,
                // so a late advance cannot add a counter after it.
                let _ = owner.children.shutdown().await;
                if let Some(trial) = owner.trial.as_ref() {
                    let mut runner = trial.lock().await;
                    runner.finalize_gateway_probe_on_shutdown();
                    runner.log_gateway_boundary_snapshot();
                    runner.log_return_path_boundary_snapshot();
                }
                owner.handle.shutdown();
            }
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
