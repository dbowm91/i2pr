//! Phases of one service-router provisioning pass.
//!
//! Resolve selects the group's build targets. Provision submits the
//! outbound and inbound builds. Publish signs the LeaseSet2 and installs
//! the owner generation, then server LeaseSets are published and client
//! targets are resolved. Replenishment is a later pass: its inputs are
//! [`DestinationReplenishmentPlan`].

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use i2pr_client::{
    DestinationOutboundRole, DestinationRouting, DestinationRoutingConfig, EciesSessionConfig,
    EciesSessionManager, InboundLeaseSource, build_signed_lease_set2,
};
use i2pr_proto::Hash;
use i2pr_runtime::{CancellationToken, Ssu2InboundI2np};
use i2pr_transport::PeerId;
use i2pr_tunnel::bridge::{BridgeHeader, ShortBuildI2npBridge};
use i2pr_tunnel::identity::TunnelId;
use i2pr_tunnel::pool::TunnelSlot;
use i2pr_tunnel::short_record::HopRole;
use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use tokio::sync::Mutex;

use crate::destination_peers::{
    CandidateProjectionSummary, DestinationPeerCandidate, select_destination_path_os,
    select_projected_destination_path_os,
};
use crate::destination_tunnels::DestinationTunnelCoordinator;
use crate::exploratory_build::{
    BuildCoordinatorOutcome, BuildDirection, BuildEmissionDisposition, DestinationBuildRequest,
    ExploratoryBuildCoordinator, SubmitResult,
};
use crate::router_i2np::{RouterI2npKind, RouterI2npOutcome, Ssu2DaemonHandle};
use crate::service_tunnels::RemoteTargetProjection;
use crate::tunnel_liveness::TunnelLivenessScheduler;

use super::{
    Plan212TunnelIdAllocator, ProvisioningFailure, ServiceProductError, ServiceProductOptions,
    SpecId, await_destination_build_install, destination_build_dial_authority,
    ensure_selected_peer_session, fresh_message_id, provision_encrypted_service_target,
    publish_service_ls2_for_service, queue_startup_inbound, record_hop_selection,
    register_destination_material, reselect_inbound_with_session_terminal,
    resolve_remote_destination_for_service, selected_peer_material, should_retry_bootstrap_build,
    should_retry_inbound_build, wait_for_startup_inbound, wall_ms, wall_secs,
};

fn parsed_spec_id(runtime_spec_id: &str) -> Result<SpecId, ServiceProductError> {
    SpecId::parse(runtime_spec_id).map_err(|_| {
        ServiceProductError::Provisioning(ProvisioningFailure::from(format!(
            "{runtime_spec_id}: invalid spec id"
        )))
    })
}

type PendingOutboundBuild = (
    DestinationBuildRequest,
    ShortBuildI2npBridge,
    u32,
    Option<PeerId>,
);

/// Targets and the bootstrap slot for one destination group.
struct ResolvedGroupBuild {
    candidates: Vec<DestinationPeerCandidate>,
    projection: CandidateProjectionSummary,
    inbound_target: u16,
    outbound_target: u16,
    bootstrap_slot: Option<TunnelSlot>,
}

/// One build-index iteration after ids, dials, and the staged outbound request.
struct BuildIteration {
    need_inbound: bool,
    delivery: crate::router_i2np::RouterDeliveryService,
    rng: ChaCha8Rng,
    excluded_message_ids: Vec<u32>,
    inbound_candidates: Option<Vec<DestinationPeerCandidate>>,
    inbound_creator: TunnelId,
    inbound_reply_id: u32,
    inbound_outer_id: u32,
    inbound_bridge: ShortBuildI2npBridge,
    ids: Vec<u32>,
}

/// Builds still waiting to be submitted, plus the inbound receive ids already installed.
struct DestinationBuildGeneration {
    pending_outbound: Vec<PendingOutboundBuild>,
    bootstrap_slot: Option<TunnelSlot>,
    inbound_receive_ids: Vec<u32>,
}

/// Lease sources and installed roles the LeaseSet publication consumes.
struct DestinationLeasePublication {
    now_secs: u64,
    lease_sources: Vec<InboundLeaseSource>,
    outbound_roles: Vec<(TunnelSlot, DestinationOutboundRole)>,
    inbound_receive_ids: Vec<u32>,
}

/// Deficits and the submit cap for one replenishment pass.
pub(super) struct DestinationReplenishmentPlan {
    pub(super) inbound_deficit: usize,
    pub(super) outbound_deficit: usize,
    pub(super) submit_limit: usize,
}

/// Shared borrows for resolve, provision, and publish.
///
/// The startup id ledgers live here so every build in the pass excludes
/// the ids already handed out. Replenishment does not use this pass: it
/// runs later on the product and reads [`DestinationReplenishmentPlan`].
pub(super) struct ServiceRouterProvisioning<'a> {
    pub(super) manager: &'a Arc<crate::service_tunnels::ServiceTunnelManager>,
    pub(super) coordinator: &'a mut ExploratoryBuildCoordinator,
    pub(super) liveness: &'a mut TunnelLivenessScheduler,
    pub(super) destination_tunnels: &'a Arc<Mutex<DestinationTunnelCoordinator>>,
    pub(super) ssu2_handle: &'a mut Ssu2DaemonHandle,
    pub(super) local_hash: Hash,
    pub(super) options: ServiceProductOptions,
    pub(super) cancellation: &'a CancellationToken,
    pub(super) allocator: &'a mut Plan212TunnelIdAllocator,
    pub(super) startup_inbound: &'a mut VecDeque<Ssu2InboundI2np>,
    pub(super) startup_inbound_bytes: &'a mut usize,
    pub(super) allocated_startup_tunnel_ids: Vec<u32>,
    pub(super) allocated_startup_message_ids: Vec<u32>,
}

impl<'a> ServiceRouterProvisioning<'a> {
    /// Provisions each destination group once.
    ///
    /// Server profiles still require real outbound and inbound builds,
    /// a signed LeaseSet2, and owner registration. Client target lookup
    /// runs after every group has that material.
    pub(super) async fn provision_destinations(
        &mut self,
        runtimes: &[Arc<crate::service_tunnels::ServiceRuntime>],
    ) -> Result<(), ServiceProductError> {
        let mut provisioned_destinations = HashSet::new();
        for runtime in runtimes {
            let spec_id = parsed_spec_id(&runtime.spec_id)?;
            if !provisioned_destinations.insert(runtime.destination_id) {
                continue;
            }
            self.provision_one_destination(runtime, &spec_id).await?;
        }
        Ok(())
    }

