//! Optional public-trial in-process destination: tunneled LeaseSet2 store and
//! distinct-floodfill fetch. Disabled unless `netdb.trial_local_destination` is set.

#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use i2pr_client::routing::OutboundDeliveryPlan;
use i2pr_client::streaming::config::StreamingConfig;
use i2pr_client::streaming::connection::ConnectionId;
use i2pr_client::streaming::transport::{OutboundPacketKind, TransportSendRequest};
use i2pr_client::{
    DestinationId, DestinationIdentity, DestinationOutboundRole, DestinationRouting,
    DestinationRoutingConfig, EciesSessionConfig, EciesSessionManager, InboundLeaseSource,
    SelectedLease, build_signed_lease_set2,
};
use i2pr_crypto::OsRng;
use i2pr_netdb::{
    DEFAULT_MAX_CANDIDATES_CONSIDERED, DEFAULT_MAX_SUGGESTED_HASHES,
    DEFAULT_PER_ATTEMPT_DEADLINE_MS, DEFAULT_SUGGESTED_HASH_LIMIT, DEFAULT_TOTAL_DEADLINE_MS,
    DestinationHash, LeaseSet2ValidationContext, LookupAction, LookupPolicy, RouterHash,
    RouterInfoStoreConfig, ValidatedLeaseSet2, ValidatedRouterInfo, published_version_of,
    router_hash_from_destination, tunnel_peer_eligibility,
};
use i2pr_proto::{
    DatabaseStoreData, DatabaseStoreMessage, Hash, I2npBody, I2npMessage, Lease2, LeaseSet2,
    MAX_I2NP_PAYLOAD_SIZE, MAX_LEASES,
};
use i2pr_runtime::{CancellationToken, ChildScope};
use i2pr_storage::ServiceDestinationStore;
use i2pr_transport::{Deadline, PeerId};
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
use crate::destination_streaming::run_stream_probe;
use crate::destination_tunnels::{
    DestinationTunnelCoordinator, DestinationTunnelError, LeaseStoreIngestOutcome,
    reply_path_for_inbound_route,
};
use crate::exploratory_build::{
    BuildCoordinatorError, BuildCoordinatorOutcome, BuildDirection, BuildRequest,
    ExploratoryBuildCoordinator, PeerBuildMaterial, SubmitResult,
};
use crate::gateway_boundary::{
    GATEWAY_LINK_WAIT_MS, GatewayBoundaryCounter, GatewayBoundaryCounters,
    MAX_GATEWAY_PROBE_SAMPLES, TrialStage,
};
use crate::inbound_dispatch::{InboundDispatchOutcome, dispatch_inbound_tunnel_data};
use crate::netdb_participation::{NetDbDiscoverySpine, PeerParticipationHandle};
use crate::peer_reconcile::{PeerReconcile, PeerReconcileError};
use crate::return_path_boundary::{
    EchoCounter, MAX_PROBE_REPLY_WAITS, ProbeReplyTerminal, RETURN_PATH_REPLY_WAIT_MS,
    ReplyWaitBaseline, ReturnPathBoundaryCounters, prefix_label, prefix_of_bytes,
};
use crate::router_i2np::{
    RouterDeliveryOutcome, RouterDeliveryRequest, RouterDeliveryService, RouterDeliveryTicket,
    RouterDeliveryTransport, RouterI2npOutcome, Ssu2DaemonHandle,
};
use crate::sam::streams::{
    RouterDestinationNetworkState, SamDestinationBridge, SamDestinationHandle,
};
use crate::service_product::wall_ms;
use crate::stream_probe::{StreamProbeAdvance, StreamProbeTarget, StreamProbeTunnelDelivery};

const DELIVERY_TIMEOUT: Duration = Duration::from_secs(30);
const TUNNEL_DEADLINE: Duration = Duration::from_secs(90);
const TRIAL_WIRE_ID_START: u32 = 0x5860_4000;
const PROBE_LOOKUP_MESSAGE: u32 = 0x5860_3101;
const GATEWAY_PROBE_MESSAGE_ID_START: u32 = 0x5860_5100;
const ECHO_NESTED_MESSAGE_ID_START: u32 = 0x5860_6100;
const ECHO_OUTER_MESSAGE_ID_START: u32 = 0x5860_6200;
const TRIAL_LEASE_LIFETIME_SECONDS: u32 = 600;
const MAX_PROBE_GARLIC: usize = 8;
const MAX_SKIPPED_BUILD_PEERS: usize = 8;
const BUILD_RETRY_DELAY_MS: u64 = 2_000;
/// Bounded wait for one requested gateway RouterInfo lookup.
///
/// The lookup policy's total deadline is 5 s and the transport owner drives
/// the spine once a second, so the wait adds cadence and scheduling margin.
const GATEWAY_ROUTERINFO_WAIT_MS: u64 = 12_000;
/// Retry cadence while the bounded requested-resolution queue refuses the
/// gateway.
const GATEWAY_ROUTERINFO_RETRY_MS: u64 = 2_000;
/// Maximum request calls for one gateway-probe attempt.
const MAX_GATEWAY_ROUTERINFO_REQUESTS: u8 = 3;
/// Bounded wait for one requested build-peer dial before rotating
/// to the next validated candidate.
const DIAL_WAIT_TIMEOUT_MS: u64 = 30_000;

/// Tunnel and message ids for one trial build attempt.
///
/// A finished attempt retains its ids for the coordinator's replay window,
/// so the next attempt has to mint a new set. The two directions never share
/// a set either: the second submit would be refused before it is logged.
#[derive(Clone, Copy)]
struct TrialWireIds {
    receive: u32,
    next: u32,
    creator: u32,
    terminal_message: u32,
    outer_message: u32,
}

enum TrialSubmit {
    Submitted,
    Rejected,
    Refused,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DialWait {
    peer: RouterHash,
    deadline_ms: u64,
}

/// One composed trial send sampled for the gateway-boundary probe.
struct GatewayProbeSample {
    gateway: RouterHash,
    destination: DestinationHash,
    send_kind: OutboundPacketKind,
    tunnel_id: u32,
    lease_expiration_seconds: u32,
    selected_lease: SelectedLease,
    source_port: u16,
    destination_port: u16,
    garlic: Vec<u8>,
}

struct GatewayProbeHandle {
    sample: GatewayProbeSample,
    peer: PeerId,
    link_deadline_ms: u64,
}

/// One begun probe attempt waiting for its gateway's validated RouterInfo.
struct GatewayRouterInfoWait {
    sample: GatewayProbeSample,
    deadline_ms: u64,
    next_request_ms: u64,
    requests: u8,
}

struct GatewayReplyWait {
    gateway: RouterHash,
    baseline: ReplyWaitBaseline,
    deadline_ms: u64,
    ticket: Option<RouterDeliveryTicket>,
    writer_recorded: bool,
}

/// The trial destination's own published lease, captured for one bounded
/// echo control attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct OwnPublishedLease {
    gateway: RouterHash,
    tunnel_id: u32,
    expiration_seconds: u32,
}

enum EchoStage {
    AwaitingLink { deadline_ms: u64 },
    AwaitingReply { deadline_ms: u64, message_id: u32 },
}

