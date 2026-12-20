//! The three-party peer test over real loopback UDP.
//!
//! Three runtime services, three bound sockets, three separate NetDB stores,
//! and three ThreePartyPeerTest drivers. Every byte of the exchange crosses a
//! real UDP socket through the real runtime session layer: Alice, Bob and
//! Charlie are three distinct routers, and the only thing the test supplies is
//! the pump the daemon tick performs.
//!
//! What it proves:
//!
//! * Alice starts a test, Bob relays, Charlie answers, and the exchange
//!   completes with Alice observing **her own bound endpoint** -- because the
//!   corroboration count is only reachable when Charlie reported the datagram
//!   source it actually saw and that source matched Alice bound socket. A
//!   disagreement would record the firewalled fact instead.
//! * The two facts are the two existing recorder classes, so the state is
//!   CandidateReachable at exactly two supporting classes: this lane does not
//!   invent a third class and does not relax the publication gate.
//! * Each helper signs exactly what the specification says it signs, with Bob
//!   forwarding the signature it received rather than producing one.
//!
//! Assertions are counts, states and endpoint equality only: no key, nonce,
//! hash, signature or payload is ever printed.

#![forbid(unsafe_code)]

use std::net::{SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use i2pr_crypto::{RouterIdentityBundle, X25519PrivateKey};
use i2pr_daemon::bootstrap::Bootstrap;
use i2pr_daemon::config::ReseedConfig;
use i2pr_daemon::netdb_participation::{
    NetDbDiscoverySpine, RoutingTableConfig, RoutingTableConsumer, RoutingTableDriver,
};
use i2pr_daemon::peer_test_three_party::ThreePartyPeerTest;
use i2pr_netdb::{
    LookupPolicy, RouterHash, RouterInfoStoreConfig, ValidatedRouterInfo, ValidationContext,
};
use i2pr_proto::{Date, Hash, Mapping, RouterAddress};
use i2pr_runtime::{
    CancellationToken, ChildFailurePolicy, ChildScope, IntroKey, PeerTestIngressKind,
    Ssu2DialTarget, Ssu2IdentityMaterial, Ssu2PublicKey, Ssu2RuntimeConfig, Ssu2RuntimeService,
    Ssu2SocketConfig, constants,
};
use i2pr_transport::{PeerId, ReachabilityState};
use rand_core::{OsRng, TryRngCore};

const DIAL_TIMEOUT: Duration = Duration::from_secs(10);
const WAIT_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(20);

fn wall_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(1_700_000_000)
}

fn wall_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis() as u64)
        .unwrap_or(1_700_000_000_000)
}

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

/// Reserves one loopback UDP port by binding and immediately releasing it.
///
/// The peer test needs the advertised endpoint to be the real bound endpoint:
/// Charlie sends Msgs 5 and 7 to the address Alice published, so a mismatch
/// would make the lane pass for the wrong reason. Binding a fixed reserved port
/// is how the runtime own live lanes make the advertised endpoint exact.
fn reserve_port() -> u16 {
    let socket = UdpSocket::bind("127.0.0.1:0").expect("reserve");
    let port = socket.local_addr().expect("reserved addr").port();
    drop(socket);
    port
}

/// One router identity and the material both its record and its service need.
struct RouterKeys {
    bundle: Arc<RouterIdentityBundle>,
    peer: PeerId,
    hash: Hash,
    static_bytes: [u8; 32],
    static_public: Ssu2PublicKey,
    static_public_bytes: [u8; 32],
    intro: IntroKey,
    intro_bytes: [u8; 32],
}

impl RouterKeys {
    fn new() -> Self {
        let bundle = Arc::new(RouterIdentityBundle::generate(&mut OsRng).expect("identity"));
        let hash = bundle.identity().hash().expect("hash");
        let static_key = X25519PrivateKey::generate(&mut OsRng).expect("static");
        let static_bytes = *static_key.secret_bytes();
        let static_public_bytes = static_key.public_bytes();
        let static_public = Ssu2PublicKey::new(static_public_bytes).expect("static public");
        let mut intro_bytes = [0_u8; 32];
        loop {
            OsRng.try_fill_bytes(&mut intro_bytes).expect("rng");
            if intro_bytes.iter().any(|byte| *byte != 0) {
                break;
            }
        }
        let intro = IntroKey::new(intro_bytes);
        Self {
            peer: PeerId::from_hash(hash),
            bundle,
            hash,
            static_bytes,
            static_public,
            static_public_bytes,
            intro,
            intro_bytes,
        }
    }

