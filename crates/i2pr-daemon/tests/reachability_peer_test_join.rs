//! Plan 559's lane — a non-loopback bind can corroborate reachability from a
//! peer test, attributed and counted once.
//!
//! Plan 547 moved the router's own peer test beside the SSU2 service and Plan
//! 550 joined its completed round trip to the runtime's reachability recorder.
//! Plan 559's registration prose predates both, so the wiring it asked for is
//! already in the tree. What was never executed is the **join's** own lane:
//! the existing lanes drive `PeerTestOwner` and call the recorder by hand, and
//! the existing guards pin source shapes. Neither proves that the production
//! `PeerTestRuntime` — the owner the daemon actually builds — converts one
//! matched echo into exactly one corroboration class, refuses an echo it
//! cannot attribute, and never counts a second test as a second class.
//!
//! This lane drives that production owner over a real loopback pair:
//!
//! 1. the owner is built from `ssu2.peer_test` alone, on a configuration in
//!    which every input to `service_tunnels_active` is false;
//! 2. an absent key builds no owner;
//! 3. one completed, attributed verdict adds **exactly** class 3
//!    (`peer-test-result`) to the snapshot, and the snapshot's
//!    `corroboration` is that class set's count rather than a second
//!    computation;
//! 4. an echo the owner cannot attribute is not a verdict: no class, no
//!    counted completion;
//! 5. a verdict whose link is no longer a live session is refused by the
//!    runtime, and the evidence already recorded is unchanged;
//! 6. two completed tests leave the class set exactly where one left it,
//!    because Plan 552's dedupe key is the class set;
//! 7. the default posture — no `ssu2.peer_test` — builds no owner and the
//!    pre-existing three classes still reach `Reachable`.
//!
//! The lane asserts counts, sets and states only: no key, hash, signature,
//! endpoint or payload is printed.
#![forbid(unsafe_code)]

use std::time::Duration;

use i2pr_crypto::{RouterIdentityBundle, X25519PrivateKey};
use i2pr_daemon::config::Config;
use i2pr_daemon::peer_test::{PeerTestInbound, PeerTestOwner};
use i2pr_daemon::peer_test_runtime::{PEER_TEST_INTERVAL_MS, PeerTestRuntime};
use i2pr_daemon::router_i2np::{
    RouterDeliveryOutcome, RouterDeliveryRequest, Ssu2DaemonHandle, Ssu2DaemonService,
    decode_authenticated_router_i2np,
};
use i2pr_proto::{Date, Hash, Mapping, RouterAddress};
use i2pr_runtime::{
    CancellationReason, CancellationToken, ChildFailurePolicy, ChildScope, Ssu2IdentityMaterial,
    Ssu2PeerTestEvidenceError, Ssu2RuntimeConfig, Ssu2RuntimeService, Ssu2SocketConfig,
};
use i2pr_transport::{
    AddressFamily, ConfirmedPeerTest, DEFAULT_OBSERVATION_TTL, LinkId, MIN_CONTRADICTION_FLOOR,
    ReachabilityClassMask, ReachabilityPolicy, ReachabilitySignal, ReachabilityState,
    ReachabilityTracker,
};
use rand_core::{OsRng, TryRngCore};

const DIAL_TIMEOUT: Duration = Duration::from_secs(20);
const WAIT_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(250);
const DELIVERY_TIMEOUT: Duration = Duration::from_secs(10);

/// The peer test switched on, with **no** service tunnel, SAM listener or
/// I2PControl listener: every input to the composition's service-tunnel gate
/// is false.
const PEER_TEST_ON_NO_SERVICE_TUNNELS: &str = "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\npeer_test = true\n";

/// The same configuration with the peer-test key absent.
const PEER_TEST_ABSENT: &str =
    "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\n";

/// The corroboration class a completed peer test contributes.
///
/// Plan 552's mask names it; the transport's own `corroboration_class` maps
/// `PeerTestResult` to 3, and the guard pins that mapping.
const PEER_TEST_CLASS: u8 = 3;

fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_millis().min(u128::from(u64::MAX)) as u64)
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
        for _ in 0..(4 - digits) {
            output.push('=');
        }
    }
    output
}

/// One router's own keys and its signed record.
struct LocalKeys {
    hash: Hash,
    static_bytes: [u8; 32],
    static_public: i2pr_runtime::Ssu2PublicKey,
    intro: i2pr_runtime::IntroKey,
    router_info: Vec<u8>,
}

