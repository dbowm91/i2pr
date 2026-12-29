//! Destination-group product versus router-only SSU2 owner.
//!
//! The group product exists only when a destination group can exist at
//! all. A router that runs only SSU2 keeps the bound handle and never
//! starts a second transport.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use i2pr_netdb::RouterInfoStoreConfig;
use i2pr_runtime::{CancellationToken, ChildScope};

use crate::addressbook::AddressBookManager;
use crate::bootstrap::Bootstrap;
use crate::config::{ServiceTunnelsConfig, Ssu2Config};
use crate::i2pcontrol_inspection::InspectionHandles;
use crate::netdb_participation::{NetDbDiscoverySpine, PeerParticipationHandle};
use crate::relay_session_peer::RelaySessionPeerHandle;
use crate::router_i2np::Ssu2DaemonHandle;
use crate::service_lifecycle::ServiceLifecycleController;
use crate::service_tunnels::ServiceTunnelManager;
use crate::ssu2_supervision::NormalSsu2Owner;

/// Values the SSU2 service already owns when it chooses the owner.
pub(crate) struct Ssu2OwnerInputs<'a> {
    pub has_enabled_groups: bool,
    pub handle: Ssu2DaemonHandle,
    pub bootstrap: &'a Option<Arc<Mutex<Bootstrap>>>,
    pub exploratory_builds: bool,
    pub exploration_enabled: bool,
    pub peer_profiles: &'a PeerParticipationHandle,
    pub relay_sessions: &'a Option<RelaySessionPeerHandle>,
    pub data_dir: &'a PathBuf,
    pub bundle: &'a Arc<i2pr_crypto::RouterIdentityBundle>,
    pub service_tunnels: &'a ServiceTunnelsConfig,
    pub ssu2_config: &'a Ssu2Config,
    pub addressbook: &'a Arc<AddressBookManager>,
    pub shared_service_manager: &'a Option<Arc<ServiceTunnelManager>>,
    pub live_bootstrap: &'a Option<Arc<Mutex<Bootstrap>>>,
    pub reconcile_period_ms: u64,
    pub discovery: &'a Option<Arc<NetDbDiscoverySpine>>,
    pub children: &'a ChildScope,
    pub token: &'a CancellationToken,
    pub router_info_store_config: RouterInfoStoreConfig,
    pub group_lifecycle: &'a ServiceLifecycleController,
    pub inspection: &'a Arc<InspectionHandles>,
    pub trial_local_destination: Option<String>,
    pub stream_probe_target: Option<crate::stream_probe::StreamProbeTarget>,
    pub local_router_hash: i2pr_proto::Hash,
}

