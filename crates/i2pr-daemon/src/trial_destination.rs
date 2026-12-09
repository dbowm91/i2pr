//! Optional public-trial in-process destination: tunneled LeaseSet2 store and
//! distinct-floodfill fetch. Disabled unless `netdb.trial_local_destination` is set.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use i2pr_client::{DestinationIdentity, InboundLeaseSource, build_signed_lease_set2};
use i2pr_crypto::OsRng;
use i2pr_netdb::{
    DestinationHash, LookupAction, LookupPolicy, RouterHash, RouterInfoStoreConfig,
    router_hash_from_destination,
};
use i2pr_proto::{
    DatabaseStoreData, DatabaseStoreMessage, I2npBody, I2npMessage, MAX_I2NP_PAYLOAD_SIZE, Hash,
};
use i2pr_runtime::CancellationToken;
use i2pr_storage::ServiceDestinationStore;
use i2pr_transport::Deadline;
use i2pr_tunnel::bridge::{BridgeHeader, ShortBuildI2npBridge};
use i2pr_tunnel::config::ExploratoryPoolConfig;
use i2pr_tunnel::identity::TunnelId;
use i2pr_tunnel::pool::TunnelSlot;
use i2pr_tunnel::roles::OutboundGatewayRole;
use i2pr_tunnel::short_record::HopRole;
use rand_chacha::ChaCha8Rng;
use rand_core::{CryptoRng, RngCore, SeedableRng};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use crate::bootstrap::Bootstrap;
use crate::destination_tunnels::{
    DestinationTunnelCoordinator, DestinationTunnelError, LeaseStoreIngestOutcome,
    reply_path_for_inbound_route,
};
use crate::exploratory_build::{
    BuildCoordinatorError, BuildCoordinatorOutcome, BuildDirection, BuildRequest,
    ExploratoryBuildCoordinator, PeerBuildMaterial,
};
use crate::inbound_dispatch::{InboundDispatchOutcome, dispatch_inbound_tunnel_data};
use crate::netdb_participation::PeerParticipationHandle;
use crate::peer_reconcile::{PeerReconcile, PeerReconcileError};
use crate::router_i2np::{
    RouterDeliveryOutcome, RouterDeliveryRequest, RouterDeliveryService, RouterDeliveryTransport,
    RouterI2npOutcome, Ssu2DaemonHandle,
};
use crate::service_product::wall_ms;

const DELIVERY_TIMEOUT: Duration = Duration::from_secs(30);
const TUNNEL_DEADLINE: Duration = Duration::from_secs(90);
const OUTBOUND_CREATOR: u32 = 0x5860_0001;
const OBEP_RECEIVE: u32 = 0x5860_0010;
const OBEP_NEXT: u32 = 0x5860_0011;
const IBGW_RECEIVE: u32 = 0x5860_0020;
const IBGW_NEXT: u32 = 0x5860_0021;
const LOCAL_RECEIVE: u32 = 0x5860_0030;