    async fn provision_one_destination(
        &mut self,
        runtime: &Arc<crate::service_tunnels::ServiceRuntime>,
        spec_id: &SpecId,
    ) -> Result<(), ServiceProductError> {
        let resolved = self
            .resolve_group_build_targets(spec_id, runtime.destination_id)
            .await?;
        let mut pending_outbound = Vec::with_capacity(usize::from(resolved.outbound_target));
        let mut inbound_receive_ids = Vec::with_capacity(usize::from(resolved.inbound_target));
        let mut bootstrap_slot = resolved.bootstrap_slot;
        for build_index in 0..resolved.inbound_target.max(resolved.outbound_target) {
            let mut iteration = self
                .stage_one_build(
                    runtime,
                    spec_id,
                    build_index,
                    &resolved,
                    bootstrap_slot,
                    &mut pending_outbound,
                )
                .await?;
            self.bootstrap_first_outbound(
                runtime,
                spec_id,
                build_index,
                &resolved.candidates,
                &mut pending_outbound,
                &mut bootstrap_slot,
                &iteration.delivery,
                &mut iteration.excluded_message_ids,
            )
            .await?;
            self.install_inbound_generation(
                runtime,
                spec_id,
                &resolved.candidates,
                bootstrap_slot,
                iteration,
                &mut inbound_receive_ids,
            )
            .await?;
        }
        let generation = DestinationBuildGeneration {
            pending_outbound,
            bootstrap_slot,
            inbound_receive_ids,
        };
        let (lease_sources, now_secs) = self.gate_usable_leases(runtime, spec_id)?;
        let outbound_roles = self
            .submit_pending_outbound(
                runtime,
                spec_id,
                generation.pending_outbound,
                generation.bootstrap_slot,
            )
            .await?;
        self.publish_destination_lease_set(
            runtime,
            spec_id,
            DestinationLeasePublication {
                now_secs,
                lease_sources,
                outbound_roles,
                inbound_receive_ids: generation.inbound_receive_ids,
            },
        )
        .await
    }

