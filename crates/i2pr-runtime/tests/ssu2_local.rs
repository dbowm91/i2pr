//! Local real-UDP acceptance suite.
//!
//! Two independent i2pr SSU2 runtime instances drive complete
//! authenticated sessions through real localhost datagrams. No private
//! helper moves handshake bytes between protocol objects: every byte
//! the tests observe crosses a real UDP socket, and every handshake or
//! session decision happens inside the runtime service under test.
//!
//! Coverage: tokenless establishment, cached-token establishment with
//! consumed/stale recovery, bidirectional multi-I2NP exchange with
//! fragmentation, loss/reorder/duplicate recovery through the test-only
//! pre-send fault policy, and shutdown/resource baselines, plus
//! malformed-traffic boundedness and admission ceilings.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use i2pr_crypto::{RouterIdentityBundle, X25519PrivateKey};
use i2pr_proto::{Date, Hash, Mapping, RouterAddress};
use i2pr_runtime::{
    BandwidthDirection, BandwidthGovernor, BandwidthGovernorConfig, BandwidthPeerKey,
    CancellationToken, ChildFailurePolicy, ChildScope, RelayIntroBlock, RelayRequestBlock,
    RelayResponseBlock, Ssu2DialOutcome, Ssu2DialTarget, Ssu2Endpoint, Ssu2EstablishedLink,
    Ssu2IdentityMaterial, Ssu2InboundI2np, Ssu2RelayEvent, Ssu2RelayQueueError, Ssu2RuntimeConfig,
    Ssu2RuntimeDeadlines, Ssu2RuntimeLimits, Ssu2RuntimeService, Ssu2SendOutcome,
    Ssu2ServiceHandle, Ssu2SocketConfig, Ssu2TagRequestError, Ssu2TestFaults,
};
use i2pr_transport::{
    EncodedI2npMessage, LinkId, MAX_I2NP_MESSAGE_BYTES, PeerId, TerminationCategory, TransportKind,
};
use i2pr_transport_ssu2::{IntroKey, Ssu2PublicKey, constants};
use rand_core::{OsRng, TryRngCore};
use tokio::net::UdpSocket;

const DIAL_TIMEOUT: Duration = Duration::from_secs(10);
const WAIT_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(25);

fn wall_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(1_700_000_000)
}

/// I2P-base64 (alphabet `A-Za-z0-9-~`, `=` padding) encoder for
/// test-only RouterAddress construction.
fn i2p_b64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-~";
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let mut n: u32 = 0;
        for byte in chunk {
            n = (n << 8) | u32::from(*byte);
        }
        n <<= 8 * (3 - chunk.len());
        let digits = match chunk.len() {
            1 => 2,
            2 => 3,
            _ => 4,
        };
        for index in 0..digits {
            output.push(ALPHABET[((n >> (18 - 6 * index)) & 0x3f) as usize] as char);
        }
        for _ in digits..4 {
            output.push('=');
        }
    }
    output
}

struct RouterKeys {
    peer: PeerId,
    hash: Hash,
    static_bytes: [u8; 32],
    static_public: Ssu2PublicKey,
    intro: IntroKey,
    router_info: Vec<u8>,
}

/// Builds one test router identity: fresh OS randomness, an Ed25519
/// router identity, a transport static key, an intro key, and a signed
/// RouterInfo carrying a matching SSU2 address. The literal endpoint
/// inside the RouterInfo is a placeholder: dial addresses travel
/// out-of-band (as every scenario requires), and the runtime binds
/// peer identity through the static key, never the advertised endpoint.
fn make_router_keys() -> RouterKeys {
    make_router_keys_with_padding(0)
}

fn make_router_keys_with_padding(minimum_len: usize) -> RouterKeys {
    let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
    let hash = bundle.identity().hash().expect("hash");
    let static_key = X25519PrivateKey::generate(&mut OsRng).expect("static");
    let static_bytes = *static_key.secret_bytes();
    let static_public = Ssu2PublicKey::new(static_key.public_bytes()).expect("static public");
    let mut intro_bytes = [0_u8; 32];
    loop {
        OsRng.try_fill_bytes(&mut intro_bytes).expect("rng");
        if intro_bytes.iter().any(|byte| *byte != 0) {
            break;
        }
    }
    let intro = IntroKey::new(intro_bytes);
    let options = Mapping::from_entries(vec![
        ("host".to_string(), "127.0.0.1".to_string()),
        ("port".to_string(), "43000".to_string()),
        ("v".to_string(), "2".to_string()),
        ("s".to_string(), i2p_b64_encode(&static_key.public_bytes())),
        ("i".to_string(), i2p_b64_encode(&intro_bytes)),
    ])
    .expect("options");
    let address = RouterAddress::new(
        10,
        Date::from_millis(9_999_999_999_999),
        "SSU2".to_string(),
        options,
    )
    .expect("address");
    let sign = |options| {
        bundle
            .sign_router_info(
                Date::from_millis(wall_secs().saturating_mul(1000)),
                vec![address.clone()],
                Vec::new(),
                options,
            )
            .expect("sign")
            .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .expect("encode")
    };
    let mut router_info = sign(Mapping::empty());
    if router_info.len() < minimum_len {
        let padding = minimum_len - router_info.len();
        let entries = (0..padding.div_ceil(200))
            .map(|index| {
                (
                    format!("test-{index}"),
                    "x".repeat((padding - index * 200).min(200)),
                )
            })
            .collect();
        router_info = sign(Mapping::from_entries(entries).expect("fixture options"));
    }
    RouterKeys {
        peer: PeerId::from_hash(hash),
        hash,
        static_bytes,
        static_public,
        intro,
        router_info,
    }
}

struct Fixture {
    service: Ssu2RuntimeService,
    scope: ChildScope,
    handle: Ssu2ServiceHandle,
    keys: RouterKeys,
}

impl Fixture {
    fn addr(&self) -> SocketAddr {
        self.handle
            .local_v4()
            .or_else(|| self.handle.local_v6())
            .expect("bound loopback")
    }

    fn dial_target(&self, peer: &RouterKeys, addr: SocketAddr) -> Ssu2DialTarget {
        Ssu2DialTarget::new(peer.peer, peer.hash, addr, peer.static_public, peer.intro)
            .expect("dial target")
    }

    async fn shutdown_scope(self) -> usize {
        self.service.shutdown();
        let report = self.scope.shutdown().await;
        report.joined()
    }
}

async fn start_fixture_with_config(config: Ssu2RuntimeConfig, keys: RouterKeys) -> Fixture {
    start_fixture_with_config_and_mtu(config, keys, 1280).await
}

async fn start_fixture_with_bandwidth(
    config: Ssu2RuntimeConfig,
    keys: RouterKeys,
    bandwidth: Option<BandwidthGovernor>,
) -> Fixture {
    let service = Ssu2RuntimeService::new_with_bandwidth(
        config,
        Ssu2IdentityMaterial {
            router_hash: keys.hash,
            static_secret_bytes: keys.static_bytes,
            intro_key: keys.intro,
            router_info: keys.router_info.clone(),
        },
        bandwidth,
    )
    .expect("service");
    start_fixture_service(service, keys, false).await
}

