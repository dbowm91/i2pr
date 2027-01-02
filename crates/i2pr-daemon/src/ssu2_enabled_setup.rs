//! Enabled-path SSU2 setup after the socket bind.
//!
//! Floodfill state, pump timers, the RouterInfo publication task, peer-test
//! owners, the destination-group or router-only owner, transit, and relay
//! roles are built here. Readiness is signalled before the returned inputs
//! are handed to the central pump. The disabled ingress path stays in
//! `register_ssu2_service`.

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;

use crate::ssu2_supervision::NormalSsu2Owner;

/// Values copied into the `'static` SSU2 service closure.
///
/// `config` does not outlive `register_ssu2_service`, so every value the
/// service reads is copied here. `lab_peers` is one list with two consumers:
/// the publication's target fallback and the floodfill admission set.
#[derive(Clone)]
pub(crate) struct Ssu2ServiceState {
    pub(crate) ssu2_config: crate::config::Ssu2Config,
    pub(crate) data_dir: std::path::PathBuf,
    pub(crate) router_info_store_config: i2pr_netdb::RouterInfoStoreConfig,
    pub(crate) service_tunnels: crate::config::ServiceTunnelsConfig,
    pub(crate) service_runtime_active: bool,
    pub(crate) addressbook: Arc<crate::addressbook::AddressBookManager>,
    pub(crate) floodfill_enabled: bool,
    pub(crate) controlled_floodfill: bool,
    pub(crate) reply_token_probe_enabled: bool,
    pub(crate) request_driven_lookup_probe_enabled: bool,
    pub(crate) bandwidth_share_percent: u8,
    pub(crate) transit_config: crate::config::TransitConfig,
    pub(crate) transit_bandwidth_config: crate::config::BandwidthConfig,
    pub(crate) ntcp2_max_active_links: usize,
    /// Whether this process enabled the NTCP2 transport. A router with NTCP2
    /// off has no NTCP2 dial path, so participant I2NP falls back to the
    /// established SSU2 session instead of waiting for an NTCP2 link.
    pub(crate) ntcp2_enabled: bool,
    /// Operator authority for publishing the bound NTCP2 address. It is the
    /// only authority that would put an NTCP2 address where another router
    /// can read it. This composition binds no NTCP2 surface, so there is no
    /// bound endpoint to name and the owner publishes the SSU2-only record
    /// while counting the withholding under `withheld_no_bound_socket`. An
    /// authority is not an address: a record that named an endpoint with no
    /// socket behind it would be a false claim. The seam for a composition
    /// that does bind one is `SelfPublicationOwner::refresh_ntcp2`.
    pub(crate) ntcp2_publish_bound_address: bool,
    /// Operator opt-in for NTCP2 hybrid ML-KEM-768 (`pq=4`).
    pub(crate) ntcp2_pq_hybrid_enabled: bool,
    /// Scope the separately bound NTCP2 endpoint is allowed to live in.
    /// The controlled floodfill profile keeps loopback; the guarded operator
    /// profile carries the RFC1918 scope. The two are mutually exclusive:
    /// the controlled floodfill profile already requires the NTCP2
    /// controlled-loopback profile.
    pub(crate) ntcp2_endpoint_scope: i2pr_runtime::Ntcp2DialScope,
    /// NTCP2 endpoint the local RouterInfo's NTCP2 address must match before
    /// the SSU2 owner will install it. Present only for the controlled
    /// floodfill profile or the private-LAN NTCP2 profile.
    pub(crate) controlled_ntcp2_endpoint: Option<std::net::SocketAddr>,
    /// Live NTCP2 listener endpoint for the RouterInfo publication task only.
    ///
    /// Floodfill dual activation consults [`Self::controlled_ntcp2_endpoint`],
    /// not this cell.
    pub(crate) composed_ntcp2_endpoint: tokio::sync::watch::Receiver<Option<std::net::SocketAddr>>,
    /// Address scope for a composed NTCP2 endpoint on the publication task.
    pub(crate) publication_ntcp2_scope: i2pr_runtime::Ntcp2DialScope,
    pub(crate) floodfill_config_path: Option<std::path::PathBuf>,
    /// Exploratory build posture, copied like every other configuration
    /// value the service closure reads.
    pub(crate) exploratory_builds: bool,
    /// Whether the router-only owner submits exploratory tunnel builds.
    ///
    /// This is `netdb.exploration_enabled`. It stays false unless the
    /// operator sets it for one process. It does not start a destination.
    pub(crate) exploration_enabled: bool,
    /// Peer-knowledge reconcile period. It reuses the NetDB participation
    /// maintenance period so the router has one peer cadence.
    pub(crate) reconcile_period_ms: u64,
    pub(crate) publish_bound_address: bool,
    pub(crate) lab_peers: Vec<[u8; 32]>,
    pub(crate) inspection: Arc<crate::i2pcontrol_inspection::InspectionHandles>,
    pub(crate) router_ingress:
        Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<crate::AuthenticatedRouterIngress>>>,
    pub(crate) ntcp2_delivery: crate::router_i2np::Ntcp2RouterDeliveryRegistry,
    pub(crate) local_router_info: tokio::sync::watch::Sender<Option<Arc<Vec<u8>>>>,
    pub(crate) local_router_info_rx: tokio::sync::watch::Receiver<Option<Arc<Vec<u8>>>>,
    pub(crate) bandwidth: Option<i2pr_runtime::BandwidthGovernor>,
    pub(crate) bootstrap: Option<Arc<std::sync::Mutex<crate::bootstrap::Bootstrap>>>,
    pub(crate) group_lifecycle: crate::service_lifecycle::ServiceLifecycleController,
    pub(crate) shared_service_manager: Option<Arc<crate::service_tunnels::ServiceTunnelManager>>,
    pub(crate) peer_profiles: crate::netdb_participation::PeerParticipationHandle,
    pub(crate) discovery: Option<Arc<crate::netdb_participation::NetDbDiscoverySpine>>,
    /// Optional in-process trial destination service id. Empty disables the lane.
    pub(crate) trial_local_destination: Option<String>,
    /// Optional remote destination for one in-process streaming probe.
    pub(crate) stream_probe_target: Option<crate::stream_probe::StreamProbeTarget>,
}

