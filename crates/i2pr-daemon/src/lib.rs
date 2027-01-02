//! Non-networked CLI shell and future daemon composition root.
//!
//! This crate validates configuration and exposes the explicit local identity
//! lifecycle boundary. It does not open listeners, download reseed data, or
//! claim support for any I2P transport or application protocol.

#![forbid(unsafe_code)]

pub mod addressbook;
mod addressbook_fetch;
pub mod advertisement;
pub mod app_gateway;
pub mod app_manager_bridge;
pub mod app_runtime;
#[cfg(test)]
mod app_runtime_qualification;
mod bandwidth_eligibility;
pub mod bootstrap;
pub mod cli;
mod clock_health;
pub mod config;
pub mod console;
pub mod control_sources;
pub mod destination_peers;
pub mod destination_streaming;
pub mod destination_tunnels;
pub mod encrypted_service_resolver;
pub mod encrypted_target_credential;
pub mod error;
pub mod exploratory_build;
pub mod exploratory_driver;
pub mod floodfill;
mod gateway_boundary;
pub mod health;
pub mod i2cp;
pub mod i2pcontrol;
pub mod i2pcontrol_dispatch;
pub mod i2pcontrol_inspection;
pub mod i2pcontrol_tunnels;
pub mod inbound_dispatch;
mod indexer_page;
pub mod integration_snapshot;
pub mod introducer_request;
pub mod netdb_participation;
pub mod netdb_seam;
pub mod netdb_tunnels;
mod news;
pub mod ntcp2_activation;
mod ntcp2_committed;
mod ntcp2_inbound_log;
mod ntcp2_initiator;
pub mod outbound_lookup;
pub mod outbound_secret;
pub mod outproxy_options;
pub mod outproxy_route;
pub mod peer_pool;
pub mod peer_pool_task;
pub mod peer_reconcile;
pub mod peer_test;
pub mod peer_test_runtime;
pub mod peer_test_three_party;
pub mod relay_establishment;
pub mod relay_establishment_task;
pub mod relay_requester;
pub mod relay_session_peer;
pub mod relay_target;
mod return_path_boundary;
pub mod router_i2np;
pub mod router_info_publication;
pub mod router_info_publication_task;
pub mod sam;
pub mod self_publication;
pub mod service_delivery;
pub mod service_els2;
pub mod service_generation;
mod service_lifecycle;
pub mod service_product;
pub mod service_tunnels;
pub mod service_tunnels_http;
pub mod service_tunnels_http_bidir;
pub mod service_tunnels_http_server;
pub mod service_tunnels_irc_client;
pub mod service_tunnels_irc_server;
pub mod service_tunnels_socks5;
pub mod service_tunnels_socks_irc;
pub mod service_tunnels_streamr;
pub mod service_tunnels_tls;
pub mod ssu2_admission;
mod ssu2_bind;
mod ssu2_enabled_setup;
pub mod ssu2_introducer;
mod ssu2_owner_setup;
mod ssu2_pump;
pub mod ssu2_qualification_export;
pub mod ssu2_qualification_receipts;
pub mod ssu2_relay_drain;
mod ssu2_relay_roles;
mod ssu2_supervision;
mod ssu2_timers;
mod ssu2_transit_setup;
mod stream_probe;
pub mod transit_compose;
pub mod transit_composition;
pub mod transit_local;
pub mod transit_owner;
pub mod transit_participation;
pub mod transit_volume;
mod trial_destination;
pub mod tunnel_liveness;
pub mod version_eligibility;

pub use error::DaemonError;
pub use i2cp::{I2cpServiceError, I2cpServiceSnapshot, I2cpServiceState};
pub use i2pcontrol::{I2pControlServiceError, I2pControlServiceSnapshot, I2pControlServiceState};
pub use i2pcontrol_inspection::InspectionHandles;
pub use netdb_seam::{
    CompositionOutcome, ExploratoryPathStatus, LeaseSet2ResponseOutcome, NetDbSeam, NetDbSeamError,
};
pub use sam::{SamServiceError, SamServiceState, StreamingPools};

use cli::{
    AdvertisementCommand, AdvertisementVerifyArgs, CheckConfigArgs, Cli, Command, HealthArgs,
    IdentityCommand, ReseedAnchorsCommand, ReseedAnchorsVerifyArgs, RunArgs,
};
use config::Config;
use i2pr_crypto::{OsRng, RouterIdentityBundle};
use i2pr_netdb::{
    BucketSetConfig, ExplorationBudget, ExplorationPolicy, LocalRouterInfoBuilder,
    ProfileStoreConfig, RouterHash, RouterInfoStore, RouterInfoStoreConfig, ValidationContext,
};
use i2pr_netdb_persist::{ReseedIngestLimits, ReseedIngestor};
use i2pr_proto::Date;
use i2pr_runtime::{ServiceClassification, ServiceName, ServiceSpec};
use i2pr_storage::IdentityStore;
use rand_core::TryRngCore;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Bounded startup deadline installed on every supervised daemon service.
///
/// The supervisor treats a startup or readiness timeout as fatal for the
/// whole graph, so every service this composition root registers must
/// report readiness inside this deadline. The value is reported verbatim in
/// the startup diagnostic.
const SERVICE_STARTUP_DEADLINE: Duration = Duration::from_secs(30);

/// Bounded deadline for the initial readiness signal of one service attempt.
const SERVICE_READINESS_DEADLINE: Duration = Duration::from_secs(30);

/// Bounded graceful stop period for one supervised service.
const SERVICE_SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

fn revalidate_ntcp2_peer_snapshot(
    candidates: Vec<i2pr_netdb::ValidatedRouterInfo>,
    now_ms: u64,
) -> Vec<i2pr_netdb::ValidatedRouterInfo> {
    candidates
        .into_iter()
        .filter_map(|candidate| {
            i2pr_netdb::ValidatedRouterInfo::from_router_info(
                candidate.router_info().clone(),
                Some(candidate.key()),
                ValidationContext::new(Date::from_millis(now_ms)),
            )
            .ok()
        })
        .collect()
}

/// Resolves the outbound NTCP2 dial candidates for one wake.
///
/// An explicit request names one peer, so that single validated record is
/// looked up in the bootstrap store. The capped group-provider snapshot
/// exposes only the lowest router hashes, and a lease gateway outside that
/// prefix must still be dialable. The periodic wake keeps the capped
/// snapshot unchanged.
fn resolve_outbound_dial_candidates(
    bootstrap: Option<&Arc<Mutex<bootstrap::Bootstrap>>>,
    requested_peer: Option<i2pr_transport::PeerId>,
) -> Vec<i2pr_netdb::ValidatedRouterInfo> {
    let Some(bootstrap) = bootstrap else {
        return Vec::new();
    };
    let Ok(owner) = bootstrap.lock() else {
        return Vec::new();
    };
    match requested_peer {
        Some(peer) => {
            let key = i2pr_netdb::RouterHash::from_bytes(*peer.hash().as_bytes());
            owner.store().get(&key).cloned().into_iter().collect()
        }
        None => owner.validated_router_info_snapshot(),
    }
}

fn spawn_controlled_request_driven_lookup(
    children: &i2pr_runtime::ChildScope,
    bootstrap: Option<Arc<Mutex<bootstrap::Bootstrap>>>,
    mut committed_router_info: tokio::sync::watch::Receiver<i2pr_runtime::Ssu2CommittedRouterInfo>,
    delivery: crate::router_i2np::RouterDeliveryService,
    registry: crate::router_i2np::Ntcp2RouterDeliveryRegistry,
    maximum_pending: usize,
) {
    if children
        .spawn(move |cancellation| async move {
        tracing::info!("controlled request-driven NTCP2 lookup worker started");
        let Some(bootstrap) = bootstrap else {
            tracing::warn!("controlled request-driven NTCP2 lookup has no bootstrap owner");
            return Ok(());
        };
        let local_info_deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            committed_router_info.borrow_and_update();
            if ntcp2_committed::current_dual_bytes(&committed_router_info).is_some() {
                break;
            }
            if cancellation.is_cancelled() || tokio::time::Instant::now() >= local_info_deadline {
                tracing::warn!("controlled request-driven NTCP2 lookup has no published local RouterInfo");
                return Ok(());
            }
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => return Ok(()),
                _ = tokio::time::sleep_until(local_info_deadline) => return Ok(()),
                changed = committed_router_info.changed() => {
                    if changed.is_err() {
                        return Ok(());
                    }
                }
            }
        }
        // Let the controlled peer finish its stock-initiated StoreJob exchange
        // before this independent outbound-initiator phase. This delay is
        // confined to the opt-in qualification probe; it prevents simultaneous
        // duplicate-link races from making either role's evidence ambiguous.
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => return Ok(()),
            _ = tokio::time::sleep(Duration::from_secs(15)) => {}
        }
        let Some(local_router_info) = ntcp2_committed::current_dual_bytes(&committed_router_info) else { return Ok(()); };
        let local_info = i2pr_proto::RouterInfo::decode(
            local_router_info.as_ref(),
            i2pr_proto::MAX_COMMON_STRUCTURE_SIZE,
        );
        let local_hash = local_info
            .ok()
            .and_then(|info| i2pr_crypto::router_identity_hash(info.router_identity()).ok());
        let peer_deadline = tokio::time::Instant::now() + Duration::from_secs(120);
        let candidate = loop {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|duration| u64::try_from(duration.as_millis()).ok());
            let Some(now_ms) = now_ms else {
                tracing::warn!("controlled request-driven NTCP2 lookup has no wall clock");
                return Ok(());
            };
            let snapshot = bootstrap
                .lock()
                .ok()
                .map(|owner| owner.validated_router_info_snapshot())
                .unwrap_or_default();
            let snapshot_count = snapshot.len();
            let peers = revalidate_ntcp2_peer_snapshot(snapshot, now_ms);
            let validated_count = peers.len();
            if let Some(candidate) = peers.into_iter().find(|candidate| {
                local_hash.is_none_or(|hash| candidate.key().as_bytes() != hash.as_bytes())
            }) {
                break candidate;
            }
            if cancellation.is_cancelled() || tokio::time::Instant::now() >= peer_deadline {
                tracing::warn!(
                    snapshot_records = snapshot_count,
                    revalidated_records = validated_count,
                    local_hash_available = local_hash.is_some(),
                    "controlled request-driven NTCP2 lookup found no eligible peer"
                );
                return Ok(());
            }
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => return Ok(()),
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
        };
        let peer = i2pr_transport::PeerId::from_hash(i2pr_proto::Hash::from_bytes(
            *candidate.key().as_bytes(),
        ));
        let mut lookup_key = [0_u8; 32];
        if i2pr_crypto::OsRng.try_fill_bytes(&mut lookup_key).is_err() {
            tracing::warn!("controlled request-driven NTCP2 lookup randomness unavailable");
            return Ok(());
        }
        let lookup_key = i2pr_proto::Hash::from_bytes(lookup_key);
        let Some(now_ms) = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|duration| u64::try_from(duration.as_millis()).ok())
        else {
            tracing::warn!("controlled request-driven NTCP2 lookup has no wall clock");
            return Ok(());
        };
        let Some(local_router_info) = ntcp2_committed::current_dual_bytes(&committed_router_info) else { return Ok(()); };
        let Ok(message) = crate::router_i2np::build_initiator_database_lookup_probe(
            local_router_info.as_ref(),
            lookup_key,
            now_ms,
        ) else {
            tracing::warn!("controlled request-driven NTCP2 DatabaseLookup encoding failed");
            return Ok(());
        };
        let timeout = Duration::from_secs(10);
        if let Some(link_id) = registry.current_peer_link(peer) {
            let Some(now_ms) = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|duration| u64::try_from(duration.as_millis()).ok())
            else {
                tracing::warn!("controlled request-driven NTCP2 lookup has no wall clock");
                return Ok(());
            };
            if !registry.register_controlled_lookup(
                peer,
                link_id,
                lookup_key,
                now_ms,
                now_ms.saturating_add(120_000),
                maximum_pending,
            ) {
                tracing::warn!("controlled request-driven NTCP2 response correlation was not admitted");
                return Ok(());
            }
            let Ok(request) =
                crate::router_i2np::RouterDeliveryRequest::new(peer, message, timeout)
            else {
                registry.cancel_controlled_lookup(peer, link_id);
                return Ok(());
            };
            let (outcome, selected) = delivery.deliver_with_transport(request, &cancellation);
            if outcome == crate::router_i2np::RouterDeliveryOutcome::Accepted
                && selected == Some(crate::router_i2np::RouterDeliveryTransport::Ntcp2(link_id))
            {
                tracing::info!(
                    link_generation = link_id.value(),
                    "controlled request-driven DatabaseLookup submitted over authenticated NTCP2"
                );
            } else {
                registry.cancel_controlled_lookup(peer, link_id);
                tracing::warn!(
                    outcome = ?outcome,
                    "controlled request-driven DatabaseLookup did not use its current authenticated NTCP2 generation"
                );
            }
            return Ok(());
        }
        let Ok(first_request) =
            crate::router_i2np::RouterDeliveryRequest::new(peer, message.clone(), timeout)
        else {
            tracing::warn!("controlled request-driven NTCP2 DatabaseLookup request rejected");
            return Ok(());
        };
        let (first_outcome, _) = delivery.deliver_with_transport(first_request, &cancellation);
        if first_outcome != crate::router_i2np::RouterDeliveryOutcome::NoActiveSession {
            tracing::warn!(
                outcome = ?first_outcome,
                "controlled request-driven NTCP2 lookup did not begin with a route miss"
            );
            return Ok(());
        }
        tracing::info!(
            "controlled product DatabaseLookup requested a peer dial after route miss"
        );

        let dial_deadline = tokio::time::Instant::now() + Duration::from_secs(90);
                        let mut poll = tokio::time::interval(Duration::from_secs(1));
        poll.tick().await;
        let mut retries = 0_u8;
        let link_id = loop {
            if cancellation.is_cancelled() || tokio::time::Instant::now() >= dial_deadline {
                tracing::warn!("controlled request-driven NTCP2 peer dial did not complete");
                return Ok(());
            }
            if let Some(link_id) = registry.current_outbound_link(peer) {
                break link_id;
            }
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => return Ok(()),
                _ = poll.tick() => {
                    if retries < 20 {
                        retries += 1;
                        if registry.request_outbound_dial(peer) {
                            tracing::info!(
                                retry = retries,
                                "controlled request-driven NTCP2 peer dial request retried"
                            );
                        }
                    }
                }
            }
        };
        let expires_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|duration| u64::try_from(duration.as_millis()).ok())
            .unwrap_or(0)
            .saturating_add(120_000);
        let now_ms = expires_ms.saturating_sub(120_000);
        if !registry.register_controlled_lookup(
            peer,
            link_id,
            lookup_key,
            now_ms,
            expires_ms,
            maximum_pending,
        ) {
            tracing::warn!("controlled request-driven NTCP2 response correlation was not admitted");
            return Ok(());
        }
        let Ok(retry) =
            crate::router_i2np::RouterDeliveryRequest::new(peer, message, timeout)
        else {
            registry.cancel_controlled_lookup(peer, link_id);
            return Ok(());
        };
        let (outcome, selected) = delivery.deliver_with_transport(retry, &cancellation);
        if outcome == crate::router_i2np::RouterDeliveryOutcome::Accepted
            && selected == Some(crate::router_i2np::RouterDeliveryTransport::Ntcp2(link_id))
        {
            tracing::info!(
                link_generation = link_id.value(),
                "controlled request-driven DatabaseLookup submitted over authenticated NTCP2"
            );
        } else {
            registry.cancel_controlled_lookup(peer, link_id);
            tracing::warn!(
                outcome = ?outcome,
                "controlled request-driven DatabaseLookup retry did not use its authenticated NTCP2 generation"
            );
        }
        Ok(())
        })
        .is_err()
    {
        tracing::warn!("controlled request-driven NTCP2 lookup task could not be supervised");
    }
}

/// Bounded deadline for one loopback listener bind.
///
/// Applies to `bind` only. The serving phase runs until cancellation: a
/// timeout wrapped around the listener *lifetime* would abort a healthy
/// service instead of starting one.
const LISTENER_BIND_DEADLINE: Duration = Duration::from_secs(1);

/// What one supervised service is waiting for when it reports readiness.
///
/// This is the single source of truth for the readiness contract in the
/// composition root: it is installed as the service's bounded
/// [`ServiceSpec::description`] and quoted in the startup diagnostic when a
/// service fails to become ready. Readiness means **"this service is
/// running"** — never "some unrelated task finished" and never "we hope":
///
/// * a cancellation-scoped lifetime anchor is up the instant it is
///   scheduled, so it signals immediately;
/// * a listener-owning service signals only once its loopback socket is
///   actually bound, because an unbound listener is not a running service;
/// * a periodic worker signals once its cadence loop is established, not
///   once its first remote fetch happens to succeed.
fn readiness_expectation(service: &str) -> &'static str {
    match service {
        LIFECYCLE_SERVICE_NAME => "cancellation-scoped lifetime anchor running",
        NETDB_BOOTSTRAP_SERVICE_NAME => "long-lived NetDB observability owner running",
        SAM_SERVICE_NAME => "loopback SAM listener bound and accepting",
        I2CP_SERVICE_NAME => "loopback I2CP listener bound and accepting",
        I2PCONTROL_SERVICE_NAME => "loopback I2PControl listener bound and accepting",
        CONSOLE_SERVICE_NAME => "loopback router console listener bound and accepting",
        ADDRESSBOOK_REFRESH_SERVICE_NAME => "address-book refresh cadence loop running",
        SIGNED_NEWS_REFRESH_SERVICE_NAME => "signed-news refresh cadence loop running",
        NETDB_PARTICIPATION_SERVICE_NAME => "NetDB participation owner running",
        NTCP2_SERVICE_NAME => "NTCP2 owner prepared (bound listener or initiator-only runtime)",
        SSU2_SERVICE_NAME => "authenticated router I2NP owner running",
        APP_RUNTIME_SERVICE_NAME => {
            "i2pr-appd manager child spawned and manager handshake completed"
        }
        _ => "supervised service running",
    }
}

/// Builds a service spec carrying this composition root's bounded deadlines
/// and its readiness expectation.
fn service_spec<F, Fut>(
    service: &'static str,
    classification: ServiceClassification,
    factory: F,
) -> ServiceSpec
where
    F: Fn(i2pr_runtime::ServiceContext) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = i2pr_runtime::ServiceResult> + Send + 'static,
{
    ServiceSpec::new(
        ServiceName::new(service).expect("static service name is valid"),
        classification,
        factory,
    )
    .timeouts(
        SERVICE_STARTUP_DEADLINE,
        SERVICE_READINESS_DEADLINE,
        SERVICE_SHUTDOWN_GRACE,
    )
    .description(readiness_expectation(service))
}

/// Reports that one service is running, or fails the service loudly.
///
/// A service that cannot publish its own readiness must name itself in the
/// diagnostic instead of letting the supervisor time it out anonymously.
/// Returns the failure as a [`i2pr_runtime::ServiceResult`] so callers can
/// either `return` it directly or propagate it with `?` from a service body
/// or from [`bind_then_serve`].
fn signal_running(
    service: &'static str,
    readiness: &i2pr_runtime::Readiness,
) -> Result<(), i2pr_runtime::ServiceResult> {
    readiness.signal_ready().map_err(|error| {
        let detail =
            i2pr_core::HealthDetail::new(format!("{service} could not report readiness: {error}"))
                .ok();
        i2pr_runtime::ServiceResult::Failed(i2pr_core::ServiceFailure::new(
            i2pr_core::ServiceFailureCategory::Internal,
            detail,
        ))
    })
}

/// Maps an inbound NTCP2 handshake failure to a closed, non-secret stage
/// label. The responder phase label originates in the protocol driver; no
/// peer bytes, identity, socket address, or error detail is logged.
fn ntcp2_inbound_failure_stage(error: &i2pr_runtime::HandshakeDriverError) -> &'static str {
    use i2pr_runtime::HandshakeDriverError;
    match error {
        HandshakeDriverError::ResponderStage { phase_label, .. } => phase_label,
        HandshakeDriverError::Io(_) => "io",
        HandshakeDriverError::Protocol(_) => "protocol",
        HandshakeDriverError::InvalidAction => "invalid_action",
        HandshakeDriverError::PaddingOutOfRange => "padding_out_of_range",
        HandshakeDriverError::RouterInfoTooLarge => "router_info_too_large",
    }
}

/// Binds one supervised loopback listener, reports readiness, then serves.
///
/// Readiness is signalled **after** the bind succeeds, so a supervisor that
/// observes readiness can prove a listener exists. `serve` is awaited
/// unbounded: it owns the listener lifetime and returns when the token
/// fires, so a timeout must never wrap the serving phase.
async fn bind_then_serve<Bind, Serve, BindOk, BindErr, ServeFut>(
    service: &'static str,
    readiness: &i2pr_runtime::Readiness,
    bind: Bind,
    serve: Serve,
) -> i2pr_runtime::ServiceResult
where
    Bind: std::future::Future<Output = Result<BindOk, BindErr>>,
    BindErr: std::fmt::Display,
    Serve: FnOnce(BindOk) -> ServeFut,
    ServeFut: std::future::Future<Output = i2pr_runtime::ServiceResult>,
{
    let bound = i2pr_runtime::bounded_timeout(LISTENER_BIND_DEADLINE, bind).await;
    let listener = match bound {
        Ok(Ok(listener)) => listener,
        Ok(Err(error)) => {
            let detail =
                i2pr_core::HealthDetail::new(format!("{service} bind failed: {error}")).ok();
            return i2pr_runtime::ServiceResult::Failed(i2pr_core::ServiceFailure::new(
                i2pr_core::ServiceFailureCategory::InvalidState,
                detail,
            ));
        }
        Err(_) => {
            let detail = i2pr_core::HealthDetail::new(format!(
                "{service} listener did not bind within {LISTENER_BIND_DEADLINE:?}"
            ))
            .ok();
            return i2pr_runtime::ServiceResult::Failed(i2pr_core::ServiceFailure::new(
                i2pr_core::ServiceFailureCategory::Internal,
                detail,
            ));
        }
    };
    if let Err(failure) = signal_running(service, readiness) {
        return failure;
    }
    serve(listener).await
}

/// Renders one supervised startup failure as an operator-facing diagnostic.
///
/// The supervisor reports the service and the completion variant; on its own
/// that is a bare `ReadinessTimeout` with no deadline and no subject. Plan
/// 360 scope item 2 requires the operator to learn **which service**, **which
/// deadline**, and **what it awaited**.
fn describe_startup_failure(
    service: &i2pr_core::ServiceName,
    completion: &i2pr_core::ServiceCompletion,
) -> String {
    let awaited = readiness_expectation(service.as_str());
    let reason = match completion {
        i2pr_core::ServiceCompletion::Failed(failure) => failure
            .detail()
            .map(|detail| detail.as_str().to_owned())
            .unwrap_or_else(|| format!("{:?}", failure.category())),
        i2pr_core::ServiceCompletion::ReadinessTimeout => {
            "it never reported initial readiness".to_owned()
        }
        i2pr_core::ServiceCompletion::StartupTimeout => "it never completed startup".to_owned(),
        other => format!("{other:?}"),
    };
    format!(
        "service `{service}` failed during startup: {reason} \
         (startup deadline {SERVICE_STARTUP_DEADLINE:?}, \
         readiness deadline {SERVICE_READINESS_DEADLINE:?}; \
         readiness means {awaited})"
    )
}

/// Renders any supervisor error, enriching the startup case.
fn describe_supervisor_error(error: &i2pr_runtime::SupervisorError) -> String {
    match error {
        i2pr_runtime::SupervisorError::StartupFailed {
            service,
            completion,
            ..
        } => format!(
            "supervisor failed: {}",
            describe_startup_failure(service, completion)
        ),
        other => format!("supervisor failed: {other}"),
    }
}

/// Result of a successful side-effect-free validation command.
#[derive(Debug, Eq, PartialEq)]
pub enum CommandOutcome {
    /// A configuration was validated for the requested command.
    Validated {
        /// Whether the validation came from `run --dry-run`.
        dry_run: bool,
        /// The normalized snapshot used for validation.
        config: Config,
    },
    /// A new private identity was created at the configured path.
    IdentityGenerated {
        /// The private identity file path.
        path: PathBuf,
    },
    /// An existing identity was loaded and structurally summarized.
    IdentityInspected {
        /// The private identity file path.
        path: PathBuf,
        /// Public algorithm identifiers only.
        summary: IdentitySummary,
    },
    /// The daemon is ready to run with the given configuration.
    RunReady {
        /// The normalized snapshot used for execution.
        config: Config,
    },
    /// The configured reseed anchors were audited offline.
    ///
    /// This is the operator's pre-flight. It reports the counts
    /// and one stable reason per refusal and makes no network call. A
    /// refusal is reported, not swallowed: the command fails with
    /// `ExitCode::ConfigSemantic` so a script cannot mistake an unusable
    /// anchor set for a usable one.
    AnchorsVerified {
        /// Anchors the operator configured.
        configured: usize,
        /// Anchors the trust rules admitted.
        verified: usize,
        /// Refusals, one per stable reason, sorted by label.
        refusals: Vec<bootstrap::AnchorRefusalCount>,
    },
    /// The advertisement evidence record was verified offline.
    ///
    /// The counts are what the same read of the same record produced, and the
    /// tier is the rung the record satisfied. This outcome exists only when
    /// the rule issued a permit; a refusal leaves as
    /// `DaemonError::AdvertisementRefused` so a script cannot read it as an
    /// admission.
    AdvertisementVerified {
        /// Counts from the one read of the record.
        counts: advertisement::AdvertisementEvidenceCounts,
        /// The rung the record satisfied.
        tier: advertisement::AdvertisementTier,
    },
    /// The offline health report.
    ///
    /// Carries counts and stable labels only. An empty peer set is *data*,
    /// not an error: the operator asked what the router knows, and "nothing
    /// yet" is an answer.
    HealthReported {
        /// The collected report.
        report: health::HealthReport,
    },
}

/// Non-secret summary returned by identity inspection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdentitySummary {
    /// I2P signing-key type code.
    pub signing_algorithm: u16,
    /// I2P router encryption-key type code.
    pub encryption_algorithm: u16,
}

/// Executes a parsed CLI command without initializing runtime or network state.
pub fn execute(cli: Cli) -> Result<CommandOutcome, DaemonError> {
    match cli.command {
        Command::CheckConfig(CheckConfigArgs { config }) => Ok(CommandOutcome::Validated {
            dry_run: false,
            config: Config::load(&config)?,
        }),
        Command::Identity {
            command: IdentityCommand::Generate(args),
        } => {
            let config = Config::load(&args.config)?;
            IdentityStore::prepare_directory(&config.router.data_dir)?;
            let store = IdentityStore::in_data_dir(&config.router.data_dir);
            let mut rng = OsRng;
            let bundle = RouterIdentityBundle::generate(&mut rng)?;
            store.save_new(&bundle)?;
            Ok(CommandOutcome::IdentityGenerated {
                path: store.path().to_path_buf(),
            })
        }
        Command::Identity {
            command: IdentityCommand::Inspect(args),
        } => {
            let config = Config::load(&args.config)?;
            let store = IdentityStore::in_data_dir(&config.router.data_dir);
            let bundle = store.load()?;
            Ok(CommandOutcome::IdentityInspected {
                path: store.path().to_path_buf(),
                summary: IdentitySummary {
                    signing_algorithm: bundle.identity().signing_key().key_type().code(),
                    encryption_algorithm: bundle.identity().public_key().key_type().code(),
                },
            })
        }
        Command::Run(RunArgs { config, dry_run }) => {
            let config = Config::load(&config)?;
            if dry_run {
                return Ok(CommandOutcome::Validated { dry_run, config });
            }
            Ok(CommandOutcome::RunReady { config })
        }
        Command::ReseedAnchors {
            command: ReseedAnchorsCommand::Verify(ReseedAnchorsVerifyArgs { config }),
        } => {
            // The audit runs on the **normalized** config, so it
            // sees exactly the source set start-up will see, and it applies
            // the same verification rule `build_trust_set` applies.
            let config = Config::load(&config)?;
            let (verified, configured, refusals) =
                bootstrap::audit_reseed_anchors(&config.reseed.sources);
            if !refusals.is_empty() {
                return Err(DaemonError::AnchorsRefused {
                    configured,
                    verified,
                    refusals,
                });
            }
            Ok(CommandOutcome::AnchorsVerified {
                configured,
                verified,
                refusals,
            })
        }
        Command::Advertisement {
            command: AdvertisementCommand::Verify(AdvertisementVerifyArgs { config }),
        } => {
            // The pre-flight runs the **same** rule, over the **same**
            // record path, that the daemon's capability seam runs. Nothing is
            // bound, dialed, spawned or written; the record is one bounded
            // read. A refusal is an error here because a script must not be
            // able to read an inadmissible record as an admission.
            let config = Config::load(&config)?;
            let record = advertisement::evidence_record_path(&config.router.data_dir);
            let store = IdentityStore::in_data_dir(&config.router.data_dir);
            // The record names the router it is evidence for, so the rule
            // needs this router's own hash to decide `foreign-identity`.
            let bundle = store
                .load()
                .map_err(|_| DaemonError::AdvertisementIdentityMissing)?;
            let subject = bundle
                .identity()
                .hash()
                .map_err(|_| DaemonError::AdvertisementIdentityMissing)?;
            let verification =
                advertisement::verify_advertisement_evidence(Some(&record), &subject);
            let counts = verification.counts();
            match verification.verdict() {
                Ok(permit) => Ok(CommandOutcome::AdvertisementVerified {
                    counts,
                    tier: permit.tier(),
                }),
                Err(refusal) => Err(DaemonError::AdvertisementRefused { refusal, counts }),
            }
        }
        Command::Health(HealthArgs { config }) => {
            // Offline by construction. The report is built from the
            // configuration and the data directory; nothing is bound, dialed
            // or written, and no lock is held across an await because there
            // is no await.
            // The report is an *answer*, so it is always produced: an operator
            // with no identity must still see the rest of the facts. Whether
            // that answer is an error is decided by the caller, which owns the
            // exit code and prints the report before failing.
            let config = Config::load(&config)?;
            let report = health::HealthReport::inspect(&config);
            Ok(CommandOutcome::HealthReported { report })
        }
    }
}

/// Builds the daemon service graph for the given configuration.
///
/// Returns the graph so callers and tests can inspect the registered services
/// without starting the supervisor loop. The graph is transport-neutral:
/// no `ntcp2-transport` service is registered under the current
/// activation guard.
pub fn build_daemon_graph(config: &Config) -> Result<i2pr_runtime::ServiceGraph, DaemonError> {
    build_daemon_graph_with_inspection(config).map(|(graph, _)| graph)
}

/// Builds the daemon service graph plus the shared inspection
/// handles.
///
/// The handles carry static configuration truth (network id, service
/// enablement/binds, startup service inventory). Each optional service
/// factory publishes its live state into the shared handles after
/// construction, so the I2PControl inspection plane reads from the real
/// owners without a global router context. Callers that only need the
/// graph use [`build_daemon_graph`].
pub fn build_daemon_graph_with_inspection(
    config: &Config,
) -> Result<(i2pr_runtime::ServiceGraph, Arc<InspectionHandles>), DaemonError> {
    let inspection = Arc::new(InspectionHandles::from_config(config));
    let lifecycle = crate::service_lifecycle::ServiceLifecycleController::new();
    let graph = build_daemon_graph_inner(config, &inspection, None, lifecycle)?;
    Ok((graph, inspection))
}

