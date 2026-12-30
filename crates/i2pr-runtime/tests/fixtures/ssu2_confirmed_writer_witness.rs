    fn cleanup_manual_writer(service: &Ssu2RuntimeService, peer: PeerId) {
        service.shutdown();
        let mut state = service.shared.state.lock().expect("state");
        service.cleanup_locked(&mut state);
        assert!(state.pending_outbound.is_empty());
        assert!(state.pending_inbound.is_empty());
        assert!(state.pending_outbound_addrs.is_empty());
        assert!(state.pending_ip.is_empty());
        assert!(state.pending_subnet.is_empty());
        assert!(state.active.is_empty());
        assert!(state.active_ip.is_empty());
        assert!(state.active_subnet.is_empty());
        assert!(state.peer_links.is_empty());
        assert!(state.staged_v4.is_empty());
        assert!(state.staged_v6.is_empty());
        assert_eq!(state.staged_bytes, 0);
        drop(state);
        assert!(service.manager().authenticated_links_for(peer).unwrap().is_empty());
    }

    async fn manually_flush_writer(
        from: &Ssu2RuntimeService,
        socket: &UdpSocket,
        to: &Ssu2RuntimeService,
        receiver: &UdpSocket,
        cancellation: &CancellationToken,
    ) {
        let count = from.shared.state.lock().expect("state").staged_v4.len();
        assert!(count > 0);
        let from_addr = socket.local_addr().expect("sender address");
        let to_addr = receiver.local_addr().expect("receiver address");
        assert!(from_addr.ip().is_loopback() && from_addr.is_ipv4());
        assert!(to_addr.ip().is_loopback() && to_addr.is_ipv4());
        from.flush_staged(socket, true, cancellation).await;
        let mut buffer = [0_u8; 2048];
        for _ in 0..count {
            let (len, source) =
                tokio::time::timeout(PATH_TEST_TIMEOUT, receiver.recv_from(&mut buffer))
                    .await
                    .expect("bounded local datagram")
                    .expect("receive");
            assert_eq!(source, from_addr);
            assert!(len > 0);
            let _ = to.handle_datagram(&buffer[..len], source, true, Some(to_addr));
        }
    }

    async fn witness_writer_attempt(wrong_family: bool) {
        let a_socket = UdpSocket::bind("127.0.0.1:0").await.expect("A loopback");
        let b_socket = UdpSocket::bind("127.0.0.1:0").await.expect("B loopback");
        let a_addr = a_socket.local_addr().expect("A address");
        let b_addr = b_socket.local_addr().expect("B address");
        let (a, a_keys) = service_bound_to(a_addr, false);
        let (b, b_keys) = service_bound_to(b_addr, false);
        let target = Ssu2DialTarget::new(
            b_keys.peer,
            b_keys.hash,
            b_addr,
            b_keys.static_public,
            b_keys.intro,
        )
        .expect("loopback dial");
        let cancellation = CancellationToken::new();
        let dial = a.dial_ssu2(target, PATH_TEST_TIMEOUT, &cancellation);
        tokio::pin!(dial);
        tokio::select! {
            biased;
            result = &mut dial => panic!("dial completed before initial handshake: {result:?}"),
            () = async {
                loop {
                    if {
                        let state = a.shared.state.lock().expect("state");
                        state.pending_outbound.len() == 1 && !state.staged_v4.is_empty()
                    } {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            } => {}
        }
        for _ in 0..4 {
            manually_flush_writer(&a, &a_socket, &b, &b_socket, &cancellation).await;
            manually_flush_writer(&b, &b_socket, &a, &a_socket, &cancellation).await;
            if a.snapshot().active_sessions == 1 {
                break;
            }
        }
        let (link_id, count) = {
            let state = a.shared.state.lock().expect("state");
            assert!(state.pending_outbound.is_empty());
            assert_eq!(state.active.len(), 1);
            let (link, record) = state.active.iter().next().expect("one promoted link");
            let confirmed = &record.confirmed_resend.as_ref().expect("confirmed batch").datagrams;
            assert!(!confirmed.is_empty());
            assert_eq!(state.staged_v4.len(), confirmed.len());
            for (staged, expected) in state.staged_v4.iter().zip(confirmed) {
                assert_eq!(&staged.bytes, expected);
                assert_eq!(staged.addr, b_addr);
                assert!(staged.trace.source.is_none());
            }
            assert_eq!(state.staged_bytes, confirmed.iter().map(Vec::len).sum::<usize>());
            (*link, confirmed.len())
        };
        assert_eq!(b.snapshot().active_sessions, 0);
        // This observation documents the existing defect, not desired behavior.
        let established = tokio::time::timeout(PATH_TEST_TIMEOUT, &mut dial)
            .await
            .expect("baseline premature completion")
            .expect("reported established");
        assert_eq!(established.link.link_id(), link_id);
        assert_eq!(a.session_peer_links(b_keys.peer), vec![link_id]);
        let manager_links = a.manager().authenticated_links_for(b_keys.peer).unwrap();
        assert_eq!(manager_links.len(), 1);
        assert_eq!(manager_links[0].link(), link_id);
        let before = a.snapshot();

        if wrong_family {
            let wrong = UdpSocket::bind("[::1]:0").await.expect("wrong-family loopback");
            assert!(wrong.send_to(b"local family control", b_addr).await.is_err());
            a.flush_staged(&wrong, true, &cancellation).await;
            let after = a.snapshot();
            assert_eq!(after.datagrams_sent, before.datagrams_sent);
            assert_eq!(after.staging_drops, before.staging_drops);
            assert_eq!(after.fault_drops, before.fault_drops);
            assert_eq!(after.active_sessions, 1);
            assert_eq!(b.snapshot().active_sessions, 0);
            assert_eq!(a.session_peer_links(b_keys.peer), vec![link_id]);
            assert_eq!(a.manager().authenticated_links_for(b_keys.peer).unwrap().len(), 1);
            assert!(tokio::time::timeout(
                Duration::from_millis(100),
                b_socket.recv_from(&mut [0_u8; 2048]),
            ).await.is_err());
            eprintln!("BASELINE: dial completed before flush; failed Confirmed write left exact active link");
        } else {
            manually_flush_writer(&a, &a_socket, &b, &b_socket, &cancellation).await;
            assert_eq!(a.snapshot().datagrams_sent - before.datagrams_sent, count as u64);
            assert_eq!(b.snapshot().active_sessions, 1);
            assert_eq!(b.session_peer_links(a_keys.peer).len(), 1);
            assert_eq!(b.manager().authenticated_links_for(a_keys.peer).unwrap().len(), 1);
            eprintln!("CONTROL: correct-family Confirmed writes authenticated responder");
        }

        let state = a.shared.state.lock().expect("state");
        assert!(state.staged_v4.is_empty());
        assert_eq!(state.staged_bytes, 0);
        drop(state);
        cleanup_manual_writer(&a, b_keys.peer);
        cleanup_manual_writer(&b, a_keys.peer);
    }

    #[tokio::test]
    async fn baseline_confirmed_physical_write_witness() {
        tokio::time::timeout(Duration::from_secs(30), async {
            witness_writer_attempt(false).await;
            witness_writer_attempt(true).await;
        })
        .await
        .expect("bounded baseline and control");
    }
