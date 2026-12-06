//! Plan 561's lane: a lab store exchange is explicit and both-sided.
//!
//! The rule adds one key and two narrow admissions. This lane drives the real
//! parser, the real selection functions, and the real coordinator gates; it
//! opens no socket and needs no host.
//!
//! Both halves are asserted **independently**. A sender-only rule publishes
//! into a router that refuses the store, and that failure looks like packet
//! loss rather than a policy refusal, so the receiver half has its own tests.
#![forbid(unsafe_code)]

use i2pr_daemon::config::{Config, ConfigError};
use i2pr_daemon::floodfill::{
    FloodfillCoordinator, FloodfillCoordinatorPolicy, FloodfillDispatchOutcome,
};
use i2pr_daemon::router_i2np::{
    FloodfillControlBody, RouterI2npHeaderKind, RouterI2npKind, RouterI2npOutcome,
};
use i2pr_netdb::{
    FloodfillResourcePolicy, FloodfillRoleState, FloodfillStoreEffect, FloodfillStorePolicy,
    FloodfillTime, LookupFailure, ReplicationPolicy, RouterHash, RouterInfoStore,
    RouterInfoStoreConfig, ServerNetDbConfig, select_version_gated_lab_targets,
};
use i2pr_proto::{
    DatabaseLookupMessage, DatabaseStoreData, DatabaseStoreMessage, DatabaseStoreType,
    DeferredPayload, Hash, ReplyEncryption,
};
use i2pr_transport::{LinkId, PeerId};

fn parse(body: &str) -> Result<Config, ConfigError> {
    let data_dir = std::env::temp_dir().join("i2pr-plan-561-lane-state");
    Config::parse(&format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n{body}",
        data_dir.to_string_lossy()
    ))
}

const PEER_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PEER_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

const LAB_SSU2: &str = "[ssu2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"192.168.182.20\"\nport = 19100\n";
const LOOPBACK_SSU2: &str = "[ssu2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_ipv4 = \"127.0.0.1\"\nport = 44123\n";

fn refusal(body: &str) -> ConfigError {
    parse(body).expect_err("the configuration must be refused")
}

fn semantic_field(error: &ConfigError) -> Option<&'static str> {
    match error {
        ConfigError::Semantic { field, .. } => Some(field),
        _ => None,
    }
}

#[test]
fn a_lab_set_parses_and_decodes_under_the_lab_profile() {
    let config = parse(&format!(
        "{LAB_SSU2}[floodfill]\nenabled = true\nlab_peers = [\"{PEER_A}\", \"{PEER_B}\"]\n"
    ))
    .expect("the lab set must parse");
    assert_eq!(config.floodfill.lab_peers.len(), 2);
    assert_eq!(config.floodfill.lab_peers[0][0], 0xaa);
    assert_eq!(config.floodfill.lab_peers[1][0], 0xbb);
}

#[test]
fn an_absent_set_is_empty_and_changes_nothing() {
    let config = parse(&format!("{LAB_SSU2}[floodfill]\nenabled = true\n"))
        .expect("a configuration with no lab set must parse");
    assert!(config.floodfill.lab_peers.is_empty());
}

#[test]
fn the_set_is_refused_outside_the_lab_profile() {
    let error = refusal(&format!(
        "{LOOPBACK_SSU2}[floodfill]\nenabled = true\nlab_peers = [\"{PEER_A}\"]\n"
    ));
    assert_eq!(semantic_field(&error), Some("floodfill.lab_peers"));
    assert!(error.to_string().contains("private_lan_qualification"));
}

#[test]
fn the_set_requires_the_service_that_answers() {
    let error = refusal(&format!(
        "{LAB_SSU2}[floodfill]\nenabled = false\nlab_peers = [\"{PEER_A}\"]\n"
    ));
    assert_eq!(semantic_field(&error), Some("floodfill.lab_peers"));
    assert!(error.to_string().contains("floodfill.enabled"));
}

