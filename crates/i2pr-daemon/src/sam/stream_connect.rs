//! STREAM CONNECT phase decomposition (Plan 567).
//!
//! Resolve, dial, and handshake phases for `STREAM CONNECT` live here;
//! `sam.rs` owns session wiring and attribution helpers shared with ACCEPT.

#![forbid(unsafe_code)]

use std::sync::Arc;
use std::time::Duration;

use i2pr_api::sam::command::StreamConnectRequest;
use i2pr_api::sam::reply::ReplyResult;
use i2pr_api::sam::server_state::{StreamConnectApplied, StreamConnectFailed};
use i2pr_api::sam::streams::SamStreamRegistryError;
use i2pr_api::sam::{session::SamSessionId, streams::SamStreamState};
use i2pr_client::DestinationId;
use i2pr_client::streaming::connection::ConnectionId;
use i2pr_client::streaming::manager::RemoteDestination;
use i2pr_crypto::OsRng;
use tokio::sync::Notify;
use tracing::{info, warn};

use super::streams::{self, SamDestinationHandle};
use super::{
    SamDestinationSignalKind, SamServiceState, StreamAttachmentLease, bridge_garlic_totals,
    delivery_queue_depth, delivery_send_totals, product_inbound_arrival_totals,
    product_owner_miss_taxonomy_totals, sam_now_seconds, streaming_now_ms,
    syn_response_ingress_totals,
};

/// Resolved session, peer material, bridge handle, and outbound attachment
/// slot after validation and local LeaseSet2 installation.
struct StreamConnectResolved {
    session_id: SamSessionId,
    destination_id: DestinationId,
    silent: Option<bool>,
    remote: RemoteDestination,
    bridge: SamDestinationHandle,
    attachment: StreamAttachmentLease,
    local_port: u16,
    remote_port: u16,
}

/// Outbound SYN queued and the driver notified; handshake wait follows.
struct StreamConnectDialed {
    session_id: SamSessionId,
    destination_id: DestinationId,
    silent: Option<bool>,
    remote: RemoteDestination,
    bridge: SamDestinationHandle,
    attachment: StreamAttachmentLease,
    connection_id: ConnectionId,
}

/// Executes a `STREAM CONNECT` request after the HELLO handshake.
///
/// The function validates the session id, decodes the supplied
/// public destination, reserves a per-session stream attachment
/// slot, opens the outbound Streaming connection via the
/// destination bridge, and lets the supervised destination driver
/// route queued `TransportSendRequest`s through the local product
/// fabric and `StreamingDestinationAdapter`.
///
/// Forbids emitting `STREAM STATUS RESULT=OK` before
/// the underlying Streaming connection is `Established`. The
/// self-composed local product driver drives the SYN response
/// inbound; this function returns only once the connection state is
/// `Established` (or once a bounded wait expires, in which case the
/// reply is `RESULT=TIMEOUT`).
pub(super) async fn execute_stream_connect(
    state: Arc<SamServiceState>,
    request: StreamConnectRequest,
) -> Result<StreamConnectApplied, StreamConnectFailed> {
    let resolved = resolve_stream_connect(&state, request)?;
    let dialed = dial_stream_connect(&state, resolved)?;
    handshake_stream_connect(state, dialed).await
}

