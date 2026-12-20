//! The production three-party peer test records two facts.
//!
//! The lane drives the runtime production peer-test API as **Alice** and
//! asserts what one completed exchange leaves behind:
//!
//! - Msg 4 alone records nothing: it is not evidence;
//! - Msgs 4, 5 and 7 together confirm, and the corroboration count that
//!   results can only be two when **both** recorders ran -- the round trip
//!   (class 3) and the helper report of the observed address (class 1);
//! - a contradicting observation is the router own firewalled fact and never
//!   confirms;
//! - the operator gate refuses every production call when it is off.
//!
//! The datagrams are hand-cranked rather than sent, because the property under
//! test is the recording, not the socket. Carriage and the driver are the
//! sibling lane ssu2_three_party_peer_test_mesh.rs; this lane proves that the
//! recording feeds the reachability owner the rest of the router reads.

use std::time::Duration;

use i2pr_crypto::{RouterIdentityBundle, SigningPrivateKey, X25519PrivateKey};
use i2pr_proto::{Date, Hash, Mapping, RouterAddress};
use i2pr_runtime::{
    CancellationToken, ChildFailurePolicy, ChildScope, IntroKey, PeerTestBlock, PeerTestOutcome,
    PeerTestRole, ProductionPeerTestError, Ssu2Endpoint, Ssu2IdentityMaterial, Ssu2RuntimeConfig,
    Ssu2RuntimeService, Ssu2SocketConfig, constants as ssu2_constants, peer_test_preimage,
};
use i2pr_transport::{AddressFamily, ReachabilityState};
use rand_core::OsRng;

const BOB_HASH: [u8; 32] = [0x0B; 32];
const CHARLIE_HASH: [u8; 32] = [0xC4; 32];
const NOW_SECS: u64 = 1_700_000_000;

fn charlie_key() -> SigningPrivateKey {
    SigningPrivateKey::from_bytes([0x33; 32])
}

fn endpoint(last: u8, port: u16) -> Ssu2Endpoint {
    Ssu2Endpoint::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(127, 0, 0, last)),
        port,
    )
    .expect("endpoint")
}

/// The I2P base64 alphabet, padded, exactly as the address codec reads it.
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

/// One test router identity, with the material the service needs.
struct Keys {
    hash: Hash,
    hash_bytes: [u8; 32],
    static_bytes: [u8; 32],
    intro_bytes: [u8; 32],
    router_info: Vec<u8>,
}