#[test]
fn the_set_is_bounded_exact_and_unduplicated() {
    let five = (0u8..5)
        .map(|n| format!("\"{}\"", n.to_string().repeat(64)))
        .collect::<Vec<_>>()
        .join(", ");
    let over = refusal(&format!(
        "{LAB_SSU2}[floodfill]\nenabled = true\nlab_peers = [{five}]\n"
    ));
    assert_eq!(semantic_field(&over), Some("floodfill.lab_peers"));

    let duplicate = refusal(&format!(
        "{LAB_SSU2}[floodfill]\nenabled = true\nlab_peers = [\"{PEER_A}\", \"{PEER_A}\"]\n"
    ));
    assert_eq!(semantic_field(&duplicate), Some("floodfill.lab_peers"));

    let short = refusal(&format!(
        "{LAB_SSU2}[floodfill]\nenabled = true\nlab_peers = [\"abab\"]\n"
    ));
    assert_eq!(semantic_field(&short), Some("floodfill.lab_peers"));

    let upper = refusal(
        &format!("{LAB_SSU2}[floodfill]\nenabled = true\nlab_peers = [\"{PEER_A}\"]\n")
            .replace(PEER_A, &PEER_A.to_uppercase()),
    );
    assert_eq!(
        semantic_field(&upper),
        Some("floodfill.lab_peers"),
        "upper-case hex is refused, not normalised"
    );
}

#[test]
fn the_selector_never_fabricates_a_target() {
    let store = RouterInfoStore::with_config(RouterInfoStoreConfig::default());
    let local = RouterHash::from_bytes([7; 32]);
    let listed = RouterHash::from_bytes([0xaa; 32]);
    let selection = select_version_gated_lab_targets(
        &store,
        &local,
        &[local],
        &i2pr_netdb::LookupPolicy::default(),
        &[listed],
    );
    assert!(
        selection.targets().is_empty(),
        "a listed peer this router holds no record for is not a target"
    );
    assert_eq!(selection.examined(), 0);
}

#[test]
fn the_owner_carries_the_fallback_set_without_using_it_on_an_empty_store() {
    let local = RouterHash::from_bytes([7; 32]);
    let listed = RouterHash::from_bytes([0xaa; 32]);
    let owner = i2pr_daemon::router_info_publication::RouterInfoPublicationOwner::new(
        local,
        39 * 60 * 1000,
    )
    .with_lab_targets(vec![listed]);
    assert_eq!(owner.lab_targets(), &[listed]);
    let store = RouterInfoStore::with_config(RouterInfoStoreConfig::default());
    assert!(
        owner.cycle_batch(&store).is_none(),
        "no record for a listed peer means no target, not a fabricated one"
    );
}

// --- the receiver half ---------------------------------------------------
//
// The coordinator's role is `Disabled` in every test below, because that is
// the lab's posture: the lab has no floodfill to be, and the admission must
// work anyway.

const LISTED: [u8; 32] = [0xaa; 32];
const UNLISTED: [u8; 32] = [0xbb; 32];

fn coordinator() -> FloodfillCoordinator {
    FloodfillCoordinator::new(
        Hash::from_bytes([0x11; 32]),
        FloodfillCoordinatorPolicy::default(),
        FloodfillStorePolicy::default(),
        ServerNetDbConfig::default(),
        FloodfillResourcePolicy::default(),
        ReplicationPolicy::default(),
    )
    .expect("bounded coordinator")
}

fn time() -> FloodfillTime {
    FloodfillTime {
        wall_ms: 1_700_000_000_000,
        monotonic_ms: 1_000,
    }
}

fn link() -> LinkId {
    LinkId::new(1).expect("bounded link id")
}

fn peer(hash: [u8; 32]) -> PeerId {
    PeerId::from_hash(Hash::from_bytes(hash))
}

fn router_store() -> DatabaseStoreMessage {
    DatabaseStoreMessage {
        key: Hash::from_bytes([1; 32]),
        reply_token: 0,
        reply_tunnel_id: None,
        reply_gateway: None,
        data: DatabaseStoreData::RouterInfoCompressed(
            DeferredPayload::new(vec![1, 2, 3], 8).expect("bounded payload"),
        ),
    }
}

fn lease_set_store() -> DatabaseStoreMessage {
    DatabaseStoreMessage {
        key: Hash::from_bytes([2; 32]),
        reply_token: 0,
        reply_tunnel_id: None,
        reply_gateway: None,
        data: DatabaseStoreData::Deferred {
            store_type: DatabaseStoreType::LeaseSet2,
            payload: DeferredPayload::new(vec![4, 5, 6], 8).expect("bounded payload"),
        },
    }
}

fn control(kind: RouterI2npKind, hash: [u8; 32]) -> RouterI2npOutcome {
    RouterI2npOutcome::RouterControl {
        kind,
        header: RouterI2npHeaderKind::ShortTransport,
        message_id: 9,
        expiration_ms: 1_700_000_060_000,
        peer: peer(hash),
        link_id: link(),
        encoded_len: 32,
        acknowledged_message_id: None,
    }
}