async fn start_fixture_with_config_and_mtu(
    config: Ssu2RuntimeConfig,
    keys: RouterKeys,
    local_mtu: u16,
) -> Fixture {
    start_fixture_with_family(config, keys, local_mtu, false).await
}

async fn start_fixture_with_family(
    config: Ssu2RuntimeConfig,
    keys: RouterKeys,
    local_mtu: u16,
    ipv6: bool,
) -> Fixture {
    let service = Ssu2RuntimeService::new_for_controlled_mtu(
        config,
        Ssu2IdentityMaterial {
            router_hash: keys.hash,
            static_secret_bytes: keys.static_bytes,
            intro_key: keys.intro,
            router_info: keys.router_info.clone(),
        },
        local_mtu,
    )
    .expect("service");
    start_fixture_service(service, keys, ipv6).await
}

async fn start_fixture_service(
    service: Ssu2RuntimeService,
    keys: RouterKeys,
    ipv6: bool,
) -> Fixture {
    let token = CancellationToken::new();
    let scope = ChildScope::for_test(&token, ChildFailurePolicy::FailParent);
    let handle = service
        .start(
            &scope,
            Ssu2SocketConfig {
                ipv4: (!ipv6).then(|| "127.0.0.1:0".parse().expect("loopback")),
                ipv6: ipv6.then(|| "[::1]:0".parse().expect("loopback")),
            },
        )
        .await
        .expect("bind");
    Fixture {
        service,
        scope,
        handle,
        keys,
    }
}

#[tokio::test]
async fn depleted_inbound_client_budget_does_not_stall_ssu2_handshake_timer() {
    let governor = BandwidthGovernor::new(BandwidthGovernorConfig {
        inbound_bytes_per_second: 1,
        outbound_bytes_per_second: 1_000_000,
        burst_bytes: 4096,
        control_reserve_percent: 25,
        max_pending_requests: 16,
        max_pending_per_peer: 4,
    })
    .expect("bounded governor");
    governor
        .acquire(
            BandwidthDirection::Inbound,
            BandwidthPeerKey::from_local_digest([1; 32]),
            3072,
            &CancellationToken::new(),
        )
        .await
        .expect("deplete client allowance, retain control");
    let mut config = Ssu2RuntimeConfig::default();
    config.deadlines.handshake = Duration::from_secs(5);
    config.deadlines.scheduler_poll_max = Duration::from_millis(50);
    let fixture =
        start_fixture_with_bandwidth(config, make_router_keys(), Some(governor.clone())).await;
    let target_socket = UdpSocket::bind("127.0.0.1:0")
        .await
        .expect("loopback dial sink");
    let remote = make_router_keys();
    let target = fixture.dial_target(&remote, target_socket.local_addr().unwrap());
    let service = fixture.service.clone();
    let mut dialing = tokio::spawn(async move {
        service
            .dial_ssu2(target, Duration::from_secs(10), &CancellationToken::new())
            .await
    });
    let mut packet = [0_u8; 2048];
    let (initial_len, initial_source) =
        tokio::time::timeout(Duration::from_secs(2), target_socket.recv_from(&mut packet))
            .await
            .expect("initial token request sent")
            .expect("read request");
    assert!(initial_len > 0);
    assert_eq!(initial_source, fixture.addr());
    let initial_datagram = packet[..initial_len].to_vec();

    let ingress = UdpSocket::bind("127.0.0.1:0")
        .await
        .expect("loopback malformed sender");
    let address = fixture.addr();
    let flood = tokio::spawn(async move {
        let until = tokio::time::Instant::now() + Duration::from_secs(6);
        while tokio::time::Instant::now() < until {
            ingress.send_to(&[0u8; 1024], address).await.unwrap();
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    });

    let retransmit = tokio::time::timeout(
        Duration::from_millis(4200),
        target_socket.recv_from(&mut packet),
    )
    .await;
    let completed = tokio::time::timeout(Duration::from_millis(2500), &mut dialing).await;
    let snapshot = fixture.service.snapshot();
    let budget = governor.snapshot();
    flood.abort();
    let _ = flood.await;
    let joined = tokio::time::timeout(Duration::from_secs(2), fixture.shutdown_scope())
        .await
        .expect("cancel and join");
    assert!(joined >= 1);
    assert!(
        snapshot.datagrams_received > 0,
        "the actual socket received malformed traffic"
    );
    assert_eq!(
        snapshot.cheap_drops, snapshot.datagrams_received,
        "all unadmitted ingress counted"
    );
    assert_eq!(
        budget.inbound_bytes, 3072,
        "untrusted ingress cannot take control reserve"
    );
    assert_eq!(
        snapshot.handshake_timeouts, 1,
        "internal handshake deadline under depleted client budget"
    );
    let (resent_len, resent_source) = retransmit
        .expect("token-request retransmission deadline")
        .expect("read actual retransmitted datagram");
    assert_eq!(resent_source, initial_source);
    assert_eq!(&packet[..resent_len], initial_datagram.as_slice());
    assert!(
        matches!(completed, Ok(Ok(Err(Ssu2DialOutcome::Failed)))),
        "internal failure before caller timeout"
    );
    assert_eq!(
        governor.snapshot().pending_requests,
        0,
        "no stranded governor waiters"
    );
}

#[tokio::test]
async fn inbound_client_budget_recovers_to_authenticated_ssu2_after_loss() {
    let governor = BandwidthGovernor::new(BandwidthGovernorConfig {
        inbound_bytes_per_second: 1,
        outbound_bytes_per_second: 1_000_000,
        burst_bytes: 8192,
        control_reserve_percent: 25,
        max_pending_requests: 16,
        max_pending_per_peer: 4,
    })
    .unwrap();
    governor
        .acquire(
            BandwidthDirection::Inbound,
            BandwidthPeerKey::from_local_digest([1; 32]),
            6144,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let mut fixture = start_fixture_with_bandwidth(
        Ssu2RuntimeConfig::default(),
        make_router_keys(),
        Some(governor.clone()),
    )
    .await;
    let malformed = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    malformed
        .send_to(&[0u8; 1024], fixture.addr())
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while fixture.service.snapshot().cheap_drops == 0 {
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    })
    .await
    .expect("unadmitted datagram counted");
    assert_eq!(governor.snapshot().inbound_bytes, 6144);
    assert_eq!(governor.snapshot().pending_requests, 0);
    let before = fixture.service.snapshot();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        fixture.service.snapshot().datagrams_received,
        before.datagrams_received
    );
    assert_eq!(fixture.service.snapshot().cheap_drops, before.cheap_drops);

    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(8192)).await;
    tokio::time::resume();
    let peer = start_fixture(make_router_keys()).await;
    dial(&peer, &fixture.keys, fixture.addr()).await;
    wait_for_active(&fixture, 1).await;
    let expected = send(&peer, fixture.keys.peer, 0x644, 64, 1);
    assert_eq!(recv_exact(&mut fixture.handle, 1).await, vec![expected]);
    assert!(
        governor.snapshot().inbound_bytes > 6144,
        "actual authenticated ingress charged"
    );
    assert_eq!(governor.snapshot().pending_requests, 0);
    assert!(peer.shutdown_scope().await >= 1);
    assert!(fixture.shutdown_scope().await >= 1);
}