/// Shared graph construction over explicit inspection handles.
fn build_daemon_graph_inner(
    config: &Config,
    inspection: &Arc<InspectionHandles>,
    bootstrap: Option<Arc<Mutex<bootstrap::Bootstrap>>>,
    service_lifecycle: crate::service_lifecycle::ServiceLifecycleController,
) -> Result<i2pr_runtime::ServiceGraph, DaemonError> {
    let has_enabled_service_tunnels = config
        .service_tunnels
        .tunnels
        .tunnels
        .iter()
        .any(|tunnel| tunnel.enabled);
    if !has_enabled_service_tunnels {
        service_lifecycle.set_status(crate::service_lifecycle::LifecycleStatus::NoGroups);
    }
    if config.ssu2.enabled {
        service_lifecycle.expect_ssu2_sessions();
    }
    if config.ssu2.enabled && config.transit.participation {
        service_lifecycle.note_transit_registrations(None);
    }
    if has_enabled_service_tunnels && bootstrap.is_none() {
        return Err(DaemonError::RuntimeSupervisorFailed(
            "enabled service tunnels require the normal-daemon Destination-group provider, which is not active"
                .to_owned(),
        ));
    }
    if has_enabled_service_tunnels && !config.ssu2.enabled {
        return Err(DaemonError::RuntimeSupervisorFailed(
            "enabled service tunnels require the normal SSU2 owner".to_owned(),
        ));
    }
    if has_enabled_service_tunnels && !config.service_tunnels.enabled {
        return Err(DaemonError::RuntimeSupervisorFailed(
            "enabled service tunnels require service_tunnels.enabled = true".to_owned(),
        ));
    }
    if config.transport.ntcp2.enabled
        && let Err(refusal) =
            crate::ntcp2_activation::validate_ntcp2_publication_profile(&config.transport.ntcp2)
    {
        return Err(DaemonError::RuntimeSupervisorFailed(
            refusal.reason().to_owned(),
        ));
    }
    // The blanket "controlled-loopback only" refusal at the
    // composition root is replaced by the same profile-aware gate the NTCP2
    // service uses, so there is one authority for the decision. Every
    // configuration the old guard rejected is still rejected, and the
    // refusal now names its own reason.
    if config.transport.ntcp2.enabled
        && let Err(refusal) =
            crate::ntcp2_activation::ntcp2_activation_scope(&config.transport.ntcp2)
    {
        return Err(DaemonError::RuntimeSupervisorFailed(
            refusal.reason().to_owned(),
        ));
    }
    if config.transport.ntcp2.enabled && config.network.network_id > u16::from(u8::MAX) {
        return Err(DaemonError::RuntimeSupervisorFailed(
            "NTCP2 network ID exceeds the handshake width".to_owned(),
        ));
    }

    let bandwidth = if config.bandwidth.enabled {
        Some(
            i2pr_runtime::BandwidthGovernor::new(i2pr_runtime::BandwidthGovernorConfig {
                inbound_bytes_per_second: config.bandwidth.inbound_bytes_per_second,
                outbound_bytes_per_second: config.bandwidth.outbound_bytes_per_second,
                burst_bytes: config.bandwidth.burst_bytes,
                control_reserve_percent: config.bandwidth.control_reserve_percent,
                max_pending_requests: config.bandwidth.max_pending_requests,
                max_pending_per_peer: config.bandwidth.max_pending_per_peer,
            })
            .map_err(|_| {
                DaemonError::RuntimeSupervisorFailed(
                    "normalized bandwidth limits failed runtime validation".to_owned(),
                )
            })?,
        )
    } else {
        None
    };

    let mut builder = i2pr_runtime::ServiceGraph::builder(i2pr_runtime::MAX_SERVICE_COUNT)
        .map_err(|e| {
            DaemonError::RuntimeSupervisorFailed(format!("failed to create service graph: {e}"))
        })?;

    let group_lifecycle = service_lifecycle.clone();
    builder
        .register(service_spec(
            LIFECYCLE_SERVICE_NAME,
            ServiceClassification::Essential,
            move |ctx| {
                let cancellation = ctx.cancellation().clone();
                let readiness = ctx.readiness();
                Box::pin(async move {
                    // Readiness contract: this service owns no
                    // listener and no work item — it is the cancellation-
                    // scoped anchor that keeps the supervisor's lifetime
                    // tied to the daemon. It is up the instant it is
                    // scheduled, so reporting readiness immediately is
                    // truthful. Reporting it only after cancellation would
                    // time the service out and tear the whole graph down.
                    if let Err(failure) = signal_running(LIFECYCLE_SERVICE_NAME, &readiness) {
                        return failure;
                    }
                    cancellation.cancelled().await;
                    i2pr_runtime::ServiceResult::RequestedShutdown
                })
            },
        ))
        .map_err(|e| {
            DaemonError::RuntimeSupervisorFailed(format!("failed to register service: {e}"))
        })?;

    builder
        .register(service_spec(
            NETDB_BOOTSTRAP_SERVICE_NAME,
            ServiceClassification::Essential,
            move |ctx| {
                let cancellation = ctx.cancellation().clone();
                let readiness = ctx.readiness();
                Box::pin(async move {
                    // The netdb-bootstrap service is a
                    // long-lived observability owner that keeps the
                    // supervisor alive while the daemon is healthy.
                    // The actual bootstrap pipeline runs synchronously
                    // in `run_daemon` before the supervisor starts so
                    // the bounded startup pipeline is observable in
                    // the CLI exit path. The service here is the
                    // cancellation-aware wait that ties the supervisor
                    // lifetime to the lifecycle signal.
                    //
                    // Readiness deliberately does **not** wait
                    // on that pipeline, on NetDB population, or on a
                    // reseed source. Those have already run (or failed
                    // non-fatally) before the supervisor is constructed,
                    // and a router with an empty NetDB is still a running
                    // router. Readiness means "this service is running".
                    if let Err(failure) = signal_running(NETDB_BOOTSTRAP_SERVICE_NAME, &readiness) {
                        return failure;
                    }
                    cancellation.cancelled().await;
                    i2pr_runtime::ServiceResult::RequestedShutdown
                })
            },
        ))
        .map_err(|e| {
            DaemonError::RuntimeSupervisorFailed(format!("failed to register service: {e}"))
        })?;

    // Activate the canonical address-book subsystem before
    // any service factory runs so every consumer installs the same
    // shared resolver cell. Disabled (default) activation never
    // touches the filesystem and publishes nothing; consumers keep
    // their legacy behavior.
    let addressbook = Arc::new(crate::addressbook::AddressBookManager::activate(
        config.addressbook.clone(),
    ));
    inspection.publish_addressbook(addressbook.shared());

    // Install the control-plane source owners and attest the
    // static rows. Live rows (log ring, metrics, SSU2) are read per
    // request; rows with no owner in this graph attest empty at
    // composition (the owners were consulted: none exist in the
    // default graph), never fabricated.
    inspection.publish_log_ring(crate::control_sources::LogRing::global());
    inspection.publish_metrics(Arc::new(crate::control_sources::ControlMetrics::new()));
    // The product's transit participation posture. The
    // composition root publishes the `Disabled` posture, which owns **no
    // counters**, so the zeros the three transit selectors report are a
    // property of the enforced posture rather than a substituted
    // measurement.
    //
    // The posture is no longer the end of the story. The
    // default profile still constructs **no** transit data-plane owner and
    // still relays nothing; but the SSU2 service now installs the owner
    // when the operator opted in, and republishes the posture as `Enabled`
    // with that service's own volume counters. The default stays the
    // default: participation is still an explicit operator decision, and
    // it is still not advertised.
    inspection.publish_transit_participation(crate::transit_volume::TransitParticipation::Disabled);
    let bans = crate::control_sources::BanLedger::new();
    if inspection.publish_bans(bans.attested()).is_err() {
        tracing::warn!("ban attestation rejected");
    }
    // Read known peers directly from the validated store. The transport
    // owners do not yet provide a complete, lossless active-peer aggregate.
    if let Some(bootstrap) = bootstrap.as_ref() {
        inspection.publish_known_netdb_owner(Arc::clone(bootstrap));
    }
    inspection.publish_netdb_floodfill_mode(crate::i2pcontrol_inspection::FloodfillMode::Disabled);
    if inspection
        .publish_transport(Vec::new(), Vec::new(), "loopback-only", Vec::new())
        .is_err()
    {
        tracing::warn!("transport attestation rejected");
    }
    if inspection.publish_tunnels(0, 0, 0, 0).is_err() {
        tracing::warn!("tunnel attestation rejected");
    }
    // No build coordinator is installed in this composition, so the
    // separate Tunnel Build Message queue is authoritatively empty.
    inspection.publish_tbm_queue(0);

    // Build the ONE service-tunnel manager here and inject the
    // same `Arc` into both owners — the I2PControl control state and the
    // destination-group product. The module contract requires "one existing M10
    // `ServiceTunnelManager`"; each owner used to build a private one,
    // so a control-created server was never on the publication path.
    //
    // Construction is filesystem-only and touches no network. The
    // executable router delivery backend is installed by the product when
    // the SSU2 service starts, which the graph now orders ahead of the
    // I2PControl service, so a control reconcile can never land on a
    // manager that cannot deliver.
    let shared_service_manager = build_shared_service_manager(config)?;

    if config.sam.enabled {
        register_sam_service(
            &mut builder,
            config,
            inspection,
            &addressbook,
            shared_service_manager.clone(),
        )?;
    }

    if config.app_runtime.enabled {
        register_app_runtime_service(&mut builder, config, &addressbook)?;
    }

    if config.i2cp.enabled {
        register_i2cp_service(&mut builder, config, inspection)?;
    }

    if config.console.enabled {
        register_console_service(&mut builder, config, inspection)?;
    }

    if config.i2pcontrol.enabled {
        let manager = shared_service_manager.clone().ok_or_else(|| {
            DaemonError::RuntimeSupervisorFailed(
                "I2PControl requires the shared service-tunnel manager".to_owned(),
            )
        })?;
        register_i2pcontrol_service(&mut builder, config, inspection, &addressbook, manager)?;
    }

    if addressbook.is_active() {
        register_addressbook_refresh_service(&mut builder, &addressbook)?;
    }

    if config.news.enabled {
        register_news_refresh_service(&mut builder, config, inspection)?;
    }

    // The daemon owns the NetDB participation state. The shared
    // routing-table consumer is built here so that the composition
    // of the NetDB tunnel-building coordinator takes this exact `Arc`
    // through `NetDbTunnelCoordinator::with_routing_table`.
    //
    // That coordinator is **not** created in this phase, and must not be:
    // Owns the composition of the NetDB / destination-tunnel
    // coordinator into the service graph and is registered blocked on an
    // external acquisition contract. Composing it here would take a scope
    // this plan does not own.
    let participation = Arc::new(NetDbParticipation::new(
        config,
        local_router_hash(bootstrap.as_ref()),
        wall_clock_ms(),
    ));
    register_netdb_participation_service(
        &mut builder,
        config,
        bootstrap.clone(),
        Arc::clone(&participation),
        group_lifecycle.clone(),
    )?;

    // NTCP2 and SSU2 feed one bounded router-I2NP ingress owner. Keeping
    // the bridge here makes the composition explicit: the NTCP2 link task
    // authenticates and frames bytes, while the existing router product
    // owns decode, NetDB, tunnel, and control effects.
    let router_ingress_budget = i2pr_core::ResourceBudget::new([i2pr_core::ResourceLimit {
        class: i2pr_core::ResourceClass::BufferedBytes,
        maximum: NORMAL_ROUTER_INGRESS_CAPACITY as u64
            * crate::router_i2np::MAX_ROUTER_I2NP_BYTES as u64,
    }])
    .expect("static router ingress budget is valid");
    let lookup_owner = ntcp2_lookup_owner(config);
    if config.floodfill.send_initiator_lookup_probe
        && lookup_owner != crate::router_i2np::Ntcp2LookupOwner::ControlledProbe
    {
        tracing::warn!("controlled NTCP2 lookup probe withheld outside isolated loopback policy");
    }
    let ntcp2_delivery =
        crate::router_i2np::Ntcp2RouterDeliveryRegistry::with_lookup_owner(lookup_owner)
            .with_dial_admission(group_lifecycle.admit_new_sessions_flag());
    if config.transport.ntcp2.enabled
        && !service_lifecycle.attach_ntcp2_routes(ntcp2_delivery.clone())
    {
        return Err(DaemonError::RuntimeSupervisorFailed(
            "NTCP2 retirement accounting owner was already attached".to_owned(),
        ));
    }
    let (router_ingress_tx, router_ingress_rx) =
        tokio::sync::mpsc::channel(NORMAL_ROUTER_INGRESS_CAPACITY);
    let (local_router_info_tx, local_router_info_rx) =
        tokio::sync::watch::channel::<Option<Arc<Vec<u8>>>>(None);
    let (initiator_offer_tx, initiator_offer_rx) = tokio::sync::watch::channel(None);
    let (committed_owner_tx, committed_owner_rx) = tokio::sync::watch::channel::<
        Option<tokio::sync::watch::Receiver<i2pr_runtime::Ssu2CommittedRouterInfo>>,
    >(None);
    let (composed_ntcp2_tx, composed_ntcp2_rx) =
        tokio::sync::watch::channel::<Option<std::net::SocketAddr>>(None);
    let ntcp2_ingress = Ntcp2IngressOwner {
        sender: router_ingress_tx.clone(),
        byte_budget: router_ingress_budget,
        delivery: ntcp2_delivery,
    };

    if config.transport.ntcp2.enabled {
        register_ntcp2_service(
            &mut builder,
            Ntcp2ServiceRegistration {
                config: &config.transport.ntcp2,
                ssu2_config: &config.ssu2,
                controlled_dual_transport: config.floodfill.qualification_profile
                    == crate::config::FloodfillQualificationProfile::ControlledLoopback,
                send_initiator_lookup_probe: lookup_owner
                    == crate::router_i2np::Ntcp2LookupOwner::ControlledProbe,
                network_id: config.network.network_id,
                data_dir: &config.router.data_dir,
                bandwidth: bandwidth.clone(),
                bootstrap: bootstrap.clone(),
                ingress: ntcp2_ingress.clone(),
                lifecycle: group_lifecycle.clone(),
                local_router_info: local_router_info_tx.clone(),
                committed_owner: committed_owner_rx,
                initiator_offer: initiator_offer_tx,
                composed_ntcp2_endpoint: composed_ntcp2_tx.clone(),
            },
        )?;
    }

    if config.ssu2.enabled || config.transport.ntcp2.enabled {
        register_ssu2_service(
            &mut builder,
            config,
            inspection,
            &addressbook,
            bootstrap,
            group_lifecycle,
            shared_service_manager,
            bandwidth,
            router_ingress_rx,
            router_ingress_tx.clone(),
            ntcp2_ingress.delivery.clone(),
            local_router_info_tx,
            local_router_info_rx,
            committed_owner_tx,
            initiator_offer_rx,
            composed_ntcp2_rx,
            // The peer-profile handle the exploratory build
            // driver selects its peers through and records its
            // observations into.
            participation.profiles.clone(),
            // The live NetDB discovery spine. The group's
            // product tick delivers the request the NetDB participation
            // owner composes, and the two owners share one routing
            // table.
            Some(participation.discovery()),
        )?;
    }

    builder
        .build()
        .map_err(|e| DaemonError::RuntimeSupervisorFailed(format!("invalid service graph: {e}")))
}

/// Registers the supervised managed-application manager child.
///
/// The service is `Restartable`, not `Essential`: the invariant requires the
/// router to stay fully usable when the app runtime is disabled, absent, or
/// broken, so a manager that cannot be resolved, cannot be spawned, or dies
/// repeatedly must degrade this feature only. `RestartPolicy::Degrade` on
/// exhaustion is what guarantees that — the alternative, shutting the router
/// down because an application manager crashed, would turn an optional feature
/// into an availability dependency.
///
/// It is additionally registered with [`i2pr_core::StartupRequirement::Optional`]
///, which is a different guarantee from the restart policy. The
/// restart policy covers *repeated failure*; the startup requirement covers a
/// manager that never becomes usable at all — a handshake that never completes
/// before the readiness deadline, for instance. Without it, such a manager
/// would abort router startup even though the router has no other use for it.
/// `Optional` also excludes this service from `SupervisorSnapshot::ready`, so a
/// broken manager does not leave a usable router permanently reporting that it
/// is not ready.
///
/// It depends on the SAM and I2CP services only for their *configuration*: the
/// bridge uses them to open backend connections for an application session, so
/// a manager session that opened a SAM stream needs a SAM configuration to
/// exist. There is no listener dependency and no loopback port is involved.
fn register_app_runtime_service(
    builder: &mut i2pr_runtime::ServiceGraphBuilder,
    config: &Config,
    addressbook: &Arc<crate::addressbook::AddressBookManager>,
) -> Result<(), DaemonError> {
    let state_root = crate::app_runtime::prepare_state_root(&config.router.data_dir)
        .map_err(DaemonError::RuntimeSupervisorFailed)?;
    let inputs = crate::app_runtime::AppRuntimeInputs {
        sam: config.sam.clone(),
        i2cp: config.i2cp.clone(),
        addressbook: addressbook.shared(),
        state_root,
        manager_path_override: crate::app_runtime::manager_path_override(),
    };
    // Preflight the manager before registering the service.
    //
    // The service is startup-optional, so an unresolvable sibling
    // would no longer abort the router — it would degrade silently. That is the
    // right behaviour for a manager that is *present but broken*, and the wrong
    // one for a feature the operator explicitly enabled without installing its
    // manager: the operator would get a usable router with no indication that
    // the app runtime they asked for never started. Resolving the path here
    // turns that case into an actionable configuration error at composition
    // time, and it costs no authority: the same resolution the service will use
    // is checked up front.
    if let Err(error) = inputs.manager_path() {
        return Err(DaemonError::RuntimeSupervisorFailed(format!(
            "the managed-application runtime is enabled but unusable: {error}"
        )));
    }
    let mut spec = service_spec(
        APP_RUNTIME_SERVICE_NAME,
        ServiceClassification::Restartable,
        move |ctx| {
            let inputs = inputs.clone();
            Box::pin(async move { crate::app_runtime::run_manager_service(ctx, inputs).await })
        },
    );
    spec = spec
        .restart_policy(
            i2pr_runtime::RestartPolicy::new(
                APP_RUNTIME_RESTART_ATTEMPTS,
                APP_RUNTIME_RESTART_INITIAL_DELAY,
                APP_RUNTIME_RESTART_MAX_DELAY,
            )
            .map_err(|error| {
                DaemonError::RuntimeSupervisorFailed(format!(
                    "invalid app runtime restart policy: {error}"
                ))
            })?
            .reset_after_ready(APP_RUNTIME_RESTART_RESET)
            .map_err(|error| {
                DaemonError::RuntimeSupervisorFailed(format!(
                    "invalid app runtime restart reset: {error}"
                ))
            })?
            .on_exhaustion(i2pr_runtime::RestartExhaustion::Degrade),
        )
        .startup_requirement(i2pr_core::StartupRequirement::Optional)
        .depends_on(i2pr_runtime::ServiceName::new(LIFECYCLE_SERVICE_NAME).expect("static name"));
    builder.register(spec).map_err(|error| {
        DaemonError::RuntimeSupervisorFailed(format!("failed to register service: {error}"))
    })?;
    Ok(())
}

/// Registers the supervised loopback SAM service in the supplied
/// builder. The factory captures the [`SamServiceState`] so the
/// per-connection tokio tasks own Arc clones that share the same
/// session/destination/streaming registries.
fn register_sam_service(
    builder: &mut i2pr_runtime::ServiceGraphBuilder,
    config: &Config,
    inspection: &Arc<InspectionHandles>,
    addressbook: &Arc<crate::addressbook::AddressBookManager>,
    shared_service_manager: Option<Arc<crate::service_tunnels::ServiceTunnelManager>>,
) -> Result<(), DaemonError> {
    let sam_config = config.sam.clone();
    let sam_product_mode = config.sam_product_mode;
    let address = sam_config.bind_socket();
    let inspection = Arc::clone(inspection);
    let addressbook = Arc::clone(addressbook);
    let shared_service_manager = shared_service_manager.clone();
    builder
        .register(service_spec(
            SAM_SERVICE_NAME,
            ServiceClassification::Optional,
            move |ctx| {
                let sam_config = sam_config.clone();
                let sam_product_mode = sam_product_mode;
                let inspection = Arc::clone(&inspection);
                let addressbook = Arc::clone(&addressbook);
                let shared_service_manager = shared_service_manager.clone();
                let cancellation = ctx.cancellation().clone();
                let children = ctx.children();
                let readiness = ctx.readiness();
                Box::pin(async move {
                    let state_result = match sam_product_mode {
                        crate::config::SamProductMode::RouterNetwork => {
                            SamServiceState::new_router_network(sam_config)
                        }
                        crate::config::SamProductMode::LocalOnly => {
                            SamServiceState::new_local_only(sam_config)
                        }
                    };
                    let state = match state_result {
                        Ok(state) => Arc::new(state),
                        Err(error) => {
                            let detail = i2pr_core::HealthDetail::new(format!(
                                "SAM service construction failed: {error}"
                            ))
                            .ok();
                            return i2pr_runtime::ServiceResult::Failed(
                                i2pr_core::ServiceFailure::new(
                                    i2pr_core::ServiceFailureCategory::InvalidState,
                                    detail,
                                ),
                            );
                        }
                    };
                    if sam_product_mode == crate::config::SamProductMode::RouterNetwork
                        && let Some(manager) = shared_service_manager
                    {
                        // The SAM side owns the manager edge
                        // (`attach_router_network_manager`); the
                        // manager side owns the waiter-query edge so
                        // the router-inbound dispatch seam can route
                        // parked-ACCEPT SYNs to the receiver mirror.
                        manager.attach_sam_stream_registry(state.stream_registry());
                        state.attach_router_network_manager(manager);
                    }
                    // Publish the live owner for the
                    // inspection plane (read-only snapshot access).
                    inspection.publish_sam(Arc::clone(&state));
                    // Install the canonical resolver cell (a
                    // no-op empty cell unless the subsystem is active).
                    state.set_addressbook_handle(addressbook.shared());
                    let token = cancellation.clone();
                    let binder = Arc::clone(&state);
                    bind_then_serve(
                        SAM_SERVICE_NAME,
                        &readiness,
                        binder.bind(address),
                        |(listener, _bound_address)| async move {
                            match state.serve(listener, children, token).await {
                                Ok(()) => i2pr_runtime::ServiceResult::RequestedShutdown,
                                Err(error) => {
                                    let detail = i2pr_core::HealthDetail::new(format!(
                                        "SAM serve failed: {error}"
                                    ))
                                    .ok();
                                    i2pr_runtime::ServiceResult::Failed(
                                        i2pr_core::ServiceFailure::new(
                                            i2pr_core::ServiceFailureCategory::Internal,
                                            detail,
                                        ),
                                    )
                                }
                            }
                        },
                    )
                    .await
                })
            },
        ))
        .map_err(|e| {
            DaemonError::RuntimeSupervisorFailed(format!("failed to register SAM service: {e}"))
        })?;
    Ok(())
}

/// Registers the supervised loopback router console.
///
/// The console is experimental, loopback-only, and disabled by default,
/// exactly like SAM, I2CP, and I2PControl. This module owns the listener
/// and the EggServe lifecycle; the console crate owns only the browser
/// application. A construction or bind failure fails the service rather
/// than degrading to a half-open console.
fn register_console_service(
    builder: &mut i2pr_runtime::ServiceGraphBuilder,
    config: &Config,
    inspection: &Arc<InspectionHandles>,
) -> Result<(), DaemonError> {
    let console_config = config.console.clone();
    let address = console_config.bind_socket();
    let inspection = Arc::clone(inspection);
    let spec = service_spec(
        CONSOLE_SERVICE_NAME,
        i2pr_runtime::ServiceClassification::Optional,
        move |ctx| {
            let console_config = console_config.clone();
            let inspection = Arc::clone(&inspection);
            let cancellation = ctx.cancellation().clone();
            let readiness = ctx.readiness();
            Box::pin(async move {
                let state =
                    match crate::console::ConsoleServiceState::new(console_config, inspection) {
                        Ok(state) => state,
                        Err(error) => {
                            let detail = i2pr_core::HealthDetail::new(format!(
                                "console service construction failed: {error}"
                            ))
                            .ok();
                            return i2pr_runtime::ServiceResult::Failed(
                                i2pr_core::ServiceFailure::new(
                                    i2pr_core::ServiceFailureCategory::InvalidState,
                                    detail,
                                ),
                            );
                        }
                    };
                // Bind under a bounded deadline so an unusable address
                // fails the service promptly. The serving phase then runs
                // until cancellation: wrapping the listener lifetime in a
                // timeout would abort a healthy console after one second.
                // Readiness is signalled after the bind succeeds
                // and before serving, so a ready console provably owns a
                // bound loopback socket.
                let token = cancellation.clone();
                let binder = Arc::clone(&state);
                bind_then_serve(
                    CONSOLE_SERVICE_NAME,
                    &readiness,
                    binder.bind(address),
                    |(listener, resolved)| async move {
                        match state.serve(listener, resolved, token).await {
                            Ok(()) => i2pr_runtime::ServiceResult::RequestedShutdown,
                            Err(error) => {
                                let detail = i2pr_core::HealthDetail::new(format!(
                                    "console serve failed: {error}"
                                ))
                                .ok();
                                i2pr_runtime::ServiceResult::Failed(i2pr_core::ServiceFailure::new(
                                    i2pr_core::ServiceFailureCategory::Internal,
                                    detail,
                                ))
                            }
                        }
                    },
                )
                .await
            })
        },
    );
    builder.register(spec).map_err(|e| {
        DaemonError::RuntimeSupervisorFailed(format!("failed to register console service: {e}"))
    })?;
    Ok(())
}

/// Registers the supervised loopback I2CP service in the supplied
/// builder. The factory captures the [`I2cpServiceState`] so the
/// per-connection tokio tasks own Arc clones that share the same
/// session/destination registries. I2CP stays experimental,
/// loopback-only, and disabled by default.
fn register_i2cp_service(
    builder: &mut i2pr_runtime::ServiceGraphBuilder,
    config: &Config,
    inspection: &Arc<InspectionHandles>,
) -> Result<(), DaemonError> {
    let i2cp_config = config.i2cp.clone();
    let address = i2cp_config.bind_socket();
    let inspection = Arc::clone(inspection);
    builder
        .register(service_spec(
            I2CP_SERVICE_NAME,
            ServiceClassification::Optional,
            move |ctx| {
                let i2cp_config = i2cp_config.clone();
                let inspection = Arc::clone(&inspection);
                let cancellation = ctx.cancellation().clone();
                let children = ctx.children();
                let readiness = ctx.readiness();
                Box::pin(async move {
                    let state = match I2cpServiceState::new(i2cp_config) {
                        Ok(state) => Arc::new(state),
                        Err(error) => {
                            let detail = i2pr_core::HealthDetail::new(format!(
                                "I2CP service construction failed: {error}"
                            ))
                            .ok();
                            return i2pr_runtime::ServiceResult::Failed(
                                i2pr_core::ServiceFailure::new(
                                    i2pr_core::ServiceFailureCategory::InvalidState,
                                    detail,
                                ),
                            );
                        }
                    };
                    // Publish the live owner for the
                    // inspection plane (read-only snapshot access).
                    inspection.publish_i2cp(Arc::clone(&state));
                    let token = cancellation.clone();
                    let binder = Arc::clone(&state);
                    bind_then_serve(
                        I2CP_SERVICE_NAME,
                        &readiness,
                        binder.bind(address),
                        |(listener, _bound_address)| async move {
                            match state.serve(listener, children, token).await {
                                Ok(()) => i2pr_runtime::ServiceResult::RequestedShutdown,
                                Err(error) => {
                                    let detail = i2pr_core::HealthDetail::new(format!(
                                        "I2CP serve failed: {error}"
                                    ))
                                    .ok();
                                    i2pr_runtime::ServiceResult::Failed(
                                        i2pr_core::ServiceFailure::new(
                                            i2pr_core::ServiceFailureCategory::Internal,
                                            detail,
                                        ),
                                    )
                                }
                            }
                        },
                    )
                    .await
                })
            },
        ))
        .map_err(|e| {
            DaemonError::RuntimeSupervisorFailed(format!("failed to register I2CP service: {e}"))
        })?;
    Ok(())
}

/// Builds the one shared service-tunnel manager, or `None`
/// when this configuration can never own a service runtime.
///
/// Both owners receive the same instance: the I2PControl control state
/// and the destination-group product. Exactly one manager therefore owns
/// every service runtime, and a control-created server is delivered and
/// published through the same path as a startup-configured one.
///
/// The explicit TLS identity/trust policy is installed here,
/// before any service prepares, so `use_ssl` tunnels dial under it from
/// their first connection. While each owner built a private manager only
/// the control-owned one ever saw the policy, so startup-owned `use_ssl`
/// services silently ran without it.
///
/// Construction is filesystem-only and touches no network. The executable
/// router delivery backend is installed later, by the product, when the
/// SSU2 service starts; the graph orders that service ahead of
/// I2PControl, so a control reconcile can never land on a manager that
/// cannot deliver.
pub fn build_shared_service_manager(
    config: &Config,
) -> Result<Option<Arc<crate::service_tunnels::ServiceTunnelManager>>, DaemonError> {
    if !(config.i2pcontrol.enabled
        || (config.ssu2.enabled && service_tunnels_active(config))
        || (config.sam.enabled
            && config.sam_product_mode == crate::config::SamProductMode::RouterNetwork))
    {
        return Ok(None);
    }
    let manager = crate::service_tunnels::ServiceTunnelManager::new(
        crate::service_tunnels::ServiceTunnelManagerConfig {
            data_dir: config.router.data_dir.clone(),
            aggregate_connection_ceiling: config
                .service_tunnels
                .limits
                .max_active_connections_aggregate,
            per_service_connection_ceiling: config
                .service_tunnels
                .limits
                .max_active_connections_per_service,
            specs: Arc::new(config.service_tunnels.tunnels.clone()),
            aliases: Arc::new(config.service_tunnels.aliases.clone()),
        },
    )
    .map_err(|error| {
        DaemonError::RuntimeSupervisorFailed(format!(
            "failed to build the shared service-tunnel manager: {error}"
        ))
    })?;
    if let Some(policy) = &config.service_tunnels.tls_policy {
        manager.set_service_tls_policy(policy.policy());
    }
    Ok(Some(Arc::new(manager)))
}

/// Builds the one outbound-credential owner for this router.
///
/// Derived **once**, here, and shared as the same `Arc` by the control plane
/// (which seals a credential into a generation file) and every tunnel runtime
/// (which opens it while building a header). Two derived keys would mean a
/// credential sealed by one and opened by the other fails closed for a reason
/// that looks like tampering, so "derive once" is a correctness requirement,
/// not a tidiness one.
///
/// The signing seed is reached through
/// [`RouterIdentityBundle::with_signing_seed`], a closure: the seed is the
/// root of every router identity credential and is never named in a wider
/// scope than the single HKDF derivation that consumes it.
///
/// Fails over to `NoOutboundSecrets` rather than erroring when the router
/// identity cannot be loaded. The consequence is that every outproxy
/// credential field is refused at create/edit time — before any listener or
/// destination is allocated — rather than accepted and silently unusable.
///
/// Widens the return type to `RouterSecretOwner`, the supertrait that
/// adds the ELS2 consumer-credential domain. One derivation, one `Arc`, two
/// sealed domains: the composition root still derives the owner exactly once,
/// and a caller that only needs the outproxy half keeps an ordinary
/// `Arc<dyn OutboundSecretStore>` by upcasting.
pub fn build_outbound_secret_store(
    config: &Config,
) -> Arc<dyn i2pr_service_tunnels::outbound_secret::RouterSecretOwner> {
    let identity = IdentityStore::in_data_dir(&config.router.data_dir).load();
    let derived = identity.as_ref().ok().and_then(|bundle| {
        crate::outbound_secret::RouterBoundOutboundSecrets::from_router_identity(bundle).ok()
    });
    match derived {
        Some(store) => Arc::new(store),
        None => Arc::new(i2pr_service_tunnels::outbound_secret::NoOutboundSecrets),
    }
}

/// Whether the shared network product owner must come up for this configuration.
///
/// The destination-group product owns the one shared
/// `ServiceTunnelManager`, so it must exist whenever a service tunnel can
/// be created — including through the I2PControl control plane, which is
/// how an operator adds the *first* service tunnel to a router that has
/// none configured. The gate used to be "at least one startup
/// tunnel is enabled", which meant a control-created tunnel had no product
/// to be published through. I2PControl is disabled by default, so an
/// ordinary profile is unaffected. The shared owner also starts
/// for enabled router-network SAM, without eagerly creating service groups.
fn service_tunnels_active(config: &Config) -> bool {
    config.i2pcontrol.enabled
        || (config.sam.enabled
            && config.sam_product_mode == crate::config::SamProductMode::RouterNetwork)
        || config
            .service_tunnels
            .tunnels
            .tunnels
            .iter()
            .any(|tunnel| tunnel.enabled)
}

/// Stable identifier of the supervised SSU2 router service. The I2PControl
/// service depends on it, so the two must not drift
/// apart; [`register_ssu2_service`] registers this exact name.
const SSU2_SERVICE_NAME: &str = "ssu2-router";
/// Stable supervisor identifier for the controlled loopback NTCP2 owner.
const NTCP2_SERVICE_NAME: &str = "ntcp2-router";
// A signed placeholder is required by the runtime constructor before the
// socket exists. It is overwritten from the OS-reported endpoint before the
// service reports readiness or hands the owner to a product consumer.

/// Supervisor service name for the loopback router console.
const CONSOLE_SERVICE_NAME: &str = "router-console";

/// Supervisor service name for the managed-application manager child.
/// This service owns no listener: its "running" state is a live
/// `i2pr-appd` process that has completed the manager-protocol handshake over
/// the inherited anonymous transport.
const APP_RUNTIME_SERVICE_NAME: &str = "app-runtime";