fn resolve_stream_connect(
    state: &SamServiceState,
    request: StreamConnectRequest,
) -> Result<StreamConnectResolved, StreamConnectFailed> {
    let StreamConnectRequest {
        session_id,
        destination,
        silent,
        from_port,
        to_port,
    } = request;

    // Validate the session exists. STREAM CONNECT requires the
    // session to be already created (the session control socket
    // owns the destination lifetime).
    let session_id = match SamSessionId::new(session_id.clone()) {
        Some(id) => id,
        None => {
            return Err(StreamConnectFailed {
                result: ReplyResult::InvalidId,
                message: "session id rejected".to_owned(),
            });
        }
    };
    let registry = state.session_registry();
    let entry = match registry.get(&session_id) {
        Some(entry) => entry,
        None => {
            return Err(StreamConnectFailed {
                result: ReplyResult::InvalidId,
                message: format!("unknown session id {session_id}"),
            });
        }
    };
    if entry.style() != i2pr_api::sam::session_create::SessionCreateStyle::Stream {
        return Err(StreamConnectFailed {
            result: ReplyResult::InvalidId,
            message: "STREAM CONNECT requires a STREAM session or subsession ID".to_owned(),
        });
    }
    let destination_id = entry.destination_id();
    let default_from_port = entry.from_port();
    let default_to_port = entry.to_port();

    // Decode the supplied Destination for both legacy shapes.
    // ElGamal/type-0 Destinations carry filler, not the X25519 static key;
    // the active key is resolved via the local LS2 directory below.
    // X25519/type-4 Destinations still carry the static directly
    // for backwards compatibility with non-local remotes.
    let (target_destination_id, signing_public_key) =
        match streams::decode_destination_id_and_signing(&destination) {
            Ok(pair) => pair,
            Err(error) => {
                // Static reason taxonomy (never error contents):
                // base64 shape, destination structure, or a
                // non-X25519 (ElGamal-legacy) encryption key.
                let message = match error {
                    streams::SamDestinationTripleError::Base64 => "DESTINATION base64 invalid",
                    streams::SamDestinationTripleError::Destination(_) => {
                        "DESTINATION structure invalid"
                    }
                    streams::SamDestinationTripleError::StaticPublicKeyLength => {
                        "DESTINATION encryption is not X25519"
                    }
                };
                return Err(StreamConnectFailed {
                    result: ReplyResult::InvalidKey,
                    message: message.to_owned(),
                });
            }
        };
    let destination_hash = *target_destination_id.as_hash().as_bytes();

    // Acquire the per-destination bridge handle.
    let destinations = state.sam_destinations();
    let bridge = {
        let guard = destinations.lock().expect("sam destinations poisoned");
        guard.get(destination_id)
    };
    let bridge = match bridge {
        Some(b) => b,
        None => {
            return Err(StreamConnectFailed {
                result: ReplyResult::I2pError,
                message: "no bridge installed for destination".to_owned(),
            });
        }
    };
    // Redacted receipt for lane timing: a CONNECT was accepted
    // for processing (no peer identities or keys).
    info!(
        transition = "stream_connect_received",
        "SAM STREAM CONNECT accepted for processing",
    );

    // When the target destination is locally owned, resolve
    // the peer's validated LeaseSet2 through the SAM service's local
    // directory and install it into the sender's routing state. This is
    // the production analog of the test's manual cross-install.
    // We never call the private `install_remote_lease_set2` from a test
    // here; the SAM service owns the local directory and only hands out
    // records it has validated itself. Unknown remote destinations skip
    // this path entirely. The LS2 X25519 key is also the
    // ECIES static for ElGamal Destinations.
    let local_resolution: Option<i2pr_netdb::ValidatedLeaseSet2> = match state
        .sam_destinations()
        .lock()
        .expect("sam destinations poisoned")
        .resolve_local_lease_set2(&destination_hash, sam_now_seconds())
    {
        Ok(Some((validated, _local_id))) => Some(validated),
        Ok(None) => None,
        Err(error) => {
            return Err(StreamConnectFailed {
                result: ReplyResult::InvalidKey,
                message: format!("local peer lease set validation failed: {error}"),
            });
        }
    };
    // Resolve the ECIES static: prefer the local LS2 X25519 key when the
    // peer is locally owned; otherwise fall back to the Destination field
    // for X25519 remotes. ElGamal non-local remotes fail closed (no NetDB
    // LS2 lookup in the loopback-only SAM path).
    let static_public: [u8; 32] = if let Some(validated) = local_resolution.as_ref() {
        match validated.lease_set2().usable_x25519_key() {
            Ok(key) => {
                let bytes = key.as_bytes();
                let mut out = [0_u8; 32];
                out.copy_from_slice(&bytes[..32]);
                out
            }
            Err(_) => {
                return Err(StreamConnectFailed {
                    result: ReplyResult::InvalidKey,
                    message: "local peer lease set has no X25519 key".to_owned(),
                });
            }
        }
    } else {
        match streams::decode_destination_triple(&destination) {
            Ok((_, _, static_key)) => static_key,
            Err(error) => {
                let message = match error {
                    streams::SamDestinationTripleError::Base64 => "DESTINATION base64 invalid",
                    streams::SamDestinationTripleError::Destination(_) => {
                        "DESTINATION structure invalid"
                    }
                    streams::SamDestinationTripleError::StaticPublicKeyLength => {
                        "DESTINATION encryption is not X25519"
                    }
                };
                return Err(StreamConnectFailed {
                    result: ReplyResult::InvalidKey,
                    message: message.to_owned(),
                });
            }
        }
    };
    // Build the RemoteDestination for the StreamingManager.
    let remote = i2pr_client::streaming::manager::RemoteDestination {
        destination_hash,
        signing_public_key,
        static_public_key: static_public,
    };
    if let Some(validated) = local_resolution {
        // Clone for install (local_resolution was borrowed above for the
        // static key; re-resolve is unnecessary — move the owned value).
        let install = bridge.with(|bridge| {
            bridge
                .routing_mut()
                .install_remote_lease_set2(validated)
                .map(|_| ())
        });
        if let Err(error) = install {
            return Err(StreamConnectFailed {
                result: ReplyResult::I2pError,
                message: format!("local peer lease set install failed: {error}"),
            });
        }
    }

    let stream_registry = state.stream_registry();
    let attachment = match stream_registry.register_outbound(
        &session_id,
        destination_id,
        Some(destination.clone()),
    ) {
        Ok(attachment) => StreamAttachmentLease {
            registry: stream_registry,
            session_id: session_id.clone(),
            stream_id: attachment.stream_id,
            release_on_drop: true,
        },
        Err(error) => {
            return Err(StreamConnectFailed {
                result: match error {
                    SamStreamRegistryError::UnknownSession { .. } => ReplyResult::InvalidId,
                    _ => ReplyResult::I2pError,
                },
                message: error.to_string(),
            });
        }
    };

    let local_port = from_port.unwrap_or(default_from_port);
    let remote_port = to_port.unwrap_or(default_to_port);

    Ok(StreamConnectResolved {
        session_id,
        destination_id,
        silent,
        remote,
        bridge,
        attachment,
        local_port,
        remote_port,
    })
}