/// Bind outcome plus the service state the enabled path consumes.
pub(crate) struct Ssu2EnabledSetupInputs {
    pub(crate) state: Ssu2ServiceState,
    pub(crate) cancellation: i2pr_runtime::CancellationToken,
    pub(crate) children: i2pr_runtime::ChildScope,
    pub(crate) readiness: i2pr_runtime::Readiness,
    pub(crate) handle: crate::router_i2np::Ssu2DaemonHandle,
    pub(crate) bundle: Arc<i2pr_crypto::RouterIdentityBundle>,
    pub(crate) router_hash: i2pr_proto::Hash,
    pub(crate) local_router_hash: [u8; 32],
    pub(crate) base_router_info: Vec<u8>,
    pub(crate) transit_bandwidth: Option<i2pr_runtime::BandwidthGovernor>,
    pub(crate) initiator_pin: Option<Arc<crate::ntcp2_initiator::InitiatorPin>>,
}

/// Builds the enabled SSU2 service and signals readiness.
///
/// Failure paths shut the owner down when it has already been built. The
/// caller runs the central pump only after this returns the pump inputs.
pub(crate) async fn prepare_ssu2_enabled_service(
    inputs: Ssu2EnabledSetupInputs,
) -> Result<crate::ssu2_pump::Ssu2CentralPumpInputs, i2pr_runtime::ServiceResult> {
    let Ssu2EnabledSetupInputs {
        state,
        cancellation,
        children,
        readiness,
        handle,
        bundle,
        router_hash,
        local_router_hash,
        base_router_info,
        transit_bandwidth,
        initiator_pin,
    } = inputs;
    let Ssu2ServiceState {
        ssu2_config,
        data_dir,
        router_info_store_config,
        service_tunnels,
        service_runtime_active,
        addressbook,
        floodfill_enabled,
        controlled_floodfill,
        reply_token_probe_enabled,
        request_driven_lookup_probe_enabled,
        bandwidth_share_percent,
        transit_config,
        transit_bandwidth_config,
        ntcp2_max_active_links,
        ntcp2_enabled,
        ntcp2_publish_bound_address,
        ntcp2_pq_hybrid_enabled,
        ntcp2_endpoint_scope,
        controlled_ntcp2_endpoint,
        composed_ntcp2_endpoint,
        publication_ntcp2_scope,
        floodfill_config_path,
        exploratory_builds,
        exploration_enabled,
        reconcile_period_ms,
        publish_bound_address,
        lab_peers,
        inspection,
        router_ingress,
        ntcp2_delivery,
        local_router_info,
        local_router_info_rx,
        bandwidth,
        bootstrap,
        group_lifecycle,
        shared_service_manager,
        peer_profiles,
        discovery,
        trial_local_destination,
        stream_probe_target,
    } = state;

    // Central dispatcher pump: no task per message, no
    // unbounded retention. Outcomes are classified and
    // dropped; own the live tunnel/NetDB
    // hooks. Cancellation drains orderly.
    //
    // When the operator opts into normal
    // floodfill, the router service additionally owns a
    // FloodfillServiceState next to the socket. The
    // role starts Disabled with an empty serving NetDB
    // and evaluates upward from there on a bounded
    // tick; inbound control traffic routes through the
    // coordinator only while the role is Active,
    // otherwise the dispatcher below owns the message
    // exactly as before. On a loopback-only tree the
    // address gate keeps the role Disabled by
    // construction, so the branch is inert there.
    let local_hash = match bundle.identity().hash() {
        Ok(hash) => hash,
        Err(error) => {
            let detail =
                i2pr_core::HealthDetail::new(format!("floodfill local hash unavailable: {error}"))
                    .ok();
            return Err(i2pr_runtime::ServiceResult::Failed(
                i2pr_core::ServiceFailure::new(
                    i2pr_core::ServiceFailureCategory::InvalidState,
                    detail,
                ),
            ));
        }
    };
    let floodfill = if floodfill_enabled {
        match crate::floodfill::FloodfillServiceState::new_with_profile(
            local_hash,
            true,
            controlled_floodfill,
        ) {
            Ok(mut state) => {
                // The lab exchange is two-sided, so
                // the service that answers a listed peer's
                // store is given the same set the publication
                // uses as its target fallback.
                state.set_lab_peers(
                    lab_peers
                        .iter()
                        .map(|hash| i2pr_proto::Hash::from_bytes(*hash))
                        .collect(),
                );
                tracing::info!(
                    requested = true,
                    role = "Disabled",
                    "normal floodfill opted in; evaluating eligibility"
                );
                Some(state)
            }
            Err(error) => {
                let detail = i2pr_core::HealthDetail::new(format!(
                    "floodfill service state failed: {error:?}"
                ))
                .ok();
                return Err(i2pr_runtime::ServiceResult::Failed(
                    i2pr_core::ServiceFailure::new(
                        i2pr_core::ServiceFailureCategory::InvalidState,
                        detail,
                    ),
                ));
            }
        }
    } else {
        None
    };
    let crate::ssu2_timers::Ssu2PumpTimers {
        evaluation,
        group_tick,
        relay_tick,
    } = crate::ssu2_timers::Ssu2PumpTimers::new();
    // The publication has its **own task**, and
    // this loop holds **none** of the publication's state.
    // The only thing that crosses the boundary is the
    // inbound acknowledgement, and it crosses it over a
    // **bounded** channel that this loop never blocks on.
    let (publication_handoff, publication_inbox) =
        crate::router_info_publication_task::publication_acknowledgement_channel(
            crate::router_info_publication_task::PUBLICATION_ACKNOWLEDGEMENT_CAPACITY,
        );
    let pump_started = tokio::time::Instant::now();
    let reply_token_probe_sent = HashSet::new();
    let pending_reply_token_probes = HashMap::new();
    let token = cancellation.clone();
    // The destination-group product must come
    // up whenever a service tunnel can exist at all,
    // including when the only way to create one is
    // I2PControl. See `service_tunnels_active`.
    let has_enabled_groups = service_runtime_active;
    // The router's own peer test is owned beside
    // the SSU2 service, **not** inside the destination-group
    // product. The product exists only when a destination
    // group can exist at all, so a router that runs only
    // SSU2 had no owner and could never corroborate its own
    // reachability. The owner is built from the operator's
    // opt-in alone and is off by default, and the daemon's
    // own inbound path is its single consumer, so a probe is
    // answered exactly once.
    let peer_test = crate::peer_test_runtime::PeerTestRuntime::new(ssu2_config.peer_test);
    // The SSU2 in-band three-party peer test. It is
    // the steady-state producer of corroboration class 1, and
    // it is gated by the **same** operator opt-in: no second
    // key exists, because a second key would let an operator
    // enable half a protocol.
    let three_party = crate::peer_test_three_party::ThreePartyPeerTest::new(ssu2_config.peer_test);
    // Publish the live peer-test counters so the
    // running router's own peer-test posture is observable
    // through the inspection plane. The counters carry
    // counts only.
    inspection.publish_peer_test_counters(peer_test.counters_cell());
    // Publish the three-party driver's counters beside the I2NP owner's,
    // so a refused start or unbound helper is observable through the
    // same inspection seam. The counters carry counts only.
    inspection.publish_three_party_peer_test_counters(three_party.counters_cell());
    // The product needs the **live** bootstrap
    // handle so its reconcile can snapshot the router's
    // real peer population. The handle is cloned before
    // the borrow below so the product owns it.
    let live_bootstrap = bootstrap.clone();
    // The local observation table.
    //
    // The establishment's task records into it — the router
    // reached a peer through a relay — and the exploratory
    // driver takes from it and builds toward the peer it
    // names. The table is present only when the operator
    // has asked for the requester role, so an ordinary
    // router records nothing and names nothing.
    let relay_sessions = if ssu2_config.relay_requester {
        Some(crate::relay_session_peer::RelaySessionPeerOwner::new(true).into_handle())
    } else {
        None
    };
    let owner = match crate::ssu2_owner_setup::build_normal_ssu2_owner(
        crate::ssu2_owner_setup::Ssu2OwnerInputs {
            has_enabled_groups,
            handle,
            bootstrap: &bootstrap,
            exploratory_builds,
            exploration_enabled,
            peer_profiles: &peer_profiles,
            relay_sessions: &relay_sessions,
            data_dir: &data_dir,
            bundle: &bundle,
            service_tunnels: &service_tunnels,
            ssu2_config: &ssu2_config,
            addressbook: &addressbook,
            shared_service_manager: &shared_service_manager,
            live_bootstrap: &live_bootstrap,
            reconcile_period_ms,
            discovery: &discovery,
            children: &children,
            token: &token,
            router_info_store_config,
            group_lifecycle: &group_lifecycle,
            inspection: &inspection,
            trial_local_destination,
            stream_probe_target,
            local_router_hash: i2pr_proto::Hash::from_bytes(local_router_hash),
        },
    )
    .await
    {
        Ok(owner) => owner,
        Err(result) => return Err(result),
    };
    let initiator_only = initiator_pin.is_some();
    let owner = match spawn_router_info_publication(RouterInfoPublicationSpawn {
        owner,
        children: &children,
        router_hash,
        lab_peers: &lab_peers,
        bundle: &bundle,
        data_dir: &data_dir,
        live_bootstrap: &live_bootstrap,
        ssu2_config: &ssu2_config,
        ntcp2_publish_bound_address,
        ntcp2_pq_hybrid_enabled,
        controlled_ntcp2_endpoint,
        base_router_info: &base_router_info,
        composed_ntcp2_endpoint,
        publication_ntcp2_scope,
        ntcp2_endpoint_scope,
        inspection: &inspection,
        publication_inbox,
        admit_new_sessions: group_lifecycle.admit_new_sessions_flag(),
        capacity_bandwidth: bandwidth.clone(),
        bandwidth_share_percent,
        initiator_pin,
    })
    .await
    {
        Ok(owner) => owner,
        Err(result) => return Err(result),
    };
    // The outbound peer-session pool runs on its own task.
    // Spawn ownership and the opt-in gate live with the task.
    if let Err(result) = crate::peer_pool_task::spawn_ssu2_peer_pool(
        &ssu2_config,
        &inspection,
        owner.handle().publication_handle(),
        live_bootstrap.clone(),
        router_hash,
        &children,
        group_lifecycle.admit_new_sessions_flag(),
        ntcp2_max_active_links,
        ntcp2_enabled,
    ) {
        owner.shutdown().await;
        return Err(result);
    }
    let crate::ssu2_transit_setup::Ssu2TransitSetup {
        peers: transit_peers,
        owner: transit_owner,
    } = crate::ssu2_transit_setup::install_ssu2_transit(
        crate::ssu2_transit_setup::Ssu2TransitInputs {
            transit: transit_config,
            bandwidth: transit_bandwidth_config,
            governor: transit_bandwidth.as_ref(),
            delivery: Some(owner.handle().delivery().clone()),
            cancellation: Some(cancellation.clone()),
            identity: Some(bundle.as_ref()),
            admit_new_sessions: Some(group_lifecycle.admit_new_sessions_flag()),
            bootstrap: &bootstrap,
            inspection: &inspection,
        },
    );
    let (
        owner,
        crate::ssu2_relay_roles::Ssu2RelayRoles {
            introducer,
            requester_signers,
            requester_rng,
            requester,
            target,
            establishment_tx,
        },
    ) = match crate::ssu2_relay_roles::install_ssu2_relay_roles(
        crate::ssu2_relay_roles::Ssu2RelayRoleInputs {
            ssu2_config: &ssu2_config,
            bootstrap: &bootstrap,
            owner,
            bundle: &bundle,
            local_router_hash,
            inspection: &inspection,
            children: &children,
            live_bootstrap,
            relay_sessions,
        },
    )
    .await
    {
        Ok(installed) => installed,
        Err(result) => return Err(result),
    };
    if !owner
        .handle()
        .delivery()
        .attach_ntcp2_registry(ntcp2_delivery.clone())
    {
        owner.shutdown().await;
        let detail =
            i2pr_core::HealthDetail::new("NTCP2 router-delivery registry could not be attached")
                .ok();
        return Err(i2pr_runtime::ServiceResult::Failed(
            i2pr_core::ServiceFailure::new(i2pr_core::ServiceFailureCategory::Internal, detail),
        ));
    }
    if matches!(
        &owner,
        NormalSsu2Owner::Groups(product)
            if !product.readiness().router_ready()
    ) {
        owner.shutdown().await;
        let detail =
            i2pr_core::HealthDetail::new("Destination-group readiness was not established").ok();
        return Err(i2pr_runtime::ServiceResult::Failed(
            i2pr_core::ServiceFailure::new(i2pr_core::ServiceFailureCategory::InvalidState, detail),
        ));
    }
    if initiator_only
        && owner
            .handle()
            .service()
            .committed_router_info()
            .borrow()
            .encoded
            .is_none()
    {
        owner.shutdown().await;
        let detail = i2pr_core::HealthDetail::new(
            "initiator-only canonical owner unavailable before readiness",
        )
        .ok();
        return Err(i2pr_runtime::ServiceResult::Failed(
            i2pr_core::ServiceFailure::new(i2pr_core::ServiceFailureCategory::InvalidState, detail),
        ));
    }
    if readiness.signal_ready().is_err() {
        owner.shutdown().await;
        let detail =
            i2pr_core::HealthDetail::new("SSU2 service readiness signal was rejected").ok();
        return Err(i2pr_runtime::ServiceResult::Failed(
            i2pr_core::ServiceFailure::new(i2pr_core::ServiceFailureCategory::InvalidState, detail),
        ));
    }
    let capacity_bandwidth = bandwidth.clone();
    Ok(crate::ssu2_pump::Ssu2CentralPumpInputs {
        ssu2_config,
        owner,
        request_driven_lookup_probe_enabled,
        children,
        bootstrap,
        discovery,
        local_router_info_rx,
        ntcp2_delivery,
        ntcp2_max_active_links,
        token,
        transit_owner,
        base_router_info,
        controlled_ntcp2_endpoint,
        ntcp2_endpoint_scope,
        data_dir,
        inspection,
        router_ingress,
        reply_token_probe_sent,
        pending_reply_token_probes,
        publication_handoff,
        floodfill,
        pump_started,
        reply_token_probe_enabled,
        local_router_info,
        bundle,
        floodfill_config_path,
        controlled_floodfill,
        publish_bound_address,
        capacity_bandwidth,
        bandwidth_share_percent,
        evaluation,
        group_tick,
        relay_tick,
        peer_test,
        three_party,
        introducer,
        requester_signers,
        requester_rng,
        requester,
        target,
        establishment_tx,
        transit_peers,
        group_lifecycle,
    })
}

