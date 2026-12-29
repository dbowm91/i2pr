//! The publication's **bounded** acknowledgement handoff.
//!
//! The router's own RouterInfo publication runs on its **own task**
//! (`run_router_info_publication_task` in this module),
//! and the SSU2 service's `select!` loop never awaits it. The loop still
//! sees the floodfill's inbound `DeliveryStatus`, so the acknowledgement
//! has to cross the boundary — and it crosses it over a **bounded**
//! channel that the loop never blocks on.
//!
//! The reference never blocks its transport's loop on a handshake: i2pd
//! 2.61.0 posts the send and ignores the returned future
//! (`libi2pd/Transports.cpp:483-496`), and Java I2P 2.13.0 runs the
//! publication as a job on its own pool (`PublishLocalRouterInfoJob`,
//! `JobQueue.java:163`) whose store is handed to a `FloodfillStoreJob`
//! with its own `PUBLISH_TIMEOUT`
//! (`FloodfillNetworkDatabaseFacade.java:174`).
//!
//! A full channel is **not** a dropped acknowledgement: it is counted as
//! **unmatched**, which is the existing refusal defined for an
//! acknowledgement that names no live attempt. Nothing is ever dropped
//! silently, and the loop is never blocked.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::router_info_publication::RouterInfoPublicationOwner;

/// The capacity of the publication's acknowledgement handoff.
///
/// The channel is bounded: the transport's service loop hands the
/// acknowledgement over and moves on, so a publication that is not
/// draining its inbox can never make the loop wait.
pub const PUBLICATION_ACKNOWLEDGEMENT_CAPACITY: usize = 16;

/// The publication's ladder tick, in milliseconds.
///
/// The ladder's tick belongs to the **publication's** task. The
/// transport's service loop gains no timer: it carries none of the
/// publication's ticks, and the publication's ticks carry none of the
/// transport's work.
///
/// The period is the loop's own 100 millisecond cadence, which is how
/// quickly the reference's `ROUTER_INFO_CONFIRMATION_TIMEOUT` deadline
/// is noticed.
pub const PUBLICATION_LADDER_TICK_MS: u64 = 100;

/// The bounded wait for the composed NTCP2 endpoint before the publication
/// task publishes without a public NTCP2 address.
///
/// The SSU2 service starts this task before the NTCP2 service binds its
/// listener, and the first publication check runs at once. Without a bounded
/// wait that check can publish an SSU2-only record and skip the classed NTCP2
/// install for a full publication period. After this grace the publication
/// proceeds without NTCP2, so a failed optional NTCP2 service cannot stall
/// SSU2 publication.
pub const PUBLIC_NTCP2_ENDPOINT_WAIT_MS: u64 = 30_000;

/// The transport's service loop's end of the acknowledgement handoff.
///
/// The loop holds one of these and calls [`PublicationAcknowledgementHandoff::acknowledge`]
/// for every inbound `DeliveryStatus`. The call never blocks and never
/// awaits.
#[derive(Clone, Debug)]
pub struct PublicationAcknowledgementHandoff {
    sender: tokio::sync::mpsc::Sender<u32>,
    overflow: Arc<AtomicU64>,
}

impl PublicationAcknowledgementHandoff {
    /// Hands one inbound acknowledgement to the publication's task.
    ///
    /// Returns `true` when the acknowledgement was handed over, and
    /// `false` when it could not be: the channel is bounded and the loop
    /// is **never** blocked. A refused acknowledgement is counted as
    /// **unmatched**, and it is never dropped silently.
    pub fn acknowledge(&self, message_id: u32) -> bool {
        match self.sender.try_send(message_id) {
            Ok(()) => true,
            Err(_) => {
                self.overflow.fetch_add(1, Ordering::AcqRel);
                false
            }
        }
    }
}

/// The publication's task's end of the acknowledgement handoff.
#[derive(Debug)]
pub struct PublicationAcknowledgementInbox {
    receiver: tokio::sync::mpsc::Receiver<u32>,
    overflow: Arc<AtomicU64>,
}

impl PublicationAcknowledgementInbox {
    /// Receives the next inbound acknowledgement's message id.
    ///
    /// The receive is cancel-safe: the publication's task may drop it and
    /// come back to it without losing an acknowledgement.
    pub async fn recv(&mut self) -> Option<u32> {
        self.receiver.recv().await
    }