fn dial_stream_connect(
    state: &SamServiceState,
    resolved: StreamConnectResolved,
) -> Result<StreamConnectDialed, StreamConnectFailed> {
    let StreamConnectResolved {
        session_id,
        destination_id,
        silent,
        remote,
        bridge,
        attachment,
        local_port,
        remote_port,
    } = resolved;

    // Drive StreamingManager::connect via the full
    // local delivery pump. The connect call returns a SYN; the
    // per-destination driver task drains the outbound queue into
    // the peer's bridge through `bridge_to_peer` once the SYN
    // response arrives.
    //
    // Production SAM CONNECT uses the OS CSPRNG, never
    // a deterministic seed. The streaming manager's `connect` accepts
    // any `CryptoRng + RngCore`; we use the same `UnwrapMut(OsRng)`
    // wrap the runtime delivery path uses.
    let now_ms = streaming_now_ms();
    let mut connect_outcome: Result<
        i2pr_client::streaming::manager::ConnectOutcome,
        i2pr_client::streaming::manager::StreamingManagerError,
    > = Ok(i2pr_client::streaming::manager::ConnectOutcome::ConnectionTableFull);
    let mut os_rng = OsRng;
    bridge.with(|bridge| {
        let local_identity = bridge.identity();
        let mut rng = rand_core::UnwrapMut(&mut os_rng);
        connect_outcome = bridge.streaming_mut().connect(
            local_identity.as_ref(),
            &remote,
            local_port,
            remote_port,
            i2pr_client::streaming::manager::DEFAULT_ADVERTISED_MAX_PAYLOAD,
            now_ms,
            &mut rng,
        );
    });

    let outcome = match connect_outcome {
        Ok(outcome) => outcome,
        Err(error) => {
            return Err(StreamConnectFailed {
                result: ReplyResult::I2pError,
                message: format!("connect failed: {error}"),
            });
        }
    };
    let i2pr_client::streaming::manager::ConnectOutcome::SynSent { connection_id, .. } = outcome
    else {
        return Err(StreamConnectFailed {
            result: ReplyResult::I2pError,
            message: "connect produced no SYN".to_owned(),
        });
    };
    // Kick the per-destination driver so it drains
    // the newly queued SYN immediately instead of waiting for the
    // driver ticker. The driver will notify the established signal
    // once the SYN response arrives back on the same manager.
    state.notify(SamDestinationSignalKind::Outbound, destination_id);

    Ok(StreamConnectDialed {
        session_id,
        destination_id,
        silent,
        remote,
        bridge,
        attachment,
        connection_id,
    })
}