    /// The published SSU2 address, naming the real bound endpoint.
    fn direct_address(&self, bound: SocketAddr) -> RouterAddress {
        self.direct_address_with_caps(bound, Some("B"))
    }

    fn direct_address_with_caps(&self, bound: SocketAddr, caps: Option<&str>) -> RouterAddress {
        let mut entries = vec![
            ("host".to_string(), bound.ip().to_string()),
            ("port".to_string(), bound.port().to_string()),
            ("v".to_string(), "2".to_string()),
            ("s".to_string(), i2p_b64_encode(&self.static_public_bytes)),
            ("i".to_string(), i2p_b64_encode(&self.intro_bytes)),
        ];
        if let Some(caps) = caps {
            entries.push(("caps".to_string(), caps.to_string()));
        }
        let options = Mapping::from_entries(entries).expect("options");
        RouterAddress::new(
            10,
            Date::from_millis(9_999_999_999_999),
            "SSU2".to_string(),
            options,
        )
        .expect("address")
    }
}

/// Signs one router record and validates it the way the NetDB does on ingest.
fn validated_record(keys: &RouterKeys, address: RouterAddress) -> ValidatedRouterInfo {
    let info = keys
        .bundle
        .sign_router_info(
            Date::from_millis(wall_ms()),
            vec![address],
            Vec::new(),
            router_version_options(),
        )
        .expect("sign");
    ValidatedRouterInfo::from_router_info(
        info,
        None,
        ValidationContext::new(Date::from_millis(wall_ms())),
    )
    .expect("validate")
}

/// The stock peer-test version floor: a published 0.9.62 record.
fn router_version_options() -> Mapping {
    Mapping::from_entries(vec![("router.version".to_string(), "0.9.62".to_string())])
        .expect("options")
}

/// One running router: its service, its own NetDB, and its own driver.
struct Router {
    service: Ssu2RuntimeService,
    scope: ChildScope,
    token: CancellationToken,
    keys: RouterKeys,
    bootstrap: Arc<StdMutex<Bootstrap>>,
    driver: ThreePartyPeerTest,
}