/// Configuration for one trial destination lane.
pub(crate) struct TrialDestinationSpec {
    pub service_id: String,
    pub data_dir: PathBuf,
    pub bootstrap: Option<Arc<StdMutex<Bootstrap>>>,
    pub peer_profiles: Option<PeerParticipationHandle>,
    pub reconcile_period_ms: u64,
    pub exploratory_builds: bool,
    pub local_router_hash: Hash,
    pub router_info_store_config: RouterInfoStoreConfig,
    pub cancellation: CancellationToken,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum TrialDestinationError {
    #[error("trial destination storage: {0}")]
    Storage(String),
    #[error("trial destination identity: {0}")]
    Identity(String),
    #[error("peer reconcile unavailable: {0}")]
    Reconcile(#[from] PeerReconcileError),
}

enum TrialPhase {
    WaitingForNetwork,
    BuildingTunnels,
    Publishing,
    LookingUp { lookup_id: u64 },
    Completed,
    Failed,
}

/// Router-only trial destination state machine (one destination per process).
pub(crate) struct TrialDestinationRunner {
    identity: DestinationIdentity,
    destination_hash: DestinationHash,
    destination_coordinator: Arc<Mutex<DestinationTunnelCoordinator>>,
    build_coordinator: ExploratoryBuildCoordinator,
    peer_reconcile: PeerReconcile,
    local_router_hash: Hash,
    phase: TrialPhase,
    store_floodfill: Option<RouterHash>,
    fetch_floodfill: Option<RouterHash>,
    outbound_role: Option<OutboundGatewayRole>,
    inbound_local_receive: Option<TunnelId>,
    build_peer: Option<RouterHash>,
    outbound_build_submitted: bool,
    inbound_build_submitted: bool,
    rng: ChaCha8Rng,
    cancellation: CancellationToken,
}

impl TrialDestinationRunner {
    pub(crate) fn new(spec: TrialDestinationSpec) -> Result<Self, TrialDestinationError> {
        if spec.service_id.trim().is_empty() {
            return Err(TrialDestinationError::Identity(
                "trial destination service id is empty".to_owned(),
            ));
        }
        let identity = load_or_create_identity(&spec.data_dir, &spec.service_id)?;
        let destination_hash = identity.id().as_netdb_key();
        let destination_coordinator = Arc::new(Mutex::new(DestinationTunnelCoordinator::new(
            LookupPolicy::default(),
            spec.router_info_store_config,
        )));
        let peer_reconcile = PeerReconcile::new(
            spec.bootstrap,
            Arc::clone(&destination_coordinator),
            spec.peer_profiles,
            spec.reconcile_period_ms,
        )?;
        let mut build_coordinator =
            ExploratoryBuildCoordinator::new(ExploratoryPoolConfig::balanced());
        build_coordinator.advance_time(wall_ms());
        let rng = ChaCha8Rng::try_from_os_rng().map_err(|_| {
            TrialDestinationError::Identity("operating system randomness unavailable".to_owned())
        })?;
        let _ = spec.exploratory_builds;
        Ok(Self {
            identity,
            destination_hash,
            destination_coordinator,
            build_coordinator,
            peer_reconcile,
            local_router_hash: spec.local_router_hash,
            phase: TrialPhase::WaitingForNetwork,
            store_floodfill: None,
            fetch_floodfill: None,
            outbound_role: None,
            inbound_local_receive: None,
            build_peer: None,
            outbound_build_submitted: false,
            inbound_build_submitted: false,
            rng,
            cancellation: spec.cancellation,
        })
    }

    pub(crate) async fn advance_tick(&mut self, handle: &Ssu2DaemonHandle) {
        let now_ms = wall_ms();
        self.destination_coordinator
            .lock()
            .await
            .advance_time(now_ms);
        self.build_coordinator.advance_time(now_ms);
        let _ = self.peer_reconcile.run(now_ms).await;
        for outcome in self.build_coordinator.expire_pending() {
            self.apply_build_outcome(outcome);
        }
        if matches!(self.phase, TrialPhase::Failed | TrialPhase::Completed) {
            return;
        }
        match self.phase {
            TrialPhase::WaitingForNetwork => self.try_begin_builds(handle).await,
            TrialPhase::BuildingTunnels => {}
            TrialPhase::Publishing => self.try_publish(handle, now_ms).await,
            TrialPhase::LookingUp { .. } | TrialPhase::Completed | TrialPhase::Failed => {}
        }
    }

    pub(crate) async fn process_inbound(
        &mut self,
        inbound: &i2pr_runtime::Ssu2InboundI2np,
        outcome: RouterI2npOutcome,
        message: Option<&I2npMessage>,
    ) {
        let now_ms = wall_ms();
        let routed = self
            .build_coordinator
            .route_inbound_i2np_classified(inbound, outcome);
        for build_outcome in routed.coordinator {
            self.apply_build_outcome(build_outcome);
        }
        let Some(message) = message else {
            return;
        };
        if let TrialPhase::LookingUp { lookup_id } = self.phase {
            self.try_ingest_lookup_reply(lookup_id, message, now_ms)
                .await;
        }
    }

    fn apply_build_outcome(&mut self, outcome: BuildCoordinatorOutcome) {
        if let BuildCoordinatorOutcome::Installed {
            direction,
            slot,
            ..
        } = outcome
        {
            match direction {
                BuildDirection::Outbound => {
                    if let Some(role) = self.build_coordinator.registry_mut().remove_outbound(slot)
                    {
                        self.outbound_role = Some(role);
                    }
                }
                BuildDirection::Inbound => {
                    self.inbound_local_receive = TunnelId::new(LOCAL_RECEIVE).ok();
                }
            }
            if self.outbound_role.is_some() && self.inbound_local_receive.is_some() {
                self.phase = TrialPhase::Publishing;
            }
        }
    }

    async fn try_begin_builds(&mut self, handle: &Ssu2DaemonHandle) {
        let pair = {
            let coord = self.destination_coordinator.lock().await;
            distinct_floodfill_pair(&coord, self.destination_hash)
        };
        let Some((store_ff, fetch_ff)) = pair else {
            return;
        };
        self.store_floodfill = Some(store_ff);
        self.fetch_floodfill = Some(fetch_ff);
        let build_peer = store_ff;
        self.build_peer = Some(build_peer);
        let static_key = {
            let coord = self.destination_coordinator.lock().await;
            router_encryption_key(&coord, &build_peer)
        };
        let Some(static_key) = static_key else {
            return;
        };
        self.phase = TrialPhase::BuildingTunnels;
        let delivery = handle.delivery().clone();
        let bridge = ShortBuildI2npBridge::new();
        let cancellation = self.cancellation.clone();
        if !self.outbound_build_submitted
            && submit_exploratory_build(
                &mut self.build_coordinator,
                &delivery,
                &bridge,
                BuildDirection::Outbound,
                build_peer,
                static_key,
                self.local_router_hash,
                &mut self.rng,
                &cancellation,
            )
            .is_ok()
        {
            self.outbound_build_submitted = true;
        }
        if !self.inbound_build_submitted
            && submit_exploratory_build(
                &mut self.build_coordinator,
                &delivery,
                &bridge,
                BuildDirection::Inbound,
                build_peer,
                static_key,
                self.local_router_hash,
                &mut self.rng,
                &cancellation,
            )
            .is_ok()
        {
            self.inbound_build_submitted = true;
        }
    }

    async fn try_publish(&mut self, handle: &Ssu2DaemonHandle, now_ms: u64) {
        if self.outbound_role.is_none() {
            return;
        }
        let store_ff = match self.store_floodfill {
            Some(ff) => ff,
            None => return,
        };
        let local_receive = match self.inbound_local_receive {
            Some(id) => id,
            None => return,
        };
        let build_peer = match self.build_peer {
            Some(peer) => peer,
            None => return,
        };
        let published = u32::try_from(now_ms / 1000).unwrap_or(u32::MAX);
        let tunnel_expires = published.saturating_add(600);
        let lease_source = InboundLeaseSource::from_parts(
            TunnelSlot::from_raw(0),
            Hash::from_bytes(*build_peer.as_bytes()),
            IBGW_RECEIVE,
            u64::from(tunnel_expires),
            u64::from(tunnel_expires.saturating_sub(60)),
        );
        let ls2 = match build_signed_lease_set2(&self.identity, &[lease_source], published) {
            Ok(ls2) => ls2,
            Err(error) => {
                tracing::warn!(
                    reason = %error,
                    "trial destination LeaseSet2 composition failed"
                );
                self.phase = TrialPhase::Failed;
                return;
            }
        };
        let Ok(store_key) = ls2.key_hash() else {
            self.phase = TrialPhase::Failed;
            return;
        };
        let store_message = DatabaseStoreMessage {
            key: store_key,
            reply_token: 0,
            reply_tunnel_id: None,
            reply_gateway: None,
            data: DatabaseStoreData::LeaseSet2(Box::new(ls2)),
        };
        let publication_id = {
            let mut coord = self.destination_coordinator.lock().await;
            match coord.begin_ls2_publication(store_message, store_ff) {
                Ok(id) => id,
                Err(error) => {
                    tracing::warn!(
                        reason = %error,
                        "trial destination publication refused"
                    );
                    self.phase = TrialPhase::Failed;
                    return;
                }
            }
        };
        let deadline = match Deadline::new(TUNNEL_DEADLINE) {
            Ok(deadline) => deadline,
            Err(_) => {
                self.phase = TrialPhase::Failed;
                return;
            }
        };
        let Some(outbound_role) = self.outbound_role.take() else {
            self.phase = TrialPhase::Failed;
            return;
        };
        let (dispatch, proof) = {
            let mut coord = self.destination_coordinator.lock().await;
            match coord.compose_ls2_publication_via_tunnel(
                publication_id,
                Hash::from_bytes(*store_ff.as_bytes()),
                &outbound_role,
                0x5860_1001,
                now_ms.saturating_add(60_000),
                deadline,
                &mut self.rng,
                now_ms,
            ) {
                Ok(value) => value,
                Err(error) => {
                    tracing::warn!(
                        reason = %error,
                        "trial destination tunneled publication compose failed"
                    );
                    let _ = coord.cancel_ls2_publication(publication_id);
                    self.outbound_role = Some(outbound_role);
                    self.phase = TrialPhase::Failed;
                    return;
                }
            }
        };
        let delivery = handle.delivery().clone();
        let cancellation = self.cancellation.clone();
        let Some(first_transport) =
            deliver_dispatch_with_ticket(&delivery, &dispatch, &cancellation)
        else {
            let mut coord = self.destination_coordinator.lock().await;
            let _ = coord.cancel_ls2_publication(publication_id);
            self.outbound_role = Some(outbound_role);
            self.phase = TrialPhase::Failed;
            return;
        };
        {
            let mut coord = self.destination_coordinator.lock().await;
            coord.observe_leaseset_store_via_tunnel(first_transport.as_str(), &proof);
        }
        let lookup = self
            .begin_distinct_lookup(handle, local_receive, &outbound_role, now_ms)
            .await;
        self.outbound_role = Some(outbound_role);
        if let Err(error) = lookup {
            tracing::warn!(reason = %error, "trial destination lookup refused to start");
            self.phase = TrialPhase::Failed;
        }
    }

    async fn begin_distinct_lookup(
        &mut self,
        handle: &Ssu2DaemonHandle,
        local_receive: TunnelId,
        outbound_role: &OutboundGatewayRole,
        now_ms: u64,
    ) -> Result<(), DestinationTunnelError> {
        let Some(fetch_ff) = self.fetch_floodfill else {
            return Err(DestinationTunnelError::NoEligibleCandidates);
        };
        let Some(store_ff) = self.store_floodfill else {
            return Err(DestinationTunnelError::NoEligibleCandidates);
        };
        if fetch_ff == store_ff {
            return Err(DestinationTunnelError::NoEligibleCandidates);
        }
        let reply_path = reply_path_for_inbound_route(
            self.build_coordinator.registry(),
            local_receive,
        )
        .map_err(|_| DestinationTunnelError::InvalidReplyPath)?;
        let (lookup_id, action) = {
            let mut coord = self.destination_coordinator.lock().await;
            let (lookup_id, action) = coord.begin_lease_lookup(
                self.destination_hash,
                &router_hash_from_destination(self.destination_hash),
                reply_path,
            )?;
            coord.note_lease_lookup_dispatch_floodfill(lookup_id, fetch_ff)?;
            (lookup_id, action)
        };
        let LookupAction::SendDatabaselookup { .. } = action else {
            return Err(DestinationTunnelError::Outbound(
                "unexpected lookup action".to_owned(),
            ));
        };
        let deadline = Deadline::new(TUNNEL_DEADLINE).map_err(|_| {
            DestinationTunnelError::Outbound("lookup deadline unavailable".to_owned())
        })?;
        let (dispatch, _proof) = {
            let coord = self.destination_coordinator.lock().await;
            coord.compose_lookup_via_tunnel(
                &action,
                outbound_role,
                0x5860_3001,
                now_ms.saturating_add(60_000),
                deadline,
                &mut self.rng,
                now_ms,
            )?
        };
        let delivery = handle.delivery().clone();
        let cancellation = self.cancellation.clone();
        if deliver_dispatch_with_ticket(&delivery, &dispatch, &cancellation).is_none() {
            return Err(DestinationTunnelError::Outbound(
                "lookup delivery rejected".to_owned(),
            ));
        }
        self.phase = TrialPhase::LookingUp { lookup_id };
        Ok(())
    }

    async fn try_ingest_lookup_reply(
        &mut self,
        lookup_id: u64,
        message: &I2npMessage,
        now_ms: u64,
    ) {
        let cell = match message.body() {
            I2npBody::TunnelData(cell) => cell.clone(),
            _ => return,
        };
        let outcome = match dispatch_inbound_tunnel_data(
            self.build_coordinator.registry_mut(),
            &cell,
            now_ms,
        ) {
            Ok(outcome) => outcome,
            Err(_) => return,
        };
        let bytes = match outcome {
            InboundDispatchOutcome::DatabaseStoreComplete { bytes } => bytes,
            _ => return,
        };
        let envelope = match I2npMessage::decode_standard(&bytes, MAX_I2NP_PAYLOAD_SIZE) {
            Ok(envelope) => envelope,
            Err(_) => return,
        };
        let now_secs = u32::try_from(now_ms / 1000).unwrap_or(0);
        let ingest = {
            let mut coord = self.destination_coordinator.lock().await;
            coord.ingest_tunnel_lease_store(lookup_id, &envelope, now_secs)
        };
        if matches!(ingest, Ok(LeaseStoreIngestOutcome::Completed { .. })) {
            self.phase = TrialPhase::Completed;
        }
    }
}

fn load_or_create_identity(
    data_dir: &Path,
    service_id: &str,
) -> Result<DestinationIdentity, TrialDestinationError> {
    let store = ServiceDestinationStore::for_service(data_dir, service_id)
        .map_err(|error| TrialDestinationError::Storage(error.to_string()))?;
    let record = if store.exists() {
        store
            .load()
            .map_err(|error| TrialDestinationError::Storage(error.to_string()))?
    } else {
        store
            .generate_new(&mut OsRng)
            .map_err(|error| TrialDestinationError::Storage(error.to_string()))?
    };
    let mut padding = Zeroizing::new(vec![0_u8; record.padding().len()]);
    padding.copy_from_slice(record.padding());
    DestinationIdentity::from_private_bytes_legacy_x25519(
        *record.signing_seed(),
        *record.static_secret(),
        padding,
    )
    .map_err(|error| TrialDestinationError::Identity(error.to_string()))
}

fn distinct_floodfill_pair(
    coord: &DestinationTunnelCoordinator,
    destination: DestinationHash,
) -> Option<(RouterHash, RouterHash)> {
    let routing_key = router_hash_from_destination(destination);
    let selection = coord.version_gated_candidate_hashes(&destination, &routing_key);
    let targets = selection.targets();
    if targets.len() < 2 {
        return None;
    }
    Some((targets[0], targets[1]))
}

fn router_encryption_key(
    coord: &DestinationTunnelCoordinator,
    peer: &RouterHash,
) -> Option<[u8; 32]> {
    let validated = coord.store().get(peer)?;
    let bytes = validated
        .router_info()
        .router_identity()
        .public_key()
        .as_bytes();
    let mut key = [0_u8; 32];
    if bytes.len() != key.len() {
        return None;
    }
    key.copy_from_slice(bytes);
    Some(key)
}

#[allow(clippy::too_many_arguments)]
fn submit_exploratory_build<R: RngCore + CryptoRng>(
    coordinator: &mut ExploratoryBuildCoordinator,
    delivery: &RouterDeliveryService,
    bridge: &ShortBuildI2npBridge,
    direction: BuildDirection,
    peer: RouterHash,
    static_encryption_key: [u8; 32],
    local_router_hash: Hash,
    rng: &mut R,
    cancellation: &CancellationToken,
) -> Result<(), BuildCoordinatorError> {
    let (role, receive, next, creator, outbound_reply, originator) = match direction {
        BuildDirection::Outbound => (
            HopRole::OutboundEndpoint,
            OBEP_RECEIVE,
            OBEP_NEXT,
            OUTBOUND_CREATOR,
            Some(local_router_hash),
            None,
        ),
        BuildDirection::Inbound => (
            HopRole::InboundGateway,
            IBGW_RECEIVE,
            IBGW_NEXT,
            LOCAL_RECEIVE,
            None,
            Some(local_router_hash),
        ),
    };
    let request = BuildRequest {
        direction,
        peer: PeerBuildMaterial {
            router_hash: Hash::from_bytes(*peer.as_bytes()),
            static_encryption_key,
            receive_tunnel: TunnelId::new(receive)
                .map_err(|_| BuildCoordinatorError::Coordinator("invalid receive tunnel id"))?,
            next_tunnel: TunnelId::new(next)
                .map_err(|_| BuildCoordinatorError::Coordinator("invalid next tunnel id"))?,
            role,
        },
        creator_tunnel_id: TunnelId::new(creator)
            .map_err(|_| BuildCoordinatorError::Coordinator("invalid creator tunnel id"))?,
        message_id: 0x5860_2000,
        outbound_reply_router: outbound_reply,
        originator_hash: originator,
    };
    let expiration_seconds = u32::try_from(wall_ms() / 1000)
        .unwrap_or(u32::MAX)
        .saturating_add(60);
    coordinator.submit(
        request,
        delivery,
        bridge,
        BridgeHeader::ShortTransport {
            message_id: 0x5860_2001,
            expiration_seconds,
        },
        rng,
    )?;
    let _ = cancellation;
    Ok(())
}

fn deliver_dispatch_with_ticket(
    delivery: &RouterDeliveryService,
    dispatch: &crate::outbound_lookup::OutboundLookupDispatch,
    cancellation: &CancellationToken,
) -> Option<RouterDeliveryTransport> {
    let mut first_transport = None;
    for cell in &dispatch.deliveries {
        let request = RouterDeliveryRequest::new(
            cell.target(),
            cell.message_bytes().to_vec(),
            DELIVERY_TIMEOUT,
        )
        .ok()?;
        let (outcome, transport, _ticket) = delivery.deliver_with_ticket(request, cancellation);
        if outcome != RouterDeliveryOutcome::Accepted {
            return None;
        }
        if first_transport.is_none() {
            first_transport = transport;
        }
    }
    first_transport
}

#[cfg(test)]
mod tests {
    use crate::destination_tunnels::DestinationTunnelCoordinator;
    use i2pr_netdb::{LookupPolicy, RouterInfoStoreConfig};

    #[test]
    fn trial_publication_rejects_direct_transport_counting() {
        let mut coord = DestinationTunnelCoordinator::new(
            LookupPolicy::default(),
            RouterInfoStoreConfig::default(),
        );
        assert!(coord.note_direct_transport_attempt().is_err());
    }
}