/// Bounded restart budget for the managed-application manager child.
///
/// These are deliberately small and short. A manager that cannot start is
/// almost always a missing or mismatched sibling binary, which restarting
/// cannot fix, so the budget exists to absorb a transient spawn failure and
/// then degrade the feature rather than to keep hammering `exec`.
const APP_RUNTIME_RESTART_ATTEMPTS: u32 = 3;
const APP_RUNTIME_RESTART_INITIAL_DELAY: Duration = Duration::from_millis(250);
const APP_RUNTIME_RESTART_MAX_DELAY: Duration = Duration::from_secs(5);
/// Sustained-ready window after which the attempt counter may reset.
const APP_RUNTIME_RESTART_RESET: Duration = Duration::from_secs(300);

/// Stable identifiers of the remaining supervised services. They live in
/// one place so the readiness contract and the registered graph
/// cannot drift apart.
const LIFECYCLE_SERVICE_NAME: &str = "lifecycle";
const NETDB_BOOTSTRAP_SERVICE_NAME: &str = "netdb-bootstrap";
const SAM_SERVICE_NAME: &str = "sam-bridge";
const I2CP_SERVICE_NAME: &str = "i2cp-bridge";
const I2PCONTROL_SERVICE_NAME: &str = "i2pcontrol";
const ADDRESSBOOK_REFRESH_SERVICE_NAME: &str = "addressbook-refresh";
const SIGNED_NEWS_REFRESH_SERVICE_NAME: &str = "signed-news-refresh";
/// The supervised owner of the daemon's NetDB participation
/// state.
const NETDB_PARTICIPATION_SERVICE_NAME: &str = "netdb-participation";

/// Registers the supervised I2PControl HTTPS service in the supplied
/// builder. The factory captures the [`I2pControlServiceState`] so the
/// per-connection tokio tasks own Arc clones that share the same token
/// and throttle tables. I2PControl stays experimental,
/// loopback-by-default, and disabled by default with no plaintext
/// fallback.
fn register_i2pcontrol_service(
    builder: &mut i2pr_runtime::ServiceGraphBuilder,
    config: &Config,
    inspection: &Arc<InspectionHandles>,
    addressbook: &Arc<crate::addressbook::AddressBookManager>,
    manager: Arc<crate::service_tunnels::ServiceTunnelManager>,
) -> Result<(), DaemonError> {
    let i2pcontrol_config = config.i2pcontrol.clone();
    let address = i2pcontrol_config.bind_socket();
    // : the control state is built here over the **one**
    // shared manager the product layer also owns, with the store beneath
    // the router data dir. Construction touches only the filesystem;
    // definitions load and reconcile at service startup. A construction
    // failure fails the service fail-closed without touching the network.
    // One derived owner, handed to the control plane. The same
    // `Arc` reaches the per-tunnel runtimes through `control.outbound_secrets()`.
    let outbound_secrets = build_outbound_secret_store(config);
    let control =
        match i2pcontrol_tunnels::TunnelControlState::for_config(config, manager, outbound_secrets)
        {
            Ok(control) => Arc::new(control),
            Err(error) => {
                return Err(DaemonError::RuntimeSupervisorFailed(format!(
                    "failed to register I2PControl service: {error}"
                )));
            }
        };
    let inspection = Arc::clone(inspection);
    let addressbook = Arc::clone(addressbook);
    let mut spec = service_spec(
        I2PCONTROL_SERVICE_NAME,
        ServiceClassification::Optional,
        move |ctx| {
            let i2pcontrol_config = i2pcontrol_config.clone();
            let inspection = Arc::clone(&inspection);
            let addressbook = Arc::clone(&addressbook);
            let control = Arc::clone(&control);
            let cancellation = ctx.cancellation().clone();
            let children = ctx.children();
            let readiness = ctx.readiness();
            Box::pin(async move {
                let state = match I2pControlServiceState::new_with_inspection(
                    i2pcontrol_config,
                    inspection,
                ) {
                    Ok(state) => Arc::new(state),
                    Err(error) => {
                        let detail = i2pr_core::HealthDetail::new(format!(
                            "I2PControl service construction failed: {error}"
                        ))
                        .ok();
                        return i2pr_runtime::ServiceResult::Failed(
                            i2pr_core::ServiceFailure::new(
                                i2pr_core::ServiceFailureCategory::InvalidState,
                                detail,
                            ),
                        );
                    }
                };
                state.set_control_manager(Arc::clone(&control));
                state.set_addressbook_manager(Arc::clone(&addressbook));
                // Control startup runs before the listener binds so
                // restored tunnels are serving when the control plane
                // answers. Per-definition failures isolate; they never fail
                // the service. (This is the same phase
                // `I2pControlServiceState::run` performs; the composition
                // root inlines it so readiness can be signalled between the
                // bind and the serving phase.)
                let failures = control.startup(&children, &cancellation).await;
                for (name, reason) in failures {
                    tracing::warn!(tunnel = %name, reason = %reason, "control tunnel failed at startup");
                }
                control.spawn_idle_sweeper(&children, &cancellation);
                // Readiness after a successful bind, so a ready
                // I2PControl service provably owns a bound loopback socket.
                let token = cancellation.clone();
                let binder = Arc::clone(&state);
                bind_then_serve(
                    I2PCONTROL_SERVICE_NAME,
                    &readiness,
                    binder.bind(address),
                    |(listener, _bound_address)| async move {
                        match state.serve(listener, children, token).await {
                            Ok(()) => i2pr_runtime::ServiceResult::RequestedShutdown,
                            Err(error) => {
                                let detail = i2pr_core::HealthDetail::new(format!(
                                    "I2PControl serve failed: {error}"
                                ))
                                .ok();
                                i2pr_runtime::ServiceResult::Failed(i2pr_core::ServiceFailure::new(
                                    i2pr_core::ServiceFailureCategory::Internal,
                                    detail,
                                ))
                            }
                        }
                    },
                )
                .await
            })
        },
    );
    // The graph's default order is lexical, which starts
    // `i2pcontrol` before `ssu2`. The control state reconciles onto the
    // shared manager, so it must run after the product has prepared that
    // manager and installed the executable router delivery backend.
    // Declaring the dependency is only valid when SSU2 is actually
    // registered, so it is conditional on the same configuration.
    if config.ssu2.enabled {
        spec = spec.depends_on(ServiceName::new(SSU2_SERVICE_NAME).expect("valid service name"));
    }
    builder.register(spec).map_err(|e| {
        DaemonError::RuntimeSupervisorFailed(format!("failed to register I2PControl service: {e}"))
    })?;
    Ok(())
}
/// Registers the subscription-refresh worker. The manager owns
/// queue state and the narrow fetch capability; the daemon service owns
/// cadence and cancellation. Dropping an in-flight fetch cancels its
/// socket operation and releases the queue's active slot.
fn register_addressbook_refresh_service(
    builder: &mut i2pr_runtime::ServiceGraphBuilder,
    addressbook: &Arc<crate::addressbook::AddressBookManager>,
) -> Result<(), DaemonError> {
    let worker_name =
        ServiceName::new(ADDRESSBOOK_REFRESH_SERVICE_NAME).expect("valid service name");
    let manager = Arc::clone(addressbook);
    builder
        .register(ServiceSpec::new(
            worker_name,
            ServiceClassification::Optional,
            move |ctx| {
                let manager = Arc::clone(&manager);
                let cancellation = ctx.cancellation().clone();
                let readiness = ctx.readiness();
                Box::pin(async move {
                    if !manager.is_active() {
                        // An inactive subsystem is a real,
                        // named reason this worker cannot run. Failing
                        // loudly beats a service that quietly reports
                        // ready while owning no cadence.
                        let detail = i2pr_core::HealthDetail::new(
                            "address-book refresh service is not active",
                        )
                        .ok();
                        return i2pr_runtime::ServiceResult::Failed(
                            i2pr_core::ServiceFailure::new(
                                i2pr_core::ServiceFailureCategory::InvalidState,
                                detail,
                            ),
                        );
                    }
                    // Readiness means the cadence loop is running.
                    // It deliberately does not wait for a subscription fetch,
                    // which is remote, bounded, and failure-tolerant.
                    if let Err(failure) =
                        signal_running(ADDRESSBOOK_REFRESH_SERVICE_NAME, &readiness)
                    {
                        return failure;
                    }
                    loop {
                        let hours = manager.refresh_interval_hours().max(1);
                        tokio::select! {
                            _ = cancellation.cancelled() => break,
                            _ = tokio::time::sleep(Duration::from_secs(hours * 3600)) => {
                                let reason = i2pr_addressbook::RefreshReason::IntervalElapsed;
                                let _ = manager.enqueue_current_for_refresh(reason);
                                tokio::select! {
                                    _ = cancellation.cancelled() => {
                                        manager.release_refresh_after_cancel();
                                        break;
                                    },
                                    _ = manager.run_queued_fetches(reason) => {}
                                }
                            }
                            _ = manager.refresh_requested() => {
                                let reason = i2pr_addressbook::RefreshReason::SubscriptionsReplaced;
                                tokio::select! {
                                    _ = cancellation.cancelled() => {
                                        manager.release_refresh_after_cancel();
                                        break;
                                    },
                                    _ = manager.run_queued_fetches(reason) => {}
                                }
                            }
                        }
                    }
                    i2pr_runtime::ServiceResult::RequestedShutdown
                })
            },
        ))
        .map_err(|e| {
            DaemonError::RuntimeSupervisorFailed(format!(
                "failed to register address-book refresh service: {e}"
            ))
        })?;
    Ok(())
}

fn register_news_refresh_service(
    builder: &mut i2pr_runtime::ServiceGraphBuilder,
    config: &Config,
    inspection: &Arc<InspectionHandles>,
) -> Result<(), DaemonError> {
    use crate::addressbook_fetch::{BoundedContentFetcher, LoopbackProxyFetcher};

    let fetcher: Arc<dyn BoundedContentFetcher> = Arc::new(LoopbackProxyFetcher {
        host: config.news.proxy_host.to_string(),
        port: config.news.proxy_port,
    });
    let manager = Arc::new(crate::news::NewsManager::new(
        config.news.clone(),
        config.router.data_dir.clone(),
        fetcher,
    ));
    inspection.publish_news_manager(Arc::clone(&manager));
    let interval = config.news.refresh_interval;
    builder
        .register(service_spec(
            SIGNED_NEWS_REFRESH_SERVICE_NAME,
            ServiceClassification::Optional,
            move |ctx| {
                let manager = Arc::clone(&manager);
                let cancellation = ctx.cancellation().clone();
                let readiness = ctx.readiness();
                Box::pin(async move {
                    // Readiness means the refresh cadence loop is
                    // running. It deliberately does not wait for the first
                    // remote fetch, whose outcome is non-fatal by design.
                    if let Err(failure) =
                        signal_running(SIGNED_NEWS_REFRESH_SERVICE_NAME, &readiness)
                    {
                        return failure;
                    }
                    let _ = manager.refresh_once().await;
                    loop {
                        tokio::select! {
                            _ = cancellation.cancelled() => break,
                            _ = tokio::time::sleep(interval) => {
                                let _ = manager.refresh_once().await;
                            }
                        }
                    }
                    i2pr_runtime::ServiceResult::RequestedShutdown
                })
            },
        ))
        .map_err(|error| {
            DaemonError::RuntimeSupervisorFailed(format!(
                "failed to register signed-news refresh service: {error}"
            ))
        })?;
    Ok(())
}
/// The directory, under the router data directory, that holds the persisted
/// peer-profile projection.
const PROFILE_PROJECTION_DIRECTORY: &str = "peer-profiles";

/// The prefix of one persisted peer-profile projection file.
const PROFILE_PROJECTION_FILE_PREFIX: &str = "profile-projection-";

/// The suffix of one persisted peer-profile projection file.
const PROFILE_PROJECTION_FILE_SUFFIX: &str = ".txt";

/// The maximum number of directory entries the startup projection scan
/// examines.
///
/// The scan is bounded so a hostile or accidental directory cannot turn the
/// router's startup into an unbounded walk.
const PROFILE_PROJECTION_SCAN_LIMIT: usize = 64;

/// Returns the daemon's wall-clock reading in milliseconds.
fn wall_clock_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

/// Returns the local router's hash, or the null hash when the router has no
/// identity yet.
///
/// The null hash anchors the routing table at a fixed position. It is only
/// reachable before the router publishes an identity, and an empty table
/// cannot answer a lookup with it.
fn local_router_hash(bootstrap: Option<&Arc<Mutex<bootstrap::Bootstrap>>>) -> RouterHash {
    bootstrap
        .and_then(|bootstrap| bootstrap.lock().ok())
        .and_then(|bootstrap| bootstrap.local_hash())
        .unwrap_or_else(|| RouterHash::from_bytes([0u8; 32]))
}

/// The daemon's NetDB participation state.
///
/// The daemon owns one peer-profile store and one floodfill-indexed
/// routing table:
///
/// * the **participation owner** drives the profile maintenance cadence and
///   owns the persisted peer-profile projection;
/// * the **routing table** is a cache of derived state. The flat peer map
///   stays the **authority**: a table that cannot answer a key falls back
///   to today's selection, and every fallback is counted by reason.
///
/// Owns the composition of the NetDB tunnel-building coordinator
/// into the daemon's service graph, and that coordinator is **not** created
/// here: the coordinator waits on an external acquisition
/// contract. The shared consumer is built here so that the eventual
/// composition takes this exact `Arc` through
/// `NetDbTunnelCoordinator::with_routing_table`; until then the consumer is
/// reachable only from this crate.
struct NetDbParticipation {
    /// The shared peer-profile handle the maintenance owner drives.
    profiles: crate::netdb_participation::PeerParticipationHandle,
    /// The shared routing-table consumer the lookup path consults.
    routing_table: Arc<crate::netdb_participation::RoutingTableConsumer>,
    /// The live NetDB discovery spine. The owner starts an
    /// exploration on its existing cadence and hands the composed request
    /// to the transport owner.
    discovery: Arc<crate::netdb_participation::NetDbDiscoverySpine>,
    /// Whether the router runs exploratory lookups.
    ///
    /// This is `netdb.exploration_enabled`, and it was **never read**:
    /// the key was parsed, defaulted and cross-validated, and the
    /// exploration ran whenever the routing table was on. The switch now
    /// gates the exploratory request, exactly as the key's own doc
    /// comment says it should.
    exploration_enabled: bool,
    /// The number of projections the startup load applied.
    restored_projections: AtomicU32,
    /// The number of projections the startup load refused to apply.
    discarded_projections: AtomicU32,
    /// The NetDB's retention counters. The retention step is the
    /// **only** writer, so a count can never be attributed to a step that
    /// did not run.
    retention: Arc<crate::netdb_participation::NetDbRetentionCounters>,
    /// The number of times the routing table's population could
    /// not be read.
    ///
    /// The owner owns the number and the **source** increments it, so the
    /// count stays with the owner that owns the routing table. A refusal is
    /// a fact about **this router** -- it has no usable validated store --
    /// and it is never written into a peer's profile.
    population_refusals: AtomicU32,
}

impl NetDbParticipation {
    /// Builds the daemon's participation state.
    ///
    /// The routing table is a **cache**: it is populated from the daemon's
    /// own NetDB and it never removes a peer the flat store could serve.
    /// When the operator has not enabled the table the consumer is built
    /// disabled, so every request answers
    /// [`RoutingTableFallback::Disabled`](crate::netdb_participation::RoutingTableFallback::Disabled)
    /// and the lookup path falls back to the flat store exactly as it does
    /// today.
    fn new(config: &Config, local_hash: RouterHash, now_ms: u64) -> Self {
        let router_info =
            RouterInfoStoreConfig::new(config.netdb.max_records, config.netdb.max_encoded_bytes);
        let profile_store = ProfileStoreConfig {
            router_info,
            max_profiles: config
                .netdb
                .max_records
                .min(ProfileStoreConfig::default().max_profiles),
            ..ProfileStoreConfig::default()
        };
        let driver = crate::netdb_participation::RoutingTableDriver::new(
            local_hash,
            Date::from_millis(now_ms),
            crate::netdb_participation::RoutingTableConfig {
                table: BucketSetConfig {
                    max_entries: config.netdb.routing_table_max_entries,
                    max_bucket_size: config.netdb.routing_table_max_bucket_size,
                },
                exploration: ExplorationPolicy {
                    budget: ExplorationBudget {
                        max_peers: config.netdb.exploration_max_peers,
                        deadline_ms: config.netdb.exploration_deadline_ms,
                    },
                    ..ExplorationPolicy::default()
                },
                ..crate::netdb_participation::RoutingTableConfig::default()
            },
        );
        let routing_table = Arc::new(crate::netdb_participation::RoutingTableConsumer::new(
            driver,
            config.netdb.routing_table_enabled,
        ));
        // The discovery spine shares the **one** routing table with
        // the participation owner, so the table's preference and the
        // exploration's suggestions are the same state.
        let discovery = Arc::new(crate::netdb_participation::NetDbDiscoverySpine::new(
            Arc::clone(&routing_table),
            i2pr_netdb::LookupPolicy::default(),
        ));
        // ADR 0052: the spine carries the router's own hash as the
        // direct lookup's `from=self`. Without a live-session snapshot
        // the spine still refuses a lookup that has no reply path.
        discovery.set_direct_self_hash(Some(local_hash));
        Self {
            profiles: crate::netdb_participation::PeerParticipationHandle::new(
                crate::netdb_participation::PeerParticipationDriver::new(profile_store),
            ),
            routing_table,
            discovery,
            exploration_enabled: config.netdb.exploration_enabled,
            restored_projections: AtomicU32::new(0),
            discarded_projections: AtomicU32::new(0),
            population_refusals: AtomicU32::new(0),
            retention: Arc::new(crate::netdb_participation::NetDbRetentionCounters::default()),
        }
    }

    /// Starts the NetDB's retention cadence.
    ///
    /// The step runs under the service's child scope, so the task has an
    /// owner and a cancellation path, and it rides the **participation**
    /// maintenance period the router already configures rather than adding
    /// a second knob. It is started whenever the NetDB is enabled, which is
    /// independent of the routing table's switch.
    fn start_retention(
        self: &Arc<Self>,
        bootstrap: Option<&Arc<Mutex<bootstrap::Bootstrap>>>,
        children: &i2pr_runtime::ChildScope,
        period: Duration,
    ) {
        let bootstrap = bootstrap.cloned();
        let counters = Arc::clone(&self.retention);
        if let Err(error) = children.spawn(move |child_cancellation| async move {
            let exit = crate::netdb_participation::run_netdb_retention(
                bootstrap,
                counters,
                child_cancellation,
                period,
            )
            .await;
            match exit {
                crate::netdb_participation::NetDbRetentionExit::Cancelled => Ok(()),
                crate::netdb_participation::NetDbRetentionExit::InvalidPeriod => {
                    Err(i2pr_runtime::ChildTaskFailure::Explicit)
                }
            }
        }) {
            tracing::warn!(
                transition = "netdb_retention_spawn_refused",
                reason = %error,
                "the NetDB retention cadence could not be started"
            );
        }
    }

    /// Returns the NetDB's retention counters.
    fn retention_snapshot(&self) -> crate::netdb_participation::NetDbRetentionSnapshot {
        self.retention.snapshot()
    }

    /// Starts the participation owner.
    ///
    /// The owner applies the persisted projection when it is present and
    /// current, populates the routing table from the daemon's own NetDB,
    /// advances the driver's clock so the daily rotation can happen, and
    /// then runs the maintenance cadence under the service's child scope.
    /// Every step is bounded and local: none of them can fail the router's
    /// startup.
    fn start(
        self: &Arc<Self>,
        bootstrap: Option<&Arc<Mutex<bootstrap::Bootstrap>>>,
        projection_directory: &Path,
        children: &i2pr_runtime::ChildScope,
        period: Duration,
        lifecycle: crate::service_lifecycle::ServiceLifecycleController,
    ) {
        let now_ms = wall_clock_ms();
        // Apply the persisted projection when it is present and
        // current; discard it otherwise.
        self.load_projection(projection_directory, now_ms);
        // Advance the driver's clock first, so every peer the table holds
        // is indexed with today's date and the daily rotation can happen.
        self.routing_table.advance_time(now_ms);
        // Populate the routing table from the daemon's own NetDB.
        // The source releases the router's NetDB lock before the
        // population's read returns, so the indexing holds no NetDB lock.
        let population = crate::netdb_participation::ValidatedStorePopulationSource::new(
            bootstrap,
            &self.population_refusals,
        );
        self.populate_routing_table(&population, &[]);
        // Feed the peer-profile store from the daemon's own
        // NetDB, so the exploratory build driver's selection has the
        // router's real peer population to draw from.
        self.learn_bootstrap_peers(bootstrap, now_ms);

        // The profile maintenance owner runs on the configured cadence under
        // the service's child scope, so the task has an owner and a
        // cancellation path.
        let profiles = self.profiles.clone();
        if let Err(error) = children.spawn(move |child_cancellation| async move {
            let exit = crate::netdb_participation::run_profile_maintenance(
                profiles,
                child_cancellation,
                period,
            )
            .await;
            match exit {
                crate::netdb_participation::ProfileMaintenanceExit::Cancelled => Ok(()),
                crate::netdb_participation::ProfileMaintenanceExit::InvalidPeriod => {
                    Err(i2pr_runtime::ChildTaskFailure::Explicit)
                }
            }
        }) {
            tracing::warn!("the NetDB participation maintenance owner was not registered: {error}");
        }

        // The routing-table owner runs on the same cadence: it refreshes the
        // table from the daemon's own NetDB, advances the table's clock so
        // the daily rotation can happen, and persists the peer-profile
        // projection.
        let participation = Arc::clone(self);
        let bootstrap = bootstrap.cloned();
        let projection_directory = projection_directory.to_path_buf();
        if let Err(error) = children.spawn(move |child_cancellation| async move {
            let mut ticker = tokio::time::interval(period);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    biased;
                    _ = child_cancellation.cancelled() => return Ok(()),
                    _ = ticker.tick() => {
                        let now_ms = wall_clock_ms();
                        // The clock moves first, so the peers the table
                        // holds are indexed with today's date.
                        participation.routing_table.advance_time(now_ms);
                        tracing::info!(
                            routing_table_len = participation.routing_table.len(),
                            "netdb participation tick"
                        );
                        // The owner advances the discovery spine
                        // on its existing cadence. The composed request
                        // waits in a bounded slot for the transport owner.
                        participation.drive_discovery(bootstrap.as_ref(), now_ms, &lifecycle);
                        let population =
                            crate::netdb_participation::ValidatedStorePopulationSource::new(
                                bootstrap.as_ref(),
                                &participation.population_refusals,
                            );
                        participation.populate_routing_table(&population, &[]);
                        participation.persist_projection(&projection_directory, now_ms);
                    }
                }
            }
        }) {
            tracing::warn!("the NetDB routing-table owner was not registered: {error}");
        }
    }

    /// Advances the live NetDB discovery spine.
    ///
    /// The spine's cycle is bounded and one step at a time:
    ///
    /// 1. a RouterInfo-kind lookup that is in flight is awaited;
    /// 2. an exploration that is in flight is awaited;
    /// 3. a named peer an earlier exploration found is resolved;
    /// 4. otherwise a new exploration starts.
    ///
    /// The order is not arbitrary. An exploration's answer is peer
    /// **hashes**, and a hash the router cannot resolve is a name, not a
    /// peer: so the resolution is the enabling half, and the exploration
    /// that produces names to resolve comes first in the cycle.
    ///
    /// The composed request waits in a bounded slot for the transport
    /// owner. A request that is still waiting when the next request starts
    /// is dropped: the owner never queues without bound.
    ///
    /// The exploration needs an **inbound** exploratory tunnel to take the
    /// reply. When the router holds none, the request is refused and the
    /// refusal is counted by the spine.
    fn drive_discovery(
        &self,
        bootstrap: Option<&Arc<Mutex<bootstrap::Bootstrap>>>,
        now_ms: u64,
        lifecycle: &crate::service_lifecycle::ServiceLifecycleController,
    ) {
        self.discovery.advance_time(now_ms);
        if !lifecycle.admission_open() {
            let _ = self.discovery.take_dispatch();
            return;
        }
        let Some(bootstrap) = bootstrap else {
            return;
        };
        drive_live_discovery(
            &self.discovery,
            bootstrap,
            self.exploration_enabled,
            self.routing_table.len(),
            now_ms,
        );
    }
}

/// Starts the next discovery step when none is in flight.
///
/// The maintenance tick and the transport tick both call this. The
/// spine's drive gate makes the two calls one step: a lookup the wire
/// has not answered is left alone, and an idle cycle composes at most
/// one request.
pub(crate) fn drive_live_discovery(
    discovery: &crate::netdb_participation::NetDbDiscoverySpine,
    bootstrap: &std::sync::Mutex<bootstrap::Bootstrap>,
    exploration_enabled: bool,
    routing_table_len: usize,
    now_ms: u64,
) {
    let Ok(_drive) = discovery.lock_drive() else {
        return;
    };
    let Ok(bootstrap) = bootstrap.lock() else {
        return;
    };
    // One RouterInfo-kind resolution at a time: a request the wire has
    // not answered yet is awaited, never replaced. An exploration is a
    // separate state machine and may stay in flight beside it.
    if discovery.resolution_in_flight() {
        return;
    }
    let store = bootstrap.store();
    // A peer test's requested helper is resolved first, ahead of the
    // exploration's named peers and even while an exploration is in
    // flight.
    if let Some(target) = discovery.targeted_resolution_target(store) {
        start_peer_resolution(discovery, store, target, routing_table_len, now_ms);
        return;
    }
    // An exploration in flight is awaited before another named peer is
    // resolved or a new exploration starts.
    if discovery.exploration_in_flight() {
        return;
    }
    // Resolve a named peer an earlier exploration found. The router
    // asks a floodfill it already knows for that peer's record.
    if let Some(target) = discovery.pending_resolution_target(store) {
        start_peer_resolution(discovery, store, target, routing_table_len, now_ms);
        return;
    }
    // The exploratory request is the operator's to switch.
    // The switch gates the exploratory request only. RouterInfo-kind
    // resolution above stays live, so the routing table keeps its reader.
    if !exploration_enabled {
        return;
    }
    // Start an exploration. The request is an exploratory
    // DatabaseLookup whose key is a fresh random search key. It is
    // addressed directly to the floodfill being asked.
    let mut bytes = [0_u8; 32];
    if i2pr_crypto::OsRng.try_fill_bytes(&mut bytes).is_err() {
        return;
    }
    let search_key = RouterHash::from_hash(i2pr_proto::Hash::from_bytes(bytes));
    let routing_key = match i2pr_netdb::daily_routing_key(&search_key, Date::from_millis(now_ms)) {
        Ok(hash) => RouterHash::from_hash(hash),
        Err(_) => return,
    };
    let dispatch = discovery.begin_exploration(store, search_key, routing_key, None);
    match &dispatch {
        crate::netdb_participation::DiscoveryDispatch::Send { peer, .. } => {
            tracing::info!(
                exploratory_lookup_sent = true,
                peer_hash_prefix = %ntcp2_inbound_log::peer_hash_prefix(peer.as_bytes()),
                search_key_prefix = %ntcp2_inbound_log::peer_hash_prefix(search_key.as_bytes()),
                "exploratory DatabaseLookup sent"
            );
        }
        crate::netdb_participation::DiscoveryDispatch::NeedsReplyPath { .. } => {
            tracing::info!(
                reason = "no-reply-path",
                routing_table_len,
                "exploratory DatabaseLookup refused"
            );
        }
        crate::netdb_participation::DiscoveryDispatch::Terminal { final_state, .. } => {
            tracing::info!(
                reason = ?final_state,
                routing_table_len,
                reply_path_present = discovery.reply_path().is_some(),
                "exploratory DatabaseLookup refused"
            );
        }
    }
    discovery.set_dispatch(dispatch);
}

/// Starts one RouterInfo-kind resolution and records its dispatch.
fn start_peer_resolution(
    discovery: &crate::netdb_participation::NetDbDiscoverySpine,
    store: &RouterInfoStore,
    target: RouterHash,
    routing_table_len: usize,
    now_ms: u64,
) {
    let routing_key = match i2pr_netdb::daily_routing_key(&target, Date::from_millis(now_ms)) {
        Ok(hash) => RouterHash::from_hash(hash),
        Err(_) => return,
    };
    let dispatch = discovery.begin_peer_resolution(store, target, routing_key, None);
    match &dispatch {
        crate::netdb_participation::DiscoveryDispatch::Send { .. } => {}
        crate::netdb_participation::DiscoveryDispatch::Terminal { final_state, .. } => {
            tracing::info!(
                reason = "terminal",
                final_state = final_state.label(),
                routing_table_len,
                "RouterInfo lookup not started"
            );
        }
        other => {
            tracing::info!(
                reason = dispatch_reason(other),
                routing_table_len,
                "RouterInfo lookup not started"
            );
        }
    }
    discovery.set_dispatch(dispatch);
}

fn dispatch_reason(dispatch: &crate::netdb_participation::DiscoveryDispatch) -> &'static str {
    match dispatch {
        crate::netdb_participation::DiscoveryDispatch::Send { .. } => "send",
        crate::netdb_participation::DiscoveryDispatch::NeedsReplyPath { .. } => "no-reply-path",
        crate::netdb_participation::DiscoveryDispatch::Terminal { .. } => "terminal",
    }
}

impl NetDbParticipation {
    /// Returns the live NetDB discovery spine.
    ///
    /// The composition root hands this exact spine to the product, so the
    /// product's tick delivers the request the owner composes and the two
    /// owners share **one** routing table.
    pub(crate) fn discovery(&self) -> Arc<crate::netdb_participation::NetDbDiscoverySpine> {
        Arc::clone(&self.discovery)
    }

    /// Populates the routing table from the daemon's own NetDB.
    ///
    /// Every validated floodfill the NetDB holds is indexed with **its own
    /// signed evidence**. A peer whose own record does not advertise `f` is
    /// refused: the table never accepts one peer's advertisement of another
    /// as evidence for it.
    ///
    /// The population is read through a **source**, and the read is
    /// one self-contained read whose guard is released before it returns. The
    /// indexing therefore happens with **no** NetDB lock held, so the router's
    /// NetDB lock never wraps the routing table's own mutex.
    ///
    /// A peer a verified floodfill *suggested* is indexed as a suggestion,
    /// never as signed evidence: the suggesting peer must itself be indexed
    /// with signed evidence, or the table refuses the suggestion. The daemon
    /// has no suggestion source yet — the exploration is not
    /// composed into the service graph — so the list is empty. The rule is
    /// enforced here so that a suggestion is never mistaken for evidence
    /// when that source arrives.
    fn populate_routing_table(
        &self,
        source: &dyn crate::netdb_participation::RoutingTablePopulationSource,
        suggestions: &[(RouterHash, RouterHash)],
    ) {
        // The read is taken through the source, and the source
        // releases the router's NetDB lock **before the read returns**. The
        // indexing below therefore runs with **no** NetDB lock held, and the
        // router's NetDB lock never wraps the routing table's own mutex.
        let Ok(advertisers) = source.advertisers() else {
            // The source counted this refusal under its own reason, in the
            // counter this owner handed it. The population is not skipped
            // silently, and no NetDB lock is held here.
            return;
        };
        for peer in &advertisers {
            self.routing_table.index(peer);
        }
        for (peer, from) in suggestions {
            self.routing_table.index_suggested(*peer, from);
        }
    }

    /// Feeds the peer-profile store from the daemon's own NetDB.
    ///
    /// The exploratory build driver selects its peers through this store, so
    /// the store must hold the router's **real** peer population. The
    /// records come from the bootstrap snapshot — the same population the
    /// routing table is populated from — so the driver's selection and its
    /// peer-material resolver can never disagree about which peer exists.
    ///
    /// The snapshot is the bounded one the bootstrap already publishes, and
    /// the batch is learned with **one** receipt, so a large NetDB cannot
    /// churn the bounded receipt log.
    fn learn_bootstrap_peers(
        &self,
        bootstrap: Option<&Arc<Mutex<bootstrap::Bootstrap>>>,
        now_ms: u64,
    ) {
        let Some(bootstrap) = bootstrap else {
            return;
        };
        // The snapshot is taken under the bootstrap's lock and the batch is
        // learned outside it, so the two locks are never held at once.
        let records = {
            let Ok(bootstrap) = bootstrap.lock() else {
                return;
            };
            bootstrap.validated_router_info_snapshot()
        };
        self.profiles.with(|profiles| {
            profiles.advance_time(now_ms);
            profiles.learn_all(records);
        });
    }

