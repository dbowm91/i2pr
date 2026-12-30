#[tokio::test]
async fn local_trial_advance_services_retained_garlic_before_lookup_wait() {
    use std::future::{Future, poll_fn};
    use std::sync::Arc;
    use std::task::Poll;
    use i2pr_client::{
        DestinationOutboundRole, DestinationRouting, DestinationRoutingConfig, EciesSessionConfig,
        EciesSessionManager, InboundLeaseSource, StreamingDestinationAdapter, build_signed_lease_set2,
    };
    use i2pr_client::streaming::{
        connection::ConnectionState,
        manager::{ConnectOutcome, DEFAULT_ADVERTISED_MAX_PAYLOAD, RemoteDestination, StreamingManager},
    };
    use i2pr_netdb::{LeaseSet2ValidationContext, ReplyPath, ValidatedLeaseSet2};
    use i2pr_tunnel::{
        EstablishedHop, EstablishedNextHop, EstablishedRole, EstablishedTunnel, LayerKeys,
        TunnelDirection, TunnelPeer, identity::TunnelId, pool::TunnelSlot,
    };
    use super::{MAX_PROBE_GARLIC, TrialProbeDelivery, StreamProbeTunnelDelivery, RouterDestinationNetworkState, wall_ms};

    fn role(expires: u64) -> DestinationOutboundRole {
        let first = TunnelPeer::from_hash(Hash::from_bytes([0xc1; 32]));
        let last = TunnelPeer::from_hash(Hash::from_bytes([0xc2; 32]));
        let first_id = TunnelId::new(0x2001).unwrap();
        let last_id = TunnelId::new(0x2002).unwrap();
        let first_hop = EstablishedHop::with_next(
            first, EstablishedRole::Participant, first_id, LayerKeys::new([0; 32], [0; 32], [0; 32]),
            EstablishedNextHop::new(last, last_id),
        );
        let last_hop = EstablishedHop::terminal(
            last, EstablishedRole::OutboundEndpoint, last_id, LayerKeys::new([0; 32], [0; 32], [0; 32])
        );
        DestinationOutboundRole::new(EstablishedTunnel::new(
            TunnelDirection::Outbound, TunnelId::new(0x2000).unwrap(),
            vec![first_hop,last_hop], 0, None, None,
        ).unwrap(), expires)
    }

    fn make_ls2(identity: &DestinationIdentity, now: u32) -> i2pr_proto::LeaseSet2 {
        let source = InboundLeaseSource::from_parts(
            TunnelSlot::from_raw(1), Hash::from_bytes([0xe1; 32]), 0x3001,
            u64::from(now) + 600, u64::from(now) + 540,
        );
        build_signed_lease_set2(identity, &[source], now).unwrap()
    }

    fn remote(identity: &DestinationIdentity) -> RemoteDestination {
        RemoteDestination {
            destination_hash: *identity.id().as_hash().as_bytes(),
            signing_public_key: identity.destination().signing_key().clone(),
            static_public_key: identity.static_public_bytes(),
        }
    }

    let dir = temp_test_dir("queue-congestion");
    let mut runner = test_runner(&dir);
    let (delivery, _registry) = test_delivery().await;
    let now_ms = wall_ms();
    let now = (now_ms / 1000) as u32;
    let mut rng = ChaCha8Rng::seed_from_u64(0x6470_1001);
    let local = Arc::clone(&runner.identity);
    runner.phase = super::TrialPhase::Completed;
    let local_ls2 = make_ls2(&local, now);
    let local_validated = ValidatedLeaseSet2::from_lease_set2(
        local_ls2.clone(), Some(local.id().as_netdb_key()), LeaseSet2ValidationContext::new(now),
    ).unwrap();
    let mut bridge = SamDestinationBridge::with_router_identity(
        Arc::clone(&local), now, StreamingConfig::balanced(),
    );
    bridge.install_router_network_state(RouterDestinationNetworkState::new(
        local.id(), DestinationRouting::new(DestinationRoutingConfig::balanced()),
        EciesSessionManager::new(EciesSessionConfig::balanced()), role(now_ms + 600_000),
        local_ls2.clone(), local_validated.clone(), vec![0x3001], now_ms + 600_000,
        (u64::from(now) + 600) * 1000,
    ), now_ms).unwrap();

    let mut packets = Vec::new();
    let mut target_connection = None;
    let mut target = None;
    for index in 0..MAX_PROBE_GARLIC + 3 {
        let sender = DestinationIdentity::generate(&mut rng).unwrap();
        let sender_ls2 = make_ls2(&sender, now);
        let sender_validated = ValidatedLeaseSet2::from_lease_set2(
            sender_ls2.clone(), Some(sender.id().as_netdb_key()), LeaseSet2ValidationContext::new(now),
        ).unwrap();
        let mut sender_streaming = StreamingManager::new(StreamingConfig::balanced());
        let mut sender_routing = DestinationRouting::new(DestinationRoutingConfig::balanced());
        sender_routing.install_remote_lease_set2(local_validated.clone()).unwrap();
        let mut sender_session = EciesSessionManager::new(EciesSessionConfig::balanced());
        let request = if index == MAX_PROBE_GARLIC {
            target = Some(sender_validated.key());
            bridge.install_remote_lease_set2_into_router_state(sender_validated, now_ms).unwrap();
            let ConnectOutcome::SynSent { connection_id, .. } = bridge.streaming_mut().connect(
                &local, &remote(&sender), 0, 0, DEFAULT_ADVERTISED_MAX_PAYLOAD, now_ms, &mut rng,
            ).unwrap() else { panic!("canonical connection refused"); };
            target_connection = Some(connection_id);
            let syn = bridge.streaming_mut().drain_outbound().pop().unwrap();
            let syn_envelope = i2pr_proto::streaming::decode_client_payload(
                &syn.application_payload, i2pr_proto::streaming::MAX_CLIENT_PAYLOAD_BYTES,
            ).unwrap();
            sender_streaming.listen(0).unwrap();
            sender_streaming.process_inbound_packet(
                &syn_envelope.payload, local.id().as_hash().as_bytes(), &sender, 0, 0, now_ms,
            ).unwrap();
            let sender_cid = sender_streaming.accept(0, now_ms).unwrap();
            let synack = sender_streaming.accept_inbound_syn(
                &sender, &remote(&local), sender_cid, 0, 0, DEFAULT_ADVERTISED_MAX_PAYLOAD,
                now_ms, &mut rng,
            ).unwrap();
            // Compose the genuine outbound handshake and establish the
            // sender's reply context before it emits the canonical SYN-ACK.
            let local_plan = bridge.compose_router_send(&syn, now, now_ms).unwrap();
            let envelope = i2pr_proto::I2npMessage::decode_standard(
                &local_plan.garlic_i2np_bytes, i2pr_proto::MAX_I2NP_PAYLOAD_SIZE,
            ).unwrap();
            let i2pr_proto::I2npBody::Garlic(garlic) = envelope.body() else { panic!("garlic"); };
            sender_session.accept_new_session_bytes(
                sender.id(), sender.static_secret_bytes(), &sender.static_public_bytes(),
                garlic.payload.as_bytes(), now,
            ).unwrap();
            synack
        } else {
            // Unrelated genuine signed SYNs authenticate but no trial-client
            // listener is installed. They consume only the recovered queue.
            let ConnectOutcome::SynSent { .. } = sender_streaming.connect(
                &sender, &remote(&local), 0, 0, DEFAULT_ADVERTISED_MAX_PAYLOAD, now_ms, &mut rng,
            ).unwrap() else { panic!("sender refused"); };
            sender_streaming.drain_outbound().pop().unwrap()
        };
        let plan = StreamingDestinationAdapter::send(
            &request, &sender_routing, &mut sender_session, &role(now_ms + 600_000),
            sender.id(), sender.static_secret_bytes(), &sender_ls2, now, now_ms, &mut rng,
        ).unwrap();
        packets.push(plan.garlic_i2np_bytes);
    }
    let target = target.unwrap();
    let target_connection = target_connection.unwrap();
    let bridge = SamDestinationHandle::new(bridge);
    runner.probe_bridge = Some(bridge.clone());
    runner.probe_spawned = true;

    // A real pending NetDB lookup is retained, without any network transport.
    let coordinator = Arc::clone(&runner.destination_coordinator);
    {
        let mut coord = coordinator.lock().await;
        add_record(&mut coord, validated_record(0x6470_0101, true, CONTROLLED_ROUTER_VERSION));
        add_record(&mut coord, validated_record(0x6470_0102, true, CONTROLLED_ROUTER_VERSION));
        let (id, action) = coord.begin_lease_lookup(
            target, &i2pr_netdb::router_hash_from_destination(target),
            ReplyPath::new(RouterHash::from_bytes([0x88; 32]), 0x3001).unwrap(),
        ).unwrap();
        assert!(matches!(action, i2pr_netdb::LookupAction::SendDatabaselookup { .. }));
        runner.probe_lookup_id = Some(id);
        runner.probe_remote = Some(target);
        runner.probe_lookup_due = true;
    }
    for bytes in &packets[..MAX_PROBE_GARLIC] {
        runner.handle_recovered_garlic(bytes);
    }
    let counters = Arc::clone(&runner.return_path);
    let gateway = Arc::clone(&runner.gateway_boundary);
    let cancellation = runner.cancellation.clone();
    let runner = Arc::new(tokio::sync::Mutex::new(runner));
    let mut probe = TrialProbeDelivery::new(
        Arc::clone(&runner), bridge.clone(), delivery, target, cancellation, gateway,
        Arc::clone(&counters),
    ).unwrap();

    let barrier = coordinator.lock().await;
    let mut advance = Box::pin(probe.advance(local.id()));
    poll_fn(|cx| {
        assert!(advance.as_mut().poll(cx).is_pending(), "lookup must await coordinator");
        Poll::Ready(())
    }).await;
    assert!(runner.try_lock().is_err(), "advance holds real runner lock");
    let ninth = &packets[MAX_PROBE_GARLIC];
    let mut receive = Box::pin(async {
        // One recovered garlic arrival exactly as central pump acquires the lock.
        runner.lock().await.handle_recovered_garlic(ninth);
    });
    poll_fn(|cx| {
        assert!(receive.as_mut().poll(cx).is_pending(), "producer must await runner");
        Poll::Ready(())
    }).await;
    let held = counters.snapshot().garlic;
    assert_eq!(held.garlic_recovered, MAX_PROBE_GARLIC as u64);
    assert_eq!(held.garlic_queue_full, 0);
    eprintln!("held recovered={} dispatched={} authenticated={}", held.garlic_recovered, held.garlic_dispatch_reports, held.garlic_authenticated);
    drop(barrier);
    poll_fn(|cx| {
        assert!(advance.as_mut().poll(cx).is_pending(), "FIFO receiver precedes final drain");
        Poll::Ready(())
    }).await;
    receive.await;
    advance.await;

    let after = counters.snapshot().garlic;
    eprintln!("after-advance recovered={} queue_full={} reports={} authenticated={} accepted={} synack_accepted={}",
        after.garlic_recovered, after.garlic_queue_full, after.garlic_dispatch_reports,
        after.garlic_authenticated, after.streaming_packets_accepted, after.synack_accepted);
    let state = bridge.with(|bridge| bridge.streaming().get_connection(target_connection).unwrap().state());
    assert_eq!(after.garlic_recovered, (MAX_PROBE_GARLIC + 1) as u64);
    assert_eq!(after.garlic_queue_full, 0, "prior recovered batch must not occupy all slots during lookup wait");
    assert_eq!(held.garlic_dispatch_reports, MAX_PROBE_GARLIC as u64);
    assert_eq!(held.garlic_authenticated, MAX_PROBE_GARLIC as u64);
    assert_eq!(after.garlic_dispatch_reports, (MAX_PROBE_GARLIC + 1) as u64);
    assert_eq!(after.garlic_authenticated, (MAX_PROBE_GARLIC + 1) as u64);
    assert_eq!(after.streaming_rejected, MAX_PROBE_GARLIC as u64);
    assert_eq!(after.synack_accepted, 1);
    assert_eq!(state, ConnectionState::Established);
    eprintln!("target_established=true");

    // Distinct unprocessed authentic bytes discarded by the real cleanup paths.
    let mut lock = runner.lock().await;
    lock.handle_recovered_garlic(&packets[MAX_PROBE_GARLIC + 1]);
    lock.clear_probe_lookup().await;
    lock.clear_probe_lookup().await;
    assert!(lock.probe_garlic.is_empty());
    assert_eq!(counters.snapshot().garlic.garlic_discarded_before_dispatch, 1);
    lock.handle_recovered_garlic(&packets[MAX_PROBE_GARLIC + 2]);
    lock.finalize_gateway_probe_on_shutdown();
    lock.finalize_gateway_probe_on_shutdown();
    assert!(lock.probe_garlic.is_empty());
    let final_counts = counters.snapshot().garlic;
    assert_eq!(final_counts.garlic_discarded_before_dispatch, 2);
    assert_eq!(final_counts.garlic_queue_full, 0);
    assert_eq!(final_counts.garlic_recovered, (MAX_PROBE_GARLIC + 3) as u64);
    assert_eq!(final_counts.garlic_dispatch_reports, (MAX_PROBE_GARLIC + 1) as u64);
    assert_eq!(final_counts.garlic_recovered,
        final_counts.garlic_dispatch_reports + final_counts.garlic_dispatch_refused
        + final_counts.garlic_queue_full + final_counts.garlic_dispatch_unavailable
        + final_counts.garlic_discarded_before_dispatch);
    eprintln!("cleanup recovered={} dispatch={} full={} discarded={}",
        final_counts.garlic_recovered, final_counts.garlic_dispatch_reports,
        final_counts.garlic_queue_full, final_counts.garlic_discarded_before_dispatch);
    drop(lock);
    drop(probe);
    drop(runner);
    let _ = std::fs::remove_dir_all(dir);
}