fn keys() -> Keys {
    let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
    let hash = bundle.identity().hash().expect("hash");
    let hash_bytes = *hash.as_bytes();
    let static_key = X25519PrivateKey::generate(&mut OsRng).expect("static");
    let static_bytes = *static_key.secret_bytes();
    let intro_bytes = [0x6B_u8; 32];
    let options = Mapping::from_entries(vec![
        ("host".to_string(), "127.0.0.1".to_string()),
        ("port".to_string(), "43001".to_string()),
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
    let info = bundle
        .sign_router_info(
            Date::from_millis(NOW_SECS.saturating_mul(1000)),
            vec![address],
            Vec::new(),
            Mapping::empty(),
        )
        .expect("sign");
    let router_info = info
        .encode_to_vec(ssu2_constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .expect("encode");
    Keys {
        hash,
        hash_bytes,
        static_bytes,
        intro_bytes,
        router_info,
    }
}

/// Builds a service bound to a real loopback socket, so the endpoint under
/// test is a socket this router actually holds.
async fn start(keys: &Keys, peer_test: bool) -> (Ssu2RuntimeService, ChildScope) {
    start_with_config(
        keys,
        Ssu2RuntimeConfig {
            peer_test,
            ..Ssu2RuntimeConfig::default()
        },
    )
    .await
}

async fn start_with_config(
    keys: &Keys,
    config: Ssu2RuntimeConfig,
) -> (Ssu2RuntimeService, ChildScope) {
    let service = Ssu2RuntimeService::new(
        config,
        Ssu2IdentityMaterial {
            router_hash: keys.hash,
            static_secret_bytes: keys.static_bytes,
            intro_key: IntroKey::new(keys.intro_bytes),
            router_info: keys.router_info.clone(),
        },
    )
    .expect("service");
    let token: &'static CancellationToken = Box::leak(Box::new(CancellationToken::new()));
    let scope = ChildScope::for_test(token, ChildFailurePolicy::FailParent);
    let _handle = service
        .start(
            &scope,
            Ssu2SocketConfig {
                ipv4: Some("127.0.0.1:0".parse().expect("loopback")),
                ipv6: None,
            },
        )
        .await
        .expect("bind");
    (service, scope)
}

/// Signs one peer-test preimage the way Charlie signs it: the ahash shape for
/// Msgs 3, 4, 5 and 7, and the no-ahash shape for Msgs 1 and 6. The preimage
/// excludes the message number, so it is the shape that must agree.
fn signed(
    message: u8,
    nonce: u32,
    observed: Ssu2Endpoint,
    bob: &[u8; 32],
    alice: Option<&[u8; 32]>,
) -> Vec<u8> {
    let preimage = peer_test_preimage(
        message,
        bob,
        alice,
        ssu2_constants::SSU2_VERSION,
        nonce,
        NOW_SECS as u32,
        observed,
    );
    charlie_key()
        .sign(&preimage)
        .expect("sign")
        .as_bytes()
        .to_vec()
}

fn block(message: u8, nonce: u32, observed: Ssu2Endpoint, signature: Vec<u8>) -> PeerTestBlock {
    let router_hash = if message == 4 {
        Some(CHARLIE_HASH)
    } else {
        None
    };
    PeerTestBlock::new(
        message,
        0,
        router_hash,
        ssu2_constants::SSU2_VERSION,
        nonce,
        NOW_SECS as u32,
        observed,
        signature,
    )
    .expect("block")
}

/// Records an accepted Msg 6 send without a receiver, so the stock
/// Msg 6-before-Msg 7 gate can correlate.
fn send_msg6(service: &Ssu2RuntimeService, keys: &Keys, nonce: u32, observed: Ssu2Endpoint) {
    let block6 = PeerTestBlock::new(
        6,
        0,
        None,
        ssu2_constants::SSU2_VERSION,
        nonce,
        NOW_SECS as u32,
        observed,
        Vec::new(),
    )
    .expect("msg6");
    service
        .send_peer_test_out_of_session(
            "127.0.0.1:41000".parse().expect("target"),
            &IntroKey::new(keys.intro_bytes),
            block6,
        )
        .expect("send msg6");
}

/// Starts an Alice test over the fixture and returns the nonce.
fn start_alice(service: &Ssu2RuntimeService, keys: &Keys, nonce: u32) -> Ssu2Endpoint {
    let alice_endpoint = service
        .bound_peer_test_endpoint(AddressFamily::Ipv4)
        .expect("bound endpoint");
    service
        .start_peer_test(
            nonce,
            PeerTestRole::Alice,
            keys.hash_bytes,
            BOB_HASH,
            None,
            alice_endpoint,
        )
        .expect("start");
    alice_endpoint
}

fn ingest(
    service: &Ssu2RuntimeService,
    keys: &Keys,
    block: &PeerTestBlock,
    sender: &[u8; 32],
    source: Ssu2Endpoint,
) -> Option<PeerTestOutcome> {
    service
        .ingest_peer_test_block(
            block,
            sender,
            source,
            &BOB_HASH,
            Some(&keys.hash_bytes),
            &charlie_key().public_key().expect("charlie public"),
            block.signature(),
            None,
            NOW_SECS,
        )
        .expect("ingest")
}

#[tokio::test(start_paused = true)]
async fn one_exchange_records_both_facts_of_a_completed_test() {
    let keys = keys();
    let (service, _scope) = start(&keys, true).await;
    let nonce = 0x5500_0001;
    let alice_endpoint = start_alice(&service, &keys, nonce);
    assert!(service.owns_peer_test(nonce), "the table owns the nonce");
    assert_eq!(service.local_router_hash(), keys.hash_bytes);
    // Msg 4 is not evidence: Charlie has not spoken, so nothing is recorded.
    let msg4 = block(
        4,
        nonce,
        alice_endpoint,
        signed(4, nonce, alice_endpoint, &BOB_HASH, Some(&keys.hash_bytes)),
    );
    assert!(
        ingest(&service, &keys, &msg4, &BOB_HASH, endpoint(2, 41000)).is_none(),
        "Msg 4 alone confirms nothing"
    );
    assert_eq!(
        service.reachability_evidence().state,
        ReachabilityState::Unknown,
        "Msg 4 records nothing"
    );
    assert_eq!(service.reachability_evidence().corroboration, 0);
    // Msg 5 then Msg 7, both signed by Charlie and both reporting the address
    // the socket is bound to.
    let msg5 = block(
        5,
        nonce,
        alice_endpoint,
        signed(5, nonce, alice_endpoint, &BOB_HASH, Some(&keys.hash_bytes)),
    );
    assert!(
        ingest(&service, &keys, &msg5, &CHARLIE_HASH, endpoint(3, 42000)).is_none(),
        "Msg 5 corroborates but does not complete"
    );
    send_msg6(&service, &keys, nonce, alice_endpoint);
    let msg7 = block(
        7,
        nonce,
        alice_endpoint,
        signed(7, nonce, alice_endpoint, &BOB_HASH, Some(&keys.hash_bytes)),
    );
    match ingest(&service, &keys, &msg7, &CHARLIE_HASH, endpoint(3, 42000)) {
        Some(PeerTestOutcome::DirectReachabilityConfirmed {
            family,
            observed,
            evidence_peers,
        }) => {
            assert_eq!(family, AddressFamily::Ipv4);
            assert_eq!(observed, alice_endpoint, "the helper reports what it saw");
            assert_eq!(evidence_peers, 2, "the specification own quorum");
        }
        other => panic!("expected a confirmation, got {other:?}"),
    }
    let snapshot = service.reachability_evidence();
    assert_eq!(
        snapshot.corroboration, 2,
        "both recorders ran: the round trip (class 3) and the observation (class 1)"
    );
    assert_eq!(
        snapshot.state,
        ReachabilityState::CandidateReachable,
        "two classes is exactly the corroboration floor",
    );
    assert_eq!(snapshot.family, AddressFamily::Ipv4);
    assert!(
        snapshot.expires_at > Duration::ZERO,
        "the evidence carries a live expiry"
    );
    assert!(service.take_inbound_peer_tests().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_contradicting_observation_is_the_firewalled_fact() {
    let keys = keys();
    let (service, _scope) = start(&keys, true).await;
    let nonce = 0x5500_0002;
    let alice_endpoint = start_alice(&service, &keys, nonce);
    let msg4 = block(
        4,
        nonce,
        alice_endpoint,
        signed(4, nonce, alice_endpoint, &BOB_HASH, Some(&keys.hash_bytes)),
    );
    assert!(ingest(&service, &keys, &msg4, &BOB_HASH, endpoint(2, 41000)).is_none());
    // The helper sees this router somewhere else: the router is behind a NAT
    // and must not publish a reachability it cannot honour.
    let elsewhere = endpoint(9, 49999);
    let msg5 = block(
        5,
        nonce,
        elsewhere,
        signed(5, nonce, elsewhere, &BOB_HASH, Some(&keys.hash_bytes)),
    );
    match ingest(&service, &keys, &msg5, &CHARLIE_HASH, endpoint(3, 42000)) {
        Some(PeerTestOutcome::AddressMismatch { first, second, .. }) => {
            assert_eq!(first, alice_endpoint);
            assert_eq!(second, elsewhere);
        }
        other => panic!("expected a contradiction, got {other:?}"),
    }
    let snapshot = service.reachability_evidence();
    assert_ne!(
        snapshot.state,
        ReachabilityState::Reachable,
        "a contradiction never confirms"
    );
    assert_eq!(
        snapshot.corroboration, 0,
        "the contradicting class supports nothing"
    );
}

#[tokio::test(start_paused = true)]
async fn the_operator_gate_refuses_every_production_call_when_off() {
    let default_config = Ssu2RuntimeConfig::default();
    assert!(!default_config.peer_test, "off by default");
    let keys = keys();
    let (open, _scope) = start(&keys, true).await;
    let alice_endpoint = start_alice(&open, &keys, 0x5500_0003);
    // The same identity with the gate closed: every production call must
    // refuse before it touches a table, a socket or a tracker.
    let gated = Ssu2RuntimeService::new(
        default_config,
        Ssu2IdentityMaterial {
            router_hash: keys.hash,
            static_secret_bytes: keys.static_bytes,
            intro_key: IntroKey::new(keys.intro_bytes),
            router_info: keys.router_info.clone(),
        },
    )
    .expect("gated service");
    let gated_hash = gated.local_router_hash();
    assert_eq!(gated_hash, keys.hash_bytes);
    assert!(matches!(
        gated.start_peer_test(
            1,
            PeerTestRole::Alice,
            gated_hash,
            BOB_HASH,
            None,
            alice_endpoint,
        ),
        Err(ProductionPeerTestError::NotPermitted)
    ));
    assert!(!gated.owns_peer_test(1), "a refused start owns nothing");
    let msg4 = block(
        4,
        1,
        alice_endpoint,
        signed(4, 1, alice_endpoint, &BOB_HASH, Some(&keys.hash_bytes)),
    );
    assert!(matches!(
        gated.ingest_peer_test_block(
            &msg4,
            &BOB_HASH,
            endpoint(2, 41000),
            &BOB_HASH,
            Some(&keys.hash_bytes),
            &charlie_key().public_key().expect("charlie public"),
            msg4.signature(),
            None,
            NOW_SECS,
        ),
        Err(ProductionPeerTestError::NotPermitted)
    ));
    assert!(matches!(
        gated.queue_peer_test_block(i2pr_transport::PeerId::from_bytes(BOB_HASH), msg4.clone()),
        Err(ProductionPeerTestError::NotPermitted)
    ));
    assert!(matches!(
        gated.verify_peer_test_carrier(
            &msg4,
            &BOB_HASH,
            Some(&keys.hash_bytes),
            &charlie_key().public_key().expect("charlie public"),
            msg4.signature(),
        ),
        Err(ProductionPeerTestError::NotPermitted)
    ));
    assert!(matches!(
        gated.send_peer_test_out_of_session(
            "127.0.0.1:41000".parse().expect("addr"),
            &IntroKey::new([0x6B; 32]),
            msg4,
        ),
        Err(ProductionPeerTestError::NotPermitted)
    ));
    assert!(matches!(
        gated.register_peer_test_signer(BOB_HASH, &charlie_key().public_key().expect("public")),
        Err(ProductionPeerTestError::NotPermitted)
    ));
    assert!(gated.peer_test_state(1).is_none());
    assert!(gated.take_inbound_peer_tests().is_empty());
    assert_eq!(
        gated.reachability_evidence().state,
        ReachabilityState::Unknown,
        "a closed gate records nothing"
    );
}

/// A helper verifies the requester before it answers.
///
/// Msg 2 carries Alice's signature and Msg 3 is this router's signed statement
/// about where it sees Alice, so the order matters: verify the claim, then
/// attest. A signature that is not the requester's must be refused rather than
/// answered, which is what makes "no answer" the honest outcome for an
/// unauthenticated request instead of an attestation on someone else's behalf.
#[tokio::test(start_paused = true)]
async fn a_helper_verifies_the_requester_before_attesting() {
    let keys = keys();
    let (service, _scope) = start(&keys, true).await;
    let alice = RouterIdentityBundle::generate(&mut OsRng).expect("alice identity");
    let alice_public = alice.signing_key().public_key().expect("alice public");
    let alice_hash = *alice.identity().hash().expect("alice hash").as_bytes();
    let nonce = 0x5500_0004;
    let observed = endpoint(20, 19100);
    // Msgs 1 and 2 share the no-ahash shape, so this is the preimage Alice
    // signs and Charlie checks.
    let preimage = peer_test_preimage(
        2,
        &BOB_HASH,
        None,
        ssu2_constants::SSU2_VERSION,
        nonce,
        NOW_SECS as u32,
        observed,
    );
    let alice_signature = alice
        .signing_key()
        .sign(&preimage)
        .expect("sign")
        .as_bytes()
        .to_vec();
    // Msg 2 carries Alice's router hash, which is why it cannot use the
    // fixture's Msg-1/3 shape.
    let msg2 = PeerTestBlock::new(
        2,
        0,
        Some(alice_hash),
        ssu2_constants::SSU2_VERSION,
        nonce,
        NOW_SECS as u32,
        observed,
        alice_signature,
    )
    .expect("msg2");
    service
        .verify_peer_test_carrier(&msg2, &BOB_HASH, None, &alice_public, msg2.signature())
        .expect("the requester's own signature verifies");
    let foreign = charlie_key()
        .sign(&preimage)
        .expect("sign")
        .as_bytes()
        .to_vec();
    assert!(matches!(
        service.verify_peer_test_carrier(&msg2, &BOB_HASH, None, &alice_public, &foreign),
        Err(ProductionPeerTestError::SignatureRejected)
    ));
    assert!(
        matches!(
            service.verify_peer_test_carrier(&msg2, &BOB_HASH, None, &alice_public, &[]),
            Err(ProductionPeerTestError::SignatureRejected)
        ),
        "an unsigned Msg 2 is not an attestable request"
    );
}

/// Alice may attest the socket she is bound to or the operator declared
/// external endpoint; any other endpoint is a binding mismatch.
#[tokio::test(start_paused = true)]
async fn declared_external_endpoint_is_accepted_and_foreign_is_refused() {
    let keys = keys();
    let external = std::net::Ipv4Addr::new(8, 8, 8, 8);
    let (service, _scope) = start_with_config(
        &keys,
        Ssu2RuntimeConfig {
            peer_test: true,
            external_ipv4: Some(external),
            configured_ssu2_port: 17_654,
            ..Ssu2RuntimeConfig::default()
        },
    )
    .await;
    let declared =
        Ssu2Endpoint::new(std::net::IpAddr::V4(external), 17_654).expect("declared endpoint");
    assert_eq!(
        service.declared_external_peer_test_endpoint(),
        Some(declared)
    );
    let bound = service
        .bound_peer_test_endpoint(AddressFamily::Ipv4)
        .expect("bound endpoint");
    service
        .start_peer_test(
            0x5600_0001,
            PeerTestRole::Alice,
            keys.hash_bytes,
            BOB_HASH,
            None,
            declared,
        )
        .expect("the declared external endpoint is accepted");
    service
        .start_peer_test(
            0x5600_0002,
            PeerTestRole::Alice,
            keys.hash_bytes,
            BOB_HASH,
            None,
            bound,
        )
        .expect("the bound endpoint is accepted");
    let foreign = Ssu2Endpoint::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(9, 9, 9, 9)),
        17_654,
    )
    .expect("foreign endpoint");
    assert!(matches!(
        service.start_peer_test(
            0x5600_0003,
            PeerTestRole::Alice,
            keys.hash_bytes,
            BOB_HASH,
            None,
            foreign,
        ),
        Err(ProductionPeerTestError::BindingMismatch)
    ));
    assert!(!service.owns_peer_test(0x5600_0003));
    assert!(service.owns_peer_test(0x5600_0001));
    assert!(service.owns_peer_test(0x5600_0002));
}

/// The optional Charlie binding is enforced per role: Alice carries none,
/// Bob carries the Charlie he selected, and Charlie names this router.
#[tokio::test(start_paused = true)]
async fn optional_charlie_role_bindings_fail_closed() {
    let keys = keys();
    let (service, _scope) = start(&keys, true).await;
    let alice_endpoint = service
        .bound_peer_test_endpoint(AddressFamily::Ipv4)
        .expect("bound endpoint");
    let local = keys.hash_bytes;
    let other = [0x0B; 32];
    assert!(matches!(
        service.start_peer_test(
            0x5600_0010,
            PeerTestRole::Alice,
            local,
            BOB_HASH,
            Some(CHARLIE_HASH),
            alice_endpoint,
        ),
        Err(ProductionPeerTestError::BindingMismatch)
    ));
    assert!(matches!(
        service.start_peer_test(
            0x5600_0011,
            PeerTestRole::Bob,
            other,
            local,
            None,
            alice_endpoint,
        ),
        Err(ProductionPeerTestError::BindingMismatch)
    ));
    assert!(matches!(
        service.start_peer_test(
            0x5600_0012,
            PeerTestRole::Charlie,
            other,
            BOB_HASH,
            None,
            alice_endpoint,
        ),
        Err(ProductionPeerTestError::BindingMismatch)
    ));
    assert!(matches!(
        service.start_peer_test(
            0x5600_0013,
            PeerTestRole::Charlie,
            other,
            BOB_HASH,
            Some(CHARLIE_HASH),
            alice_endpoint,
        ),
        Err(ProductionPeerTestError::BindingMismatch)
    ));
    assert!(!service.owns_peer_test(0x5600_0010));
    assert!(!service.owns_peer_test(0x5600_0011));
    assert!(!service.owns_peer_test(0x5600_0012));
    assert!(!service.owns_peer_test(0x5600_0013));
    service
        .start_peer_test(
            0x5600_0014,
            PeerTestRole::Bob,
            other,
            local,
            Some(CHARLIE_HASH),
            alice_endpoint,
        )
        .expect("Bob with a selected Charlie is accepted");
    service
        .start_peer_test(
            0x5600_0015,
            PeerTestRole::Charlie,
            other,
            BOB_HASH,
            Some(local),
            alice_endpoint,
        )
        .expect("Charlie naming this router is accepted");
}