    /// Loads the persisted peer-profile projection at startup.
    ///
    /// A projection is applied only when it is **present** and
    /// **current**: it must name the current UTC day and it must decode. A
    /// corrupt projection, an oversized projection, or one built for a
    /// different UTC day is **discarded and counted**; it is never applied,
    /// and it never fails the router's startup.
    fn load_projection(&self, directory: &Path, now_ms: u64) {
        let Some(today) = projection_day(now_ms) else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.take(PROFILE_PROJECTION_SCAN_LIMIT) {
            let Ok(entry) = entry else {
                continue;
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(day) = projection_day_of(name) else {
                continue;
            };
            if day == today {
                self.apply_projection(&entry.path());
            } else {
                // A projection built for another UTC day is stale: it is
                // discarded and counted, and it is never applied.
                self.discard_projection("stale-day");
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// Applies one persisted projection, or discards and counts it.
    fn apply_projection(&self, path: &Path) {
        let Ok(bytes) = read_bounded(path, i2pr_netdb::DEFAULT_MAX_PROJECTION_BYTES) else {
            self.discard_projection("unreadable");
            return;
        };
        let outcome = self
            .profiles
            .with(|driver| driver.load_projection(&bytes))
            .unwrap_or(
                crate::netdb_participation::ProjectionLoadOutcome::Discarded {
                    reason: "unavailable",
                },
            );
        match outcome {
            crate::netdb_participation::ProjectionLoadOutcome::Restored { .. } => {
                self.restored_projections.fetch_add(1, Ordering::Relaxed);
            }
            crate::netdb_participation::ProjectionLoadOutcome::Discarded { reason } => {
                self.discard_projection(reason);
            }
        }
    }

    /// Counts one projection the startup load refused to apply.
    ///
    /// The driver keeps its own decode-failure counter; this counter is the
    /// daemon's own view of **every** projection the startup load refused,
    /// whichever layer refused it.
    fn discard_projection(&self, reason: &'static str) {
        self.discarded_projections.fetch_add(1, Ordering::Relaxed);
        tracing::warn!("a persisted peer-profile projection was discarded: {reason}");
    }

    /// Persists the peer-profile projection for the current UTC day.
    ///
    /// The bytes are the store's own bounded encoding: the daemon adds no
    /// framing of its own. The projection is written to a temporary file and
    /// renamed into place, so a reader never sees a half-written
    /// projection.
    fn persist_projection(&self, directory: &Path, now_ms: u64) {
        let Some(day) = projection_day(now_ms) else {
            return;
        };
        let Some(bytes) = self
            .profiles
            .with(|driver| driver.encode_projection().ok())
            .flatten()
        else {
            return;
        };
        if bytes.len() > i2pr_netdb::DEFAULT_MAX_PROJECTION_BYTES {
            return;
        }
        if std::fs::create_dir_all(directory).is_err() {
            return;
        }
        let path = directory.join(format!(
            "{PROFILE_PROJECTION_FILE_PREFIX}{day}{PROFILE_PROJECTION_FILE_SUFFIX}"
        ));
        let temporary = directory.join(format!(
            "{PROFILE_PROJECTION_FILE_PREFIX}{day}{PROFILE_PROJECTION_FILE_SUFFIX}.tmp"
        ));
        if std::fs::write(&temporary, &bytes).is_err() {
            return;
        }
        if std::fs::rename(&temporary, &path).is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
    }

    /// Reports the participation counters when the owner stops.
    fn report(&self) {
        let counters = self.routing_table.counters();
        // The retention counts are the owner's, so they are
        // reported with the owner's other counts. A pass that could not run
        // is a count, never a silent skip.
        let retention = self.retention_snapshot();
        tracing::info!(
            "NetDB participation owner stopped: restored_projections={} discarded_projections={} population_refusals={} routing_table_answered={} routing_table_fell_back={} retention_runs={} retention_removed={} retention_unavailable={} retention_not_applicable={}",
            self.restored_projections.load(Ordering::Relaxed),
            self.discarded_projections.load(Ordering::Relaxed),
            self.population_refusals.load(Ordering::Relaxed),
            counters.answered,
            counters.fell_back(),
            retention.runs,
            retention.removed,
            retention.unavailable,
            retention.not_applicable,
        );
    }
}

/// Exports the router's own signed RouterInfo for an out-of-band peer handoff.
///
/// A two-host private-LAN qualification run has no floodfill to
/// publish the router's record to, and the SSU2 publication path is
/// loopback-clamped by design, so the record reaches the peer the way a lab
/// handoff always does: the operator copies a file.
///
/// The file is written under **the name the peer's cache loader requires**,
/// which is the lowercase hexadecimal router hash: the loader derives its
/// expected key from the filename (`crates/i2pr-netdb-persist/src/cache_loader.rs`),
/// so a record under any other name is refused as a key mismatch. Writing the
/// hash here means the operator's step is a copy, and the name is not
/// re-derived by hand.
///
/// The path is `<data_dir>/export/`. It is deliberately **not**
/// `netdb/routers/`: that directory is the cache the router loads into its own
/// store at startup, and a router that found itself there would hold its own
/// record as a peer.
///
/// Returns `None` when the record carries no derivable hash, which is a
/// local, counted condition rather than a failure of the export.
///
/// Public because the lane (`tests/router_info_export.rs`) is an
/// integration test: it must exercise the **same** helper production calls,
/// not a re-implementation of the naming rule. The helper opens no socket,
/// reads no configuration and touches nothing outside `data_dir`.
pub fn export_local_router_info(
    data_dir: &std::path::Path,
    encoded: &[u8],
) -> std::io::Result<Option<(String, std::path::PathBuf)>> {
    let Ok(router_info) = i2pr_proto::RouterInfo::decode(encoded, encoded.len()) else {
        return Ok(None);
    };
    let Ok(hash) = i2pr_netdb::router_hash(router_info.router_identity()) else {
        return Ok(None);
    };
    let mut hex = String::with_capacity(64);
    for byte in hash.as_bytes() {
        hex.push_str(&format!("{byte:02x}"));
    }
    let directory = data_dir.join("export");
    std::fs::create_dir_all(&directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))?;
    }
    let path = directory.join(&hex);
    std::fs::write(&path, encoded)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(Some((hex, path)))
}

/// Returns the UTC day key of one instant, as `yyyyMMdd`.
///
/// The key is the routing table's own daily rotation key, so a projection
/// and the table agree on what "today" is.
fn projection_day(now_ms: u64) -> Option<String> {
    let key = i2pr_netdb::format_daily_key(Date::from_millis(now_ms)).ok()?;
    String::from_utf8(key.to_vec()).ok()
}

/// Returns the UTC day a projection file name names, if it names one.
fn projection_day_of(name: &str) -> Option<String> {
    let day = name
        .strip_prefix(PROFILE_PROJECTION_FILE_PREFIX)?
        .strip_suffix(PROFILE_PROJECTION_FILE_SUFFIX)?;
    if day.len() == 8 && day.bytes().all(|byte| byte.is_ascii_digit()) {
        Some(day.to_owned())
    } else {
        None
    }
}

/// Reads at most `maximum` bytes from one file.
///
/// A file larger than the ceiling is refused rather than read: the
/// projection is a bounded cache, and an oversized file is a hostile input.
fn read_bounded(path: &Path, maximum: usize) -> std::io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let limit = u64::try_from(maximum).unwrap_or(u64::MAX).saturating_add(1);
    let mut reader = file.take(limit);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Registers the supervised NetDB participation owner.
///
/// The service is `Optional` and carries
/// [`i2pr_core::StartupRequirement::Optional`]: a participation owner that
/// cannot start degrades the routing table's feature and nothing else. The
/// router still starts and still serves.
///
/// When `netdb.routing_table_enabled` is `false` — the default — the owner
/// is deliberately **inert**: it populates nothing, it ticks nothing, and
/// the shared consumer answers every request with
/// [`RoutingTableFallback::Disabled`](crate::netdb_participation::RoutingTableFallback::Disabled),
/// so the lookup path falls back to the flat store exactly as it does today.
fn register_netdb_participation_service(
    builder: &mut i2pr_runtime::ServiceGraphBuilder,
    config: &Config,
    bootstrap: Option<Arc<Mutex<bootstrap::Bootstrap>>>,
    participation: Arc<NetDbParticipation>,
    lifecycle: crate::service_lifecycle::ServiceLifecycleController,
) -> Result<(), DaemonError> {
    let enabled = config.netdb.routing_table_enabled;
    // Retention is a property of holding a NetDB, so its switch is
    // the NetDB's own and **not** the routing table's.
    let netdb_retention_enabled = config.netdb.enabled;
    let period = Duration::from_millis(config.netdb.participation_maintenance_period_ms);
    let projection_directory = config.router.data_dir.join(PROFILE_PROJECTION_DIRECTORY);
    builder
        .register(
            service_spec(
                NETDB_PARTICIPATION_SERVICE_NAME,
                ServiceClassification::Optional,
                move |ctx| {
                    let participation = Arc::clone(&participation);
                    let bootstrap = bootstrap.clone();
                    let projection_directory = projection_directory.clone();
                    let lifecycle = lifecycle.clone();
                    let cancellation = ctx.cancellation().clone();
                    let readiness = ctx.readiness();
                    let children = ctx.children();
                    Box::pin(async move {
                        // Readiness contract: readiness means the
                        // participation owner is running. It deliberately
                        // does not wait for the first maintenance pass, the
                        // first table population, or the projection load:
                        // each is bounded, local and failure-tolerant.
                        if let Err(failure) =
                            signal_running(NETDB_PARTICIPATION_SERVICE_NAME, &readiness)
                        {
                            return failure;
                        }
                        if enabled {
                            participation.start(
                                bootstrap.as_ref(),
                                &projection_directory,
                                &children,
                                period,
                                lifecycle,
                            );
                        }
                        // The router's retention policy is a
                        // property of holding a NetDB, not of the routing
                        // table. The step runs whenever the NetDB does, so a
                        // router that runs no service-tunnel group still
                        // turns its peer knowledge over instead of refusing
                        // every new peer for ever once its store is full.
                        // The routing table, the exploration job, the
                        // profile feed and the discovery spine keep their
                        // own switches: this does not make the router's
                        // ability to *use* its NetDB the condition of its
                        // ability to *forget*.
                        if netdb_retention_enabled {
                            participation.start_retention(bootstrap.as_ref(), &children, period);
                        }
                        cancellation.cancelled().await;
                        participation.report();
                        i2pr_runtime::ServiceResult::RequestedShutdown
                    })
                },
            )
            .startup_requirement(i2pr_core::StartupRequirement::Optional),
        )
        .map_err(|error| {
            DaemonError::RuntimeSupervisorFailed(format!(
                "failed to register NetDB participation service: {error}"
            ))
        })?;
    Ok(())
}

/// Serving-NetDB record age ceiling for the normal path (mirrors the
/// controlled coordinator default).
const NORMAL_FLOODFILL_MAX_RECORD_AGE_MS: u64 = 60 * 60 * 1000;
/// Bounded drain for one normal withdrawal.
const NORMAL_FLOODFILL_DRAIN_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum authenticated router messages waiting for the shared product owner.
const NORMAL_ROUTER_INGRESS_CAPACITY: usize = 128;

struct ClearDualRouterInfoOnDrop(tokio::sync::watch::Sender<Option<Arc<Vec<u8>>>>);

impl Drop for ClearDualRouterInfoOnDrop {
    fn drop(&mut self) {
        let _ = self.0.send(None);
    }
}
static NEXT_NTCP2_LINK_GENERATION: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);

fn allocate_ntcp2_link_generation() -> Option<u64> {
    NEXT_NTCP2_LINK_GENERATION
        .fetch_update(
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
            |current| current.checked_add(1),
        )
        .ok()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AuthenticatedRouterTransport {
    Ntcp2,
    Ssu2,
}

/// A bounded, authenticated message handed from a transport owner to the
/// normal router product. The NTCP2 byte lease follows its payload until the
/// product finishes processing it.
#[derive(Debug)]
pub(crate) struct AuthenticatedRouterIngress {
    transport: AuthenticatedRouterTransport,
    inbound: i2pr_runtime::Ssu2InboundI2np,
    _byte_lease: Option<i2pr_core::ResourceLease>,
}

#[derive(Clone)]
struct Ntcp2IngressOwner {
    sender: tokio::sync::mpsc::Sender<AuthenticatedRouterIngress>,
    byte_budget: i2pr_core::ResourceBudget,
    delivery: crate::router_i2np::Ntcp2RouterDeliveryRegistry,
}

struct FloodfillEvaluationContext<'a> {
    data_dir: &'a std::path::Path,
    config_path: Option<&'a std::path::Path>,
    controlled_profile: bool,
    /// May the router publish its own bound SSU2 address?
    bound_address_publishable: bool,
    controlled_ntcp2_endpoint: Option<std::net::SocketAddr>,
    local_router_info: &'a tokio::sync::watch::Sender<Option<Arc<Vec<u8>>>>,
    inspection: &'a Arc<InspectionHandles>,
    /// The router's participation posture, computed once from the
    /// settled bootstrap snapshot. `netdb_ready` is derived from it, so the
    /// floodfill role cannot be claimed while the validated peer set is
    /// empty.
    participation: bootstrap::ParticipationPosture,
    /// Shared shaper for the controlled capacity gate.
    /// `None` preserves the legacy classless controlled form.
    bandwidth: Option<i2pr_runtime::BandwidthGovernor>,
    /// Configured shared-capacity fraction feeding class derivation.
    bandwidth_share_percent: u8,
}

/// Runs one bounded evaluation tick for the router-owned
/// floodfill state: re-reads operator intent, gathers live signals,
/// evaluates, and applies the resulting step. Status output is
/// categorical (requested intent, effective role, reason labels); no
/// peer identifiers, addresses, or key material are logged.
async fn run_floodfill_evaluation(
    state: &mut crate::floodfill::FloodfillServiceState,
    handle: &crate::router_i2np::Ssu2DaemonHandle,
    bundle: &RouterIdentityBundle,
    context: FloodfillEvaluationContext<'_>,
    cancellation: &i2pr_runtime::CancellationToken,
) {
    let FloodfillEvaluationContext {
        data_dir,
        config_path,
        controlled_profile,
        bound_address_publishable,
        controlled_ntcp2_endpoint,
        local_router_info,
        inspection,
        participation,
        bandwidth,
        bandwidth_share_percent,
    } = context;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0);
    if let Some(path) = config_path {
        // The file is a few kilobytes and this runs every 30 s; a
        // blocking read keeps the daemon's Tokio feature surface
        // unchanged.
        match std::fs::read_to_string(path) {
            Ok(text) => match state.refresh_intent(&text) {
                Ok(true) => tracing::info!(
                    requested = state.intent(),
                    "floodfill operator intent changed; next tick applies it"
                ),
                Ok(false) => {}
                Err(_) => tracing::warn!(
                    "floodfill config re-read failed to parse; keeping previous intent"
                ),
            },
            Err(_) => {
                tracing::warn!("floodfill config re-read failed to read; keeping previous intent")
            }
        }
    }
    let material = handle.service().publication_material(now_ms).ok();
    let _ = state.maintenance_tick(
        now_ms,
        NORMAL_FLOODFILL_MAX_RECORD_AGE_MS,
        crate::floodfill::MAX_FLOODFILL_MAINTENANCE_BATCH,
    );
    let readiness = crate::floodfill::NormalReadiness {
        material: material.as_ref(),
        // The operator's own statement that this host is directly
        // reachable at its bind. The runtime is the authority on whether the
        // address may be published; this only says whether the floodfill role
        // may accept the runtime's answer.
        bound_address_publishable,
        wall_now_ms: now_ms,
        // The serving NetDB passed persistence revalidation in the
        // bootstrap pipeline **and** holds at least one validated peer. The
        // second half is the participation precondition: a router with an
        // empty NetDB cannot serve a floodfill request for anyone, so it may
        // not claim the role.
        netdb_ready: participation.is_claimable(),
        storage_ready: std::fs::metadata(data_dir).is_ok(),
        // This tick just ran the maintenance batch above.
        maintenance_ready: true,
        resource_headroom: state.check_headroom(),
        clock_sane: crate::floodfill::is_sane_wall_ms(now_ms),
        supervision_healthy: !cancellation.is_cancelled(),
    };
    let dual_router_info = local_router_info.borrow().clone();
    let step = if controlled_profile {
        state.evaluate_controlled_loopback(&readiness, dual_router_info.is_some())
    } else {
        state.evaluate(&readiness)
    };
    match step {
        crate::floodfill::FloodfillServiceStep::Idle => {}
        crate::floodfill::FloodfillServiceStep::Activate => {
            // The capacity gate is issued fresh per tick so a
            // replaced or degraded shaper cannot lend a stale class.
            let capacity_eligibility = bandwidth.as_ref().and_then(|governor| {
                crate::bandwidth_eligibility::CapacityEligibility::issue(
                    Some(governor),
                    bandwidth_share_percent,
                )
            });
            let activation = if controlled_profile {
                match dual_router_info.clone() {
                    Some(info) => match controlled_ntcp2_endpoint {
                        Some(endpoint) => {
                            state
                                .apply_controlled_dual_activation(
                                    handle,
                                    bundle,
                                    info.as_ref(),
                                    endpoint,
                                    &readiness,
                                    cancellation,
                                    capacity_eligibility.as_ref(),
                                    bandwidth.as_ref(),
                                )
                                .await
                        }
                        None => Err(crate::floodfill::NormalActivationError::InvalidConfig),
                    },
                    None => Err(crate::floodfill::NormalActivationError::InvalidConfig),
                }
            } else {
                state
                    .apply_activation(handle, bundle, &readiness, cancellation)
                    .await
            };
            // Below-floor tiers publish the addressed non-floodfill
            // form exactly once instead of the floodfill activation.
            // The role coordinator stays untouched; nothing is
            // withdrawn later because nothing was advertised.
            if controlled_profile
                && !state.controlled_tiered_addressed_published()
                && let Err(crate::floodfill::NormalActivationError::TierBelowFloodfillFloor(class)) =
                    activation
            {
                let tiered = match dual_router_info.clone() {
                    Some(info) => {
                        match crate::floodfill::FloodfillServiceState::decode_controlled_dual_addresses(
                            info.as_ref(),
                        ) {
                            Ok(addresses) => match controlled_ntcp2_endpoint {
                                Some(endpoint) => state.publish_controlled_tiered_addressed(
                                    handle,
                                    bundle,
                                    addresses,
                                    class,
                                    now_ms,
                                    endpoint,
                                ),
                                None => Err(
                                    crate::floodfill::NormalActivationError::InvalidConfig,
                                ),
                            },
                            Err(error) => Err(error),
                        }
                    }
                    None => Err(crate::floodfill::NormalActivationError::InvalidConfig),
                };
                match tiered {
                    Ok(encoded) => {
                        if let Ok(info_b64) = i2pr_netdb::encode_router_info(&encoded)
                            && inspection
                                .publish_local_router_info_b64(info_b64.trim_end_matches('='))
                                .is_err()
                        {
                            tracing::warn!(
                                "tiered addressed RouterInfo inspection publication rejected"
                            );
                        }
                        let _ = local_router_info.send(Some(Arc::new(encoded)));
                        tracing::info!(
                            requested = true,
                            role = "Addressed",
                            tier = %class.as_capability(),
                            "controlled tiered addressed RouterInfo published without floodfill role"
                        );
                    }
                    Err(error) => tracing::warn!(
                        requested = true,
                        role = "Failed",
                        reason = %error,
                        "controlled tiered addressed publication failed closed"
                    ),
                }
            } else {
                match activation {
                    Ok(encoded) => {
                        if controlled_profile {
                            match i2pr_netdb::encode_router_info(&encoded) {
                                Ok(info_b64) => match inspection
                                    .publish_local_router_info_b64(info_b64.trim_end_matches('='))
                                {
                                    Ok(()) => tracing::info!(
                                        router_info_bytes = encoded.len(),
                                        "controlled floodfill RouterInfo inspection snapshot published"
                                    ),
                                    Err(error) => tracing::warn!(
                                        reason = %error,
                                        "controlled floodfill RouterInfo inspection publication rejected"
                                    ),
                                },
                                Err(error) => tracing::warn!(
                                    reason = %error,
                                    "controlled floodfill RouterInfo base64 encoding failed"
                                ),
                            }
                            let _ = local_router_info.send(Some(Arc::new(encoded)));
                        }
                        tracing::info!(
                            requested = true,
                            role = "Active",
                            "floodfill qualification activated"
                        );
                    }
                    Err(error) => tracing::warn!(
                        requested = true,
                        role = "Failed",
                        reason = %error,
                        "normal floodfill activation failed closed"
                    ),
                }
            }
        }
        crate::floodfill::FloodfillServiceStep::Withdraw => {
            let dual_transport_available = dual_router_info.is_some();
            match state
                .apply_withdrawal(
                    handle,
                    bundle,
                    crate::floodfill::FloodfillWithdrawalContext {
                        wall_now_ms: now_ms,
                        drain_timeout: NORMAL_FLOODFILL_DRAIN_TIMEOUT,
                        max_record_age_ms: NORMAL_FLOODFILL_MAX_RECORD_AGE_MS,
                        preserve_dual_transport: !controlled_profile || dual_transport_available,
                        controlled_ntcp2_endpoint,
                    },
                    cancellation,
                )
                .await
            {
                Ok(withdrawn) => {
                    if controlled_profile && dual_transport_available && !withdrawn.is_empty() {
                        if let Ok(info_b64) = i2pr_netdb::encode_router_info(&withdrawn)
                            && inspection
                                .publish_local_router_info_b64(info_b64.trim_end_matches('='))
                                .is_err()
                        {
                            tracing::warn!(
                                "withdrawn floodfill RouterInfo inspection publication rejected"
                            );
                        }
                        let _ = local_router_info.send(Some(Arc::new(withdrawn)));
                    }
                    // The withdrawal used to report the role and
                    // nothing else, so a role that flapped every 30 s could be
                    // read as a reachability lapse when the real cause was any
                    // of the other readiness inputs. The categorical reasons
                    // were already computed and stored; they are named here.
                    let status = state.status();
                    // The categorical reasons say *which* gate
                    // refused; they cannot say *which corroboration class*
                    // lapsed, and the two candidate causes -- a peer test
                    // that stopped arriving versus a validated path that
                    // expired -- have opposite remedies. The snapshot is
                    // sampled here, at the withdrawal, so the line names the
                    // classes present at this instant rather than a replay
                    // of the evaluation that admitted the role.
                    let evidence = handle.service().reachability_evidence();
                    tracing::info!(
                        requested = state.intent(),
                        role = "Disabled",
                        reasons = ?status.reasons,
                        reachability = ?evidence.state,
                        supporting_classes = evidence.corroboration,
                        supporting_class_set = %evidence.supporting_classes,
                        missing_classes = %evidence.supporting_classes.missing(),
                        "floodfill advertisement withdrew"
                    );
                }
                Err(error) => tracing::warn!(
                    requested = state.intent(),
                    reason = %error,
                    "normal floodfill withdrawal failed; role stays Draining for retry"
                ),
            }
        }
    }
}

fn ntcp2_service_failure(
    category: i2pr_core::ServiceFailureCategory,
    reason: &'static str,
) -> i2pr_runtime::ServiceResult {
    tracing::warn!(reason, "NTCP2 service failed before it was ready");
    let detail = i2pr_core::HealthDetail::new(reason).ok();
    i2pr_runtime::ServiceResult::Failed(i2pr_core::ServiceFailure::new(category, detail))
}

async fn forward_authenticated_ntcp2_message(
    sender: &tokio::sync::mpsc::Sender<AuthenticatedRouterIngress>,
    peer: i2pr_transport::PeerId,
    link_id: i2pr_transport::LinkId,
    bytes: Vec<u8>,
    cancellation: &i2pr_runtime::CancellationToken,
    byte_budget: &i2pr_core::ResourceBudget,
) -> bool {
    if bytes.is_empty() || bytes.len() > crate::router_i2np::MAX_ROUTER_I2NP_BYTES {
        return false;
    }
    let Ok(byte_count) = u64::try_from(bytes.len()) else {
        return false;
    };
    let Ok(byte_lease) = byte_budget.try_acquire(i2pr_core::ResourceRequest {
        class: i2pr_core::ResourceClass::BufferedBytes,
        amount: byte_count,
    }) else {
        return false;
    };
    let ingress = AuthenticatedRouterIngress {
        transport: AuthenticatedRouterTransport::Ntcp2,
        inbound: i2pr_runtime::Ssu2InboundI2np {
            link_id,
            peer,
            bytes,
        },
        _byte_lease: Some(byte_lease),
    };
    tokio::select! {
        biased;
        _ = cancellation.cancelled() => false,
        result = sender.send(ingress) => result.is_ok(),
    }
}

fn ntcp2_lookup_owner(config: &Config) -> crate::router_i2np::Ntcp2LookupOwner {
    use crate::router_i2np::Ntcp2LookupOwner;
    if config.floodfill.qualification_profile
        == crate::config::FloodfillQualificationProfile::ControlledLoopback
        && config.floodfill.send_initiator_lookup_probe
        && !config.transport.ntcp2.public_bind
        && !config.transport.ntcp2.public_dial
        && !config.transport.ntcp2.publish_bound_address
        && !config.ssu2.public_dial
        && !config.ssu2.publish_bound_address
        && config.ssu2.external_ipv4.is_none()
        && !config.reseed.enabled
    {
        Ntcp2LookupOwner::ControlledProbe
    } else {
        Ntcp2LookupOwner::Participant
    }
}

fn correlate_ntcp2_lookup_reply(
    peer: i2pr_transport::PeerId,
    link_id: i2pr_transport::LinkId,
    message: Option<&i2pr_proto::I2npMessage>,
    delivery: &crate::router_i2np::Ntcp2RouterDeliveryRegistry,
    now_ms: u64,
) -> Option<crate::router_i2np::Ntcp2LookupOwner> {
    let message = message?;
    let key = match message.body() {
        i2pr_proto::I2npBody::DatabaseSearchReply(reply)
            if reply.from.as_bytes() == peer.hash().as_bytes() =>
        {
            Some(reply.key)
        }
        _ => None,
    }?;
    delivery.correlate_lookup_response(peer, link_id, key, now_ms)
}

fn log_ntcp2_lookup_receipt(
    owner: crate::router_i2np::Ntcp2LookupOwner,
    link_id: i2pr_transport::LinkId,
) {
    match owner {
        crate::router_i2np::Ntcp2LookupOwner::ControlledProbe => tracing::info!(
            link_generation = link_id.value(),
            "controlled NTCP2 initiator DatabaseLookup response correlated"
        ),
        crate::router_i2np::Ntcp2LookupOwner::Participant => tracing::info!(
            link_generation = link_id.value(),
            "participant NTCP2 DatabaseLookup response correlated"
        ),
    }
}

struct Ntcp2ServiceRegistration<'a> {
    config: &'a crate::config::Ntcp2Config,
    ssu2_config: &'a crate::config::Ssu2Config,
    controlled_dual_transport: bool,
    send_initiator_lookup_probe: bool,
    network_id: u16,
    data_dir: &'a std::path::Path,
    bandwidth: Option<i2pr_runtime::BandwidthGovernor>,
    bootstrap: Option<Arc<Mutex<bootstrap::Bootstrap>>>,
    ingress: Ntcp2IngressOwner,
    lifecycle: crate::service_lifecycle::ServiceLifecycleController,
    local_router_info: tokio::sync::watch::Sender<Option<Arc<Vec<u8>>>>,
    committed_owner: ntcp2_committed::CommittedOwnerSlot,
    initiator_offer: ntcp2_initiator::InitiatorOfferSender,
    composed_ntcp2_endpoint: tokio::sync::watch::Sender<Option<std::net::SocketAddr>>,
}