async fn handshake_stream_connect(
    state: Arc<SamServiceState>,
    dialed: StreamConnectDialed,
) -> Result<StreamConnectApplied, StreamConnectFailed> {
    let StreamConnectDialed {
        session_id,
        destination_id,
        silent,
        remote,
        bridge,
        attachment,
        connection_id,
    } = dialed;

    // STREAM CONNECT must observe the real
    // `ConnectionState::Established` transition before it returns
    // OK. The SYN was queued on the local outbound queue and the
    // per-destination driver task will pick it up and deliver it
    // through the `bridge_to_peer` seam. We park here on
    // the destination's established-signal until the manager
    // transitions to Established or the deadline expires.
    //
    // The deadline is a bounded 60 seconds: the reference peer
    // builds its own tunnels lazily on session create (observed
    // live taking 15-30+s across churn waves), and our SYN
    // retransmits persist across it. Shorter budgets fail peers
    // that are still building; the lane driver timeout stays far
    // above this.
    let deadline = Duration::from_secs(60);
    let established_notify =
        state.signal_for(SamDestinationSignalKind::Established, destination_id);
    let synack_before = syn_response_ingress_totals(&state, destination_id);
    let garlic_before = bridge_garlic_totals(&state, destination_id);
    let arrival_before = product_inbound_arrival_totals(&state);
    let miss_taxonomy_before = product_owner_miss_taxonomy_totals(&state);
    let send_before = delivery_send_totals(&state, destination_id);
    let send_queue_start = delivery_queue_depth(&state, destination_id);
    let established = wait_for_established(
        state.clone(),
        destination_id,
        connection_id,
        established_notify,
        deadline,
    )
    .await;
    if !established {
        // Handshake attribution: the wait ended without
        // Established. Report how many SYN-responses the destination's
        // managers classified during the wait (counts only) so the
        // lane can distinguish "no SYN-ACK ever arrived" (transit
        // loss toward our inbound path) from "arrived but rejected"
        // (streaming-layer discard with a typed error).
        let synack_after = syn_response_ingress_totals(&state, destination_id);
        let synack_observed = synack_after.0.saturating_sub(synack_before.0);
        let synack_accepted = synack_after.1.saturating_sub(synack_before.1);
        let synack_rejected = synack_after.2.saturating_sub(synack_before.2);
        // Garlic-arrival attribution: deltas of the bridge's
        // cumulative garlic-dispatch outcomes over the same wait, so the
        // lane can split "nothing reached the bridge" (all zero alongside
        // synack_observed=0) from "garlic arrived but ECIES-rejected"
        // (garlic_rejected>0) or "authenticated but never dequeued".
        let garlic_after = bridge_garlic_totals(&state, destination_id);
        let garlic_authenticated = garlic_after.0.saturating_sub(garlic_before.0);
        let garlic_rejected = garlic_after.1.saturating_sub(garlic_before.1);
        let payloads_dequeued = garlic_after.2.saturating_sub(garlic_before.2);
        let streaming_accepted = garlic_after.3.saturating_sub(garlic_before.3);
        // Below-bridge arrival attribution: deltas of the
        // manager-level mirrors over the same wait. TunnelData
        // received with zero cells accepted dies in dispatch;
        // cells accepted with zero owner matches never reached a
        // service runtime; owner matches with zero bridge garlic
        // means the envelope never authenticated; direct garlic
        // covers the gw-self non-tunneled return.
        let arrival_after = product_inbound_arrival_totals(&state);
        let tunnel_data_received = arrival_after.0.saturating_sub(arrival_before.0);
        let tunnel_data_cells_accepted = arrival_after.1.saturating_sub(arrival_before.1);
        let garlic_owner_matches = arrival_after.2.saturating_sub(arrival_before.2);
        let garlic_owner_misses = arrival_after.3.saturating_sub(arrival_before.3);
        let direct_garlic_received = arrival_after.4.saturating_sub(arrival_before.4);
        // Owner-miss taxonomy: splits the miss count into
        // service-but-unowned divergence (live destination role,
        // no owner — the daemon dropping its own return),
        // own-exploratory, retired-service (stale lease), and
        // never-known addressing, so the lane can tell owner-table
        // divergence from background and stale paths without any id
        // material crossing the boundary.
        let miss_taxonomy_after = product_owner_miss_taxonomy_totals(&state);
        let miss_service_unowned = miss_taxonomy_after.0.saturating_sub(miss_taxonomy_before.0);
        let miss_exploratory_known = miss_taxonomy_after.1.saturating_sub(miss_taxonomy_before.1);
        let miss_retired_service = miss_taxonomy_after.2.saturating_sub(miss_taxonomy_before.2);
        let miss_unknown = miss_taxonomy_after.3.saturating_sub(miss_taxonomy_before.3);
        // Send-side attribution: deltas of the
        // destination's delivery-sweep counters over the same
        // wait. `send_delivered == 0` means no SYN cell ever left
        // the driver; a nonzero `send_delivery_failed` is split by
        // cause (LS2 missing vs invalid vs install vs bridge
        // seam) so a SYN-send failure attributes like the
        // handshake wait does.
        let send_after = delivery_send_totals(&state, destination_id);
        let send_delivered = send_after.0.saturating_sub(send_before.0);
        let send_unknown_peer = send_after.1.saturating_sub(send_before.1);
        let send_missing_factory = send_after.2.saturating_sub(send_before.2);
        let send_factory_exhausted = send_after.3.saturating_sub(send_before.3);
        let send_delivery_failed = send_after.4.saturating_sub(send_before.4);
        let send_failed_ls2_missing = send_after.5.saturating_sub(send_before.5);
        let send_failed_ls2_invalid = send_after.6.saturating_sub(send_before.6);
        let send_failed_ls2_install = send_after.7.saturating_sub(send_before.7);
        let send_failed_bridge = send_after.8.saturating_sub(send_before.8);
        // Never-sent split: the sweep-activity delta over
        // the same wait plus the queue-depth gauge at both ends.
        // `send_sweeps == 0` means the driver never ran;
        // `sweeps > 0` with zero delivered/failed and nonzero queue
        // depth means queued but undrained; `sweeps > 0` with zero
        // depth means nothing was ever queued.
        let send_sweeps = send_after.9.saturating_sub(send_before.9);
        let send_queue_end = delivery_queue_depth(&state, destination_id);
        warn!(
            synack_observed = synack_observed,
            synack_accepted = synack_accepted,
            synack_rejected = synack_rejected,
            garlic_authenticated = garlic_authenticated,
            garlic_rejected = garlic_rejected,
            payloads_dequeued = payloads_dequeued,
            streaming_accepted = streaming_accepted,
            tunnel_data_received = tunnel_data_received,
            tunnel_data_cells_accepted = tunnel_data_cells_accepted,
            garlic_owner_matches = garlic_owner_matches,
            garlic_owner_misses = garlic_owner_misses,
            direct_garlic_received = direct_garlic_received,
            miss_service_unowned = miss_service_unowned,
            miss_exploratory_known = miss_exploratory_known,
            miss_retired_service = miss_retired_service,
            miss_unknown = miss_unknown,
            send_delivered = send_delivered,
            send_unknown_peer = send_unknown_peer,
            send_missing_factory = send_missing_factory,
            send_factory_exhausted = send_factory_exhausted,
            send_delivery_failed = send_delivery_failed,
            send_failed_ls2_missing = send_failed_ls2_missing,
            send_failed_ls2_invalid = send_failed_ls2_invalid,
            send_failed_ls2_install = send_failed_ls2_install,
            send_failed_bridge = send_failed_bridge,
            send_sweeps = send_sweeps,
            send_queue_start = send_queue_start,
            send_queue_end = send_queue_end,
            transition = "stream_connect_handshake_wait_expired",
            "STREAM CONNECT wait ended without Established; SYN-ACK ingress attribution (counts only)",
        );
        let _ = bridge.with(|bridge| bridge.streaming_mut().remove_connection(connection_id));
        return Err(StreamConnectFailed {
            result: ReplyResult::Timeout,
            message: format!(
                "STREAM CONNECT did not reach Established within {deadline:?} \
                 synack_observed={synack_observed} \
                 synack_accepted={synack_accepted} \
                 synack_rejected={synack_rejected} \
                 garlic_authenticated={garlic_authenticated} \
                 garlic_rejected={garlic_rejected} \
                 payloads_dequeued={payloads_dequeued} \
                 streaming_accepted={streaming_accepted} \
                 tunnel_data_received={tunnel_data_received} \
                 tunnel_data_cells_accepted={tunnel_data_cells_accepted} \
                 garlic_owner_matches={garlic_owner_matches} \
                 garlic_owner_misses={garlic_owner_misses} \
                  direct_garlic_received={direct_garlic_received} \
                  miss_service_unowned={miss_service_unowned} \
                   miss_exploratory_known={miss_exploratory_known} \
                  miss_retired_service={miss_retired_service} \
                  miss_unknown={miss_unknown} \
                  send_delivered={send_delivered} \
                  send_unknown_peer={send_unknown_peer} \
                  send_missing_factory={send_missing_factory} \
                  send_factory_exhausted={send_factory_exhausted} \
                  send_delivery_failed={send_delivery_failed} \
                  send_failed_ls2_missing={send_failed_ls2_missing} \
                  send_failed_ls2_invalid={send_failed_ls2_invalid} \
                  send_failed_ls2_install={send_failed_ls2_install} \
                  send_failed_bridge={send_failed_bridge} \
                  send_sweeps={send_sweeps} \
                  send_queue_start={send_queue_start} \
                  send_queue_end={send_queue_end}"
            ),
        });
    }

    let stream_id = connection_id.raw();
    let stream_id_value = attachment.stream_id;
    let stream_registry = state.stream_registry();
    if stream_registry
        .attach_connection(&session_id, stream_id_value, connection_id)
        .is_err()
    {
        let _ = bridge.with(|bridge| bridge.streaming_mut().remove_connection(connection_id));
        return Err(StreamConnectFailed {
            result: ReplyResult::I2pError,
            message: "STREAM CONNECT attachment ownership was lost".to_owned(),
        });
    }
    let _ = stream_registry.update_state(&session_id, stream_id_value, SamStreamState::Established);
    attachment.retain();
    Ok(StreamConnectApplied {
        stream_id: u32::try_from(stream_id).unwrap_or(u32::MAX),
        destination_id,
        session_id: session_id.clone(),
        connection_id,
        peer_destination: remote,
        silent: silent.unwrap_or(false),
    })
}