struct EchoHandle {
    lease: OwnPublishedLease,
    peer: PeerId,
    stage: EchoStage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BuildPeerDecision {
    Submit(RouterHash),
    WaitForDial { peer: RouterHash, deadline_ms: u64 },
    DialExpired(RouterHash),
    NoCandidate,
}

/// Configuration for one trial destination lane.
pub(crate) struct TrialDestinationSpec {
    pub service_id: String,
    pub data_dir: PathBuf,
    pub bootstrap: Option<Arc<StdMutex<Bootstrap>>>,
    pub discovery: Option<Arc<NetDbDiscoverySpine>>,
    pub peer_profiles: Option<PeerParticipationHandle>,
    pub reconcile_period_ms: u64,
    pub exploratory_builds: bool,
    pub local_router_hash: Hash,
    pub router_info_store_config: RouterInfoStoreConfig,
    pub cancellation: CancellationToken,
    pub stream_probe_target: Option<StreamProbeTarget>,
    pub addressbook: crate::addressbook::SharedAddressBook,
    pub addressbook_manager: Arc<crate::addressbook::AddressBookManager>,
    pub indexer_subscriptions: Vec<String>,
    pub gateway_boundary: Arc<GatewayBoundaryCounters>,
    pub return_path: Arc<ReturnPathBoundaryCounters>,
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
    identity: Arc<DestinationIdentity>,
    destination_hash: DestinationHash,
    destination_coordinator: Arc<Mutex<DestinationTunnelCoordinator>>,
    discovery: Option<Arc<NetDbDiscoverySpine>>,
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
    outbound_wire: Option<TrialWireIds>,
    inbound_wire: Option<TrialWireIds>,
    inbound_gateway_tunnel: Option<u32>,
    next_wire_id: u32,
    skipped_build_peers: Vec<RouterHash>,
    /// Bounded outbound-dial wait for one validated build-peer candidate.
    dial_wait: Option<DialWait>,
    /// Peer whose missing NTCP2 link was already logged while waiting.
    ntcp2_link_wait: Option<RouterHash>,
    /// Earliest time another build or publication may be attempted.
    build_retry_after_ms: u64,
    rng: ChaCha8Rng,
    cancellation: CancellationToken,
    signed_lease_set2: Option<LeaseSet2>,
    stream_probe_target: Option<StreamProbeTarget>,
    addressbook: crate::addressbook::SharedAddressBook,
    addressbook_manager: Arc<crate::addressbook::AddressBookManager>,
    indexer_subscriptions: Vec<String>,
    indexer_spawned: bool,
    indexer_unresolved_logged: bool,
    next_probe_lookup_message: u32,
    probe_bridge: Option<SamDestinationHandle>,
    probe_spawned: bool,
    probe_lookup_id: Option<u64>,
    probe_remote: Option<DestinationHash>,
    probe_lookup_completed: bool,
    /// The pending indexer lookup reached its deadline and should rotate
    /// on the same request id. A fresh lookup would ask the closest local
    /// floodfill again and drop the peers a search reply already named.
    probe_lookup_due: bool,
    probe_search_replies: Vec<Vec<u8>>,
    probe_garlic: Vec<Vec<u8>>,
    gateway_boundary: Arc<GatewayBoundaryCounters>,
    gateway_probe: Option<GatewayProbeHandle>,
    gateway_routerinfo_wait: Option<GatewayRouterInfoWait>,
    gateway_probe_queue: VecDeque<GatewayProbeSample>,
    gateway_probe_next_message_id: u32,
    return_path: Arc<ReturnPathBoundaryCounters>,
    gateway_reply_waits: VecDeque<GatewayReplyWait>,
    own_published_lease: Option<OwnPublishedLease>,
    echo: Option<EchoHandle>,
    echo_attempted: bool,
    echo_message_id: Option<u32>,
    echo_next_nested_message_id: u32,
    echo_next_outer_message_id: u32,
}

/// Material for one in-process streaming probe task.
pub(crate) struct TrialProbeLaunch {
    bridge: SamDestinationHandle,
    target: StreamProbeTarget,
    local_hash: DestinationHash,
    local_id: DestinationId,
    gateway_boundary: Arc<GatewayBoundaryCounters>,
    return_path: Arc<ReturnPathBoundaryCounters>,
}

/// LeaseSet walk for the trial destination.
///
/// The shared default stops after eight peers. A public LeaseSet lookup is
/// still receiving closer hashes at that point, so this walk may use every
/// candidate the selector is allowed to hold.
/// Floodfill order for one LeaseSet lookup.
///
/// The wire key stays the destination hash. The peers asked are the
/// floodfills closest to that hash's daily routing key.
fn lease_lookup_routing_key(remote: DestinationHash, now_ms: u64) -> RouterHash {
    let target = router_hash_from_destination(remote);
    match i2pr_netdb::daily_routing_key(&target, i2pr_proto::Date::from_millis(now_ms)) {
        Ok(key) => RouterHash::from_hash(key),
        Err(_) => target,
    }
}

fn trial_lookup_policy() -> LookupPolicy {
    LookupPolicy::new(
        DEFAULT_MAX_CANDIDATES_CONSIDERED,
        DEFAULT_MAX_CANDIDATES_CONSIDERED,
        DEFAULT_MAX_SUGGESTED_HASHES,
        DEFAULT_SUGGESTED_HASH_LIMIT,
        DEFAULT_TOTAL_DEADLINE_MS,
        DEFAULT_PER_ATTEMPT_DEADLINE_MS,
    )
    .expect("trial lookup policy fits the candidate ceiling")
}

/// Material for one in-process indexer page fetch.
pub(crate) struct IndexerFetchLaunch {
    bridge: SamDestinationHandle,
    targets: Vec<crate::indexer_page::IndexerPageTarget>,
    local_hash: DestinationHash,
    local_id: DestinationId,
    addressbook: Arc<crate::addressbook::AddressBookManager>,
    gateway_boundary: Arc<GatewayBoundaryCounters>,
    return_path: Arc<ReturnPathBoundaryCounters>,
}

impl TrialDestinationRunner {
    pub(crate) fn new(spec: TrialDestinationSpec) -> Result<Self, TrialDestinationError> {
        if spec.service_id.trim().is_empty() {
            return Err(TrialDestinationError::Identity(
                "trial destination service id is empty".to_owned(),
            ));
        }
        let identity = Arc::new(load_or_create_identity(&spec.data_dir, &spec.service_id)?);
        let destination_hash = identity.id().as_netdb_key();
        let destination_coordinator = Arc::new(Mutex::new(DestinationTunnelCoordinator::new(
            trial_lookup_policy(),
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
        // One quiet peer and one refusal must not exhaust the candidate list.
        build_coordinator.set_failure_threshold(64);
        build_coordinator.advance_time(wall_ms());
        let rng = ChaCha8Rng::try_from_os_rng().map_err(|_| {
            TrialDestinationError::Identity("operating system randomness unavailable".to_owned())
        })?;
        let _ = spec.exploratory_builds;
        Ok(Self {
            identity,
            destination_hash,
            destination_coordinator,
            discovery: spec.discovery,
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
            outbound_wire: None,
            inbound_wire: None,
            inbound_gateway_tunnel: None,
            next_wire_id: TRIAL_WIRE_ID_START,
            skipped_build_peers: Vec::new(),
            dial_wait: None,
            ntcp2_link_wait: None,
            build_retry_after_ms: 0,
            rng,
            cancellation: spec.cancellation,
            signed_lease_set2: None,
            stream_probe_target: spec.stream_probe_target,
            addressbook: spec.addressbook,
            addressbook_manager: spec.addressbook_manager,
            indexer_subscriptions: spec.indexer_subscriptions,
            indexer_spawned: false,
            indexer_unresolved_logged: false,
            next_probe_lookup_message: PROBE_LOOKUP_MESSAGE,
            probe_bridge: None,
            probe_spawned: false,
            probe_lookup_id: None,
            probe_remote: None,
            probe_lookup_completed: false,
            probe_lookup_due: false,
            probe_search_replies: Vec::new(),
            probe_garlic: Vec::new(),
            gateway_boundary: spec.gateway_boundary,
            gateway_probe: None,
            gateway_routerinfo_wait: None,
            gateway_probe_queue: VecDeque::new(),
            gateway_probe_next_message_id: GATEWAY_PROBE_MESSAGE_ID_START,
            return_path: spec.return_path,
            gateway_reply_waits: VecDeque::new(),
            own_published_lease: None,
            echo: None,
            echo_attempted: false,
            echo_message_id: None,
            echo_next_nested_message_id: ECHO_NESTED_MESSAGE_ID_START,
            echo_next_outer_message_id: ECHO_OUTER_MESSAGE_ID_START,
        })
    }

    pub(crate) async fn advance_tick(
        &mut self,
        handle: &Ssu2DaemonHandle,
        lifecycle: &crate::service_lifecycle::ServiceLifecycleController,
    ) {
        let now_ms = wall_ms();
        self.advance_gateway_probe_for_lifecycle(handle.delivery(), lifecycle);
        let expired = {
            let mut coord = self.destination_coordinator.lock().await;
            coord.advance_time(now_ms);
            if let Some(lookup_id) = self.probe_lookup_id
                && !self.probe_lookup_completed
                && lifecycle.admission_open()
                && coord.lookup_deadline_reached(lookup_id)
                && coord.defer_lookup_deadline(lookup_id)
            {
                self.probe_lookup_due = true;
            }
            coord.expire_lookups()
        };
        if let Some(lookup_id) = self.probe_lookup_id
            && !self.probe_lookup_completed
            && expired.contains(&lookup_id)
        {
            self.probe_lookup_id = None;
            self.probe_lookup_due = false;
            tracing::info!("indexer lookup stopped");
        }
        self.build_coordinator.advance_time(now_ms);
        let _ = self.peer_reconcile.run(now_ms).await;
        for outcome in self.build_coordinator.expire_pending() {
            self.apply_build_outcome(outcome);
        }
        if !lifecycle.admission_open()
            || matches!(self.phase, TrialPhase::Failed | TrialPhase::Completed)
        {
            return;
        }
        match self.phase {
            TrialPhase::WaitingForNetwork => self.try_begin_builds(handle, lifecycle).await,
            TrialPhase::BuildingTunnels => {
                if !self.outbound_build_submitted || !self.inbound_build_submitted {
                    self.try_begin_builds(handle, lifecycle).await;
                }
            }
            TrialPhase::Publishing => self.try_publish(handle, now_ms, lifecycle).await,
            TrialPhase::LookingUp { lookup_id }
                if lookup_id == u64::MAX || expired.contains(&lookup_id) =>
            {
                self.retry_distinct_lookup(handle, now_ms, lifecycle).await;
            }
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
        self.return_path.note_inbound_considered();
        if matches!(self.phase, TrialPhase::LookingUp { .. }) || self.probe_bridge.is_some() {
            self.accept_tunnel_payload(message, now_ms).await;
        } else {
            self.return_path.note_inbound_phase_gated();
        }
    }

    fn apply_build_outcome(&mut self, outcome: BuildCoordinatorOutcome) {
        if let BuildCoordinatorOutcome::Installed {
            direction, slot, ..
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
                    // The registry keys the inbound endpoint by the gateway's
                    // next tunnel, which is the local receive id. The lease
                    // names the gateway's own receive tunnel.
                    if let Some(wire) = self.inbound_wire {
                        self.inbound_local_receive = TunnelId::new(wire.next).ok();
                        self.inbound_gateway_tunnel = Some(wire.receive);
                    }
                }
            }
            if self.outbound_role.is_some() && self.inbound_local_receive.is_some() {
                self.phase = TrialPhase::Publishing;
            }
            return;
        }
        self.release_uninstalled_direction(outcome.direction());
    }

    fn release_uninstalled_direction(&mut self, direction: BuildDirection) {
        match direction {
            BuildDirection::Outbound if self.outbound_role.is_none() => {
                self.outbound_build_submitted = false;
                self.outbound_wire = None;
            }
            BuildDirection::Inbound if self.inbound_local_receive.is_none() => {
                self.inbound_build_submitted = false;
                self.inbound_wire = None;
            }
            _ => return,
        }
        if self.outbound_role.is_none()
            && self.inbound_local_receive.is_none()
            && !self.outbound_build_submitted
            && !self.inbound_build_submitted
        {
            if let Some(peer) = self.build_peer.take() {
                self.note_skipped_build_peer(peer);
            }
            self.dial_wait = None;
            self.ntcp2_link_wait = None;
        }
        self.build_retry_after_ms = wall_ms().saturating_add(BUILD_RETRY_DELAY_MS);
    }

    /// Clears one direction's cached wire IDs and submitted flag after a
    /// synchronous rejection. The other direction keeps its own IDs and
    /// submission; the next attempt allocates a fresh five-ID set.
    fn clear_rejected_build(&mut self, direction: BuildDirection) {
        match direction {
            BuildDirection::Outbound => {
                self.outbound_build_submitted = false;
                self.outbound_wire = None;
            }
            BuildDirection::Inbound => {
                self.inbound_build_submitted = false;
                self.inbound_wire = None;
            }
        }
    }

    fn note_skipped_build_peer(&mut self, peer: RouterHash) {
        if self.skipped_build_peers.contains(&peer) {
            return;
        }
        if self.skipped_build_peers.len() >= MAX_SKIPPED_BUILD_PEERS {
            self.skipped_build_peers.remove(0);
        }
        self.skipped_build_peers.push(peer);
    }

    fn wire_ids(&mut self, direction: BuildDirection) -> TrialWireIds {
        let slot = match direction {
            BuildDirection::Outbound => &mut self.outbound_wire,
            BuildDirection::Inbound => &mut self.inbound_wire,
        };
        if let Some(wire) = *slot {
            return wire;
        }
        let wire = allocate_trial_wire_ids(&mut self.next_wire_id);
        *slot = Some(wire);
        wire
    }

    async fn try_begin_builds(
        &mut self,
        handle: &Ssu2DaemonHandle,
        lifecycle: &crate::service_lifecycle::ServiceLifecycleController,
    ) {
        let now_ms = wall_ms();
        if now_ms < self.build_retry_after_ms {
            return;
        }
        let delivery = handle.delivery().clone();
        // The store/fetch floodfill pair is selected once,
        // independently of the build peer, and publication/lookup keep
        // targeting those distinct version-gated floodfills.
        if self.store_floodfill.is_none() || self.fetch_floodfill.is_none() {
            let mut live_floodfills: Vec<RouterHash> = delivery
                .live_session_peers()
                .into_iter()
                .map(|peer| RouterHash::from_bytes(*peer.hash().as_bytes()))
                .collect();
            live_floodfills.extend(
                delivery
                    .live_ntcp2_peers()
                    .into_iter()
                    .map(|peer| RouterHash::from_bytes(*peer.hash().as_bytes())),
            );
            live_floodfills.sort();
            live_floodfills.dedup();
            let pair = {
                let coord = self.destination_coordinator.lock().await;
                distinct_floodfill_pair(&coord, self.destination_hash, &live_floodfills)
            };
            let Some((store_ff, fetch_ff)) = pair else {
                self.build_retry_after_ms = now_ms.saturating_add(BUILD_RETRY_DELAY_MS);
                return;
            };
            self.store_floodfill = Some(store_ff);
            self.fetch_floodfill = Some(fetch_ff);
        }
        let can_reselect = self.outbound_role.is_none()
            && self.inbound_local_receive.is_none()
            && !self.outbound_build_submitted
            && !self.inbound_build_submitted;
        let build_peer = if can_reselect {
            // The one-hop build peer is a live authenticated NTCP2
            // peer with a validated, version-eligible record. A live
            // SSU2-only session is never a build candidate: the public
            // trial requires an NTCP2 first hop. The floodfill pair stays
            // independent of this choice.
            let ntcp2_live: Vec<RouterHash> = delivery
                .live_ntcp2_peers()
                .into_iter()
                .map(|peer| RouterHash::from_bytes(*peer.hash().as_bytes()))
                .collect();
            let decision = {
                let coord = self.destination_coordinator.lock().await;
                decide_build_peer(
                    &coord,
                    &ntcp2_live,
                    &self.skipped_build_peers,
                    self.store_floodfill,
                    self.fetch_floodfill,
                    self.dial_wait.map(|wait| (wait.peer, wait.deadline_ms)),
                    now_ms,
                )
            };
            if !lifecycle.admission_open() {
                return;
            }
            match decision {
                BuildPeerDecision::Submit(peer) => {
                    self.dial_wait = None;
                    self.build_peer = Some(peer);
                    peer
                }
                BuildPeerDecision::WaitForDial { peer, deadline_ms } => {
                    let starting_wait = self.dial_wait.map(|wait| wait.peer) != Some(peer);
                    self.dial_wait = Some(DialWait { peer, deadline_ms });
                    let peer_id = PeerId::from_hash(Hash::from_bytes(*peer.as_bytes()));
                    let requested = delivery.request_outbound_dial(peer_id);
                    if starting_wait {
                        tracing::info!(
                            peer_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(
                                peer.as_bytes()
                            ),
                            dial_request_queued = requested,
                            "trial destination waiting for an authenticated session before building"
                        );
                    }
                    self.build_retry_after_ms = now_ms.saturating_add(BUILD_RETRY_DELAY_MS);
                    return;
                }
                BuildPeerDecision::DialExpired(peer) => {
                    self.dial_wait = None;
                    self.note_skipped_build_peer(peer);
                    if self.build_peer == Some(peer) {
                        self.build_peer = None;
                    }
                    tracing::info!(
                        peer_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(
                            peer.as_bytes()
                        ),
                        "trial destination skipped a build peer after the bounded dial wait"
                    );
                    self.build_retry_after_ms = now_ms.saturating_add(BUILD_RETRY_DELAY_MS);
                    return;
                }
                BuildPeerDecision::NoCandidate => {
                    self.build_retry_after_ms = now_ms.saturating_add(BUILD_RETRY_DELAY_MS);
                    return;
                }
            }
        } else {
            match self.build_peer {
                Some(peer) => peer,
                None => return,
            }
        };
        // The build is only ever emitted over a live authenticated NTCP2
        // link. A missing link queues one dial and waits; it never lets
        // the build fall through to the SSU2 service.
        let build_peer_id = PeerId::from_hash(Hash::from_bytes(*build_peer.as_bytes()));
        if !lifecycle.admission_open() {
            return;
        }
        if delivery.ntcp2_peer_link(build_peer_id).is_none() {
            let requested = delivery.request_outbound_dial(build_peer_id);
            if self.ntcp2_link_wait != Some(build_peer) {
                self.ntcp2_link_wait = Some(build_peer);
                tracing::info!(
                    peer_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(
                        build_peer.as_bytes()
                    ),
                    dial_request_queued = requested,
                    "trial destination waiting for an authenticated ntcp2 link before building"
                );
            }
            self.build_retry_after_ms = now_ms.saturating_add(BUILD_RETRY_DELAY_MS);
            return;
        }
        self.ntcp2_link_wait = None;
        let static_key = {
            let coord = self.destination_coordinator.lock().await;
            router_encryption_key(&coord, &build_peer)
        };
        let Some(static_key) = static_key else {
            if !self.outbound_build_submitted && !self.inbound_build_submitted {
                self.note_skipped_build_peer(build_peer);
                self.build_peer = None;
            }
            self.build_retry_after_ms = now_ms.saturating_add(BUILD_RETRY_DELAY_MS);
            return;
        };
        let bridge = ShortBuildI2npBridge::new();
        let cancellation = self.cancellation.clone();
        let mut rejected = false;
        if lifecycle.admission_open() && !self.outbound_build_submitted {
            let wire = self.wire_ids(BuildDirection::Outbound);
            match submit_trial_build(
                &mut self.build_coordinator,
                &delivery,
                &bridge,
                BuildDirection::Outbound,
                build_peer,
                static_key,
                self.local_router_hash,
                wire,
                &mut self.rng,
                &cancellation,
            ) {
                TrialSubmit::Submitted => self.outbound_build_submitted = true,
                TrialSubmit::Rejected | TrialSubmit::Refused => {
                    self.clear_rejected_build(BuildDirection::Outbound);
                    rejected = true;
                }
            }
        }
        if lifecycle.admission_open() && !self.inbound_build_submitted {
            let wire = self.wire_ids(BuildDirection::Inbound);
            match submit_trial_build(
                &mut self.build_coordinator,
                &delivery,
                &bridge,
                BuildDirection::Inbound,
                build_peer,
                static_key,
                self.local_router_hash,
                wire,
                &mut self.rng,
                &cancellation,
            ) {
                TrialSubmit::Submitted => self.inbound_build_submitted = true,
                TrialSubmit::Rejected | TrialSubmit::Refused => {
                    self.clear_rejected_build(BuildDirection::Inbound);
                    rejected = true;
                }
            }
        }
        if self.outbound_build_submitted || self.inbound_build_submitted {
            self.phase = TrialPhase::BuildingTunnels;
        }
        if rejected
            && !self.outbound_build_submitted
            && !self.inbound_build_submitted
            && let Some(peer) = self.build_peer.take()
        {
            self.note_skipped_build_peer(peer);
        }
        if !self.outbound_build_submitted || !self.inbound_build_submitted {
            self.build_retry_after_ms = now_ms.saturating_add(BUILD_RETRY_DELAY_MS);
        }
    }

    async fn try_publish(
        &mut self,
        handle: &Ssu2DaemonHandle,
        now_ms: u64,
        lifecycle: &crate::service_lifecycle::ServiceLifecycleController,
    ) {
        if now_ms < self.build_retry_after_ms {
            return;
        }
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
        let gateway_tunnel = match self.inbound_gateway_tunnel {
            Some(tunnel) => tunnel,
            None => return,
        };
        let published = u32::try_from(now_ms / 1000).unwrap_or(u32::MAX);
        let tunnel_expires = published.saturating_add(TRIAL_LEASE_LIFETIME_SECONDS);
        let lease_source = trial_lease_source(build_peer, gateway_tunnel, published);
        let ls2 = match build_signed_lease_set2(&self.identity, &[lease_source], published) {
            Ok(ls2) => {
                self.signed_lease_set2 = Some(ls2.clone());
                self.own_published_lease = Some(OwnPublishedLease {
                    gateway: build_peer,
                    tunnel_id: gateway_tunnel,
                    expiration_seconds: tunnel_expires,
                });
                ls2
            }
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
            if !lifecycle.admission_open() {
                return;
            }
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
        let Some(first_transport) = lifecycle
            .admission_open()
            .then(|| deliver_dispatch_with_ticket(&delivery, &dispatch, &cancellation))
            .flatten()
        else {
            let mut coord = self.destination_coordinator.lock().await;
            let _ = coord.cancel_ls2_publication(publication_id);
            self.outbound_role = Some(outbound_role);
            self.build_retry_after_ms = wall_ms().saturating_add(2_000);
            return;
        };
        {
            let mut coord = self.destination_coordinator.lock().await;
            coord.observe_leaseset_store_via_tunnel(first_transport.as_str(), &proof);
        }
        let lookup = self
            .begin_distinct_lookup(handle, local_receive, &outbound_role, now_ms, lifecycle)
            .await;
        self.outbound_role = Some(outbound_role);
        if let Err(error) = lookup {
            tracing::warn!(reason = %error, "trial destination lookup refused to start");
            self.phase = TrialPhase::LookingUp {
                lookup_id: u64::MAX,
            };
            self.build_retry_after_ms = wall_ms().saturating_add(2_000);
        }
    }

    async fn rotate_fetch_floodfill(&mut self) {
        let Some(store) = self.store_floodfill else {
            return;
        };
        let next = {
            let coord = self.destination_coordinator.lock().await;
            next_distinct_floodfill(&coord, self.destination_hash, store, self.fetch_floodfill)
        };
        if let Some(peer) = next {
            self.fetch_floodfill = Some(peer);
        }
    }

    async fn retry_distinct_lookup(
        &mut self,
        handle: &Ssu2DaemonHandle,
        now_ms: u64,
        lifecycle: &crate::service_lifecycle::ServiceLifecycleController,
    ) {
        if now_ms < self.build_retry_after_ms {
            return;
        }
        let Some(local_receive) = self.inbound_local_receive else {
            return;
        };
        let Some(outbound_role) = self.outbound_role.take() else {
            return;
        };
        self.rotate_fetch_floodfill().await;
        let lookup = self
            .begin_distinct_lookup(handle, local_receive, &outbound_role, now_ms, lifecycle)
            .await;
        self.outbound_role = Some(outbound_role);
        if lookup.is_ok()
            && let Some(fetch) = self.fetch_floodfill
        {
            tracing::info!(
                fetch_floodfill_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(
                    fetch.as_bytes()
                ),
                "trial destination lookup sent again"
            );
        }
        if let Err(error) = lookup {
            tracing::warn!(
                reason = %error,
                "trial destination lookup was not sent again"
            );
            self.phase = TrialPhase::LookingUp {
                lookup_id: u64::MAX,
            };
            self.build_retry_after_ms = wall_ms().saturating_add(2_000);
        }
    }

    async fn begin_distinct_lookup(
        &mut self,
        handle: &Ssu2DaemonHandle,
        local_receive: TunnelId,
        outbound_role: &OutboundGatewayRole,
        now_ms: u64,
        lifecycle: &crate::service_lifecycle::ServiceLifecycleController,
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
        let reply_path =
            reply_path_for_inbound_route(self.build_coordinator.registry(), local_receive)
                .map_err(|_| DestinationTunnelError::InvalidReplyPath)?;
        let (lookup_id, action) = {
            let mut coord = self.destination_coordinator.lock().await;
            if !lifecycle.admission_open() {
                return Err(DestinationTunnelError::Cancelled);
            }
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
        if !lifecycle.admission_open() {
            let mut coord = self.destination_coordinator.lock().await;
            let _ = coord.cancel_lookup(lookup_id);
            return Err(DestinationTunnelError::Cancelled);
        }
        if deliver_dispatch_with_ticket(&delivery, &dispatch, &cancellation).is_none() {
            return Err(DestinationTunnelError::Outbound(
                "lookup delivery rejected".to_owned(),
            ));
        }
        self.phase = TrialPhase::LookingUp { lookup_id };
        Ok(())
    }

    async fn accept_tunnel_payload(&mut self, message: &I2npMessage, now_ms: u64) {
        let cell = match message.body() {
            I2npBody::TunnelData(cell) => cell.clone(),
            _ => {
                self.return_path.note_inbound_non_tunnel_body();
                return;
            }
        };
        let outcome = match dispatch_inbound_tunnel_data(
            self.build_coordinator.registry_mut(),
            &cell,
            now_ms,
        ) {
            Ok(outcome) => {
                self.return_path.note_inbound_outcome(&outcome);
                outcome
            }
            Err(error) => {
                self.return_path.note_inbound_error(&error);
                return;
            }
        };
        match outcome {
            InboundDispatchOutcome::DatabaseStoreComplete { bytes } => {
                let Ok(envelope) = I2npMessage::decode_standard(&bytes, MAX_I2NP_PAYLOAD_SIZE)
                else {
                    return;
                };
                let now_secs = u32::try_from(now_ms / 1000).unwrap_or(0);
                let store_type = recovered_store_type(&envelope);
                if let Some(store_type) = store_type {
                    tracing::info!(store_type, "recovered database store");
                }
                log_recovered_lease_set2_keys(&envelope);
                self.log_recovered_lease_gateways(&envelope, now_secs);
                let key = database_store_destination(&envelope);
                if classic_leaseset_completes_probe(
                    store_type,
                    key,
                    self.probe_lookup_id.is_some(),
                    self.probe_lookup_completed,
                    self.probe_remote,
                ) {
                    tracing::info!(
                        store_type = "leaseset",
                        "indexer lookup matched a classic leaseset"
                    );
                    if let (Some(lookup_id), Some(destination)) = (self.probe_lookup_id, key) {
                        self.finish_probe_classic_ingest(lookup_id, destination)
                            .await;
                    }
                }
                if store_type == Some("leaseset2") {
                    if let TrialPhase::LookingUp { lookup_id } = self.phase
                        && key == Some(self.destination_hash)
                    {
                        self.finish_lease_ingest(lookup_id, &envelope, now_secs)
                            .await;
                    }
                    if let Some(lookup_id) = self.probe_lookup_id
                        && !self.probe_lookup_completed
                        && key == self.probe_remote
                    {
                        self.finish_probe_ingest(lookup_id, &envelope, now_secs)
                            .await;
                    }
                }
            }
            InboundDispatchOutcome::DatabaseSearchReplyComplete { bytes } => {
                if let TrialPhase::LookingUp { lookup_id } = self.phase
                    && lookup_id != u64::MAX
                {
                    let mut coord = self.destination_coordinator.lock().await;
                    let _ = coord.cancel_lookup(lookup_id);
                }
                if matches!(self.phase, TrialPhase::LookingUp { .. }) {
                    tracing::info!("trial destination lookup returned a search reply");
                    self.phase = TrialPhase::LookingUp {
                        lookup_id: u64::MAX,
                    };
                    self.build_retry_after_ms = 0;
                }
                if self.probe_lookup_id.is_some()
                    && !self.probe_lookup_completed
                    && self.probe_search_replies.len() < 8
                    && self
                        .probe_remote
                        .is_some_and(|remote| search_reply_matches_destination(&bytes, remote))
                {
                    self.probe_search_replies.push(bytes);
                }
            }
            InboundDispatchOutcome::GarlicComplete { bytes } => {
                self.handle_recovered_garlic(&bytes);
            }
            _ => {}
        }
    }

    /// Logs the recovered LeaseSet2 lease gateways with local bootstrap
    /// validated-store presence only. No remote state or reachability is
    /// inferred.
    fn log_recovered_lease_gateways(&self, envelope: &I2npMessage, now_seconds: u32) {
        let I2npBody::DatabaseStore(message) = envelope.body() else {
            return;
        };
        let DatabaseStoreData::LeaseSet2(lease_set) = &message.data else {
            return;
        };
        let destination_prefix = lease_set
            .key_hash()
            .map(|hash| prefix_label(prefix_of_bytes(hash.as_bytes())))
            .unwrap_or_else(|_| "unattributed".to_owned());
        let observation = observe_lease_gateways(lease_set.leases(), now_seconds, |gateway| {
            let gateway = RouterHash::from_bytes(*gateway.as_bytes());
            self.peer_reconcile.validated_record(&gateway).is_some()
        });
        tracing::info!(
            destination_prefix = %destination_prefix,
            lease_count = observation.lease_count,
            expired_lease_count = observation.expired_lease_count,
            unexpired_lease_count = observation.unexpired_lease_count,
            router_info_present_count = observation.router_info_present_count,
            minimum_remaining_seconds = observation.minimum_remaining_seconds,
            "recovered leaseset2 lease gateways"
        );
        for lease in &observation.leases {
            tracing::info!(
                destination_prefix = %destination_prefix,
                lease_index = lease.lease_index,
                gateway_prefix = %prefix_label(lease.gateway_prefix),
                router_info_present = lease.router_info_present,
                lease_expired = lease.lease_expired,
                remaining_seconds = lease.remaining_seconds,
                "recovered leaseset2 lease gateway"
            );
        }
    }

    /// Attributes one recovered garlic message: a matching echo reply is
    /// counted and dropped before the trial destination's garlic queue, so
    /// it cannot consume bounded probe capacity or perturb the trial path.
    fn handle_recovered_garlic(&mut self, bytes: &[u8]) {
        self.return_path.note_garlic_recovered();
        if let Some(echo_id) = standard_message_id(bytes) {
            if self.echo_message_id == Some(echo_id) {
                let awaiting = matches!(
                    self.echo.as_ref().map(|handle| &handle.stage),
                    Some(EchoStage::AwaitingReply { message_id, .. }) if *message_id == echo_id
                );
                if awaiting {
                    self.echo = None;
                    self.return_path.note_echo(EchoCounter::InboundReceived);
                    tracing::info!(echo_message_id = echo_id, "return path echo received");
                } else {
                    self.return_path.note_echo(EchoCounter::LateDropped);
                }
                return;
            }
            if matches!(
                self.echo.as_ref().map(|handle| &handle.stage),
                Some(EchoStage::AwaitingReply { .. })
            ) {
                self.return_path.note_echo(EchoCounter::InboundMismatch);
            }
        }
        if self.probe_bridge.is_some() {
            if self.probe_garlic.len() < MAX_PROBE_GARLIC {
                tracing::info!(garlic_bytes = bytes.len(), "trial inbound garlic recovered");
                self.probe_garlic.push(bytes.to_vec());
            } else {
                self.return_path.note_garlic_queue_full();
            }
        } else {
            self.return_path.note_garlic_dispatch_unavailable();
        }
    }

    async fn finish_lease_ingest(&mut self, lookup_id: u64, envelope: &I2npMessage, now_secs: u32) {
        let ingest = {
            let mut coord = self.destination_coordinator.lock().await;
            coord.ingest_tunnel_lease_store(lookup_id, envelope, now_secs)
        };
        if matches!(ingest, Ok(LeaseStoreIngestOutcome::Completed { .. })) {
            self.phase = TrialPhase::Completed;
        }
    }

    async fn finish_probe_ingest(&mut self, lookup_id: u64, envelope: &I2npMessage, now_secs: u32) {
        let ingest = {
            let mut coord = self.destination_coordinator.lock().await;
            coord.ingest_tunnel_lease_store(lookup_id, envelope, now_secs)
        };
        if matches!(ingest, Ok(LeaseStoreIngestOutcome::Completed { .. })) {
            self.probe_lookup_completed = true;
        }
    }

    async fn finish_probe_classic_ingest(&mut self, lookup_id: u64, destination: DestinationHash) {
        let completed = {
            let mut coord = self.destination_coordinator.lock().await;
            coord
                .complete_classic_lease_lookup(lookup_id, destination)
                .is_ok()
        };
        if completed {
            self.probe_lookup_completed = true;
        }
    }

    /// Installs router-backed streaming state once a tunnel and signed LeaseSet exist.
    ///
    /// A later call returns the same bridge when the task has not been spawned yet,
    /// so a refused spawn does not take the outbound role a second time.
    pub(crate) fn indexer_configured(&self) -> bool {
        !self.indexer_subscriptions.is_empty()
    }

    /// Drops a finished or abandoned remote lookup so the next indexer can use the seam.
    pub(crate) async fn clear_probe_lookup(&mut self) {
        if let Some(lookup_id) = self.probe_lookup_id.take() {
            let mut coord = self.destination_coordinator.lock().await;
            let _ = coord.cancel_lookup(lookup_id);
        }
        self.probe_remote = None;
        self.probe_lookup_completed = false;
        self.probe_lookup_due = false;
        self.probe_search_replies.clear();
        let discarded = self.probe_garlic.len();
        self.probe_garlic.clear();
        self.return_path
            .note_garlic_discarded_before_dispatch(discarded);
    }

    fn take_probe_lookup_due(&mut self) -> bool {
        std::mem::take(&mut self.probe_lookup_due)
    }

    fn take_probe_search_replies(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.probe_search_replies)
    }

    fn resolve_indexer_targets(&self) -> Vec<crate::indexer_page::IndexerPageTarget> {
        self.indexer_subscriptions
            .iter()
            .filter_map(|url| {
                let (host, _) = crate::indexer_page::subscription_endpoint(url)?;
                let entry = self.addressbook.lookup(&host)?;
                crate::indexer_page::target_from_subscription(url, &entry.destination)
            })
            .collect()
    }

    /// Installs router-backed streaming state for an indexer page fetch.
    pub(crate) fn prepare_indexer(&mut self) -> Option<IndexerFetchLaunch> {
        if !self.indexer_configured() || self.indexer_spawned {
            return None;
        }
        let targets = self.resolve_indexer_targets();
        if targets.is_empty() {
            if !self.indexer_unresolved_logged {
                self.indexer_unresolved_logged = true;
                tracing::warn!(
                    subscriptions = self.indexer_subscriptions.len(),
                    "indexer subscription did not resolve to a stored destination"
                );
            }
            return None;
        }
        let bridge = self.streaming_bridge()?;
        Some(IndexerFetchLaunch {
            bridge,
            targets,
            local_hash: self.destination_hash,
            local_id: self.identity.id(),
            addressbook: Arc::clone(&self.addressbook_manager),
            gateway_boundary: Arc::clone(&self.gateway_boundary),
            return_path: Arc::clone(&self.return_path),
        })
    }

    pub(crate) fn mark_indexer_spawned(&mut self) {
        self.indexer_spawned = true;
    }

    fn streaming_bridge(&mut self) -> Option<SamDestinationHandle> {
        if let Some(bridge) = &self.probe_bridge {
            return Some(bridge.clone());
        }
        if !matches!(
            self.phase,
            TrialPhase::LookingUp { .. } | TrialPhase::Completed
        ) {
            return None;
        }
        let ls2 = self.signed_lease_set2.clone()?;
        self.outbound_role.as_ref()?;
        let local_receive = self.inbound_local_receive?;
        let now_ms = wall_ms();
        let now_seconds = u32::try_from(now_ms / 1000).unwrap_or(0);
        let expires_at_ms = now_ms.saturating_add(600_000);
        let validated = ValidatedLeaseSet2::from_lease_set2(
            ls2.clone(),
            Some(self.destination_hash),
            LeaseSet2ValidationContext::new(now_seconds),
        )
        .ok()?;
        let outbound_role = self.outbound_role.take()?;
        let network = RouterDestinationNetworkState::new(
            self.identity.id(),
            DestinationRouting::new(DestinationRoutingConfig::balanced()),
            EciesSessionManager::new(EciesSessionConfig::balanced()),
            DestinationOutboundRole::from_role(outbound_role, expires_at_ms),
            ls2,
            validated,
            vec![local_receive.get()],
            expires_at_ms,
            expires_at_ms,
        );
        let mut bridge = SamDestinationBridge::with_router_identity(
            Arc::clone(&self.identity),
            now_seconds,
            StreamingConfig::balanced(),
        );
        if let Err(error) = bridge.install_router_network_state(network, now_ms) {
            tracing::warn!(reason = %error, "trial streaming bridge refused");
            return None;
        }
        let handle = SamDestinationHandle::new(bridge);
        self.probe_bridge = Some(handle.clone());
        Some(handle)
    }

    pub(crate) fn prepare_probe(&mut self) -> Option<TrialProbeLaunch> {
        let target = self.stream_probe_target?;
        if self.probe_spawned || self.indexer_configured() {
            return None;
        }
        let bridge = self.streaming_bridge()?;
        Some(TrialProbeLaunch {
            bridge,
            target,
            local_hash: self.destination_hash,
            local_id: self.identity.id(),
            gateway_boundary: Arc::clone(&self.gateway_boundary),
            return_path: Arc::clone(&self.return_path),
        })
    }

    pub(crate) fn mark_probe_spawned(&mut self) {
        self.probe_spawned = true;
    }

    async fn probe_lookup_slot_ready(&self) -> bool {
        if matches!(self.phase, TrialPhase::Failed) {
            return false;
        }
        self.destination_coordinator.lock().await.pending_len() == 0
    }

    fn probe_lookup_should_stop(&self) -> bool {
        matches!(self.phase, TrialPhase::Failed) || self.cancellation.is_cancelled()
    }

    /// Files the remote LeaseSet lookup once the publication lookup has released the seam.
    pub(crate) async fn start_probe_lookup(
        &mut self,
        bridge: &SamDestinationHandle,
        delivery: &RouterDeliveryService,
        remote: DestinationHash,
    ) -> bool {
        if self.probe_lookup_id.is_some() {
            return true;
        }
        let Some(local_receive) = self.inbound_local_receive else {
            return false;
        };
        let reply_path =
            match reply_path_for_inbound_route(self.build_coordinator.registry(), local_receive) {
                Ok(path) => path,
                Err(_) => return false,
            };
        let now_ms = wall_ms();
        let deadline = match Deadline::new(TUNNEL_DEADLINE) {
            Ok(deadline) => deadline,
            Err(_) => return false,
        };
        let (lookup_id, action) = {
            let mut coord = self.destination_coordinator.lock().await;
            if coord.pending_len() != 0 {
                return false;
            }
            let routing_key = lease_lookup_routing_key(remote, now_ms);
            match coord.begin_lease_lookup(remote, &routing_key, reply_path) {
                Ok(started) => started,
                Err(_) => return false,
            }
        };
        let LookupAction::SendDatabaselookup { .. } = &action else {
            let mut coord = self.destination_coordinator.lock().await;
            let _ = coord.cancel_lookup(lookup_id);
            return false;
        };
        let message_id = self.next_probe_lookup_message;
        self.next_probe_lookup_message = self.next_probe_lookup_message.wrapping_add(1);
        let dispatch = {
            let coord = self.destination_coordinator.lock().await;
            let rng = &mut self.rng;
            bridge.with(|local| {
                let role = local.router_outbound_role_ref(now_ms)?;
                coord
                    .compose_lookup_via_tunnel(
                        &action,
                        role.role(),
                        message_id,
                        now_ms.saturating_add(60_000),
                        deadline,
                        rng,
                        now_ms,
                    )
                    .ok()
                    .map(|(dispatch, _proof)| dispatch)
            })
        };
        let Some(dispatch) = dispatch else {
            let mut coord = self.destination_coordinator.lock().await;
            let _ = coord.cancel_lookup(lookup_id);
            return false;
        };
        if deliver_dispatch_with_ticket(delivery, &dispatch, &self.cancellation).is_none() {
            let mut coord = self.destination_coordinator.lock().await;
            let _ = coord.cancel_lookup(lookup_id);
            return false;
        }
        let asked = action
            .send_peer()
            .map(|peer| crate::ntcp2_inbound_log::peer_hash_prefix(peer.as_bytes()));
        tracing::info!(
            destination_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(remote.as_bytes()),
            peer_prefix = asked.as_deref().unwrap_or("none"),
            message_id,
            "indexer lookup sent"
        );
        self.probe_lookup_id = Some(lookup_id);
        self.probe_remote = Some(remote);
        self.probe_lookup_completed = false;
        true
    }

    /// Asks the next peer after a search reply. The reply's closer hashes
    /// lead that choice. A single refusal is not the end of the lookup.
    async fn continue_probe_after_search_reply(
        &mut self,
        bridge: &SamDestinationHandle,
        delivery: &RouterDeliveryService,
        bytes: &[u8],
    ) {
        let Some(lookup_id) = self.probe_lookup_id else {
            return;
        };
        let Some(remote) = self.probe_remote else {
            return;
        };
        let Ok(envelope) = I2npMessage::decode_standard(bytes, MAX_I2NP_PAYLOAD_SIZE) else {
            return;
        };
        let routing_key = lease_lookup_routing_key(remote, wall_ms());
        let step = {
            let mut coord = self.destination_coordinator.lock().await;
            if coord.ingest_search_reply(lookup_id, &envelope).is_err() {
                None
            } else {
                Some(coord.advance_lease_lookup_after_timeout(lookup_id, &routing_key))
            }
        };
        let Some(step) = step else {
            return;
        };
        self.finish_probe_lookup_step(bridge, delivery, remote, step, true)
            .await;
    }

    /// Asks the next peer after a silent attempt, on the same request id.
    async fn rotate_probe_after_silence(
        &mut self,
        bridge: &SamDestinationHandle,
        delivery: &RouterDeliveryService,
    ) {
        let Some(lookup_id) = self.probe_lookup_id else {
            return;
        };
        let Some(remote) = self.probe_remote else {
            return;
        };
        let routing_key = lease_lookup_routing_key(remote, wall_ms());
        let step = {
            let mut coord = self.destination_coordinator.lock().await;
            coord.advance_lease_lookup_after_timeout(lookup_id, &routing_key)
        };
        self.finish_probe_lookup_step(bridge, delivery, remote, step, false)
            .await;
    }

    async fn finish_probe_lookup_step(
        &mut self,
        bridge: &SamDestinationHandle,
        delivery: &RouterDeliveryService,
        remote: DestinationHash,
        step: Result<LookupAction, DestinationTunnelError>,
        after_reply: bool,
    ) {
        let action = match step {
            Ok(action) => action,
            Err(_) => {
                self.probe_lookup_id = None;
                tracing::info!(
                    destination_prefix =
                        %crate::ntcp2_inbound_log::peer_hash_prefix(remote.as_bytes()),
                    "indexer lookup stopped"
                );
                return;
            }
        };
        let LookupAction::SendDatabaselookup { .. } = &action else {
            self.probe_lookup_id = None;
            return;
        };
        let now_ms = wall_ms();
        let Ok(deadline) = Deadline::new(TUNNEL_DEADLINE) else {
            return;
        };
        let message_id = self.next_probe_lookup_message;
        self.next_probe_lookup_message = self.next_probe_lookup_message.wrapping_add(1);
        let dispatch = {
            let coord = self.destination_coordinator.lock().await;
            let rng = &mut self.rng;
            bridge.with(|local| {
                let role = local.router_outbound_role_ref(now_ms)?;
                coord
                    .compose_lookup_via_tunnel(
                        &action,
                        role.role(),
                        message_id,
                        now_ms.saturating_add(60_000),
                        deadline,
                        rng,
                        now_ms,
                    )
                    .ok()
                    .map(|(dispatch, _proof)| dispatch)
            })
        };
        let Some(dispatch) = dispatch else {
            return;
        };
        if deliver_dispatch_with_ticket(delivery, &dispatch, &self.cancellation).is_none() {
            return;
        }
        let asked = action
            .send_peer()
            .map(|peer| crate::ntcp2_inbound_log::peer_hash_prefix(peer.as_bytes()));
        if after_reply {
            tracing::info!(
                destination_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(remote.as_bytes()),
                peer_prefix = asked.as_deref().unwrap_or("none"),
                message_id,
                "indexer lookup continued after search reply"
            );
        } else {
            tracing::info!(
                destination_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(remote.as_bytes()),
                peer_prefix = asked.as_deref().unwrap_or("none"),
                message_id,
                "indexer lookup continued after silence"
            );
        }
    }

    async fn probe_lease_if_ready(&self, remote: DestinationHash) -> Option<ValidatedLeaseSet2> {
        if !self.probe_lookup_completed || self.probe_remote != Some(remote) {
            return None;
        }
        self.destination_coordinator
            .lock()
            .await
            .lease_store()
            .get(&remote)
            .cloned()
    }

    fn take_probe_garlic(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.probe_garlic)
    }

    /// Queues bounded gateway probe samples captured by the trial path.
    fn enqueue_gateway_probe_samples(&mut self, samples: &mut Vec<GatewayProbeSample>) {
        if samples.is_empty() {
            return;
        }
        for sample in samples.drain(..) {
            if self.gateway_probe_queue.len() >= MAX_GATEWAY_PROBE_SAMPLES {
                break;
            }
            if self
                .gateway_probe_queue
                .iter()
                .any(|queued| queued.gateway == sample.gateway)
            {
                continue;
            }
            self.gateway_probe_queue.push_back(sample);
        }
    }

    /// Advances the bounded gateway-boundary probe, the bounded concurrent
    /// reply waits and the bounded own-inbound echo control.
    ///
    /// All steps are synchronous and bounded: one dial request, a bounded
    /// link wait, one delivery with a typed outcome, a bounded set of reply
    /// waits with a 180-second deadline, and one echo attempt. No step
    /// retries after its deadline.
    fn advance_gateway_probe_for_lifecycle(
        &mut self,
        delivery: &RouterDeliveryService,
        lifecycle: &crate::service_lifecycle::ServiceLifecycleController,
    ) {
        if lifecycle.admission_open() {
            self.advance_gateway_probe(delivery);
        } else {
            self.finalize_gateway_probe_on_shutdown();
        }
    }

    fn advance_gateway_probe(&mut self, delivery: &RouterDeliveryService) {
        if self.cancellation.is_cancelled() {
            self.finalize_gateway_probe_on_shutdown();
            return;
        }
        let now_ms = wall_ms();
        if let Some(probe) = self.gateway_probe.take() {
            if delivery.ntcp2_peer_link(probe.peer).is_some() {
                self.gateway_boundary.note(
                    &probe.sample.gateway,
                    GatewayBoundaryCounter::LinkEstablished,
                );
                self.deliver_gateway_probe(probe, delivery);
            } else if now_ms >= probe.link_deadline_ms {
                self.note_gateway_probe_terminal(
                    &probe.sample.gateway,
                    GatewayBoundaryCounter::DialDeadlineElapsed,
                );
            } else {
                self.gateway_probe = Some(probe);
            }
        }
        self.advance_gateway_reply_waits(now_ms);
        self.advance_gateway_routerinfo_wait(now_ms, delivery);
        if self.gateway_probe.is_none() && self.gateway_routerinfo_wait.is_none() {
            self.start_gateway_probe(delivery);
        }
        self.advance_echo(delivery, now_ms);
    }

    fn advance_gateway_reply_waits(&mut self, now_ms: u64) {
        let mut waits = std::mem::take(&mut self.gateway_reply_waits);
        while let Some(mut wait) = waits.pop_front() {
            Self::observe_gateway_reply_wait_writer(&self.return_path, &mut wait, false);
            if self.return_path.reply_wait_synack_new(&wait.baseline) {
                Self::observe_gateway_reply_wait_writer(&self.return_path, &mut wait, true);
                self.return_path
                    .finish_probe_reply_wait(&wait.baseline, ProbeReplyTerminal::Proven);
                self.note_gateway_probe_terminal(
                    &wait.gateway,
                    GatewayBoundaryCounter::InboundAckSeen,
                );
            } else if now_ms >= wait.deadline_ms {
                Self::observe_gateway_reply_wait_writer(&self.return_path, &mut wait, true);
                self.return_path
                    .finish_probe_reply_wait(&wait.baseline, ProbeReplyTerminal::Deadline);
                self.note_gateway_probe_terminal(
                    &wait.gateway,
                    GatewayBoundaryCounter::ReplyDeadlineElapsed,
                );
            } else {
                self.gateway_reply_waits.push_back(wait);
            }
        }
    }

    fn start_gateway_probe(&mut self, delivery: &RouterDeliveryService) {
        while let Some(sample) = self.gateway_probe_queue.pop_front() {
            if !self.gateway_boundary.begin_attempt(&sample.gateway) {
                continue;
            }
            tracing::info!(
                gateway_prefix = %prefix_label(prefix_of_bytes(sample.gateway.as_bytes())),
                destination_prefix = %prefix_label(prefix_of_bytes(sample.destination.as_bytes())),
                send_kind = ?sample.send_kind,
                "gateway boundary probe sample"
            );
            if let Some(record) = self.peer_reconcile.validated_record(&sample.gateway) {
                if self.begin_gateway_probe_dial(sample, record, delivery) {
                    return;
                }
                continue;
            }
            let Some(discovery) = self.discovery.as_ref() else {
                self.note_gateway_probe_terminal(
                    &sample.gateway,
                    GatewayBoundaryCounter::RouterInfoMissing,
                );
                continue;
            };
            let accepted = discovery.request_resolution(sample.gateway);
            log_gateway_routerinfo_attempt(&sample, 1, accepted);
            let now_ms = wall_ms();
            self.gateway_routerinfo_wait = Some(GatewayRouterInfoWait {
                sample,
                deadline_ms: now_ms.saturating_add(GATEWAY_ROUTERINFO_WAIT_MS),
                next_request_ms: if accepted {
                    u64::MAX
                } else {
                    now_ms.saturating_add(GATEWAY_ROUTERINFO_RETRY_MS)
                },
                requests: 1,
            });
            return;
        }
    }

    /// Starts the admitted dial for one probe sample whose validated record
    /// is present. Returns `true` when a bounded link wait was installed.
    fn begin_gateway_probe_dial(
        &mut self,
        sample: GatewayProbeSample,
        record: ValidatedRouterInfo,
        delivery: &RouterDeliveryService,
    ) -> bool {
        if crate::ssu2_admission::admit_ntcp2_dial_target(&record, true).is_err() {
            self.note_gateway_probe_terminal(
                &sample.gateway,
                GatewayBoundaryCounter::Ntcp2AddressUnusable,
            );
            return false;
        }
        let peer = PeerId::from_hash(Hash::from_bytes(*sample.gateway.as_bytes()));
        if !delivery.request_outbound_dial(peer) {
            self.note_gateway_probe_terminal(
                &sample.gateway,
                GatewayBoundaryCounter::DialRequestRefused,
            );
            return false;
        }
        self.gateway_boundary
            .note(&sample.gateway, GatewayBoundaryCounter::DialRequested);
        let link_deadline_ms = wall_ms().saturating_add(GATEWAY_LINK_WAIT_MS);
        self.gateway_probe = Some(GatewayProbeHandle {
            sample,
            peer,
            link_deadline_ms,
        });
        true
    }

    /// Advances one bounded wait for a gateway RouterInfo lookup.
    fn advance_gateway_routerinfo_wait(&mut self, now_ms: u64, delivery: &RouterDeliveryService) {
        let Some(wait) = self.gateway_routerinfo_wait.take() else {
            return;
        };
        let gateway_prefix = prefix_label(prefix_of_bytes(wait.sample.gateway.as_bytes()));
        let destination_prefix = prefix_label(prefix_of_bytes(wait.sample.destination.as_bytes()));
        let started_ms = wait.deadline_ms.saturating_sub(GATEWAY_ROUTERINFO_WAIT_MS);
        let waited_ms = now_ms.saturating_sub(started_ms);
        if let Some(record) = self.peer_reconcile.validated_record(&wait.sample.gateway) {
            tracing::info!(
                gateway_prefix = %gateway_prefix,
                destination_prefix = %destination_prefix,
                waited_ms,
                "gateway routerinfo resolved"
            );
            let _ = self.begin_gateway_probe_dial(wait.sample, record, delivery);
            return;
        }
        if now_ms >= wait.deadline_ms {
            tracing::info!(
                gateway_prefix = %gateway_prefix,
                destination_prefix = %destination_prefix,
                waited_ms,
                requests = wait.requests,
                "gateway routerinfo wait expired"
            );
            self.note_gateway_probe_terminal(
                &wait.sample.gateway,
                GatewayBoundaryCounter::RouterInfoMissing,
            );
            return;
        }
        if wait.requests < MAX_GATEWAY_ROUTERINFO_REQUESTS && now_ms >= wait.next_request_ms {
            let Some(discovery) = self.discovery.as_ref() else {
                self.note_gateway_probe_terminal(
                    &wait.sample.gateway,
                    GatewayBoundaryCounter::RouterInfoMissing,
                );
                return;
            };
            let attempt = wait.requests.saturating_add(1);
            let accepted = discovery.request_resolution(wait.sample.gateway);
            log_gateway_routerinfo_attempt(&wait.sample, attempt, accepted);
            let mut wait = wait;
            wait.requests = attempt;
            wait.next_request_ms = if accepted {
                u64::MAX
            } else {
                now_ms.saturating_add(GATEWAY_ROUTERINFO_RETRY_MS)
            };
            self.gateway_routerinfo_wait = Some(wait);
            return;
        }
        self.gateway_routerinfo_wait = Some(wait);
    }

    /// Settles one accepted valid-lease probe delivery's writer
    /// observation exactly once. While the wait continues only a
    /// resolved ticket is recorded; at the wait's terminal an unresolved
    /// ticket is recorded unobserved.
    fn observe_gateway_reply_wait_writer(
        return_path: &ReturnPathBoundaryCounters,
        wait: &mut GatewayReplyWait,
        terminal: bool,
    ) {
        if wait.writer_recorded {
            return;
        }
        match wait
            .ticket
            .as_mut()
            .and_then(RouterDeliveryTicket::try_result)
        {
            Some(outcome) => {
                return_path.note_probe_reply_writer(Some(outcome));
                wait.writer_recorded = true;
                wait.ticket = None;
            }
            None if terminal => {
                return_path.note_probe_reply_writer(None);
                wait.writer_recorded = true;
                wait.ticket = None;
            }
            None => {}
        }
    }

    /// Records the writer observation once for an accepted valid-lease
    /// probe that could not start a reply wait.
    fn record_refused_wait_writer(
        return_path: &ReturnPathBoundaryCounters,
        ticket: &mut Option<RouterDeliveryTicket>,
    ) {
        let outcome = ticket.as_mut().and_then(RouterDeliveryTicket::try_result);
        return_path.note_probe_reply_writer(outcome);
        *ticket = None;
    }

    fn deliver_gateway_probe(
        &mut self,
        probe: GatewayProbeHandle,
        delivery: &RouterDeliveryService,
    ) {
        let now_ms = wall_ms();
        let now_secs = u32::try_from(now_ms / 1000).unwrap_or(u32::MAX);
        let lease_expired = now_secs >= probe.sample.lease_expiration_seconds;
        let gateway_prefix = prefix_label(prefix_of_bytes(probe.sample.gateway.as_bytes()));
        let destination_prefix = prefix_label(prefix_of_bytes(probe.sample.destination.as_bytes()));
        let (payload, probe_receive_stream_id) = if lease_expired {
            (probe.sample.garlic.clone(), None)
        } else if let Some(bridge) = self.probe_bridge.clone() {
            let composition = bridge.with(|bridge| {
                bridge.compose_router_probe_syn(
                    probe.sample.selected_lease,
                    probe.sample.source_port,
                    probe.sample.destination_port,
                    i2pr_client::streaming::DEFAULT_ADVERTISED_MAX_PAYLOAD,
                    now_secs,
                    now_ms,
                )
            });
            match composition {
                Ok(composed) => {
                    tracing::info!(
                        gateway_prefix = %gateway_prefix,
                        destination_prefix = %destination_prefix,
                        form = composed.plan.encrypted_message.form_name(),
                        fresh = true,
                        "gateway probe payload composed"
                    );
                    (
                        composed.plan.garlic_i2np_bytes,
                        Some(composed.receive_stream_id),
                    )
                }
                Err(reason) => {
                    tracing::info!(
                        gateway_prefix = %gateway_prefix,
                        destination_prefix = %destination_prefix,
                        reason = %reason,
                        "gateway probe payload refused"
                    );
                    self.note_gateway_probe_terminal(
                        &probe.sample.gateway,
                        GatewayBoundaryCounter::ProbeUnresolved,
                    );
                    return;
                }
            }
        } else {
            (probe.sample.garlic.clone(), None)
        };
        let Ok(tunnel_id) = TunnelId::new(probe.sample.tunnel_id) else {
            self.note_gateway_probe_terminal(
                &probe.sample.gateway,
                GatewayBoundaryCounter::ProbeUnresolved,
            );
            return;
        };
        let message_id = self.gateway_probe_next_message_id;
        self.gateway_probe_next_message_id = self.gateway_probe_next_message_id.wrapping_add(1);
        let Ok(bytes) =
            crate::transit_compose::wrap_tunnel_gateway_envelope(tunnel_id, &payload, message_id)
        else {
            self.note_gateway_probe_terminal(
                &probe.sample.gateway,
                GatewayBoundaryCounter::ProbeUnresolved,
            );
            return;
        };
        let Ok(request) = RouterDeliveryRequest::new(probe.peer, bytes, DELIVERY_TIMEOUT) else {
            self.note_gateway_probe_terminal(
                &probe.sample.gateway,
                GatewayBoundaryCounter::ProbeUnresolved,
            );
            return;
        };
        let (outcome, _transport, mut ticket) =
            delivery.deliver_ntcp2_only_with_ticket(request, &self.cancellation);
        match outcome {
            RouterDeliveryOutcome::Accepted => {
                self.gateway_boundary.note(
                    &probe.sample.gateway,
                    GatewayBoundaryCounter::DeliveryAccepted,
                );
                self.return_path.note_probe_delivery_accepted(lease_expired);
                if lease_expired {
                    self.note_gateway_probe_terminal(
                        &probe.sample.gateway,
                        GatewayBoundaryCounter::ProbeUnresolved,
                    );
                    return;
                }
                if self.gateway_reply_waits.len() >= MAX_PROBE_REPLY_WAITS {
                    self.return_path.note_probe_wait_refused();
                    Self::record_refused_wait_writer(&self.return_path, &mut ticket);
                    self.note_gateway_probe_terminal(
                        &probe.sample.gateway,
                        GatewayBoundaryCounter::ProbeUnresolved,
                    );
                    return;
                }
                let prefix = prefix_of_bytes(probe.sample.destination.as_bytes());
                let Some(baseline) = self
                    .return_path
                    .begin_probe_reply_wait_with_probe(prefix, probe_receive_stream_id)
                else {
                    Self::record_refused_wait_writer(&self.return_path, &mut ticket);
                    self.note_gateway_probe_terminal(
                        &probe.sample.gateway,
                        GatewayBoundaryCounter::ProbeUnresolved,
                    );
                    return;
                };
                self.gateway_reply_waits.push_back(GatewayReplyWait {
                    gateway: probe.sample.gateway,
                    baseline,
                    deadline_ms: wall_ms().saturating_add(RETURN_PATH_REPLY_WAIT_MS),
                    ticket,
                    writer_recorded: false,
                });
            }
            RouterDeliveryOutcome::QueueFull => {
                self.note_gateway_probe_terminal(
                    &probe.sample.gateway,
                    GatewayBoundaryCounter::DeliveryQueueFull,
                );
            }
            RouterDeliveryOutcome::ResourceDenied => {
                self.note_gateway_probe_terminal(
                    &probe.sample.gateway,
                    GatewayBoundaryCounter::DeliveryResourceDenied,
                );
            }
            RouterDeliveryOutcome::NoActiveSession => {
                self.note_gateway_probe_terminal(
                    &probe.sample.gateway,
                    GatewayBoundaryCounter::DeliveryNoActiveSession,
                );
            }
            RouterDeliveryOutcome::TooLarge => {
                self.note_gateway_probe_terminal(
                    &probe.sample.gateway,
                    GatewayBoundaryCounter::DeliveryTooLarge,
                );
            }
            RouterDeliveryOutcome::DeadlineElapsed => {
                self.note_gateway_probe_terminal(
                    &probe.sample.gateway,
                    GatewayBoundaryCounter::DeliveryDeadlineElapsed,
                );
            }
            RouterDeliveryOutcome::Cancelled => {
                self.note_gateway_probe_terminal(
                    &probe.sample.gateway,
                    GatewayBoundaryCounter::DeliveryCancelled,
                );
            }
        }
    }

    fn advance_echo(&mut self, delivery: &RouterDeliveryService, now_ms: u64) {
        if self.echo_attempted {
            if let Some(echo) = self.echo.take() {
                match echo.stage {
                    EchoStage::AwaitingLink { deadline_ms } => {
                        if delivery.ntcp2_peer_link(echo.peer).is_some() {
                            self.return_path.note_echo(EchoCounter::LinkEstablished);
                            self.deliver_echo(echo.lease, echo.peer, delivery);
                        } else if now_ms >= deadline_ms {
                            self.return_path.note_echo(EchoCounter::DialDeadlineElapsed);
                        } else {
                            self.echo = Some(echo);
                        }
                    }
                    EchoStage::AwaitingReply { deadline_ms, .. } => {
                        if now_ms >= deadline_ms {
                            self.return_path
                                .note_echo(EchoCounter::ReplyDeadlineElapsed);
                        } else {
                            self.echo = Some(echo);
                        }
                    }
                }
            }
            return;
        }
        if !matches!(self.phase, TrialPhase::LookingUp { .. }) && self.probe_bridge.is_none() {
            return;
        }
        let Some(lease) = self.own_published_lease else {
            return;
        };
        self.echo_attempted = true;
        self.return_path.note_echo(EchoCounter::Attempt);
        let Some(record) = self.peer_reconcile.validated_record(&lease.gateway) else {
            self.return_path.note_echo(EchoCounter::RouterInfoMissing);
            return;
        };
        if crate::ssu2_admission::admit_ntcp2_dial_target(&record, true).is_err() {
            self.return_path
                .note_echo(EchoCounter::Ntcp2AddressUnusable);
            return;
        }
        let peer = PeerId::from_hash(Hash::from_bytes(*lease.gateway.as_bytes()));
        if delivery.ntcp2_peer_link(peer).is_some() {
            self.return_path.note_echo(EchoCounter::LinkEstablished);
            self.deliver_echo(lease, peer, delivery);
        } else if !delivery.request_outbound_dial(peer) {
            self.return_path.note_echo(EchoCounter::DialRefused);
        } else {
            self.return_path.note_echo(EchoCounter::DialRequested);
            self.echo = Some(EchoHandle {
                lease,
                peer,
                stage: EchoStage::AwaitingLink {
                    deadline_ms: now_ms.saturating_add(GATEWAY_LINK_WAIT_MS),
                },
            });
        }
    }

    fn deliver_echo(
        &mut self,
        lease: OwnPublishedLease,
        peer: PeerId,
        delivery: &RouterDeliveryService,
    ) {
        let Ok(tunnel_id) = TunnelId::new(lease.tunnel_id) else {
            self.return_path.note_echo(EchoCounter::Unresolved);
            return;
        };
        let now_ms = wall_ms();
        let now_secs = u32::try_from(now_ms / 1000).unwrap_or(u32::MAX);
        if now_secs >= lease.expiration_seconds {
            self.return_path.note_echo(EchoCounter::Unresolved);
            return;
        }
        let nested_id = self.echo_next_nested_message_id;
        self.echo_next_nested_message_id = self.echo_next_nested_message_id.wrapping_add(1);
        let outer_id = self.echo_next_outer_message_id;
        self.echo_next_outer_message_id = self.echo_next_outer_message_id.wrapping_add(1);
        let Some(nested) = build_echo_probe_envelope(nested_id, now_ms) else {
            self.return_path.note_echo(EchoCounter::Unresolved);
            return;
        };
        let Ok(bytes) =
            crate::transit_compose::wrap_tunnel_gateway_envelope(tunnel_id, &nested, outer_id)
        else {
            self.return_path.note_echo(EchoCounter::Unresolved);
            return;
        };
        let Ok(request) = RouterDeliveryRequest::new(peer, bytes, DELIVERY_TIMEOUT) else {
            self.return_path.note_echo(EchoCounter::Unresolved);
            return;
        };
        let (outcome, _transport, _ticket) =
            delivery.deliver_ntcp2_only_with_ticket(request, &self.cancellation);
        match outcome {
            RouterDeliveryOutcome::Accepted => {
                self.return_path.note_echo(EchoCounter::DeliveryAccepted);
                self.echo_message_id = Some(nested_id);
                self.echo = Some(EchoHandle {
                    lease,
                    peer,
                    stage: EchoStage::AwaitingReply {
                        deadline_ms: now_ms.saturating_add(RETURN_PATH_REPLY_WAIT_MS),
                        message_id: nested_id,
                    },
                });
            }
            RouterDeliveryOutcome::QueueFull => {
                self.return_path.note_echo(EchoCounter::DeliveryQueueFull);
            }
            RouterDeliveryOutcome::ResourceDenied => {
                self.return_path
                    .note_echo(EchoCounter::DeliveryResourceDenied);
            }
            RouterDeliveryOutcome::NoActiveSession => {
                self.return_path
                    .note_echo(EchoCounter::DeliveryNoActiveSession);
            }
            RouterDeliveryOutcome::TooLarge => {
                self.return_path.note_echo(EchoCounter::DeliveryTooLarge);
            }
            RouterDeliveryOutcome::DeadlineElapsed => {
                self.return_path
                    .note_echo(EchoCounter::DeliveryDeadlineElapsed);
            }
            RouterDeliveryOutcome::Cancelled => {
                self.return_path.note_echo(EchoCounter::DeliveryCancelled);
            }
        }
    }

    fn note_gateway_probe_terminal(
        &mut self,
        gateway: &RouterHash,
        counter: GatewayBoundaryCounter,
    ) {
        self.gateway_boundary.note(gateway, counter);
        self.gateway_boundary.log_prefix(gateway);
    }

    /// Ends a pending attempt, reply waits and echo at shutdown with their
    /// typed terminal counters and drops queued samples that never started
    /// an attempt.
    pub(crate) fn finalize_gateway_probe_on_shutdown(&mut self) {
        if let Some(probe) = self.gateway_probe.take() {
            self.note_gateway_probe_terminal(
                &probe.sample.gateway,
                GatewayBoundaryCounter::ProbeUnresolved,
            );
        }
        if let Some(wait) = self.gateway_routerinfo_wait.take() {
            self.note_gateway_probe_terminal(
                &wait.sample.gateway,
                GatewayBoundaryCounter::ProbeUnresolved,
            );
        }
        self.gateway_probe_queue.clear();
        let discarded = self.probe_garlic.len();
        self.probe_garlic.clear();
        self.return_path
            .note_garlic_discarded_before_dispatch(discarded);
        let waits = std::mem::take(&mut self.gateway_reply_waits);
        for mut wait in waits {
            Self::observe_gateway_reply_wait_writer(&self.return_path, &mut wait, true);
            self.return_path
                .finish_probe_reply_wait(&wait.baseline, ProbeReplyTerminal::Cancelled);
            self.note_gateway_probe_terminal(
                &wait.gateway,
                GatewayBoundaryCounter::ProbeUnresolved,
            );
        }
        if self.echo.take().is_some() {
            self.return_path.note_echo(EchoCounter::Cancelled);
        }
    }

    /// Emits the aggregate and per-prefix gateway-boundary snapshot.
    pub(crate) fn log_gateway_boundary_snapshot(&self) {
        self.gateway_boundary.log_snapshot();
    }

    /// Emits the return-path boundary snapshot and oracle outcome.
    pub(crate) fn log_return_path_boundary_snapshot(&self) {
        let gateway = self.gateway_boundary.snapshot();
        self.return_path.log_snapshot(&gateway);
    }
}

fn log_gateway_routerinfo_attempt(sample: &GatewayProbeSample, attempt: u8, accepted: bool) {
    let gateway_prefix = prefix_label(prefix_of_bytes(sample.gateway.as_bytes()));
    let destination_prefix = prefix_label(prefix_of_bytes(sample.destination.as_bytes()));
    if accepted {
        tracing::info!(
            gateway_prefix = %gateway_prefix,
            destination_prefix = %destination_prefix,
            attempt,
            "gateway routerinfo lookup requested"
        );
    } else {
        tracing::info!(
            gateway_prefix = %gateway_prefix,
            destination_prefix = %destination_prefix,
            attempt,
            bound = 1_u8,
            "gateway routerinfo lookup refused"
        );
    }
}

fn build_echo_probe_envelope(message_id: u32, now_ms: u64) -> Option<Vec<u8>> {
    let payload =
        i2pr_proto::DeferredPayload::new(vec![0x45, 0x43, 0x48, 0x4f], MAX_I2NP_PAYLOAD_SIZE)
            .ok()?;
    let body = I2npBody::Garlic(i2pr_proto::OpaqueMessageBody { payload });
    let expiration_ms = now_ms.saturating_add(60_000);
    let message = I2npMessage::new_standard(
        message_id,
        i2pr_proto::Date::from_millis(expiration_ms),
        body,
    )
    .ok()?;
    message.encode_standard_to_vec(MAX_I2NP_PAYLOAD_SIZE).ok()
}

fn standard_message_id(bytes: &[u8]) -> Option<u32> {
    let envelope = I2npMessage::decode_standard(bytes, MAX_I2NP_PAYLOAD_SIZE).ok()?;
    match envelope.header() {
        i2pr_proto::I2npHeader::Standard { message_id, .. } => Some(message_id),
        _ => None,
    }
}

/// Starts the probe on the service child scope. Lookup and timeout results stay
/// inside the task so a quiet remote does not fail the router.
pub(crate) fn spawn_trial_probe(
    children: &ChildScope,
    runner: Arc<Mutex<TrialDestinationRunner>>,
    launch: TrialProbeLaunch,
    delivery: RouterDeliveryService,
) -> Result<(), i2pr_runtime::ChildScopeError> {
    let TrialProbeLaunch {
        bridge,
        target,
        local_hash,
        local_id,
        gateway_boundary,
        return_path,
    } = launch;
    children.spawn(move |token| async move {
        if !wait_for_probe_lookup_slot(&runner, &token).await {
            return Ok(());
        }
        let mut tunnel = match TrialProbeDelivery::new(
            Arc::clone(&runner),
            bridge.clone(),
            delivery,
            target.destination_hash(),
            token.clone(),
            gateway_boundary,
            return_path,
        ) {
            Ok(tunnel) => tunnel,
            Err(()) => return Ok(()),
        };
        let _outcome = run_stream_probe(
            Some(target),
            local_hash,
            local_id,
            &mut tunnel,
            Some(&bridge),
            &token,
        )
        .await;
        Ok(())
    })
}

/// Fetches shipped indexer pages one at a time. A quiet indexer does not fail the router.
pub(crate) fn spawn_indexer_fetch(
    children: &ChildScope,
    runner: Arc<Mutex<TrialDestinationRunner>>,
    launch: IndexerFetchLaunch,
    delivery: RouterDeliveryService,
) -> Result<(), i2pr_runtime::ChildScopeError> {
    let IndexerFetchLaunch {
        bridge,
        targets,
        local_hash,
        local_id,
        addressbook,
        gateway_boundary,
        return_path,
    } = launch;
    children.spawn(move |token| async move {
        for target in targets {
            if token.is_cancelled() {
                break;
            }
            runner.lock().await.clear_probe_lookup().await;
            if !wait_for_probe_lookup_slot(&runner, &token).await {
                break;
            }
            let mut tunnel = match TrialProbeDelivery::new(
                Arc::clone(&runner),
                bridge.clone(),
                delivery.clone(),
                target.destination,
                token.clone(),
                Arc::clone(&gateway_boundary),
                Arc::clone(&return_path),
            ) {
                Ok(tunnel) => tunnel,
                Err(()) => break,
            };
            let Some((body, _entries)) = crate::destination_streaming::run_indexer_page(
                &target,
                local_hash,
                local_id,
                &mut tunnel,
                &bridge,
                &token,
            )
            .await
            else {
                continue;
            };
            if !body.is_empty()
                && let Err(error) = addressbook.ingest_body(&body)
            {
                tracing::warn!(reason = %error, "indexer page was not stored");
            }
            break;
        }
        Ok(())
    })
}

async fn wait_for_probe_lookup_slot(
    runner: &Arc<Mutex<TrialDestinationRunner>>,
    token: &CancellationToken,
) -> bool {
    loop {
        if token.is_cancelled() {
            return false;
        }
        let stop = runner.lock().await.probe_lookup_should_stop();
        if stop {
            return false;
        }
        if runner.lock().await.probe_lookup_slot_ready().await {
            return true;
        }
        tokio::select! {
            biased;
            _ = token.cancelled() => return false,
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
    }
}

struct TrialProbeDelivery {
    runner: Arc<Mutex<TrialDestinationRunner>>,
    bridge: SamDestinationHandle,
    delivery: RouterDeliveryService,
    remote: DestinationHash,
    cancellation: CancellationToken,
    gateway_boundary: Arc<GatewayBoundaryCounters>,
    return_path: Arc<ReturnPathBoundaryCounters>,
    pending_gateway_samples: Vec<GatewayProbeSample>,
    rng: ChaCha8Rng,
    want_lookup: bool,
    lookup_started: bool,
    cached: Option<ValidatedLeaseSet2>,
    last_send_refusal: Option<(&'static str, String)>,
}

impl TrialProbeDelivery {
    fn new(
        runner: Arc<Mutex<TrialDestinationRunner>>,
        bridge: SamDestinationHandle,
        delivery: RouterDeliveryService,
        remote: DestinationHash,
        cancellation: CancellationToken,
        gateway_boundary: Arc<GatewayBoundaryCounters>,
        return_path: Arc<ReturnPathBoundaryCounters>,
    ) -> Result<Self, ()> {
        let rng = ChaCha8Rng::try_from_os_rng().map_err(|_| ())?;
        Ok(Self {
            runner,
            bridge,
            delivery,
            remote,
            cancellation,
            gateway_boundary,
            return_path,
            pending_gateway_samples: Vec::new(),
            rng,
            want_lookup: false,
            lookup_started: false,
            cached: None,
            last_send_refusal: None,
        })
    }

    fn dispatch_garlic(&self, batches: &[Vec<u8>]) {
        if batches.is_empty() {
            return;
        }
        let now_ms = wall_ms();
        let now_seconds = u32::try_from(now_ms / 1000).unwrap_or(0);
        let prefix = prefix_of_bytes(self.remote.as_bytes());
        let return_path = Arc::clone(&self.return_path);
        self.bridge.with(|bridge| {
            for bytes in batches {
                let originators_before = bridge.streaming().syn_response_originator_total();
                match bridge.dispatch_router_garlic_to_canonical_streaming(
                    bytes,
                    now_seconds,
                    now_ms,
                    false,
                    false,
                ) {
                    Ok(report) => {
                        let originator_ids = bridge
                            .streaming()
                            .syn_response_originator_ids_since(originators_before);
                        return_path.note_garlic_dispatch_report_with_originator_ids(
                            prefix,
                            &report,
                            &originator_ids,
                        );
                        let garlic_rejection_form = report
                            .garlic_rejection_form
                            .map(i2pr_client::InboundEciesForm::label)
                            .unwrap_or("none");
                        let garlic_rejection_provenance = report
                            .garlic_rejection_provenance
                            .map(i2pr_client::InboundTagProvenance::label)
                            .unwrap_or("none");
                        tracing::info!(
                            destination_prefix = %prefix_label(prefix),
                            garlic_authenticated = report.garlic_authenticated,
                            payloads_dequeued = report.payloads_dequeued,
                            streaming_packets_accepted = report.streaming_packets_accepted,
                            streaming_rejected = report.streaming_rejected,
                            synack_observed = report.synack_observed,
                            synack_accepted = report.synack_accepted,
                            garlic_rejection = ?report.garlic_rejection,
                            garlic_rejection_form = garlic_rejection_form,
                            garlic_rejection_provenance = garlic_rejection_provenance,
                            "trial inbound garlic dispatched"
                        )
                    }
                    Err(reason) => {
                        return_path.note_garlic_dispatch_refused();
                        tracing::info!(
                            reason = %reason,
                            "trial inbound garlic refused"
                        )
                    }
                }
            }
        });
    }

    fn drain_streaming_sends(&mut self) -> Option<&'static str> {
        let now_ms = wall_ms();
        let now_seconds = u32::try_from(now_ms / 1000).unwrap_or(0);
        let requests = self
            .bridge
            .with(|bridge| bridge.streaming_mut().drain_outbound());
        let mut transport = None;
        for request in &requests {
            let plan = self
                .bridge
                .with(|bridge| bridge.compose_router_send(request, now_seconds, now_ms));
            let plan = match plan {
                Ok(plan) => plan,
                Err(error) => {
                    self.note_send_refusal("compose", error, request);
                    continue;
                }
            };
            let Ok(deadline) = Deadline::new(DELIVERY_TIMEOUT) else {
                self.note_send_refusal("deadline", "delivery deadline refused".to_owned(), request);
                continue;
            };
            let dispatch = match crate::outbound_lookup::deliver_outbound_cells(
                &plan.cells,
                now_ms.saturating_add(60_000),
                deadline,
                &mut self.rng,
            ) {
                Ok(dispatch) => dispatch,
                Err(error) => {
                    self.note_send_refusal("cells", error.to_string(), request);
                    continue;
                }
            };
            match deliver_dispatch_with_ticket_checked(
                &self.delivery,
                &dispatch,
                &self.cancellation,
            ) {
                Ok(selected) => {
                    self.last_send_refusal = None;
                    if transport.is_none() {
                        transport = Some(selected.as_str());
                        tracing::info!(
                            gateway_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(
                                plan.selected_lease.gateway_router_hash.as_bytes()
                            ),
                            destination_prefix = %prefix_label(prefix_of_bytes(
                                plan.selected_lease.destination_hash.as_bytes()
                            )),
                            tunnel_id = plan.selected_lease.tunnel_id,
                            send_kind = ?request.kind,
                            sequence = request.sequence,
                            transport = selected.as_str(),
                            "trial streaming send admitted"
                        );
                    }
                    self.capture_gateway_probe_sample(&plan, request);
                }
                Err(refusal) => {
                    self.note_send_refusal("deliver", refusal.to_string(), request);
                }
            }
        }
        transport
    }

    /// Samples the first admitted SYN trial send for each gateway prefix.
    ///
    /// The sample carries the composed `garlic_i2np_bytes` and the
    /// selected lease tunnel id for the canonical `TunnelGateway`
    /// envelope. It is bounded to one sample per prefix and never
    /// replaces, retries or reorders the trial send.
    fn capture_gateway_probe_sample(
        &mut self,
        plan: &OutboundDeliveryPlan,
        request: &TransportSendRequest,
    ) {
        capture_syn_gateway_probe_sample(
            &self.gateway_boundary,
            &mut self.pending_gateway_samples,
            plan,
            request,
        );
    }

    /// Records one refused streaming send so a live window can attribute
    /// the stage that dropped the packet. Consecutive identical refusals
    /// are logged once, so a retransmit loop cannot fill the window log.
    /// Only the stage, a typed reason, the packet kind, and the sequence
    /// number are logged; no payload or destination identity.
    fn note_send_refusal(
        &mut self,
        stage: &'static str,
        reason: String,
        request: &TransportSendRequest,
    ) {
        if self
            .last_send_refusal
            .as_ref()
            .is_some_and(|(last_stage, last_reason)| *last_stage == stage && *last_reason == reason)
        {
            return;
        }
        tracing::info!(
            stage,
            reason = %reason,
            send_kind = ?request.kind,
            sequence = request.sequence,
            "trial streaming send refused"
        );
        self.last_send_refusal = Some((stage, reason));
    }
}

impl StreamProbeTunnelDelivery for TrialProbeDelivery {
    fn router_material_ready(&self) -> bool {
        let now_ms = wall_ms();
        self.bridge
            .with(|bridge| bridge.has_router_network_state(now_ms))
    }

    fn remote_lease_available(&self, remote: DestinationHash) -> bool {
        self.remote == remote && self.cached.is_some()
    }

    fn begin_remote_lease_lookup(&mut self, remote: DestinationHash) {
        if self.remote == remote {
            self.want_lookup = true;
        }
    }

    fn cached_remote_lease(&self, remote: DestinationHash) -> Option<ValidatedLeaseSet2> {
        if self.remote == remote {
            self.cached.clone()
        } else {
            None
        }
    }

    async fn advance(&mut self, _local_destination_id: DestinationId) -> StreamProbeAdvance {
        let mut lookup_fulfilled = false;
        let (due, replies, initial_garlic) = {
            let mut runner = self.runner.lock().await;
            (
                runner.take_probe_lookup_due(),
                runner.take_probe_search_replies(),
                runner.take_probe_garlic(),
            )
        };
        self.dispatch_garlic(&initial_garlic);
        drop(initial_garlic);
        let mut followed_reply = false;
        for reply in &replies {
            let mut runner = self.runner.lock().await;
            runner
                .continue_probe_after_search_reply(&self.bridge, &self.delivery, reply)
                .await;
            followed_reply = true;
        }
        if due && !followed_reply {
            let mut runner = self.runner.lock().await;
            runner
                .rotate_probe_after_silence(&self.bridge, &self.delivery)
                .await;
        }
        if self.want_lookup && !self.lookup_started {
            let mut runner = self.runner.lock().await;
            if runner
                .start_probe_lookup(&self.bridge, &self.delivery, self.remote)
                .await
            {
                self.lookup_started = true;
            }
        }
        let garlic = {
            let mut runner = self.runner.lock().await;
            if self.cached.is_none()
                && let Some(lease) = runner.probe_lease_if_ready(self.remote).await
            {
                self.cached = Some(lease);
                lookup_fulfilled = true;
            }
            runner.take_probe_garlic()
        };
        self.dispatch_garlic(&garlic);
        if let Some(lease) = self.cached.clone() {
            let now_ms = wall_ms();
            self.bridge.with(|bridge| {
                let _ = bridge.install_remote_lease_set2_into_router_state(lease, now_ms);
            });
        }
        let outbound_tunnel_transport = self.drain_streaming_sends();
        {
            let mut runner = self.runner.lock().await;
            runner.enqueue_gateway_probe_samples(&mut self.pending_gateway_samples);
            runner.advance_gateway_probe(&self.delivery);
        }
        StreamProbeAdvance {
            lookup_fulfilled,
            outbound_tunnel_transport,
        }
    }

    fn drain_application_bytes(&mut self, connection_id: ConnectionId) -> Vec<u8> {
        let delivered = self
            .bridge
            .with(|bridge| bridge.streaming_mut().drain_delivered_for(connection_id));
        let mut bytes = Vec::new();
        for item in delivered {
            bytes.extend_from_slice(&item.bytes);
        }
        bytes
    }

    fn note_trial_stage(&mut self, stage: TrialStage) {
        self.gateway_boundary.note_trial_stage(stage);
        self.return_path
            .note_destination_stage(prefix_of_bytes(self.remote.as_bytes()), stage);
    }
}

fn capture_syn_gateway_probe_sample(
    gateway_boundary: &GatewayBoundaryCounters,
    pending: &mut Vec<GatewayProbeSample>,
    plan: &OutboundDeliveryPlan,
    request: &TransportSendRequest,
) {
    if request.kind != OutboundPacketKind::Syn {
        return;
    }
    let gateway = RouterHash::from_bytes(*plan.selected_lease.gateway_router_hash.as_bytes());
    if gateway_boundary.prefix_attempted(&gateway) {
        return;
    }
    if pending.len() >= MAX_GATEWAY_PROBE_SAMPLES {
        return;
    }
    if pending.iter().any(|sample| sample.gateway == gateway) {
        return;
    }
    pending.push(GatewayProbeSample {
        gateway,
        destination: DestinationHash::from_hash(Hash::from_bytes(
            *plan.selected_lease.destination_hash.as_bytes(),
        )),
        send_kind: request.kind,
        tunnel_id: plan.selected_lease.tunnel_id,
        lease_expiration_seconds: plan.selected_lease.lease_expiration_seconds,
        selected_lease: plan.selected_lease,
        source_port: request.source_port,
        destination_port: request.destination_port,
        garlic: plan.garlic_i2np_bytes.clone(),
    });
}

fn recovered_store_type(envelope: &I2npMessage) -> Option<&'static str> {
    let I2npBody::DatabaseStore(message) = envelope.body() else {
        return None;
    };
    Some(match &message.data {
        DatabaseStoreData::RouterInfoCompressed(_) => "routerinfo",
        DatabaseStoreData::LeaseSet(_) => "leaseset",
        DatabaseStoreData::LeaseSet2(_) => "leaseset2",
        DatabaseStoreData::MetaLeaseSet(_) => "metaleaseset",
        DatabaseStoreData::EncryptedLeaseSet(_) => "encryptedleaseset",
        DatabaseStoreData::Deferred { .. } => "deferred",
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct LeaseGatewayObservation {
    lease_index: usize,
    gateway_prefix: [u8; 4],
    router_info_present: bool,
    lease_expired: bool,
    remaining_seconds: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct LeaseGatewaySummary {
    lease_count: usize,
    expired_lease_count: usize,
    unexpired_lease_count: usize,
    router_info_present_count: usize,
    minimum_remaining_seconds: u32,
    leases: Vec<LeaseGatewayObservation>,
}

/// Describes up to `MAX_LEASES` recovered lease gateways against the
/// local clock. `router_info_present` is supplied by the caller and is
/// only reported, never inferred.
fn observe_lease_gateways(
    leases: &[Lease2],
    now_seconds: u32,
    mut router_info_present: impl FnMut(&Hash) -> bool,
) -> LeaseGatewaySummary {
    let mut observations = Vec::new();
    let mut expired_lease_count = 0usize;
    let mut unexpired_lease_count = 0usize;
    let mut router_info_present_count = 0usize;
    let mut minimum_remaining_seconds = u32::MAX;
    for (lease_index, lease) in leases.iter().take(MAX_LEASES).enumerate() {
        let gateway = lease.tunnel_gateway();
        let end_seconds = lease.end_date().as_seconds();
        let lease_expired = now_seconds >= end_seconds;
        let remaining_seconds = end_seconds.saturating_sub(now_seconds);
        let present = router_info_present(&gateway);
        if lease_expired {
            expired_lease_count += 1;
        } else {
            unexpired_lease_count += 1;
        }
        if present {
            router_info_present_count += 1;
        }
        minimum_remaining_seconds = minimum_remaining_seconds.min(remaining_seconds);
        observations.push(LeaseGatewayObservation {
            lease_index,
            gateway_prefix: prefix_of_bytes(gateway.as_bytes()),
            router_info_present: present,
            lease_expired,
            remaining_seconds,
        });
    }
    LeaseGatewaySummary {
        lease_count: observations.len(),
        expired_lease_count,
        unexpired_lease_count,
        router_info_present_count,
        minimum_remaining_seconds: if observations.is_empty() {
            0
        } else {
            minimum_remaining_seconds
        },
        leases: observations,
    }
}

/// Logs the encryption-key list of a recovered LeaseSet2 so a live
/// window records which ratchet form the remote destination
/// advertises. Numeric key-type codes and counts only; no key bytes.
fn log_recovered_lease_set2_keys(envelope: &I2npMessage) {
    let I2npBody::DatabaseStore(message) = envelope.body() else {
        return;
    };
    let DatabaseStoreData::LeaseSet2(lease_set) = &message.data else {
        return;
    };
    let codes: Vec<u16> = lease_set
        .encryption_keys()
        .iter()
        .map(|key| key.key_type().code())
        .collect();
    let has_x25519 = codes.contains(&i2pr_proto::CryptoKeyType::X25519.code());
    let has_mlkem768 = codes.contains(&i2pr_proto::CryptoKeyType::MlKem768X25519.code());
    let type_list = codes
        .iter()
        .map(|code| code.to_string())
        .collect::<Vec<_>>()
        .join(",");
    tracing::info!(
        encryption_key_count = codes.len(),
        encryption_key_types = %type_list,
        has_x25519,
        has_mlkem768,
        lease_count = lease_set.leases().len(),
        "recovered leaseset2 encryption keys"
    );
}

fn classic_leaseset_completes_probe(
    store_type: Option<&str>,
    key: Option<DestinationHash>,
    probe_lookup_active: bool,
    probe_lookup_completed: bool,
    probe_remote: Option<DestinationHash>,
) -> bool {
    store_type == Some("leaseset")
        && probe_lookup_active
        && !probe_lookup_completed
        && key.is_some()
        && key == probe_remote
}

/// Destination named by a LeaseSet2 or a classic LeaseSet.
///
/// A classic LeaseSet identifies the destination and completes a matching
/// pending lookup. It carries no ECIES lease and is not installed in the
/// LeaseSet2 cache, so no stream can open from it.
fn database_store_destination(envelope: &I2npMessage) -> Option<DestinationHash> {
    let I2npBody::DatabaseStore(message) = envelope.body() else {
        return None;
    };
    match &message.data {
        DatabaseStoreData::LeaseSet2(lease_set) => {
            lease_set.key_hash().ok().map(DestinationHash::from_hash)
        }
        DatabaseStoreData::LeaseSet(lease_set) => lease_set
            .destination()
            .hash()
            .ok()
            .map(DestinationHash::from_hash),
        _ => None,
    }
}

fn search_reply_matches_destination(bytes: &[u8], remote: DestinationHash) -> bool {
    let Ok(envelope) = I2npMessage::decode_standard(bytes, MAX_I2NP_PAYLOAD_SIZE) else {
        return false;
    };
    let I2npBody::DatabaseSearchReply(reply) = envelope.body() else {
        return false;
    };
    reply.key.as_bytes() == remote.as_bytes()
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
    // A v2 record is the Java-compatible shape: 96-byte padding plus the
    // public 256-byte filler. A v1 record is the older X25519 shape and
    // keeps its longer padding so a reload does not mint a new identity.
    let identity = if let Some(filler) = record.legacy_filler() {
        DestinationIdentity::from_explicit_parts(
            *record.signing_seed(),
            *record.static_secret(),
            *filler,
            padding,
        )
    } else {
        DestinationIdentity::from_private_bytes_legacy_x25519(
            *record.signing_seed(),
            *record.static_secret(),
            padding,
        )
    };
    identity.map_err(|error| TrialDestinationError::Identity(error.to_string()))
}

fn distinct_floodfill_pair(
    coord: &DestinationTunnelCoordinator,
    destination: DestinationHash,
    live: &[RouterHash],
) -> Option<(RouterHash, RouterHash)> {
    let routing_key = router_hash_from_destination(destination);
    let selection = coord.version_gated_candidate_hashes(&destination, &routing_key);
    let targets = selection.targets();
    if targets.len() < 2 {
        return None;
    }
    // Prefer a live floodfill for the store role when one is in the
    // version-gated target set, but never couple this pair to the build
    // peer or the build-peer skip list.
    let store = targets
        .iter()
        .copied()
        .find(|peer| live.contains(peer))
        .or_else(|| targets.first().copied())?;
    let fetch = targets.iter().copied().find(|peer| *peer != store)?;
    Some((store, fetch))
}

/// Returns whether one peer has a validated record eligible for tunnel
/// builds under the published API-version floor.
fn build_peer_version_eligible(coord: &DestinationTunnelCoordinator, peer: &RouterHash) -> bool {
    coord
        .store()
        .get(peer)
        .is_some_and(|record| tunnel_peer_eligibility(published_version_of(record)).is_eligible())
}

fn select_live_build_peer(
    coord: &DestinationTunnelCoordinator,
    ntcp2_live: &[RouterHash],
    skipped: &[RouterHash],
) -> Option<RouterHash> {
    ntcp2_live
        .iter()
        .copied()
        .find(|peer| !skipped.contains(peer) && build_peer_version_eligible(coord, peer))
}

/// Selects one dialable build peer that carries a public NTCP2 address.
///
/// A validated record with only an SSU2 address, a non-public host, a
/// foreign `netId`, or a version below the dial floor is not a build
/// candidate: the trial's outbound tunnel first hop must be NTCP2.
fn select_dial_build_peer(
    coord: &DestinationTunnelCoordinator,
    store_ff: Option<RouterHash>,
    fetch_ff: Option<RouterHash>,
    skipped: &[RouterHash],
) -> Option<RouterHash> {
    let ordered = store_ff
        .into_iter()
        .chain(fetch_ff)
        .chain(coord.store().iter().map(|(hash, _)| *hash));
    ordered.into_iter().find(|peer| {
        !skipped.contains(peer)
            && build_peer_version_eligible(coord, peer)
            && coord.store().get(peer).is_some_and(|record| {
                crate::ssu2_admission::admit_ntcp2_dial_target(record, true).is_ok()
            })
    })
}

/// Decides whether a live build peer is ready, a bounded dial should be
/// requested/retried, the wait expired, or no eligible candidate exists.
#[allow(clippy::too_many_arguments)]
fn decide_build_peer(
    coord: &DestinationTunnelCoordinator,
    ntcp2_live: &[RouterHash],
    skipped: &[RouterHash],
    store_ff: Option<RouterHash>,
    fetch_ff: Option<RouterHash>,
    pending_dial: Option<(RouterHash, u64)>,
    now_ms: u64,
) -> BuildPeerDecision {
    if let Some(peer) = select_live_build_peer(coord, ntcp2_live, skipped) {
        return BuildPeerDecision::Submit(peer);
    }
    if let Some((peer, deadline_ms)) = pending_dial {
        if now_ms >= deadline_ms {
            return BuildPeerDecision::DialExpired(peer);
        }
        return BuildPeerDecision::WaitForDial { peer, deadline_ms };
    }
    match select_dial_build_peer(coord, store_ff, fetch_ff, skipped) {
        Some(peer) => BuildPeerDecision::WaitForDial {
            peer,
            deadline_ms: now_ms.saturating_add(DIAL_WAIT_TIMEOUT_MS),
        },
        None => BuildPeerDecision::NoCandidate,
    }
}

/// Builds the inbound lease source naming the selected build peer as the
/// gateway; the gateway receive tunnel id is the inbound build's receive id.
fn trial_lease_source(
    build_peer: RouterHash,
    gateway_tunnel: u32,
    published_seconds: u32,
) -> InboundLeaseSource {
    let tunnel_expires = published_seconds.saturating_add(TRIAL_LEASE_LIFETIME_SECONDS);
    InboundLeaseSource::from_parts(
        TunnelSlot::from_raw(0),
        Hash::from_bytes(*build_peer.as_bytes()),
        gateway_tunnel,
        u64::from(tunnel_expires),
        u64::from(tunnel_expires.saturating_sub(60)),
    )
}

fn next_distinct_floodfill(
    coord: &DestinationTunnelCoordinator,
    destination: DestinationHash,
    store: RouterHash,
    current: Option<RouterHash>,
) -> Option<RouterHash> {
    let routing_key = router_hash_from_destination(destination);
    let selection = coord.version_gated_candidate_hashes(&destination, &routing_key);
    let others: Vec<RouterHash> = selection
        .targets()
        .iter()
        .copied()
        .filter(|peer| *peer != store)
        .collect();
    if others.is_empty() {
        return None;
    }
    let Some(current) = current else {
        return others.first().copied();
    };
    match others.iter().position(|peer| *peer == current) {
        Some(index) => others
            .get(index.saturating_add(1))
            .copied()
            .or_else(|| others.first().copied()),
        None => others.first().copied(),
    }
}

fn allocate_trial_wire_ids(next: &mut u32) -> TrialWireIds {
    let mut take = || {
        let id = *next;
        *next = next.saturating_add(1);
        if *next == 0 {
            *next = TRIAL_WIRE_ID_START;
        }
        id
    };
    TrialWireIds {
        receive: take(),
        next: take(),
        creator: take(),
        terminal_message: take(),
        outer_message: take(),
    }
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
fn submit_trial_build<R: RngCore + CryptoRng>(
    coordinator: &mut ExploratoryBuildCoordinator,
    delivery: &RouterDeliveryService,
    bridge: &ShortBuildI2npBridge,
    direction: BuildDirection,
    peer: RouterHash,
    static_encryption_key: [u8; 32],
    local_router_hash: Hash,
    wire: TrialWireIds,
    rng: &mut R,
    cancellation: &CancellationToken,
) -> TrialSubmit {
    match submit_exploratory_build(
        coordinator,
        delivery,
        bridge,
        direction,
        peer,
        static_encryption_key,
        local_router_hash,
        wire,
        rng,
        cancellation,
    ) {
        Ok(true) => TrialSubmit::Submitted,
        Ok(false) => TrialSubmit::Rejected,
        Err(error) => {
            tracing::warn!(
                direction = ?direction,
                reason = %error,
                "trial destination build was not submitted"
            );
            TrialSubmit::Refused
        }
    }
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
    wire: TrialWireIds,
    rng: &mut R,
    cancellation: &CancellationToken,
) -> Result<bool, BuildCoordinatorError> {
    let (role, outbound_reply, originator) = match direction {
        BuildDirection::Outbound => (HopRole::OutboundEndpoint, Some(local_router_hash), None),
        BuildDirection::Inbound => (HopRole::InboundGateway, None, Some(local_router_hash)),
    };
    let receive = wire.receive;
    let next = wire.next;
    let creator = wire.creator;
    let terminal_message = wire.terminal_message;
    let outer_message = wire.outer_message;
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
        message_id: terminal_message,
        outbound_reply_router: outbound_reply,
        originator_hash: originator,
    };
    let expiration_seconds = u32::try_from(wall_ms() / 1000)
        .unwrap_or(u32::MAX)
        .saturating_add(60);
    let submitted = matches!(
        coordinator.submit_ntcp2_only(
            request,
            delivery,
            bridge,
            BridgeHeader::ShortTransport {
                message_id: outer_message,
                expiration_seconds,
            },
            rng,
        )?,
        SubmitResult::Submitted { .. }
    );
    let _ = cancellation;
    Ok(submitted)
}

fn deliver_dispatch_with_ticket(
    delivery: &RouterDeliveryService,
    dispatch: &crate::outbound_lookup::OutboundLookupDispatch,
    cancellation: &CancellationToken,
) -> Option<RouterDeliveryTransport> {
    deliver_dispatch_with_ticket_checked(delivery, dispatch, cancellation).ok()
}

/// Why one composed dispatch did not leave the router.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DispatchDeliveryRefusal {
    /// A per-cell delivery request was rejected before delivery.
    RequestRejected,
    /// The session delivery layer returned a non-accepted outcome.
    Outcome(RouterDeliveryOutcome),
    /// Every cell was accepted but none reported a transport.
    NoTransport,
}

impl core::fmt::Display for DispatchDeliveryRefusal {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::RequestRejected => formatter.write_str("delivery request rejected"),
            Self::Outcome(outcome) => write!(formatter, "delivery outcome {outcome:?}"),
            Self::NoTransport => formatter.write_str("accepted delivery reported no transport"),
        }
    }
}

fn deliver_dispatch_with_ticket_checked(
    delivery: &RouterDeliveryService,
    dispatch: &crate::outbound_lookup::OutboundLookupDispatch,
    cancellation: &CancellationToken,
) -> Result<RouterDeliveryTransport, DispatchDeliveryRefusal> {
    let mut first_transport = None;
    for cell in &dispatch.deliveries {
        let request = RouterDeliveryRequest::new(
            cell.target(),
            cell.message_bytes().to_vec(),
            DELIVERY_TIMEOUT,
        )
        .map_err(|_| DispatchDeliveryRefusal::RequestRejected)?;
        let (outcome, transport, _ticket) =
            delivery.deliver_ntcp2_only_with_ticket(request, cancellation);
        if outcome != RouterDeliveryOutcome::Accepted {
            return Err(DispatchDeliveryRefusal::Outcome(outcome));
        }
        let Some(transport) = transport else {
            return Err(DispatchDeliveryRefusal::NoTransport);
        };
        if !matches!(transport, RouterDeliveryTransport::Ntcp2(_)) {
            return Err(DispatchDeliveryRefusal::NoTransport);
        }
        if first_transport.is_none() {
            first_transport = Some(transport);
        }
    }
    first_transport.ok_or(DispatchDeliveryRefusal::NoTransport)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use crate::destination_tunnels::DestinationTunnelCoordinator;
    use crate::gateway_boundary::{
        GatewayBoundaryOutcome, GatewayBoundarySubReason, GatewayRejectionLabel, TrialStage,
        classify_gateway_boundary, classify_gateway_boundary_counts,
    };
    use crate::netdb_participation::{
        MAX_REQUESTED_RESOLUTIONS, NetDbDiscoverySpine, RoutingTableConfig, RoutingTableConsumer,
        RoutingTableDriver,
    };
    use crate::return_path_boundary::prefix_label;
    use crate::sam::streams::{SamDestinationBridge, SamDestinationHandle};
    use i2pr_client::streaming::config::StreamingConfig;
    use i2pr_client::streaming::transport::{OutboundPacketKind, TransportSendRequest};
    use i2pr_client::{
        DestinationIdentity, EncryptedOutbound, OutboundDeliveryPlan, SelectedLease,
    };
    use i2pr_crypto::RouterIdentityBundle;
    use i2pr_netdb::{
        CONTROLLED_ROUTER_VERSION, LookupPolicy, RouterHash, RouterInfoStoreConfig,
        ValidatedRouterInfo, ValidationContext,
    };
    use i2pr_proto::{Date, Date32, Hash, Lease2, MAX_LEASES, Mapping, RouterAddress};
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    use super::{
        BuildDirection, GatewayProbeSample, RouterDeliveryService, TrialDestinationRunner,
        TrialDestinationSpec, capture_syn_gateway_probe_sample, observe_lease_gateways,
    };

    fn trial_coordinator() -> DestinationTunnelCoordinator {
        DestinationTunnelCoordinator::new(LookupPolicy::default(), RouterInfoStoreConfig::default())
    }

    fn ntcp2_address() -> RouterAddress {
        let options = Mapping::from_entries(vec![
            ("host".to_owned(), "8.8.8.8".to_owned()),
            ("port".to_owned(), "12345".to_owned()),
            ("v".to_owned(), "2".to_owned()),
            (
                "s".to_owned(),
                i2pr_netdb::encode(&[0x41; 32]).expect("static"),
            ),
            ("i".to_owned(), i2pr_netdb::encode(&[0x42; 16]).expect("iv")),
        ])
        .expect("ntcp2 options");
        RouterAddress::new(
            10,
            Date::from_millis(9_999_999_999_999),
            "NTCP2".to_owned(),
            options,
        )
        .expect("ntcp2 address")
    }

    fn validated_record_with(
        seed: u64,
        floodfill: bool,
        version: &str,
        addresses: Vec<RouterAddress>,
    ) -> ValidatedRouterInfo {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let bundle = RouterIdentityBundle::generate(&mut rng).expect("identity");
        let mut options = Mapping::builder();
        options
            .insert("router.version".to_owned(), version.to_owned())
            .expect("router.version");
        if floodfill {
            options
                .insert("caps".to_owned(), "f".to_owned())
                .expect("caps");
        }
        let info = bundle
            .sign_router_info(
                Date::from_millis(0),
                addresses,
                Vec::new(),
                options.build().expect("options"),
            )
            .expect("signed info");
        ValidatedRouterInfo::from_router_info(
            info,
            None,
            ValidationContext::new(Date::from_millis(0)),
        )
        .expect("validated info")
    }

    fn validated_record(seed: u64, floodfill: bool, version: &str) -> ValidatedRouterInfo {
        validated_record_with(seed, floodfill, version, vec![ntcp2_address()])
    }

    fn validated_ssu2_only_record(seed: u64, version: &str) -> ValidatedRouterInfo {
        validated_record_with(seed, false, version, Vec::new())
    }

    fn add_record(
        coord: &mut DestinationTunnelCoordinator,
        record: ValidatedRouterInfo,
    ) -> RouterHash {
        let key = record.key();
        let _ = coord.insert_validated_router_info(record);
        key
    }

    fn temp_test_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "i2pr-trial-{}-{}-{}",
            label,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn test_runner(dir: &Path) -> TrialDestinationRunner {
        test_runner_with_bootstrap(dir, None)
    }

    fn test_spine() -> std::sync::Arc<NetDbDiscoverySpine> {
        let driver = RoutingTableDriver::new(
            RouterHash::from_bytes([0x77; 32]),
            Date::from_millis(1_000),
            RoutingTableConfig::default(),
        );
        let table = std::sync::Arc::new(RoutingTableConsumer::new(driver, false));
        std::sync::Arc::new(NetDbDiscoverySpine::new(table, LookupPolicy::default()))
    }

    fn test_runner_with_bootstrap(
        dir: &Path,
        bootstrap: Option<std::sync::Arc<std::sync::Mutex<crate::bootstrap::Bootstrap>>>,
    ) -> TrialDestinationRunner {
        test_runner_with_bootstrap_and_discovery(dir, bootstrap, None)
    }

    fn test_runner_with_bootstrap_and_discovery(
        dir: &Path,
        bootstrap: Option<std::sync::Arc<std::sync::Mutex<crate::bootstrap::Bootstrap>>>,
        discovery: Option<std::sync::Arc<NetDbDiscoverySpine>>,
    ) -> TrialDestinationRunner {
        let manager = std::sync::Arc::new(crate::addressbook::AddressBookManager::activate(
            crate::addressbook::AddressBookSubsystemConfig::bare(false, dir.join("addressbook")),
        ));
        TrialDestinationRunner::new(TrialDestinationSpec {
            service_id: "trial-lease".to_owned(),
            data_dir: dir.to_path_buf(),
            bootstrap,
            discovery,
            peer_profiles: None,
            reconcile_period_ms: 1_000,
            exploratory_builds: false,
            local_router_hash: Hash::from_bytes([0x11; 32]),
            router_info_store_config: RouterInfoStoreConfig::default(),
            cancellation: i2pr_runtime::CancellationToken::new(),
            stream_probe_target: None,
            addressbook: manager.shared(),
            addressbook_manager: std::sync::Arc::clone(&manager),
            indexer_subscriptions: Vec::new(),
            gateway_boundary: std::sync::Arc::new(
                crate::gateway_boundary::GatewayBoundaryCounters::new(),
            ),
            return_path: std::sync::Arc::new(
                crate::return_path_boundary::ReturnPathBoundaryCounters::new(),
            ),
        })
        .expect("trial runner")
    }

    fn sample_gateway_garlic() -> Vec<u8> {
        let inner = i2pr_proto::I2npMessage::new_standard(
            0x5860_5101,
            Date::from_millis(1_900_000_000_000),
            i2pr_proto::I2npBody::Data(i2pr_proto::OpaqueMessageBody {
                payload: i2pr_proto::DeferredPayload::new(
                    vec![0x41; 32],
                    i2pr_proto::MAX_I2NP_PAYLOAD_SIZE,
                )
                .expect("bounded payload"),
            }),
        )
        .expect("standard message");
        inner
            .encode_standard_to_vec(i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
            .expect("encoded standard message")
    }

    async fn test_delivery() -> (
        RouterDeliveryService,
        crate::router_i2np::Ntcp2RouterDeliveryRegistry,
    ) {
        use i2pr_runtime::{Ssu2RuntimeConfig, Ssu2RuntimeService};
        let bundle =
            RouterIdentityBundle::generate(&mut i2pr_crypto::OsRng).expect("router identity");
        let identity =
            crate::router_i2np::generate_controlled_identity(&bundle, "127.0.0.1", 44_331)
                .expect("controlled SSU2 identity");
        let runtime = Ssu2RuntimeService::new(Ssu2RuntimeConfig::default(), identity)
            .expect("SSU2 runtime service");
        let registry = crate::router_i2np::Ntcp2RouterDeliveryRegistry::default();
        let delivery = RouterDeliveryService::new(runtime);
        assert!(delivery.attach_ntcp2_registry(registry.clone()));
        (delivery, registry)
    }

    fn bootstrap_with_records(
        records: Vec<ValidatedRouterInfo>,
    ) -> std::sync::Arc<std::sync::Mutex<crate::bootstrap::Bootstrap>> {
        let mut bootstrap = crate::bootstrap::Bootstrap::new(
            RouterInfoStoreConfig::default(),
            crate::config::ReseedConfig {
                enabled: false,
                max_sources: 4,
                max_su3_bytes: 1024,
                sources: Vec::new(),
            },
        );
        for record in records {
            assert!(matches!(
                bootstrap.store_mut().insert(record),
                i2pr_netdb::InsertOutcome::Inserted
            ));
        }
        std::sync::Arc::new(std::sync::Mutex::new(bootstrap))
    }

    fn bootstrap_with(
        record: ValidatedRouterInfo,
    ) -> std::sync::Arc<std::sync::Mutex<crate::bootstrap::Bootstrap>> {
        bootstrap_with_records(vec![record])
    }

    fn sample_destination() -> i2pr_netdb::DestinationHash {
        i2pr_netdb::DestinationHash::from_hash(Hash::from_bytes([0x5e; 32]))
    }

    fn probe_request(kind: OutboundPacketKind) -> TransportSendRequest {
        TransportSendRequest {
            destination_hash: [0x5e; 32],
            source_port: 0,
            destination_port: 0,
            application_payload: Vec::new(),
            sequence: 0,
            send_stream_id: 0,
            receive_stream_id: 0x8000_0000,
            kind,
        }
    }

    fn gateway_sample(gateway: RouterHash) -> GatewayProbeSample {
        GatewayProbeSample {
            gateway,
            destination: sample_destination(),
            send_kind: OutboundPacketKind::Syn,
            tunnel_id: 0x2222,
            lease_expiration_seconds: u32::MAX,
            selected_lease: SelectedLease {
                destination_hash: Hash::from_bytes([0x5e; 32]),
                gateway_router_hash: Hash::from_bytes(*gateway.as_bytes()),
                tunnel_id: 0x2222,
                lease_expiration_seconds: u32::MAX,
                lease_set2_published_seconds: 0,
            },
            source_port: 0,
            destination_port: 0,
            garlic: sample_gateway_garlic(),
        }
    }

    fn gateway_plan(gateway: RouterHash) -> OutboundDeliveryPlan {
        OutboundDeliveryPlan {
            selected_lease: SelectedLease {
                destination_hash: Hash::from_bytes([0x5e; 32]),
                gateway_router_hash: Hash::from_bytes(*gateway.as_bytes()),
                tunnel_id: 0x2222,
                lease_expiration_seconds: u32::MAX,
                lease_set2_published_seconds: 0,
            },
            inner_envelope_bytes: Vec::new(),
            encrypted_message: EncryptedOutbound::Existing {
                message: Vec::new(),
            },
            garlic_i2np_bytes: sample_gateway_garlic(),
            cells: Vec::new(),
        }
    }

    fn gateway_prefix_label(gateway: &RouterHash) -> String {
        let bytes = gateway.as_bytes();
        format!(
            "{:02x}{:02x}{:02x}{:02x}",
            bytes[0], bytes[1], bytes[2], bytes[3]
        )
    }

    fn attach_live_ntcp2_link(
        registry: &crate::router_i2np::Ntcp2RouterDeliveryRegistry,
        peer: i2pr_transport::PeerId,
        link: u64,
    ) -> tokio::sync::mpsc::Receiver<crate::router_i2np::Ntcp2RouterDeliveryMessage> {
        let link_id = i2pr_transport::LinkId::new(link).expect("link generation");
        let (sender, receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.register_outbound(peer, link_id, sender));
        receiver
    }

    #[test]
    fn gateway_envelope_round_trips_the_composed_message() {
        let nested = sample_gateway_garlic();
        let inner =
            i2pr_proto::I2npMessage::decode_standard(&nested, i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
                .expect("decoded nested message");
        let tunnel_id = i2pr_tunnel::identity::TunnelId::new(0x1234).expect("tunnel id");
        let wrapped =
            crate::transit_compose::wrap_tunnel_gateway_envelope(tunnel_id, &nested, 0x5860_5200)
                .expect("gateway envelope");
        let decoded = i2pr_proto::I2npMessage::decode_short_transport(
            &wrapped,
            i2pr_proto::MAX_I2NP_PAYLOAD_SIZE,
        )
        .expect("decoded gateway envelope");
        let i2pr_proto::I2npBody::TunnelGateway(gateway) = decoded.body() else {
            panic!("expected a TunnelGateway body");
        };
        assert_eq!(gateway.tunnel_id, 0x1234);
        assert_eq!(gateway.message.body(), inner.body());
    }

    #[test]
    fn gateway_envelope_refuses_zero_tunnel_and_oversize_nested() {
        assert!(i2pr_tunnel::identity::TunnelId::new(0).is_err());
        let tunnel_id = i2pr_tunnel::identity::TunnelId::new(0x1234).expect("tunnel id");
        let oversize = vec![0_u8; i2pr_proto::MAX_I2NP_PAYLOAD_SIZE + 1];
        assert!(
            crate::transit_compose::wrap_tunnel_gateway_envelope(
                tunnel_id,
                &oversize,
                0x5860_5201,
            )
            .is_err()
        );
    }

    #[test]
    fn gateway_probe_source_never_uses_local_zero_hop() {
        let needle = format!("Local{}", "ZeroHop");
        assert!(!include_str!("trial_destination.rs").contains(&needle));
        assert!(!include_str!("gateway_boundary.rs").contains(&needle));
    }

    #[test]
    fn lease_gateway_observation_reports_expiry_remaining_and_presence() {
        let now = 1_000_u32;
        let present_gateway = Hash::from_bytes([0x22; 32]);
        let leases = vec![
            Lease2::new(
                Hash::from_bytes([0x11; 32]),
                1,
                Date32::from_seconds(now - 1),
            ),
            Lease2::new(present_gateway, 2, Date32::from_seconds(now)),
            Lease2::new(
                Hash::from_bytes([0x33; 32]),
                3,
                Date32::from_seconds(now + 1),
            ),
            Lease2::new(
                Hash::from_bytes([0x44; 32]),
                4,
                Date32::from_seconds(now + 90),
            ),
        ];
        let summary = observe_lease_gateways(&leases, now, |gateway| *gateway == present_gateway);
        assert_eq!(summary.lease_count, 4);
        assert_eq!(summary.expired_lease_count, 2);
        assert_eq!(summary.unexpired_lease_count, 2);
        assert_eq!(summary.router_info_present_count, 1);
        assert_eq!(summary.minimum_remaining_seconds, 0);
        assert_eq!(summary.leases.len(), 4);
        assert_eq!(summary.leases[0].lease_index, 0);
        assert_eq!(summary.leases[0].gateway_prefix, [0x11; 4]);
        assert!(summary.leases[0].lease_expired);
        assert_eq!(summary.leases[0].remaining_seconds, 0);
        assert!(!summary.leases[0].router_info_present);
        assert_eq!(summary.leases[1].gateway_prefix, [0x22; 4]);
        assert!(summary.leases[1].lease_expired);
        assert_eq!(summary.leases[1].remaining_seconds, 0);
        assert!(summary.leases[1].router_info_present);
        assert!(!summary.leases[2].lease_expired);
        assert_eq!(summary.leases[2].remaining_seconds, 1);
        assert!(!summary.leases[2].router_info_present);
        assert_eq!(prefix_label(summary.leases[2].gateway_prefix), "33333333");
        assert_eq!(summary.leases[3].remaining_seconds, 90);
    }

    #[test]
    fn lease_gateway_observation_is_bounded_and_handles_empty() {
        let empty = observe_lease_gateways(&[], 1_000, |_| true);
        assert_eq!(empty.lease_count, 0);
        assert_eq!(empty.expired_lease_count, 0);
        assert_eq!(empty.unexpired_lease_count, 0);
        assert_eq!(empty.router_info_present_count, 0);
        assert_eq!(empty.minimum_remaining_seconds, 0);
        assert!(empty.leases.is_empty());

        let leases: Vec<Lease2> = (0..=MAX_LEASES)
            .map(|index| {
                Lease2::new(
                    Hash::from_bytes([u8::try_from(index).expect("bounded index"); 32]),
                    u32::try_from(index).expect("bounded index"),
                    Date32::from_seconds(1_050),
                )
            })
            .collect();
        let summary = observe_lease_gateways(&leases, 1_000, |_| false);
        assert_eq!(summary.lease_count, MAX_LEASES);
        assert_eq!(summary.leases.len(), MAX_LEASES);
        assert_eq!(summary.unexpired_lease_count, MAX_LEASES);
        assert_eq!(summary.minimum_remaining_seconds, 50);
        assert_eq!(summary.leases[MAX_LEASES - 1].lease_index, MAX_LEASES - 1);
        assert_eq!(
            summary.leases[MAX_LEASES - 1].gateway_prefix,
            [u8::try_from(MAX_LEASES - 1).expect("bounded prefix"); 4]
        );
    }

    #[tokio::test]
    async fn gateway_probe_missing_router_info_is_typed_no_link() {
        let dir = temp_test_dir("gateway-missing");
        let mut runner = test_runner_with_bootstrap(&dir, None);
        let (delivery, _registry) = test_delivery().await;
        let gateway = RouterHash::from_bytes([0x91; 32]);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.probe_attempts, 1);
        assert_eq!(snapshot.probe.gateway_router_info_missing, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::NoNtcp2Link(GatewayBoundarySubReason::RouterInfoMissing)
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gateway_probe_capture_ignores_non_syn_sends_and_keeps_gateway_slot() {
        let gateway = RouterHash::from_bytes([0x93; 32]);
        let plan = gateway_plan(gateway);
        let boundary = crate::gateway_boundary::GatewayBoundaryCounters::new();
        let mut pending = Vec::new();
        capture_syn_gateway_probe_sample(
            &boundary,
            &mut pending,
            &plan,
            &probe_request(OutboundPacketKind::Data),
        );
        assert!(pending.is_empty());
        capture_syn_gateway_probe_sample(
            &boundary,
            &mut pending,
            &plan,
            &probe_request(OutboundPacketKind::Syn),
        );
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].gateway, gateway);
        assert_eq!(pending[0].send_kind, OutboundPacketKind::Syn);
    }

    #[test]
    fn gateway_probe_capture_keeps_first_syn_per_gateway() {
        let first = RouterHash::from_bytes([0x94; 32]);
        let second = RouterHash::from_bytes([0x95; 32]);
        let boundary = crate::gateway_boundary::GatewayBoundaryCounters::new();
        let mut pending = Vec::new();
        capture_syn_gateway_probe_sample(
            &boundary,
            &mut pending,
            &gateway_plan(first),
            &probe_request(OutboundPacketKind::Syn),
        );
        capture_syn_gateway_probe_sample(
            &boundary,
            &mut pending,
            &gateway_plan(first),
            &probe_request(OutboundPacketKind::Syn),
        );
        capture_syn_gateway_probe_sample(
            &boundary,
            &mut pending,
            &gateway_plan(second),
            &probe_request(OutboundPacketKind::Syn),
        );
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].gateway, first);
        assert_eq!(pending[1].gateway, second);
        assert!(
            pending
                .iter()
                .all(|sample| sample.send_kind == OutboundPacketKind::Syn)
        );
    }

    #[test]
    fn gateway_probe_capture_ignores_every_non_syn_kind() {
        let gateway = RouterHash::from_bytes([0x96; 32]);
        let plan = gateway_plan(gateway);
        let boundary = crate::gateway_boundary::GatewayBoundaryCounters::new();
        let mut pending = Vec::new();
        for kind in [
            OutboundPacketKind::Data,
            OutboundPacketKind::Ack,
            OutboundPacketKind::SynAck,
            OutboundPacketKind::Close,
            OutboundPacketKind::Reset,
            OutboundPacketKind::Datagram,
        ] {
            capture_syn_gateway_probe_sample(&boundary, &mut pending, &plan, &probe_request(kind));
        }
        assert!(pending.is_empty());
        capture_syn_gateway_probe_sample(
            &boundary,
            &mut pending,
            &plan,
            &probe_request(OutboundPacketKind::Syn),
        );
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].send_kind, OutboundPacketKind::Syn);
    }