/// Registers the guarded loopback NTCP2 runtime owner.
fn register_ntcp2_service(
    builder: &mut i2pr_runtime::ServiceGraphBuilder,
    registration: Ntcp2ServiceRegistration<'_>,
) -> Result<(), DaemonError> {
    let Ntcp2ServiceRegistration {
        config,
        ssu2_config,
        controlled_dual_transport,
        send_initiator_lookup_probe,
        network_id,
        data_dir,
        bandwidth,
        bootstrap,
        ingress,
        lifecycle,
        local_router_info,
        committed_owner,
        initiator_offer,
        composed_ntcp2_endpoint,
    } = registration;
    use i2pr_runtime::{
        IpPrefixPolicy, Ntcp2RuntimeConfig, Ntcp2RuntimeDeadlines, Ntcp2RuntimeLimits,
        Ntcp2RuntimeService,
    };
    use i2pr_storage::{IdentityStore, Ntcp2TransportIdentityStore, Ssu2TransportIdentityStore};
    use std::net::{IpAddr, SocketAddr};
    use zeroize::Zeroizing;

    let config = config.clone();
    let initiator_only =
        config.qualification_profile == crate::config::Ntcp2QualificationProfile::InitiatorOnly;
    let ssu2_config = ssu2_config.clone();
    let router_ingress = ingress.sender.clone();
    let router_ingress_budget = ingress.byte_budget.clone();
    let ntcp2_delivery = ingress.delivery.clone();
    let (outbound_dial_tx, outbound_dial_rx) =
        tokio::sync::mpsc::channel(config.max_active_links.max(1));
    let outbound_dial_rx = Arc::new(tokio::sync::Mutex::new(outbound_dial_rx));
    if bootstrap.is_some() && !ntcp2_delivery.attach_dial_request_sender(outbound_dial_tx) {
        return Err(DaemonError::RuntimeSupervisorFailed(
            "NTCP2 outbound dial request queue could not be attached".to_owned(),
        ));
    }
    let data_dir = data_dir.to_path_buf();
    let limits = Ntcp2RuntimeLimits {
        max_active_links: config.max_active_links,
        max_replay_entries: config.max_replay_entries,
        ..Ntcp2RuntimeLimits::default()
    };
    let runtime_config = Ntcp2RuntimeConfig {
        limits,
        deadlines: Ntcp2RuntimeDeadlines {
            connect: config.connect_timeout,
            handshake: config.handshake_timeout,
            read_idle: config.read_idle_timeout,
            write: config.write_timeout,
            queue_wait: config.queue_wait_timeout,
            drain: config.drain_timeout,
        },
        prefixes: IpPrefixPolicy::new(config.ipv4_prefix, config.ipv6_prefix).map_err(|_| {
            DaemonError::RuntimeSupervisorFailed(
                "normalized NTCP2 admission prefixes are invalid".to_owned(),
            )
        })?,
        pq_hybrid_enabled: config.pq_hybrid_enabled,
    };
    let spec = service_spec(
        NTCP2_SERVICE_NAME,
        ServiceClassification::Optional,
        move |ctx| {
            let config = config.clone();
            let ssu2_config = ssu2_config.clone();
            let data_dir = data_dir.clone();
            let bandwidth = bandwidth.clone();
            let router_ingress = router_ingress.clone();
            let router_ingress_budget = router_ingress_budget.clone();
            let ntcp2_delivery = ntcp2_delivery.clone();
            let bootstrap = bootstrap.clone();
            let local_router_info = local_router_info.clone();
            let committed_owner = committed_owner.clone();
            let initiator_offer = initiator_offer.clone();
            let composed_ntcp2_endpoint = composed_ntcp2_endpoint.clone();
            let controlled_dual_transport = controlled_dual_transport;
            let send_initiator_lookup_probe = send_initiator_lookup_probe;
            let ntcp2_send_timeout = config.write_timeout;
            let cancellation = ctx.cancellation().clone();
            let children = ctx.children();
            let readiness = ctx.readiness();
            let outbound_dial_rx = Arc::clone(&outbound_dial_rx);
            let lifecycle = lifecycle.clone();
            Box::pin(async move {
                // The blanket "controlled-loopback only"
                // refusal is replaced by a profile-aware gate. Every
                // combination outside the two explicitly authorized profiles
                // is still refused, and each refusal now names its own
                // reason instead of one generic message. The address scope
                // is derived from the profile and is never widened.
                if let Err(refusal) =
                    crate::ntcp2_activation::validate_ntcp2_publication_profile(&config)
                {
                    return ntcp2_service_failure(
                        i2pr_core::ServiceFailureCategory::InvalidState,
                        refusal.reason(),
                    );
                }
                let dial_scope = match crate::ntcp2_activation::ntcp2_activation_scope(&config) {
                    Ok(scope) => scope,
                    Err(refusal) => {
                        return ntcp2_service_failure(
                            i2pr_core::ServiceFailureCategory::InvalidState,
                            refusal.reason(),
                        );
                    }
                };
                let runtime = match Ntcp2RuntimeService::new_with_bandwidth(
                    runtime_config,
                    bandwidth.clone(),
                ) {
                    Ok(runtime) => runtime,
                    Err(_) => {
                        return ntcp2_service_failure(
                            i2pr_core::ServiceFailureCategory::InvalidState,
                            "NTCP2 runtime or shared bandwidth limits are invalid",
                        );
                    }
                };
                if initiator_only && bootstrap.is_none() {
                    return ntcp2_service_failure(
                        i2pr_core::ServiceFailureCategory::InvalidState,
                        "initiator-only NTCP2 requires the existing bootstrap owner",
                    );
                }
                let listener = if let Some(requested) = config.listener_endpoint() {
                    let listener = match runtime.listen(requested, &children).await {
                        Ok(listener) if listener.local_addr() == requested => listener,
                        Ok(listener) => {
                            listener.shutdown();
                            return ntcp2_service_failure(
                                i2pr_core::ServiceFailureCategory::InvalidState,
                                "NTCP2 bound endpoint differs from normalized configuration",
                            );
                        }
                        Err(_) => {
                            return ntcp2_service_failure(
                                i2pr_core::ServiceFailureCategory::Internal,
                                "NTCP2 loopback listener could not bind",
                            );
                        }
                    };
                    let _ = composed_ntcp2_endpoint.send(Some(listener.local_addr()));
                    Some(listener)
                } else if initiator_only {
                    None
                } else {
                    return ntcp2_service_failure(
                        i2pr_core::ServiceFailureCategory::InvalidState,
                        "NTCP2 listener configuration unavailable",
                    );
                };
                let bundle = match IdentityStore::in_data_dir(&data_dir).load() {
                    Ok(bundle) => bundle,
                    Err(_) => {
                        if let Some(listener) = listener.as_ref() { listener.shutdown(); }
                        return ntcp2_service_failure(
                            i2pr_core::ServiceFailureCategory::InvalidState,
                            "NTCP2 requires the existing persistent router identity",
                        );
                    }
                };
                let router_hash = match bundle.identity().hash() {
                    Ok(hash) => *hash.as_bytes(),
                    Err(_) => {
                        if let Some(listener) = listener.as_ref() { listener.shutdown(); }
                        return ntcp2_service_failure(
                            i2pr_core::ServiceFailureCategory::InvalidState,
                            "NTCP2 router identity hash is unavailable",
                        );
                    }
                };
                let transport = match Ntcp2TransportIdentityStore::in_data_dir(&data_dir)
                    .load_or_generate(router_hash, &mut i2pr_crypto::OsRng)
                {
                    Ok(material) => material,
                    Err(_) => {
                        if let Some(listener) = listener.as_ref() { listener.shutdown(); }
                        return ntcp2_service_failure(
                            i2pr_core::ServiceFailureCategory::InvalidState,
                            "NTCP2 identity-bound transport keys are unavailable",
                        );
                    }
                };
                // The guarded operator profile composes one
                // dual-transport record whose two endpoints are the
                // operator's RFC1918 IPv4 private LAN. The record is held
                // locally and is never published to the NetDB; the
                // operator hands it to a lab peer out of band.
                let private_lan_dual_transport = config.qualification_profile
                    == crate::config::Ntcp2QualificationProfile::PrivateLanQualification;
                let dual_transport = controlled_dual_transport || private_lan_dual_transport;
                let router_info = if let Some(listener) = listener.as_ref() {
                    let router_info_bytes = if private_lan_dual_transport {
                    let configured_ssu2 = ssu2_config
                        .bind_ipv4
                        .or(ssu2_config.bind_ipv6)
                        .map(|address| SocketAddr::new(address, ssu2_config.port));
                    let Some(ssu2_endpoint) = configured_ssu2.filter(|endpoint| {
                        endpoint.port() >= 1024
                            && matches!(endpoint.ip(), IpAddr::V4(ip) if ip.is_private())
                            && endpoint.is_ipv4() == listener.local_addr().is_ipv4()
                    }) else {
                        listener.shutdown();
                        return ntcp2_service_failure(
                            i2pr_core::ServiceFailureCategory::InvalidState,
                            "private-LAN dual-transport profile has no matching fixed SSU2 endpoint",
                        );
                    };
                    let ssu2_transport = match Ssu2TransportIdentityStore::in_data_dir(&data_dir)
                        .load_or_generate(router_hash, &mut i2pr_crypto::OsRng)
                    {
                        Ok(material) => material,
                        Err(_) => {
                            listener.shutdown();
                            return ntcp2_service_failure(
                                i2pr_core::ServiceFailureCategory::InvalidState,
                                "private-LAN dual-transport SSU2 identity-bound keys are unavailable",
                            );
                        }
                    };
                    crate::router_i2np::generate_private_lan_dual_transport_router_info(
                        &bundle,
                        ssu2_endpoint,
                        &ssu2_transport,
                        listener.local_addr(),
                        &transport,
                        network_id,
                    )
                } else if controlled_dual_transport {
                    let configured_ssu2 = ssu2_config
                        .bind_ipv4
                        .or(ssu2_config.bind_ipv6)
                        .map(|address| SocketAddr::new(address, ssu2_config.port));
                    let Some(ssu2_endpoint) = configured_ssu2.filter(|endpoint| {
                        endpoint.port() >= 1024
                            && endpoint.ip().is_loopback()
                            && endpoint.is_ipv4() == listener.local_addr().is_ipv4()
                    }) else {
                        listener.shutdown();
                        return ntcp2_service_failure(
                            i2pr_core::ServiceFailureCategory::InvalidState,
                            "controlled dual-transport profile has no matching fixed SSU2 endpoint",
                        );
                    };
                    let ssu2_transport = match Ssu2TransportIdentityStore::in_data_dir(&data_dir)
                        .load_or_generate(router_hash, &mut i2pr_crypto::OsRng)
                    {
                        Ok(material) => material,
                        Err(_) => {
                            listener.shutdown();
                            return ntcp2_service_failure(
                                i2pr_core::ServiceFailureCategory::InvalidState,
                                "controlled dual-transport SSU2 identity-bound keys are unavailable",
                            );
                        }
                    };
                    crate::router_i2np::generate_controlled_dual_transport_router_info_with_ntcp2_pq(
                        &bundle,
                        ssu2_endpoint,
                        &ssu2_transport,
                        listener.local_addr(),
                        &transport,
                        network_id,
                        runtime_config.pq_hybrid_enabled,
                    )
                } else if config.public_bind {
                    // The public path's handshake record names
                    // `ssu2.external_ipv4` on the listen port. The NAT bind is
                    // the socket, not the host. NetDB publication stays on the
                    // separate grant and is not this record.
                    let Some(external) = ssu2_config.external_ipv4 else {
                        listener.shutdown();
                        return ntcp2_service_failure(
                            i2pr_core::ServiceFailureCategory::InvalidState,
                            "public NTCP2 session requires ssu2.external_ipv4; the bind is not the host",
                        );
                    };
                    crate::router_i2np::generate_public_path_ntcp2_session_router_info(
                        &bundle,
                        external,
                        listener.local_addr().port(),
                        network_id,
                        &transport,
                    )
                } else {
                    crate::router_i2np::generate_controlled_ntcp2_router_info(
                        &bundle,
                        listener.local_addr().ip(),
                        listener.local_addr().port(),
                        network_id,
                        &transport,
                    )
                };
                    match router_info_bytes {
                    Ok(info) => Some(Arc::new(info)),
                    Err(_) => {
                        listener.shutdown();
                        return ntcp2_service_failure(
                            i2pr_core::ServiceFailureCategory::InvalidState,
                            "NTCP2 signed RouterInfo does not match the bound endpoint",
                        );
                    }
                    }
                } else {
                    None
                };
                if dual_transport {
                    let Some(info) = router_info.as_ref() else {
                        return ntcp2_service_failure(i2pr_core::ServiceFailureCategory::InvalidState, "dual RouterInfo unavailable");
                    };
                    if local_router_info.send(Some(Arc::clone(info))).is_err() {
                        if let Some(listener) = listener.as_ref() { listener.shutdown(); }
                        return ntcp2_service_failure(
                            i2pr_core::ServiceFailureCategory::Internal,
                            "dual-transport RouterInfo has no live SSU2 publisher",
                        );
                    }
                }
                let initiator_registration = if initiator_only {
                    let Some(registration) = ntcp2_initiator::InitiatorRegistration::prepare(initiator_offer, &runtime, &transport) else {
                        return ntcp2_service_failure(i2pr_core::ServiceFailureCategory::InvalidState, "initiator-only owner is already prepared");
                    };
                    Some(registration)
                } else { None };
                let _clear_dual_router_info = dual_transport.then(|| {
                    ClearDualRouterInfoOnDrop(local_router_info.clone())
                });
                let local_router_info_rx = local_router_info.subscribe();
                let static_secret =
                    Arc::new(Zeroizing::new(*transport.transport().key().secret_bytes()));
                let obfuscation_iv = *transport.transport().iv();
                let committed = (dual_transport || initiator_only).then(|| ntcp2_committed::CommittedNtcp2Reader {
                    owner: committed_owner,
                    router_hash,
                    static_public: transport.transport().key().public_bytes(),
                    endpoint: listener.as_ref().map(|socket| socket.local_addr()),
                    iv: (!initiator_only).then_some(obfuscation_iv),
                });
                if !initiator_only && let Err(result) = signal_running(NTCP2_SERVICE_NAME, &readiness) {
                    if let Some(listener) = listener.as_ref() { listener.shutdown(); }
                    return result;
                }
                if bootstrap.is_some() || send_initiator_lookup_probe {
                    let outbound_runtime = initiator_registration.as_ref()
                        .map(|registration| registration.runtime().clone())
                        .unwrap_or_else(|| runtime.clone());
                    let outbound_bootstrap = bootstrap.clone();
                    let outbound_local_info = router_info.clone();
                    let mut outbound_local_info_rx = local_router_info_rx.clone();
                    let outbound_committed = committed.clone();
                    let outbound_static_secret = Arc::clone(&static_secret);
                    let outbound_scope = children.clone();
                    let outbound_cancel = cancellation.clone();
                    let outbound_ingress = router_ingress.clone();
                    let outbound_ingress_budget = router_ingress_budget.clone();
                    let outbound_delivery = ntcp2_delivery.clone();
                    let outbound_admission = lifecycle.admit_new_sessions_flag();
                    let outbound_lifecycle = lifecycle.clone();
                    let ssu2_enabled = ssu2_config.enabled;
                    let outbound_send_timeout = ntcp2_send_timeout;
                    let outbound_public_dial = config.public_dial;
                    let outbound_controlled_qualification = config.qualification_profile
                        == crate::config::Ntcp2QualificationProfile::ControlledLoopback;
                    let outbound_dial_scope = dial_scope;
                    let outbound_lookup_capacity = config.max_active_links;
                    let outbound_router_hash = router_hash;
                    let initiator_worker_guard = initiator_registration.as_ref().map(|registration| registration.worker_guard());
                    let spawned = children.spawn(move |task_cancel| async move {
                        let _initiator_worker_guard = initiator_worker_guard;
                        let mut cursor = 0usize;
                        let mut attempted_ntcp2_only = false;
                        let mut health_tick = tokio::time::interval(Duration::from_secs(15));
                        health_tick
                            .set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                        health_tick.tick().await;
                        loop {
                            let requested_peer = tokio::select! {
                                biased;
                                _ = task_cancel.cancelled() => return Ok(()),
                                peer = async {
                                    outbound_dial_rx.lock().await.recv().await
                                } => peer,
                                _ = health_tick.tick() => {
                                    if !ssu2_enabled {
                                        outbound_lifecycle.log_transport_sessions();
                                    }
                                    None
                                },
                            };
                            if !outbound_admission.load(std::sync::atomic::Ordering::Acquire) {
                                if let Some(peer) = requested_peer {
                                    outbound_delivery.cancel_outbound_dial(peer);
                                }
                                continue;
                            }
                            // A controlled-loopback qualification without public_dial
                            // waits for an explicit request, so its initiating
                            // phases do not collide with a stock Java StoreJob.
                            // public_dial is the public-network grant. The
                            // profile token is only the parse gate and does not
                            // suppress a periodic dial of admitted public peers.
                            if outbound_controlled_qualification
                                && !outbound_public_dial
                                && requested_peer.is_none()
                            {
                                continue;
                            }
                            let outbound_peers = resolve_outbound_dial_candidates(
                                outbound_bootstrap.as_ref(),
                                requested_peer,
                            );
                            let now_ms = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .ok()
                                .and_then(|duration| u64::try_from(duration.as_millis()).ok());
                            let Some(now_ms) = now_ms else {
                                tracing::warn!("controlled NTCP2 dial skipped because wall clock is unavailable");
                                continue;
                            };
                            // Store membership means the record was valid when
                            // admitted. It does not make an old snapshot
                            // permanently eligible: re-run the normal NetDB
                            // signature, identity, and age checks immediately
                            // before using it for a dial. The snapshot is
                            // fetched on every wake, so an updated record for
                            // the same RouterHash supersedes the old one.
                            let outbound_peers =
                                revalidate_ntcp2_peer_snapshot(outbound_peers, now_ms);
                            let (outbound_peers, ntcp2_admission_skips) =
                                crate::ssu2_admission::filter_ntcp2_public_dial_peers(
                                    outbound_peers,
                                    config.public_dial,
                                );
                            if ntcp2_admission_skips.skipped_no_ntcp2 > 0
                                || ntcp2_admission_skips.skipped_host_not_globally_routable > 0
                                || ntcp2_admission_skips.skipped_router_version_below_floor > 0
                                || ntcp2_admission_skips.skipped_net_id_not_production > 0
                            {
                                tracing::info!(
                                    skipped_no_ntcp2 = ntcp2_admission_skips.skipped_no_ntcp2,
                                    skipped_host_not_globally_routable =
                                        ntcp2_admission_skips.skipped_host_not_globally_routable,
                                    skipped_router_version_below_floor =
                                        ntcp2_admission_skips.skipped_router_version_below_floor,
                                    skipped_net_id_not_production =
                                        ntcp2_admission_skips.skipped_net_id_not_production,
                                    "NTCP2 public dial admission skipped peers"
                                );
                            }
                            let ntcp2_only_routers = outbound_peers
                                .iter()
                                .filter(|peer| {
                                    !crate::ssu2_admission::record_has_direct_ssu2(peer)
                                })
                                .count();
                            tracing::info!(
                                validated_peer_records = outbound_peers.len(),
                                ntcp2_only_routers,
                                "controlled NTCP2 outbound peer snapshot refreshed"
                            );
                            if outbound_peers.is_empty() {
                                continue;
                            }
                            let candidate = if let Some(peer) = requested_peer {
                                let found = outbound_peers.iter().find(|candidate| {
                                    candidate.key().as_bytes() == peer.hash().as_bytes()
                                });
                                if found.is_none() {
                                    continue;
                                }
                                found
                            } else {
                                let preferred = if attempted_ntcp2_only {
                                    None
                                } else {
                                    outbound_peers.iter().find(|peer| {
                                        peer.key().as_bytes() != &router_hash
                                            && !crate::ssu2_admission::record_has_direct_ssu2(peer)
                                    })
                                };
                                if let Some(preferred) = preferred {
                                    let preferred_peer = i2pr_transport::PeerId::from_hash(
                                        i2pr_proto::Hash::from_bytes(*preferred.key().as_bytes()),
                                    );
                                    if outbound_delivery.has_outbound_peer_route(preferred_peer) {
                                        attempted_ntcp2_only = true;
                                        let round_robin =
                                            outbound_peers.get(cursor % outbound_peers.len());
                                        cursor = cursor.wrapping_add(1);
                                        round_robin
                                    } else {
                                        Some(preferred)
                                    }
                                } else {
                                    let round_robin =
                                        outbound_peers.get(cursor % outbound_peers.len());
                                    cursor = cursor.wrapping_add(1);
                                    round_robin
                                }
                            };
                            let Some(candidate) = candidate else {
                                continue;
                            };
                            if candidate.key().as_bytes() == &router_hash {
                                continue;
                            }
                            let peer = i2pr_transport::PeerId::from_hash(
                                i2pr_proto::Hash::from_bytes(*candidate.key().as_bytes()),
                            );
                            if outbound_delivery.has_outbound_peer_route(peer) {
                                continue;
                            }
                            if !crate::ssu2_admission::record_has_direct_ssu2(candidate) {
                                attempted_ntcp2_only = true;
                                tracing::info!(
                                    peer_prefix = %crate::ntcp2_inbound_log::peer_hash_prefix(
                                        candidate.key().as_bytes()
                                    ),
                                    ntcp2_only = 1_u8,
                                    "NTCP2 dial loop attempting a peer with no direct SSU2 address"
                                );
                            }
                            let static_key =
                                i2pr_crypto::X25519PrivateKey::from_bytes(**outbound_static_secret);
                            let (local_info, committed_record) = if let Some(reader) = &outbound_committed {
                                let Some(record) = reader.current() else { continue; };
                                (Arc::clone(&record.encoded), Some(record))
                            } else {
                                let Some(startup) = outbound_local_info.as_ref() else { continue; };
                                (outbound_local_info_rx.borrow_and_update().as_ref().cloned()
                                    .unwrap_or_else(|| Arc::clone(startup)), None)
                            };
                            let Some(raw_id) = allocate_ntcp2_link_generation() else {
                                return Ok(());
                            };
                            if !outbound_admission.load(std::sync::atomic::Ordering::Acquire) {
                                outbound_delivery.cancel_outbound_dial(peer);
                                continue;
                            }
                            let mut link = match outbound_runtime
                                .dial_authenticated_peer_in_scope(
                                    outbound_dial_scope,
                                    &outbound_scope,
                                    candidate.router_info(),
                                    *candidate.key().as_bytes(),
                                    static_key,
                                    &local_info,
                                    network_id as u8,
                                    raw_id,
                                    &outbound_cancel,
                                )
                                .await
                            {
                                Ok(link) => link,
                                Err(error) => {
                                    if !outbound_admission.load(std::sync::atomic::Ordering::Acquire) {
                                        outbound_delivery.cancel_outbound_dial(peer);
                                        continue;
                                    }
                                    tracing::info!(
                                        error = ?error,
                                        dial_scope = outbound_dial_scope.name(),
                                        "NTCP2 outbound peer dial attempt did not authenticate"
                                    );
                                    outbound_delivery.note_ntcp2_dial_failed(peer);
                                    continue;
                                }
                            };
                            if !outbound_admission.load(std::sync::atomic::Ordering::Acquire) {
                                link.close();
                                outbound_delivery.cancel_outbound_dial(peer);
                                continue;
                            }
                            if let (Some(reader), Some(record)) = (&outbound_committed, &committed_record)
                                && !reader.still_current(record)
                            {
                                link.close();
                                continue;
                            }
                            let Some(link_id) = i2pr_transport::LinkId::new(raw_id).ok() else {
                                link.close();
                                continue;
                            };
                            let (send_tx, mut send_rx) = tokio::sync::mpsc::channel(16);
                            if !outbound_delivery.register_outbound(peer, link_id, send_tx) {
                                link.close();
                                if !outbound_admission.load(std::sync::atomic::Ordering::Acquire) {
                                    outbound_delivery.cancel_outbound_dial(peer);
                                }
                                continue;
                            }
                            if !outbound_admission.load(std::sync::atomic::Ordering::Acquire) {
                                outbound_delivery.remove(peer, link_id);
                                link.close();
                                outbound_delivery.cancel_outbound_dial(peer);
                                continue;
                            }
                            outbound_delivery.clear_ntcp2_dial_failure(peer);
                            tracing::info!(
                                direction = "outbound",
                                link_generation = raw_id,
                                "NTCP2 authenticated outbound link promoted"
                            );
                            if let Some(outbound_bootstrap) = outbound_bootstrap.as_ref() {
                                crate::router_i2np::hand_ntcp2_participant_lookup(
                                    &outbound_delivery,
                                    outbound_bootstrap.as_ref(),
                                    i2pr_netdb::RouterHash::from_bytes(outbound_router_hash),
                                    candidate.key(),
                                    link_id,
                                    outbound_lookup_capacity,
                                );
                            }
                            let link_delivery = outbound_delivery.clone();
                            let link_ingress = outbound_ingress.clone();
                            let link_ingress_budget = outbound_ingress_budget.clone();
                            let link_send_timeout = outbound_send_timeout;
                            let link_scope = outbound_scope.clone();
                            if link_scope
                                .spawn(move |link_cancel| async move {
                                    loop {
                                        tokio::select! {
                                            biased;
                                            _ = link_cancel.cancelled() => break,
                                            message = send_rx.recv() => {
                                                let Some(mut message) = message else { break; };
                                                let sent = if message.completion.is_some() {
                                                    match link.send_i2np_message_with_receipt(
                                                        message.bytes,
                                                        link_send_timeout,
                                                        &link_cancel,
                                                    ).await {
                                                        Ok(receipt) => receipt.await.is_ok(),
                                                        Err(_) => false,
                                                    }
                                                } else {
                                                    link.send_i2np_message(
                                                        message.bytes,
                                                        link_send_timeout,
                                                        &link_cancel,
                                                    ).await.is_ok()
                                                };
                                                if let Some(completion) = message.completion.take() {
                                                    let _ = completion.send(sent);
                                                }
                                                if !sent { break; }
                                            }
                                            received = link.recv_i2np_messages(&link_cancel) => {
                                                let Ok(Some(messages)) = received else { break; };
                                                let mut accepted = true;
                                                for bytes in messages {
                                                    if !forward_authenticated_ntcp2_message(
                                                        &link_ingress,
                                                        peer,
                                                        link_id,
                                                        bytes,
                                                        &link_cancel,
                                                        &link_ingress_budget,
                                                    ).await {
                                                        accepted = false;
                                                        break;
                                                    }
                                                }
                                                if !accepted {
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                    link.close();
                                    link_delivery.remove(peer, link_id);
                                    Ok(())
                                })
                                .is_err()
                            {
                                outbound_delivery.remove(peer, link_id);
                                continue;
                            }
                        }
                    });
                    if initiator_only && spawned.is_err() {
                        return ntcp2_service_failure(i2pr_core::ServiceFailureCategory::Internal, "initiator-only outbound worker unavailable");
                    }
                }
                if let Some(registration) = initiator_registration.as_ref() {
                    if let Err(result) = signal_running(NTCP2_SERVICE_NAME, &readiness) {
                        return result;
                    }
                    tracing::info!("initiator-only NTCP2 runtime and identity prepared; peering requires committed owner record");
                    let lifetime = registration.lifetime();
                    tokio::select! {
                        _ = cancellation.cancelled() => return i2pr_runtime::ServiceResult::RequestedShutdown,
                        _ = lifetime.cancelled() => return ntcp2_service_failure(i2pr_core::ServiceFailureCategory::Internal, "initiator-only NTCP2 worker stopped"),
                    }
                }
                let (Some(mut listener), Some(router_info)) = (listener, router_info) else {
                    return ntcp2_service_failure(i2pr_core::ServiceFailureCategory::InvalidState, "bound NTCP2 owner unavailable");
                };
                loop {
                    tokio::select! {
                        biased;
                        _ = cancellation.cancelled() => {
                            listener.shutdown();
                            return i2pr_runtime::ServiceResult::RequestedShutdown;
                        }
                        inbound = listener.next() => {
                            let Some(inbound) = inbound else {
                                return i2pr_runtime::ServiceResult::RequestedShutdown;
                            };
                            let runtime = runtime.clone();
                            let router_info = Arc::clone(&router_info);
                            let mut local_router_info_rx = local_router_info_rx.clone();
                            let committed = committed.clone();
                            let static_secret = Arc::clone(&static_secret);
                            let task_scope = children.clone();
                            let task_ingress = router_ingress.clone();
                        let task_ingress_budget = router_ingress_budget.clone();
                        let task_delivery = ntcp2_delivery.clone();
                        let task_send_timeout = ntcp2_send_timeout;
                            let _ = children.spawn(move |task_cancel| async move {
                                let (current_router_info, committed_record) = if let Some(reader) = &committed {
                                    let Some(record) = reader.current() else { return Ok(()); };
                                    (Arc::clone(&record.encoded), Some(record))
                                } else {
                                    (local_router_info_rx.borrow_and_update().as_ref().cloned()
                                        .unwrap_or(router_info), None)
                                };
                                let responder_identity = i2pr_runtime::Ntcp2ResponderIdentity::new(
                                    &static_secret,
                                    router_hash,
                                    obfuscation_iv,
                                    network_id as u8,
                                    current_router_info.as_ref(),
                                );
                                let result = runtime.authenticate_inbound(
                                    inbound,
                                    responder_identity,
                                    &task_cancel,
                                ).await;
                                let (inbound, handshake) = match result {
                                    Ok(authenticated) => authenticated,
                                    Err(error) => {
                                        tracing::info!(
                                            failure_stage = ntcp2_inbound_failure_stage(&error),
                                            "controlled NTCP2 inbound handshake rejected"
                                        );
                                        return Ok(());
                                    }
                                };
                                if let (Some(reader), Some(record)) = (&committed, &committed_record)
                                    && !reader.still_current(record)
                                {
                                    return Ok(());
                                }
                                let peer = i2pr_transport::PeerId::from_hash(
                                    handshake.authenticated.peer().router_hash,
                                );
                                let Some(raw_id) = allocate_ntcp2_link_generation() else {
                                    return Ok(());
                                };
                                let Some(link_id) = i2pr_transport::LinkId::new(raw_id).ok() else {
                                    return Ok(());
                                };
                                let Ok(mut link) = runtime.promote_authenticated_inbound(
                                    &task_scope, inbound, handshake, raw_id,
                                ) else { return Ok(()); };
                                tracing::info!(
                                    direction = "inbound",
                                    link_generation = raw_id,
                                    peer_prefix = %ntcp2_inbound_log::peer_hash_prefix(peer.hash().as_bytes()),
                                    "NTCP2 authenticated inbound link promoted"
                                );
                            let (send_tx, mut send_rx) = tokio::sync::mpsc::channel(16);
                            if !task_delivery.register(peer, link_id, send_tx) {
                                link.close();
                                return Ok(());
                            }
                                loop {
                                    tokio::select! {
                                        biased;
                                        _ = task_cancel.cancelled() => break,
                                    message = send_rx.recv() => {
                                        let Some(mut message) = message else { break; };
                                        let sent = if message.completion.is_some() {
                                            match link.send_i2np_message_with_receipt(
                                                message.bytes,
                                                task_send_timeout,
                                                &task_cancel,
                                            ).await {
                                                Ok(receipt) => receipt.await.is_ok(),
                                                Err(_) => false,
                                            }
                                        } else {
                                            link.send_i2np_message(
                                                message.bytes,
                                                task_send_timeout,
                                                &task_cancel,
                                            ).await.is_ok()
                                        };
                                        if let Some(completion) = message.completion.take() {
                                            let _ = completion.send(sent);
                                        }
                                        if !sent { break; }
                                    }
                                        received = link.recv_i2np_messages(&task_cancel) => {
                                            let Ok(Some(messages)) = received else { break; };
                                            for bytes in messages {
                                                let peer_prefix =
                                                    ntcp2_inbound_log::peer_hash_prefix(
                                                        peer.hash().as_bytes(),
                                                    );
                                                let i2np_type =
                                                    ntcp2_inbound_log::i2np_type_label(&bytes);
                                                let accepting =
                                                    !task_cancel.is_cancelled();
                                                let counts = u8::from(
                                                    ntcp2_inbound_log::inbound_i2np_counts(
                                                        "inbound",
                                                        accepting,
                                                        i2np_type,
                                                        peer_prefix.as_str(),
                                                    ),
                                                );
                                                if !forward_authenticated_ntcp2_message(
                                                    &task_ingress,
                                                    peer,
                                                    link_id,
                                                    bytes,
                                                    &task_cancel,
                                                    &task_ingress_budget,
                                                ).await {
                                                    link.close();
                                                    task_delivery.remove(peer, link_id);
                                                    return Ok(());
                                                }
                                                tracing::info!(
                                                    direction = "inbound",
                                                    link_generation = raw_id,
                                                    peer_prefix = %peer_prefix,
                                                    i2np_type = i2np_type,
                                                    accepting = u8::from(accepting),
                                                    counts = counts,
                                                    "authenticated NTCP2 I2NP message forwarded to router ingress"
                                                );
                                            }
                                        }
                                    }
                                }
                                link.close();
                            task_delivery.remove(peer, link_id);
                                Ok(())
                            });
                        }
                    }
                }
            })
        },
    )
    .startup_requirement(i2pr_core::StartupRequirement::Optional)
    .depends_on(ServiceName::new(LIFECYCLE_SERVICE_NAME).expect("static service name"));
    let spec = if initiator_only {
        spec.description(
            "initiator-only NTCP2 runtime and identity prepared; peering gated on SSU2 commit",
        )
    } else {
        spec.depends_on(ServiceName::new(SSU2_SERVICE_NAME).expect("static service name"))
    };
    builder.register(spec).map_err(|error| {
        DaemonError::RuntimeSupervisorFailed(format!("failed to register NTCP2 service: {error}"))
    })?;
    Ok(())
}

/// The router's own RouterInfo publication, on its **own task**.
///
/// The publication used to run inside the SSU2 service's
/// `select!` loop, where its delivery awaited a session establishment and
/// stalled the loop's relay drain and its inbound acknowledgement owner.
/// The publication now has its **own** task, with its own ownership, its
/// own cancellation and its own bounded delivery timeout, and the
/// transport's service loop never awaits it.
///
/// The reference never blocks its transport's loop on a handshake: i2pd
/// 2.61.0 posts the send and ignores the returned future
/// (`libi2pd/Transports.cpp:483-496`), and Java I2P 2.13.0 runs the
/// publication as a job on its own pool (`PublishLocalRouterInfoJob`,
/// `JobQueue.java:163`) whose store is handed to a `FloodfillStoreJob`
/// with its own `PUBLISH_TIMEOUT`
/// (`FloodfillNetworkDatabaseFacade.java:174`).
///
/// Registers the supervised loopback SSU2 router service in the
/// supplied builder. This is the first daemon activation of
/// the existing SSU2 runtime under the strict controlled profile
/// (loopback bind, `advertise = false`, no introducer service). The
/// factory loads the persistent router bundle, generates ephemeral
/// controlled SSU2 identity material with the OS CSPRNG, starts the
/// daemon-owned [`crate::router_i2np::Ssu2DaemonService`] under the
/// service child scope, and pumps the bounded central dispatcher
/// until cancellation. No hidden standalone runtime coexists with
/// this instance in counted tests.
#[allow(clippy::too_many_arguments)]
fn register_ssu2_service(
    builder: &mut i2pr_runtime::ServiceGraphBuilder,
    config: &Config,
    inspection: &Arc<InspectionHandles>,
    addressbook: &Arc<crate::addressbook::AddressBookManager>,
    bootstrap: Option<Arc<Mutex<bootstrap::Bootstrap>>>,
    group_lifecycle: crate::service_lifecycle::ServiceLifecycleController,
    shared_service_manager: Option<Arc<crate::service_tunnels::ServiceTunnelManager>>,
    bandwidth: Option<i2pr_runtime::BandwidthGovernor>,
    router_ingress: tokio::sync::mpsc::Receiver<AuthenticatedRouterIngress>,
    router_ingress_keepalive: tokio::sync::mpsc::Sender<AuthenticatedRouterIngress>,
    ntcp2_delivery: crate::router_i2np::Ntcp2RouterDeliveryRegistry,
    local_router_info: tokio::sync::watch::Sender<Option<Arc<Vec<u8>>>>,
    local_router_info_rx: tokio::sync::watch::Receiver<Option<Arc<Vec<u8>>>>,
    committed_owner: tokio::sync::watch::Sender<
        Option<tokio::sync::watch::Receiver<i2pr_runtime::Ssu2CommittedRouterInfo>>,
    >,
    initiator_offer: ntcp2_initiator::InitiatorOfferReceiver,
    composed_ntcp2_endpoint: tokio::sync::watch::Receiver<Option<std::net::SocketAddr>>,
    // The daemon's peer-profile handle. The exploratory build
    // driver selects its peers through it and records its observations back
    // into it, so the store is no longer empty in a live router.
    peer_profiles: crate::netdb_participation::PeerParticipationHandle,
    // The live NetDB discovery spine. The group's product tick
    // delivers the request the NetDB participation owner composes.
    discovery: Option<Arc<crate::netdb_participation::NetDbDiscoverySpine>>,
) -> Result<(), DaemonError> {
    use crate::router_i2np::decode_authenticated_router_i2np;
    // The service closure is `'static`. Copy the configuration and the
    // caller-owned handles before it is built. `lab_peers` is one list:
    // the publication's target fallback and the floodfill admission set.
    let lab_peers = config.floodfill.lab_peers.clone();
    let reconcile_period_ms = config.netdb.participation_maintenance_period_ms;
    let state = crate::ssu2_enabled_setup::Ssu2ServiceState {
        ssu2_config: config.ssu2.clone(),
        data_dir: config.router.data_dir.clone(),
        router_info_store_config: RouterInfoStoreConfig::new(
            config.netdb.max_records,
            config.netdb.max_encoded_bytes,
        ),
        service_tunnels: config.service_tunnels.clone(),
        service_runtime_active: service_tunnels_active(config),
        addressbook: Arc::clone(addressbook),
        floodfill_enabled: config.floodfill.enabled,
        controlled_floodfill: config.floodfill.qualification_profile
            == crate::config::FloodfillQualificationProfile::ControlledLoopback,
        reply_token_probe_enabled: config.floodfill.send_reply_token_probe,
        request_driven_lookup_probe_enabled: ntcp2_delivery.lookup_owner()
            == crate::router_i2np::Ntcp2LookupOwner::ControlledProbe,
        bandwidth_share_percent: config.bandwidth.share_percent,
        transit_config: config.transit,
        transit_bandwidth_config: config.bandwidth,
        ntcp2_max_active_links: config.transport.ntcp2.max_active_links,
        ntcp2_enabled: config.transport.ntcp2.enabled,
        ntcp2_publish_bound_address: config.transport.ntcp2.publish_bound_address,
        ntcp2_pq_hybrid_enabled: config.transport.ntcp2.pq_hybrid_enabled,
        ntcp2_endpoint_scope: match config.transport.ntcp2.qualification_profile {
            crate::config::Ntcp2QualificationProfile::PrivateLanQualification => {
                i2pr_runtime::Ntcp2DialScope::PrivateLan
            }
            _ => i2pr_runtime::Ntcp2DialScope::Loopback,
        },
        controlled_ntcp2_endpoint: (config.floodfill.qualification_profile
            == crate::config::FloodfillQualificationProfile::ControlledLoopback
            || config.transport.ntcp2.qualification_profile
                == crate::config::Ntcp2QualificationProfile::PrivateLanQualification)
            .then(|| {
                std::net::SocketAddr::new(
                    config.transport.ntcp2.bind_address,
                    config.transport.ntcp2.listen_port,
                )
            }),
        composed_ntcp2_endpoint,
        publication_ntcp2_scope: if config.transport.ntcp2.enabled {
            crate::ntcp2_activation::ntcp2_activation_scope(&config.transport.ntcp2)
                .unwrap_or(i2pr_runtime::Ntcp2DialScope::Loopback)
        } else {
            i2pr_runtime::Ntcp2DialScope::Loopback
        },
        floodfill_config_path: config.source_path.clone(),
        exploratory_builds: config.exploratory.builds,
        exploration_enabled: config.netdb.exploration_enabled,
        reconcile_period_ms,
        publish_bound_address: config.ssu2.publish_bound_address,
        lab_peers,
        inspection: Arc::clone(inspection),
        router_ingress: Arc::new(tokio::sync::Mutex::new(router_ingress)),
        ntcp2_delivery,
        local_router_info,
        local_router_info_rx,
        bandwidth,
        bootstrap,
        group_lifecycle,
        shared_service_manager,
        peer_profiles,
        discovery,
        trial_local_destination: config.netdb.trial_local_destination.clone(),
        stream_probe_target: config.netdb.stream_probe_target,
    };
    let initiator_only = config.transport.ntcp2.qualification_profile
        == crate::config::Ntcp2QualificationProfile::InitiatorOnly;
    let spec = service_spec(
        SSU2_SERVICE_NAME,
        ServiceClassification::Optional,
        move |ctx| {
            let state = state.clone();
            let committed_owner = committed_owner.clone();
            let initiator_offer = initiator_offer.clone();
            let _router_ingress_keepalive = router_ingress_keepalive.clone();
            let cancellation = ctx.cancellation().clone();
            let children = ctx.children();
            let readiness = ctx.readiness();
            Box::pin(async move {
                let ssu2_config = state.ssu2_config.clone();
                if !ssu2_config.enabled {
                    let router_ingress = Arc::clone(&state.router_ingress);
                    let ntcp2_delivery = state.ntcp2_delivery.clone();
                    let bootstrap = state.bootstrap.clone();
                    if readiness.signal_ready().is_err() {
                        return i2pr_runtime::ServiceResult::Failed(
                            i2pr_core::ServiceFailure::new(
                                i2pr_core::ServiceFailureCategory::InvalidState,
                                i2pr_core::HealthDetail::new(
                                    "router ingress owner readiness signal was rejected",
                                )
                                .ok(),
                            ),
                        );
                    }
                    loop {
                        let inbound = tokio::select! {
                            _ = cancellation.cancelled() => {
                                return i2pr_runtime::ServiceResult::RequestedShutdown;
                            }
                            inbound = async {
                                router_ingress.lock().await.recv().await
                            } => inbound,
                        };
                        let Some(inbound) = inbound else {
                            return i2pr_runtime::ServiceResult::RequestedShutdown;
                        };
                        if inbound.transport == AuthenticatedRouterTransport::Ntcp2
                            && !ntcp2_delivery
                                .is_current(inbound.inbound.peer, inbound.inbound.link_id)
                        {
                            continue;
                        }
                        let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
                            .unwrap_or(0);
                        let Ok(decoded) =
                            decode_authenticated_router_i2np(&inbound.inbound, now_ms)
                        else {
                            tracing::debug!(
                                "authenticated router ingress rejected by bounded I2NP decoder"
                            );
                            continue;
                        };
                        if inbound.transport == AuthenticatedRouterTransport::Ntcp2
                            && let Some(owner) = correlate_ntcp2_lookup_reply(
                                inbound.inbound.peer,
                                inbound.inbound.link_id,
                                decoded.message(),
                                &ntcp2_delivery,
                                now_ms,
                            )
                        {
                            log_ntcp2_lookup_receipt(owner, inbound.inbound.link_id);
                        }
                        if let (Some(bootstrap), Some(i2pr_proto::I2npBody::DatabaseStore(store))) = (
                            bootstrap.as_ref(),
                            decoded.message().map(i2pr_proto::I2npMessage::body),
                        ) {
                            match bootstrap.lock() {
                                Ok(mut bootstrap) => match bootstrap
                                    .ingest_authenticated_router_store(store, now_ms)
                                {
                                    Ok(outcome) => tracing::debug!(
                                        ?outcome,
                                        "authenticated RouterInfo store applied"
                                    ),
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
                    }
                }
                // The SSU2 service's **profile** is enforced at the
                // socket boundary; see `ssu2_bind` for identity load,
                // socket start, and bound RouterInfo install.
                let crate::ssu2_bind::Ssu2BindOutcome {
                    mut handle,
                    bundle,
                    router_hash,
                    local_router_hash,
                    base_router_info,
                    transit_bandwidth,
                } = match crate::ssu2_bind::bind_ssu2_service(crate::ssu2_bind::Ssu2BindInputs {
                    ssu2_config: ssu2_config.clone(),
                    data_dir: state.data_dir.clone(),
                    controlled_floodfill: state.controlled_floodfill,
                    bandwidth: state.bandwidth.clone(),
                    children: &children,
                    inspection: &state.inspection,
                })
                .await
                {
                    Ok(outcome) => outcome,
                    Err(result) => return result,
                };
                let initiator_pin = if initiator_only {
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
                        .unwrap_or(0);
                    let pin = match ntcp2_initiator::InitiatorPin::bind(
                        &initiator_offer,
                        &bundle,
                        &mut handle,
                        &state.data_dir,
                        now_ms,
                    ) {
                        Ok(pin) => pin,
                        Err(_) => {
                            handle.shutdown();
                            return ntcp2_service_failure(
                                i2pr_core::ServiceFailureCategory::InvalidState,
                                "initiator-only canonical owner commit refused",
                            );
                        }
                    };
                    if pin.arm_loss_fence(&children, &handle).is_err() {
                        handle.shutdown();
                        return ntcp2_service_failure(
                            i2pr_core::ServiceFailureCategory::Internal,
                            "initiator-only owner-loss fence unavailable",
                        );
                    }
                    Some(pin)
                } else {
                    None
                };
                committed_owner.send_replace(Some(handle.service().committed_router_info()));
                match crate::ssu2_enabled_setup::prepare_ssu2_enabled_service(
                    crate::ssu2_enabled_setup::Ssu2EnabledSetupInputs {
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
                    },
                )
                .await
                {
                    Ok(inputs) => crate::ssu2_pump::run_ssu2_central_pump(inputs).await,
                    Err(result) => result,
                }
            })
        },
    );
    let spec = if initiator_only {
        spec.depends_on(ServiceName::new(NTCP2_SERVICE_NAME).expect("static service name"))
    } else {
        spec
    };
    builder.register(spec).map_err(|e| {
        DaemonError::RuntimeSupervisorFailed(format!("failed to register SSU2 service: {e}"))
    })?;
    Ok(())
}

/// Runs the bounded bootstrap pipeline synchronously and
/// returns the sanitized report.
///
/// The pipeline:
/// 1. loads the persistent router identity;
/// 2. revalidates the persistent RouterInfo cache;
/// 3. constructs and self-validates the local RouterInfo;
/// 4. recomputes bootstrap readiness;
/// 5. performs at most one bounded reseed attempt if enabled.
///
/// The function never opens sockets, never performs DNS, and never
/// contacts I2P peers.
pub fn bootstrap_daemon(
    config: &Config,
    now_seconds: u64,
    offline_reseed_path: Option<std::path::PathBuf>,
) -> Result<(bootstrap::BootstrapReport, Arc<Mutex<bootstrap::Bootstrap>>), DaemonError> {
    bootstrap_daemon_inner(config, now_seconds, offline_reseed_path, None)
}

fn bootstrap_daemon_inner(
    config: &Config,
    now_seconds: u64,
    offline_reseed_path: Option<std::path::PathBuf>,
    online_reseed_bundles: Option<Vec<Vec<u8>>>,
) -> Result<(bootstrap::BootstrapReport, Arc<Mutex<bootstrap::Bootstrap>>), DaemonError> {
    let store = IdentityStore::in_data_dir(&config.router.data_dir);
    let bundle = store.load().map_err(|e| {
        DaemonError::RuntimeIdentity(format!("failed to load router identity: {e}"))
    })?;
    let router_hash = i2pr_crypto::router_identity_hash(bundle.identity())
        .map_err(|error| DaemonError::RuntimeIdentity(error.to_string()))?;
    tracing::info!(
        router_prefix = %integration_snapshot::router_prefix_from_hash(&router_hash),
        "router identity loaded"
    );
    let builder = LocalRouterInfoBuilder::new(&bundle);
    let store_config =
        RouterInfoStoreConfig::new(config.netdb.max_records, config.netdb.max_encoded_bytes);
    let mut bootstrap = bootstrap::Bootstrap::new(store_config, config.reseed.clone());
    if let Some(path) = offline_reseed_path {
        bootstrap = bootstrap.with_offline_reseed_path(path);
    }
    if let Some(bundles) = online_reseed_bundles {
        bootstrap = bootstrap.with_online_reseed_bundles(bundles);
    }
    let policy = bootstrap::BootstrapPolicy::from_config(config);
    let report = bootstrap
        .run(&config.router.data_dir, &builder, policy, now_seconds)
        .map_err(|e| DaemonError::RuntimeBootstrap(e.to_string()))?;
    let shared = Arc::new(Mutex::new(bootstrap));
    Ok((report, shared))
}

fn reseed_probe(store: &RouterInfoStore) -> RouterInfoStore {
    let mut probe = RouterInfoStore::with_config(store.config());
    for (_, record) in store.iter() {
        let outcome = probe.insert(record.clone());
        debug_assert_eq!(outcome, i2pr_netdb::InsertOutcome::Inserted);
    }
    probe
}

fn reseed_thresholds_unmet(config: &Config, store: &RouterInfoStore) -> bool {
    let stats = store.stats();
    bootstrap::reseed_sparsity(
        config.reseed.enabled,
        stats.record_count,
        stats.floodfill_advertiser_count,
        config.netdb.min_router_infos,
        config.netdb.min_floodfill_advertisers,
    )
    .fetches()
}

async fn fetch_online_reseed(
    config: &Config,
    now_seconds: u64,
    mut probe: RouterInfoStore,
) -> Vec<Vec<u8>> {
    if !reseed_thresholds_unmet(config, &probe)
        || !config
            .reseed
            .sources
            .iter()
            .any(|source| source.url.is_some())
    {
        return Vec::new();
    }
    let trust = match bootstrap::build_trust_set(&config.reseed.sources) {
        Ok(trust) => trust,
        Err(_) => {
            tracing::warn!("online reseed trust store is unavailable");
            return Vec::new();
        }
    };
    let limits = ReseedIngestLimits {
        max_su3_bytes: config
            .reseed
            .max_su3_bytes
            .min(bootstrap::MAX_RESEED_BYTES_HARD),
        ..ReseedIngestLimits::default()
    };
    let ingestor = ReseedIngestor::with_limits(&trust, limits);
    let validation_time = now_seconds.saturating_mul(1000);
    let context = ValidationContext::new(Date::from_millis(validation_time));
    let mut kept = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    for source in &config.reseed.sources {
        let Some(url) = source.url.as_deref() else {
            continue;
        };
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        let response = crate::addressbook_fetch::fetch_reseed_https(
            url,
            source.tls_root_path.as_deref(),
            config.reseed.max_su3_bytes,
            remaining.min(Duration::from_secs(20)),
        )
        .await;
        let response = match response {
            Ok(response) => response,
            Err(error) => {
                tracing::info!(reason = reseed_fetch_reason(error), "reseed source refused");
                continue;
            }
        };
        let framing = i2pr_su3::parse(
            &response.body,
            i2pr_su3::Su3Limits {
                max_file_bytes: config.reseed.max_su3_bytes,
                max_content_bytes: config.reseed.max_su3_bytes,
                ..i2pr_su3::Su3Limits::default()
            },
        );
        if !matches!(framing, Ok(ref header) if header.signer_id == source.signer_id) {
            tracing::info!(reason = "signer-mismatch", "reseed source refused");
            continue;
        }
        match ingestor.ingest_su3_into(&response.body, now_seconds, context, &mut probe, None) {
            Ok(report) => {
                let accepted = report.verifier.accepted.len();
                kept.push(response.body);
                let stored = probe.stats().record_count;
                tracing::info!(accepted, stored, "reseed source accepted");
                if !reseed_thresholds_unmet(config, &probe) {
                    return kept;
                }
            }
            Err(error) => {
                tracing::info!(
                    reason = reseed_ingest_reason(&error),
                    "reseed source refused"
                );
            }
        }
    }
    if kept.is_empty() {
        tracing::warn!("all configured HTTPS reseed sources failed bounded verification");
    } else if reseed_thresholds_unmet(config, &probe) {
        let stats = probe.stats();
        tracing::warn!(
            stored = stats.record_count,
            required_routers = config.netdb.min_router_infos,
            floodfills = stats.floodfill_advertiser_count,
            required_floodfills = config.netdb.min_floodfill_advertisers,
            "reseed kept a partial peer set"
        );
    }
    kept
}

fn reseed_ingest_reason(
    error: &i2pr_netdb_persist::reseed_ingest::ReseedIngestError,
) -> &'static str {
    use i2pr_netdb_persist::reseed_ingest::ReseedIngestError;
    match error {
        ReseedIngestError::UnknownSigner => "untrusted-signer",
        ReseedIngestError::CertificateExpired => "certificate-expired",
        ReseedIngestError::EmptyResult => "empty-result",
        ReseedIngestError::Verification(text) if text.contains("signature verification failed") => {
            "signature-invalid"
        }
        ReseedIngestError::Verification(_) => "verification-failed",
    }
}

fn reseed_fetch_reason(error: crate::addressbook_fetch::FetchError) -> &'static str {
    use crate::addressbook_fetch::FetchError;
    match error {
        FetchError::InvalidRequest => "invalid-request",
        FetchError::Unavailable => "unavailable",
        FetchError::ResponseOverBound => "response-over-bound",
        FetchError::InvalidResponse => "invalid-response",
        FetchError::Redirect => "redirect",
        FetchError::Timeout => "timeout",
    }
}

/// Waits for Ctrl-C, and on Unix also for SIGTERM. Either is one shutdown request.
async fn operator_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                tokio::select! {
                    result = tokio::signal::ctrl_c() => {
                        let _ = result;
                    }
                    _ = terminate.recv() => {}
                }
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    "SIGTERM handler unavailable; Ctrl-C remains the shutdown signal"
                );
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

/// Executes the live daemon run with Tokio runtime and supervisor.
///
/// The function runs the bounded bootstrap pipeline
/// synchronously before starting the supervisor, then drives the
/// supervisor loop until shutdown or failure.
pub async fn run_daemon(config: Config) -> Result<(), DaemonError> {
    let now_seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let (mut report, mut bootstrap_handle) = bootstrap_daemon(&config, now_seconds, None)?;
    // One fetch, and only when the store is sparse. A disabled reseed never
    // reaches `fetch_online_reseed`. A store at or above both NetDB thresholds
    // does not either. Sparse routers and sparse floodfills are counted
    // separately; both may be true for the same single fetch.
    let sparsity = bootstrap::reseed_sparsity(
        config.reseed.enabled,
        report.snapshot.record_count,
        report.snapshot.floodfill_advertisers,
        config.netdb.min_router_infos,
        config.netdb.min_floodfill_advertisers,
    );
    let sparsity_counters = bootstrap::ReseedSparsityCounters::default().record(sparsity);
    tracing::info!(
        reseed_skipped_sufficient = sparsity_counters.reseed_skipped_sufficient,
        reseed_attempted_sparse_routers = sparsity_counters.reseed_attempted_sparse_routers,
        reseed_attempted_sparse_floodfills = sparsity_counters.reseed_attempted_sparse_floodfills,
        "reseed sparsity decision"
    );
    if sparsity.fetches() {
        let probe = {
            let bootstrap = bootstrap_handle
                .lock()
                .map_err(|_| DaemonError::RuntimeBootstrap("bootstrap lock poisoned".to_owned()))?;
            reseed_probe(bootstrap.store())
        };
        let bundles = fetch_online_reseed(&config, now_seconds, probe).await;
        if !bundles.is_empty() {
            (report, bootstrap_handle) =
                bootstrap_daemon_inner(&config, now_seconds, None, Some(bundles))?;
        }
    }
    // The anchor audit and the participation posture are reported
    // together, because either alone is unactionable. An empty peer set with
    // an empty anchor set is "you configured nothing"; an empty peer set with
    // a verified anchor set is "the anchor answered nothing usable".
    let refusals = report
        .snapshot
        .anchor_refusals
        .iter()
        .map(|refusal| format!("{} x{}", refusal.reason, refusal.count))
        .collect::<Vec<_>>()
        .join(",");
    tracing::info!(
        state = %report.final_state,
        record_count = report.snapshot.record_count,
        floodfill_advertisers = report.snapshot.floodfill_advertisers,
        reseed_attempts = report.snapshot.reseed_attempts,
        anchors_configured = report.snapshot.anchors_configured,
        anchors_verified = report.snapshot.anchors_verified,
        anchor_bundles_acquired = report.snapshot.anchor_bundles_acquired,
        anchor_refusals = %refusals,
        "bootstrap pipeline completed"
    );
    let participation = report.snapshot.participation();
    match participation.refusal() {
        // A claim gate, not a listener gate. The router still
        // starts and still binds its configured loopback listeners; it does
        // not claim to be a participant of a network it has no peer in, and
        // every participation claim below reads this one posture.
        Some(reason) => tracing::warn!(
            participation = "refused",
            reason = reason.label(),
            remedy = reason.remedy(),
            validated_peers = participation.validated_peers(),
            "the router will not claim network participation until it has a peer set"
        ),
        None => tracing::info!(
            participation = "claimable",
            validated_peers = participation.validated_peers(),
            "the validated peer set is non-empty"
        ),
    }

    let inspection = Arc::new(InspectionHandles::from_config(&config));
    let service_lifecycle = crate::service_lifecycle::ServiceLifecycleController::new();
    let graph = build_daemon_graph_inner(
        &config,
        &inspection,
        Some(Arc::clone(&bootstrap_handle)),
        service_lifecycle.clone(),
    )?;
    if let Ok(bootstrap) = bootstrap_handle.lock()
        && let Some(local) = bootstrap.local()
    {
        match local.encoded(crate::i2pcontrol_inspection::MAX_LOCAL_ROUTER_INFO_BYTES) {
            Ok(encoded) => match i2pr_netdb::encode_router_info(&encoded) {
                Ok(info_b64) => {
                    if inspection
                        .publish_local_router_info_b64(info_b64.trim_end_matches('='))
                        .is_err()
                    {
                        tracing::warn!("local RouterInfo publication rejected");
                    }
                }
                Err(error) => {
                    tracing::warn!(error = %error, "local RouterInfo base64 encoding failed")
                }
            },
            Err(error) => tracing::warn!(error = %error, "local RouterInfo encoding failed"),
        }
    }
    // Publish the local router hash for the inspection plane.
    // The hash is public RouterInfo material; no secret crosses into the
    // control plane. When bootstrap built no local RouterInfo the row
    // stays publish-gated and `router.hash` fails explicitly.
    if let Ok(bootstrap) = bootstrap_handle.lock()
        && let Some(hash) = bootstrap.local_hash()
    {
        match i2pr_netdb::encode(hash.as_bytes()) {
            Ok(hash_b64) => {
                if inspection
                    .publish_router_hash(hash_b64.trim_end_matches('='))
                    .is_err()
                {
                    tracing::warn!("router hash publication rejected");
                }
            }
            Err(error) => {
                tracing::warn!(error = %error, "router hash encoding failed");
            }
        }
    }

    let supervisor =
        i2pr_runtime::Supervisor::new(graph, Duration::from_secs(30)).map_err(|e| {
            DaemonError::RuntimeSupervisorFailed(format!("failed to create supervisor: {e}"))
        })?;

    let handle = supervisor.handle();
    let mut supervisor_run = Box::pin(supervisor.run());
    let report = 'running: loop {
        tokio::select! {
            result = &mut supervisor_run => {
                break 'running result.map_err(|e| {
                    DaemonError::RuntimeSupervisorFailed(describe_supervisor_error(&e))
                })?;
            }
            _ = operator_shutdown_signal() => {
                service_lifecycle.request_graceful();
                let started = tokio::time::Instant::now();
                tracing::info!(
                    allowance_secs = crate::service_lifecycle::SERVICE_RETIREMENT_TARGET.as_secs(),
                    transport_sessions = ?service_lifecycle.transport_sessions(),
                    transit_registrations = ?service_lifecycle.transit_registrations(),
                    "graceful shutdown: existing connections may close for up to 10 minutes; a second signal stops now"
                );
                let mut pace = tokio::time::interval(Duration::from_secs(1));
                pace.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut confirmed_empty = false;
                loop {
                    tokio::select! {
                        result = &mut supervisor_run => {
                            break 'running result.map_err(|e| {
                                DaemonError::RuntimeSupervisorFailed(describe_supervisor_error(&e))
                            })?;
                        }
                        _ = operator_shutdown_signal() => {
                            service_lifecycle.request_hard();
                            tracing::info!("hard shutdown requested");
                            handle.shutdown(i2pr_runtime::ShutdownReason::Signal);
                            break;
                        }
                        _ = pace.tick() => {
                            let elapsed = started.elapsed();
                            let sessions = service_lifecycle.transport_sessions();
                            let transit = service_lifecycle.transit_registrations();
                            if sessions == Some(0) && transit == Some(0) && !confirmed_empty && elapsed < Duration::from_secs(1)
                            {
                                confirmed_empty = true;
                                continue;
                            }
                            if crate::service_lifecycle::graceful_shutdown_complete(
                                service_lifecycle.status(),
                                sessions,
                                transit,
                                elapsed,
                            ) {
                                if sessions == Some(0) && transit == Some(0) {
                                    tracing::info!(
                                        "graceful shutdown: no transport sessions or participating tunnels remain"
                                    );
                                } else {
                                    tracing::info!(
                                        transport_sessions = ?sessions,
                                        transit_registrations = ?transit,
                                        elapsed_secs = elapsed.as_secs(),
                                        "graceful shutdown allowance elapsed"
                                    );
                                }
                                handle.shutdown(i2pr_runtime::ShutdownReason::Requested);
                                break;
                            }
                        }
                    }
                }
            }
        }
    };

    if !report.was_graceful() {
        return Err(DaemonError::RuntimeShutdownTimeout);
    }

    if let Ok(bootstrap) = bootstrap_handle.lock() {
        tracing::info!(
            integration_store_count = bootstrap.remote_record_count(),
            "netdb store count at shutdown"
        );
    }

    Ok(())
}

