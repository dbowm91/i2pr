//! Enabled-path SSU2 supervision pump.
//!
//! After the service signals readiness, this function owns the local
//! receipt exporter and the central `select!` loop. Cancellation, inbound
//! dispatch, floodfill evaluation, and the existing ticks stay in one scope.

#![forbid(unsafe_code)]

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use i2pr_crypto::OsRng;
use rand_chacha::ChaCha8Rng;
use rand_core::TryRngCore;
use tokio::time::Interval;

use crate::bootstrap::Bootstrap;
use crate::config::Ssu2Config;
use crate::i2pcontrol_inspection::InspectionHandles;
use crate::router_i2np::{
    Ntcp2RouterDeliveryRegistry, decode_authenticated_router_i2np, floodfill_body_from_message,
    note_ntcp2_participant_lookup_acked, note_ntcp2_participant_lookup_reply,
    note_participant_lookup_reply,
    reinstall_operator_session_router_info_after_declared_host_suppressed,
};
use crate::ssu2_relay_roles::IntroducerRole;
use crate::ssu2_supervision::{NormalSsu2Owner, install_transit_creator_correlation};
use crate::{
    AuthenticatedRouterIngress, AuthenticatedRouterTransport, FloodfillEvaluationContext,
    NORMAL_FLOODFILL_MAX_RECORD_AGE_MS, correlate_ntcp2_lookup_reply, export_local_router_info,
    log_ntcp2_lookup_receipt, run_floodfill_evaluation, spawn_controlled_request_driven_lookup,
};
use i2pr_storage::Ssu2TransportIdentityStore;

const MAX_INGRESS_PER_ROUND: u8 = 8;

#[derive(Clone, Copy)]
enum MaintenanceTurn {
    Evaluation = 1,
    Receipt = 2,
    Group = 4,
    Relay = 8,
}

struct PumpTurns {
    ingress: u8,
    maintenance: u8,
    preferred: AuthenticatedRouterTransport,
}

impl Default for PumpTurns {
    fn default() -> Self {
        Self {
            ingress: 0,
            maintenance: 0,
            preferred: AuthenticatedRouterTransport::Ssu2,
        }
    }
}

impl PumpTurns {
    fn may_receive(&self) -> bool {
        self.ingress < MAX_INGRESS_PER_ROUND
    }

    fn may_maintain(&self, turn: MaintenanceTurn) -> bool {
        self.maintenance & turn as u8 == 0
    }

    fn round_started(&self) -> bool {
        self.ingress != 0 || self.maintenance != 0
    }

    fn rearm(&mut self) {
        self.ingress = 0;
        self.maintenance = 0;
    }

    fn note_ingress(&mut self, transport: AuthenticatedRouterTransport) {
        self.ingress = self.ingress.saturating_add(1);
        self.preferred = match transport {
            AuthenticatedRouterTransport::Ssu2 => AuthenticatedRouterTransport::Ntcp2,
            AuthenticatedRouterTransport::Ntcp2 => AuthenticatedRouterTransport::Ssu2,
        };
    }

    fn note_maintenance(&mut self, turn: MaintenanceTurn) {
        self.maintenance |= turn as u8;
    }

    async fn receive<T>(
        &self,
        ssu2: impl std::future::Future<Output = T>,
        ntcp2: impl std::future::Future<Output = T>,
    ) -> (AuthenticatedRouterTransport, T) {
        match self.preferred {
            AuthenticatedRouterTransport::Ssu2 => tokio::select! {
                biased;
                item = ssu2 => (AuthenticatedRouterTransport::Ssu2, item),
                item = ntcp2 => (AuthenticatedRouterTransport::Ntcp2, item),
            },
            AuthenticatedRouterTransport::Ntcp2 => tokio::select! {
                biased;
                item = ntcp2 => (AuthenticatedRouterTransport::Ntcp2, item),
                item = ssu2 => (AuthenticatedRouterTransport::Ssu2, item),
            },
        }
    }
}

// Keep the real selection policy shared with the injected scheduling tests.
// Dispatch stays in the existing owner rather than in another task or queue.
macro_rules! select_pump_turn {
    ($turns:ident;
        _ = $cancel:expr => $shutdown:block
        $changed:ident = $watch:expr => $on_changed:block
        $inbound:ident = $receive:expr => $on_inbound:block
        _ = $evaluation:expr => $on_evaluation:block
        _ = $receipt:expr => $on_receipt:block
        _ = $group:expr => $on_group:block
        _ = $relay:expr => $on_relay:block
    ) => {
        tokio::select! {
            biased;
            _ = $cancel => $shutdown
            $changed = $watch => $on_changed
            $inbound = $receive, if $turns.may_receive() => {
                $turns.note_ingress($inbound.0);
                $on_inbound
            }
            _ = $evaluation, if $turns.may_maintain(MaintenanceTurn::Evaluation) => {
                $turns.note_maintenance(MaintenanceTurn::Evaluation);
                $on_evaluation
            }
            _ = $receipt, if $turns.may_maintain(MaintenanceTurn::Receipt) => {
                $turns.note_maintenance(MaintenanceTurn::Receipt);
                $on_receipt
            }
            _ = $group, if $turns.may_maintain(MaintenanceTurn::Group) => {
                $turns.note_maintenance(MaintenanceTurn::Group);
                $on_group
            }
            _ = $relay, if $turns.may_maintain(MaintenanceTurn::Relay) => {
                $turns.note_maintenance(MaintenanceTurn::Relay);
                $on_relay
            }
            // Every eligible branch has been polled before rearming.
            // Do not rearm an empty round while the owner is idle.
            _ = std::future::ready(()), if $turns.round_started() => {
                $turns.rearm();
            }
        }
    };
}