fn make_local_keys(port_placeholder: u16) -> LocalKeys {
    let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
    let hash = bundle.identity().hash().expect("hash");
    let static_secret = X25519PrivateKey::generate(&mut OsRng).expect("static");
    let static_bytes = *static_secret.secret_bytes();
    let static_public =
        i2pr_runtime::Ssu2PublicKey::new(static_secret.public_bytes()).expect("static public");
    let mut intro_bytes = [0_u8; 32];
    loop {
        OsRng.try_fill_bytes(&mut intro_bytes).expect("rng");
        if intro_bytes.iter().any(|byte| *byte != 0) {
            break;
        }
    }
    let intro = i2pr_runtime::IntroKey::new(intro_bytes);
    let options = Mapping::from_entries(vec![
        ("host".to_string(), "127.0.0.1".to_string()),
        ("port".to_string(), port_placeholder.to_string()),
        ("v".to_string(), "2".to_string()),
        (
            "s".to_string(),
            i2p_b64_encode(&static_secret.public_bytes()),
        ),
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
    let info = bundle
        .sign_router_info(
            Date::from_millis(wall_ms()),
            vec![address],
            Vec::new(),
            Mapping::empty(),
        )
        .expect("sign");
    let router_info = info
        .encode_to_vec(i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .expect("encode");
    LocalKeys {
        hash,
        static_bytes,
        static_public,
        intro,
        router_info,
    }
}

fn daemon_ssu2_config(text: &str) -> i2pr_daemon::config::Ssu2Config {
    Config::parse(text).expect("strict profile").ssu2
}

/// One daemon-owned SSU2 service: the router's own transport, in the ordinary
/// composition, with the daemon's existing opt-in already mapped.
struct Fixture {
    handle: Ssu2DaemonHandle,
    scope: ChildScope,
    token: CancellationToken,
    keys: LocalKeys,
}

impl Fixture {
    async fn start(config: &i2pr_daemon::config::Ssu2Config, keys: LocalKeys) -> Self {
        let service = Ssu2DaemonService::new(
            config,
            Ssu2IdentityMaterial {
                router_hash: keys.hash,
                static_secret_bytes: keys.static_bytes,
                intro_key: keys.intro,
                router_info: keys.router_info.clone(),
            },
        )
        .expect("daemon-owned service");
        let token = CancellationToken::new();
        let scope = ChildScope::for_test(&token, ChildFailurePolicy::FailParent);
        let handle = service
            .start(
                &scope,
                &i2pr_daemon::config::Ssu2Config {
                    port: 0,
                    ..config.clone()
                },
            )
            .await
            .expect("daemon bind");
        Self {
            handle,
            scope,
            token,
            keys,
        }
    }

    fn peer(&self) -> i2pr_transport::PeerId {
        i2pr_transport::PeerId::from_hash(self.keys.hash)
    }

    async fn shutdown(self) {
        self.handle.shutdown();
        self.scope.shutdown().await;
        self.token.cancel(CancellationReason::TestHarnessTeardown);
    }
}

/// Starts two daemon-owned services and establishes a session between them.
async fn start_pair() -> (Fixture, Fixture) {
    let config = daemon_ssu2_config(PEER_TEST_ON_NO_SERVICE_TUNNELS);
    let a = Fixture::start(&config, make_local_keys(44_401)).await;
    let b = Fixture::start(&config, make_local_keys(44_402)).await;
    let target = i2pr_runtime::Ssu2DialTarget::new(
        b.peer(),
        b.keys.hash,
        b.handle.local_v4().expect("bound v4"),
        b.keys.static_public,
        b.keys.intro,
    )
    .expect("dial target");
    a.handle
        .service()
        .dial_ssu2(target, DIAL_TIMEOUT, &CancellationToken::new())
        .await
        .expect("dial establishes");
    wait_for_active(&a.handle, 1).await;
    wait_for_active(&b.handle, 1).await;
    (a, b)
}

async fn wait_for_active(handle: &Ssu2DaemonHandle, expected: usize) {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        if handle.snapshot().active_sessions == expected {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "active sessions did not reach {expected}"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Receives one inbound message, or fails the lane.
async fn next_inbound(handle: &mut Ssu2DaemonHandle) -> i2pr_runtime::Ssu2InboundI2np {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        if let Some(inbound) = handle.next_inbound().await {
            return inbound;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no inbound message arrived"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Delivers one encoded message to a peer over an established session.
fn deliver(
    handle: &Ssu2DaemonHandle,
    peer: i2pr_transport::PeerId,
    bytes: Vec<u8>,
) -> RouterDeliveryOutcome {
    let request = RouterDeliveryRequest::new(peer, bytes, DELIVERY_TIMEOUT).expect("request");
    handle
        .delivery()
        .deliver(request, &CancellationToken::new())
}

/// The answering half of one peer test: B receives A's probe and returns the
/// answer that repeats the probed identifier and timestamp unchanged.
async fn answer_one_probe(b: &mut Fixture, a_peer: i2pr_transport::PeerId, message_id: u32) {
    let inbound = next_inbound(&mut b.handle).await;
    let decoded = decode_authenticated_router_i2np(&inbound, wall_ms()).expect("decode");
    let mut owner = PeerTestOwner::new(true);
    let answer = match owner.handle_inbound(
        &decoded.outcome(),
        message_id,
        wall_ms() + 60_000,
        wall_ms(),
    ) {
        PeerTestInbound::Answer(answer) => answer,
        other => panic!("expected an answer, got {other:?}"),
    };
    assert_eq!(
        deliver(&b.handle, a_peer, answer.bytes),
        RouterDeliveryOutcome::Accepted
    );
}

// ------------------------------------------------------------ construction

#[test]
fn the_owner_is_built_from_the_peer_test_key_alone() {
    let config = Config::parse(PEER_TEST_ON_NO_SERVICE_TUNNELS).expect("strict profile");

    // The premise: every input to the composition's service-tunnel gate is
    // false, so the owner cannot be reaching this router through it.
    assert!(config.ssu2.peer_test, "the operator's key is set");
    assert!(
        !config.service_tunnels.enabled,
        "the service-tunnel subsystem is disabled"
    );
    assert!(
        !config.i2pcontrol.enabled,
        "I2PControl is disabled, so it cannot start the destination-group product"
    );
    assert!(!config.sam.enabled, "SAM is disabled");
    assert!(
        config
            .service_tunnels
            .tunnels
            .tunnels
            .iter()
            .all(|tunnel| !tunnel.enabled),
        "no startup service tunnel is enabled"
    );

    // Plan 547's construction is `enabled.then(|| PeerTestOwner::new(true))`;
    // the guard pins that the daemon passes this exact key and no other gate.
    let runtime = PeerTestRuntime::new(config.ssu2.peer_test);
    assert!(
        runtime.enabled(),
        "the owner exists whenever the operator asked for a peer test"
    );
}

#[test]
fn the_owner_is_absent_when_the_key_is_absent() {
    let config = Config::parse(PEER_TEST_ABSENT).expect("strict profile");
    assert!(!config.ssu2.peer_test, "the key is off by default");
    let runtime = PeerTestRuntime::new(config.ssu2.peer_test);
    assert!(
        !runtime.enabled(),
        "a router that did not ask for evidence owns no peer test"
    );
}

// ------------------------------------------------------------ the join

#[tokio::test]
async fn a_completed_attributed_verdict_produces_exactly_one_class() {
    let (mut a, mut b) = start_pair().await;
    let mut runtime = PeerTestRuntime::new(true);
    assert!(runtime.enabled());

    let before = a.handle.service().reachability_evidence();
    assert!(
        !before.supporting_classes.contains(PEER_TEST_CLASS),
        "no peer-test class exists before the verdict"
    );

    // A's production owner selects the peer it holds a session with and sends
    // the probe over the router's own delivery seam.
    let started = wall_ms();
    runtime.drive(&a.handle, &a.token, started);
    answer_one_probe(&mut b, a.peer(), 1).await;

    let echo = next_inbound(&mut a.handle).await;
    let decoded = decode_authenticated_router_i2np(&echo, wall_ms()).expect("decode");
    let outcome = decoded.outcome();

    // The join: the runtime's own inbound path hands the matched round trip to
    // `note_confirmed_peer_test`. The lane never calls the recorder itself.
    runtime.accept_inbound(&outcome, &a.handle, &a.token, wall_ms());

    let after = a.handle.service().reachability_evidence();
    assert!(
        after.supporting_classes.contains(PEER_TEST_CLASS),
        "the completed verdict is filed as the peer-test class"
    );
    let delta = after.supporting_classes.bits() ^ before.supporting_classes.bits();
    assert_eq!(
        delta,
        1 << PEER_TEST_CLASS,
        "one verdict adds exactly one class, never a second"
    );
    assert_eq!(
        after.supporting_classes.count(),
        before.supporting_classes.count() + 1,
        "one verdict raises the class set by exactly one"
    );
    assert_eq!(
        after.corroboration,
        after.supporting_classes.count(),
        "Plan 552: corroboration is the mask's count, not a second computation"
    );
    assert_eq!(
        a.handle.service().confirmed_peer_test_count(),
        1,
        "the runtime recorded the round trip once"
    );
    assert_eq!(
        after.state,
        ReachabilityState::Reachable,
        "the bind, the handshake observation and the verdict are the floor plus one"
    );
    assert_eq!(after.family, AddressFamily::Ipv4);

    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn an_echo_the_owner_cannot_attribute_is_not_a_verdict() {
    let (mut a, mut b) = start_pair().await;
    let mut runtime = PeerTestRuntime::new(true);

    let started = wall_ms();
    runtime.drive(&a.handle, &a.token, started);
    answer_one_probe(&mut b, a.peer(), 1).await;

    let echo = next_inbound(&mut a.handle).await;
    let decoded = decode_authenticated_router_i2np(&echo, wall_ms()).expect("decode");
    let outcome = decoded.outcome();

    runtime.accept_inbound(&outcome, &a.handle, &a.token, wall_ms());
    let recorded = a.handle.service().reachability_evidence();
    assert_eq!(a.handle.service().confirmed_peer_test_count(), 1);

    // The same echo is delivered again. No probe is outstanding, so the
    // owner cannot attribute it to a test this router started: it must not
    // mint a second verdict, and it must not add a class.
    runtime.accept_inbound(&outcome, &a.handle, &a.token, wall_ms());

    assert_eq!(
        a.handle.service().confirmed_peer_test_count(),
        1,
        "an echo with no outstanding probe is not a confirmed round trip"
    );
    assert_eq!(
        runtime
            .counters_cell()
            .lock()
            .expect("counters")
            .probes_completed,
        1,
        "the owner counted exactly one completion"
    );
    let after = a.handle.service().reachability_evidence();
    assert_eq!(
        after.supporting_classes, recorded.supporting_classes,
        "an unattributed echo changes no class"
    );
    assert_eq!(after.state, recorded.state);

    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn a_verdict_with_no_attributed_session_is_refused() {
    // A bound runtime that holds no session at all. The verdict names a link
    // and carries a sealed proof, but there is no session to derive the
    // address family from, so the evidence is unattributable.
    let keys = make_local_keys(44_403);
    let service = Ssu2RuntimeService::new(
        Ssu2RuntimeConfig::default(),
        Ssu2IdentityMaterial {
            router_hash: keys.hash,
            static_secret_bytes: keys.static_bytes,
            intro_key: keys.intro,
            router_info: keys.router_info,
        },
    )
    .expect("runtime service");
    let token: &'static CancellationToken = Box::leak(Box::new(CancellationToken::new()));
    let scope = ChildScope::for_test(token, ChildFailurePolicy::FailParent);
    service
        .start(
            &scope,
            Ssu2SocketConfig {
                ipv4: Some("127.0.0.1:0".parse().expect("bind")),
                ipv6: None,
            },
        )
        .await
        .expect("bind");

    let before = service.reachability_evidence();
    assert_eq!(
        before.state,
        ReachabilityState::Unknown,
        "the runtime holds no evidence before the verdict"
    );

    let refused = service.note_confirmed_peer_test(
        LinkId::new(7).expect("link id"),
        ConfirmedPeerTest::attest_matched_round_trip(3),
    );
    assert_eq!(
        refused,
        Err(Ssu2PeerTestEvidenceError::NoSession),
        "a verdict with no live session is refused rather than guessed"
    );

    let after = service.reachability_evidence();
    assert_eq!(
        after.supporting_classes, before.supporting_classes,
        "a refused verdict records no class"
    );
    assert!(after.supporting_classes.is_empty());
    assert_eq!(service.confirmed_peer_test_count(), 0);
}

#[tokio::test]
async fn two_verdicts_never_produce_more_classes_than_the_vocabulary() {
    let (mut a, mut b) = start_pair().await;
    let mut runtime = PeerTestRuntime::new(true);
    let before = a.handle.service().reachability_evidence();

    // First test.
    let first = wall_ms();
    runtime.drive(&a.handle, &a.token, first);
    answer_one_probe(&mut b, a.peer(), 1).await;
    let echo = next_inbound(&mut a.handle).await;
    let decoded = decode_authenticated_router_i2np(&echo, wall_ms()).expect("decode");
    runtime.accept_inbound(&decoded.outcome(), &a.handle, &a.token, wall_ms());
    let after_first = a.handle.service().reachability_evidence();

    // Second test. The cadence is caller-supplied, so the lane advances it
    // without a wall-clock wait.
    let second = first + PEER_TEST_INTERVAL_MS + 1;
    runtime.drive(&a.handle, &a.token, second);
    answer_one_probe(&mut b, a.peer(), 2).await;
    let echo = next_inbound(&mut a.handle).await;
    let decoded = decode_authenticated_router_i2np(&echo, wall_ms()).expect("decode");
    runtime.accept_inbound(&decoded.outcome(), &a.handle, &a.token, wall_ms());
    let after_second = a.handle.service().reachability_evidence();

    assert_eq!(
        after_first.supporting_classes, after_second.supporting_classes,
        "Plan 552's dedupe key is the class set: one test and two name the same classes"
    );
    assert_eq!(
        after_second.supporting_classes.count(),
        before.supporting_classes.count() + 1,
        "two tests contribute the same single class one test does"
    );
    assert!(
        after_second.supporting_classes.count() <= usize::from(ReachabilityClassMask::CLASS_COUNT),
        "no number of tests can exceed the model's five classes"
    );
    assert_eq!(a.handle.service().confirmed_peer_test_count(), 2);

    a.shutdown().await;
    b.shutdown().await;
}

// ------------------------------------------------------------ default posture

#[test]
fn the_default_posture_builds_no_owner_and_still_reaches_reachable() {
    // The opt-in is off by default at both surfaces.
    assert!(!Ssu2RuntimeConfig::default().peer_test);
    assert!(!PeerTestRuntime::new(false).enabled());

    // Today's route has three classes that do not need a peer test: the
    // operator's configured bind, a peer's authenticated observation and a
    // validated path. Plan 559 adds a producer for a fourth class; it does
    // not remove or renumber any of them.
    let policy = ReachabilityPolicy::new(2, MIN_CONTRADICTION_FLOOR, DEFAULT_OBSERVATION_TTL, true);
    let mut tracker = ReachabilityTracker::new(policy).expect("tracker");
    let now = Duration::from_secs(1_000);
    tracker.record(
        ReachabilitySignal::LocalConfiguredBind {
            family: AddressFamily::Ipv4,
        },
        now,
    );
    tracker.record(
        ReachabilitySignal::AuthenticatedPeerObservedExternalAddress {
            family: AddressFamily::Ipv4,
        },
        now,
    );
    assert_eq!(
        tracker.state(),
        ReachabilityState::CandidateReachable,
        "the first two classes are exactly the floor"
    );
    tracker.record(
        ReachabilitySignal::ValidatedPath {
            family: AddressFamily::Ipv4,
        },
        now,
    );
    assert_eq!(
        tracker.state(),
        ReachabilityState::Reachable,
        "the default posture reaches Reachable through the existing third class"
    );
    let snapshot = tracker.snapshot(now);
    assert_eq!(snapshot.supporting_classes.bits(), 0b0000_0111);
    assert_eq!(snapshot.corroboration, 3);
    assert!(
        !snapshot.supporting_classes.contains(PEER_TEST_CLASS),
        "the default posture needs no peer-test class"
    );
}

#[test]
fn the_missing_peer_test_class_is_named_by_the_mask() {
    // A verdict is evidence for one class, and Plan 552's mask names it. The
    // guard pins the transport mapping; the lane states the expectation.
    let mask = ReachabilityClassMask::from_bits(1 << PEER_TEST_CLASS);
    assert!(mask.contains(PEER_TEST_CLASS));
    assert_eq!(mask.count(), 1);
    assert_eq!(
        ReachabilityClassMask::class_label(PEER_TEST_CLASS),
        Some("peer-test-result")
    );
    // A sealed proof cannot be minted from a claim; the only constructor
    // takes a measurement.
    let proof = ConfirmedPeerTest::attest_matched_round_trip(7);
    assert_eq!(proof.elapsed_ms(), 7);
}