    #[test]
    fn gateway_probe_capture_bounds_syn_samples_at_max() {
        let boundary = crate::gateway_boundary::GatewayBoundaryCounters::new();
        let mut pending = Vec::new();
        let first = RouterHash::from_bytes([0xa0; 32]);
        capture_syn_gateway_probe_sample(
            &boundary,
            &mut pending,
            &gateway_plan(first),
            &probe_request(OutboundPacketKind::Data),
        );
        for index in 0..crate::gateway_boundary::MAX_GATEWAY_PROBE_SAMPLES {
            let mut bytes = [0u8; 32];
            bytes[0] = 0x10 + u8::try_from(index).expect("bounded sample index");
            let gateway = RouterHash::from_bytes(bytes);
            capture_syn_gateway_probe_sample(
                &boundary,
                &mut pending,
                &gateway_plan(gateway),
                &probe_request(OutboundPacketKind::Syn),
            );
        }
        assert_eq!(
            pending.len(),
            crate::gateway_boundary::MAX_GATEWAY_PROBE_SAMPLES
        );
        let extra_gateway = RouterHash::from_bytes([0xee; 32]);
        capture_syn_gateway_probe_sample(
            &boundary,
            &mut pending,
            &gateway_plan(extra_gateway),
            &probe_request(OutboundPacketKind::Syn),
        );
        assert_eq!(
            pending.len(),
            crate::gateway_boundary::MAX_GATEWAY_PROBE_SAMPLES
        );
        assert!(pending.iter().all(|sample| sample.gateway != extra_gateway));
    }