/// Values the enabled SSU2 service already owns when the pump starts.
pub(crate) struct Ssu2CentralPumpInputs {
    pub ssu2_config: Ssu2Config,
    pub owner: NormalSsu2Owner,
    pub request_driven_lookup_probe_enabled: bool,
    pub children: i2pr_runtime::ChildScope,
    pub bootstrap: Option<Arc<Mutex<Bootstrap>>>,
    /// The same discovery spine the SSU2 owner drives.
    pub discovery: Option<Arc<crate::netdb_participation::NetDbDiscoverySpine>>,
    pub local_router_info_rx: tokio::sync::watch::Receiver<Option<Arc<Vec<u8>>>>,
    pub ntcp2_delivery: Ntcp2RouterDeliveryRegistry,
    pub ntcp2_max_active_links: usize,
    pub token: i2pr_runtime::CancellationToken,
    pub transit_owner: Option<crate::transit_owner::TransitLiveOwner<ChaCha8Rng>>,
    pub base_router_info: Vec<u8>,
    pub controlled_ntcp2_endpoint: Option<std::net::SocketAddr>,
    pub ntcp2_endpoint_scope: i2pr_runtime::Ntcp2DialScope,
    pub data_dir: PathBuf,
    pub inspection: Arc<InspectionHandles>,
    pub router_ingress:
        Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<AuthenticatedRouterIngress>>>,
    pub reply_token_probe_sent: HashSet<(i2pr_transport::PeerId, i2pr_transport::LinkId)>,
    pub pending_reply_token_probes:
        HashMap<(i2pr_transport::PeerId, i2pr_transport::LinkId), (u32, u64)>,
    pub publication_handoff: crate::router_info_publication_task::PublicationAcknowledgementHandoff,
    pub floodfill: Option<crate::floodfill::FloodfillServiceState>,
    pub pump_started: tokio::time::Instant,
    pub reply_token_probe_enabled: bool,
    pub local_router_info: tokio::sync::watch::Sender<Option<Arc<Vec<u8>>>>,
    pub bundle: Arc<i2pr_crypto::RouterIdentityBundle>,
    pub floodfill_config_path: Option<PathBuf>,
    pub controlled_floodfill: bool,
    pub publish_bound_address: bool,
    pub capacity_bandwidth: Option<i2pr_runtime::BandwidthGovernor>,
    pub bandwidth_share_percent: u8,
    pub evaluation: Interval,
    pub group_tick: Interval,
    pub relay_tick: Interval,
    pub peer_test: crate::peer_test_runtime::PeerTestRuntime,
    pub three_party: crate::peer_test_three_party::ThreePartyPeerTest,
    pub introducer: Option<IntroducerRole>,
    pub requester_signers: Option<crate::ssu2_introducer::NetDbSignerResolver>,
    pub requester_rng: Option<ChaCha8Rng>,
    pub requester: Option<crate::relay_requester::RelayRequesterOwner>,
    pub target: Option<crate::relay_target::RelayTargetOwner>,
    pub establishment_tx: tokio::sync::mpsc::Sender<crate::relay_requester::RelayEstablishment>,
    pub transit_peers: BTreeSet<i2pr_proto::Hash>,
    pub group_lifecycle: crate::service_lifecycle::ServiceLifecycleController,
}