impl Router {
    async fn start(keys: RouterKeys) -> Self {
        let bound: SocketAddr = format!("127.0.0.1:{}", reserve_port())
            .parse()
            .expect("bind addr");
        let router_info = keys
            .bundle
            .sign_router_info(
                Date::from_millis(wall_ms()),
                vec![keys.direct_address(bound)],
                Vec::new(),
                router_version_options(),
            )
            .expect("sign")
            .encode_to_vec(constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
            .expect("encode");
        let service = Ssu2RuntimeService::new(
            Ssu2RuntimeConfig {
                peer_test: true,
                ..Ssu2RuntimeConfig::default()
            },
            Ssu2IdentityMaterial {
                router_hash: keys.hash,
                static_secret_bytes: keys.static_bytes,
                intro_key: keys.intro,
                router_info,
            },
        )
        .expect("service");
        let token = CancellationToken::new();
        let scope = ChildScope::for_test(&token, ChildFailurePolicy::FailParent);
        let handle = service
            .start(
                &scope,
                Ssu2SocketConfig {
                    ipv4: Some(bound),
                    ipv6: None,
                },
            )
            .await
            .expect("bind");
        // The reserved port must have survived: every later send is addressed
        // by the published record, never by a remembered value.
        assert_eq!(
            handle.local_v4(),
            Some(bound),
            "the reserved loopback port is the bound port"
        );
        let bootstrap = Arc::new(StdMutex::new(Bootstrap::new(
            RouterInfoStoreConfig::default(),
            ReseedConfig {
                enabled: false,
                max_sources: 0,
                max_su3_bytes: 0,
                sources: Vec::new(),
            },
        )));
        Self {
            service,
            scope,
            token,
            keys,
            bootstrap,
            driver: ThreePartyPeerTest::new(true),
        }
    }

    fn bound(&self) -> SocketAddr {
        format!("127.0.0.1:{}", self.port()).parse().expect("bound")
    }

    fn port(&self) -> u16 {
        self.service
            .bound_peer_test_endpoint(i2pr_transport::AddressFamily::Ipv4)
            .expect("bound endpoint")
            .port()
    }

    fn sees(&self, peer: &Hash) -> bool {
        self.service
            .active_peer_hashes()
            .iter()
            .any(|hash| hash == peer)
    }

    async fn shutdown(self) {
        self.service.shutdown();
        let _ = self.scope.shutdown().await;
    }
}

/// Drains one router authenticated peer-test inbox into its driver, exactly as
/// the daemon group tick does. Returns the number of blocks taken.
fn pump(
    router: &mut Router,
    now_secs: u64,
    now_ms: u64,
    discovery: Option<&i2pr_daemon::netdb_participation::NetDbDiscoverySpine>,
) -> usize {
    let batch = router.service.take_inbound_peer_tests();
    let taken = batch.len();
    for ingress in batch {
        match ingress.ingress {
            PeerTestIngressKind::InSession { peer, .. } => router.driver.on_in_session_block(
                &router.keys.bundle,
                &router.service,
                Some(&router.bootstrap),
                discovery,
                *peer.hash().as_bytes(),
                ingress.source,
                &ingress.block,
                now_secs,
                now_ms,
            ),
            PeerTestIngressKind::OutOfSession => router.driver.on_out_of_session_block(
                &router.keys.bundle,
                &router.service,
                Some(&router.bootstrap),
                ingress.source,
                ingress.address,
                &ingress.block,
                now_secs,
            ),
        }
    }
    taken
}

async fn dial(from: &Router, to: &Router) {
    let target = Ssu2DialTarget::new(
        to.keys.peer,
        to.keys.hash,
        to.bound(),
        to.keys.static_public,
        to.keys.intro,
    )
    .expect("dial target");
    from.service
        .dial_ssu2(target, DIAL_TIMEOUT, &from.token)
        .await
        .expect("the peer dials");
}

async fn wait_until_linked(from: &Router, to: &Router) {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    while !(from.sees(&to.keys.hash) && to.sees(&from.keys.hash)) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the sessions never became live on both sides"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Builds one discovery spine for a mesh router.
///
/// The routing table is disabled here: this lane proves the driver's
/// deferral and completion, and the discovery spine's own selection and
/// validation are proved by the discovery lane. The spine still owns the
/// bounded requested queue the driver calls.
fn discovery_spine(keys: &RouterKeys) -> NetDbDiscoverySpine {
    let driver = RoutingTableDriver::new(
        RouterHash::from_bytes(*keys.hash.as_bytes()),
        Date::from_millis(wall_ms()),
        RoutingTableConfig::default(),
    );
    let table = Arc::new(RoutingTableConsumer::new(driver, false));
    NetDbDiscoverySpine::new(table, LookupPolicy::default())
}

#[tokio::test]
async fn three_routers_complete_one_exchange_over_udp() {
    let mut routers = [
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
    ];
    // Each router own NetDB holds the other two, exactly as the production
    // store does after validation. The record names the real bound endpoint.
    let records: Vec<ValidatedRouterInfo> = routers
        .iter()
        .map(|router| validated_record(&router.keys, router.keys.direct_address(router.bound())))
        .collect();
    for (index, router) in routers.iter_mut().enumerate() {
        for (other, record) in records.iter().enumerate() {
            if index == other {
                continue;
            }
            router
                .bootstrap
                .lock()
                .expect("bootstrap")
                .store_mut()
                .insert(record.clone());
        }
    }
    // Exactly one link per peer pair: the runtime refuses to stage an
    // in-session block on an ambiguous peer, so the mesh is a tree.
    dial(&routers[0], &routers[1]).await;
    dial(&routers[0], &routers[2]).await;
    dial(&routers[1], &routers[2]).await;
    wait_until_linked(&routers[0], &routers[1]).await;
    wait_until_linked(&routers[0], &routers[2]).await;
    wait_until_linked(&routers[1], &routers[2]).await;
    // Alice drives; Bob and Charlie answer. Only Alice is ticked, so the lane
    // observes exactly one exchange.
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    while routers[0].driver.counters().confirmed == 0 {
        if tokio::time::Instant::now() >= deadline {
            panic!(
                "the three-party exchange never confirmed: alice={:?} bob={:?} charlie={:?} peers={}/{}/{}",
                routers[0].driver.counters(),
                routers[1].driver.counters(),
                routers[2].driver.counters(),
                routers[0].service.active_peer_hashes().len(),
                routers[1].service.active_peer_hashes().len(),
                routers[2].service.active_peer_hashes().len(),
            );
        }
        let now_secs = wall_secs();
        let now_ms = wall_ms();
        routers[0].driver.drive(
            &routers[0].keys.bundle,
            &routers[0].service,
            Some(&routers[0].bootstrap),
            None,
            &routers[0].token,
            now_secs,
            now_ms,
        );
        let mut drained = 0;
        for router in routers.iter_mut() {
            drained += pump(router, now_secs, now_ms, None);
        }
        if drained == 0 {
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }
    assert_eq!(
        routers[0].driver.counters().started_as_alice,
        1,
        "Alice started exactly one attempt"
    );
    assert_eq!(
        routers[0].driver.counters().confirmed,
        1,
        "Alice recorded exactly one confirmation"
    );
    // The two helpers are chosen by the driver from the live sessions in hash
    // order, so which one is Bob and which is Charlie is not the array order.
    // The roles are pinned by what each one actually did.
    let relays: Vec<u64> = routers[1..]
        .iter()
        .map(|router| router.driver.counters().relays)
        .collect();
    let answers: Vec<u64> = routers[1..]
        .iter()
        .map(|router| router.driver.counters().answers)
        .collect();
    assert!(
        relays.iter().any(|count| *count >= 2),
        "one helper relayed both the request and the answer: {relays:?}"
    );
    assert_eq!(
        answers.iter().filter(|count| **count >= 1).count(),
        1,
        "exactly one helper answered: {answers:?}"
    );
    // The recording: two distinct classes, which is the corroboration floor.
    // Reaching it requires address agreement -- a disagreement records the
    // firewalled fact instead -- so this also proves Charlie reported the
    // datagram source it really saw.
    let snapshot = routers[0].service.reachability_evidence();
    assert_eq!(
        snapshot.corroboration, 2,
        "the round trip and the observation, and nothing else"
    );
    assert_eq!(
        snapshot.state,
        ReachabilityState::CandidateReachable,
        "two classes is the floor, not a relaxed gate"
    );
    // Neither router that only helped recorded a reachability of its own.
    // A helper is a helper because its own part of the exchange is
    // Inconclusive, which records nothing. A handshake Address block may
    // already have given it one class of its own, so the ceiling is one: the
    // exchange must never give a helper the second class that would let it
    // claim a reachability it did not measure.
    for router in &routers[1..] {
        assert!(
            router.service.reachability_evidence().corroboration < 2,
            "helping must not corroborate the helper's own reachability"
        );
    }
    // The direct same-family path resolves a dialable target and accepts its
    // out-of-session send, so none of the new refusals is counted.
    let counters = routers[0].driver.counters();
    assert_eq!(counters.refused_charlie_target, 0);
    assert_eq!(counters.refused_charlie_send, 0);
    assert_eq!(counters.refused_charlie_record, 0);
    assert_eq!(counters.refused_charlie_signature, 0);
    assert_eq!(counters.completed_charlie_lookups, 0);
    for router in routers {
        router.shutdown().await;
    }
}

/// Inserts every router's validated record into every other router's store.
fn populate_peer_records(routers: &mut [Router]) {
    let records: Vec<ValidatedRouterInfo> = routers
        .iter()
        .map(|router| validated_record(&router.keys, router.keys.direct_address(router.bound())))
        .collect();
    for (index, router) in routers.iter_mut().enumerate() {
        for (other, record) in records.iter().enumerate() {
            if index == other {
                continue;
            }
            router
                .bootstrap
                .lock()
                .expect("bootstrap")
                .store_mut()
                .insert(record.clone());
        }
    }
}

/// Alice has no session to Charlie; Bob relays and selects Charlie himself.
#[tokio::test]
async fn alice_without_a_session_to_charlie_completes_the_exchange() {
    let mut routers = [
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
    ];
    populate_peer_records(&mut routers);
    dial(&routers[0], &routers[1]).await;
    dial(&routers[1], &routers[2]).await;
    wait_until_linked(&routers[0], &routers[1]).await;
    wait_until_linked(&routers[1], &routers[2]).await;
    assert!(
        !routers[0].sees(&routers[2].keys.hash),
        "Alice holds no session to Charlie"
    );
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    while routers[0].driver.counters().confirmed == 0 {
        if tokio::time::Instant::now() >= deadline {
            panic!(
                "the chain exchange never confirmed: alice={:?} bob={:?} charlie={:?} peers={}/{}/{}",
                routers[0].driver.counters(),
                routers[1].driver.counters(),
                routers[2].driver.counters(),
                routers[0].service.active_peer_hashes().len(),
                routers[1].service.active_peer_hashes().len(),
                routers[2].service.active_peer_hashes().len(),
            );
        }
        let now_secs = wall_secs();
        let now_ms = wall_ms();
        routers[0].driver.drive(
            &routers[0].keys.bundle,
            &routers[0].service,
            Some(&routers[0].bootstrap),
            None,
            &routers[0].token,
            now_secs,
            now_ms,
        );
        let mut drained = 0;
        for router in routers.iter_mut() {
            drained += pump(router, now_secs, now_ms, None);
        }
        if drained == 0 {
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }
    assert_eq!(routers[0].driver.counters().confirmed, 1);
    assert_eq!(routers[1].driver.counters().relays, 2);
    assert!(
        routers[2].driver.counters().answers >= 2,
        "Charlie answered the request and sent the observation"
    );
    let published = *routers[0]
        .driver
        .counters_cell()
        .lock()
        .expect("counters cell");
    assert_eq!(published, routers[0].driver.counters());
    assert_eq!(published.confirmed, 1);
    for router in routers {
        router.shutdown().await;
    }
}

/// Bob chooses a Charlie that is not in Alice's own established helper set.
#[tokio::test]
async fn divergent_helper_chosen_by_bob_completes_the_exchange() {
    let mut routers = [
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
    ];
    populate_peer_records(&mut routers);
    // Diamond: Alice--{Bob, Decoy}, both helpers--Charlie, no Alice--Charlie.
    dial(&routers[0], &routers[1]).await;
    dial(&routers[0], &routers[2]).await;
    dial(&routers[1], &routers[3]).await;
    dial(&routers[2], &routers[3]).await;
    wait_until_linked(&routers[0], &routers[1]).await;
    wait_until_linked(&routers[0], &routers[2]).await;
    wait_until_linked(&routers[1], &routers[3]).await;
    wait_until_linked(&routers[2], &routers[3]).await;
    assert!(
        !routers[0].sees(&routers[3].keys.hash),
        "Alice holds no session to the Charlie Bob selects"
    );
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    while routers[0].driver.counters().confirmed == 0 {
        if tokio::time::Instant::now() >= deadline {
            panic!(
                "the divergent-helper exchange never confirmed: alice={:?} first={:?} second={:?} charlie={:?}",
                routers[0].driver.counters(),
                routers[1].driver.counters(),
                routers[2].driver.counters(),
                routers[3].driver.counters(),
            );
        }
        let now_secs = wall_secs();
        let now_ms = wall_ms();
        routers[0].driver.drive(
            &routers[0].keys.bundle,
            &routers[0].service,
            Some(&routers[0].bootstrap),
            None,
            &routers[0].token,
            now_secs,
            now_ms,
        );
        let mut drained = 0;
        for router in routers.iter_mut() {
            drained += pump(router, now_secs, now_ms, None);
        }
        if drained == 0 {
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }
    assert_eq!(routers[0].driver.counters().confirmed, 1);
    let relays: Vec<u64> = routers[1..3]
        .iter()
        .map(|router| router.driver.counters().relays)
        .collect();
    assert!(
        relays.iter().any(|count| *count >= 2),
        "one of Alice's two peers relayed both messages: {relays:?}"
    );
    assert!(
        routers[3].driver.counters().answers >= 2,
        "the Charlie Bob selected answered the request and sent the observation"
    );
    for router in routers {
        router.shutdown().await;
    }
}

/// Bob selects a Charlie Alice does not hold, and the driver defers Msg 4.
///
/// Alice has no session to Charlie and no validated Charlie record. The
/// driver requests the bounded RouterInfo lookup, and the exchange
/// completes only after a validated record is in Alice's store.
#[tokio::test]
async fn bob_selects_a_charlie_absent_from_alice_store_and_the_record_completes_the_exchange() {
    let mut routers = [
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
    ];
    let records: Vec<ValidatedRouterInfo> = routers
        .iter()
        .map(|router| validated_record(&router.keys, router.keys.direct_address(router.bound())))
        .collect();
    // Alice holds Bob only; Bob holds Alice and Charlie; Charlie holds
    // Alice, which it needs to observe her.
    routers[0]
        .bootstrap
        .lock()
        .expect("bootstrap")
        .store_mut()
        .insert(records[1].clone());
    routers[1]
        .bootstrap
        .lock()
        .expect("bootstrap")
        .store_mut()
        .insert(records[0].clone());
    routers[1]
        .bootstrap
        .lock()
        .expect("bootstrap")
        .store_mut()
        .insert(records[2].clone());
    routers[2]
        .bootstrap
        .lock()
        .expect("bootstrap")
        .store_mut()
        .insert(records[0].clone());
    let charlie_hash = routers[2].keys.hash;
    let charlie_key = RouterHash::from_bytes(*charlie_hash.as_bytes());
    assert!(
        !routers[0]
            .bootstrap
            .lock()
            .expect("bootstrap")
            .store()
            .contains(&charlie_key),
        "Alice must not hold Charlie's record before the exchange"
    );
    dial(&routers[0], &routers[1]).await;
    dial(&routers[1], &routers[2]).await;
    wait_until_linked(&routers[0], &routers[1]).await;
    wait_until_linked(&routers[1], &routers[2]).await;
    assert!(
        !routers[0].sees(&charlie_hash),
        "Alice holds no session to Charlie"
    );

    let spine = discovery_spine(&routers[0].keys);
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    while routers[0].driver.counters().deferred_charlie_lookups == 0 {
        if tokio::time::Instant::now() >= deadline {
            panic!(
                "the Msg 4 was never deferred: alice={:?} bob={:?} charlie={:?}",
                routers[0].driver.counters(),
                routers[1].driver.counters(),
                routers[2].driver.counters(),
            );
        }
        let now_secs = wall_secs();
        let now_ms = wall_ms();
        routers[0].driver.drive(
            &routers[0].keys.bundle,
            &routers[0].service,
            Some(&routers[0].bootstrap),
            Some(&spine),
            &routers[0].token,
            now_secs,
            now_ms,
        );
        let mut drained = 0;
        for (index, router) in routers.iter_mut().enumerate() {
            let discovery = (index == 0).then_some(&spine);
            drained += pump(router, now_secs, now_ms, discovery);
        }
        if drained == 0 {
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }
    let deferred = routers[0].driver.counters();
    assert_eq!(deferred.deferred_charlie_lookups, 1);
    assert_eq!(
        deferred.refused_charlie_record, 0,
        "a deferral is not counted as a premature refusal"
    );
    assert_eq!(deferred.completed_charlie_lookups, 0);
    assert_eq!(deferred.confirmed, 0);
    assert!(
        spine.requested_resolutions().contains(&charlie_key),
        "the driver must request the bounded Charlie lookup"
    );
    assert!(
        !routers[0]
            .bootstrap
            .lock()
            .expect("bootstrap")
            .store()
            .contains(&charlie_key),
        "the record has not arrived yet"
    );

    // The validated record arrives; the driver completes on its tick.
    routers[0]
        .bootstrap
        .lock()
        .expect("bootstrap")
        .store_mut()
        .insert(records[2].clone());
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    while routers[0].driver.counters().confirmed == 0 {
        if tokio::time::Instant::now() >= deadline {
            panic!(
                "the deferred exchange never confirmed: alice={:?} bob={:?} charlie={:?}",
                routers[0].driver.counters(),
                routers[1].driver.counters(),
                routers[2].driver.counters(),
            );
        }
        let now_secs = wall_secs();
        let now_ms = wall_ms();
        routers[0].driver.drive(
            &routers[0].keys.bundle,
            &routers[0].service,
            Some(&routers[0].bootstrap),
            Some(&spine),
            &routers[0].token,
            now_secs,
            now_ms,
        );
        let mut drained = 0;
        for (index, router) in routers.iter_mut().enumerate() {
            let discovery = (index == 0).then_some(&spine);
            drained += pump(router, now_secs, now_ms, discovery);
        }
        if drained == 0 {
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }
    let completed = routers[0].driver.counters();
    assert_eq!(completed.completed_charlie_lookups, 1);
    assert_eq!(completed.confirmed, 1);
    assert_eq!(completed.refused_charlie_lookup_timeout, 0);
    assert!(
        routers[1].driver.counters().relays >= 2,
        "Bob relayed both the request and the answer"
    );
    assert!(
        routers[2].driver.counters().answers >= 2,
        "Charlie answered the request and sent the observation"
    );
    for router in routers {
        router.shutdown().await;
    }
}

/// Bob skips an ineligible helper, counts it and selects the next one.
#[tokio::test]
async fn ineligible_helper_is_skipped_and_counted_for_the_next_helper() {
    let mut routers = [
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
        Router::start(RouterKeys::new()).await,
    ];
    populate_peer_records(&mut routers);
    // Alice links only to Bob; Bob links to both helper candidates.
    dial(&routers[0], &routers[1]).await;
    dial(&routers[1], &routers[2]).await;
    dial(&routers[1], &routers[3]).await;
    wait_until_linked(&routers[0], &routers[1]).await;
    wait_until_linked(&routers[1], &routers[2]).await;
    wait_until_linked(&routers[1], &routers[3]).await;
    let invalid = if *routers[2].keys.hash.as_bytes() < *routers[3].keys.hash.as_bytes() {
        2
    } else {
        3
    };
    let valid = if invalid == 2 { 3 } else { 2 };
    // Bob holds a validated record for the first candidate, but without B
    // the stock helper predicate must skip it and count the refusal.
    let without_b = validated_record(
        &routers[invalid].keys,
        routers[invalid]
            .keys
            .direct_address_with_caps(routers[invalid].bound(), None),
    );
    routers[1]
        .bootstrap
        .lock()
        .expect("bootstrap")
        .store_mut()
        .insert(without_b);
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    while routers[0].driver.counters().confirmed == 0 {
        if tokio::time::Instant::now() >= deadline {
            panic!(
                "the eligible helper was not selected: alice={:?} bob={:?} invalid={:?} valid={:?}",
                routers[0].driver.counters(),
                routers[1].driver.counters(),
                routers[invalid].driver.counters(),
                routers[valid].driver.counters(),
            );
        }
        let now_secs = wall_secs();
        let now_ms = wall_ms();
        routers[0].driver.drive(
            &routers[0].keys.bundle,
            &routers[0].service,
            Some(&routers[0].bootstrap),
            None,
            &routers[0].token,
            now_secs,
            now_ms,
        );
        let mut drained = 0;
        for router in routers.iter_mut() {
            drained += pump(router, now_secs, now_ms, None);
        }
        if drained == 0 {
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }
    assert_eq!(routers[0].driver.counters().confirmed, 1);
    assert!(
        routers[1].driver.counters().refused_helper_ineligible >= 1,
        "Bob counted the helper without B as ineligible"
    );
    assert_eq!(routers[1].driver.counters().relays, 2);
    assert_eq!(
        routers[invalid].driver.counters().answers,
        0,
        "the ineligible helper was never selected"
    );
    assert!(
        routers[valid].driver.counters().answers >= 2,
        "the later eligible helper answered the request and sent the observation"
    );
    for router in routers {
        router.shutdown().await;
    }
}