/// Parks the caller until `manager.get_connection(id)`
/// reports `ConnectionState::Established`, or returns `false` once
/// `deadline` expires. The destination's runtime driver notifies
/// this wait whenever a connection in the destination transitions to
/// Established; the loop also polls every `tick` so the wait does
/// not depend on a missed notify.
async fn wait_for_established(
    state: Arc<SamServiceState>,
    destination_id: DestinationId,
    connection_id: ConnectionId,
    notify: Arc<Notify>,
    deadline: Duration,
) -> bool {
    let started = std::time::Instant::now();
    loop {
        let state_now = {
            let destinations_arc = state.sam_destinations();
            if let Ok(destinations) = destinations_arc.lock() {
                let canonical = destinations.get(destination_id).and_then(|handle| {
                    handle.with(|bridge| {
                        bridge
                            .streaming()
                            .get_connection(connection_id)
                            .map(|conn| conn.state())
                    })
                });
                let receiver = if canonical.is_none() {
                    destinations.get(destination_id).and_then(|handle| {
                        handle.with(|bridge| {
                            bridge
                                .receiver_streaming()
                                .get_connection(connection_id)
                                .map(|conn| conn.state())
                        })
                    })
                } else {
                    None
                };
                canonical.or(receiver)
            } else {
                None
            }
        };
        match state_now {
            Some(i2pr_client::streaming::connection::ConnectionState::Established) => {
                return true;
            }
            Some(
                i2pr_client::streaming::connection::ConnectionState::Closed
                | i2pr_client::streaming::connection::ConnectionState::Reset,
            )
            | None => return false,
            Some(_) => {}
        }
        let remaining = deadline.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return false;
        }
        let tick = remaining.min(Duration::from_millis(20));
        tokio::select! {
            biased;
            _ = notify.notified() => {}
            _ = tokio::time::sleep(tick) => {}
        }
    }
}