/// Inputs for the RouterInfo publication task spawn.
struct RouterInfoPublicationSpawn<'a> {
    owner: NormalSsu2Owner,
    children: &'a i2pr_runtime::ChildScope,
    router_hash: i2pr_proto::Hash,
    lab_peers: &'a [[u8; 32]],
    bundle: &'a Arc<i2pr_crypto::RouterIdentityBundle>,
    data_dir: &'a std::path::Path,
    base_router_info: &'a [u8],
    live_bootstrap: &'a Option<Arc<std::sync::Mutex<crate::bootstrap::Bootstrap>>>,
    ssu2_config: &'a crate::config::Ssu2Config,
    ntcp2_publish_bound_address: bool,
    ntcp2_pq_hybrid_enabled: bool,
    controlled_ntcp2_endpoint: Option<std::net::SocketAddr>,
    composed_ntcp2_endpoint: tokio::sync::watch::Receiver<Option<std::net::SocketAddr>>,
    publication_ntcp2_scope: i2pr_runtime::Ntcp2DialScope,
    ntcp2_endpoint_scope: i2pr_runtime::Ntcp2DialScope,
    inspection: &'a std::sync::Arc<crate::i2pcontrol_inspection::InspectionHandles>,
    publication_inbox: crate::router_info_publication_task::PublicationAcknowledgementInbox,
    admit_new_sessions: std::sync::Arc<std::sync::atomic::AtomicBool>,
    capacity_bandwidth: Option<i2pr_runtime::BandwidthGovernor>,
    bandwidth_share_percent: u8,
    initiator_pin: Option<Arc<crate::ntcp2_initiator::InitiatorPin>>,
}