/// Builds the destination-group product, or keeps the bound router handle.
///
/// Failure paths shut the bound handle down before returning when the
/// product cannot be seeded. A product that fails after it has taken the
/// handle reports that failure without a second shutdown.
pub(crate) async fn build_normal_ssu2_owner(
    inputs: Ssu2OwnerInputs<'_>,
) -> Result<NormalSsu2Owner, i2pr_runtime::ServiceResult> {
    let Ssu2OwnerInputs {
        has_enabled_groups,
        handle,
        bootstrap,
        exploratory_builds,
        exploration_enabled,
        peer_profiles,
        relay_sessions,
        data_dir,
        bundle,
        service_tunnels,
        ssu2_config,
        addressbook,
        shared_service_manager,
        live_bootstrap,
        reconcile_period_ms,
        discovery,
        children,
        token,
        router_info_store_config,
        group_lifecycle,
        inspection,
        trial_local_destination,
        stream_probe_target,
        local_router_hash,
    } = inputs;
    if stream_probe_target.is_some() && trial_local_destination.is_none() {
        tracing::warn!(
            "stream probe destination ignored because no trial local destination is configured"
        );
    }

    let owner = if has_enabled_groups {
        let Some(bootstrap) = bootstrap.as_ref() else {
            handle.shutdown();
            let detail = i2pr_core::HealthDetail::new(
                "validated bootstrap store unavailable for Destination groups",
            )
            .ok();
            return Err(i2pr_runtime::ServiceResult::Failed(
                i2pr_core::ServiceFailure::new(
                    i2pr_core::ServiceFailureCategory::InvalidState,
                    detail,
                ),
            ));
        };
        // The destination coordinator's store is
        // the **authority** the router's floodfill selection
        // reads, so it is seeded with the router's floodfill
        // advertisers and not with the group provider's
        // hash-ordered prefix.
        let router_infos = match bootstrap.lock() {
            Ok(bootstrap) => bootstrap.floodfill_advertiser_snapshot(),
            Err(_) => {
                handle.shutdown();
                let detail = i2pr_core::HealthDetail::new(
                    "validated bootstrap store unavailable for Destination groups",
                )
                .ok();
                return Err(i2pr_runtime::ServiceResult::Failed(
                    i2pr_core::ServiceFailure::new(
                        i2pr_core::ServiceFailureCategory::InvalidState,
                        detail,
                    ),
                ));
            }
        };
        let Some(ssu2_bind) = handle.local_v4().or_else(|| handle.local_v6()) else {
            handle.shutdown();
            let detail = i2pr_core::HealthDetail::new(
                "Destination groups require a bound SSU2 endpoint permitted by the selected qualification profile",
            )
            .ok();
            return Err(i2pr_runtime::ServiceResult::Failed(
                i2pr_core::ServiceFailure::new(
                    i2pr_core::ServiceFailureCategory::InvalidState,
                    detail,
                ),
            ));
        };
        // Build the exploratory build driver when
        // the operator has enabled the `[exploratory]`
        // posture. The driver's peer selection and its
        // peer-material resolver both read the daemon's own
        // peer-profile store, so they can never disagree
        // about which peer exists.
        let exploratory_driver = if exploratory_builds {
            let profiles = peer_profiles.clone();
            let resolver = std::sync::Arc::new(
                crate::exploratory_driver::ProfileStorePeerResolver::new(profiles.clone()),
            );
            Some(
                crate::exploratory_driver::ExploratoryDriver::with_relay_sessions(
                    true,
                    profiles,
                    resolver,
                    relay_sessions.clone(),
                ),
            )
        } else {
            None
        };
        let spec = crate::service_product::ServiceProductSpec {
            data_dir: data_dir.clone(),
            ssu2_bind,
            router_bundle: Arc::clone(bundle),
            service_tunnels: Arc::new(service_tunnels.tunnels.clone()),
            aliases: Arc::new(service_tunnels.aliases.clone()),
            aggregate_connection_ceiling: service_tunnels.limits.max_active_connections_aggregate,
            per_service_connection_ceiling: service_tunnels
                .limits
                .max_active_connections_per_service,
            reference: None,
            extra_bootstrap_peers: Vec::new(),
            options: crate::service_product::ServiceProductOptions {
                ssu2_qualification_profile: ssu2_config.qualification_profile,
                ssu2_public_dial: ssu2_config.public_dial,
                // The router's relay-tag request
                // is an explicit opt-in and it is off by
                // default.
                introducer_request: ssu2_config.introducer_request,
                ..Default::default()
            },
            addressbook: addressbook.shared(),
            // The one shared manager, also held
            // by the I2PControl control state.
            shared_manager: shared_service_manager.clone(),
            // The exploratory build driver, when
            // the operator has enabled the `[exploratory]`
            // posture. The driver selects its peers through
            // the daemon's own peer-profile store and
            // records its observations back into it, so the
            // store is no longer empty in a live router and
            // the liveness scheduler finally has
            // a population to watch.
            exploratory_driver,
            // The live bootstrap handle and the
            // live peer-profile handle the reconcile needs.
            // The bootstrap handle lets the reconcile
            // snapshot the router's real peer population;
            // the profile handle lets it learn that
            // population into the store the driver
            // selects from. The cadence is the **existing**
            // NetDB participation maintenance period, so
            // there is one source of truth and no second
            // configuration knob.
            bootstrap: live_bootstrap.clone(),
            peer_profiles: Some(peer_profiles.clone()),
            reconcile_period_ms,
            // The live NetDB discovery spine. The
            // product's tick delivers the request the NetDB
            // participation owner composes, and the two
            // owners share one routing table.
            discovery: discovery.clone(),
        };
        match crate::service_product::ServiceProduct::start_over_existing_daemon(
            spec,
            handle,
            children.clone(),
            token.clone(),
            router_infos,
            router_info_store_config,
            group_lifecycle.clone(),
        )
        .await
        {
            Ok(product) => {
                // Publish the live peer-eligibility
                // receipt owner so the running router's
                // peer-eligibility decisions are observable
                // through the inspection plane. The owner
                // carries counts and stable reason labels
                // only.
                inspection.publish_version_eligibility(product.version_eligibility());
                // Publish the live tunnel-liveness
                // counter cell so the running router's
                // liveness posture is observable through the
                // inspection plane. The cell carries counts
                // only: no peer, tunnel or payload.
                // Publish the live
                // exploratory-build driver counters so the
                // running router's exploratory posture is
                // observable through the inspection plane.
                // The counters carry counts and stable
                // reason labels only.
                inspection.publish_exploratory_driver_counters(
                    product.exploratory_driver_counters_cell(),
                );
                inspection.publish_liveness_counters(product.liveness_counters_cell());
                // Publish the live peer-knowledge
                // reconcile counters so the running router's
                // peer-knowledge posture is observable through
                // the inspection plane. The counters carry
                // counts and stable reason labels only.
                inspection.publish_peer_reconcile_counters(product.peer_reconcile_counters_cell());
                // Publish the live relay-tag
                // request counters so the running router's
                // introducer-acquisition posture is
                // observable through the inspection plane.
                // The counters carry counts only.
                inspection.publish_introducer_request_counters(
                    product.introducer_request_counters_cell(),
                );
                NormalSsu2Owner::Groups(Box::new(product))
            }
            Err(error) => {
                let detail = i2pr_core::HealthDetail::new(format!(
                    "Destination-group product failed before readiness: {error}"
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
        let trial = trial_local_destination.and_then(|service_id| {
            match crate::trial_destination::TrialDestinationRunner::new(
                crate::trial_destination::TrialDestinationSpec {
                    service_id,
                    data_dir: data_dir.clone(),
                    bootstrap: live_bootstrap.clone(),
                    discovery: discovery.clone(),
                    peer_profiles: Some(peer_profiles.clone()),
                    reconcile_period_ms,
                    exploratory_builds,
                    local_router_hash,
                    router_info_store_config,
                    cancellation: token.clone(),
                    stream_probe_target,
                    addressbook: addressbook.shared(),
                    addressbook_manager: Arc::clone(addressbook),
                    indexer_subscriptions: addressbook.startup_subscriptions(),
                    gateway_boundary: std::sync::Arc::new(
                        crate::gateway_boundary::GatewayBoundaryCounters::new(),
                    ),
                    return_path: std::sync::Arc::new(
                        crate::return_path_boundary::ReturnPathBoundaryCounters::new(),
                    ),
                },
            ) {
                Ok(runner) => Some(std::sync::Arc::new(tokio::sync::Mutex::new(runner))),
                Err(error) => {
                    tracing::warn!(
                        reason = %error,
                        "trial destination lane refused to start"
                    );
                    None
                }
            }
        });
        let exploratory = exploration_enabled.then(|| {
            let profiles = peer_profiles.clone();
            let resolver = std::sync::Arc::new(
                crate::exploratory_driver::ProfileStorePeerResolver::new(profiles.clone()),
            );
            crate::ssu2_supervision::RouterExploratory::new(
                profiles,
                resolver,
                relay_sessions.clone(),
                local_router_hash,
                discovery.clone(),
                live_bootstrap.clone(),
                token.clone(),
            )
        });
        NormalSsu2Owner::Router(crate::ssu2_supervision::RouterOnlyOwner {
            handle,
            trial,
            exploratory,
            children: children.clone(),
        })
    };
    Ok(owner)
}