#[test]
fn a_listed_peers_router_info_store_is_admitted_while_the_role_is_disabled() {
    let mut coordinator = coordinator();
    coordinator.set_lab_peers(vec![Hash::from_bytes(LISTED)]);
    assert_eq!(coordinator.role_state(), FloodfillRoleState::Disabled);
    let outcome = coordinator
        .handle_authenticated_decoded(
            peer(LISTED),
            link(),
            control(RouterI2npKind::DatabaseStore, LISTED),
            Some(FloodfillControlBody::DatabaseStore(router_store())),
            time(),
        )
        .expect("the dispatch is not an error");
    let effect = match outcome {
        FloodfillDispatchOutcome::Store(effect) => effect,
        _ => panic!("a listed peer's RouterInfo store must reach the service, not a refusal"),
    };
    assert_ne!(
        effect,
        FloodfillStoreEffect::Disabled,
        "the role must not refuse a listed peer's RouterInfo store"
    );
    assert_eq!(
        coordinator.stats().lab_scoped_stores,
        1,
        "the admission is counted apart from served stores"
    );
    assert_eq!(coordinator.stats().accepted_stores, 0);
}

#[test]
fn the_store_entry_point_admits_the_same_peer_the_pre_dispatch_gate_admits() {
    // The lane drives both entry points, because the live path reaches
    // `handle_authenticated_decoded` first and `handle_store` is also public.
    let mut coordinator = coordinator();
    coordinator.set_lab_peers(vec![Hash::from_bytes(LISTED)]);
    let effect = coordinator.handle_store(peer(LISTED), link(), 9, &router_store(), time());
    assert_ne!(effect, FloodfillStoreEffect::Disabled);
    assert_eq!(coordinator.stats().lab_scoped_stores, 1);
}

#[test]
fn an_unlisted_peers_store_stays_ignored() {
    let mut coordinator = coordinator();
    coordinator.set_lab_peers(vec![Hash::from_bytes(LISTED)]);
    let outcome = coordinator
        .handle_authenticated_decoded(
            peer(UNLISTED),
            link(),
            control(RouterI2npKind::DatabaseStore, UNLISTED),
            Some(FloodfillControlBody::DatabaseStore(router_store())),
            time(),
        )
        .expect("the dispatch is not an error");
    assert!(
        matches!(outcome, FloodfillDispatchOutcome::Ignored(_)),
        "a peer the operator did not list must keep today's answer"
    );
    assert_eq!(coordinator.stats().lab_scoped_stores, 0);
    assert_eq!(coordinator.stats().rejected_inactive, 0);
}

#[test]
fn a_listed_peers_lease_set_store_stays_ignored() {
    let mut coordinator = coordinator();
    coordinator.set_lab_peers(vec![Hash::from_bytes(LISTED)]);
    let outcome = coordinator
        .handle_authenticated_decoded(
            peer(LISTED),
            link(),
            control(RouterI2npKind::DatabaseStore, LISTED),
            Some(FloodfillControlBody::DatabaseStore(lease_set_store())),
            time(),
        )
        .expect("the dispatch is not an error");
    assert!(
        matches!(outcome, FloodfillDispatchOutcome::Ignored(_)),
        "the admission is a RouterInfo store, not a store"
    );
    assert_eq!(coordinator.stats().lab_scoped_stores, 0);
}

#[test]
fn a_lookup_from_a_listed_peer_is_still_refused() {
    let mut coordinator = coordinator();
    coordinator.set_lab_peers(vec![Hash::from_bytes(LISTED)]);
    let lookup = DatabaseLookupMessage {
        key: Hash::from_bytes([3; 32]),
        from: Hash::from_bytes(LISTED),
        delivery_flag: false,
        reply_tunnel_id: None,
        lookup_type: 2,
        excluded_peers: Vec::new(),
        reply_encryption: ReplyEncryption::None,
    };
    assert_eq!(
        coordinator.handle_lookup(peer(LISTED), link(), &lookup, time()),
        Err(LookupFailure::Disabled),
        "the lab set never teaches this router to answer a lookup"
    );
}

#[test]
fn no_lab_set_means_the_role_answer_is_unchanged() {
    let mut coordinator = coordinator();
    let effect = coordinator.handle_store(peer(LISTED), link(), 9, &router_store(), time());
    assert_eq!(effect, FloodfillStoreEffect::Disabled);
    assert_eq!(coordinator.stats().lab_scoped_stores, 0);
    assert_eq!(coordinator.stats().rejected_inactive, 1);
}