/// Spawns the RouterInfo publication on the service's child scope.
///
/// The transport's service loop never awaits the task. The router's own
/// identity hash is already validated by the composition root, so the
/// publication's owner is always built and the task is always spawned.
/// The self-publication counters become observable on a running router.
/// The cell carries counts and stable reason labels only. A spawn failure
/// shuts the owner down before the error returns.
async fn spawn_router_info_publication(
    inputs: RouterInfoPublicationSpawn<'_>,
) -> Result<NormalSsu2Owner, i2pr_runtime::ServiceResult> {
    let RouterInfoPublicationSpawn {
        owner,
        children,
        router_hash,
        lab_peers,
        bundle,
        data_dir,
        base_router_info,
        live_bootstrap,
        ssu2_config,
        ntcp2_publish_bound_address,
        ntcp2_pq_hybrid_enabled,
        controlled_ntcp2_endpoint,
        composed_ntcp2_endpoint,
        publication_ntcp2_scope,
        ntcp2_endpoint_scope,
        inspection,
        publication_inbox,
        admit_new_sessions,
        capacity_bandwidth,
        bandwidth_share_percent,
        initiator_pin,
    } = inputs;
    let self_publication_counters: Arc<crate::i2pcontrol_inspection::SelfPublicationCounterCell> =
        Arc::new(std::sync::Mutex::new(
            crate::self_publication::SelfPublicationCounterSnapshot::default(),
        ));
    inspection.publish_self_publication_counters(Arc::clone(&self_publication_counters));
    let publication_task = crate::router_info_publication_task::RouterInfoPublicationTask {
        publication_owner: crate::router_info_publication::RouterInfoPublicationOwner::new(
            i2pr_netdb::RouterHash::from_hash(router_hash),
            crate::router_info_publication::PUBLICATION_INTERVAL_MS,
        )
        // The operator's lab peers are a
        // target fallback, consulted only when the
        // network supplied no floodfill at all.
        .with_lab_targets(
            lab_peers
                .iter()
                .map(|hash| i2pr_netdb::RouterHash::from_bytes(*hash))
                .collect(),
        ),
        handle: owner.handle().publication_handle(),
        bundle: Arc::clone(bundle),
        bootstrap: live_bootstrap.clone(),
        rng: match ChaCha8Rng::try_from_os_rng() {
            Ok(rng) => rng,
            // The publication's message id is the only
            // randomness it needs, and a router that
            // cannot reach the operating system's entropy
            // still publishes; it simply never reuses
            // an id.
            Err(_) => ChaCha8Rng::seed_from_u64(0),
        },
        inbox: publication_inbox,
        dial_timeout: crate::service_product::ServiceProductOptions::default().dial_timeout,
        qualification_profile: ssu2_config.qualification_profile,
        public_dial: ssu2_config.public_dial,
        publish_bound_address: ssu2_config.publish_bound_address,
        // The router's own published address
        // is behind the operator's explicit opt-in.
        // The NTCP2 publication authority is a
        // **second**, separate opt-in, and it is not
        // sufficient on its own -- see the note on
        // `ntcp2_publish_bound_address` above.
        self_publication: crate::self_publication::SelfPublicationOwner::new_with_ntcp2(
            ssu2_config.advertise,
            ntcp2_publish_bound_address,
        ),
        self_publication_counters,
        // The re-dated record's NTCP2 address
        // must name the router's separately bound
        // listener before the SSU2 owner will install
        // it, and the endpoint must fall inside the
        // scope the operator's profile admits.
        ntcp2_endpoint: controlled_ntcp2_endpoint,
        composed_ntcp2_endpoint,
        publication_ntcp2_scope,
        ntcp2_scope: ntcp2_endpoint_scope,
        ntcp2_withhold_placeholder: crate::router_i2np::ntcp2_composition_withhold_placeholder(0),
        ssu2_external_ipv4: ssu2_config.external_ipv4,
        base_router_info: base_router_info.to_vec(),
        ntcp2_transport: None,
        data_dir: data_dir.to_path_buf(),
        inspection: Arc::clone(inspection),
        admit_new_sessions,
        capacity_bandwidth,
        bandwidth_share_percent,
        ntcp2_pq_hybrid_enabled,
    };
    if children
        .spawn(move |cancellation| async move {
            crate::router_info_publication_task::run_router_info_publication_task(
                publication_task,
                cancellation,
                initiator_pin,
            )
            .await
        })
        .is_err()
    {
        owner.shutdown().await;
        let detail =
            i2pr_core::HealthDetail::new("the RouterInfo publication task could not be spawned")
                .ok();
        return Err(i2pr_runtime::ServiceResult::Failed(
            i2pr_core::ServiceFailure::new(i2pr_core::ServiceFailureCategory::Internal, detail),
        ));
    }
    Ok(owner)
}