    #[tokio::test]
    async fn gateway_probe_wait_without_record_requests_resolution_and_holds_attempt() {
        let dir = temp_test_dir("gateway-routerinfo-wait");
        let spine = test_spine();
        let mut runner = test_runner_with_bootstrap_and_discovery(&dir, None, Some(spine.clone()));
        let (delivery, _registry) = test_delivery().await;
        let gateway = RouterHash::from_bytes([0x92; 32]);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.probe_attempts, 1);
        assert_eq!(snapshot.probe.gateway_router_info_missing, 0);
        assert_eq!(snapshot.probe.terminal_total(), 0);
        assert!(spine.requested_resolutions().contains(&gateway));
        assert_eq!(spine.counters().requested_resolutions_queued, 1);
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_wait_resolves_and_dials_when_record_arrives() {
        let dir = temp_test_dir("gateway-routerinfo-resolved");
        let spine = test_spine();
        let record = validated_record(0x71, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with_records(Vec::new());
        let mut runner =
            test_runner_with_bootstrap_and_discovery(&dir, Some(bootstrap.clone()), Some(spine));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, mut dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        assert!(runner.gateway_probe.is_none());
        assert!(runner.gateway_routerinfo_wait.is_some());
        assert!(matches!(
            bootstrap
                .lock()
                .expect("bootstrap")
                .store_mut()
                .insert(record),
            i2pr_netdb::InsertOutcome::Inserted
        ));
        runner.advance_gateway_probe(&delivery);
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        assert_eq!(dial_receiver.recv().await, Some(peer));
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_dial_requested, 1);
        assert_eq!(snapshot.probe.terminal_total(), 0);
        assert!(runner.gateway_routerinfo_wait.is_none());
        assert!(runner.gateway_probe.is_some());
        if let Some(probe) = runner.gateway_probe.as_mut() {
            probe.link_deadline_ms = 0;
        }
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_dial_deadline_elapsed, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_wait_deadline_without_record_is_router_info_missing() {
        let dir = temp_test_dir("gateway-routerinfo-deadline");
        let spine = test_spine();
        let mut runner = test_runner_with_bootstrap_and_discovery(&dir, None, Some(spine.clone()));
        let (delivery, _registry) = test_delivery().await;
        let gateway = RouterHash::from_bytes([0x94; 32]);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        assert!(runner.gateway_routerinfo_wait.is_some());
        if let Some(wait) = runner.gateway_routerinfo_wait.as_mut() {
            wait.deadline_ms = 0;
        }
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_router_info_missing, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        assert!(runner.gateway_routerinfo_wait.is_none());
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::NoNtcp2Link(GatewayBoundarySubReason::RouterInfoMissing)
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_without_discovery_keeps_immediate_missing_terminal() {
        let dir = temp_test_dir("gateway-routerinfo-none");
        let mut runner = test_runner_with_bootstrap(&dir, None);
        let (delivery, _registry) = test_delivery().await;
        let gateway = RouterHash::from_bytes([0x95; 32]);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_router_info_missing, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert!(runner.gateway_routerinfo_wait.is_none());
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_refused_resolution_retries_up_to_bound_then_expires() {
        let dir = temp_test_dir("gateway-routerinfo-refused");
        let spine = test_spine();
        for index in 0_u8..u8::try_from(MAX_REQUESTED_RESOLUTIONS).expect("bound") {
            let mut bytes = [0_u8; 32];
            bytes[0] = index + 1;
            assert!(spine.request_resolution(RouterHash::from_bytes(bytes)));
        }
        assert_eq!(
            spine.counters().requested_resolutions_queued,
            u64::try_from(MAX_REQUESTED_RESOLUTIONS).expect("bound")
        );
        let mut runner = test_runner_with_bootstrap_and_discovery(&dir, None, Some(spine.clone()));
        let (delivery, _registry) = test_delivery().await;
        let gateway = RouterHash::from_bytes([0x96; 32]);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        assert_eq!(spine.counters().requested_resolutions_refused_bound, 1);
        assert!(!spine.requested_resolutions().contains(&gateway));
        {
            let wait = runner.gateway_routerinfo_wait.as_mut().expect("wait");
            assert_eq!(wait.requests, 1);
            wait.next_request_ms = 0;
        }
        runner.advance_gateway_probe(&delivery);
        assert_eq!(spine.counters().requested_resolutions_refused_bound, 2);
        assert_eq!(
            runner
                .gateway_routerinfo_wait
                .as_ref()
                .expect("wait")
                .requests,
            2
        );
        runner
            .gateway_routerinfo_wait
            .as_mut()
            .expect("wait")
            .next_request_ms = 0;
        runner.advance_gateway_probe(&delivery);
        assert_eq!(spine.counters().requested_resolutions_refused_bound, 3);
        assert_eq!(
            runner
                .gateway_routerinfo_wait
                .as_ref()
                .expect("wait")
                .requests,
            3
        );
        runner
            .gateway_routerinfo_wait
            .as_mut()
            .expect("wait")
            .next_request_ms = 0;
        runner.advance_gateway_probe(&delivery);
        assert_eq!(spine.counters().requested_resolutions_refused_bound, 3);
        assert_eq!(
            runner
                .gateway_routerinfo_wait
                .as_ref()
                .expect("wait")
                .requests,
            3
        );
        runner
            .gateway_routerinfo_wait
            .as_mut()
            .expect("wait")
            .deadline_ms = 0;
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_router_info_missing, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        assert!(runner.gateway_routerinfo_wait.is_none());
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_wait_cancelled_at_shutdown_is_typed_terminal() {
        let dir = temp_test_dir("gateway-routerinfo-cancel");
        let spine = test_spine();
        let mut runner = test_runner_with_bootstrap_and_discovery(&dir, None, Some(spine));
        let (delivery, _registry) = test_delivery().await;
        let gateway = RouterHash::from_bytes([0x97; 32]);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        assert!(runner.gateway_routerinfo_wait.is_some());
        runner
            .cancellation
            .cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_probe_unresolved, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        assert!(runner.gateway_routerinfo_wait.is_none());
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_lease_expired_during_wait_is_typed_limit() {
        let dir = temp_test_dir("gateway-routerinfo-lease");
        let record = validated_record(0x67, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with_records(Vec::new());
        let spine = test_spine();
        let mut runner =
            test_runner_with_bootstrap_and_discovery(&dir, Some(bootstrap.clone()), Some(spine));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let _link_receiver = attach_live_ntcp2_link(&registry, peer, 0x67);
        let mut sample = gateway_sample(gateway);
        sample.lease_expiration_seconds = 10;
        let mut samples = vec![sample];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        assert!(runner.gateway_routerinfo_wait.is_some());
        bootstrap
            .lock()
            .expect("bootstrap")
            .store_mut()
            .insert(record);
        runner.advance_gateway_probe(&delivery);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_delivery_accepted, 1);
        assert_eq!(snapshot.probe.gateway_probe_unresolved, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::Unresolved
        );
        let return_path = runner.return_path.snapshot();
        assert_eq!(return_path.probe_reply.probe_reply_accepted_deliveries, 1);
        assert_eq!(return_path.probe_reply.probe_reply_accepted_valid_lease, 0);
        assert_eq!(
            return_path
                .probe_reply
                .probe_reply_lease_expired_at_delivery,
            1
        );
        assert_eq!(return_path.probe_reply.probe_reply_wait_starts, 0);
        assert_eq!(return_path.probe_reply.terminal_total(), 1);
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_undriven_discovery_wait_expires_bounded() {
        let dir = temp_test_dir("gateway-routerinfo-undriven");
        let spine = test_spine();
        let mut runner = test_runner_with_bootstrap_and_discovery(&dir, None, Some(spine.clone()));
        let (delivery, _registry) = test_delivery().await;
        let gateway = RouterHash::from_bytes([0x98; 32]);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        assert!(runner.gateway_routerinfo_wait.is_some());
        spine.advance_time(20_000);
        assert!(spine.requested_resolutions().contains(&gateway));
        if let Some(wait) = runner.gateway_routerinfo_wait.as_mut() {
            wait.deadline_ms = 0;
        }
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_router_info_missing, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        assert!(runner.gateway_routerinfo_wait.is_none());
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_unusable_address_is_typed_no_link() {
        let dir = temp_test_dir("gateway-unusable");
        let record = validated_ssu2_only_record(0x51, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, _registry) = test_delivery().await;
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_ntcp2_address_unusable, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::NoNtcp2Link(GatewayBoundarySubReason::Ntcp2AddressUnusable)
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_dial_refusal_and_deadline_are_typed_no_link() {
        let dir = temp_test_dir("gateway-dial");
        let refused_record = validated_record(0x52, false, CONTROLLED_ROUTER_VERSION);
        let refused_gateway = refused_record.key();
        let deadline_record = validated_record(0x53, false, CONTROLLED_ROUTER_VERSION);
        let deadline_gateway = deadline_record.key();
        let bootstrap = bootstrap_with_records(vec![refused_record, deadline_record]);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, _registry) = test_delivery().await;
        // No dial-request sender is attached, so the bounded queue refuses.
        let mut samples = vec![gateway_sample(refused_gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_dial_request_refused, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::NoNtcp2Link(GatewayBoundarySubReason::DialRequestRefused)
        );
        // A second prefix with an attached dial queue waits, then expires.
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, mut dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let mut samples = vec![gateway_sample(deadline_gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        let peer =
            i2pr_transport::PeerId::from_hash(Hash::from_bytes(*deadline_gateway.as_bytes()));
        assert_eq!(dial_receiver.recv().await, Some(peer));
        assert_eq!(
            runner
                .gateway_boundary
                .snapshot()
                .probe
                .gateway_dial_requested,
            1
        );
        if let Some(probe) = runner.gateway_probe.as_mut() {
            probe.link_deadline_ms = 0;
        }
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_dial_deadline_elapsed, 1);
        assert_eq!(snapshot.probe.terminal_total(), 2);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::NoNtcp2Link(GatewayBoundarySubReason::DialRequestRefused)
        );
        let deadline_label = gateway_prefix_label(&deadline_gateway);
        let deadline_prefix = snapshot
            .prefixes
            .iter()
            .find(|prefix| prefix.prefix == deadline_label)
            .expect("deadline prefix");
        assert_eq!(
            classify_gateway_boundary_counts(&deadline_prefix.counts),
            GatewayBoundaryOutcome::NoNtcp2Link(GatewayBoundarySubReason::DialDeadlineElapsed)
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_accepted_delivery_without_ack_is_no_inbound_syn_ack() {
        let dir = temp_test_dir("gateway-reply-deadline");
        let record = validated_record(0x59, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let mut link_receiver = attach_live_ntcp2_link(&registry, peer, 0x63);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        runner.advance_gateway_probe(&delivery);
        let queued = link_receiver
            .recv()
            .await
            .expect("delivered gateway envelope");
        let decoded = i2pr_proto::I2npMessage::decode_short_transport(
            &queued.bytes,
            i2pr_proto::MAX_I2NP_PAYLOAD_SIZE,
        )
        .expect("decoded gateway envelope");
        let i2pr_proto::I2npBody::TunnelGateway(gateway_message) = decoded.body() else {
            panic!("expected a TunnelGateway body");
        };
        assert_eq!(gateway_message.tunnel_id, 0x2222);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_link_established, 1);
        assert_eq!(snapshot.probe.gateway_delivery_accepted, 1);
        assert_eq!(snapshot.probe.gateway_inbound_ack_seen, 0);
        assert_eq!(snapshot.probe.terminal_total(), 0);
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::Unresolved
        );
        let Some(wait) = runner.gateway_reply_waits.front_mut() else {
            panic!("accepted delivery must await the reply deadline");
        };
        wait.deadline_ms = 0;
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_reply_deadline_elapsed, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        let outcome = classify_gateway_boundary(&snapshot);
        assert_eq!(outcome, GatewayBoundaryOutcome::NoInboundSynAck);
        assert_eq!(outcome.cause(), "no_inbound_syn_ack");
        assert!(!outcome.is_positive());
        let return_path = runner.return_path.snapshot();
        assert_eq!(return_path.probe_reply.probe_reply_accepted_deliveries, 1);
        assert_eq!(return_path.probe_reply.probe_reply_accepted_valid_lease, 1);
        assert_eq!(return_path.probe_reply.probe_reply_wait_starts, 1);
        assert_eq!(return_path.probe_reply.probe_reply_unproven_deadline, 1);
        assert_eq!(return_path.probe_reply.probe_reply_proven, 0);
        assert_eq!(return_path.probe_reply.terminal_total(), 1);
        assert_eq!(
            crate::return_path_boundary::classify_return_path_boundary(&return_path, &snapshot),
            crate::return_path_boundary::ReturnPathBoundaryOutcome::NoInboundReturnPathUnproven
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_accepted_delivery_with_ack_is_remote_obep_leg() {
        let dir = temp_test_dir("gateway-ack");
        let record = validated_record(0x5a, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let _link_receiver = attach_live_ntcp2_link(&registry, peer, 0x64);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        runner.advance_gateway_probe(&delivery);
        assert_eq!(
            classify_gateway_boundary(&runner.gateway_boundary.snapshot()),
            GatewayBoundaryOutcome::Unresolved
        );
        runner
            .gateway_boundary
            .note_trial_stage(TrialStage::SynAckSeen);
        runner.return_path.note_destination_stage(
            crate::return_path_boundary::prefix_of_bytes(sample_destination().as_bytes()),
            TrialStage::SynAckSeen,
        );
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_delivery_accepted, 1);
        assert_eq!(snapshot.probe.gateway_inbound_ack_seen, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        let outcome = classify_gateway_boundary(&snapshot);
        assert_eq!(outcome, GatewayBoundaryOutcome::RemoteObepLeg);
        assert_eq!(outcome.cause(), "remote_obep_leg");
        assert!(outcome.is_positive());
        let return_path = runner.return_path.snapshot();
        assert_eq!(
            return_path
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            1
        );
        assert_eq!(return_path.probe_reply.probe_reply_proven, 1);
        assert_eq!(
            crate::return_path_boundary::classify_return_path_boundary(&return_path, &snapshot),
            crate::return_path_boundary::ReturnPathBoundaryOutcome::OwnGatewayControlUnprovenWithTrialReturn
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_ack_before_accepted_delivery_is_not_positive() {
        let dir = temp_test_dir("gateway-ack-first");
        let record = validated_record(0x5d, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let _link_receiver = attach_live_ntcp2_link(&registry, peer, 0x65);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        // The SYN-ACK arrives before the delivery is accepted, so it belongs
        // to the reply baseline and cannot prove the post-delivery leg.
        runner
            .gateway_boundary
            .note_trial_stage(TrialStage::SynAckSeen);
        runner.return_path.note_destination_stage(
            crate::return_path_boundary::prefix_of_bytes(sample_destination().as_bytes()),
            TrialStage::SynAckSeen,
        );
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_link_established, 1);
        assert_eq!(snapshot.probe.gateway_delivery_accepted, 1);
        assert_eq!(snapshot.probe.gateway_inbound_ack_seen, 0);
        assert_eq!(snapshot.probe.terminal_total(), 0);
        let return_path = runner.return_path.snapshot();
        assert_eq!(return_path.probe_reply.probe_reply_wait_starts, 1);
        assert_eq!(
            return_path
                .probe_reply
                .probe_reply_pre_delivery_synack_ignored,
            1
        );
        assert_eq!(
            return_path
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            0
        );
        assert_eq!(return_path.probe_reply.probe_reply_proven, 0);
        let Some(wait) = runner.gateway_reply_waits.front_mut() else {
            panic!("accepted delivery must await the reply deadline");
        };
        wait.deadline_ms = 0;
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_inbound_ack_seen, 0);
        assert_eq!(snapshot.probe.gateway_reply_deadline_elapsed, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        let outcome = classify_gateway_boundary(&snapshot);
        assert_eq!(outcome, GatewayBoundaryOutcome::NoInboundSynAck);
        assert!(!outcome.is_positive());
        let return_path = runner.return_path.snapshot();
        assert_eq!(return_path.probe_reply.probe_reply_unproven_deadline, 1);
        assert_eq!(
            crate::return_path_boundary::classify_return_path_boundary(&return_path, &snapshot),
            crate::return_path_boundary::ReturnPathBoundaryOutcome::NoInboundReturnPathUnproven
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_other_destination_synack_is_not_positive() {
        let dir = temp_test_dir("gateway-other-dest");
        let record = validated_record(0x66, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let _link_receiver = attach_live_ntcp2_link(&registry, peer, 0x66);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        runner.advance_gateway_probe(&delivery);
        runner
            .gateway_boundary
            .note_trial_stage(TrialStage::SynAckSeen);
        runner.return_path.note_destination_stage(
            crate::return_path_boundary::prefix_of_bytes(&[0x6f; 32]),
            TrialStage::SynAckSeen,
        );
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_inbound_ack_seen, 0);
        assert_eq!(snapshot.probe.terminal_total(), 0);
        assert_eq!(
            runner
                .return_path
                .snapshot()
                .probe_reply
                .probe_reply_same_destination_synack_seen,
            0
        );
        let Some(wait) = runner.gateway_reply_waits.front_mut() else {
            panic!("accepted delivery must await the reply deadline");
        };
        wait.deadline_ms = 0;
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_inbound_ack_seen, 0);
        assert_eq!(snapshot.probe.gateway_reply_deadline_elapsed, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        let return_path = runner.return_path.snapshot();
        assert_eq!(
            return_path
                .probe_reply
                .probe_reply_other_destination_synack_ignored,
            1
        );
        assert_eq!(return_path.probe_reply.probe_reply_proven, 0);
        assert_eq!(
            crate::return_path_boundary::classify_return_path_boundary(&return_path, &snapshot),
            crate::return_path_boundary::ReturnPathBoundaryOutcome::NoInboundReturnPathUnproven
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_lease_expired_at_delivery_is_typed_limit() {
        let dir = temp_test_dir("gateway-lease-expired");
        let record = validated_record(0x67, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let _link_receiver = attach_live_ntcp2_link(&registry, peer, 0x67);
        let mut sample = gateway_sample(gateway);
        sample.lease_expiration_seconds = 10;
        let mut samples = vec![sample];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_delivery_accepted, 1);
        assert_eq!(snapshot.probe.gateway_probe_unresolved, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::Unresolved
        );
        let return_path = runner.return_path.snapshot();
        assert_eq!(return_path.probe_reply.probe_reply_accepted_deliveries, 1);
        assert_eq!(return_path.probe_reply.probe_reply_accepted_valid_lease, 0);
        assert_eq!(
            return_path
                .probe_reply
                .probe_reply_lease_expired_at_delivery,
            1
        );
        assert_eq!(return_path.probe_reply.probe_reply_wait_starts, 0);
        assert_eq!(return_path.probe_reply.terminal_total(), 1);
        assert_eq!(
            return_path.probe_reply.terminal_total(),
            return_path.probe_reply.accepted_total()
        );
        assert!(runner.gateway_reply_waits.is_empty());
        assert_eq!(
            crate::return_path_boundary::classify_return_path_boundary(&return_path, &snapshot),
            crate::return_path_boundary::ReturnPathBoundaryOutcome::LeaseExpiredAtDelivery
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_reply_wait_cancelled_is_typed_terminal() {
        let dir = temp_test_dir("gateway-reply-cancelled");
        let record = validated_record(0x68, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let _link_receiver = attach_live_ntcp2_link(&registry, peer, 0x68);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        runner.advance_gateway_probe(&delivery);
        assert_eq!(runner.gateway_reply_waits.len(), 1);
        runner
            .cancellation
            .cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_probe_unresolved, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::Unresolved
        );
        let return_path = runner.return_path.snapshot();
        assert_eq!(return_path.probe_reply.probe_reply_cancelled, 1);
        assert_eq!(return_path.probe_reply.terminal_total(), 1);
        assert_eq!(
            crate::return_path_boundary::classify_return_path_boundary(&return_path, &snapshot),
            crate::return_path_boundary::ReturnPathBoundaryOutcome::Unresolved
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_delivery_refusal_on_live_link_is_gateway_rejected() {
        use crate::router_i2np::Ntcp2RouterDeliveryMessage;

        let dir = temp_test_dir("gateway-queue-full");
        let record = validated_record(0x58, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let link_id = i2pr_transport::LinkId::new(0x62).expect("link generation");
        let (sender, mut link_receiver) = tokio::sync::mpsc::channel(1);
        sender
            .try_send(Ntcp2RouterDeliveryMessage {
                bytes: vec![0x41],
                completion: None,
            })
            .expect("prefilled link queue");
        assert!(registry.register_outbound(peer, link_id, sender));
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.probe_attempts, 1);
        assert_eq!(snapshot.probe.gateway_dial_requested, 1);
        assert_eq!(snapshot.probe.gateway_link_established, 1);
        assert_eq!(snapshot.probe.gateway_delivery_accepted, 0);
        assert_eq!(snapshot.probe.gateway_delivery_queue_full, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        let outcome = classify_gateway_boundary(&snapshot);
        assert_eq!(
            outcome,
            GatewayBoundaryOutcome::GatewayRejected(GatewayRejectionLabel::QueueFull)
        );
        assert_eq!(outcome.cause(), "gateway_rejected");
        assert_eq!(outcome.label(), "gateway_rejected_queue_full");
        assert!(!outcome.is_positive());
        assert_eq!(
            link_receiver
                .try_recv()
                .expect("prefilled message stays queued")
                .bytes,
            vec![0x41]
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn gateway_probe_shutdown_cancels_pending_attempt_once() {
        let dir = temp_test_dir("gateway-shutdown");
        let first = validated_record(0x5b, false, CONTROLLED_ROUTER_VERSION);
        let second = validated_record(0x5c, false, CONTROLLED_ROUTER_VERSION);
        let first_gateway = first.key();
        let second_gateway = second.key();
        let bootstrap = bootstrap_with_records(vec![first, second]);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let mut samples = vec![
            gateway_sample(first_gateway),
            gateway_sample(second_gateway),
        ];
        runner.enqueue_gateway_probe_samples(&mut samples);
        let lifecycle = crate::service_lifecycle::ServiceLifecycleController::new();
        runner.advance_gateway_probe_for_lifecycle(&delivery, &lifecycle);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.probe_attempts, 1);
        assert_eq!(snapshot.probe.gateway_dial_requested, 1);
        assert_eq!(snapshot.probe.terminal_total(), 0);
        assert_eq!(runner.gateway_probe_queue.len(), 1);
        lifecycle.request_graceful();
        assert!(!runner.cancellation.is_cancelled());
        runner.advance_gateway_probe_for_lifecycle(&delivery, &lifecycle);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.probe_attempts, 1);
        assert_eq!(snapshot.probe.gateway_probe_unresolved, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        assert!(runner.gateway_probe.is_none());
        assert!(runner.gateway_probe_queue.is_empty());
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::Unresolved
        );
        runner.advance_gateway_probe_for_lifecycle(&delivery, &lifecycle);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.gateway_probe_unresolved, 1);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn return_path_outcome(
        runner: &TrialDestinationRunner,
    ) -> crate::return_path_boundary::ReturnPathBoundaryOutcome {
        crate::return_path_boundary::classify_return_path_boundary(
            &runner.return_path.snapshot(),
            &runner.gateway_boundary.snapshot(),
        )
    }

    fn set_published_lease(runner: &mut TrialDestinationRunner, gateway: RouterHash) {
        runner.own_published_lease = Some(super::OwnPublishedLease {
            gateway,
            tunnel_id: 0x2222,
            expiration_seconds: u32::MAX,
        });
        runner.phase = super::TrialPhase::LookingUp { lookup_id: 0x55 };
    }

    fn echo_reply_from_queued(queued: &crate::router_i2np::Ntcp2RouterDeliveryMessage) -> Vec<u8> {
        let envelope = i2pr_proto::I2npMessage::decode_short_transport(
            &queued.bytes,
            i2pr_proto::MAX_I2NP_PAYLOAD_SIZE,
        )
        .expect("decoded echo gateway envelope");
        let i2pr_proto::I2npBody::TunnelGateway(gateway) = envelope.body() else {
            panic!("expected a TunnelGateway body");
        };
        assert_eq!(gateway.tunnel_id, 0x2222);
        gateway
            .message
            .encode_standard_to_vec(i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
            .expect("recovered echo message")
    }

    #[test]
    fn echo_probe_round_trips_through_gateway_envelope_with_message_id() {
        let nested = super::build_echo_probe_envelope(
            super::ECHO_NESTED_MESSAGE_ID_START,
            1_900_000_000_000,
        )
        .expect("echo probe envelope");
        let decoded =
            i2pr_proto::I2npMessage::decode_standard(&nested, i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
                .expect("decoded echo probe");
        assert!(matches!(decoded.body(), i2pr_proto::I2npBody::Garlic(_)));
        assert_eq!(
            super::standard_message_id(&nested),
            Some(super::ECHO_NESTED_MESSAGE_ID_START)
        );
        let tunnel_id = i2pr_tunnel::identity::TunnelId::new(0x2222).expect("tunnel id");
        let wrapped = crate::transit_compose::wrap_tunnel_gateway_envelope(
            tunnel_id,
            &nested,
            super::ECHO_OUTER_MESSAGE_ID_START,
        )
        .expect("gateway envelope");
        assert_eq!(super::standard_message_id(&wrapped), None);
        let envelope = i2pr_proto::I2npMessage::decode_short_transport(
            &wrapped,
            i2pr_proto::MAX_I2NP_PAYLOAD_SIZE,
        )
        .expect("decoded gateway envelope");
        match envelope.header() {
            i2pr_proto::I2npHeader::ShortTransport { message_id, .. } => {
                assert_eq!(message_id, super::ECHO_OUTER_MESSAGE_ID_START);
            }
            other => panic!("expected short transport header, got {other:?}"),
        }
        let i2pr_proto::I2npBody::TunnelGateway(gateway) = envelope.body() else {
            panic!("expected a TunnelGateway body");
        };
        assert_eq!(gateway.tunnel_id, 0x2222);
        assert!(matches!(
            gateway.message.body(),
            i2pr_proto::I2npBody::Garlic(_)
        ));
        let recovered = gateway
            .message
            .encode_standard_to_vec(i2pr_proto::MAX_I2NP_PAYLOAD_SIZE)
            .expect("recovered nested standard message");
        assert_eq!(
            super::standard_message_id(&recovered),
            Some(super::ECHO_NESTED_MESSAGE_ID_START)
        );
    }

    #[tokio::test]
    async fn echo_control_is_delivered_once_and_matched_at_inbound() {
        let dir = temp_test_dir("echo-received");
        let record = validated_record(0x71, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let mut link_receiver = attach_live_ntcp2_link(&registry, peer, 0x71);
        set_published_lease(&mut runner, gateway);
        runner.advance_gateway_probe(&delivery);
        let queued = link_receiver.recv().await.expect("delivered echo envelope");
        let recovered = echo_reply_from_queued(&queued);
        assert_eq!(
            runner.echo_message_id,
            Some(super::ECHO_NESTED_MESSAGE_ID_START)
        );
        assert_eq!(
            super::standard_message_id(&recovered),
            Some(super::ECHO_NESTED_MESSAGE_ID_START)
        );
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.echo.echo_attempts, 1);
        assert_eq!(snapshot.echo.echo_link_established, 1);
        assert_eq!(snapshot.echo.echo_delivery_accepted, 1);
        assert_eq!(snapshot.echo.echo_inbound_received, 0);
        assert_eq!(snapshot.echo.terminal_total(), 0);
        runner.handle_recovered_garlic(&recovered);
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.echo.echo_inbound_received, 1);
        assert_eq!(snapshot.echo.terminal_total(), 1);
        assert_eq!(snapshot.echo.terminal_total(), snapshot.echo.echo_attempts);
        assert_eq!(snapshot.garlic.garlic_recovered, 1);
        assert!(runner.probe_garlic.is_empty());
        assert_eq!(
            return_path_outcome(&runner),
            crate::return_path_boundary::ReturnPathBoundaryOutcome::OwnGatewayReturnPathProven
        );
        // A second advance never sends another echo and a late copy is dropped.
        runner.advance_gateway_probe(&delivery);
        assert!(link_receiver.try_recv().is_err());
        assert_eq!(runner.return_path.snapshot().echo.echo_attempts, 1);
        runner.handle_recovered_garlic(&recovered);
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.echo.echo_late_dropped, 1);
        assert_eq!(snapshot.echo.terminal_total(), 1);
        assert!(runner.probe_garlic.is_empty());
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn shutdown_discards_queued_probe_garlic_once() {
        let dir = temp_test_dir("garlic-shutdown");
        let mut runner = test_runner(&dir);
        let mut rng = ChaCha8Rng::seed_from_u64(0x6310_0001);
        let identity = DestinationIdentity::generate(&mut rng).expect("probe bridge identity");
        let bridge = SamDestinationBridge::with_router_identity(
            std::sync::Arc::new(identity),
            1_700_000_000,
            StreamingConfig::balanced(),
        );
        runner.probe_bridge = Some(SamDestinationHandle::new(bridge));
        let bytes = sample_gateway_garlic();
        runner.handle_recovered_garlic(&bytes);
        runner.handle_recovered_garlic(&bytes);
        let before = runner.return_path.snapshot();
        assert_eq!(before.garlic.garlic_recovered, 2);
        assert_eq!(runner.probe_garlic.len(), 2);
        assert_eq!(before.garlic.garlic_discarded_before_dispatch, 0);
        runner.finalize_gateway_probe_on_shutdown();
        let after = runner.return_path.snapshot();
        assert!(runner.probe_garlic.is_empty());
        assert_eq!(after.garlic.garlic_discarded_before_dispatch, 2);
        assert_eq!(after.garlic.garlic_dispatch_reports, 0);
        assert_eq!(after.garlic.garlic_queue_full, 0);
        assert_eq!(after.garlic.garlic_dispatch_unavailable, 0);
        assert_eq!(
            after.garlic.garlic_recovered,
            after.garlic.garlic_dispatch_reports
                + after.garlic.garlic_dispatch_refused
                + after.garlic.garlic_queue_full
                + after.garlic.garlic_dispatch_unavailable
                + after.garlic.garlic_discarded_before_dispatch
        );
        runner.finalize_gateway_probe_on_shutdown();
        assert_eq!(
            runner
                .return_path
                .snapshot()
                .garlic
                .garlic_discarded_before_dispatch,
            2
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn echo_mismatch_is_not_counted_and_reply_deadline_is_typed() {
        let dir = temp_test_dir("echo-deadline");
        let record = validated_record(0x72, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let _link_receiver = attach_live_ntcp2_link(&registry, peer, 0x72);
        set_published_lease(&mut runner, gateway);
        runner.advance_gateway_probe(&delivery);
        runner.handle_recovered_garlic(&sample_gateway_garlic());
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.echo.echo_inbound_mismatch, 1);
        assert_eq!(snapshot.echo.echo_inbound_received, 0);
        assert_eq!(snapshot.garlic.garlic_dispatch_unavailable, 1);
        assert_eq!(snapshot.echo.terminal_total(), 0);
        if let Some(echo) = runner.echo.as_mut()
            && let super::EchoStage::AwaitingReply { deadline_ms, .. } = &mut echo.stage
        {
            *deadline_ms = 0;
        } else {
            panic!("echo must await its reply deadline");
        }
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.echo.echo_reply_deadline_elapsed, 1);
        assert_eq!(snapshot.echo.terminal_total(), 1);
        assert_eq!(snapshot.echo.terminal_total(), snapshot.echo.echo_attempts);
        assert_eq!(
            return_path_outcome(&runner),
            crate::return_path_boundary::ReturnPathBoundaryOutcome::Unresolved
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn echo_failures_are_typed_and_terminal() {
        // Missing gateway RouterInfo.
        let dir = temp_test_dir("echo-missing");
        let mut runner = test_runner_with_bootstrap(&dir, None);
        let (delivery, _registry) = test_delivery().await;
        set_published_lease(&mut runner, RouterHash::from_bytes([0x73; 32]));
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.echo.echo_attempts, 1);
        assert_eq!(snapshot.echo.echo_router_info_missing, 1);
        assert_eq!(snapshot.echo.terminal_total(), 1);
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);

        // Dial refused: no dial-request sender is attached.
        let dir = temp_test_dir("echo-dial");
        let record = validated_record(0x74, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, _registry) = test_delivery().await;
        set_published_lease(&mut runner, gateway);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.echo.echo_dial_refused, 1);
        assert_eq!(snapshot.echo.terminal_total(), 1);
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);

        // Dial deadline: dial queued, no link ever establishes.
        let dir = temp_test_dir("echo-dial-deadline");
        let record = validated_record(0x75, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        set_published_lease(&mut runner, gateway);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.echo.echo_dial_requested, 1);
        assert_eq!(snapshot.echo.terminal_total(), 0);
        if let Some(echo) = runner.echo.as_mut()
            && let super::EchoStage::AwaitingLink { deadline_ms } = &mut echo.stage
        {
            *deadline_ms = 0;
        } else {
            panic!("echo must await its link deadline");
        }
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.echo.echo_dial_deadline_elapsed, 1);
        assert_eq!(snapshot.echo.terminal_total(), 1);
        assert_eq!(snapshot.echo.terminal_total(), snapshot.echo.echo_attempts);
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);

        // Queue full on a live link: the prefilled message stays queued.
        let dir = temp_test_dir("echo-queue-full");
        let record = validated_record(0x76, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let link_id = i2pr_transport::LinkId::new(0x76).expect("link generation");
        let (sender, mut link_receiver) = tokio::sync::mpsc::channel(1);
        sender
            .try_send(crate::router_i2np::Ntcp2RouterDeliveryMessage {
                bytes: vec![0x41],
                completion: None,
            })
            .expect("prefilled link queue");
        assert!(registry.register_outbound(peer, link_id, sender));
        set_published_lease(&mut runner, gateway);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.echo.echo_delivery_queue_full, 1);
        assert_eq!(snapshot.echo.terminal_total(), 1);
        assert_eq!(
            link_receiver
                .try_recv()
                .expect("prefilled message stays queued")
                .bytes,
            vec![0x41]
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);

        // Cancellation while awaiting the echo reply.
        let dir = temp_test_dir("echo-cancelled");
        let record = validated_record(0x77, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let _link_receiver = attach_live_ntcp2_link(&registry, peer, 0x77);
        set_published_lease(&mut runner, gateway);
        runner.advance_gateway_probe(&delivery);
        runner
            .cancellation
            .cancel(i2pr_runtime::CancellationReason::OperatorRequest);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.echo.echo_cancelled, 1);
        assert_eq!(snapshot.echo.terminal_total(), 1);
        assert_eq!(snapshot.echo.terminal_total(), snapshot.echo.echo_attempts);
        assert_eq!(
            return_path_outcome(&runner),
            crate::return_path_boundary::ReturnPathBoundaryOutcome::Unresolved
        );
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn inbound_tunnel_boundary_counts_non_tunnel_and_unknown_tunnel() {
        let dir = temp_test_dir("inbound-boundary");
        let mut runner = test_runner(&dir);
        let now_ms = 1_700_000_000_000;
        let non_tunnel = i2pr_proto::I2npMessage::new_standard(
            0x5860_7100,
            Date::from_millis(now_ms + 60_000),
            i2pr_proto::I2npBody::Data(i2pr_proto::OpaqueMessageBody {
                payload: i2pr_proto::DeferredPayload::new(
                    vec![0x41; 8],
                    i2pr_proto::MAX_I2NP_PAYLOAD_SIZE,
                )
                .expect("bounded payload"),
            }),
        )
        .expect("non-tunnel message");
        runner.accept_tunnel_payload(&non_tunnel, now_ms).await;
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.inbound.inbound_non_tunnel_body, 1);
        assert_eq!(snapshot.inbound.outcome_total(), 0);
        assert_eq!(snapshot.inbound.error_total(), 0);

        let unknown = i2pr_proto::I2npMessage::new_standard(
            0x5860_7101,
            Date::from_millis(now_ms + 60_000),
            i2pr_proto::I2npBody::TunnelData(Box::new(i2pr_proto::TunnelDataMessage {
                tunnel_id: 0x9999,
                data: [0u8; i2pr_proto::TUNNEL_DATA_PAYLOAD_SIZE],
            })),
        )
        .expect("tunnel data message");
        runner.accept_tunnel_payload(&unknown, now_ms).await;
        let snapshot = runner.return_path.snapshot();
        assert_eq!(snapshot.inbound.error_total(), 1);
        assert_eq!(snapshot.inbound.partition_total(), 2);
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trial_wire_ids_are_fresh_for_each_attempt() {
        let mut next = super::TRIAL_WIRE_ID_START;
        let first = super::allocate_trial_wire_ids(&mut next);
        let second = super::allocate_trial_wire_ids(&mut next);
        let ids = [
            first.receive,
            first.next,
            first.creator,
            first.terminal_message,
            first.outer_message,
            second.receive,
            second.next,
            second.creator,
            second.terminal_message,
            second.outer_message,
        ];
        assert!(ids.iter().all(|id| *id != 0));
        assert!(ids.iter().all(|id| *id != super::PROBE_LOOKUP_MESSAGE));
        let mut unique = ids.to_vec();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len());
        assert_ne!(first.terminal_message, first.outer_message);
        assert_ne!(second.terminal_message, second.outer_message);
    }

    #[test]
    fn indexer_lookup_selects_floodfills_by_the_daily_routing_key() {
        let remote =
            i2pr_netdb::DestinationHash::from_hash(i2pr_proto::Hash::from_bytes([0x11; 32]));
        let now_ms = 1_700_000_000_000;
        let selected = super::lease_lookup_routing_key(remote, now_ms);
        let target = super::router_hash_from_destination(remote);
        let expected =
            i2pr_netdb::daily_routing_key(&target, i2pr_proto::Date::from_millis(now_ms))
                .expect("routing key");
        assert_eq!(selected.as_bytes(), expected.as_bytes());
        assert_ne!(selected.as_bytes(), target.as_bytes());
    }

    #[test]
    fn trial_lookup_walks_past_the_default_peer_budget() {
        let policy = super::trial_lookup_policy();
        assert!(policy.max_peers_per_lookup() > LookupPolicy::default().max_peers_per_lookup());
        assert_eq!(
            policy.max_peers_per_lookup(),
            policy.max_candidates_considered()
        );
    }

    #[test]
    fn a_generated_service_destination_reloads_as_the_same_identity() {
        let dir = std::env::temp_dir().join(format!(
            "i2pr-trial-identity-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let first = super::load_or_create_identity(&dir, "trial-lease").expect("create");
        let second = super::load_or_create_identity(&dir, "trial-lease").expect("reload");
        assert_eq!(first.id().as_netdb_key(), second.id().as_netdb_key());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trial_publication_rejects_direct_transport_counting() {
        let mut coord = DestinationTunnelCoordinator::new(
            LookupPolicy::default(),
            RouterInfoStoreConfig::default(),
        );
        assert!(coord.note_direct_transport_attempt().is_err());
    }

    #[test]
    fn classic_leaseset_completes_only_the_matching_active_probe_lookup() {
        let remote =
            i2pr_netdb::DestinationHash::from_hash(i2pr_proto::Hash::from_bytes([0x11; 32]));
        let other =
            i2pr_netdb::DestinationHash::from_hash(i2pr_proto::Hash::from_bytes([0x22; 32]));
        assert!(super::classic_leaseset_completes_probe(
            Some("leaseset"),
            Some(remote),
            true,
            false,
            Some(remote),
        ));
        assert!(!super::classic_leaseset_completes_probe(
            Some("leaseset"),
            Some(other),
            true,
            false,
            Some(remote),
        ));
        assert!(!super::classic_leaseset_completes_probe(
            Some("leaseset2"),
            Some(remote),
            true,
            false,
            Some(remote),
        ));
        assert!(!super::classic_leaseset_completes_probe(
            Some("leaseset"),
            Some(remote),
            true,
            true,
            Some(remote),
        ));
        assert!(!super::classic_leaseset_completes_probe(
            Some("leaseset"),
            Some(remote),
            false,
            false,
            Some(remote),
        ));
        assert!(!super::classic_leaseset_completes_probe(
            Some("leaseset"),
            Some(remote),
            true,
            false,
            None,
        ));
        assert!(!super::classic_leaseset_completes_probe(
            Some("leaseset"),
            None,
            true,
            false,
            Some(remote),
        ));
    }

    #[test]
    fn classic_leaseset_envelope_reports_its_destination() {
        use i2pr_crypto::RouterIdentityBundle;
        use i2pr_proto::{
            CryptoKeyType, DatabaseStoreData, DatabaseStoreMessage, Date, Destination, Hash,
            I2npBody, I2npMessage, Lease, LeaseSet, PublicKey, SignatureValue,
        };
        use rand_chacha::ChaCha8Rng;
        use rand_core::SeedableRng;

        let mut rng = ChaCha8Rng::seed_from_u64(0x587);
        let signer = RouterIdentityBundle::generate(&mut rng).expect("identity");
        let destination =
            Destination::new(signer.identity().key_and_cert().clone()).expect("destination");
        let expected =
            i2pr_netdb::DestinationHash::from_hash(destination.hash().expect("destination hash"));
        let encryption = PublicKey::new(CryptoKeyType::ElGamal, vec![0x55; 256]).expect("key");
        let signing = destination.signing_key().clone();
        let lease = Lease::new(
            Hash::from_bytes([0x22; 32]),
            7,
            Date::from_millis(2_000_000),
        );
        let unsigned = LeaseSet::new(
            destination.clone(),
            encryption.clone(),
            signing.clone(),
            vec![lease.clone()],
            SignatureValue::new(signing.key_type(), vec![0u8; 64]).expect("signature"),
        )
        .expect("unsigned leaseset");
        let signature = signer
            .signing_key()
            .sign(unsigned.signed_bytes())
            .expect("sign");
        let classic = LeaseSet::new(destination, encryption, signing, vec![lease], signature)
            .expect("leaseset");
        let store = DatabaseStoreMessage {
            key: Hash::from_bytes(*expected.as_bytes()),
            reply_token: 0,
            reply_tunnel_id: None,
            reply_gateway: None,
            data: DatabaseStoreData::LeaseSet(Box::new(classic)),
        };
        let envelope = I2npMessage::new_standard(
            0x587,
            Date::from_millis(1_000_000),
            I2npBody::DatabaseStore(Box::new(store)),
        )
        .expect("envelope");
        assert_eq!(super::recovered_store_type(&envelope), Some("leaseset"));
        assert_eq!(super::database_store_destination(&envelope), Some(expected));
    }

    #[test]
    fn live_ntcp2_peer_outside_floodfill_targets_is_selected_for_builds() {
        let mut coord = trial_coordinator();
        for seed in 1..=3 {
            add_record(&mut coord, validated_record(seed, true, "0.9.62"));
        }
        let build_peer = add_record(&mut coord, validated_record(99, false, "0.9.62"));
        let destination = i2pr_netdb::DestinationHash::from_hash(Hash::from_bytes([0x42; 32]));
        let (store, fetch) =
            super::distinct_floodfill_pair(&coord, destination, &[]).expect("distinct pair");
        assert_ne!(store, fetch);
        assert!(coord.is_floodfill(&store));
        assert!(coord.is_floodfill(&fetch));
        assert!(!coord.is_floodfill(&build_peer));
        assert_ne!(build_peer, store);
        assert_ne!(build_peer, fetch);
        let decision = super::decide_build_peer(
            &coord,
            &[build_peer],
            &[],
            Some(store),
            Some(fetch),
            None,
            1_000,
        );
        assert_eq!(decision, super::BuildPeerDecision::Submit(build_peer));
    }

    #[test]
    fn live_peer_without_a_validated_record_is_refused() {
        let mut coord = trial_coordinator();
        let known = add_record(&mut coord, validated_record(1, false, "0.9.62"));
        let below_floor = add_record(&mut coord, validated_record(2, false, "0.9.61"));
        let unknown = RouterHash::from_bytes([0xAA; 32]);
        let decision = super::decide_build_peer(
            &coord,
            &[unknown, below_floor],
            &[],
            Some(known),
            None,
            None,
            1_000,
        );
        assert_eq!(
            decision,
            super::BuildPeerDecision::WaitForDial {
                peer: known,
                deadline_ms: 1_000 + super::DIAL_WAIT_TIMEOUT_MS,
            }
        );

        let mut only_below = trial_coordinator();
        let below_only = add_record(&mut only_below, validated_record(7, false, "0.9.61"));
        assert_eq!(
            super::decide_build_peer(&only_below, &[below_only], &[], None, None, None, 1_000,),
            super::BuildPeerDecision::NoCandidate
        );
    }

    #[test]
    fn live_ntcp2_peer_is_selected_without_a_session_peer_list() {
        let mut coord = trial_coordinator();
        let ntcp2_peer = add_record(&mut coord, validated_record(12, false, "0.9.62"));
        let decision =
            super::decide_build_peer(&coord, &[ntcp2_peer], &[], None, None, None, 1_000);
        assert_eq!(decision, super::BuildPeerDecision::Submit(ntcp2_peer));
    }

    #[test]
    fn ssu2_only_peer_is_never_a_dial_build_candidate() {
        let mut coord = trial_coordinator();
        let ssu2_only = add_record(&mut coord, validated_ssu2_only_record(11, "0.9.62"));
        assert_eq!(
            super::decide_build_peer(&coord, &[], &[], Some(ssu2_only), None, None, 1_000),
            super::BuildPeerDecision::NoCandidate
        );
        let ntcp2_peer = add_record(&mut coord, validated_record(12, false, "0.9.62"));
        assert_eq!(
            super::select_dial_build_peer(&coord, Some(ssu2_only), Some(ntcp2_peer), &[]),
            Some(ntcp2_peer)
        );
    }

    #[test]
    fn no_live_peer_waits_for_bounded_dial_retry_and_rotation() {
        let mut coord = trial_coordinator();
        let store = add_record(&mut coord, validated_record(1, true, "0.9.62"));
        let fetch = add_record(&mut coord, validated_record(2, true, "0.9.62"));
        let now = 10_000;
        let first = super::decide_build_peer(&coord, &[], &[], Some(store), Some(fetch), None, now);
        assert_eq!(
            first,
            super::BuildPeerDecision::WaitForDial {
                peer: store,
                deadline_ms: now + super::DIAL_WAIT_TIMEOUT_MS,
            }
        );
        let (peer, deadline_ms) = match first {
            super::BuildPeerDecision::WaitForDial { peer, deadline_ms } => (peer, deadline_ms),
            _ => panic!("expected bounded dial wait"),
        };
        let retry = super::decide_build_peer(
            &coord,
            &[],
            &[],
            Some(store),
            Some(fetch),
            Some((peer, deadline_ms)),
            now + super::BUILD_RETRY_DELAY_MS,
        );
        assert_eq!(
            retry,
            super::BuildPeerDecision::WaitForDial { peer, deadline_ms }
        );
        let expired = super::decide_build_peer(
            &coord,
            &[],
            &[],
            Some(store),
            Some(fetch),
            Some((peer, deadline_ms)),
            deadline_ms,
        );
        assert_eq!(expired, super::BuildPeerDecision::DialExpired(peer));
        let rotated = super::decide_build_peer(
            &coord,
            &[],
            &[peer],
            Some(store),
            Some(fetch),
            None,
            deadline_ms,
        );
        assert_eq!(
            rotated,
            super::BuildPeerDecision::WaitForDial {
                peer: fetch,
                deadline_ms: deadline_ms + super::DIAL_WAIT_TIMEOUT_MS,
            }
        );
    }

    #[test]
    fn rejected_direction_clears_only_its_wire_and_mints_fresh_ids() {
        let dir = temp_test_dir("wire");
        let mut runner = test_runner(&dir);
        let outbound = runner.wire_ids(BuildDirection::Outbound);
        let inbound = runner.wire_ids(BuildDirection::Inbound);
        runner.outbound_build_submitted = true;
        runner.inbound_build_submitted = true;
        runner.clear_rejected_build(BuildDirection::Outbound);
        assert!(!runner.outbound_build_submitted);
        assert!(runner.outbound_wire.is_none());
        assert!(runner.inbound_build_submitted);
        let kept = runner.inbound_wire.expect("inbound wire preserved");
        assert_eq!(kept.receive, inbound.receive);
        assert_eq!(kept.next, inbound.next);
        assert_eq!(kept.creator, inbound.creator);
        assert_eq!(kept.terminal_message, inbound.terminal_message);
        assert_eq!(kept.outer_message, inbound.outer_message);
        let fresh = runner.wire_ids(BuildDirection::Outbound);
        assert_ne!(fresh.receive, outbound.receive);
        assert_ne!(fresh.next, outbound.next);
        assert_ne!(fresh.creator, outbound.creator);
        assert_ne!(fresh.terminal_message, outbound.terminal_message);
        assert_ne!(fresh.outer_message, outbound.outer_message);
        assert_ne!(fresh.terminal_message, fresh.outer_message);

        for id in 0..=(super::MAX_SKIPPED_BUILD_PEERS as u8) {
            runner.note_skipped_build_peer(RouterHash::from_bytes([id; 32]));
        }
        assert_eq!(
            runner.skipped_build_peers.len(),
            super::MAX_SKIPPED_BUILD_PEERS
        );
        assert!(
            !runner
                .skipped_build_peers
                .contains(&RouterHash::from_bytes([0; 32]))
        );
        assert!(runner.skipped_build_peers.contains(&RouterHash::from_bytes(
            [super::MAX_SKIPPED_BUILD_PEERS as u8; 32]
        )));
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gateway_lease_source_names_selected_build_peer() {
        let build_peer = RouterHash::from_bytes([0x77; 32]);
        let source = super::trial_lease_source(build_peer, 0x1234, 1_700_000_000);
        assert_eq!(source.gateway(), Hash::from_bytes(*build_peer.as_bytes()));
        assert_eq!(source.gateway_receive_tunnel_id(), 0x1234);
        assert_eq!(source.tunnel_expires_seconds(), 1_700_000_600);
        assert_eq!(source.advertised_expires_seconds(), 1_700_000_540);
    }

    #[tokio::test]
    async fn gateway_probe_delivery_time_composition_refusal_terminates_without_delivery() {
        let dir = temp_test_dir("gateway-compose-refused");
        let record = validated_record(0x69, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let mut link_receiver = attach_live_ntcp2_link(&registry, peer, 0x69);
        let mut rng = ChaCha8Rng::seed_from_u64(0x6300_0013);
        let identity = DestinationIdentity::generate(&mut rng).expect("probe bridge identity");
        let bridge = SamDestinationBridge::with_router_identity(
            std::sync::Arc::new(identity),
            1_700_000_000,
            StreamingConfig::balanced(),
        );
        runner.probe_bridge = Some(SamDestinationHandle::new(bridge));
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        runner.advance_gateway_probe(&delivery);
        let snapshot = runner.gateway_boundary.snapshot();
        assert_eq!(snapshot.probe.probe_attempts, 1);
        assert_eq!(snapshot.probe.gateway_dial_requested, 1);
        assert_eq!(snapshot.probe.gateway_link_established, 1);
        assert_eq!(snapshot.probe.gateway_delivery_accepted, 0);
        assert_eq!(snapshot.probe.gateway_probe_unresolved, 1);
        assert_eq!(snapshot.probe.terminal_total(), 1);
        assert_eq!(
            snapshot.probe.terminal_total(),
            snapshot.probe.probe_attempts
        );
        assert_eq!(
            classify_gateway_boundary(&snapshot),
            GatewayBoundaryOutcome::Unresolved
        );
        assert!(
            link_receiver.try_recv().is_err(),
            "composition refusal must not queue a delivery"
        );
        let return_path = runner.return_path.snapshot();
        assert_eq!(return_path.probe_reply.probe_reply_accepted_deliveries, 0);
        assert_eq!(return_path.probe_reply.probe_reply_wait_starts, 0);
        assert_eq!(return_path.probe_reply.probe_reply_writer_accepted, 0);
        assert_eq!(return_path.probe_reply.probe_reply_writer_refused, 0);
        assert_eq!(return_path.probe_reply.probe_reply_writer_unobserved, 0);
        assert!(runner.gateway_reply_waits.is_empty());
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn setup_gateway_reply_wait(
        label: &str,
        seed: u64,
        link: u64,
    ) -> (
        TrialDestinationRunner,
        RouterDeliveryService,
        tokio::sync::mpsc::Receiver<crate::router_i2np::Ntcp2RouterDeliveryMessage>,
        PathBuf,
    ) {
        let dir = temp_test_dir(label);
        let record = validated_record(seed, false, CONTROLLED_ROUTER_VERSION);
        let gateway = record.key();
        let bootstrap = bootstrap_with(record);
        let mut runner = test_runner_with_bootstrap(&dir, Some(bootstrap));
        let (delivery, registry) = test_delivery().await;
        let (dial_sender, _dial_receiver) = tokio::sync::mpsc::channel(1);
        assert!(registry.attach_dial_request_sender(dial_sender));
        let peer = i2pr_transport::PeerId::from_hash(Hash::from_bytes(*gateway.as_bytes()));
        let link_receiver = attach_live_ntcp2_link(&registry, peer, link);
        let mut samples = vec![gateway_sample(gateway)];
        runner.enqueue_gateway_probe_samples(&mut samples);
        runner.advance_gateway_probe(&delivery);
        runner.advance_gateway_probe(&delivery);
        (runner, delivery, link_receiver, dir)
    }

    #[tokio::test]
    async fn gateway_probe_reply_writer_ticket_outcomes_are_exclusive() {
        // Accepted writer outcome: settled once during advance, then kept
        // through the reply deadline item and final wait finish.
        let (mut runner, delivery, mut link_receiver, dir) =
            setup_gateway_reply_wait("gateway-writer-accepted", 0x6a, 0x6a).await;
        let queued = link_receiver
            .recv()
            .await
            .expect("delivered gateway envelope");
        queued
            .completion
            .expect("delivery ticket present")
            .send(true)
            .expect("ticket receiver alive");
        runner.advance_gateway_probe(&delivery);
        let after_accept = runner.return_path.snapshot().probe_reply;
        assert_eq!(after_accept.probe_reply_writer_accepted, 1);
        assert_eq!(after_accept.probe_reply_writer_refused, 0);
        assert_eq!(after_accept.probe_reply_writer_unobserved, 0);
        assert_eq!(after_accept.terminal_total(), 0);
        runner
            .gateway_reply_waits
            .front_mut()
            .expect("reply wait stays active")
            .deadline_ms = 0;
        runner.advance_gateway_probe(&delivery);
        let finished_accept = runner.return_path.snapshot().probe_reply;
        assert_eq!(finished_accept.probe_reply_writer_accepted, 1);
        assert_eq!(finished_accept.probe_reply_writer_refused, 0);
        assert_eq!(finished_accept.probe_reply_writer_unobserved, 0);
        assert_eq!(finished_accept.terminal_total(), 1);
        assert_eq!(runner.gateway_boundary.snapshot().probe.terminal_total(), 1);
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);

        // Refused writer outcome: completion false settles once.
        let (mut runner, delivery, mut link_receiver, dir) =
            setup_gateway_reply_wait("gateway-writer-refused", 0x6b, 0x6b).await;
        let queued = link_receiver
            .recv()
            .await
            .expect("delivered gateway envelope");
        queued
            .completion
            .expect("delivery ticket present")
            .send(false)
            .expect("ticket receiver alive");
        runner.advance_gateway_probe(&delivery);
        let after_refuse = runner.return_path.snapshot().probe_reply;
        assert_eq!(after_refuse.probe_reply_writer_accepted, 0);
        assert_eq!(after_refuse.probe_reply_writer_refused, 1);
        assert_eq!(after_refuse.probe_reply_writer_unobserved, 0);
        assert_eq!(after_refuse.terminal_total(), 0);
        runner
            .gateway_reply_waits
            .front_mut()
            .expect("reply wait stays active")
            .deadline_ms = 0;
        runner.advance_gateway_probe(&delivery);
        let finished_refuse = runner.return_path.snapshot().probe_reply;
        assert_eq!(finished_refuse.probe_reply_writer_accepted, 0);
        assert_eq!(finished_refuse.probe_reply_writer_refused, 1);
        assert_eq!(finished_refuse.probe_reply_writer_unobserved, 0);
        assert_eq!(finished_refuse.terminal_total(), 1);
        assert_eq!(runner.gateway_boundary.snapshot().probe.terminal_total(), 1);
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);

        // Unobserved writer outcome: the queued message keeps the completion
        // sender alive, so the ticket is still pending at the deadline.
        let (mut runner, delivery, mut link_receiver, dir) =
            setup_gateway_reply_wait("gateway-writer-unobserved", 0x6c, 0x6c).await;
        let _queued = link_receiver
            .recv()
            .await
            .expect("delivered gateway envelope");
        runner.advance_gateway_probe(&delivery);
        let pending = runner.return_path.snapshot().probe_reply;
        assert_eq!(pending.probe_reply_writer_accepted, 0);
        assert_eq!(pending.probe_reply_writer_refused, 0);
        assert_eq!(pending.probe_reply_writer_unobserved, 0);
        assert_eq!(pending.terminal_total(), 0);
        runner
            .gateway_reply_waits
            .front_mut()
            .expect("reply wait stays active")
            .deadline_ms = 0;
        runner.advance_gateway_probe(&delivery);
        let finished_unobserved = runner.return_path.snapshot().probe_reply;
        assert_eq!(finished_unobserved.probe_reply_writer_accepted, 0);
        assert_eq!(finished_unobserved.probe_reply_writer_refused, 0);
        assert_eq!(finished_unobserved.probe_reply_writer_unobserved, 1);
        assert_eq!(finished_unobserved.terminal_total(), 1);
        assert_eq!(runner.gateway_boundary.snapshot().probe.terminal_total(), 1);
        runner.advance_gateway_probe(&delivery);
        let repeated = runner.return_path.snapshot().probe_reply;
        assert_eq!(repeated.probe_reply_writer_accepted, 0);
        assert_eq!(repeated.probe_reply_writer_refused, 0);
        assert_eq!(repeated.probe_reply_writer_unobserved, 1);
        drop(_queued);
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }
    include!("trial_destination_queue_fixture.rs");
}