async fn start_fixture(keys: RouterKeys) -> Fixture {
    start_fixture_with_config(Ssu2RuntimeConfig::default(), keys).await
}

async fn dial(from: &Fixture, peer: &RouterKeys, addr: SocketAddr) -> Ssu2EstablishedLink {
    let target = from.dial_target(peer, addr);
    from.service
        .dial_ssu2(target, DIAL_TIMEOUT, &CancellationToken::new())
        .await
        .expect("dial")
}

async fn wait_for_active(fixture: &Fixture, expected: usize) {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        if fixture.service.snapshot().active_sessions == expected {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "active sessions did not reach {expected}"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn wait_for_cached(fixture: &Fixture, expected: usize) {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        if fixture.service.snapshot().cached_tokens >= expected {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "cached tokens did not reach {expected}"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn recv_exact(handle: &mut Ssu2ServiceHandle, count: usize) -> Vec<Vec<u8>> {
    let mut messages = Vec::new();
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    while messages.len() < count {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for I2NP");
        let next = tokio::time::timeout(remaining, handle.next_inbound())
            .await
            .expect("timeout")
            .expect("channel open");
        messages.push(next.bytes);
    }
    messages
}

/// Builds one deterministic encoded I2NP message: 9-byte transport
/// header (type, message ID, expiration) plus a patterned body.
fn i2np_message(id: u32, body_len: usize, seed: u8) -> Vec<u8> {
    assert!(body_len > 0);
    let mut bytes = Vec::with_capacity(9 + body_len);
    bytes.push(6_u8);
    bytes.extend_from_slice(&id.to_be_bytes());
    let expiration = wall_secs().saturating_add(3600).min(u64::from(u32::MAX)) as u32;
    bytes.extend_from_slice(&expiration.to_be_bytes());
    for index in 0..body_len {
        bytes.push(seed.wrapping_add((index % 251) as u8));
    }
    bytes
}

fn send(fixture: &Fixture, peer: PeerId, id: u32, body_len: usize, seed: u8) -> Vec<u8> {
    let bytes = i2np_message(id, body_len, seed);
    let message = EncodedI2npMessage::new(bytes.clone()).expect("message");
    assert_eq!(
        fixture
            .service
            .send_i2np(peer, message, Duration::from_secs(5)),
        Ssu2SendOutcome::Accepted
    );
    bytes
}

#[tokio::test]
async fn tokenless_establishment_over_real_udp() {
    let a = start_fixture(make_router_keys()).await;
    let b = start_fixture(make_router_keys()).await;

    let established = dial(&a, &b.keys, b.addr()).await;
    assert!(
        !established.used_cached_token,
        "first dial must take the tokenless Retry path"
    );
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;

    let snapshot_a = a.service.snapshot();
    let snapshot_b = b.service.snapshot();
    assert!(snapshot_a.sessions_established >= 1);
    assert!(snapshot_b.sessions_established >= 1);
    assert_eq!(snapshot_a.pending_outbound, 0);
    assert_eq!(snapshot_b.pending_inbound, 0);

    let manager_a = a
        .service
        .manager()
        .snapshot(Duration::from_secs(60))
        .expect("snapshot");
    assert!(
        manager_a
            .links
            .iter()
            .any(|link| link.authenticated && link.transport == TransportKind::Ssu2),
        "authenticated SSU2 link registered through the generic manager"
    );

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

#[tokio::test]
async fn runtime_negotiates_authenticated_version_from_peer_address() {
    use i2pr_transport_ssu2::Ssu2RouterAddress;
    for ipv6 in [false, true] {
        let spec_floor = if ipv6 {
            constants::MIN_MLKEM768_MTU_IPV6
        } else {
            constants::MIN_MLKEM768_MTU_IPV4
        };
        for (enabled, local_mtu, peer_mtu, expected) in [
            (true, 1500, 1500, constants::SSU2_VERSION_HYBRID_MLKEM768),
            (true, 1500, 1280, constants::SSU2_VERSION_HYBRID_MLKEM512),
            (
                true,
                spec_floor,
                1500,
                constants::SSU2_VERSION_HYBRID_MLKEM512,
            ),
            (
                true,
                1500,
                spec_floor,
                constants::SSU2_VERSION_HYBRID_MLKEM512,
            ),
            (false, 1500, 1500, constants::SSU2_VERSION),
        ] {
            let a = start_fixture_with_family(
                Ssu2RuntimeConfig {
                    pq_hybrid_enabled: enabled,
                    ..Ssu2RuntimeConfig::default()
                },
                make_router_keys(),
                local_mtu,
                ipv6,
            )
            .await;
            let b = start_fixture_with_family(
                Ssu2RuntimeConfig {
                    pq_hybrid_enabled: true,
                    ..Ssu2RuntimeConfig::default()
                },
                make_router_keys(),
                peer_mtu,
                ipv6,
            )
            .await;
            let address = RouterAddress::new(
                10,
                Date::from_millis(0),
                "SSU2".to_string(),
                Mapping::from_entries(vec![
                    ("host".to_string(), b.addr().ip().to_string()),
                    ("port".to_string(), b.addr().port().to_string()),
                    ("v".to_string(), "2".to_string()),
                    (
                        "s".to_string(),
                        i2p_b64_encode(b.keys.static_public.as_bytes()),
                    ),
                    ("i".to_string(), i2p_b64_encode(b.keys.intro.as_bytes())),
                    ("pq".to_string(), "4,3".to_string()),
                    ("mtu".to_string(), peer_mtu.to_string()),
                ])
                .unwrap(),
            )
            .unwrap();
            let parsed = Ssu2RouterAddress::parse(&address).expect("peer address");
            let target = a
                .dial_target(&b.keys, b.addr())
                .with_peer_router_address(&parsed);
            let established = a
                .service
                .dial_ssu2(target, DIAL_TIMEOUT, &CancellationToken::new())
                .await
                .expect("dial");
            wait_for_active(&b, 1).await;
            let a_link = established.link.clone().link_id();
            assert_eq!(a.service.session_handshake_version(a_link), Some(expected));
            let b_links = b.service.session_peer_links(a.keys.peer);
            assert_eq!(b_links.len(), 1);
            assert_eq!(
                b.service.session_handshake_version(b_links[0]),
                Some(expected)
            );
            a.shutdown_scope().await;
            b.shutdown_scope().await;
        }
    }
}

#[tokio::test]
async fn confirmed_batch_staging_refusal_does_not_promote_outbound() {
    let keys = make_router_keys_with_padding(1050);
    assert!(
        (1001..=1140).contains(&keys.router_info.len()),
        "requires fragmented Confirmed within payload bound"
    );
    let a = start_fixture_with_config(
        Ssu2RuntimeConfig {
            limits: Ssu2RuntimeLimits {
                max_outbound_datagrams: 1,
                ..Ssu2RuntimeLimits::default()
            },
            ..Ssu2RuntimeConfig::default()
        },
        keys,
    )
    .await;
    let b = start_fixture(make_router_keys()).await;
    let target = a.dial_target(&b.keys, b.addr());
    let result = a
        .service
        .dial_ssu2(target, DIAL_TIMEOUT, &CancellationToken::new())
        .await;
    assert!(matches!(result, Err(Ssu2DialOutcome::Failed)));
    let snapshot = a.service.snapshot();
    assert_eq!(snapshot.pending_outbound, 0);
    assert_eq!(snapshot.active_sessions, 0);
    assert_eq!(snapshot.sessions_established, 0);
    assert!(snapshot.staging_drops > 0);
    assert_eq!(b.service.snapshot().sessions_established, 0);
    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

#[tokio::test]
async fn refused_created_does_not_retain_inbound_admission() {
    let a = start_fixture_with_config_and_mtu(
        Ssu2RuntimeConfig {
            pq_hybrid_enabled: true,
            ..Ssu2RuntimeConfig::default()
        },
        make_router_keys(),
        1500,
    )
    .await;
    let b = start_fixture_with_config_and_mtu(
        Ssu2RuntimeConfig {
            pq_hybrid_enabled: true,
            limits: Ssu2RuntimeLimits {
                max_pending_per_ip: 1,
                max_pending_per_subnet: 1,
                max_outbound_bytes: 256,
                ..Ssu2RuntimeLimits::default()
            },
            ..Ssu2RuntimeConfig::default()
        },
        make_router_keys(),
        1500,
    )
    .await;
    let target = a
        .dial_target(&b.keys, b.addr())
        .with_peer_negotiation(1500, true, true);
    let result = a
        .service
        .dial_ssu2(target, Duration::from_secs(3), &CancellationToken::new())
        .await;
    assert!(result.is_err());
    let snapshot = b.service.snapshot();
    assert_eq!(snapshot.pending_inbound, 0);
    assert_eq!(snapshot.sessions_established, 0);
    assert!(snapshot.staging_drops > 0);
    let c = start_fixture(make_router_keys()).await;
    let established = dial(&c, &b.keys, b.addr()).await;
    wait_for_active(&b, 1).await;
    assert_eq!(
        c.service
            .session_handshake_version(established.link.link_id()),
        Some(constants::SSU2_VERSION)
    );
    a.shutdown_scope().await;
    b.shutdown_scope().await;
    c.shutdown_scope().await;
}

#[tokio::test]
async fn controlled_mtu_cannot_bind_or_dial_outside_loopback() {
    let keys = make_router_keys();
    let identity = Ssu2IdentityMaterial {
        router_hash: keys.hash,
        static_secret_bytes: keys.static_bytes,
        intro_key: keys.intro,
        router_info: keys.router_info.clone(),
    };
    let service =
        Ssu2RuntimeService::new_for_controlled_mtu(Ssu2RuntimeConfig::default(), identity, 1500)
            .expect("controlled MTU");
    let token = CancellationToken::new();
    let scope = ChildScope::for_test(&token, ChildFailurePolicy::FailParent);
    let result = service
        .start(
            &scope,
            Ssu2SocketConfig {
                ipv4: Some("0.0.0.0:0".parse().unwrap()),
                ipv6: None,
            },
        )
        .await;
    assert!(
        result.is_err(),
        "wildcard bind must be refused before socket creation"
    );
    for wrong in [
        Ssu2SocketConfig {
            ipv4: Some("[::1]:0".parse().unwrap()),
            ipv6: None,
        },
        Ssu2SocketConfig {
            ipv4: None,
            ipv6: Some("127.0.0.1:0".parse().unwrap()),
        },
    ] {
        assert!(
            service.start(&scope, wrong).await.is_err(),
            "family mismatch must refuse before bind"
        );
    }
    let _handle = service
        .start(
            &scope,
            Ssu2SocketConfig {
                ipv4: Some("127.0.0.1:0".parse().unwrap()),
                ipv6: None,
            },
        )
        .await
        .expect("isolated bind");
    let target = Ssu2DialTarget::new_private_lan(
        keys.peer,
        keys.hash,
        "10.255.255.254:17654".parse().unwrap(),
        keys.static_public,
        keys.intro,
    )
    .expect("private-LAN target");
    assert!(matches!(
        service.dial_ssu2(target, DIAL_TIMEOUT, &token).await,
        Err(Ssu2DialOutcome::Failed)
    ));
    assert_eq!(service.snapshot().pending_outbound, 0);
    service.shutdown();
    let _ = scope.shutdown().await;
}

/// The bounded active-peer-hash projection names exactly the
/// live session peer on both directions and goes empty after release.
#[tokio::test]
async fn active_peer_hashes_names_live_session_peers() {
    let a = start_fixture(make_router_keys()).await;
    let b = start_fixture(make_router_keys()).await;
    assert!(a.service.active_peer_hashes().is_empty());
    assert!(b.service.active_peer_hashes().is_empty());

    let _established = dial(&a, &b.keys, b.addr()).await;
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;

    assert_eq!(a.service.active_peer_hashes(), vec![b.keys.hash]);
    assert_eq!(b.service.active_peer_hashes(), vec![a.keys.hash]);

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

#[tokio::test]
async fn cached_token_establishment_with_stale_recovery() {
    let a = start_fixture(make_router_keys()).await;
    let b = start_fixture(make_router_keys()).await;

    // First session: tokenless, then the responder's NewToken
    // announcement arrives in-band and the initiator caches it.
    let first = dial(&a, &b.keys, b.addr()).await;
    assert!(!first.used_cached_token);
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;
    wait_for_cached(&a, 1).await;

    // Clean close of the first session on both sides.
    first.link.close(TerminationCategory::LocalShutdown);
    wait_for_active(&a, 0).await;
    wait_for_active(&b, 0).await;

    // Second session: the cached token skips the Retry round trip,
    // and the one-use token is consumed by the responder.
    let second = dial(&a, &b.keys, b.addr()).await;
    assert!(
        second.used_cached_token,
        "second dial must use the cached token path"
    );
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;
    // Wait for the second session's own spare before closing: the
    // NewToken announcement is still in flight at promotion time.
    wait_for_cached(&a, 1).await;
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        if b.service.snapshot().token_table_entries == 1 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "token table must hold exactly the fresh spare"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
    second.link.close(TerminationCategory::LocalShutdown);
    wait_for_active(&a, 0).await;
    wait_for_active(&b, 0).await;

    // Stale-token recovery: rotate the responder table so the newly
    // cached token is unknown, then dial. The cached attempt finds no
    // SessionCreated inside the grace period and the same dial
    // transparently restarts tokenless.
    wait_for_cached(&a, 1).await;
    b.service.rotate_address_tokens();
    let third = dial(&a, &b.keys, b.addr()).await;
    assert!(
        !third.used_cached_token,
        "stale cached token must fall back to the tokenless path"
    );
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;
    third.link.close(TerminationCategory::LocalShutdown);
    wait_for_active(&a, 0).await;
    wait_for_active(&b, 0).await;

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

#[tokio::test]
async fn bidirectional_i2np_exchange_with_fragmentation() {
    let mut a = start_fixture(make_router_keys()).await;
    let mut b = start_fixture(make_router_keys()).await;

    let _link = dial(&a, &b.keys, b.addr()).await;
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;

    // A→B: small, boundary-sized, and multi-fragment messages.
    let a_to_b = vec![
        send(&a, b.keys.peer, 0xA001, 100, 0x11),
        send(&a, b.keys.peer, 0xA002, 1024, 0x22),
        send(&a, b.keys.peer, 0xA003, 3000, 0x33),
    ];
    // B→A: small and fragmented messages on the reverse path.
    let b_to_a = vec![
        send(&b, a.keys.peer, 0xB001, 64, 0x44),
        send(&b, a.keys.peer, 0xB002, 2500, 0x55),
    ];

    let received_b = recv_exact(&mut b.handle, a_to_b.len()).await;
    let received_a = recv_exact(&mut a.handle, b_to_a.len()).await;
    // Ordered delivery between distinct I2NP messages is not
    // required, so both directions compare as sorted byte sets.
    let mut sorted_b = received_b.clone();
    sorted_b.sort();
    let mut sorted_a_to_b = a_to_b.clone();
    sorted_a_to_b.sort();
    assert_eq!(sorted_b, sorted_a_to_b, "A→B bytes must round-trip exactly");
    let mut sorted_a = received_a.clone();
    sorted_a.sort();
    let mut sorted_b_to_a = b_to_a.clone();
    sorted_b_to_a.sort();
    assert_eq!(sorted_a, sorted_b_to_a, "B→A bytes must round-trip exactly");

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

/// Source-owner receipt contract: an explicitly enabled offline
/// observer sees the real UDP session, exact authenticated ingress, and only
/// the I2NP ID whose encrypted datagram was accepted by the socket writer.
#[tokio::test]
async fn qualification_observer_tracks_real_authenticated_ssu2_events() {
    let config = Ssu2RuntimeConfig {
        qualification_observer: true,
        ..Ssu2RuntimeConfig::default()
    };
    let a = start_fixture_with_config(config, make_router_keys()).await;
    let mut b = start_fixture_with_config(config, make_router_keys()).await;
    let observer_a = a.service.qualification_observer().expect("observer A");
    let observer_b = b.service.qualification_observer().expect("observer B");

    let _link = dial(&a, &b.keys, b.addr()).await;
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;
    let expected_id = 0xA480;
    send(&a, b.keys.peer, expected_id, 128, 0x48);
    let received = recv_exact(&mut b.handle, 1).await;
    assert_eq!(received[0][1..5], expected_id.to_be_bytes());

    let (events_a, overflow_a) = observer_a.drain();
    let (events_b, overflow_b) = observer_b.drain();
    assert!(!overflow_a && !overflow_b);
    assert!(events_a.iter().any(|event| {
        event.kind() == i2pr_runtime::Ssu2QualificationEventKind::LocalIdentityAttested
            && event.link_generation() == 0
    }));
    assert!(events_a.iter().any(|event| {
        event.kind() == i2pr_runtime::Ssu2QualificationEventKind::SocketsBound
            && event.link_generation() == 0
    }));
    assert!(events_a.iter().any(|event| {
        event.kind() == i2pr_runtime::Ssu2QualificationEventKind::OutboundSessionAuthenticated
            && event.peer_commitment() == observer_a.peer_commitment(b.keys.peer).expect("peer")
    }));
    assert!(events_a.iter().any(|event| {
        event.kind() == i2pr_runtime::Ssu2QualificationEventKind::I2npQueueAccepted
            && event.message_id() == Some(expected_id)
            && event.peer_commitment() == observer_a.peer_commitment(b.keys.peer).expect("peer")
    }));
    assert!(events_a.iter().any(|event| {
        event.kind() == i2pr_runtime::Ssu2QualificationEventKind::I2npDatagramWritten
            && event.message_id() == Some(expected_id)
            && event.peer_commitment() == observer_a.peer_commitment(b.keys.peer).expect("peer")
    }));
    assert!(events_b.iter().any(|event| {
        event.kind() == i2pr_runtime::Ssu2QualificationEventKind::AuthenticatedI2npReceived
            && event.message_id() == Some(expected_id)
            && event.peer_commitment() == observer_b.peer_commitment(a.keys.peer).expect("peer")
    }));

    a.shutdown_scope().await;
    b.shutdown_scope().await;
    let (shutdown_events, overflowed) = observer_a.drain();
    assert!(!overflowed);
    assert!(shutdown_events.iter().any(|event| {
        event.kind() == i2pr_runtime::Ssu2QualificationEventKind::RouterShutdown
            && event.link_generation() == 0
    }));
}

#[tokio::test]
async fn source_write_receipt_waits_for_every_original_ssu2_fragment() {
    let a = start_fixture(make_router_keys()).await;
    let mut b = start_fixture(make_router_keys()).await;
    let _link = dial(&a, &b.keys, b.addr()).await;
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;

    let expected_id = 0xA481;
    let bytes = i2np_message(expected_id, 3_600, 0x49);
    let message = EncodedI2npMessage::new(bytes.clone()).expect("message");
    let (outcome, link_id, receipt) =
        a.service
            .send_i2np_with_receipt(b.keys.peer, message, Duration::from_secs(5));
    assert_eq!(outcome, Ssu2SendOutcome::Accepted);
    assert!(
        link_id.is_some(),
        "ticket must bind to one active generation"
    );
    tokio::time::timeout(
        Duration::from_secs(5),
        receipt.expect("accepted send returns ticket"),
    )
    .await
    .expect("bounded source-write receipt")
    .expect("session owner settles source-write receipt");
    assert_eq!(recv_exact(&mut b.handle, 1).await, vec![bytes]);

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

#[tokio::test]
async fn data_loss_recovers_with_exact_once_delivery() {
    let a = start_fixture(make_router_keys()).await;
    let mut b = start_fixture(make_router_keys()).await;

    let _link = dial(&a, &b.keys, b.addr()).await;
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;
    // Settle handshake/announcement traffic, then arm deterministic
    // drops relative to the next transmissions.
    tokio::time::sleep(Duration::from_millis(300)).await;
    a.service.set_test_faults(Some(Ssu2TestFaults {
        drop_transmit: [0, 1].into_iter().collect(),
        ..Default::default()
    }));

    let mut expected = Vec::new();
    for (index, seed) in [0x61_u8, 0x62, 0x63].iter().enumerate() {
        expected.push(send(&a, b.keys.peer, 0xC001 + index as u32, 900, *seed));
    }
    // Disarm only after delivery: transmission is asynchronous, so
    // disarming here would race the flush and void the policy.
    let received = recv_exact(&mut b.handle, expected.len()).await;
    a.service.set_test_faults(None);
    assert_eq!(
        received.len(),
        expected.len(),
        "fresh retransmission must recover every loss"
    );
    let received_set: HashSet<Vec<u8>> = received.into_iter().collect();
    let expected_set: HashSet<Vec<u8>> = expected.into_iter().collect();
    assert_eq!(received_set, expected_set);
    assert!(
        a.service.snapshot().fault_drops >= 2,
        "fault policy must have applied"
    );

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

#[tokio::test]
async fn ack_loss_reorder_and_duplicate_recover_exactly_once() {
    let a = start_fixture(make_router_keys()).await;
    let mut b = start_fixture(make_router_keys()).await;

    let _link = dial(&a, &b.keys, b.addr()).await;
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Drop the responder's first reply transmissions (its ACKs): the
    // initiator must recover via RTO without ever redelivering. Two
    // drops keep the recovery inside three RTO rounds.
    b.service.set_test_faults(Some(Ssu2TestFaults {
        drop_transmit: [0, 1].into_iter().collect(),
        ..Default::default()
    }));
    let first = send(&a, b.keys.peer, 0xD001, 200, 0x71);
    let received = recv_exact(&mut b.handle, 1).await;
    assert_eq!(received, vec![first]);
    // Keep the ACK-loss policy armed through recovery: the dropped
    // indices cover only the first replies, and later retransmissions
    // take higher indices.

    // Reorder the next two transmissions, then duplicate one: I2NP
    // delivery stays exact and at most once.
    tokio::time::sleep(Duration::from_millis(300)).await;
    a.service.set_test_faults(Some(Ssu2TestFaults {
        duplicate_transmit: [1].into_iter().collect(),
        swap_next_two: true,
        ..Default::default()
    }));
    let second = send(&a, b.keys.peer, 0xD002, 200, 0x72);
    let third = send(&a, b.keys.peer, 0xD003, 200, 0x73);
    let rest = recv_exact(&mut b.handle, 2).await;
    a.service.set_test_faults(None);
    b.service.set_test_faults(None);
    let rest_set: HashSet<Vec<u8>> = rest.into_iter().collect();
    assert_eq!(rest_set, HashSet::from([second, third]));
    // Quiet period: duplicates must not surface as redelivery.
    let quiet = tokio::time::timeout(Duration::from_millis(500), b.handle.next_inbound()).await;
    assert!(quiet.is_err(), "no duplicate redelivery may surface");

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

#[tokio::test]
async fn malformed_and_random_traffic_creates_no_state() {
    let a = start_fixture(make_router_keys()).await;
    let baseline = a.service.snapshot();
    let probe = UdpSocket::bind("127.0.0.1:0").await.expect("probe");
    probe.connect(a.addr()).await.expect("connect");

    let mut garbage = vec![0_u8; 1];
    probe.send(&garbage).await.expect("send");
    garbage = vec![0xFF_u8; 39];
    probe.send(&garbage).await.expect("send");
    let mut random = vec![0_u8; 1472];
    OsRng.try_fill_bytes(&mut random).expect("rng");
    for chunk in random.chunks(256) {
        probe.send(chunk).await.expect("send");
    }
    probe.send(&random).await.expect("send");
    // Truncated long-header shape plus unknown-type bytes.
    probe.send(&[0x01_u8; 48]).await.expect("send");
    // Spoofed-source burst from a second socket.
    let spoofer = UdpSocket::bind("127.0.0.1:0").await.expect("spoofer");
    spoofer.connect(a.addr()).await.expect("connect");
    for _ in 0..64 {
        spoofer.send(&random).await.expect("send");
    }
    tokio::time::sleep(Duration::from_millis(400)).await;

    let after = a.service.snapshot();
    assert_eq!(after.pending_outbound, 0);
    assert_eq!(after.pending_inbound, 0);
    assert_eq!(after.active_sessions, 0);
    assert_eq!(after.token_table_entries, 0);
    assert!(
        after.cheap_drops > baseline.cheap_drops,
        "random traffic must be cheaply rejected"
    );

    // The service is still healthy: a real dial succeeds afterwards.
    let b = start_fixture(make_router_keys()).await;
    let established = dial(&a, &b.keys, b.addr()).await;
    assert!(!established.used_cached_token);
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

#[tokio::test]
async fn active_session_cap_denies_with_baseline_return() {
    let config = Ssu2RuntimeConfig {
        limits: Ssu2RuntimeLimits {
            max_active_sessions: 2,
            max_active_per_ip: 2,
            max_active_per_subnet: 2,
            ..Default::default()
        },
        ..Default::default()
    };
    let a = start_fixture_with_config(config, make_router_keys()).await;
    let mut b = start_fixture(make_router_keys()).await;
    let c = start_fixture(make_router_keys()).await;
    let d = start_fixture(make_router_keys()).await;

    // Two sessions to distinct peers fill the exact ceiling. Distinct
    // peers matter: the generic duplicate policy keeps only one link
    // per peer/direction pair, independent of this ceiling.
    let first = dial(&a, &b.keys, b.addr()).await;
    let second = dial(&a, &c.keys, c.addr()).await;
    wait_for_active(&a, 2).await;
    // At the exact ceiling the next dial is denied, not queued.
    let target = a.dial_target(&d.keys, d.addr());
    let denied = a
        .service
        .dial_ssu2(target, DIAL_TIMEOUT, &CancellationToken::new())
        .await;
    assert!(
        matches!(denied, Err(Ssu2DialOutcome::ResourceDenied)),
        "third dial at the ceiling must be denied"
    );

    // Rapid sends stay within typed outcomes and every accepted
    // message round-trips exactly.
    let mut accepted = Vec::new();
    for index in 0..70_u32 {
        let bytes = i2np_message(0xE000 + index, 700, 0x81);
        let message = EncodedI2npMessage::new(bytes.clone()).expect("message");
        match a
            .service
            .send_i2np(b.keys.peer, message, Duration::from_secs(5))
        {
            Ssu2SendOutcome::Accepted => accepted.push(bytes),
            Ssu2SendOutcome::QueueFull => {}
            outcome => panic!("unexpected send outcome: {outcome:?}"),
        }
    }
    assert!(!accepted.is_empty(), "at least one send must be accepted");
    let received = recv_exact(&mut b.handle, accepted.len()).await;
    assert_eq!(
        received.into_iter().collect::<HashSet<_>>(),
        accepted.into_iter().collect::<HashSet<_>>()
    );

    // Cancellation and shutdown return every table to baseline.
    let manager_links = |fixture: &Fixture| {
        fixture
            .service
            .manager()
            .snapshot(Duration::from_secs(60))
            .expect("snapshot")
            .links
            .len()
    };
    for link_id in [first.link.link_id(), second.link.link_id()] {
        a.service
            .close_ssu2(link_id, TerminationCategory::LocalShutdown);
    }
    wait_for_active(&a, 0).await;
    wait_for_active(&b, 0).await;
    wait_for_active(&c, 0).await;
    assert_eq!(manager_links(&a), 0);
    assert_eq!(manager_links(&b), 0);
    assert_eq!(manager_links(&c), 0);
    let snapshot = a.service.snapshot();
    assert_eq!(snapshot.pending_outbound + snapshot.pending_inbound, 0);

    a.shutdown_scope().await;
    b.shutdown_scope().await;
    c.shutdown_scope().await;
    d.shutdown_scope().await;
}

#[tokio::test]
async fn graceful_close_abrupt_peer_and_cancel_return_to_baseline() {
    let config = Ssu2RuntimeConfig {
        deadlines: Ssu2RuntimeDeadlines {
            idle: Duration::from_millis(1500),
            ..Default::default()
        },
        ..Default::default()
    };
    let a = start_fixture_with_config(config, make_router_keys()).await;
    let b = start_fixture(make_router_keys()).await;
    let c = start_fixture(make_router_keys()).await;

    // Sessions to distinct peers: the generic duplicate policy keeps a
    // single link per peer/direction pair, so the two-session baseline
    // needs two peers.
    let first = dial(&a, &b.keys, b.addr()).await;
    let _second = dial(&a, &c.keys, c.addr()).await;
    wait_for_active(&a, 2).await;
    wait_for_active(&b, 1).await;
    wait_for_active(&c, 1).await;

    // Graceful close of one session notifies the peer, which releases
    // its side without touching the surviving session.
    first.link.close(TerminationCategory::LocalShutdown);
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 0).await;
    wait_for_active(&c, 1).await;

    // Abrupt peer shutdown: no more traffic flows on the surviving
    // session, so its idle deadline fires and releases its tables.
    c.service.shutdown();
    let joined_c = c.scope.shutdown().await.joined();
    assert!(joined_c >= 1, "loop task must join");
    wait_for_active(&a, 0).await;
    let snapshot_a = a.service.snapshot();
    assert_eq!(snapshot_a.pending_outbound + snapshot_a.pending_inbound, 0);

    // Cancelling the remaining service with (recently) active state
    // still joins every task and empties every table.
    let snapshot = a.service.snapshot();
    assert_eq!(snapshot.pending_outbound, 0);
    assert_eq!(snapshot.pending_inbound, 0);
    assert_eq!(snapshot.active_sessions, 0);
    assert_eq!(
        a.service
            .manager()
            .snapshot(Duration::from_secs(60))
            .expect("snapshot")
            .links
            .len(),
        0
    );
    let joined_a = a.shutdown_scope().await;
    assert!(joined_a >= 1, "loop task must join");
    b.shutdown_scope().await;
}

/// Every handoff message in these tests carries its full encoded form;
/// this pins the transport-neutral shape the runtime must preserve.
#[test]
fn inbound_handoff_shape_is_transport_neutral() {
    fn assert_shape(message: &Ssu2InboundI2np) {
        assert!(!message.bytes.is_empty());
        assert!(message.bytes.len() <= MAX_I2NP_MESSAGE_BYTES);
    }
    assert_shape(&Ssu2InboundI2np {
        link_id: LinkId::new(1).expect("id"),
        peer: PeerId::from_hash(Hash::from_bytes([9_u8; 32])),
        bytes: vec![6, 0, 0, 0, 1, 0, 0, 0, 2, 9],
    });
}

// ---------------------------------------------------------------------------
// The live relay-tag request path and the outbound relay carriage API.
// ---------------------------------------------------------------------------

/// Builds one valid Relay Intro block for the carriage rows.
fn relay_intro_block(alice: &RouterKeys, relay_tag: u32) -> RelayIntroBlock {
    RelayIntroBlock::new(
        *alice.hash.as_bytes(),
        0x5A5A_0001,
        relay_tag,
        u32::try_from(wall_secs()).unwrap_or(1_700_000_000),
        2,
        Ssu2Endpoint::from_socket_addr("127.0.0.1:43000".parse().expect("addr")).expect("endpoint"),
        vec![0xA5; 64],
    )
    .expect("relay intro")
}

/// Builds one valid Relay Request block for the carriage rows.
fn relay_request_block(relay_tag: u32) -> RelayRequestBlock {
    RelayRequestBlock::new(
        0x5A5A_0002,
        relay_tag,
        u32::try_from(wall_secs()).unwrap_or(1_700_000_000),
        2,
        Ssu2Endpoint::from_socket_addr("127.0.0.1:43001".parse().expect("addr")).expect("endpoint"),
        vec![0xB6; 64],
    )
    .expect("relay request")
}

/// Builds one valid Relay Response block for the carriage rows.
fn relay_response_block() -> RelayResponseBlock {
    RelayResponseBlock::accept(
        0x5A5A_0003,
        u32::try_from(wall_secs()).unwrap_or(1_700_000_000),
        2,
        Ssu2Endpoint::from_socket_addr("127.0.0.1:43002".parse().expect("addr")).expect("endpoint"),
        vec![0xC7; 64],
        0x1234_5678_9ABC_DEF0,
    )
    .expect("relay response")
}

/// Waits until the peer's relay counters show at least `expected` observed
/// relay-tag requests.
async fn wait_for_tag_requests(fixture: &Fixture, expected: u64) {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        if fixture.service.relay_counters().tag_requests_observed >= expected {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "observed relay-tag requests did not reach {expected}"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// A live peer that asks for a relay tag over a real
/// session receives one, and the tag resolves to the **requesting** peer's
/// router hash — the sharp half of the row, because it proves the tag is
/// bound to the handshake-authenticated requester and to nobody else.
#[tokio::test]
async fn live_relay_tag_request_answers_with_a_tag_bound_to_the_requester() {
    let introducer = Ssu2RuntimeConfig {
        introducer_service: true,
        ..Ssu2RuntimeConfig::default()
    };
    // The requester keeps its own introducer gate off: the request
    // carries no policy, and the answer comes from the receiving peer's
    // operator opt-in.
    let mut a = start_fixture(make_router_keys()).await;
    let b = start_fixture_with_config(introducer, make_router_keys()).await;

    let _link = dial(&a, &b.keys, b.addr()).await;
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;

    a.service
        .queue_relay_tag_request(b.keys.peer)
        .expect("queue the relay-tag request");

    let observed = tokio::time::timeout(WAIT_TIMEOUT, a.handle.next_relay_event())
        .await
        .expect("bounded relay handoff wait")
        .expect("relay handoff open");
    assert_eq!(observed.peer, b.keys.peer);
    let Ssu2RelayEvent::Tag(tag) = observed.event else {
        panic!("the requesting peer must observe a relay tag");
    };
    assert_ne!(tag, 0, "a relay tag is never zero");
    assert_eq!(
        b.service.relay_tag_owner(tag, wall_secs()),
        Some(*a.keys.hash.as_bytes()),
        "the tag must be bound to the requesting peer's router hash"
    );
    assert_eq!(
        a.service.relay_tag_owner(tag, wall_secs()),
        None,
        "the tag must be bound to nobody else"
    );

    let counters = b.service.relay_counters();
    assert_eq!(counters.tag_requests_observed, 1);
    assert_eq!(counters.tags_issued, 1);
    assert_eq!(counters.tag_refused_disabled, 0);
    assert_eq!(counters.tag_refused_quota, 0);
    assert_eq!(
        a.service.relay_counters().tags_observed_inbound,
        1,
        "the requester counts the tag it observed"
    );

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

/// With the operator's default-off introducer opt-in, a
/// relay-tag request is refused by reason. No tag is issued, no answer is
/// queued, and nothing resolves to an owner.
#[tokio::test]
async fn relay_tag_request_is_refused_when_the_introducer_is_disabled() {
    let mut a = start_fixture(make_router_keys()).await;
    // The default configuration keeps the introducer service disabled.
    let b = start_fixture(make_router_keys()).await;
    assert!(!b.service.introducer_service_enabled());

    let _link = dial(&a, &b.keys, b.addr()).await;
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;

    a.service
        .queue_relay_tag_request(b.keys.peer)
        .expect("queue the relay-tag request");
    wait_for_tag_requests(&b, 1).await;

    let counters = b.service.relay_counters();
    assert_eq!(counters.tag_refused_disabled, 1);
    assert_eq!(counters.tags_issued, 0);
    assert_eq!(counters.tag_refused_quota, 0);
    assert_eq!(counters.tag_refused_random, 0);

    // No tag reaches the requester.
    match tokio::time::timeout(Duration::from_millis(500), a.handle.next_relay_event()).await {
        Err(_) => {}
        Ok(Some(event)) => panic!("no relay tag may surface: {event:?}"),
        Ok(None) => panic!("the relay handoff closed early"),
    }
    // Nothing was bound, so no tag resolves to an owner.
    assert_eq!(b.service.relay_tag_owner(1, wall_secs()), None);
    assert_eq!(b.service.relay_tag_owner(u32::MAX, wall_secs()), None);
    assert_eq!(
        a.service.relay_counters().tags_observed_inbound,
        0,
        "the requester observed no tag"
    );

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

/// A queued relay block leaves on the next Data packet of
/// the live session and the peer decodes it intact.
#[tokio::test]
async fn queued_relay_intro_reaches_the_peer_intact() {
    let a = start_fixture(make_router_keys()).await;
    let mut b = start_fixture(make_router_keys()).await;

    let _link = dial(&a, &b.keys, b.addr()).await;
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;

    let intro = relay_intro_block(&a.keys, 0x0BAD_F00D);
    a.service
        .queue_relay_intro(b.keys.peer, intro.clone())
        .expect("queue the relay intro");

    let observed = tokio::time::timeout(WAIT_TIMEOUT, b.handle.next_relay_event())
        .await
        .expect("bounded relay handoff wait")
        .expect("relay handoff open");
    assert_eq!(observed.peer, a.keys.peer);
    let Ssu2RelayEvent::Intro(received) = observed.event else {
        panic!("the peer must observe the queued relay intro");
    };
    assert_eq!(received, intro, "the relay block must arrive intact");
    assert_eq!(
        a.service.relay_counters().blocks_queued,
        1,
        "the sender counts the queued block"
    );

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

/// A peer with no live session is refused; the runtime
/// never guesses a destination.
#[tokio::test]
async fn relay_carriage_without_a_live_session_is_refused() {
    let a = start_fixture(make_router_keys()).await;
    let unknown = PeerId::from_bytes([0x5A; 32]);

    assert_eq!(
        a.service
            .queue_relay_intro(unknown, relay_intro_block(&a.keys, 0x0BAD_F00D)),
        Err(Ssu2RelayQueueError::NoSession)
    );
    assert_eq!(
        a.service
            .queue_relay_request(unknown, relay_request_block(0x0BAD_F00D)),
        Err(Ssu2RelayQueueError::NoSession)
    );
    assert_eq!(
        a.service
            .queue_relay_response(unknown, relay_response_block()),
        Err(Ssu2RelayQueueError::NoSession)
    );
    assert_eq!(
        a.service.queue_relay_tag_request(unknown),
        Err(Ssu2TagRequestError::NotQueued(
            Ssu2RelayQueueError::NoSession
        ))
    );
    assert_eq!(
        a.service.relay_counters().blocks_refused_no_session,
        4,
        "every refusal is counted by reason"
    );
    assert_eq!(a.service.relay_counters().blocks_queued, 0);

    a.shutdown_scope().await;
}

/// Once the session is terminated the runtime releases
/// the link and the peer index in the same locked operation, so the
/// carriage is refused instead of being carried by a dead session.
///
/// The `SessionTerminated` mapping itself — the transport's
/// `SessionError::Terminated` — is covered by the runtime's focused unit
/// test (`relay_session_errors_map_onto_carriage_refusals`), because a
/// terminated session is never observable through the public carriage API.
#[tokio::test]
async fn relay_carriage_after_the_session_terminates_is_refused() {
    let a = start_fixture(make_router_keys()).await;
    let b = start_fixture(make_router_keys()).await;

    let link = dial(&a, &b.keys, b.addr()).await;
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;

    link.link.close(TerminationCategory::LocalShutdown);
    wait_for_active(&a, 0).await;

    assert_eq!(
        a.service
            .queue_relay_intro(b.keys.peer, relay_intro_block(&a.keys, 0x0BAD_F00D)),
        Err(Ssu2RelayQueueError::NoSession)
    );
    assert_eq!(
        a.service.queue_relay_tag_request(b.keys.peer),
        Err(Ssu2TagRequestError::NotQueued(
            Ssu2RelayQueueError::NoSession
        ))
    );

    a.shutdown_scope().await;
    b.shutdown_scope().await;
}

/// The transport's control queue is bounded at
/// `DATA_MAX_SENT_PACKETS` (256). Once it is at that ceiling the runtime
/// refuses the carriage with `ControlQueueFull` instead of growing the
/// queue.
///
/// The ceiling is reached by starving the session's congestion window:
/// the peer's socket is gone, so no acknowledgement ever arrives and the
/// session stops transmitting, which leaves the queued controls in place.
#[tokio::test]
async fn relay_carriage_is_refused_once_the_control_queue_is_full() {
    let a = start_fixture(make_router_keys()).await;
    let b = start_fixture(make_router_keys()).await;

    let _link = dial(&a, &b.keys, b.addr()).await;
    wait_for_active(&a, 1).await;
    wait_for_active(&b, 1).await;

    // The peer goes away without a termination block, so the session
    // stays registered but never receives an acknowledgement.
    b.service.shutdown();
    let joined_b = b.scope.shutdown().await.joined();
    assert!(joined_b >= 1, "loop task must join");

    let intro = relay_intro_block(&a.keys, 0x0BAD_F00D);
    let mut refused = None;
    for _ in 0..4_096 {
        match a.service.queue_relay_intro(b.keys.peer, intro.clone()) {
            Ok(()) => {}
            Err(error) => {
                refused = Some(error);
                break;
            }
        }
    }
    assert_eq!(
        refused,
        Some(Ssu2RelayQueueError::ControlQueueFull),
        "the bounded control queue must refuse the carriage"
    );
    assert_eq!(
        a.service.relay_counters().blocks_refused_control_queue_full,
        1,
        "the refusal is counted by reason"
    );
    assert_eq!(a.service.relay_counters().blocks_refused_no_session, 0);

    a.shutdown_scope().await;
}

/// The carriage refusal reasons have stable, count-only keys.
#[test]
fn relay_queue_error_reason_keys_are_stable() {
    assert_eq!(Ssu2RelayQueueError::NoSession.reason(), "no_session");
    assert_eq!(
        Ssu2RelayQueueError::AmbiguousSession.reason(),
        "ambiguous_session"
    );
    assert_eq!(
        Ssu2RelayQueueError::SessionTerminated.reason(),
        "session_terminated"
    );
    assert_eq!(
        Ssu2RelayQueueError::ControlQueueFull.reason(),
        "control_queue_full"
    );
}