    /// Folds the acknowledgements the bounded channel could not take into
    /// the publication's counters, under the **unmatched** reason.
    ///
    /// The count is the number of acknowledgements the transport's loop
    /// could not hand over. They are refused exactly as an
    /// acknowledgement that names no live attempt is refused, so the two
    /// are never merged into one another.
    pub fn fold_overflow(&self, owner: &mut RouterInfoPublicationOwner) -> u64 {
        let count = self.overflow.swap(0, Ordering::AcqRel);
        owner.schedule_mut().record_unmatched_count(count);
        count
    }
}

/// Builds the publication's bounded acknowledgement handoff.
///
/// The channel's capacity is bounded and never zero: a zero-capacity
/// channel would refuse every acknowledgement, which is not a handoff.
pub fn publication_acknowledgement_channel(
    capacity: usize,
) -> (
    PublicationAcknowledgementHandoff,
    PublicationAcknowledgementInbox,
) {
    let (sender, receiver) = tokio::sync::mpsc::channel(capacity.max(1));
    let overflow = Arc::new(AtomicU64::new(0));
    (
        PublicationAcknowledgementHandoff {
            sender,
            overflow: Arc::clone(&overflow),
        },
        PublicationAcknowledgementInbox { receiver, overflow },
    )
}

/// The publication's task inputs.
///
/// The task owns its whole world — the owner, the transport
/// capability, the identity, the store handle and the inbox — so the
/// transport's service loop holds **none** of the publication's state and
/// there is exactly one owner of the cycle.
pub struct RouterInfoPublicationTask {
    /// The publication's owner: the schedule, the cycle, the correlator
    /// and the cycle's record.
    pub publication_owner: crate::router_info_publication::RouterInfoPublicationOwner,
    /// The narrow transport capability the publication's delivery uses.
    pub handle: crate::router_i2np::Ssu2PublicationHandle,
    /// The router's own identity, for the cycle's re-dating.
    pub bundle: Arc<i2pr_crypto::RouterIdentityBundle>,
    /// The router-wide store the selection reads.
    pub bootstrap: Option<Arc<Mutex<crate::bootstrap::Bootstrap>>>,
    /// The publication's message-id randomness.
    pub rng: rand_chacha::ChaCha8Rng,
    /// The bounded inbox of inbound acknowledgements.
    pub inbox: PublicationAcknowledgementInbox,
    /// The dial timeout the publication's own delivery uses.
    pub dial_timeout: std::time::Duration,
    /// The SSU2 qualification profile the dial is built under.
    pub qualification_profile: crate::config::Ssu2QualificationProfile,
    /// The operator's `ssu2.public_dial` grant.
    ///
    /// The publication uses this grant when a target has no session yet.
    /// It does not force the grant off.
    pub public_dial: bool,
    /// The operator's `ssu2.publish_bound_address` grant.
    ///
    /// A loopback or private host is a publishable direct address only
    /// when this is set. A globally routable host does not need it.
    pub publish_bound_address: bool,
    /// The owner of the router's own published address.
    ///
    /// The owner is constructed once, from the operator's opt-in, and it
    /// runs on the publication's **own** task: it starts no timer and no
    /// listener of its own, and the transport's service loop never awaits
    /// it.
    pub self_publication: crate::self_publication::SelfPublicationOwner,
    /// The live cell the owner's counter snapshot is published
    /// into, so the running router's own published-address posture is
    /// observable through the inspection plane.
    ///
    /// The cell carries counts and stable reason labels only.
    pub self_publication_counters: Arc<crate::i2pcontrol_inspection::SelfPublicationCounterCell>,
    /// The NTCP2 endpoint the re-dated record's NTCP2 address must
    /// name before the SSU2 owner will install it.
    ///
    /// The endpoint is the router's **separately bound** listener, supplied
    /// by the composition root. It is never inferred from the record: the
    /// install gate's whole purpose is to compare the record's NTCP2 address
    /// against an endpoint the record did not choose.
    ///
    /// `None` means the router has no NTCP2 listener, and a record that
    /// names an NTCP2 address is then refused exactly as before.
    pub ntcp2_endpoint: Option<std::net::SocketAddr>,
    /// Live NTCP2 listener endpoint supplied only for the self-publication
    /// refresh. Floodfill dual activation does not read this cell.
    pub composed_ntcp2_endpoint: tokio::sync::watch::Receiver<Option<std::net::SocketAddr>>,
    /// Scope for [`Self::composed_ntcp2_endpoint`] from
    /// `ntcp2_activation_scope`.
    pub publication_ntcp2_scope: i2pr_runtime::Ntcp2DialScope,
    /// Placeholder address for a composed socket when publication is withheld.
    pub ntcp2_withhold_placeholder: i2pr_proto::RouterAddress,
    /// Declared external host for a public published NTCP2 address (ADR 0048).
    pub ssu2_external_ipv4: Option<std::net::Ipv4Addr>,
    /// The RouterInfo installed at bind time, before any publication refresh.
    ///
    /// The self-publication refresh can replace the installed record with an
    /// address-less withdrawal. The public dual-transport install still needs
    /// the declared-external SSU2 base, and this snapshot keeps it available
    /// without reading the installed record back out of the runtime.
    pub base_router_info: Vec<u8>,
    /// Identity-bound NTCP2 keys the published address must carry.
    pub ntcp2_transport: Option<std::sync::Arc<i2pr_storage::Ntcp2TransportIdentityMaterial>>,
    /// Router state directory for lazy NTCP2 transport identity load.
    pub data_dir: std::path::PathBuf,
    /// Inspection plane the running router publishes snapshots into.
    pub inspection: std::sync::Arc<crate::i2pcontrol_inspection::InspectionHandles>,
    /// Cleared when the router is shutting down. A cleared flag skips a new
    /// publication dial so the sessions already open can close.
    pub admit_new_sessions: Arc<AtomicBool>,
    /// The scope the NTCP2 endpoint is allowed to live in.
    ///
    /// The scope is supplied by the composition root and is never widened
    /// here: an endpoint outside the scope is refused exactly as the
    /// controlled profile refuses a non-loopback one.
    pub ntcp2_scope: i2pr_runtime::Ntcp2DialScope,
    /// Shared bandwidth enforcement shaper for the public capacity letter.
    pub capacity_bandwidth: Option<i2pr_runtime::BandwidthGovernor>,
    /// Operator share passed to the capacity eligibility gate each tick.
    pub bandwidth_share_percent: u8,
}