    async fn resolve_group_build_targets(
        &mut self,
        spec_id: &SpecId,
        destination_id: i2pr_client::DestinationId,
    ) -> Result<ResolvedGroupBuild, ServiceProductError> {
        self.coordinator.advance_time(wall_ms());
        let (candidates, projection) = {
            let guard = self.destination_tunnels.lock().await;
            guard.destination_peer_candidates()
        };
        let (inbound_target, outbound_target) = self
            .manager
            .with_destination_runtime(destination_id, |destination| {
                (
                    destination.config().inbound_target(),
                    destination.config().outbound_target(),
                )
            })
            .ok_or_else(|| {
                ServiceProductError::Provisioning(ProvisioningFailure::from(format!(
                    "{spec_id}: group runtime missing"
                )))
            })?;
        if inbound_target > 0
            && outbound_target == 0
            && self.coordinator.usable_outbound_role_slots().is_empty()
        {
            return Err(ServiceProductError::Provisioning(
                ProvisioningFailure::from(format!(
                    "{spec_id}: inbound construction requires an established outbound route"
                )),
            ));
        }
        let bootstrap_slot = self
            .coordinator
            .usable_outbound_role_slots()
            .into_iter()
            .next();
        Ok(ResolvedGroupBuild {
            candidates,
            projection,
            inbound_target,
            outbound_target,
            bootstrap_slot,
        })
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    async fn stage_one_build(
        &mut self,
        runtime: &Arc<crate::service_tunnels::ServiceRuntime>,
        spec_id: &SpecId,
        build_index: u16,
        resolved: &ResolvedGroupBuild,
        bootstrap_outbound_role_slot: Option<TunnelSlot>,
        pending_outbound: &mut Vec<PendingOutboundBuild>,
    ) -> Result<BuildIteration, ServiceProductError> {
        let candidates: &[DestinationPeerCandidate] = &resolved.candidates;
        let projection_summary = &resolved.projection;
        let inbound_target = resolved.inbound_target;
        let outbound_target = resolved.outbound_target;
        let need_inbound = build_index < inbound_target;
        let outbound_candidates = if build_index < outbound_target {
            let selected = select_projected_destination_path_os(candidates, projection_summary)?;
            record_hop_selection(self.destination_tunnels, &selected).await;
            Some(selected)
        } else {
            None
        };
        let inbound_candidates = if build_index < inbound_target {
            let selected = select_projected_destination_path_os(candidates, projection_summary)?;
            record_hop_selection(self.destination_tunnels, &selected).await;
            Some(selected)
        } else {
            None
        };

        // Ten disjoint IDs cover each local creator, three remote receives,
        // the outbound terminal return tunnel, and the local inbound endpoint.
        let mut reserved_tunnel_ids = self.coordinator.reserved_tunnel_ids();
        reserved_tunnel_ids.extend(self.allocated_startup_tunnel_ids.iter().copied());
        let ids = self.allocator.allocate_set(10, &reserved_tunnel_ids)?;
        self.allocated_startup_tunnel_ids
            .extend(ids.iter().copied());
        let (ob_creator, ib_creator) = (ids[0], ids[5]);
        // Skip zero (allocator never emits it) and skip ids still
        // present in the registry (bounded retry).
        for id in &ids {
            if *id == 0 {
                return Err(ServiceProductError::Provisioning(
                    ProvisioningFailure::from(format!(
                        "{spec_id}: allocator emitted zero tunnel id"
                    )),
                ));
            }
        }
        let inbound_bridge = ShortBuildI2npBridge::new();
        let outbound_bridge = ShortBuildI2npBridge::new();
        let mut rng = ChaCha8Rng::try_from_os_rng().map_err(|_| {
            ServiceProductError::Provisioning(ProvisioningFailure::from(
                "operating-system randomness unavailable".to_owned(),
            ))
        })?;
        let delivery = self.ssu2_handle.delivery().clone();
        // Keep both terminal reply IDs distinct from currently pending
        // attempts, then keep each outer I2NP header ID independent.
        let mut excluded_message_ids = self.coordinator.reserved_message_ids();
        excluded_message_ids.extend(self.allocated_startup_message_ids.iter().copied());
        let outbound_reply_id = fresh_message_id(&mut rng, &excluded_message_ids)?;
        excluded_message_ids.push(outbound_reply_id);
        let inbound_reply_id = fresh_message_id(&mut rng, &excluded_message_ids)?;
        excluded_message_ids.push(inbound_reply_id);
        let outbound_outer_id = fresh_message_id(&mut rng, &excluded_message_ids)?;
        excluded_message_ids.push(outbound_outer_id);
        let inbound_outer_id = fresh_message_id(&mut rng, &excluded_message_ids)?;
        self.allocated_startup_message_ids.extend([
            outbound_reply_id,
            inbound_reply_id,
            outbound_outer_id,
            inbound_outer_id,
        ]);
        let outbound_peers = outbound_candidates
            .map(|selected| {
                selected_peer_material(
                    selected,
                    [
                        HopRole::Participant,
                        HopRole::Participant,
                        HopRole::OutboundEndpoint,
                    ],
                    [ids[1], ids[2], ids[3]],
                    [ids[2], ids[3], ids[4]],
                    spec_id.as_ref(),
                )
            })
            .transpose()?;
        // Inbound peer material is built after the outbound bootstrap
        // installs, so a session-filtered reselection below can prefer a
        // terminal that already has a live session (no new dial).
        if let Some(peers) = outbound_peers.as_ref() {
            let active_outbound_first_hop = bootstrap_outbound_role_slot
                .and_then(|slot| self.coordinator.registry_outbound_first_hop(slot))
                .map(|(router_hash, _)| router_hash);
            let authority = destination_build_dial_authority(
                BuildDirection::Outbound,
                peers[0].router_hash,
                active_outbound_first_hop,
            )
            .ok_or_else(|| {
                ServiceProductError::Provisioning(ProvisioningFailure::from(
                    "outbound Destination build has no authorized first hop".to_owned(),
                ))
            })?;
            ensure_selected_peer_session(
                self.destination_tunnels,
                self.ssu2_handle,
                authority,
                self.options.dial_timeout,
                self.options.ssu2_qualification_profile,
                self.options.ssu2_public_dial,
                self.cancellation,
            )
            .await?;
        }
        let outbound_creator = TunnelId::new(ob_creator).map_err(|_| {
            ServiceProductError::Provisioning(ProvisioningFailure::from(format!(
                "{spec_id}: bad outbound creator id"
            )))
        })?;
        let inbound_creator = TunnelId::new(ib_creator).map_err(|_| {
            ServiceProductError::Provisioning(ProvisioningFailure::from(format!(
                "{spec_id}: bad inbound creator id"
            )))
        })?;
        let outbound_reply_peer = outbound_peers
            .as_ref()
            .and_then(|peers| peers.last())
            .map(|peer| i2pr_transport::PeerId::from_hash(peer.router_hash));
        let mut outbound = outbound_peers.map(|peers| DestinationBuildRequest {
            destination_id: runtime.destination_id,
            direction: BuildDirection::Outbound,
            peers,
            creator_tunnel_id: outbound_creator,
            message_id: outbound_reply_id,
            outbound_reply_router: Some(self.local_hash),
            originator_hash: None,
        });
        if let Some(outbound) = outbound.take() {
            pending_outbound.push((
                outbound,
                outbound_bridge,
                outbound_outer_id,
                outbound_reply_peer,
            ));
        }
        Ok(BuildIteration {
            need_inbound,
            delivery,
            rng,
            excluded_message_ids,
            inbound_candidates,
            inbound_creator,
            inbound_reply_id,
            inbound_outer_id,
            inbound_bridge,
            ids,
        })
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    async fn bootstrap_first_outbound(
        &mut self,
        runtime: &Arc<crate::service_tunnels::ServiceRuntime>,
        spec_id: &SpecId,
        build_index: u16,
        candidates: &[DestinationPeerCandidate],
        pending_outbound: &mut Vec<PendingOutboundBuild>,
        bootstrap_slot: &mut Option<TunnelSlot>,
        delivery: &crate::router_i2np::RouterDeliveryService,
        excluded_message_ids: &mut Vec<u32>,
    ) -> Result<(), ServiceProductError> {
        let mut bootstrap_outbound_role_slot = *bootstrap_slot;
        if build_index == 0
            && bootstrap_outbound_role_slot.is_none()
            && let Some((mut outbound, mut bridge, mut outer_id, _expected_peer)) =
                pending_outbound.pop()
        {
            // At most one accounted retry: an emitted-but-unanswered
            // bootstrap is cancelled (freeing its pending slot while its
            // identifiers stay replay-retained) and resubmitted on a
            // freshly selected path with fresh tunnel/message
            // identifiers. Explicit rejection, invalid replies, local
            // delivery failure, and cancellation never loop.
            let mut attempts = 0u8;
            let (binding, bootstrap_attempt_id) = loop {
                attempts = attempts.saturating_add(1);
                let mut bootstrap_rng = ChaCha8Rng::try_from_os_rng().map_err(|_| {
                    ServiceProductError::Provisioning(ProvisioningFailure::from(
                        "operating-system randomness unavailable".to_owned(),
                    ))
                })?;
                let attempt_id = match self
                    .coordinator
                    .submit_destination(
                        outbound,
                        delivery,
                        &bridge,
                        BridgeHeader::ShortTransport {
                            message_id: outer_id,
                            expiration_seconds: wall_secs().saturating_add(60) as u32,
                        },
                        &mut bootstrap_rng,
                    )
                    .map_err(|error| ServiceProductError::Provisioning(error.into()))?
                {
                    SubmitResult::Submitted { attempt_id, .. } => attempt_id,
                    SubmitResult::Rejected { .. } => {
                        return Err(ServiceProductError::OutboundBuildDeliveryRejected);
                    }
                };
                match await_destination_build_install(
                    self.manager,
                    self.coordinator,
                    self.liveness,
                    self.ssu2_handle,
                    attempt_id,
                    runtime.destination_id,
                    BuildDirection::Outbound,
                    self.options,
                    self.cancellation,
                    self.startup_inbound,
                    self.startup_inbound_bytes,
                )
                .await
                {
                    Ok(binding) => break (binding, attempt_id),
                    Err(error) => {
                        let disposition = self
                            .coordinator
                            .emission_disposition(attempt_id)
                            .unwrap_or(BuildEmissionDisposition::NotEmitted);
                        if attempts >= 2
                            || !should_retry_bootstrap_build(&error, disposition, self.cancellation)
                        {
                            return Err(error);
                        }
                        self.coordinator.cancel(attempt_id);
                        tracing::info!(
                            build_attempt_id = attempt_id.get(),
                            originator_write_disposition = ?disposition,
                            retry_attempt = attempts + 1,
                            transition = "bootstrap_retry",
                            "destination outbound bootstrap attempt unanswered after emission",
                        );
                        // Fresh random path for the single retry: new
                        // peers, new dial authority/session, new tunnel
                        // and message identifiers. The cancelled
                        // attempt's identifiers stay replay-retained in
                        // the coordinator, so the exclusion sets below
                        // cannot collide with them.
                        let retry_selected = select_destination_path_os(candidates)?;
                        let mut reserved_tunnel_ids = self.coordinator.reserved_tunnel_ids();
                        reserved_tunnel_ids
                            .extend(self.allocated_startup_tunnel_ids.iter().copied());
                        let retry_ids = self.allocator.allocate_set(5, &reserved_tunnel_ids)?;
                        self.allocated_startup_tunnel_ids
                            .extend(retry_ids.iter().copied());
                        let retry_peers = selected_peer_material(
                            retry_selected,
                            [
                                HopRole::Participant,
                                HopRole::Participant,
                                HopRole::OutboundEndpoint,
                            ],
                            [retry_ids[1], retry_ids[2], retry_ids[3]],
                            [retry_ids[2], retry_ids[3], retry_ids[4]],
                            spec_id.as_ref(),
                        )?;
                        let retry_creator = TunnelId::new(retry_ids[0]).map_err(|_| {
                            ServiceProductError::Provisioning(ProvisioningFailure::from(format!(
                                "{spec_id}: bad retry outbound creator id"
                            )))
                        })?;
                        let authority = destination_build_dial_authority(
                            BuildDirection::Outbound,
                            retry_peers[0].router_hash,
                            None,
                        )
                        .ok_or_else(|| {
                            ServiceProductError::Provisioning(ProvisioningFailure::from(
                                "retry outbound Destination build has no authorized first hop"
                                    .to_owned(),
                            ))
                        })?;
                        ensure_selected_peer_session(
                            self.destination_tunnels,
                            self.ssu2_handle,
                            authority,
                            self.options.dial_timeout,
                            self.options.ssu2_qualification_profile,
                            self.options.ssu2_public_dial,
                            self.cancellation,
                        )
                        .await?;
                        let mut retry_rng = ChaCha8Rng::try_from_os_rng().map_err(|_| {
                            ServiceProductError::Provisioning(ProvisioningFailure::from(
                                "operating-system randomness unavailable".to_owned(),
                            ))
                        })?;
                        let retry_reply_id =
                            fresh_message_id(&mut retry_rng, excluded_message_ids)?;
                        excluded_message_ids.push(retry_reply_id);
                        let retry_outer_id =
                            fresh_message_id(&mut retry_rng, excluded_message_ids)?;
                        excluded_message_ids.push(retry_outer_id);
                        self.allocated_startup_message_ids
                            .extend([retry_reply_id, retry_outer_id]);
                        outbound = DestinationBuildRequest {
                            destination_id: runtime.destination_id,
                            direction: BuildDirection::Outbound,
                            peers: retry_peers,
                            creator_tunnel_id: retry_creator,
                            message_id: retry_reply_id,
                            outbound_reply_router: Some(self.local_hash),
                            originator_hash: None,
                        };
                        bridge = ShortBuildI2npBridge::new();
                        outer_id = retry_outer_id;
                    }
                }
            };
            // The bootstrap install commits the first
            // outbound role like every other path. The commit was
            // previously silent here, so a bootstrap-only run read
            // as match-without-install in the lane receipts
            // (run 0h6f38y_). Same line shape as the service
            // install sites; no parser change needed.
            tracing::info!(
                build_attempt_id = bootstrap_attempt_id.get(),
                direction = ?BuildDirection::Outbound,
                transition = "install_committed",
                "destination build attempt"
            );
            bootstrap_outbound_role_slot = Some(binding.role_slot);
        }
        *bootstrap_slot = bootstrap_outbound_role_slot;
        Ok(())
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    async fn install_inbound_generation(
        &mut self,
        runtime: &Arc<crate::service_tunnels::ServiceRuntime>,
        spec_id: &SpecId,
        candidates: &[DestinationPeerCandidate],
        bootstrap_outbound_role_slot: Option<TunnelSlot>,
        iteration: BuildIteration,
        inbound_receive_ids: &mut Vec<u32>,
    ) -> Result<(), ServiceProductError> {
        let BuildIteration {
            need_inbound,
            delivery,
            mut rng,
            mut excluded_message_ids,
            mut inbound_candidates,
            mut inbound_creator,
            mut inbound_reply_id,
            mut inbound_outer_id,
            mut inbound_bridge,
            ids,
        } = iteration;
        // Prefer an inbound terminal that already has a live session
        // (outbound first hop or reverse endpoint session) so the stock
        // forward to us does not depend on a fresh floodfill lookup.
        // No new dial here; dial authority still routes dials only
        // through the outbound first hop below. Reselection runs on
        // every attempt, so the single retry below also prefers a
        // currently live terminal.
        //
        // At most one accounted retry mirrors the outbound bootstrap:
        // an emitted-but-unanswered tunneled build is cancelled and
        // resubmitted through the same outbound role with fresh
        // peers/identifiers. Explicit rejection, invalid replies,
        // local delivery failure, and cancellation never loop.
        let mut inbound_receive_layout = [ids[6], ids[7], ids[8]];
        let mut inbound_next_layout = [ids[7], ids[8], ids[9]];
        let mut inbound_gateway_hash = None;
        let mut last_inbound_attempt = None;
        let mut installed_inbound = false;
        let mut local_receive_tunnel = None;
        let mut inbound_attempts = 0u8;
        while need_inbound && !installed_inbound && inbound_attempts < 2 {
            inbound_attempts = inbound_attempts.saturating_add(1);
            if inbound_attempts > 1 {
                let mut reserved_tunnel_ids = self.coordinator.reserved_tunnel_ids();
                reserved_tunnel_ids.extend(self.allocated_startup_tunnel_ids.iter().copied());
                let retry_ids = self.allocator.allocate_set(5, &reserved_tunnel_ids)?;
                self.allocated_startup_tunnel_ids
                    .extend(retry_ids.iter().copied());
                inbound_creator = TunnelId::new(retry_ids[0]).map_err(|_| {
                    ServiceProductError::Provisioning(ProvisioningFailure::from(format!(
                        "{spec_id}: bad retry inbound creator id"
                    )))
                })?;
                inbound_receive_layout = [retry_ids[1], retry_ids[2], retry_ids[3]];
                inbound_next_layout = [retry_ids[2], retry_ids[3], retry_ids[4]];
                inbound_reply_id = fresh_message_id(&mut rng, &excluded_message_ids)?;
                excluded_message_ids.push(inbound_reply_id);
                self.allocated_startup_message_ids.push(inbound_reply_id);
                inbound_outer_id = fresh_message_id(&mut rng, &excluded_message_ids)?;
                excluded_message_ids.push(inbound_outer_id);
                self.allocated_startup_message_ids.push(inbound_outer_id);
                inbound_bridge = ShortBuildI2npBridge::new();
            }
            if bootstrap_outbound_role_slot.is_some()
                && inbound_candidates.is_some()
                && let Ok(reselected) =
                    reselect_inbound_with_session_terminal(candidates, self.ssu2_handle)
            {
                tracing::info!(
                    session_backed = reselected.session_backed,
                    reselections = reselected.selections,
                    transition = "inbound_terminal_reselected",
                    "destination inbound terminal reselection",
                );
                inbound_candidates = Some(reselected.path);
            }
            let inbound_peers = inbound_candidates
                .clone()
                .map(|selected| {
                    selected_peer_material(
                        selected,
                        [
                            HopRole::InboundGateway,
                            HopRole::Participant,
                            HopRole::Participant,
                        ],
                        inbound_receive_layout,
                        inbound_next_layout,
                        spec_id.as_ref(),
                    )
                })
                .transpose()?;
            inbound_gateway_hash = inbound_peers.as_ref().map(|peers| peers[0].router_hash);
            let inbound_reply_peer = inbound_peers
                .as_ref()
                .and_then(|peers| peers.last())
                .map(|peer| i2pr_transport::PeerId::from_hash(peer.router_hash));
            let inbound = inbound_peers.map(|peers| DestinationBuildRequest {
                destination_id: runtime.destination_id,
                direction: BuildDirection::Inbound,
                peers,
                creator_tunnel_id: inbound_creator,
                message_id: inbound_reply_id,
                outbound_reply_router: None,
                originator_hash: Some(self.local_hash),
            });
            let inbound_attempt_id = if let Some(inbound) = inbound {
                let outbound_slot = bootstrap_outbound_role_slot.ok_or_else(|| {
                    ServiceProductError::Provisioning(ProvisioningFailure::from(
                        "inbound Destination build has no usable outbound tunnel route".to_owned(),
                    ))
                })?;
                let outbound_first_hop = self
                    .coordinator
                    .registry_outbound_first_hop(outbound_slot)
                    .map(|(router_hash, _)| router_hash)
                    .ok_or_else(|| {
                        ServiceProductError::Provisioning(ProvisioningFailure::from(
                            "inbound Destination route has no first hop".to_owned(),
                        ))
                    })?;
                let authority = destination_build_dial_authority(
                    BuildDirection::Inbound,
                    inbound_gateway_hash.ok_or_else(|| {
                        ServiceProductError::Provisioning(ProvisioningFailure::from(
                            "inbound Destination build has no selected gateway".to_owned(),
                        ))
                    })?,
                    Some(outbound_first_hop),
                )
                .ok_or_else(|| {
                    ServiceProductError::Provisioning(ProvisioningFailure::from(
                        "inbound Destination build has no authorized outbound first hop".to_owned(),
                    ))
                })?;
                ensure_selected_peer_session(
                    self.destination_tunnels,
                    self.ssu2_handle,
                    authority,
                    self.options.dial_timeout,
                    self.options.ssu2_qualification_profile,
                    self.options.ssu2_public_dial,
                    self.cancellation,
                )
                .await?;
                let bridge_header = BridgeHeader::ShortTransport {
                    message_id: inbound_outer_id,
                    expiration_seconds: wall_secs().saturating_add(60) as u32,
                };
                let submission = self
                    .coordinator
                    .submit_destination_via_outbound_tunnel(
                        inbound,
                        &delivery,
                        &inbound_bridge,
                        bridge_header,
                        outbound_slot,
                        &mut rng,
                    )
                    .map_err(|error| ServiceProductError::Provisioning(error.into()))?;
                match submission {
                    SubmitResult::Submitted { attempt_id, .. } => {
                        last_inbound_attempt = Some(attempt_id);
                        Some(attempt_id)
                    }
                    SubmitResult::Rejected { .. } => {
                        return Err(ServiceProductError::InboundBuildDeliveryRejected);
                    }
                }
            } else {
                None
            };
            // Wait for both installs.
            let install_deadline = tokio::time::Instant::now() + self.options.i2pd_accept_timeout;
            while need_inbound
                && !installed_inbound
                && tokio::time::Instant::now() < install_deadline
            {
                self.coordinator.advance_time(wall_ms());
                let Some(inbound_msg) = wait_for_startup_inbound(
                    self.options.poll_interval,
                    self.cancellation,
                    self.ssu2_handle.next_inbound(),
                )
                .await?
                else {
                    continue;
                };
                // The live inbound route goes through
                // the liveness seam.
                let routed = crate::tunnel_liveness::route_inbound_with_liveness(
                    self.coordinator,
                    self.liveness,
                    &inbound_msg,
                    wall_ms(),
                );
                queue_startup_inbound(
                    self.startup_inbound,
                    self.startup_inbound_bytes,
                    inbound_msg,
                )?;
                let Ok(routed) = routed else {
                    continue;
                };
                let matching_build_reply = matches!(
                    &routed.dispatcher,
                    RouterI2npOutcome::TunnelBuildReserved {
                        kind: RouterI2npKind::ShortTunnelBuild,
                        message_id,
                        peer,
                        ..
                    } if *message_id == inbound_reply_id
                        && Some(*peer) == inbound_reply_peer
                );
                if matching_build_reply
                    && routed.coordinator.iter().any(|outcome| {
                        matches!(
                            outcome,
                            BuildCoordinatorOutcome::InvalidReply {
                                attempt_id,
                                direction: BuildDirection::Inbound,
                                ..
                            } if Some(*attempt_id) == inbound_attempt_id
                        )
                    })
                {
                    return Err(ServiceProductError::InboundBuildInvalidReply);
                }
                for outcome in routed.coordinator {
                    if matches!(
                        &outcome,
                        BuildCoordinatorOutcome::DestinationBuildFailed {
                            destination_id,
                            direction: BuildDirection::Inbound,
                        } if *destination_id == runtime.destination_id
                    ) {
                        return Err(ServiceProductError::InboundBuildRejected);
                    }
                    if let BuildCoordinatorOutcome::DestinationEstablished {
                        attempt_id,
                        destination_id,
                        direction,
                        ..
                    } = outcome
                    {
                        if destination_id != runtime.destination_id {
                            return Err(ServiceProductError::Provisioning(
                                ProvisioningFailure::from(
                                    "established Destination material named a different group"
                                        .to_owned(),
                                ),
                            ));
                        }
                        if direction != BuildDirection::Inbound {
                            return Err(ServiceProductError::Provisioning(
                                ProvisioningFailure::from(
                                    "inbound startup received a non-inbound build result"
                                        .to_owned(),
                                ),
                            ));
                        }
                        let binding = register_destination_material(
                            self.manager,
                            self.coordinator,
                            destination_id,
                            attempt_id,
                            direction,
                            wall_secs(),
                        )?;
                        tracing::info!(
                            build_attempt_id = attempt_id.get(),
                            direction = ?direction,
                            transition = "install_committed",
                            "destination build attempt"
                        );
                        local_receive_tunnel = binding.local_receive_tunnel;
                        installed_inbound = true;
                    }
                }
            }
            if !installed_inbound {
                self.coordinator.advance_time(wall_ms());
                let counters = self.coordinator.counters();
                let attempt_observation = last_inbound_attempt
                    .and_then(|attempt_id| self.coordinator.inbound_build_observation(attempt_id))
                    .unwrap_or_default();
                tracing::warn!(
                    build_attempt_id = last_inbound_attempt.map_or(0, |id| id.get()),
                    direction = ?BuildDirection::Inbound,
                    originator_write_disposition = ?last_inbound_attempt
                        .and_then(|attempt_id| self.coordinator.emission_disposition(attempt_id))
                        .unwrap_or(BuildEmissionDisposition::NotEmitted),
                    inbound_routed = counters.inbound_routed,
                    inbound_orphans = counters.inbound_orphans,
                    inbound_orphans_peer_match = counters.inbound_orphans_peer_match,
                    inbound_orphans_message_match = counters.inbound_orphans_message_match,
                    inbound_orphans_peer_id_plus_one = counters.inbound_orphans_peer_id_plus_one,
                    inbound_orphans_peer_id_minus_one = counters.inbound_orphans_peer_id_minus_one,
                    inbound_orphans_peer_id_other = counters.inbound_orphans_peer_id_other,
                    inbound_orphans_retired_id_match =
                        counters.inbound_orphans_retired_id_match,
                    inbound_gateway_messages = counters.inbound_gateway_messages,
                    inbound_gateway_peer_match = counters.inbound_gateway_peer_match,
                    inbound_gateway_route_match = counters.inbound_gateway_route_match,
                    authenticated_candidates = attempt_observation.authenticated_candidates,
                    candidate_peer_matches = attempt_observation.peer_matches,
                    candidate_message_id_matches = attempt_observation.message_id_matches,
                    candidate_peer_match_id_plus_one = attempt_observation.peer_match_id_plus_one,
                    candidate_peer_match_id_minus_one = attempt_observation.peer_match_id_minus_one,
                    candidate_peer_match_id_other = attempt_observation.peer_match_id_other,
                    pending_builds = counters.pending,
                    transition = "inbound_build_wait_expired",
                    "destination inbound build attempt"
                );
                let disposition = last_inbound_attempt
                    .and_then(|attempt_id| self.coordinator.emission_disposition(attempt_id))
                    .unwrap_or(BuildEmissionDisposition::NotEmitted);
                if inbound_attempts < 2
                    && should_retry_inbound_build(disposition, self.cancellation)
                {
                    if let Some(previous) = last_inbound_attempt {
                        self.coordinator.cancel(previous);
                    }
                    tracing::info!(
                        build_attempt_id = last_inbound_attempt.map_or(0, |id| id.get()),
                        originator_write_disposition = ?disposition,
                        retry_attempt = inbound_attempts + 1,
                        transition = "inbound_retry",
                        "destination inbound build attempt unanswered after emission",
                    );
                    continue;
                }
                return Err(ServiceProductError::InboundBuildMissing);
            }
        }
        // The local endpoint receive id is distinct from the pool's
        // creator id. Use the id retained from EstablishedTunnel rather
        // than relying on the allocator's current position layout.
        if need_inbound {
            let local_receive = local_receive_tunnel.ok_or_else(|| {
                ServiceProductError::Provisioning(ProvisioningFailure::from(format!(
                    "{spec_id}: activated inbound tunnel has no local receive id"
                )))
            })?;
            let route = self
                .coordinator
                .registry()
                .inbound_gateway_route(local_receive)
                .ok_or(ServiceProductError::InboundBuildMissing)?;
            if Some(route.gateway_router) != inbound_gateway_hash {
                return Err(ServiceProductError::Provisioning(
                    ProvisioningFailure::from(format!(
                        "{spec_id}: installed inbound route differs from selected group path"
                    )),
                ));
            }
            inbound_receive_ids.push(local_receive.get());
        }
        Ok(())
    }

    fn gate_usable_leases(
        &mut self,
        runtime: &Arc<crate::service_tunnels::ServiceRuntime>,
        spec_id: &SpecId,
    ) -> Result<(Vec<InboundLeaseSource>, u64), ServiceProductError> {
        let now_secs = wall_secs();
        let (lease_sources, minimum_inbound) = self
            .manager
            .with_destination_runtime(runtime.destination_id, |destination| {
                (
                    destination.inbound_lease_sources(now_secs),
                    destination.config().minimum_usable_inbound(),
                )
            })
            .ok_or_else(|| {
                ServiceProductError::Provisioning(ProvisioningFailure::from(format!(
                    "{spec_id}: group runtime missing"
                )))
            })?;
        if lease_sources.len() < usize::from(minimum_inbound) {
            return Err(ServiceProductError::Provisioning(
                ProvisioningFailure::from(format!(
                    "{spec_id}: group pool is below its usable inbound minimum"
                )),
            ));
        }
        Ok((lease_sources, now_secs))
    }

    #[allow(clippy::too_many_lines)]
    async fn submit_pending_outbound(
        &mut self,
        runtime: &Arc<crate::service_tunnels::ServiceRuntime>,
        spec_id: &SpecId,
        pending_outbound: Vec<PendingOutboundBuild>,
        bootstrap_outbound_role_slot: Option<TunnelSlot>,
    ) -> Result<Vec<(TunnelSlot, DestinationOutboundRole)>, ServiceProductError> {
        let mut outbound_roles = Vec::with_capacity(pending_outbound.len());
        let delivery = self.ssu2_handle.delivery().clone();
        if !pending_outbound.is_empty()
            && !crate::service_lifecycle::wait_for_outbound_pool_start(self.cancellation).await
        {
            return Err(ServiceProductError::Provisioning(
                ProvisioningFailure::from(
                    "startup cancelled before outbound pool start".to_owned(),
                ),
            ));
        }
        for (outbound, bridge, outer_message_id, outbound_reply_peer) in pending_outbound {
            let mut rng = ChaCha8Rng::try_from_os_rng().map_err(|_| {
                ServiceProductError::Provisioning(ProvisioningFailure::from(
                    "operating-system randomness unavailable".to_owned(),
                ))
            })?;
            let bridge_header = BridgeHeader::ShortTransport {
                message_id: outer_message_id,
                expiration_seconds: wall_secs().saturating_add(60) as u32,
            };
            let submission = if let Some(outbound_slot) = bootstrap_outbound_role_slot {
                self.coordinator.submit_destination_via_outbound_tunnel(
                    outbound,
                    &delivery,
                    &bridge,
                    bridge_header,
                    outbound_slot,
                    &mut rng,
                )
            } else {
                self.coordinator.submit_destination(
                    outbound,
                    &delivery,
                    &bridge,
                    bridge_header,
                    &mut rng,
                )
            }
            .map_err(|error| ServiceProductError::Provisioning(error.into()))?;
            let outbound_attempt_id = match submission {
                SubmitResult::Submitted { attempt_id, .. } => attempt_id,
                SubmitResult::Rejected { .. } => {
                    return Err(ServiceProductError::OutboundBuildDeliveryRejected);
                }
            };
            let install_deadline = tokio::time::Instant::now() + self.options.i2pd_accept_timeout;
            let mut binding = None;
            while binding.is_none() && tokio::time::Instant::now() < install_deadline {
                let Some(inbound_msg) = wait_for_startup_inbound(
                    self.options.poll_interval,
                    self.cancellation,
                    self.ssu2_handle.next_inbound(),
                )
                .await?
                else {
                    continue;
                };
                // The live inbound route goes through the
                // liveness seam.
                let routed = crate::tunnel_liveness::route_inbound_with_liveness(
                    self.coordinator,
                    self.liveness,
                    &inbound_msg,
                    wall_ms(),
                );
                queue_startup_inbound(
                    self.startup_inbound,
                    self.startup_inbound_bytes,
                    inbound_msg,
                )?;
                let Ok(routed) = routed else {
                    continue;
                };
                let matching_build_reply = matches!(
                    &routed.dispatcher,
                    RouterI2npOutcome::Unsupported {
                        type_byte: 19,
                        peer,
                        ..
                    } if Some(*peer) == outbound_reply_peer
                );
                if matching_build_reply
                    && routed.coordinator.iter().any(|outcome| {
                        matches!(
                            outcome,
                            BuildCoordinatorOutcome::InvalidReply {
                                attempt_id,
                                direction: BuildDirection::Outbound,
                                ..
                            } if *attempt_id == outbound_attempt_id
                        )
                    })
                {
                    return Err(ServiceProductError::OutboundBuildInvalidReply);
                }
                for outcome in routed.coordinator {
                    if matches!(
                        &outcome,
                        BuildCoordinatorOutcome::DestinationBuildFailed {
                            destination_id,
                            direction: BuildDirection::Outbound,
                        } if *destination_id == runtime.destination_id
                    ) {
                        return Err(ServiceProductError::OutboundBuildRejected);
                    }
                    let BuildCoordinatorOutcome::DestinationEstablished {
                        attempt_id,
                        destination_id,
                        direction,
                        ..
                    } = outcome
                    else {
                        continue;
                    };
                    if destination_id != runtime.destination_id
                        || direction != BuildDirection::Outbound
                    {
                        return Err(ServiceProductError::Provisioning(
                            ProvisioningFailure::from(
                                "outbound-first startup received a mismatched build result"
                                    .to_owned(),
                            ),
                        ));
                    }
                    binding = Some(register_destination_material(
                        self.manager,
                        self.coordinator,
                        destination_id,
                        attempt_id,
                        direction,
                        wall_secs(),
                    )?);
                    tracing::info!(
                        build_attempt_id = attempt_id.get(),
                        direction = ?direction,
                        transition = "install_committed",
                        "destination build attempt"
                    );
                }
            }
            let binding = binding.ok_or(ServiceProductError::OutboundBuildMissing)?;
            let gateway_role = self
                .coordinator
                .registry_mut()
                .remove_outbound(binding.role_slot)
                .ok_or_else(|| {
                    ServiceProductError::Provisioning(ProvisioningFailure::from(format!(
                        "{spec_id}: outbound role missing"
                    )))
                })?;
            outbound_roles.push((
                binding.pool_slot,
                i2pr_client::DestinationOutboundRole::from_role(
                    gateway_role,
                    binding.expires_at_ms,
                ),
            ));
        }
        Ok(outbound_roles)
    }

    #[allow(clippy::too_many_lines)]
    async fn publish_destination_lease_set(
        &mut self,
        runtime: &Arc<crate::service_tunnels::ServiceRuntime>,
        spec_id: &SpecId,
        publication: DestinationLeasePublication,
    ) -> Result<(), ServiceProductError> {
        let DestinationLeasePublication {
            now_secs,
            lease_sources,
            outbound_roles,
            inbound_receive_ids,
        } = publication;
        let inbound_expires_at_ms = lease_sources
            .iter()
            .map(i2pr_client::InboundLeaseSource::tunnel_expires_seconds)
            .max()
            .unwrap_or(now_secs)
            .saturating_mul(1000);
        let now_ms = wall_ms();
        // Build the service Destination's real Standard LS2 from
        // real inbound lease metadata (never fabric leases).
        let (service_identity, service_destination_id) = self
            .manager
            .with_destination_bridge(runtime.destination_id, |bridge| {
                (bridge.identity(), bridge.identity_id())
            })
            .ok_or_else(|| {
                ServiceProductError::Provisioning(ProvisioningFailure::from(format!(
                    "{spec_id}: bridge missing"
                )))
            })?;
        let published_secs = u32::try_from(now_secs).unwrap_or(u32::MAX);
        let lease_set2 = build_signed_lease_set2(&service_identity, &lease_sources, published_secs)
            .map_err(|error| ServiceProductError::Provisioning(error.into()))?;
        let validated = i2pr_netdb::ValidatedLeaseSet2::from_lease_set2(
            lease_set2.clone(),
            Some(service_identity.id().as_netdb_key()),
            i2pr_netdb::LeaseSet2ValidationContext::new(published_secs),
        )
        .map_err(|error| {
            ServiceProductError::Provisioning(ProvisioningFailure::LeaseSetValidation(error))
        })?;
        let outbound_expires_at_ms = outbound_roles
            .iter()
            .map(|(_, role)| role.expires_at_ms())
            .max()
            .unwrap_or(now_ms);
        let material = crate::sam::streams::RouterDestinationNetworkState::new_with_outbound_roles(
            service_destination_id,
            DestinationRouting::new(DestinationRoutingConfig::balanced()),
            EciesSessionManager::new(EciesSessionConfig::balanced()),
            outbound_roles,
            lease_set2,
            validated,
            inbound_receive_ids.clone(),
            outbound_expires_at_ms,
            inbound_expires_at_ms,
        );
        self.manager
            .install_service_router_material_with_inbound_owners(
                service_destination_id,
                material,
                Arc::clone(runtime),
                &inbound_receive_ids,
                now_ms,
            )
            .map_err(|error| ServiceProductError::Provisioning(error.into()))?;
        // The bridge material and each live receive owner are now one
        // manager-visible generation. Destination-hash ownership is
        // registered below before the provisioning callback returns.
        let inbound_owner_count = inbound_receive_ids
            .iter()
            .filter(|receive_id| self.manager.inbound_tunnel_owner(**receive_id).is_some())
            .count();
        tracing::info!(
            inbound_receive_count = inbound_receive_ids.len(),
            inbound_owner_count,
            "destination inbound owners installed"
        );
        let destination_hash_bytes = *service_identity.id().as_hash().as_bytes();
        self.manager
            .register_inbound_destination_owner(destination_hash_bytes, Arc::clone(runtime))
            .await
            .map_err(|error| ServiceProductError::Provisioning(error.into()))?;
        Ok(())
    }

    /// Publishes server LeaseSets and resolves client targets.
    ///
    /// A missing or invalid client target fails only that service when the
    /// profile requires remote lookup. Encrypted-service targets are contained
    /// on the per-service status surface and do not fail the pass.
    pub(super) async fn resolve_and_publish_services(
        &mut self,
        runtimes: &[Arc<crate::service_tunnels::ServiceRuntime>],
    ) -> Result<(), ServiceProductError> {
        // Per-service remote target lookup (client profiles) + server
        // LS2 publication. Resolved after ALL services hold real
        // material so multi-service targets coexist. Failures here
        // fail the provisioning pass atomically (caller tears down).
        //
        // Server profiles publish their real local
        // LS2 unconditionally so independent routers can initiate
        // toward them through ordinary LeaseSet lookup (Direction B).
        // A server spec carries no configured destination reference
        // (`spec_reference_for_service` returns `None`), so gating
        // publication on that lookup would skip every real server.
        let mut published_destinations = std::collections::HashSet::new();
        for runtime in runtimes {
            let spec_id = parsed_spec_id(&runtime.spec_id)?;
            if self.manager.spec_is_server(spec_id.as_ref()) {
                if !published_destinations.insert(runtime.destination_id) {
                    continue;
                }
                publish_service_ls2_for_service(
                    self.manager,
                    self.coordinator,
                    self.destination_tunnels,
                    self.ssu2_handle,
                    runtime.destination_id,
                    self.options,
                    self.cancellation,
                )
                .await
                .map_err(|error| {
                    ServiceProductError::Provisioning(ProvisioningFailure::ServicePublication {
                        spec_id: spec_id.to_string(),
                        detail: format!("{error:?}"),
                    })
                })?;
                continue;
            }
            // Look up the spec's configured destination reference from
            // the manager's committed specs.
            let Some(reference) = self.manager.spec_reference_for_service(spec_id.as_ref()) else {
                continue;
            };
            // Gate 1 in force: `ServiceTunnelSpec::validate` has
            // already rejected an encrypted-service address on a spec that is
            // not a `delay_open` client, so by the time this loop runs the
            // `EncryptedService` projection can only belong to a spec whose
            // remote peer fails independently of the product. That is what
            // makes `record_and_continue` below the safe spelling: it is not
            // a failure being tolerated, it is the only permitted failure
            // mode being tolerated.
            let target = match self.manager.project_remote_target(&reference) {
                RemoteTargetProjection::LocalCoOwned => {
                    // Local co-owned hash -> stay local, do not enter the
                    // remote path.
                    continue;
                }
                RemoteTargetProjection::Remote(destination_hash) => destination_hash,
                RemoteTargetProjection::EncryptedService(address) => {
                    // Never propagates. Every failure mode is recorded on the
                    // manager's per-service status surface and the loop moves
                    // to the next service.
                    provision_encrypted_service_target(
                        self.manager,
                        self.coordinator,
                        self.destination_tunnels,
                        self.ssu2_handle,
                        runtime.destination_id,
                        spec_id.as_ref(),
                        address,
                        self.options,
                    )
                    .await;
                    continue;
                }
            };
            resolve_remote_destination_for_service(
                self.manager,
                self.coordinator,
                self.destination_tunnels,
                self.ssu2_handle,
                runtime.destination_id,
                target,
                self.options,
            )
            .await?;
        }
        Ok(())
    }
}

/// The replenishment submit cap is the tighter of the group's remaining
/// concurrency and the coordinator's global pending room.
pub(super) fn destination_replenishment_plan(
    inbound_deficit: usize,
    outbound_deficit: usize,
    concurrency: usize,
    destination_pending: usize,
    global_pending: usize,
) -> DestinationReplenishmentPlan {
    let group_available = concurrency.saturating_sub(destination_pending);
    let global_available =
        crate::exploratory_build::MAX_PENDING_BUILDS.saturating_sub(global_pending);
    DestinationReplenishmentPlan {
        inbound_deficit,
        outbound_deficit,
        submit_limit: group_available.min(global_available),
    }
}

#[cfg(test)]
mod replenishment_plan_tests {
    use super::destination_replenishment_plan;

    #[test]
    fn the_submit_cap_is_the_tighter_of_group_and_global_room() {
        let plan = destination_replenishment_plan(3, 2, 4, 1, 14);
        assert_eq!(plan.inbound_deficit, 3);
        assert_eq!(plan.outbound_deficit, 2);
        assert_eq!(plan.submit_limit, 2);
        assert_eq!(
            destination_replenishment_plan(1, 1, 8, 0, 0).submit_limit,
            8
        );
        assert_eq!(
            destination_replenishment_plan(1, 1, 4, 0, 16).submit_limit,
            0
        );
    }
}