/// Initializes the future daemon logging subscriber using validated settings.
///
/// The subscriber layers the normal formatted stdout path (gated by
/// the configured `EnvFilter`) with the [`control_sources`]
/// log-ring feed (INFO and above, secret-marker redaction). Repeated
/// initialization is intentionally harmless for embedding tests: the
/// first installed subscriber wins and the global ring keeps feeding
/// it.
pub fn initialize_logging(config: &config::LoggingConfig) {
    use tracing_subscriber::layer::Layer as _;
    use tracing_subscriber::prelude::__tracing_subscriber_SubscriberExt as _;
    use tracing_subscriber::util::SubscriberInitExt as _;
    let filter = tracing_subscriber::EnvFilter::new(config.filter.clone());
    let ring_layer =
        crate::control_sources::LogRingLayer::new(crate::control_sources::LogRing::global());
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_filter(filter))
        .with(ring_layer)
        .try_init();
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clap::Parser;

    /// The anchor audit's test reads the same SU3 fixture the
    /// reseed lanes use, so the certificate the audit parses and the
    /// certificate those lanes trust are produced by one helper.
    #[path = "support/reseed_fixture.rs"]
    pub(crate) mod reseed_fixture;

    use super::*;
    use crate::cli::{CheckConfigArgs, Command, IdentityArgs, IdentityCommand, RunArgs};
    use crate::error::ExitCode;

    #[test]
    fn ntcp2_peer_snapshot_revalidation_drops_stale_records() {
        let now_ms = 3 * 24 * 60 * 60 * 1000;
        let make_candidate = |seed: u8, published_ms: u64| {
            let bundle = i2pr_crypto::RouterIdentityBundle::from_private_bytes(
                [seed; 32],
                [seed.wrapping_add(1); 32],
                &mut OsRng,
            )
            .expect("router identity");
            let info = bundle
                .sign_router_info(
                    Date::from_millis(published_ms),
                    Vec::new(),
                    Vec::new(),
                    i2pr_proto::Mapping::empty(),
                )
                .expect("signed RouterInfo");
            i2pr_netdb::ValidatedRouterInfo::from_router_info(
                info,
                None,
                ValidationContext::new(Date::from_millis(published_ms)),
            )
            .expect("freshly admitted RouterInfo")
        };
        let stale = make_candidate(0x31, now_ms - 25 * 60 * 60 * 1000);
        let current = make_candidate(0x41, now_ms - 60 * 1000);

        let eligible = revalidate_ntcp2_peer_snapshot(vec![stale, current.clone()], now_ms);

        assert_eq!(eligible, [current]);
    }

    #[test]
    fn explicit_dial_request_resolves_a_record_outside_the_capped_snapshot() {
        use rand_chacha::ChaCha8Rng;
        use rand_core::SeedableRng;

        let now_ms = 3 * 24 * 60 * 60 * 1000;
        let mut bootstrap = bootstrap::Bootstrap::new(
            i2pr_netdb::RouterInfoStoreConfig::default(),
            crate::config::ReseedConfig {
                enabled: false,
                max_sources: 4,
                max_su3_bytes: 1024,
                sources: Vec::new(),
            },
        );
        let make_public_ntcp2_record = |seed: u64| {
            let mut rng = ChaCha8Rng::seed_from_u64(seed);
            let bundle =
                i2pr_crypto::RouterIdentityBundle::generate(&mut rng).expect("router identity");
            let address_options = i2pr_proto::Mapping::from_entries(vec![
                ("host".to_owned(), "8.8.8.8".to_owned()),
                ("port".to_owned(), "12345".to_owned()),
                ("v".to_owned(), "2".to_owned()),
                (
                    "s".to_owned(),
                    i2pr_netdb::encode(&[0x41; 32]).expect("static key"),
                ),
                ("i".to_owned(), i2pr_netdb::encode(&[0x42; 16]).expect("iv")),
            ])
            .expect("address options");
            let address = i2pr_proto::RouterAddress::new(
                3,
                Date::from_millis(0),
                "NTCP2".to_owned(),
                address_options,
            )
            .expect("address");
            let mut options = i2pr_proto::Mapping::builder();
            options
                .insert(
                    "router.version".to_owned(),
                    i2pr_netdb::CONTROLLED_ROUTER_VERSION.to_owned(),
                )
                .expect("router.version");
            let info = bundle
                .sign_router_info(
                    Date::from_millis(now_ms - 60_000),
                    vec![address],
                    Vec::new(),
                    options.build().expect("options"),
                )
                .expect("signed RouterInfo");
            i2pr_netdb::ValidatedRouterInfo::from_router_info(
                info,
                None,
                ValidationContext::new(Date::from_millis(now_ms)),
            )
            .expect("validated RouterInfo")
        };
        let mut keys = Vec::new();
        for seed in 1..=(crate::bootstrap::MAX_GROUP_PROVIDER_ROUTER_INFOS as u64 + 1) {
            let record = make_public_ntcp2_record(seed);
            let key = record.key();
            assert!(matches!(
                bootstrap.store_mut().insert(record),
                i2pr_netdb::InsertOutcome::Inserted
            ));
            keys.push(key);
        }
        let bootstrap = Arc::new(Mutex::new(bootstrap));
        let snapshot = resolve_outbound_dial_candidates(Some(&bootstrap), None);
        assert_eq!(
            snapshot.len(),
            crate::bootstrap::MAX_GROUP_PROVIDER_ROUTER_INFOS
        );
        let outside = keys
            .iter()
            .copied()
            .find(|key| !snapshot.iter().any(|record| record.key() == *key))
            .expect("a record outside the capped snapshot");
        assert!(
            !bootstrap
                .lock()
                .expect("bootstrap")
                .validated_router_info_snapshot()
                .iter()
                .any(|record| record.key() == outside)
        );
        let peer =
            i2pr_transport::PeerId::from_hash(i2pr_proto::Hash::from_bytes(*outside.as_bytes()));
        let resolved = resolve_outbound_dial_candidates(Some(&bootstrap), Some(peer));
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].key(), outside);
        let revalidated = revalidate_ntcp2_peer_snapshot(resolved, now_ms);
        assert_eq!(revalidated.len(), 1);
        assert!(
            crate::ssu2_admission::admit_ntcp2_dial_target(&revalidated[0], true).is_ok(),
            "an explicit request still revalidates and admits its record"
        );
    }

    #[test]
    fn ntcp2_controlled_lookup_owner_requires_isolated_loopback_policy() {
        use crate::router_i2np::Ntcp2LookupOwner;
        let fixture = r#"schema_version = 1
[router]
data_dir = "/tmp/i2pr-controlled-lookup-owner-test"
[transport.ntcp2]
enabled = true
qualification_profile = "controlled_loopback"
bind_address = "127.0.0.1"
listen_port = 40124
[ssu2]
enabled = true
bind_ipv4 = "127.0.0.1"
bind_ipv6 = ""
port = 40123
[reseed]
enabled = false
[floodfill]
enabled = true
qualification_profile = "controlled_loopback"
send_initiator_lookup_probe = true
"#;
        let mut config = Config::parse(fixture).expect("valid isolated controlled profile");
        assert_eq!(
            ntcp2_lookup_owner(&config),
            Ntcp2LookupOwner::ControlledProbe
        );
        config.floodfill.send_initiator_lookup_probe = false;
        assert_eq!(ntcp2_lookup_owner(&config), Ntcp2LookupOwner::Participant);
        config.floodfill.send_initiator_lookup_probe = true;
        config.transport.ntcp2.public_dial = true;
        assert_eq!(ntcp2_lookup_owner(&config), Ntcp2LookupOwner::Participant);
        config.transport.ntcp2.public_dial = false;
        config.ssu2.public_dial = true;
        assert_eq!(ntcp2_lookup_owner(&config), Ntcp2LookupOwner::Participant);
        config.ssu2.public_dial = false;
        config.reseed.enabled = true;
        assert_eq!(ntcp2_lookup_owner(&config), Ntcp2LookupOwner::Participant);
        config.reseed.enabled = false;
        config.transport.ntcp2.public_bind = true;
        assert_eq!(ntcp2_lookup_owner(&config), Ntcp2LookupOwner::Participant);
        config.transport.ntcp2.public_bind = false;
        config.transport.ntcp2.publish_bound_address = true;
        assert_eq!(ntcp2_lookup_owner(&config), Ntcp2LookupOwner::Participant);
        config.transport.ntcp2.publish_bound_address = false;
        config.ssu2.publish_bound_address = true;
        assert_eq!(ntcp2_lookup_owner(&config), Ntcp2LookupOwner::Participant);
        config.ssu2.publish_bound_address = false;
        config.ssu2.external_ipv4 = Some("203.0.113.1".parse().unwrap());
        assert_eq!(ntcp2_lookup_owner(&config), Ntcp2LookupOwner::Participant);
    }

    #[test]
    fn ntcp2_lookup_response_requires_authenticated_source_and_pending_key() {
        use crate::router_i2np::{Ntcp2LookupOwner, Ntcp2RouterDeliveryRegistry};
        let now_ms = 1_800_000_000_000;
        let peer_bundle = i2pr_crypto::RouterIdentityBundle::generate(&mut i2pr_crypto::OsRng)
            .expect("peer identity");
        let peer_record = i2pr_netdb::LocalRouterInfoBuilder::new(&peer_bundle)
            .build_default(Date::from_millis(now_ms))
            .expect("signed peer record");
        let peer = i2pr_transport::PeerId::from_hash(*peer_record.router_hash().as_hash());
        let other = i2pr_transport::PeerId::from_hash(i2pr_proto::Hash::from_bytes([0x73; 32]));
        let local_bundle = i2pr_crypto::RouterIdentityBundle::generate(&mut i2pr_crypto::OsRng)
            .expect("local identity");
        let local_record = i2pr_netdb::LocalRouterInfoBuilder::new(&local_bundle)
            .build_default(Date::from_millis(now_ms))
            .expect("signed local record");
        let local_bytes = local_record
            .encoded(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .unwrap();
        let link_id = i2pr_transport::LinkId::new(72).expect("link id");
        let stale = i2pr_transport::LinkId::new(73).expect("stale link id");
        let key = i2pr_proto::Hash::from_bytes([0x74; 32]);
        let wrong_key = i2pr_proto::Hash::from_bytes([0x75; 32]);
        let make_reply = |from, key| {
            i2pr_proto::I2npMessage::new_short_transport(
                19,
                (now_ms / 1000 + 60) as u32,
                i2pr_proto::I2npBody::DatabaseSearchReply(i2pr_proto::DatabaseSearchReplyMessage {
                    key,
                    peer_hashes: Vec::new(),
                    from,
                }),
            )
            .expect("DatabaseSearchReply")
        };
        for owner in [
            Ntcp2LookupOwner::Participant,
            Ntcp2LookupOwner::ControlledProbe,
        ] {
            let registry = if owner == Ntcp2LookupOwner::Participant {
                Ntcp2RouterDeliveryRegistry::default()
            } else {
                Ntcp2RouterDeliveryRegistry::with_lookup_owner(owner)
            };
            let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
            assert!(registry.register_outbound(peer, link_id, sender));
            let (other_sender, _other_receiver) = tokio::sync::mpsc::channel(1);
            assert!(registry.register_outbound(other, link_id, other_sender));
            let register = |target, generation, lookup_key, now, expiry, maximum| match owner {
                Ntcp2LookupOwner::Participant => {
                    registry.register_lookup(target, generation, lookup_key, now, expiry, maximum)
                }
                Ntcp2LookupOwner::ControlledProbe => registry.register_controlled_lookup(
                    target, generation, lookup_key, now, expiry, maximum,
                ),
            };
            if owner == Ntcp2LookupOwner::ControlledProbe {
                // Real auto-handoff entry point must not consume the dedicated
                // owner's single slot, regardless of the process-wide latch.
                let mut bootstrap = bootstrap::Bootstrap::new(
                    i2pr_netdb::RouterInfoStoreConfig::default(),
                    crate::config::ReseedConfig {
                        enabled: false,
                        max_sources: 4,
                        max_su3_bytes: 1024,
                        sources: Vec::new(),
                    },
                );
                assert!(matches!(
                    bootstrap
                        .store_mut()
                        .insert(peer_record.validated().clone()),
                    i2pr_netdb::InsertOutcome::Inserted
                ));
                let bootstrap = Mutex::new(bootstrap);
                crate::router_i2np::hand_ntcp2_participant_lookup(
                    &registry,
                    &bootstrap,
                    local_record.router_hash(),
                    i2pr_netdb::RouterHash::from_bytes(*peer.hash().as_bytes()),
                    link_id,
                    1,
                );
                assert!(receiver.try_recv().is_err());
                assert!(!registry.register_lookup(peer, link_id, key, now_ms, now_ms + 10_000, 1));
            } else {
                assert!(!registry.register_controlled_lookup(
                    peer,
                    link_id,
                    key,
                    now_ms,
                    now_ms + 10_000,
                    1
                ));
            }
            assert!(!register(peer, stale, key, now_ms, now_ms + 10_000, 1));
            assert!(!register(peer, link_id, key, now_ms, now_ms, 1));
            assert!(register(peer, link_id, key, now_ms, now_ms + 10_000, 1));
            assert!(!register(
                peer,
                link_id,
                wrong_key,
                now_ms,
                now_ms + 10_000,
                1
            ));
            assert!(!register(other, link_id, key, now_ms, now_ms + 10_000, 1));
            if owner == Ntcp2LookupOwner::Participant {
                registry.cancel_controlled_lookup(peer, link_id);
            } else {
                registry.cancel_lookup(peer, link_id);
            }
            let identity = crate::router_i2np::generate_controlled_identity(
                &local_bundle,
                "127.0.0.1",
                44_321,
            )
            .expect("local SSU2 identity");
            let runtime = i2pr_runtime::Ssu2RuntimeService::new(
                i2pr_runtime::Ssu2RuntimeConfig::default(),
                identity,
            )
            .expect("runtime-neutral SSU2 owner");
            let delivery = crate::router_i2np::RouterDeliveryService::new(runtime);
            assert!(delivery.attach_ntcp2_registry(registry.clone()));
            let message = crate::router_i2np::build_initiator_database_lookup_probe(
                &local_bytes,
                key,
                now_ms,
            )
            .expect("bounded direct DatabaseLookup");
            let request = crate::router_i2np::RouterDeliveryRequest::new(
                peer,
                message.clone(),
                Duration::from_secs(2),
            )
            .expect("valid product delivery");
            assert_eq!(
                delivery.deliver_with_transport(request, &i2pr_runtime::CancellationToken::new()),
                (
                    crate::router_i2np::RouterDeliveryOutcome::Accepted,
                    Some(crate::router_i2np::RouterDeliveryTransport::Ntcp2(link_id))
                )
            );
            assert_eq!(
                receiver
                    .try_recv()
                    .expect("actual authenticated generation queue")
                    .bytes,
                message
            );
            assert_eq!(
                correlate_ntcp2_lookup_reply(
                    peer,
                    link_id,
                    Some(&make_reply(other.hash(), key)),
                    &registry,
                    now_ms + 1
                ),
                None
            );
            assert_eq!(
                correlate_ntcp2_lookup_reply(
                    other,
                    link_id,
                    Some(&make_reply(other.hash(), key)),
                    &registry,
                    now_ms + 1
                ),
                None
            );
            assert_eq!(
                correlate_ntcp2_lookup_reply(
                    peer,
                    stale,
                    Some(&make_reply(peer.hash(), key)),
                    &registry,
                    now_ms + 1
                ),
                None
            );
            assert_eq!(
                correlate_ntcp2_lookup_reply(
                    peer,
                    link_id,
                    Some(&make_reply(peer.hash(), wrong_key)),
                    &registry,
                    now_ms + 1
                ),
                None
            );
            assert_eq!(
                correlate_ntcp2_lookup_reply(
                    peer,
                    link_id,
                    Some(&make_reply(peer.hash(), key)),
                    &registry,
                    now_ms + 2
                ),
                Some(owner)
            );
            assert_eq!(
                correlate_ntcp2_lookup_reply(
                    peer,
                    link_id,
                    Some(&make_reply(peer.hash(), key)),
                    &registry,
                    now_ms + 3
                ),
                None
            );
            assert!(register(peer, link_id, key, now_ms + 3, now_ms + 10_000, 1));
            assert_eq!(
                correlate_ntcp2_lookup_reply(
                    peer,
                    link_id,
                    Some(&make_reply(peer.hash(), key)),
                    &registry,
                    now_ms + 10_000
                ),
                None
            );
            assert!(register(
                peer,
                link_id,
                key,
                now_ms + 10_001,
                now_ms + 20_000,
                1
            ));
            if owner == Ntcp2LookupOwner::Participant {
                registry.cancel_lookup(peer, link_id);
            } else {
                registry.cancel_controlled_lookup(peer, link_id);
            }
            assert!(register(
                peer,
                link_id,
                key,
                now_ms + 10_001,
                now_ms + 20_000,
                1
            ));
            registry.remove(peer, link_id);
            assert_eq!(
                correlate_ntcp2_lookup_reply(
                    peer,
                    link_id,
                    Some(&make_reply(peer.hash(), key)),
                    &registry,
                    now_ms + 10_002
                ),
                None
            );
            assert!(register(
                other,
                link_id,
                key,
                now_ms + 10_002,
                now_ms + 20_000,
                1
            ));
        }
    }

    #[tokio::test]
    async fn ntcp2_ingress_preserves_authenticated_peer_link_and_fails_closed() {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        let peer = i2pr_transport::PeerId::from_hash(i2pr_proto::Hash::from_bytes([7; 32]));
        let link_id = i2pr_transport::LinkId::new(19).expect("valid link id");
        let cancellation = i2pr_runtime::CancellationToken::new();
        let byte_budget = i2pr_core::ResourceBudget::new([i2pr_core::ResourceLimit {
            class: i2pr_core::ResourceClass::BufferedBytes,
            maximum: 64,
        }])
        .expect("valid test byte budget");

        assert!(
            forward_authenticated_ntcp2_message(
                &sender,
                peer,
                link_id,
                vec![1, 2, 3],
                &cancellation,
                &byte_budget,
            )
            .await
        );
        let ingress = receiver.try_recv().expect("queued authenticated message");
        assert_eq!(ingress.transport, AuthenticatedRouterTransport::Ntcp2);
        assert_eq!(ingress.inbound.peer, peer);
        assert_eq!(ingress.inbound.link_id, link_id);
        assert_eq!(ingress.inbound.bytes, [1, 2, 3]);
        assert_eq!(
            byte_budget
                .usage(i2pr_core::ResourceClass::BufferedBytes)
                .expect("byte budget usage")
                .used,
            3,
            "the lease must follow the message into the product queue"
        );
        drop(ingress);
        assert_eq!(
            byte_budget
                .usage(i2pr_core::ResourceClass::BufferedBytes)
                .expect("released byte budget usage")
                .used,
            0,
            "dropping a processed message releases its byte lease"
        );

        drop(receiver);
        assert!(
            !forward_authenticated_ntcp2_message(
                &sender,
                peer,
                link_id,
                vec![4],
                &cancellation,
                &byte_budget,
            )
            .await
        );

        let (sender, _receiver) = tokio::sync::mpsc::channel(1);
        let cancelled = i2pr_runtime::CancellationToken::new();
        let _ = cancelled.cancel(i2pr_core::CancellationReason::OperatorRequest);
        assert!(
            !forward_authenticated_ntcp2_message(
                &sender,
                peer,
                link_id,
                vec![5],
                &cancelled,
                &byte_budget,
            )
            .await
        );
    }

    #[tokio::test]
    async fn online_reseed_does_not_fetch_without_operator_consent() {
        let directory = tempfile::tempdir().expect("temp directory");
        let config_text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[reseed]\nenabled = false\n[[reseed.sources]]\nurl = \"https://one.example/i2pseeds.su3?netid=2\"\nsigner_id = \"one\"\ncertificate_path = \"missing-one.der\"\n[[reseed.sources]]\nurl = \"https://two.example/i2pseeds.su3?netid=2\"\nsigner_id = \"two\"\ncertificate_path = \"missing-two.der\"\n",
            directory.path().join("state").to_string_lossy()
        );
        let config = Config::parse(&config_text).expect("valid disabled reseed config");
        assert!(
            fetch_online_reseed(&config, 1_800_000_000, RouterInfoStore::default())
                .await
                .is_empty()
        );
    }

    #[tokio::test]
    async fn authorized_https_reseed_bootstraps_and_reuses_cold_start_cache() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let directory = tempfile::tempdir().expect("temp directory");
        let data_dir = directory.path().join("state");
        IdentityStore::prepare_directory(&data_dir).expect("prepare identity directory");
        let identity =
            i2pr_crypto::RouterIdentityBundle::generate(&mut OsRng).expect("fresh local identity");
        IdentityStore::in_data_dir(&data_dir)
            .save_new(&identity)
            .expect("persist local identity");

        let now_seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_secs();
        let (signed_bundle, signer_certificate) =
            reseed_fixture::signed_reseed_fixture(now_seconds, "trusted", 0x432_104);
        let (_, second_signer_certificate) =
            reseed_fixture::signed_reseed_fixture(now_seconds, "spare", 0x432_204);

        let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
            .expect("local HTTPS certificate");
        let server_certificate = certified.cert.der().clone();
        let server_key = rustls_pki_types::PrivateKeyDer::Pkcs8(
            rustls_pki_types::PrivatePkcs8KeyDer::from(certified.key_pair.serialize_der()),
        );
        let server_config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![server_certificate.clone()], server_key)
            .expect("local HTTPS server config");
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind local HTTPS fixture");
        let port = listener.local_addr().expect("fixture address").port();
        let tls_root = directory.path().join("https-root.der");
        std::fs::write(&tls_root, server_certificate.as_ref()).expect("persist HTTPS root");
        let signer_path = directory.path().join("signer.der");
        let second_signer_path = directory.path().join("second-signer.der");
        std::fs::write(&signer_path, signer_certificate).expect("persist signer");
        std::fs::write(&second_signer_path, second_signer_certificate)
            .expect("persist second signer");

        let response_body = signed_bundle.clone();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept HTTPS client");
            let acceptor = tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(server_config));
            let mut stream = acceptor.accept(stream).await.expect("accept TLS");
            let mut request = Vec::new();
            let mut buffer = [0_u8; 512];
            while !request.ends_with(b"\r\n\r\n") {
                let count = stream.read(&mut buffer).await.expect("read request");
                assert_ne!(count, 0, "request ended before headers");
                request.extend_from_slice(&buffer[..count]);
                assert!(request.len() <= 4096, "bounded fixture request");
            }
            assert!(request.starts_with(b"GET /i2pseeds.su3?netid=2 HTTP/1.1\r\nHost: localhost:"));
            let headers = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                response_body.len()
            );
            stream
                .write_all(headers.as_bytes())
                .await
                .expect("write response headers");
            stream
                .write_all(&response_body)
                .await
                .expect("write signed response");
            stream.shutdown().await.expect("close HTTPS fixture");
        });

        let config_text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[netdb]\nmin_router_infos = 1\nmin_floodfill_advertisers = 0\n[reseed]\nenabled = true\nmax_su3_bytes = 1048576\n[[reseed.sources]]\nurl = \"https://localhost:{port}/i2pseeds.su3?netid=2\"\nsigner_id = \"trusted\"\ncertificate_path = {:?}\ntls_root_path = {:?}\n[[reseed.sources]]\nurl = \"https://127.0.0.1:{port}/i2pseeds.su3?netid=2\"\nsigner_id = \"spare\"\ncertificate_path = {:?}\n",
            data_dir.to_string_lossy(),
            signer_path.to_string_lossy(),
            tls_root.to_string_lossy(),
            second_signer_path.to_string_lossy(),
        );
        let mut config = Config::parse(&config_text).expect("authorized two-source config");
        config.netdb.min_router_infos = 50;
        let fetched = fetch_online_reseed(
            &config,
            now_seconds,
            RouterInfoStore::with_config(RouterInfoStoreConfig::new(
                config.netdb.max_records,
                config.netdb.max_encoded_bytes,
            )),
        )
        .await;
        config.netdb.min_router_infos = 1;
        assert_eq!(
            fetched,
            vec![signed_bundle.clone()],
            "a verified bundle shorter than the minimum is kept"
        );

        let (report, bootstrap) = bootstrap_daemon_inner(&config, now_seconds, None, Some(fetched))
            .expect("cold-start bootstrap from online bundle");
        assert_eq!(
            report.final_state,
            bootstrap::BootstrapState::ReadyForNetworkIntegration
        );
        assert_eq!(report.snapshot.record_count, 1);
        // The lane's claim is that a documented procedure reaches a
        // non-zero validated set **without** a hand-copied record. The anchor
        // audit says why: both configured anchors verified, one bundle was
        // acquired from them, and no anchor was refused.
        assert_eq!(report.snapshot.anchors_configured, 2);
        assert_eq!(report.snapshot.anchors_verified, 2);
        assert!(report.snapshot.anchor_refusals.is_empty());
        assert_eq!(report.snapshot.anchor_bundles_acquired, 1);
        assert!(report.snapshot.participation().is_claimable());
        // The only files under the NetDB are the ones the router wrote
        // itself: the validated cache the loader persists after ingest.
        let cache_directory = data_dir.join("netdb").join("routers");
        assert!(cache_directory.is_dir(), "validated cache persisted");
        drop(bootstrap);

        let (restarted, _) =
            bootstrap_daemon(&config, now_seconds, None).expect("restart from persisted cache");
        assert_eq!(
            restarted.final_state,
            bootstrap::BootstrapState::ReadyForNetworkIntegration
        );
        assert_eq!(restarted.snapshot.record_count, 1);
    }

    async fn online_reseed_merges_existing_records(floodfill_only: bool) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let directory = tempfile::tempdir().expect("temp directory");
        let data_dir = directory.path().join("state");
        IdentityStore::prepare_directory(&data_dir).expect("prepare identity directory");
        let identity =
            i2pr_crypto::RouterIdentityBundle::generate(&mut OsRng).expect("fresh local identity");
        IdentityStore::in_data_dir(&data_dir)
            .save_new(&identity)
            .expect("persist identity");
        let now_seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_secs();

        let old_router = reseed_fixture::make_bundle(0x0006_4201);
        let new_router = reseed_fixture::make_bundle(0x0006_4202);
        let first = i2pr_netdb::LocalRouterInfoBuilder::new(&old_router)
            .build_default(Date::from_millis((now_seconds - 1) * 1000))
            .expect("cached record");
        let mut options = i2pr_proto::Mapping::builder();
        options.insert("caps".into(), "f".into()).unwrap();
        let second = if floodfill_only {
            &old_router
        } else {
            &new_router
        }
        .sign_router_info(
            Date::from_millis(now_seconds * 1000),
            Vec::new(),
            Vec::new(),
            options.build().unwrap(),
        )
        .expect("signed floodfill fixture");
        let second = i2pr_netdb::ValidatedRouterInfo::from_router_info(
            second,
            None,
            ValidationContext::new(Date::from_millis(now_seconds * 1000)),
        )
        .expect("validated floodfill fixture");
        let (first_bundle, first_certificate) = reseed_fixture::signed_reseed_with_router(
            now_seconds,
            "first",
            0x432_104,
            first.validated(),
        );
        let (second_bundle, second_certificate) =
            reseed_fixture::signed_reseed_with_router(now_seconds, "second", 0x432_204, &second);
        let first_path = directory.path().join("first.der");
        let second_path = directory.path().join("second.der");
        std::fs::write(&first_path, first_certificate).unwrap();
        std::fs::write(&second_path, second_certificate).unwrap();

        let certified = rcgen::generate_simple_self_signed(vec![
            "localhost".to_owned(),
            "127.0.0.1".to_owned(),
        ])
        .unwrap();
        let server_certificate = certified.cert.der().clone();
        let tls_root = directory.path().join("https-root.der");
        std::fs::write(&tls_root, server_certificate.as_ref()).unwrap();
        let server_key = rustls_pki_types::PrivateKeyDer::Pkcs8(
            rustls_pki_types::PrivatePkcs8KeyDer::from(certified.key_pair.serialize_der()),
        );
        let server_config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![server_certificate], server_key)
            .unwrap();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let responses = [first_bundle.clone(), second_bundle.clone()];
        let server = tokio::spawn(async move {
            let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_config));
            for (path, body) in ["first", "second"].into_iter().zip(responses) {
                let (stream, _) = listener.accept().await.unwrap();
                let mut stream = acceptor.accept(stream).await.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0_u8; 512];
                while !request.ends_with(b"\r\n\r\n") {
                    let n = stream.read(&mut buffer).await.unwrap();
                    assert!(n > 0);
                    request.extend_from_slice(&buffer[..n]);
                    assert!(request.len() <= 4096);
                }
                assert!(request.starts_with(
                    format!("GET /{path}/i2pseeds.su3?netid=2 HTTP/1.1\r\n").as_bytes()
                ));
                let headers = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(headers.as_bytes()).await.unwrap();
                stream.write_all(&body).await.unwrap();
                stream.shutdown().await.unwrap();
            }
        });
        let min_routers = if floodfill_only { 1 } else { 2 };
        let config = Config::parse(&format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[netdb]\nmin_router_infos = {min_routers}\nmin_floodfill_advertisers = 1\n[reseed]\nenabled = true\nmax_su3_bytes = 1048576\n[[reseed.sources]]\nurl = \"https://localhost:{port}/first/i2pseeds.su3?netid=2\"\nsigner_id = \"first\"\ncertificate_path = {:?}\ntls_root_path = {:?}\n[[reseed.sources]]\nurl = \"https://127.0.0.1:{port}/second/i2pseeds.su3?netid=2\"\nsigner_id = \"second\"\ncertificate_path = {:?}\ntls_root_path = {:?}\n",
            data_dir.to_string_lossy(), first_path.to_string_lossy(), tls_root.to_string_lossy(),
            second_path.to_string_lossy(), tls_root.to_string_lossy())).unwrap();
        bootstrap_daemon_inner(&config, now_seconds, None, Some(vec![first_bundle.clone()]))
            .expect("persist initial verified cached record");
        let (initial, bootstrap) = bootstrap_daemon(&config, now_seconds, None).unwrap();
        assert_eq!(initial.snapshot.record_count, 1);
        assert_eq!(initial.snapshot.floodfill_advertisers, 0);
        let probe = reseed_probe(bootstrap.lock().unwrap().store());
        let mut sufficient = reseed_probe(&probe);
        sufficient.insert(second.clone());
        assert!(!reseed_thresholds_unmet(&config, &sufficient));
        assert!(
            fetch_online_reseed(&config, now_seconds, sufficient)
                .await
                .is_empty()
        );
        let fetched = fetch_online_reseed(&config, now_seconds, probe).await;
        assert_eq!(
            fetched,
            vec![first_bundle, second_bundle],
            "first source cannot meet merged thresholds"
        );
        server.await.unwrap();
        let (merged, _) =
            bootstrap_daemon_inner(&config, now_seconds, None, Some(fetched)).unwrap();
        assert_eq!(merged.snapshot.record_count, min_routers);
        assert_eq!(merged.snapshot.floodfill_advertisers, 1);
        let (restarted, _) = bootstrap_daemon(&config, now_seconds, None).unwrap();
        assert_eq!(restarted.snapshot.record_count, min_routers);
        assert_eq!(restarted.snapshot.floodfill_advertisers, 1);
    }

    #[tokio::test]
    async fn online_reseed_cached_overlap_requires_second_source() {
        online_reseed_merges_existing_records(false).await;
    }

    #[tokio::test]
    async fn online_reseed_floodfill_only_requires_second_source() {
        online_reseed_merges_existing_records(true).await;
    }

    #[test]
    fn reseed_anchors_verify_reports_counts_and_refuses_without_failing_differently() {
        // The operator's pre-flight applies the same rule start-up
        // applies. A usable anchor set verifies; an unusable one is a
        // semantic configuration defect with its own stable exit code.
        let directory = tempfile::tempdir().expect("temp directory");
        let (_, certificate) =
            reseed_fixture::signed_reseed_fixture(1_800_000_000, "anchor", 0x551_001);
        let anchor_path = directory.path().join("anchor.der");
        std::fs::write(&anchor_path, &certificate).expect("write anchor");

        let config_path = directory.path().join("anchors.toml");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[reseed]\nenabled = false\n[[reseed.sources]]\nsigner_id = \"anchor\"\ncertificate_path = {:?}\n",
            directory.path().join("state").to_string_lossy(),
            anchor_path.to_string_lossy(),
        );
        std::fs::write(&config_path, text).expect("write config");

        let outcome = execute(Cli {
            command: Command::ReseedAnchors {
                command: crate::cli::ReseedAnchorsCommand::Verify(
                    crate::cli::ReseedAnchorsVerifyArgs {
                        config: config_path.clone(),
                    },
                ),
            },
        })
        .expect("a usable anchor set verifies");
        match outcome {
            CommandOutcome::AnchorsVerified {
                configured,
                verified,
                refusals,
            } => {
                assert_eq!(configured, 1);
                assert_eq!(verified, 1);
                assert!(refusals.is_empty());
            }
            other => panic!("unexpected outcome: {other:?}"),
        }

        let broken_path = directory.path().join("broken.toml");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[reseed]\nenabled = false\n[[reseed.sources]]\nsigner_id = \"anchor\"\ncertificate_path = {:?}\n",
            directory.path().join("state").to_string_lossy(),
            directory.path().join("absent.der").to_string_lossy(),
        );
        std::fs::write(&broken_path, text).expect("write config");
        let error = execute(Cli {
            command: Command::ReseedAnchors {
                command: crate::cli::ReseedAnchorsCommand::Verify(
                    crate::cli::ReseedAnchorsVerifyArgs {
                        config: broken_path,
                    },
                ),
            },
        })
        .expect_err("an unusable anchor set must fail closed");
        assert_eq!(error.exit_code(), ExitCode::ConfigSemantic);
        let rendered = error.to_string();
        assert!(rendered.contains("unreadable"), "{rendered}");
        assert!(!rendered.contains("absent.der"), "no path may leak");
    }

    #[test]
    fn missing_file_has_unavailable_exit_code() {
        let cli = Cli {
            command: Command::CheckConfig(CheckConfigArgs {
                config: PathBuf::from("missing-config.toml"),
            }),
        };
        let error = execute(cli).expect_err("missing config must fail");
        assert_eq!(error.exit_code(), ExitCode::ConfigUnavailable);
    }

    #[test]
    fn live_run_returns_run_ready() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join("config.toml");
        std::fs::write(
            &path,
            "schema_version = 1\n[router]\ndata_dir = \"state\"\n",
        )
        .expect("write config");
        let cli = Cli {
            command: Command::Run(RunArgs {
                config: path,
                dry_run: false,
            }),
        };
        let outcome = execute(cli).expect("live run should return RunReady");
        assert!(matches!(outcome, CommandOutcome::RunReady { .. }));
    }

    #[test]
    fn parser_exposes_required_commands_and_flags() {
        let cli = Cli::try_parse_from(["i2pr", "run", "--config", "config.toml", "--dry-run"])
            .expect("valid command");
        assert!(matches!(
            cli.command,
            Command::Run(RunArgs { dry_run: true, .. })
        ));
    }

    #[test]
    fn explicit_identity_lifecycle_generates_and_inspects_without_secret_output() {
        let directory = tempfile::tempdir().expect("temp directory");
        let data_dir = directory.path().join("state");
        let config_path = directory.path().join("config.toml");
        std::fs::write(
            &config_path,
            format!(
                "schema_version = 1\n[router]\ndata_dir = {:?}\n",
                data_dir.to_string_lossy()
            ),
        )
        .expect("write config");

        let generated = execute(Cli {
            command: Command::Identity {
                command: IdentityCommand::Generate(IdentityArgs {
                    config: config_path.clone(),
                }),
            },
        })
        .expect("generate identity");
        assert!(matches!(
            generated,
            CommandOutcome::IdentityGenerated { .. }
        ));

        let inspected = execute(Cli {
            command: Command::Identity {
                command: IdentityCommand::Inspect(IdentityArgs {
                    config: config_path,
                }),
            },
        })
        .expect("inspect identity");
        assert_eq!(
            inspected,
            CommandOutcome::IdentityInspected {
                path: data_dir.join("router.identity"),
                summary: IdentitySummary {
                    signing_algorithm: 7,
                    encryption_algorithm: 4,
                },
            }
        );
    }

    #[tokio::test]
    async fn initiator_only_daemon_authenticates_real_loopback_peer_without_tcp_listener() {
        use i2pr_runtime::{
            Ntcp2ResponderIdentity, Ntcp2RuntimeConfig, Ntcp2RuntimeService, Supervisor,
        };
        use i2pr_storage::Ntcp2TransportIdentityStore;

        let temp = tempfile::tempdir().unwrap();
        let local_dir = temp.path().join("local");
        IdentityStore::prepare_directory(&local_dir).unwrap();
        let local = i2pr_crypto::RouterIdentityBundle::generate(&mut i2pr_crypto::OsRng).unwrap();
        IdentityStore::in_data_dir(&local_dir).save(&local).unwrap();
        let local_hash = *local.identity().hash().unwrap().as_bytes();
        let config_text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[reseed]\nenabled = false\n[ssu2]\nenabled = true\nbind_ipv4 = \"127.0.0.1\"\nport = 0\n[transport.ntcp2]\nenabled = true\nqualification_profile = \"initiator_only\"\n",
            local_dir.to_string_lossy(),
        );
        let config = Config::parse(&config_text).unwrap();
        assert!(config.transport.ntcp2.listener_endpoint().is_none());
        assert_eq!(
            crate::ntcp2_activation::ntcp2_activation_scope(&config.transport.ntcp2).unwrap(),
            i2pr_runtime::Ntcp2DialScope::Loopback
        );
        for extra in [
            "listen_port = 17654\n",
            "bind_address = \"127.0.0.1\"\n",
            "public_bind = true\n",
            "publish_bound_address = true\n",
            "[floodfill]\nenabled = true\n",
        ] {
            assert!(
                Config::parse(&(config_text.clone() + extra)).is_err(),
                "{extra}"
            );
        }
        let explicitly_public =
            Config::parse(&(config_text.clone() + "public_dial = true\n")).unwrap();
        assert!(
            explicitly_public
                .transport
                .ntcp2
                .listener_endpoint()
                .is_none()
        );
        assert_eq!(
            crate::ntcp2_activation::ntcp2_activation_scope(&explicitly_public.transport.ntcp2)
                .unwrap(),
            i2pr_runtime::Ntcp2DialScope::Public
        );

        // Directly constructed normalized configuration still fails closed,
        // but publication cannot determine the independently granted dial scope.
        for public_dial in [false, true] {
            let mut incompatible = config.clone();
            incompatible.transport.ntcp2.public_dial = public_dial;
            let scope =
                crate::ntcp2_activation::ntcp2_activation_scope(&incompatible.transport.ntcp2)
                    .unwrap();
            incompatible.transport.ntcp2.publish_bound_address = true;
            assert_eq!(
                crate::ntcp2_activation::ntcp2_activation_scope(&incompatible.transport.ntcp2),
                Ok(scope)
            );
            assert!(matches!(
                build_daemon_graph(&incompatible),
                Err(DaemonError::RuntimeSupervisorFailed(message))
                    if message.contains("initiator_only cannot bind or publish")
            ));
        }

        let remote_dir = temp.path().join("peer");
        IdentityStore::prepare_directory(&remote_dir).unwrap();
        let remote = i2pr_crypto::RouterIdentityBundle::generate(&mut i2pr_crypto::OsRng).unwrap();
        let remote_hash = *remote.identity().hash().unwrap().as_bytes();
        let keys = Ntcp2TransportIdentityStore::in_data_dir(&remote_dir)
            .load_or_generate(remote_hash, &mut i2pr_crypto::OsRng)
            .unwrap();
        let runtime = Ntcp2RuntimeService::new(Ntcp2RuntimeConfig::default()).unwrap();
        let token = i2pr_runtime::CancellationToken::new();
        let scope = runtime.child_scope(&token);
        let mut listener = runtime
            .listen("127.0.0.1:0".parse().unwrap(), &scope)
            .await
            .unwrap();
        let remote_addr = listener.local_addr();
        let remote_bytes = crate::router_i2np::generate_controlled_ntcp2_router_info(
            &remote,
            remote_addr.ip(),
            remote_addr.port(),
            2,
            &keys,
        )
        .unwrap();
        let remote_info = i2pr_proto::RouterInfo::decode(
            &remote_bytes,
            i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .unwrap();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let record = i2pr_netdb::ValidatedRouterInfo::from_router_info(
            remote_info,
            None,
            ValidationContext::new(Date::from_millis(now_ms)),
        )
        .unwrap();
        let bootstrap = Arc::new(Mutex::new(bootstrap::Bootstrap::new(
            RouterInfoStoreConfig::default(),
            config.reseed.clone(),
        )));
        let _ = bootstrap.lock().unwrap().store_mut().insert(record);
        let inspection = Arc::new(InspectionHandles::from_config(&config));
        let lifecycle = crate::service_lifecycle::ServiceLifecycleController::new();
        let graph = build_daemon_graph_inner(
            &config,
            &inspection,
            Some(Arc::clone(&bootstrap)),
            lifecycle.clone(),
        )
        .unwrap();
        let order = graph.startup_order();
        assert!(
            order
                .iter()
                .position(|name| name.as_str() == NTCP2_SERVICE_NAME)
                .unwrap()
                < order
                    .iter()
                    .position(|name| name.as_str() == SSU2_SERVICE_NAME)
                    .unwrap()
        );
        let supervisor = Supervisor::new(graph, Duration::from_secs(10)).unwrap();
        let owner = supervisor.handle();
        let runner = tokio::spawn(async move { supervisor.run().await });
        let (service, initial) = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(service) = inspection.ssu2_runtime_service() {
                    let snapshot = service.committed_router_info().borrow().clone();
                    if snapshot.encoded.as_ref().is_some_and(|bytes| {
                        i2pr_proto::RouterInfo::decode(
                            bytes,
                            i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
                        )
                        .is_ok_and(|info| info.addresses().len() == 2)
                    }) {
                        break (service, snapshot);
                    }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("actual SSU2 owner admits the initiator-only composition");
        let persisted = Ntcp2TransportIdentityStore::in_data_dir(&local_dir)
            .load(local_hash)
            .unwrap();
        let info = i2pr_proto::RouterInfo::decode(
            initial.encoded.as_ref().unwrap(),
            i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .unwrap();
        i2pr_crypto::verify_router_info(&info).unwrap();
        let address = info
            .addresses()
            .iter()
            .find(|address| address.transport_style() == "NTCP2")
            .unwrap();
        let parsed = i2pr_runtime::Ntcp2RouterAddress::parse(address).unwrap();
        assert!(parsed.endpoint().is_none() && parsed.obfuscation_iv().is_none());
        assert_eq!(
            parsed.static_public_key().as_bytes(),
            &persisted.transport().key().public_bytes()
        );

        // Actual daemon outbound worker, only the seeded local peer can be selected.
        let incoming = tokio::time::timeout(Duration::from_secs(25), listener.next())
            .await
            .unwrap()
            .expect("daemon initiates the real TCP link");
        let (incoming, handshake) = tokio::time::timeout(
            Duration::from_secs(5),
            runtime.authenticate_inbound(
                incoming,
                Ntcp2ResponderIdentity::new(
                    keys.transport().key().secret_bytes(),
                    remote_hash,
                    *keys.transport().iv(),
                    2,
                    &remote_bytes,
                ),
                &token,
            ),
        )
        .await
        .unwrap()
        .expect("daemon authenticates from its static-only canonical record");
        assert_eq!(
            handshake.authenticated.peer().router_hash.as_bytes(),
            &local_hash
        );
        assert_eq!(
            handshake
                .authenticated
                .peer()
                .transport_static_key
                .as_bytes(),
            &persisted.transport().key().public_bytes()
        );
        let link = runtime
            .promote_authenticated_inbound(&scope, incoming, handshake, 1)
            .unwrap();
        let current = service.committed_router_info().borrow().clone();
        assert!(
            current.generation > initial.generation,
            "existing publication task re-dated the pin"
        );
        let current_info = i2pr_proto::RouterInfo::decode(
            current.encoded.as_ref().unwrap(),
            i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .unwrap();
        assert_eq!(current_info.addresses(), info.addresses());

        // A second eligible local peer is deliberately held mid-handshake
        // while the real lifecycle owner closes admission.
        let mut second_listener = runtime
            .listen("127.0.0.1:0".parse().unwrap(), &scope)
            .await
            .unwrap();
        let second = i2pr_crypto::RouterIdentityBundle::generate(&mut i2pr_crypto::OsRng).unwrap();
        let second_hash = *second.identity().hash().unwrap().as_bytes();
        let second_dir = temp.path().join("second-peer");
        IdentityStore::prepare_directory(&second_dir).unwrap();
        let second_keys = Ntcp2TransportIdentityStore::in_data_dir(&second_dir)
            .load_or_generate(second_hash, &mut i2pr_crypto::OsRng)
            .unwrap();
        let second_addr = second_listener.local_addr();
        let second_bytes = crate::router_i2np::generate_controlled_ntcp2_router_info(
            &second,
            second_addr.ip(),
            second_addr.port(),
            2,
            &second_keys,
        )
        .unwrap();
        let second_info = i2pr_proto::RouterInfo::decode(
            &second_bytes,
            i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .unwrap();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let second_record = i2pr_netdb::ValidatedRouterInfo::from_router_info(
            second_info,
            None,
            ValidationContext::new(Date::from_millis(now_ms)),
        )
        .unwrap();
        let _ = bootstrap.lock().unwrap().store_mut().insert(second_record);
        let second_incoming = tokio::time::timeout(Duration::from_secs(35), second_listener.next())
            .await
            .unwrap()
            .expect("second real dial before graceful cutoff");
        lifecycle.request_graceful();
        let (second_incoming, second_handshake) = tokio::time::timeout(
            Duration::from_secs(5),
            runtime.authenticate_inbound(
                second_incoming,
                Ntcp2ResponderIdentity::new(
                    second_keys.transport().key().secret_bytes(),
                    second_hash,
                    *second_keys.transport().iv(),
                    2,
                    &second_bytes,
                ),
                &token,
            ),
        )
        .await
        .unwrap()
        .expect("complete already-started handshake");
        let mut rejected = runtime
            .promote_authenticated_inbound(&scope, second_incoming, second_handshake, 2)
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !rejected.snapshot().closed {
                let _ = tokio::time::timeout(
                    Duration::from_millis(100),
                    rejected.recv_i2np_messages(&token),
                )
                .await;
            }
        })
        .await
        .expect("post-cutoff authenticated socket must close");
        assert!(
            !link.snapshot().closed,
            "existing authenticated link is preserved"
        );
        assert!(
            tokio::time::timeout(Duration::from_secs(17), second_listener.next())
                .await
                .is_err(),
            "periodic worker cannot redial after graceful cutoff"
        );
        assert!(
            !link.snapshot().closed,
            "existing link remains throughout the next cadence"
        );
        second_listener.shutdown();
        link.close();
        listener.shutdown();
        token.cancel(i2pr_runtime::CancellationReason::TestHarnessTeardown);
        scope.shutdown().await;
        owner.shutdown(i2pr_runtime::ShutdownReason::Test);
        let _ = tokio::time::timeout(Duration::from_secs(10), runner)
            .await
            .expect("graph joined")
            .unwrap()
            .unwrap();
        assert!(service.committed_router_info().borrow().encoded.is_none());
    }

    #[test]
    fn daemon_graph_contains_no_ntcp2_transport_service() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("valid config");
        let graph = build_daemon_graph(&config).expect("graph builds");
        let names: Vec<_> = graph
            .startup_order()
            .iter()
            .map(|n| n.as_str().to_string())
            .collect();
        assert!(
            !names.iter().any(|n| n == "ntcp2-transport"),
            "service graph must not contain ntcp2-transport, got: {names:?}"
        );
        assert!(
            names.iter().any(|n| n == "lifecycle"),
            "service graph must contain lifecycle, got: {names:?}"
        );
    }

    #[test]
    fn daemon_graph_rejects_ntcp2_enabled_config() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[transport.ntcp2]\nenabled = true\n",
            path.to_string_lossy()
        );
        let err = Config::parse(&text).expect_err("config should reject enabled = true");
        assert!(matches!(
            err,
            crate::config::ConfigError::Semantic {
                field: "transport.ntcp2.qualification_profile",
                ..
            }
        ));
    }

    #[test]
    fn daemon_graph_rejects_enabled_service_tunnels_without_provider() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[service_tunnels]\nenabled = true\n[[service_tunnels.tunnel]]\nid = \"srv\"\nkind = \"generic-server\"\nenabled = true\ntarget = \"127.0.0.1:9090\"\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("service tunnel config is valid");
        let err = build_daemon_graph(&config).expect_err("enabled tunnel must have an owner");
        assert!(matches!(
            err,
            DaemonError::RuntimeSupervisorFailed(message)
                if message.contains("normal-daemon Destination-group provider, which is not active")
        ));
    }

    #[test]
    fn daemon_graph_requires_the_service_tunnel_subsystem_switch() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[ssu2]\nenabled = true\nbind_ipv4 = \"127.0.0.1\"\nport = 0\n[service_tunnels]\nenabled = false\n[[service_tunnels.tunnel]]\nid = \"srv\"\nkind = \"generic-server\"\nenabled = true\ntarget = \"127.0.0.1:9090\"\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("service tunnel config is valid");
        let bootstrap = Arc::new(Mutex::new(bootstrap::Bootstrap::new(
            RouterInfoStoreConfig::default(),
            config.reseed.clone(),
        )));
        let inspection = Arc::new(InspectionHandles::from_config(&config));
        let error = build_daemon_graph_inner(
            &config,
            &inspection,
            Some(bootstrap),
            crate::service_lifecycle::ServiceLifecycleController::new(),
        )
        .expect_err("individual enabled tunnel must honor the subsystem switch");
        assert!(matches!(
            error,
            DaemonError::RuntimeSupervisorFailed(message)
                if message.contains("service_tunnels.enabled = true")
        ));
    }

    #[test]
    fn daemon_graph_registers_enabled_groups_with_bootstrap_provider() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[ssu2]\nenabled = true\nbind_ipv4 = \"127.0.0.1\"\nport = 0\n[service_tunnels]\nenabled = true\n[[service_tunnels.tunnel]]\nid = \"srv\"\nkind = \"generic-server\"\nenabled = true\ntarget = \"127.0.0.1:9090\"\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("service tunnel config is valid");
        let bootstrap = Arc::new(Mutex::new(bootstrap::Bootstrap::new(
            RouterInfoStoreConfig::default(),
            config.reseed.clone(),
        )));
        let inspection = Arc::new(InspectionHandles::from_config(&config));
        let graph = build_daemon_graph_inner(
            &config,
            &inspection,
            Some(bootstrap),
            crate::service_lifecycle::ServiceLifecycleController::new(),
        )
        .expect("normal graph accepts enabled groups with their production provider");
        assert!(
            graph
                .startup_order()
                .iter()
                .any(|service| service.as_str() == "ssu2-router")
        );
    }

    /// Scope item 2: a startup failure must name the service, the
    /// deadline, and what the service was awaiting — for every completion
    /// variant, including the readiness timeout that produced the original
    /// defect.
    #[test]
    fn startup_diagnostic_names_service_deadline_and_expectation() {
        let service = ServiceName::new("sam-bridge").expect("valid service name");
        for completion in [
            i2pr_core::ServiceCompletion::ReadinessTimeout,
            i2pr_core::ServiceCompletion::StartupTimeout,
        ] {
            let rendered = describe_startup_failure(&service, &completion);
            assert!(
                rendered.contains("sam-bridge"),
                "must name the service: {rendered}"
            );
            assert!(
                rendered.contains("readiness deadline"),
                "must name the deadline: {rendered}"
            );
            assert!(
                rendered.contains("startup deadline"),
                "must name the startup deadline: {rendered}"
            );
            assert!(
                rendered.contains(readiness_expectation("sam-bridge")),
                "must name what the service awaited: {rendered}"
            );
        }
    }

    /// A readiness timeout must not degrade back to the bare variant name it
    /// replaced; the diagnostic has to explain itself.
    #[test]
    fn readiness_timeout_diagnostic_explains_the_missing_signal() {
        let service = ServiceName::new(LIFECYCLE_SERVICE_NAME).expect("valid service name");
        let rendered =
            describe_startup_failure(&service, &i2pr_core::ServiceCompletion::ReadinessTimeout);
        assert!(
            rendered.contains("never reported initial readiness"),
            "must explain that no readiness signal arrived: {rendered}"
        );
        assert!(
            !rendered.ends_with("ReadinessTimeout"),
            "must not reduce to the bare variant: {rendered}"
        );
    }

    /// A typed service failure must carry its bounded detail through.
    #[test]
    fn failed_service_detail_reaches_the_startup_diagnostic() {
        let service = ServiceName::new(SAM_SERVICE_NAME).expect("valid service name");
        let detail = i2pr_core::HealthDetail::new("sam-bridge bind failed: address in use")
            .expect("bounded detail");
        let completion = i2pr_core::ServiceCompletion::Failed(i2pr_core::ServiceFailure::new(
            i2pr_core::ServiceFailureCategory::InvalidState,
            Some(detail),
        ));
        let rendered = describe_startup_failure(&service, &completion);
        assert!(
            rendered.contains("address in use"),
            "must carry the failure reason: {rendered}"
        );
    }

    /// Every registered service must be able to describe itself, so the
    /// contract table and the graph cannot drift apart.
    #[test]
    fn readiness_expectation_covers_every_supervised_service() {
        for service in [
            LIFECYCLE_SERVICE_NAME,
            NETDB_BOOTSTRAP_SERVICE_NAME,
            SAM_SERVICE_NAME,
            I2CP_SERVICE_NAME,
            I2PCONTROL_SERVICE_NAME,
            CONSOLE_SERVICE_NAME,
            ADDRESSBOOK_REFRESH_SERVICE_NAME,
            SIGNED_NEWS_REFRESH_SERVICE_NAME,
            NETDB_PARTICIPATION_SERVICE_NAME,
            SSU2_SERVICE_NAME,
        ] {
            let expectation = readiness_expectation(service);
            assert_ne!(
                expectation, "supervised service running",
                "{service} has no specific readiness expectation"
            );
            assert!(
                expectation.len() <= i2pr_core::MAX_HEALTH_DETAIL_BYTES,
                "{service} expectation exceeds the bounded health-detail limit"
            );
        }
    }

    // -----------------------------------------------------------------------
    // The daemon's NetDB participation owner.
    // -----------------------------------------------------------------------

    /// A minimal configuration with the routing table off, which is the
    /// shipped default.
    const PARTICIPATION_DEFAULT_CONFIG: &str =
        "schema_version = 1\n[router]\ndata_dir = \"./state\"\n";

    /// A configuration with the routing table on.
    const PARTICIPATION_ENABLED_CONFIG: &str = "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[netdb]\nrouting_table_enabled = true\n";

    /// Builds a validated floodfill RouterInfo.
    fn participation_floodfill(seed: u64) -> i2pr_netdb::ValidatedRouterInfo {
        use i2pr_crypto::RouterIdentityBundle;
        use i2pr_proto::Mapping;
        use rand_chacha::ChaCha8Rng;
        use rand_core::SeedableRng;

        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let signer = RouterIdentityBundle::generate(&mut rng).expect("deterministic test identity");
        let published = Date::from_millis(1_000);
        let mut options = Mapping::builder();
        options.insert("caps".to_owned(), "Nf".to_owned()).unwrap();
        let info = signer
            .sign_router_info(published, Vec::new(), Vec::new(), options.build().unwrap())
            .expect("sign");
        i2pr_netdb::ValidatedRouterInfo::from_router_info(
            info,
            None,
            ValidationContext::new(published),
        )
        .expect("validate")
    }

    /// Builds the participation state for one configuration.
    fn participation_for(text: &str) -> (Config, NetDbParticipation) {
        let config = Config::parse(text).expect("valid configuration");
        let participation =
            NetDbParticipation::new(&config, RouterHash::from_bytes([7u8; 32]), 1_000);
        (config, participation)
    }

    /// The operator's switch is real.
    ///
    /// `netdb.exploration_enabled` says whether the router runs exploratory
    /// lookups. Until this plan the key was read by **nothing** — it was
    /// parsed, defaulted and cross-validated, and the exploration ran
    /// whenever the routing table was on.
    #[test]
    fn the_operator_switch_starts_and_stops_the_exploratory_request() {
        let lifecycle = crate::service_lifecycle::ServiceLifecycleController::new();
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let base = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[netdb]\nrouting_table_enabled = true\n",
            path.to_string_lossy()
        );

        /// A bootstrap that holds one validated floodfill, so the routing
        /// table has a peer to name.
        fn bootstrap_with_a_floodfill(config: &Config) -> Arc<Mutex<bootstrap::Bootstrap>> {
            let mut bootstrap =
                bootstrap::Bootstrap::new(RouterInfoStoreConfig::default(), config.reseed.clone());
            let _ = bootstrap
                .store_mut()
                .insert(participation_floodfill(0x5140_0001));
            Arc::new(Mutex::new(bootstrap))
        }

        // The switch off — the documented default: no exploratory request.
        let config = Config::parse(&base).expect("valid configuration");
        assert!(
            !config.netdb.exploration_enabled,
            "the exploration must be off by default"
        );
        let bootstrap = bootstrap_with_a_floodfill(&config);
        let (_config, participation) = participation_for(&base);
        let population = crate::netdb_participation::ValidatedStorePopulationSource::new(
            Some(&bootstrap),
            &participation.population_refusals,
        );
        participation.populate_routing_table(&population, &[]);
        participation.drive_discovery(Some(&bootstrap), 1_000, &lifecycle);
        assert!(
            participation.discovery.take_dispatch().is_none(),
            "the operator switched the exploration off, so no request is composed"
        );

        // The switch on: the exploratory request is composed.
        let enabled = format!("{base}exploration_enabled = true\n");
        let config = Config::parse(&enabled).expect("valid configuration");
        assert!(config.netdb.exploration_enabled);
        let bootstrap = bootstrap_with_a_floodfill(&config);
        let (_, participation) = participation_for(&enabled);
        participation.discovery.set_reply_path(Some(
            i2pr_netdb::ReplyPath::new(RouterHash::from_bytes([0x52; 32]), 0x0051_4007)
                .expect("reply path"),
        ));
        let population = crate::netdb_participation::ValidatedStorePopulationSource::new(
            Some(&bootstrap),
            &participation.population_refusals,
        );
        participation.populate_routing_table(&population, &[]);
        participation.drive_discovery(Some(&bootstrap), 1_000, &lifecycle);
        let dispatch = participation
            .discovery
            .take_dispatch()
            .expect("the switched-on exploration must compose a request");
        assert!(
            matches!(
                dispatch,
                crate::netdb_participation::DiscoveryDispatch::Send { .. }
            ),
            "the request must be dispatchable: {dispatch:?}"
        );
        assert_eq!(
            participation.discovery.counters().explorations_started,
            1,
            "one exploratory request must have been composed"
        );
        assert!(participation.discovery.exploration_in_flight());

        lifecycle.request_graceful();
        // Advance past the bounded outstanding lookup's deadline. The
        // real maintenance operation expires it but cannot compose another.
        participation.drive_discovery(Some(&bootstrap), 601_000, &lifecycle);
        assert!(!participation.discovery.exploration_in_flight());
        assert_eq!(participation.discovery.counters().explorations_expired, 1);
        assert_eq!(participation.discovery.counters().explorations_started, 1);
        assert!(participation.discovery.take_dispatch().is_none());
    }

    /// With the routing table off — the shipped default — the
    /// shared consumer answers every request with `Disabled` and nothing
    /// else happens: no table population, no maintenance tick, and no
    /// counter other than the disabled fallback moves.
    #[test]
    fn the_default_off_netdb_participation_owner_is_inert() {
        let (config, participation) = participation_for(PARTICIPATION_DEFAULT_CONFIG);
        assert!(
            !config.netdb.routing_table_enabled,
            "the routing table must be off by default"
        );
        let consumer = Arc::clone(&participation.routing_table);
        assert!(!consumer.is_enabled());
        assert!(consumer.is_empty(), "an inert owner must populate no table");
        assert_eq!(consumer.len(), 0);
        assert_eq!(
            consumer.counters(),
            crate::netdb_participation::RoutingTableCounters::default(),
            "an inert owner must not move any counter"
        );
        assert_eq!(
            participation
                .profiles
                .with(|driver| driver.receipt_count())
                .unwrap_or(0),
            0,
            "an inert owner must run no maintenance pass"
        );
        assert_eq!(
            participation
                .profiles
                .with(|driver| driver.store().len())
                .unwrap_or(0),
            0,
            "an inert owner must learn no peer"
        );

        let store = RouterInfoStore::with_config(RouterInfoStoreConfig::default());
        let key = RouterHash::from_bytes([3u8; 32]);
        assert_eq!(
            consumer.candidates(&store, &key, &[]),
            crate::netdb_participation::RoutingTableCandidates::Fallback(
                crate::netdb_participation::RoutingTableFallback::Disabled
            )
        );
        let counters = consumer.counters();
        assert_eq!(counters.answered, 0);
        assert_eq!(counters.fell_back_no_candidate, 0);
        assert_eq!(counters.fell_back_disabled, 1);
        assert_eq!(counters.fell_back(), 1);
    }

    /// With the routing table on, the consumer indexes a
    /// validated floodfill with its own signed evidence and then answers
    /// with the closest-first table, falling back with a counted reason for
    /// a key it cannot serve.
    #[test]
    fn the_enabled_netdb_participation_owner_indexes_and_answers() {
        let (config, participation) = participation_for(PARTICIPATION_ENABLED_CONFIG);
        assert!(config.netdb.routing_table_enabled);
        let consumer = Arc::clone(&participation.routing_table);
        assert!(consumer.is_enabled());

        let peer = participation_floodfill(0x4970_0001);
        let peer_key = peer.key();
        assert_eq!(
            consumer.index(&peer),
            Some(i2pr_netdb::TableInsertOutcome::Inserted),
            "a validated floodfill enters the table with its own signed evidence"
        );
        assert_eq!(consumer.len(), 1);

        // The NetDB holds the peer, so the table can answer with it.
        let mut store = RouterInfoStore::with_config(RouterInfoStoreConfig::default());
        store.insert(peer.clone());
        let routing_key = i2pr_netdb::daily_routing_key(&peer_key, Date::from_millis(1_000))
            .map(RouterHash::from_hash)
            .expect("routing key");
        match consumer.candidates(&store, &routing_key, &[]) {
            crate::netdb_participation::RoutingTableCandidates::Table(candidates) => {
                assert_eq!(candidates, vec![peer_key]);
            }
            other => panic!("the table must answer with its candidate: {other:?}"),
        }
        assert_eq!(consumer.counters().answered, 1);

        // A key the table cannot serve — the peer is not in the NetDB, so it
        // is pending rather than queryable — falls back with its reason.
        let empty = RouterInfoStore::with_config(RouterInfoStoreConfig::default());
        assert_eq!(
            consumer.candidates(&empty, &routing_key, &[]),
            crate::netdb_participation::RoutingTableCandidates::Fallback(
                crate::netdb_participation::RoutingTableFallback::NoCandidate
            )
        );
        let counters = consumer.counters();
        assert_eq!(counters.answered, 1);
        assert_eq!(counters.fell_back_no_candidate, 1);
        assert_eq!(counters.fell_back_disabled, 0);
        assert_eq!(counters.fell_back(), 1);
    }

    /// A peer whose own record does not advertise `f` never
    /// enters the table on its own evidence.
    #[test]
    fn the_netdb_participation_owner_refuses_a_peer_that_is_not_a_floodfill() {
        use i2pr_crypto::RouterIdentityBundle;
        use i2pr_proto::Mapping;
        use rand_chacha::ChaCha8Rng;
        use rand_core::SeedableRng;

        let (_config, participation) = participation_for(PARTICIPATION_ENABLED_CONFIG);
        let consumer = Arc::clone(&participation.routing_table);
        let mut rng = ChaCha8Rng::seed_from_u64(0x4970_0002);
        let signer = RouterIdentityBundle::generate(&mut rng).expect("deterministic test identity");
        let published = Date::from_millis(1_000);
        let mut options = Mapping::builder();
        options.insert("caps".to_owned(), "N".to_owned()).unwrap();
        let info = signer
            .sign_router_info(published, Vec::new(), Vec::new(), options.build().unwrap())
            .expect("sign");
        let plain = i2pr_netdb::ValidatedRouterInfo::from_router_info(
            info,
            None,
            ValidationContext::new(published),
        )
        .expect("validate");
        assert_eq!(
            consumer.index(&plain),
            Some(i2pr_netdb::TableInsertOutcome::RejectedNotFloodfill)
        );
        assert!(consumer.is_empty());
    }

    /// A corrupt projection and a projection built for another
    /// UTC day are discarded and counted, and neither is ever applied.
    #[test]
    fn the_netdb_participation_owner_discards_a_corrupt_projection() {
        let directory = tempfile::tempdir().expect("temp directory");
        let now_ms = 1_700_000_000_000;
        let day = projection_day(now_ms).expect("a UTC day");
        let path = directory.path().join(format!(
            "{PROFILE_PROJECTION_FILE_PREFIX}{day}{PROFILE_PROJECTION_FILE_SUFFIX}"
        ));
        std::fs::write(&path, b"not a projection").expect("write projection");

        let (_config, participation) = participation_for(PARTICIPATION_ENABLED_CONFIG);
        participation.load_projection(directory.path(), now_ms);
        assert_eq!(
            participation.discarded_projections.load(Ordering::Relaxed),
            1
        );
        assert_eq!(
            participation.restored_projections.load(Ordering::Relaxed),
            0
        );
        assert_eq!(
            participation
                .profiles
                .with(|driver| driver.store().len())
                .unwrap_or(0),
            0,
            "a discarded projection must never be applied"
        );
    }

    /// A projection built for another UTC day is stale. It is
    /// discarded and counted, and it is never applied.
    #[test]
    fn the_netdb_participation_owner_discards_a_projection_from_another_day() {
        let directory = tempfile::tempdir().expect("temp directory");
        let now_ms = 1_700_000_000_000;
        let stale_day = projection_day(now_ms - 24 * 60 * 60 * 1_000).expect("a UTC day");
        assert_ne!(stale_day, projection_day(now_ms).expect("a UTC day"));
        let path = directory.path().join(format!(
            "{PROFILE_PROJECTION_FILE_PREFIX}{stale_day}{PROFILE_PROJECTION_FILE_SUFFIX}"
        ));
        std::fs::write(&path, b"a stale projection").expect("write projection");

        let (_config, participation) = participation_for(PARTICIPATION_ENABLED_CONFIG);
        participation.load_projection(directory.path(), now_ms);
        assert_eq!(
            participation.discarded_projections.load(Ordering::Relaxed),
            1
        );
        assert_eq!(
            participation.restored_projections.load(Ordering::Relaxed),
            0
        );
        assert!(!path.exists(), "a stale projection must not be left behind");
    }

    /// A projection of the current UTC day is applied, and the
    /// round trip survives a restart.
    #[test]
    fn the_netdb_participation_owner_applies_a_current_projection() {
        let directory = tempfile::tempdir().expect("temp directory");
        let now_ms = 1_700_000_000_000;
        let day = projection_day(now_ms).expect("a UTC day");
        let peer = participation_floodfill(0x4970_0003);
        let peer_key = peer.key();

        // Build a projection whose peer answered, and persist it.
        let (_config, writer) = participation_for(PARTICIPATION_ENABLED_CONFIG);
        writer.profiles.with(|driver| driver.advance_time(now_ms));
        writer.profiles.with(|driver| driver.learn(peer.clone()));
        writer
            .profiles
            .with(|driver| driver.observe_answered(&peer_key));
        writer.persist_projection(directory.path(), now_ms);
        let path = directory.path().join(format!(
            "{PROFILE_PROJECTION_FILE_PREFIX}{day}{PROFILE_PROJECTION_FILE_SUFFIX}"
        ));
        assert!(path.exists(), "the projection must be persisted");

        // A fresh owner that already holds the peer applies the projection
        // and the peer's profile state comes back with it.
        let (_config, reader) = participation_for(PARTICIPATION_ENABLED_CONFIG);
        reader.profiles.with(|driver| driver.advance_time(now_ms));
        reader.profiles.with(|driver| driver.learn(peer.clone()));
        let state_before = reader
            .profiles
            .with(|driver| {
                driver
                    .store()
                    .profile(&peer_key)
                    .map(|profile| profile.state())
            })
            .flatten();
        assert_eq!(
            state_before,
            Some(i2pr_netdb::ProfileState::NeverTried),
            "a freshly learned peer has never been contacted"
        );

        reader.load_projection(directory.path(), now_ms);
        assert_eq!(reader.restored_projections.load(Ordering::Relaxed), 1);
        assert_eq!(reader.discarded_projections.load(Ordering::Relaxed), 0);
        let state_after = reader
            .profiles
            .with(|driver| {
                driver
                    .store()
                    .profile(&peer_key)
                    .map(|profile| profile.state())
            })
            .flatten();
        assert_eq!(
            state_after,
            Some(i2pr_netdb::ProfileState::Answered),
            "the current projection must be applied"
        );
    }

    /// A peer test's requested helper resolves first, and may resolve
    /// while an exploration is in flight; the exploration's named peer
    /// waits behind it.
    #[test]
    fn drive_live_discovery_prioritises_a_requested_resolution() {
        let config_text = format!("{PARTICIPATION_ENABLED_CONFIG}exploration_enabled = true\n");
        let (config, participation) = participation_for(&config_text);
        participation.discovery.set_reply_path(Some(
            i2pr_netdb::ReplyPath::new(RouterHash::from_bytes([0x53; 32]), 0x0051_4008)
                .expect("reply path"),
        ));
        let mut bootstrap =
            bootstrap::Bootstrap::new(RouterInfoStoreConfig::default(), config.reseed.clone());
        let floodfill = participation_floodfill(0x5140_0002);
        let floodfill_key = floodfill.key();
        let _ = bootstrap.store_mut().insert(floodfill.clone());
        assert_eq!(
            participation.routing_table.index(&floodfill),
            Some(i2pr_netdb::TableInsertOutcome::Inserted)
        );
        let bootstrap = Arc::new(Mutex::new(bootstrap));

        let key_for = |hash: &RouterHash| {
            i2pr_netdb::daily_routing_key(hash, Date::from_millis(1_000))
                .map(RouterHash::from_hash)
                .expect("routing key")
        };
        let named = RouterHash::from_bytes([0x6B; 32]);
        let requested = RouterHash::from_bytes([0x6A; 32]);
        assert_ne!(named, floodfill_key);
        assert_ne!(requested, floodfill_key);

        let search_key = RouterHash::from_bytes([0x5E; 32]);
        let first = {
            let guard = bootstrap.lock().expect("bootstrap");
            participation.discovery.begin_exploration(
                guard.store(),
                search_key,
                key_for(&search_key),
                None,
            )
        };
        let asked = match first {
            crate::netdb_participation::DiscoveryDispatch::Send { peer, .. } => peer,
            other => panic!("the exploration must be dispatchable: {other:?}"),
        };
        let reply = i2pr_proto::DatabaseSearchReplyMessage {
            key: *search_key.as_hash(),
            peer_hashes: vec![*named.as_hash()],
            from: *asked.as_hash(),
        };
        participation
            .discovery
            .ingest_search_reply(&reply)
            .expect("the exploration reply is ingested");
        assert!(
            participation
                .discovery
                .pending_resolutions()
                .contains(&named)
        );
        assert!(!participation.discovery.exploration_in_flight());

        assert!(participation.discovery.request_resolution(requested));
        let second_key = RouterHash::from_bytes([0x5F; 32]);
        let second = {
            let guard = bootstrap.lock().expect("bootstrap");
            participation.discovery.begin_exploration(
                guard.store(),
                second_key,
                key_for(&second_key),
                None,
            )
        };
        assert!(
            matches!(
                second,
                crate::netdb_participation::DiscoveryDispatch::Send { .. }
            ),
            "the second exploration must be dispatchable: {second:?}"
        );
        assert!(participation.discovery.exploration_in_flight());
        let store = bootstrap.lock().expect("bootstrap");
        assert_eq!(
            participation
                .discovery
                .pending_resolution_target(store.store()),
            Some(requested),
            "the requested target is offered before the exploration's named peer"
        );
        drop(store);

        let lifecycle = crate::service_lifecycle::ServiceLifecycleController::new();
        participation.drive_discovery(Some(&bootstrap), 1_000, &lifecycle);
        let dispatch = participation
            .discovery
            .take_dispatch()
            .expect("the requested resolution must be composed");
        let crate::netdb_participation::DiscoveryDispatch::Send { message, .. } = dispatch else {
            panic!("the requested resolution must be dispatchable: {dispatch:?}");
        };
        assert_eq!(message.lookup_type, 2);
        assert_eq!(message.key, *requested.as_hash());
        assert!(participation.discovery.resolution_in_flight());
        assert!(
            participation.discovery.exploration_in_flight(),
            "the exploration stays in flight beside the requested resolution"
        );
        assert!(
            participation
                .discovery
                .pending_resolutions()
                .contains(&named),
            "the exploration's named peer is not consumed by the requested resolution"
        );
        assert!(
            participation
                .discovery
                .requested_resolutions()
                .contains(&requested),
            "the requested target stays queued until its lookup ends"
        );

        // A second tick while the requested lookup is in flight starts
        // no second resolution and leaves the exploration untouched.
        participation.drive_discovery(Some(&bootstrap), 1_001, &lifecycle);
        assert!(participation.discovery.take_dispatch().is_none());
        assert!(participation.discovery.exploration_in_flight());
    }
}