impl std::fmt::Debug for RouterInfoPublicationTask {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The identity bundle carries private key material and
        // has no debug representation of its own, so this prints no field
        // at all.
        formatter
            .debug_struct("RouterInfoPublicationTask")
            .finish_non_exhaustive()
    }
}

fn wall_clock_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

/// The task owns the publication's whole world: the owner (the schedule,
/// the cycle, the correlator and the cycle's record), the transport
/// capability, the identity and the acknowledgement inbox. The transport's
/// service loop holds **none** of it.
pub(crate) async fn run_router_info_publication_task(
    task: RouterInfoPublicationTask,
    cancellation: i2pr_runtime::CancellationToken,
) -> Result<(), i2pr_runtime::ChildTaskFailure> {
    let RouterInfoPublicationTask {
        mut publication_owner,
        handle,
        bundle,
        bootstrap,
        mut rng,
        mut inbox,
        dial_timeout,
        qualification_profile,
        public_dial,
        publish_bound_address,
        self_publication,
        self_publication_counters,
        ntcp2_endpoint,
        composed_ntcp2_endpoint,
        publication_ntcp2_scope,
        ntcp2_withhold_placeholder,
        ssu2_external_ipv4,
        base_router_info,
        mut ntcp2_transport,
        data_dir,
        inspection,
        ntcp2_scope,
        admit_new_sessions,
        capacity_bandwidth,
        bandwidth_share_percent,
    } = task;
    let mut publication_tick = tokio::time::interval(std::time::Duration::from_millis(
        crate::router_info_publication::PUBLICATION_INITIAL_INTERVAL_MS,
    ));
    publication_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut publication_ladder_tick =
        tokio::time::interval(std::time::Duration::from_millis(PUBLICATION_LADDER_TICK_MS));
    publication_ladder_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut public_ntcp2_endpoint_wait: Option<tokio::time::Instant> = None;
    loop {
        inbox.fold_overflow(&mut publication_owner);
        tokio::select! {
            _ = cancellation.cancelled() => {
                publication_owner.halt_cycle();
                publication_owner.schedule_mut().record_cancelled();
                break;
            }
            Some(message_id) = inbox.recv() => {
                match publication_owner.confirm(message_id) {
                    crate::router_info_publication::PublicationConfirmation::Confirmed {
                        request_id,
                    } => {
                        tracing::info!(
                            request_id,
                            "router RouterInfo publication acknowledged by the network"
                        );
                    }
                    crate::router_info_publication::PublicationConfirmation::Unmatched => {
                        tracing::debug!(
                            "router RouterInfo publication acknowledgement matched no live attempt"
                        );
                    }
                }
            }
            _ = publication_tick.tick() => {
                if !admit_new_sessions.load(Ordering::Acquire) {
                    tracing::info!(
                        "router RouterInfo publication is not opening sessions during graceful shutdown"
                    );
                    continue;
                }
                let now_ms = wall_clock_ms();
                if publication_owner.is_due(now_ms) {
                    let composed_endpoint = *composed_ntcp2_endpoint.borrow();
                    if ntcp2_transport.is_none()
                        && composed_endpoint.is_some()
                        && let Ok(router_hash) = bundle.identity().hash()
                    {
                        ntcp2_transport =
                            i2pr_storage::Ntcp2TransportIdentityStore::in_data_dir(&data_dir)
                                .load_or_generate(
                                    *router_hash.as_bytes(),
                                    &mut i2pr_crypto::OsRng,
                                )
                                .ok()
                                .map(std::sync::Arc::new);
                    }
                    let declared_external_suppressed =
                        handle.service().declared_external_session_suppressed();
                    let public_ntcp2_install_expected = !declared_external_suppressed
                        && publication_ntcp2_scope == i2pr_runtime::Ntcp2DialScope::Public
                        && ssu2_external_ipv4.is_some_and(|address| {
                            i2pr_runtime::is_globally_routable_unicast(std::net::IpAddr::V4(
                                address,
                            ))
                        })
                        && ntcp2_transport.is_some();
                    if public_ntcp2_install_expected && composed_endpoint.is_none() {
                        let wait = match public_ntcp2_endpoint_wait {
                            Some(wait) => wait,
                            None => {
                                let wait = tokio::time::Instant::now();
                                public_ntcp2_endpoint_wait = Some(wait);
                                tracing::info!(
                                    "router RouterInfo publication is waiting for the NTCP2 endpoint"
                                );
                                wait
                            }
                        };
                        if wait.elapsed()
                            < std::time::Duration::from_millis(PUBLIC_NTCP2_ENDPOINT_WAIT_MS)
                        {
                            continue;
                        }
                        tracing::warn!(
                            "router RouterInfo publication did not see the NTCP2 endpoint within its bounded wait and publishes without the public NTCP2 address"
                        );
                    }
                    public_ntcp2_endpoint_wait = None;
                    let router_hash = bundle
                        .identity()
                        .hash()
                        .map(|hash| *hash.as_bytes())
                        .unwrap_or([0u8; 32]);
                    let mut published_ntcp2_storage = None;
                    let ntcp2_publication = composed_endpoint.and_then(|endpoint| {
                        let Some(transport) = ntcp2_transport.as_deref() else {
                            if self_publication.ntcp2_publish_granted() {
                                return None;
                            }
                            return Some(crate::self_publication::Ntcp2Publication {
                                address: &ntcp2_withhold_placeholder,
                                endpoint,
                                scope: publication_ntcp2_scope,
                            });
                        };
                        crate::router_i2np::ntcp2_composed_publication_handoff(
                            endpoint,
                            publication_ntcp2_scope,
                            ssu2_external_ipv4,
                            self_publication.ntcp2_publish_granted(),
                            &ntcp2_withhold_placeholder,
                            &router_hash,
                            transport,
                            &mut published_ntcp2_storage,
                        )
                    });
                    let self_publication_outcome = self_publication.refresh(
                        &bundle,
                        handle.service(),
                        ntcp2_publication,
                        now_ms,
                    );
                    if let Ok(mut cell) = self_publication_counters.lock() {
                        *cell = self_publication.counters().snapshot();
                    }
                    if !matches!(
                        self_publication_outcome,
                        crate::self_publication::SelfPublicationOutcome::Disabled
                    ) {
                        tracing::info!(
                            outcome = ?self_publication_outcome,
                            "the router's own published address was refreshed"
                        );
                    }
                    let (redate_endpoint, redate_scope) = match (ntcp2_endpoint, composed_endpoint)
                    {
                        (Some(endpoint), _) => (Some(endpoint), ntcp2_scope),
                        (None, Some(endpoint)) => (Some(endpoint), publication_ntcp2_scope),
                        (None, None) => (None, ntcp2_scope),
                    };
                    let mut local_record = crate::router_i2np::refresh_local_router_info_record(
                        &bundle,
                        &handle,
                        now_ms,
                        redate_endpoint,
                        redate_scope,
                    );
                    if let Some(encoded) = local_record.as_deref()
                        && let Ok(info_b64) = i2pr_netdb::encode_router_info(encoded)
                    {
                        let _ = inspection.publish_local_router_info_b64(
                            info_b64.trim_end_matches('='),
                        );
                    }
                    if !declared_external_suppressed
                        && publication_ntcp2_scope == i2pr_runtime::Ntcp2DialScope::Public
                        && let Some(external) = ssu2_external_ipv4.filter(|address| {
                            i2pr_runtime::is_globally_routable_unicast(std::net::IpAddr::V4(
                                *address,
                            ))
                        })
                        && let Some(endpoint) = composed_endpoint
                        && let Some(transport) = ntcp2_transport.as_deref()
                    {
                        let base = local_record
                            .clone()
                            .filter(|encoded| {
                                crate::router_i2np::ssu2_record_names_external_host(
                                    encoded, external,
                                )
                            })
                            .or_else(|| {
                                crate::router_i2np::ssu2_record_names_external_host(
                                    &base_router_info,
                                    external,
                                )
                                .then(|| base_router_info.clone())
                            });
                        if let Some(base) = base {
                            match crate::router_i2np::install_public_ntcp2_dual_record(
                                &bundle,
                                &base,
                                endpoint,
                                external,
                                transport,
                                now_ms,
                                capacity_bandwidth.as_ref(),
                                bandwidth_share_percent,
                            ) {
                                Ok(updated) => {
                                    match handle.service().install_scoped_dual_router_info(
                                        updated.clone(),
                                        now_ms,
                                        endpoint,
                                        publication_ntcp2_scope,
                                    ) {
                                        Ok(()) => {
                                            if let Ok(info_b64) =
                                                i2pr_netdb::encode_router_info(&updated)
                                            {
                                                let _ = inspection.publish_local_router_info_b64(
                                                    info_b64.trim_end_matches('='),
                                                );
                                            }
                                            tracing::info!(
                                                transition = "public_ntcp2_address_installed",
                                                "the published RouterInfo names the declared external host on NTCP2"
                                            );
                                            local_record = Some(updated);
                                        }
                                        Err(error) => {
                                            tracing::warn!(
                                                reason = ?error,
                                                "the public NTCP2 address was not installed"
                                            );
                                        }
                                    }
                                }
                                Err(error) => {
                                    tracing::warn!(
                                        reason = ?error,
                                        "the public NTCP2 address could not be built"
                                    );
                                }
                            }
                        }
                    }
                    let publishable = local_record.as_deref().is_some_and(|encoded| {
                        crate::router_info_publication::record_has_publishable_direct_address(
                            encoded,
                            publish_bound_address,
                        )
                    });
                    if !publishable {
                        publication_owner
                            .schedule_mut()
                            .note_awaiting_direct_address(now_ms);
                        tracing::info!(
                            "router RouterInfo publication is waiting for a direct SSU2 address"
                        );
                    } else if publication_owner.begin_cycle() {
                        publication_owner.set_cycle_record(local_record);
                        let outcome = crate::router_info_publication::refresh_router_info(
                            &mut publication_owner,
                            &handle,
                            bootstrap.as_ref(),
                            dial_timeout,
                            qualification_profile,
                            public_dial,
                            &mut rng,
                            &cancellation,
                            &wall_clock_ms,
                        )
                        .await;
                        if let Some(prefix) = outcome.floodfill_prefix() {
                            tracing::info!(
                                transition = "router_info_publication",
                                outcome = ?outcome,
                                floodfill_prefix =
                                    %crate::router_info_publication::floodfill_prefix_hex(prefix),
                                "router RouterInfo publication",
                            );
                        } else {
                            tracing::info!(
                                transition = "router_info_publication",
                                outcome = ?outcome,
                                "router RouterInfo publication",
                            );
                        }
                    }
                }
            }
            _ = publication_ladder_tick.tick() => {
                let publication_now_ms = wall_clock_ms();
                if publication_owner.cycle_expired(publication_now_ms)
                    && let Some(outcome) =
                        crate::router_info_publication::advance_publication_cycle(
                            &mut publication_owner,
                            &handle,
                            bootstrap.as_ref(),
                            dial_timeout,
                            qualification_profile,
                            public_dial,
                            &mut rng,
                            &cancellation,
                            &wall_clock_ms,
                        )
                        .await
                {
                    tracing::info!(
                        transition = "router_info_publication_retry",
                        outcome = ?outcome,
                        "router RouterInfo publication retry",
                    );
                }
            }
        }
    }
    Ok(())
}