/// Runs the enabled-path supervision loop until shutdown or failure.
pub(crate) async fn run_ssu2_central_pump(
    inputs: Ssu2CentralPumpInputs,
) -> i2pr_runtime::ServiceResult {
    let Ssu2CentralPumpInputs {
        ssu2_config,
        mut owner,
        request_driven_lookup_probe_enabled,
        children,
        bootstrap,
        discovery,
        mut local_router_info_rx,
        ntcp2_delivery,
        ntcp2_max_active_links,
        token,
        mut transit_owner,
        base_router_info,
        controlled_ntcp2_endpoint,
        ntcp2_endpoint_scope,
        data_dir,
        inspection,
        router_ingress,
        mut reply_token_probe_sent,
        mut pending_reply_token_probes,
        publication_handoff,
        mut floodfill,
        pump_started,
        reply_token_probe_enabled,
        local_router_info,
        bundle,
        floodfill_config_path,
        controlled_floodfill,
        publish_bound_address,
        capacity_bandwidth,
        bandwidth_share_percent,
        mut evaluation,
        mut group_tick,
        mut relay_tick,
        mut peer_test,
        mut three_party,
        mut introducer,
        requester_signers,
        mut requester_rng,
        mut requester,
        mut target,
        establishment_tx,
        mut transit_peers,
        group_lifecycle,
    } = inputs;

    // The sanitized local receipt export is
    // opt-in through an operator-designated destination
    // under an explicit qualification profile. It is a
    // private local readout for the guarded per-host
    // executor; it never listens, never advertises, and
    // carries no key, address, or payload.
    let mut receipt_exporter = match ssu2_config.qualification_receipt_path.clone() {
        None => None,
        Some(destination) => {
            let profile = match ssu2_config.qualification_profile {
            crate::config::Ssu2QualificationProfile::ControlledLoopback => {
                crate::ssu2_qualification_receipts::LocalQualificationProfile::ControlledLoopback
            }
            crate::config::Ssu2QualificationProfile::PrivateLan => {
                crate::ssu2_qualification_receipts::LocalQualificationProfile::PrivateLan
            }
        };
            match crate::ssu2_qualification_export::LocalReceiptExporter::new(
                crate::ssu2_qualification_receipts::LocalQualificationPermit {
                    profile,
                    consent: true,
                },
                destination,
            ) {
                Ok(exporter) => Some(exporter),
                Err(reason) => {
                    owner.shutdown().await;
                    let detail = i2pr_core::HealthDetail::new(format!(
                        "SSU2 local receipt export refused: {reason}"
                    ))
                    .ok();
                    return i2pr_runtime::ServiceResult::Failed(i2pr_core::ServiceFailure::new(
                        i2pr_core::ServiceFailureCategory::InvalidState,
                        detail,
                    ));
                }
            }
        }
    };
    let mut receipt_export_tick = crate::ssu2_timers::Ssu2PumpTimers::receipt_export_tick();
    if request_driven_lookup_probe_enabled {
        tracing::info!("controlled request-driven NTCP2 lookup worker scheduled");
        spawn_controlled_request_driven_lookup(
            &children,
            bootstrap.clone(),
            owner.handle().service().committed_router_info(),
            owner.handle().delivery().clone(),
            ntcp2_delivery.clone(),
            ntcp2_max_active_links,
        );
    }
    let mut clock_health = crate::clock_health::ClockHealthOwner::new();
    inspection.publish_local_clock_health(clock_health.reader());
    crate::transit_composition::observe_transit_retirement(
        &mut transit_owner,
        &group_lifecycle,
        |_| (),
    );
    let mut turns = PumpTurns::default();
    loop {
        select_pump_turn! { turns;
            _ = token.cancelled() => {
                // The transit owner is cancelled and
                // drained deterministically on shutdown, using
                // the same outer cancellation token the
                // service owns.
                if let Some(transit) = transit_owner.as_mut() {
                    transit.cancel();
                }
                owner.shutdown().await;
                return i2pr_runtime::ServiceResult::RequestedShutdown;
            }
            changed = local_router_info_rx.changed() => {
                if changed.is_err() {
                    if let Some(transit) = transit_owner.as_mut() {
                        transit.cancel();
                    }
                    owner.shutdown().await;
                    return i2pr_runtime::ServiceResult::RequestedShutdown;
                }
                let info = local_router_info_rx.borrow().clone()
                    .unwrap_or_else(|| Arc::new(base_router_info.clone()));
                {
                    let installed = owner.handle().service().installed_local_router_info();
                    if installed.as_deref() != Some(info.as_ref()) {
                        let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
                            .unwrap_or(0);
                        let installed_result = match controlled_ntcp2_endpoint {
                            Some(endpoint) => owner.handle()
                                .install_scoped_dual_router_info(
                                    info.as_ref().clone(),
                                    now_ms,
                                    endpoint,
                                    ntcp2_endpoint_scope,
                                ),
                            None => owner.handle().service()
                                .install_local_router_info(
                                    info.as_ref().clone(),
                                    now_ms,
                                ),
                        };
                        if installed_result.is_err() {
                            owner.shutdown().await;
                            let detail = i2pr_core::HealthDetail::new(
                                "shared NTCP2 RouterInfo failed SSU2 installation",
                            ).ok();
                            return i2pr_runtime::ServiceResult::Failed(
                                i2pr_core::ServiceFailure::new(
                                    i2pr_core::ServiceFailureCategory::InvalidState,
                                    detail,
                                ),
                            );
                        }
                    }
                }
                match i2pr_netdb::encode_router_info(info.as_ref()) {
                    Ok(encoded) => {
                        // A two-host private-LAN run needs the
                        // router's **own** signed record handed to the peer
                        // out of band, because an isolated network has no
                        // floodfill to publish it to and the SSU2
                        // publication path is loopback-clamped. The record
                        // is written under the name the peer's cache loader
                        // requires -- the lowercase hex router hash -- so the
                        // operator's step is a copy, never a decode.
                        match export_local_router_info(
                            data_dir.as_path(),
                            info.as_ref(),
                        ) {
                            Ok(Some((hash_hex, path))) => tracing::info!(
                                router_hash = %hash_hex,
                                path = %path.display(),
                                "local RouterInfo exported for out-of-band peer handoff"
                            ),
                            Ok(None) => {}
                            Err(error) => tracing::warn!(
                                reason = %error,
                                "local RouterInfo export failed"
                            ),
                        }
                        match inspection
                            .publish_local_router_info_b64(encoded.trim_end_matches('='))
                        {
                            Ok(()) => tracing::info!(
                                router_info_bytes = info.len(),
                                "updated local RouterInfo inspection snapshot published"
                            ),
                            Err(error) => tracing::warn!(
                                reason = %error,
                                "updated local RouterInfo inspection publication rejected"
                            ),
                        }
                    }
                    Err(error) => tracing::warn!(
                        reason = %error,
                        "updated local RouterInfo base64 encoding failed"
                    ),
                }
            }
            inbound = turns.receive(
                async {
                    owner.next_inbound().await.map(|inbound| AuthenticatedRouterIngress {
                        transport: AuthenticatedRouterTransport::Ssu2,
                        inbound,
                        _byte_lease: None,
                    })
                },
                async { router_ingress.lock().await.recv().await },
            ) => {
                let Some(inbound) = inbound.1 else {
                    if let Some(transit) = transit_owner.as_mut() {
                        transit.cancel();
                    }
                    owner.shutdown().await;
                    return i2pr_runtime::ServiceResult::RequestedShutdown;
                };
                let transport = inbound.transport;
                let inbound = inbound.inbound;
                if transport == AuthenticatedRouterTransport::Ntcp2
                    && !ntcp2_delivery.is_current(inbound.peer, inbound.link_id)
                {
                    // The link may have closed after queue admission but
                    // before this receiver took the event. Never let a
                    // stale generation mutate router state.
                    continue;
                }
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis().min(u128::from(u64::MAX)) as u64)
                    .unwrap_or(0);
                let decoded = match decode_authenticated_router_i2np(&inbound, now_ms) {
                    Ok(decoded) => decoded,
                    Err(_) => continue,
                };
                let outcome = decoded.outcome();
                let message = decoded.message();
                let participant_reply = match message.map(i2pr_proto::I2npMessage::body) {
                    Some(i2pr_proto::I2npBody::DatabaseStore(_)) => Some("DatabaseStore"),
                    Some(i2pr_proto::I2npBody::DatabaseSearchReply(_)) => {
                        Some("DatabaseSearchReply")
                    }
                    _ => None,
                };
                if let Some(reply) = participant_reply {
                    match transport {
                        AuthenticatedRouterTransport::Ssu2 => {
                            note_participant_lookup_reply(inbound.peer, reply);
                        }
                        AuthenticatedRouterTransport::Ntcp2 => {
                            note_ntcp2_participant_lookup_reply(inbound.peer, reply);
                        }
                    }
                }
                if transport == AuthenticatedRouterTransport::Ntcp2
                    && let Some(i2pr_proto::I2npBody::DeliveryStatus(status)) =
                        message.map(i2pr_proto::I2npMessage::body)
                {
                    note_ntcp2_participant_lookup_acked(inbound.peer, status.message_id);
                }
                let mut product_effect = false;
                if let (
                    Some(bootstrap),
                    Some(i2pr_proto::I2npBody::DatabaseStore(store)),
                ) = (
                    bootstrap.as_ref(),
                    message.map(i2pr_proto::I2npMessage::body),
                ) {
                    match bootstrap.lock() {
                        Ok(mut bootstrap) => match bootstrap
                            .ingest_authenticated_router_store(store, now_ms)
                        {
                            Ok(store_outcome) => {
                                product_effect |= matches!(
                                    store_outcome,
                                    i2pr_netdb::UnsolicitedStoreOutcome::Inserted(_)
                                );
                                tracing::info!(
                                    transport_family = match transport {
                                        AuthenticatedRouterTransport::Ntcp2 => "ntcp2",
                                        AuthenticatedRouterTransport::Ssu2 => "ssu2",
                                    },
                                    inserted = matches!(
                                        store_outcome,
                                        i2pr_netdb::UnsolicitedStoreOutcome::Inserted(_)
                                    ),
                                    "authenticated RouterInfo store applied to bootstrap peer store"
                                );
                            }
                            Err(error) => tracing::debug!(
                                reason = %error,
                                "authenticated unsolicited DatabaseStore refused"
                            ),
                        },
                        Err(_) => tracing::warn!(
                            "bootstrap NetDB lock poisoned; authenticated RouterInfo store refused"
                        ),
                    }
                }
                if transport == AuthenticatedRouterTransport::Ntcp2
                    && let Some(owner) = correlate_ntcp2_lookup_reply(
                        inbound.peer,
                        inbound.link_id,
                        message,
                        &ntcp2_delivery,
                        now_ms,
                    )
                {
                    log_ntcp2_lookup_receipt(owner, inbound.link_id);
                }
                reply_token_probe_sent.retain(|(peer, link_id)| {
                    ntcp2_delivery.is_current(*peer, *link_id)
                });
                pending_reply_token_probes.retain(|(peer, link_id), (_, expires_ms)| {
                    now_ms < *expires_ms
                        && ntcp2_delivery.is_current(*peer, *link_id)
                });
                if transport == AuthenticatedRouterTransport::Ntcp2
                    && let Some(i2pr_proto::I2npBody::DeliveryStatus(status)) =
                        message.map(i2pr_proto::I2npMessage::body)
                    && pending_reply_token_probes
                        .get(&(inbound.peer, inbound.link_id))
                        .is_some_and(|(token, expires_ms)| {
                            crate::router_i2np::reply_token_status_matches(
                                *token,
                                status.message_id,
                                status.timestamp.as_millis(),
                                now_ms,
                            )
                                && now_ms < *expires_ms
                        })
                {
                    pending_reply_token_probes
                        .remove(&(inbound.peer, inbound.link_id));
                    tracing::info!(
                        link_generation = inbound.link_id.value(),
                        "controlled NTCP2 RouterInfo DeliveryStatus correlation completed"
                    );
                }
                // The publication's acknowledgement.
                // The store the publication put on the wire
                // carries the correlator's minted reply
                // token, so the floodfill answers with a
                // `DeliveryStatus` that carries it back --
                // and the router learns that the **network
                // holds** its record, which is a different
                // fact from the transport having accepted
                // the store.
                //
                // The controlled NTCP2 probe path above
                // keeps its own table and its own
                // behaviour. This is a **separate** match,
                // scoped to the transport the publication
                // actually uses, so neither path can consume
                // the other's answer. An answer that matches
                // no live attempt is refused and counted
                // under its own reason; it never confirms
                // anything.
                if transport == AuthenticatedRouterTransport::Ssu2
                    && let Some(i2pr_proto::I2npBody::DeliveryStatus(status)) =
                        message.map(i2pr_proto::I2npMessage::body)
                {
                    // The store the publication
                    // put on the wire carries the
                    // correlator's minted reply token, so
                    // the floodfill answers with a
                    // `DeliveryStatus` that carries it back
                    // -- and the router learns that the
                    // **network holds** its record, which is
                    // a different fact from the transport
                    // having accepted the store.
                    //
                    // The acknowledgement crosses
                    // a **bounded** channel to the
                    // publication's task, which owns the
                    // correlator. This loop never awaits
                    // it: a full channel counts the
                    // acknowledgement as unmatched rather
                    // than blocking the loop or dropping it
                    // silently.
                    if !publication_handoff.acknowledge(status.message_id) {
                        tracing::debug!(
                            "router RouterInfo publication acknowledgement could not be handed over"
                        );
                    }
                }
                let mut served = false;
                if let Some(state) = floodfill.as_mut() {
                    let time = i2pr_netdb::FloodfillTime {
                        wall_ms: now_ms,
                        monotonic_ms: pump_started
                            .elapsed()
                            .as_millis()
                            .min(u128::from(u64::MAX))
                            as u64,
                    };
                    match state.handle_decoded_inbound(
                        inbound.peer,
                        inbound.link_id,
                        outcome,
                        floodfill_body_from_message(message),
                        time,
                    ) {
                        Ok(crate::floodfill::FloodfillDispatchOutcome::Ignored(_)) => {}
                        Ok(crate::floodfill::FloodfillDispatchOutcome::Lookup(Ok(()))) => {
                            tracing::info!(
                                "authenticated floodfill DatabaseLookup accepted and reply queued"
                            );
                            state
                                .drain_effects(
                                    owner.handle(),
                                    now_ms,
                                    NORMAL_FLOODFILL_MAX_RECORD_AGE_MS,
                                    &token,
                                )
                                .await;
                            served = true;
                        }
                        Ok(crate::floodfill::FloodfillDispatchOutcome::Store(
                            i2pr_netdb::FloodfillStoreEffect::Stored {
                                acknowledgement: Some(_),
                                ..
                            },
                        )) => {
                            tracing::info!(
                                transport_family = match transport {
                                    AuthenticatedRouterTransport::Ntcp2 => "ntcp2",
                                    AuthenticatedRouterTransport::Ssu2 => "ssu2",
                                },
                                "authenticated floodfill DatabaseStore accepted with response owed"
                            );
                            state
                                .drain_effects(
                                    owner.handle(),
                                    now_ms,
                                    NORMAL_FLOODFILL_MAX_RECORD_AGE_MS,
                                    &token,
                                )
                                .await;
                            served = true;
                            if reply_token_probe_enabled
                                && transport == AuthenticatedRouterTransport::Ntcp2
                                && !reply_token_probe_sent
                                    .contains(&(inbound.peer, inbound.link_id))
                                && reply_token_probe_sent.len()
                                    < ntcp2_max_active_links
                                && let Some(local_info) = crate::ntcp2_committed::current_dual_bytes(
                                    &owner.handle().service().committed_router_info()
                                )
                            {
                                let mut rng = OsRng;
                                let mut token_bytes = [0_u8; 4];
                                let mut reply_token = 0;
                                for _ in 0..4 {
                                    if rng.try_fill_bytes(&mut token_bytes).is_err() {
                                        reply_token = 0;
                                        break;
                                    }
                                    reply_token = u32::from_be_bytes(token_bytes);
                                    if reply_token != 0
                                        && reply_token != u32::MAX
                                        && !pending_reply_token_probes.values().any(
                                            |(pending, _)| *pending == reply_token,
                                        )
                                    {
                                        break;
                                    }
                                    reply_token = 0;
                                }
                                if reply_token != 0
                                    && let Ok((_local_peer, bytes)) =
                                        crate::router_i2np::build_reply_token_router_info_probe(
                                            local_info.as_ref(),
                                            reply_token,
                                            now_ms,
                                        )
                                    && let Ok(request) =
                                        crate::router_i2np::RouterDeliveryRequest::new(
                                            inbound.peer,
                                            bytes,
                                            Duration::from_secs(10),
                                        )
                                {
                                    let delivery = owner
                                        .handle()
                                        .delivery()
                                        .deliver(request, &token);
                                    if delivery
                                        == crate::router_i2np::RouterDeliveryOutcome::Accepted
                                    {
                                        reply_token_probe_sent.insert((
                                            inbound.peer,
                                            inbound.link_id,
                                        ));
                                        pending_reply_token_probes.insert(
                                            (inbound.peer, inbound.link_id),
                                            (reply_token, now_ms.saturating_add(120_000)),
                                        );
                                        tracing::info!(
                                            link_generation = inbound.link_id.value(),
                                            "controlled NTCP2 RouterInfo reply-token probe submitted"
                                        );
                                    }
                                }
                            }
                        }
                        Ok(_) => {
                            state
                                .drain_effects(
                                    owner.handle(),
                                    now_ms,
                                    NORMAL_FLOODFILL_MAX_RECORD_AGE_MS,
                                    &token,
                                )
                                .await;
                            served = true;
                        }
                        Err(_) => {}
                    }
                }
                product_effect |= served;
                // The unsolicited store is ingested
                // **once** per message. The ingest above
                // already applied it, and its condition --
                // a `DatabaseStore` body with a bootstrap
                // store -- is a strict superset of the
                // `!served` case this block used to cover.
                // The second write was a real double write
                // on every accepted unsolicited store: it
                // re-validated the record and re-applied it
                // to the store, yielding
                // `InsertOutcome::Idempotent`.
                // Refresh the transit owner's
                // creator correlation **before** the router's
                // own coordinator consumes the message. The
                // coordinator removes a pending attempt when
                // it claims the reply, so the facts have to be
                // read while the attempt is still pending.
                //
                // Without this the transit owner would claim
                // the router's own build replies as transit
                // work and spend the participation budget on
                // the router's own coordinator traffic.
                if let Some(transit) = transit_owner.as_mut() {
                    install_transit_creator_correlation(transit, &owner, now_ms);
                }
                // The router's own peer test is
                // handled here, on the daemon's own inbound
                // path, in **every** posture.
                //
                // The owner used to live inside the
                // destination-group product, so a router that
                // ran only SSU2 had no owner and no
                // corroboration. The owner is now beside the
                // transport it measures, and this is its
                // **single** consumer: two consumers would
                // answer the same probe twice and double the
                // counters.
                //
                // The message was decoded exactly once, above,
                // and the classified outcome is read here, so
                // the responder runs no decoder of its own.
                peer_test.accept_inbound(&outcome, owner.handle(), &token, now_ms);
                if let Err(error) =
                    owner.process_group_inbound(&inbound, outcome, message).await
                {
                    tracing::warn!(
                        reason = %error,
                        transition = "destination_group_pool_advancement_failed",
                        "destination-group pool advancement failed"
                    );
                    owner.shutdown().await;
                    let detail = i2pr_core::HealthDetail::new(format!(
                        "Destination-group pool advancement failed: {error}"
                    ),
                    )
                    .ok();
                    return i2pr_runtime::ServiceResult::Failed(
                        i2pr_core::ServiceFailure::new(
                            i2pr_core::ServiceFailureCategory::Internal,
                            detail,
                        ),
                    );
                }
                if product_effect
                    && transport == AuthenticatedRouterTransport::Ssu2
                    && let (Some(observer), Some(message_id)) = (
                        owner.qualification_observer(),
                        outcome.message_id(),
                    )
                {
                    let _ = observer.record_product_effect(
                        inbound.peer,
                        inbound.link_id,
                        message_id,
                    );
                }
                if !served {
                    // The production inbound path
                    // dispatches through the transit
                    // composition. The installed owner is
                    // consulted first; the controlled
                    // disabled probe is the fallback for the
                    // no-owner case only, so the two can
                    // never run beside each other.
                    let _ = crate::transit_composition::observe_transit_retirement(
                        &mut transit_owner, &group_lifecycle, |owner| {
                            crate::transit_composition::dispatch_transit_inbound(
                                owner, &outcome, &inbound, now_ms, now_ms / 1_000, transport,
                            )
                        },
                    );
                }
            }
            _ = evaluation.tick() => {
                // Reconcile the transit owner's peer
                // index against the live authenticated session
                // set and sweep expired registrations. The
                // pass is bounded, and it runs on this existing
                // periodic tick — never per message and never
                // on a new task.
                if let Some(transit) = transit_owner.as_mut() {
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| {
                            duration.as_millis().min(u128::from(u64::MAX)) as u64
                        })
                        .unwrap_or(0);
                    let mut live = owner.handle().service().active_peer_hashes();
                    // A peer with a live NTCP2 link is live for the
                    // same bounded delivery capability, so pending
                    // transit work flushes for it on this tick too.
                    live.extend(
                        transit
                            .delivery()
                            .live_session_peers()
                            .into_iter()
                            .map(|peer| peer.hash()),
                    );
                    crate::transit_composition::observe_transit_retirement(
                        &mut transit_owner, &group_lifecycle, |owner| {
                            if let Some(transit) = owner.as_mut() {
                                crate::transit_composition::reconcile_transit_peers(
                                    transit, &mut transit_peers, &live, now_ms / 1_000,
                                );
                            }
                        },
                    );
                }
                if let Some(state) = floodfill.as_mut() {
                    // The participation posture is
                    // sampled from the **live** bootstrap
                    // snapshot, not frozen at start-up, because
                    // discovery and unsolicited DatabaseStore
                    // inserts grow the validated set after
                    // bootstrap. The reconcile prune refreshes
                    // that snapshot on its own cadence, so this
                    // reads a settled count; the lock covers a
                    // copy of three integers and is never held
                    // across an await. A poisoned lock is
                    // fail-closed: no peer set, no claim.
                    let participation = bootstrap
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
                    run_floodfill_evaluation(
                        state,
                        owner.handle(),
                        &bundle,
                        FloodfillEvaluationContext {
                            data_dir: &data_dir,
                            config_path: floodfill_config_path.as_deref(),
                            controlled_profile: controlled_floodfill,
                            bound_address_publishable: publish_bound_address,
                            controlled_ntcp2_endpoint,
                            local_router_info: &local_router_info,
                            inspection: &inspection,
                            participation,
                            bandwidth: capacity_bandwidth.clone(),
                            bandwidth_share_percent,
                        },
                        &token,
                    )
                    .await;
                }
            }
            _ = receipt_export_tick.tick() => {
                if let Some(exporter) = receipt_exporter.as_mut()
                    && let Some(observer) = owner.qualification_observer()
                    && let Err(error) = exporter.export(&observer)
                {
                    tracing::warn!(
                        reason = %error,
                        transition = "ssu2_local_receipt_export_failed",
                        "SSU2 local receipt export failed"
                    );
                }
            }
            _ = group_tick.tick() => {
                clock_health.on_group_tick();
                group_lifecycle.note_ssu2_sessions(
                    owner.handle().service().active_session_count(),
                );
                group_lifecycle.log_transport_sessions();
                // The router's own peer test
                // rides this tick, in **every** posture.
                //
                // The owner holds no task, no timer and no
                // listener: the tick starts one probe on a
                // bounded cadence and expires the probes
                // that aged out, and the live inbound path
                // answers the peer's own test.
                {
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| {
                            duration
                                .as_millis()
                                .min(u128::from(u64::MAX))
                                as u64
                        })
                        .unwrap_or(0);
                    // Drain the authenticated peer-test
                    // blocks the runtime surfaced, then drive at most
                    // one attempt on the same bounded cadence. The
                    // driver holds no task and no timer of its own;
                    // this tick is its only scheduler.
                    let now_secs = now_ms / 1000;
                    let inbound_peer_tests =
                        owner.handle().service().take_inbound_peer_tests();
                    for ingress in inbound_peer_tests {
                        match ingress.ingress {
                            i2pr_runtime::PeerTestIngressKind::InSession {
                                peer,
                                ..
                            } => three_party.on_in_session_block(
                                &bundle,
                                owner.handle().service(),
                                bootstrap.as_deref(),
                                discovery.as_deref(),
                                *peer.hash().as_bytes(),
                                ingress.source,
                                &ingress.block,
                                now_secs,
                                now_ms,
                            ),
                            i2pr_runtime::PeerTestIngressKind::OutOfSession => {
                                three_party.on_out_of_session_block(
                                    &bundle,
                                    owner.handle().service(),
                                    bootstrap.as_deref(),
                                    ingress.source,
                                    ingress.address,
                                    &ingress.block,
                                    now_secs,
                                )
                            }
                        }
                    }
                    three_party.drive(
                        &bundle,
                        owner.handle().service(),
                        bootstrap.as_deref(),
                        discovery.as_deref(),
                        &token,
                        now_secs,
                        now_ms,
                    );
                    peer_test.drive(owner.handle(), &token, now_ms);
                    if owner
                        .handle()
                        .service()
                        .take_declared_external_reinstall_pending()
                        && let Ok(router_hash) = bundle.identity().hash()
                    {
                        let transport_store = Ssu2TransportIdentityStore::in_data_dir(&data_dir);
                        if let Ok(transport) = transport_store.load(*router_hash.as_bytes()) {
                            let _ = reinstall_operator_session_router_info_after_declared_host_suppressed(
                                &bundle,
                                owner.handle().service(),
                                &ssu2_config,
                                &transport,
                                now_ms,
                            );
                        }
                    }
                }
                if let Err(error) = owner.advance_groups(&group_lifecycle).await {
                    tracing::warn!(
                        reason = %error,
                        transition = "destination_group_pool_advancement_failed",
                        "destination-group pool advancement failed"
                    );
                    owner.shutdown().await;
                    let detail = i2pr_core::HealthDetail::new(format!(
                        "Destination-group pool advancement failed: {error}"
                    ),
                    )
                    .ok();
                    return i2pr_runtime::ServiceResult::Failed(
                        i2pr_core::ServiceFailure::new(
                            i2pr_core::ServiceFailureCategory::Internal,
                            detail,
                        ),
                    );
                }
            }

            _ = relay_tick.tick() => {
                // Drain the runtime's bounded
                // relay handoff into the introducer (Bob)
                // role owner. A refusal is a counted
                // outcome, never an error: the drain never
                // fails the loop.
                //
                // A block the role owner produced
                // is carried onto the session with the peer
                // it is for, so the introduction completes
                // on the wire instead of stopping at the
                // role owner's decision.
                if let Some((introducer, signers, carriage)) = introducer.as_mut()
                {
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| {
                            duration.as_millis().min(u128::from(u64::MAX)) as u64
                        })
                        .unwrap_or(0);
                    let drained = crate::ssu2_relay_drain::drain_relay_events(
                        &mut owner,
                        introducer,
                        &*signers,
                        &*carriage,
                        now_ms,
                        now_ms / 1_000,
                    );
                    if drained.drained > 0 {
                        // Counts only: the refusal keys are
                        // stable reason labels, and no peer
                        // identity is logged.
                        let carriage_refused: u64 =
                            drained.carriage_refusals.values().copied().sum();
                        tracing::debug!(
                            drained = drained.drained,
                            admitted = drained.admitted,
                            refused = drained.refused,
                            carried = drained.carried,
                            carriage_refused = carriage_refused,
                            "SSU2 introducer relay handoff drained"
                        );
                    }
                }
                // The requester (Alice) role.
                //
                // The requester's inbound events have their
                // own bounded handoff and its outbound
                // step runs on the same tick, so both halves
                // of the exchange share one cadence. The
                // owner holds no task, no timer, no
                // listener and no socket: the tick is the
                // only thing that moves it.
                if let Some(requester) = requester.as_mut()
                    && let Some(signers) = requester_signers.as_ref()
                {
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| {
                            duration.as_millis().min(u128::from(u64::MAX)) as u64
                        })
                        .unwrap_or(0);
                    let now_secs = now_ms / 1_000;
                    // The outbound half: one bounded
                    // window over the NetDB's peers. It
                    // reads only validated material and
                    // every refusal is counted under its
                    // own reason.
                    let live: Vec<i2pr_transport::PeerId> = owner
                        .handle()
                        .service()
                        .active_peer_hashes()
                        .into_iter()
                        .map(i2pr_transport::PeerId::from_hash)
                        .collect();
                    let local_endpoint =
                        owner.handle().service().local_bound_endpoint();
                    if let Some(rng) = requester_rng.as_mut() {
                        // The material is read
                        // under the router's NetDB lock and
                        // the lock is **released before**
                        // each read returns, so the
                        // signature and the transport's
                        // writes happen with no lock held.
                        // A router that holds no usable
                        // store refuses under its own typed
                        // reason, and the refusal is
                        // counted: it is never a silent
                        // skip.
                        let material_source =
                            crate::relay_requester::ValidatedStoreRequesterSource::new(
                                bootstrap.as_ref(),
                            );
                        let decision = crate::relay_requester::drive_relay_request(
                            requester,
                            &material_source,
                            &live,
                            rng,
                            local_endpoint,
                            now_ms,
                            now_secs,
                        );
                        if let Some(decision) = decision
                            && matches!(
                                decision,
                                crate::relay_requester::RelayRequesterDecision::Refuse(_)
                            )
                        {
                            tracing::debug!(
                                transition = "relay_request_refused",
                                "the router asked nobody for a relay"
                            );
                        }
                    }
                    // The inbound half: the requester's
                    // own handoff.
                    let drained =
                        crate::ssu2_relay_drain::drain_requester_events(
                            &mut owner,
                            requester,
                            signers,
                            now_ms,
                            now_secs,
                        );
                    if drained.drained > 0 {
                        tracing::debug!(
                            drained = drained.drained,
                            handled = drained.handled,
                            refused = drained.refused,
                            deferred = drained.deferred,
                            firewalled = drained.firewalled,
                            "SSU2 requester relay handoff drained"
                        );
                    }
                    // The completed exchange's
                    // establishment is handed to the task
                    // that performs it. The handoff is
                    // bounded, and a full handoff returns
                    // the material to the owner under a
                    // counted reason -- it is never
                    // dropped silently.
                    if let Some((nonce, establishment)) =
                        requester.take_establishment()
                        && let Err(error) =
                            establishment_tx.try_send(establishment)
                    {
                        let returned = match error {
                            tokio::sync::mpsc::error::TrySendError::Full(
                                item,
                            ) => item,
                            tokio::sync::mpsc::error::TrySendError::Closed(
                                item,
                            ) => item,
                        };
                        requester.return_establishment(nonce, returned, now_ms);
                    }
                }
                // The target (Charlie) role.
                //
                // The target's inbound introductions have
                // their own bounded handoff and its answer
                // runs on the same tick, so both halves of
                // the exchange share one cadence. The owner
                // holds no task, no timer, no listener and
                // no socket: the tick is the only thing that
                // moves it.
                if let Some(target) = target.as_mut() {
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| {
                            duration.as_millis().min(u128::from(u64::MAX)) as u64
                        })
                        .unwrap_or(0);
                    let time = crate::relay_target::RelayTargetTime::from_wall_millis(now_ms);
                    // The drain is never skipped.
                    //
                    // The material is read under the
                    // router's NetDB lock and the lock is
                    // released **before** the read
                    // returns, so the accept is signed and
                    // staged with no lock held. A router
                    // that holds no validated store
                    // refuses the introduction under its
                    // own typed reason, and the refusal is
                    // counted: it is never a silent skip.
                    let material_source =
                        crate::relay_target::ValidatedStoreMaterialSource::new(
                            bootstrap.as_ref(),
                        );
                    let drained = crate::ssu2_relay_drain::drain_target_events_with_time(
                        &mut owner,
                        target,
                        &material_source,
                        time,
                    );
                    if drained.drained > 0 {
                        // Counts only: the refusal keys are
                        // stable reason labels, and no peer
                        // identity is logged.
                        tracing::debug!(
                            drained = drained.drained,
                            answered = drained.answered,
                            refused = drained.refused,
                            replays = drained.replays,
                            "SSU2 target relay handoff drained"
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "ssu2_pump_tests.rs"]
mod tests;
