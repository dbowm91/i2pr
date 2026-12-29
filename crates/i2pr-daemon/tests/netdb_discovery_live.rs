//! Out-of-crate lane for the live NetDB discovery spine.
//!
//! Recorded that the shared routing table had **no production
//! reader**: the daemon populated and persisted the table, and the
//! coordinator asked it, but the coordinator was never in the daemon's
//! service graph. The table now has a live reader, which makes the
//! router's DHT discovery a real, driven cycle.
//!
//! This lane proves the **behaviour** the mechanism is supposed to
//! produce, through the **public** daemon API only — no private internals, no
//! `pub(crate)` reach-ins.
//!
//! The lane is local and deterministic:
//!
//! - fixed seeds (a fixed-seed ChaCha);
//! - an explicit `now_ms` everywhere — the lane never reads a wall clock;
//! - no socket, no environment variable, no `#[ignore]`, no stock peer, and
//!   no sleeping.
//!
//! What the lane proves, one assertion per test:
//!
//! 1. the exploratory lookup's dispatch names a peer and the transport seam;
//! 2. the RouterInfo-kind dispatch rides the **outbound** exploratory tunnel,
//!    never a direct peer link;
//! 3. the RouterInfo-kind request carries the **inbound** exploratory
//!    tunnel's reply path;
//! 4. the routing table's preference **reorders** the flat store's selection
//!    and never **narrows** it;
//! 5. every fallback is counted by reason;
//! 6. an exploration with no reply path is refused, and the refusal is
//!    counted;
//! 7. the exploration's answer queues the named peer for resolution;
//! 8. a named peer enters the routing table as a **suggestion**, never as
//!    signed evidence;
//! 9. a reply from a peer the exploration never asked introduces nothing;
//! 10. the resolved record is ingested into the router's NetDB;
//! 11. the spine's unresolved-peer queue is bounded;
//! 12. a delivery is counted as delivered or failed — never silently;
//! 13. an exploration is **finished** once its reply arrives, so one
//!     answered exploration cannot stall the cycle;
//! 14. a request the wire never answered is **abandoned** when its
//!     deadline passes, and counted — never retried in a loop;
//! 15. a suggestion from a peer the table does **not** hold with signed
//!     evidence is refused, and the refusal is counted.
//!
//! One behaviour is **not** drivable through the public API and is reported
//! rather than papered over: the product's tick that drives the spine needs a
//! live socket and a live transport. The spine's own cycle and the two
//! deliveries' shape are public and are proved here; the wiring that drives
//! them is covered by the structural guard (`netdb_discovery_boundary.rs`).

#![forbid(unsafe_code)]

use std::io::Write as _;
use std::sync::Arc;

use flate2::Compression;
use flate2::write::GzEncoder;
use i2pr_crypto::RouterIdentityBundle;
use i2pr_daemon::netdb_participation::{
    DiscoveryDelivery, DiscoveryDispatch, MAX_REQUESTED_RESOLUTIONS, NetDbDiscoverySpine,
    RoutingTableConfig, RoutingTableConsumer, RoutingTableDriver,
};
use i2pr_netdb::{
    LookupAction, LookupPolicy, ReplyPath, RouterHash, RouterInfoStore, RouterInfoStoreConfig,
    ValidatedRouterInfo, ValidationContext, daily_routing_key, router_hash,
};
use i2pr_proto::{
    DatabaseSearchReplyMessage, DatabaseStoreData, DatabaseStoreMessage, Date, DeferredPayload,
    Mapping,
};
use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;

/// The deterministic identity seeds of the lane's peers.
const LOCAL_SEED: u64 = 0x5130_0001;
const ALPHA_SEED: u64 = 0x5130_0002;
const BETA_SEED: u64 = 0x5130_0003;
const GAMMA_SEED: u64 = 0x5130_0004;
const DELTA_SEED: u64 = 0x5130_0005;
const THETA_SEED: u64 = 0x5130_0006;

/// The clock the lane runs on, in milliseconds.
const T0: u64 = 1_700_000_000_000;

/// The maximum encoded size of a `RouterInfo` in the lane.
const MAX_ROUTER_INFO_BYTES: usize = 16 * 1024;

/// The gateway of the lane's inbound exploratory tunnel.
const REPLY_GATEWAY_BYTE: u8 = 0x51;

/// The tunnel id of the lane's inbound exploratory tunnel.
const REPLY_TUNNEL_ID: u32 = 0x0051_3007;

/// The lane's own identity.
fn bundle(seed: u64) -> RouterIdentityBundle {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    RouterIdentityBundle::generate(&mut rng).expect("deterministic test identity")
}

/// A validated RouterInfo signed by `signer`.
fn validated(signer: &RouterIdentityBundle, caps: &str) -> ValidatedRouterInfo {
    let mut options = Mapping::builder();
    options.insert("caps".to_owned(), caps.to_owned()).unwrap();
    let published = Date::from_millis(T0);
    let info = signer
        .sign_router_info(published, Vec::new(), Vec::new(), options.build().unwrap())
        .expect("sign");
    ValidatedRouterInfo::from_router_info(info, None, ValidationContext::new(published))
        .expect("validate")
}

/// The routing hash of an identity.
fn key_of(signer: &RouterIdentityBundle) -> RouterHash {
    router_hash(signer.identity()).expect("hash")
}

/// The daily routing key of a hash.
fn routing_key_for(hash: &RouterHash) -> RouterHash {
    let key = daily_routing_key(hash, Date::from_millis(T0)).expect("routing key");
    RouterHash::from_hash(key)
}

/// The lane's inbound exploratory tunnel's reply path.
fn reply_path() -> ReplyPath {
    ReplyPath::new(
        RouterHash::from_bytes([REPLY_GATEWAY_BYTE; 32]),
        REPLY_TUNNEL_ID,
    )
    .expect("reply path")
}

/// Compresses bytes the way a `DatabaseStore` carries a RouterInfo.
fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).expect("compress");
    encoder.finish().expect("finish")
}

/// The lane's mesh: a store, a routing table and the spine that joins them.
struct Mesh {
    store: RouterInfoStore,
    table: Arc<RoutingTableConsumer>,
    spine: NetDbDiscoverySpine,
    alpha: RouterHash,
    beta: RouterHash,
    gamma: RouterHash,
    delta: RouterHash,
    theta: RouterHash,
    theta_record: ValidatedRouterInfo,
}

/// Builds the lane's mesh.
///
/// - **alpha** and **gamma** are floodfills in the store *and* in the routing
///   table, with signed evidence;
/// - **beta** is a floodfill in the store **only**. It is the discriminator:
///   a selection narrowed to the table would never ask beta, and a selection
///   that ignored the table's preference would never prefer alpha over it;
/// - **delta** is a peer the exploration's answer names. It is in neither the
///   store nor the table;
/// - **theta** is the resolution's target. Its `RouterInfo` is the record
///   the RouterInfo-kind lookup resolves.
fn mesh() -> Mesh {
    let local = bundle(LOCAL_SEED);
    let alpha = bundle(ALPHA_SEED);
    let beta = bundle(BETA_SEED);
    let gamma = bundle(GAMMA_SEED);
    let delta = bundle(DELTA_SEED);
    let theta = bundle(THETA_SEED);

    let alpha_record = validated(&alpha, "Nf");
    let beta_record = validated(&beta, "Nf");
    let gamma_record = validated(&gamma, "Nf");
    let theta_record = validated(&theta, "N");

    let mut store = RouterInfoStore::with_config(RouterInfoStoreConfig::new(64, 1 << 20));
    let _ = store.insert(alpha_record.clone());
    let _ = store.insert(beta_record.clone());
    let _ = store.insert(gamma_record.clone());

    let local_key = key_of(&local);
    let mut driver = RoutingTableDriver::new(
        local_key,
        Date::from_millis(T0),
        RoutingTableConfig::default(),
    );
    driver.advance_time(T0);
    // The table's answer is a preference. It is seeded with alpha and gamma
    // only: beta is deliberately absent, so a selection narrowed to the
    // table would drop a peer the flat store could serve.
    driver.index(&alpha_record);
    driver.index(&gamma_record);

    let table = Arc::new(RoutingTableConsumer::new(driver, true));
    let spine = NetDbDiscoverySpine::new(Arc::clone(&table), LookupPolicy::default());
    spine.advance_time(T0);
    spine.set_reply_path(Some(reply_path()));

    Mesh {
        store,
        table,
        spine,
        alpha: alpha_record.key(),
        beta: beta_record.key(),
        gamma: gamma_record.key(),
        delta: key_of(&delta),
        theta: theta_record.key(),
        theta_record,
    }
}

/// The dispatch's request body, or a panic naming the wrong variant.
fn sent(dispatch: &DiscoveryDispatch) -> (RouterHash, i2pr_proto::DatabaseLookupMessage) {
    match dispatch {
        DiscoveryDispatch::Send { peer, message, .. } => (*peer, message.clone()),
        other => panic!("the request must be dispatchable: {other:?}"),
    }
}

/// Requirement 1: the exploratory lookup's dispatch names a peer and
/// the transport seam.
///
/// The request is an exploratory `DatabaseLookup` — wire lookup type `3` —
/// addressed **directly** to the floodfill being asked.
#[test]
fn the_exploration_names_the_peer_and_the_transport_seam() {
    let mesh = mesh();
    let search_key = RouterHash::from_bytes([0x5e; 32]);
    let routing_key = routing_key_for(&search_key);

    let dispatch =
        mesh.spine
            .begin_exploration(&mesh.store, search_key, routing_key, Some(reply_path()));
    let (peer, message) = sent(&dispatch);

    assert!(
        peer == mesh.alpha || peer == mesh.gamma,
        "the exploration must name a floodfill the router already knows: {peer:?}"
    );
    assert_ne!(
        peer, mesh.beta,
        "the store-only peer must never be the exploration's target"
    );
    assert_eq!(
        message.lookup_type, 3,
        "an exploratory lookup uses wire lookup type 3"
    );
    assert_eq!(message.key, *search_key.as_hash());
    assert!(
        matches!(
            dispatch,
            DiscoveryDispatch::Send {
                delivery: DiscoveryDelivery::Direct,
                ..
            }
        ),
        "an exploratory request is delivered directly: {dispatch:?}"
    );
    assert_eq!(
        mesh.spine.counters().explorations_started,
        1,
        "the composed request is counted"
    );
}

/// Requirement 2: the RouterInfo-kind dispatch rides the **outbound**
/// exploratory tunnel, never a direct peer link.
///
/// The closed authority amendment forbids substituting a direct
/// `DatabaseLookup` over NTCP2 for the standard exploratory-tunnel path.
#[test]
fn the_routerinfo_request_rides_the_outbound_exploratory_tunnel() {
    let mesh = mesh();
    let routing_key = routing_key_for(&mesh.theta);

    let dispatch =
        mesh.spine
            .begin_peer_resolution(&mesh.store, mesh.theta, routing_key, Some(reply_path()));
    let (_peer, message) = sent(&dispatch);

    assert_eq!(
        message.lookup_type, 2,
        "a RouterInfo lookup is wire lookup type 2"
    );
    assert!(
        matches!(
            dispatch,
            DiscoveryDispatch::Send {
                delivery: DiscoveryDelivery::OutboundExploratoryTunnel,
                ..
            }
        ),
        "a RouterInfo request must ride the outbound exploratory tunnel: {dispatch:?}"
    );
    assert_eq!(
        mesh.spine.counters().resolutions_started,
        1,
        "the composed request is counted"
    );
}

/// Requirement 3: the RouterInfo-kind request carries the **inbound**
/// exploratory tunnel's reply path.
///
/// The reply travels the inbound tunnel, so the request must name that
/// tunnel's gateway and its tunnel id.
#[test]
fn the_routerinfo_request_carries_the_inbound_exploratory_tunnels_reply_path() {
    let mesh = mesh();
    let routing_key = routing_key_for(&mesh.theta);

    let dispatch =
        mesh.spine
            .begin_peer_resolution(&mesh.store, mesh.theta, routing_key, Some(reply_path()));
    let (_peer, message) = sent(&dispatch);

    assert!(
        message.delivery_flag,
        "a tunnelled reply must set the delivery flag"
    );
    assert_eq!(
        message.reply_tunnel_id,
        Some(REPLY_TUNNEL_ID),
        "the request must name the inbound exploratory tunnel"
    );
    assert_eq!(
        message.from,
        *RouterHash::from_bytes([REPLY_GATEWAY_BYTE; 32]).as_hash(),
        "the request must name the inbound exploratory tunnel's gateway"
    );
}

/// Requirement 4: the routing table's preference **reorders** the
/// flat store's selection and never **narrows** it.
///
/// - With a preference the table holds, the preferred peer is asked first.
/// - With a preference the table does **not** hold, the flat store's own
///   selection still stands: the lookup is never narrowed to nothing.
/// - With no preference at all, the flat store's own selection stands.
#[test]
fn the_table_preference_reorders_and_never_narrows_the_selection() {
    let mesh = mesh();
    let routing_key = routing_key_for(&mesh.theta);

    // A preference the flat store could serve: the preferred peer leads.
    let mut seam = i2pr_daemon::netdb_seam::NetDbSeam::new(LookupPolicy::default());
    let action = seam.begin_routerinfo_lookup(
        &mesh.store,
        1,
        mesh.theta,
        &routing_key,
        Some(&[mesh.gamma]),
        Some(reply_path()),
    );
    let LookupAction::SendDatabaselookup { peer, .. } = action else {
        panic!("the lookup must be dispatchable");
    };
    assert_eq!(
        peer, mesh.gamma,
        "the table's preferred peer must lead the selection"
    );

    // A preference the flat store could **not** serve: the flat store's own
    // selection still stands. The lookup is never narrowed to nothing.
    let unknown = RouterHash::from_bytes([0x7f; 32]);
    let mut seam = i2pr_daemon::netdb_seam::NetDbSeam::new(LookupPolicy::default());
    let action = seam.begin_routerinfo_lookup(
        &mesh.store,
        2,
        mesh.theta,
        &routing_key,
        Some(&[unknown]),
        Some(reply_path()),
    );
    let LookupAction::SendDatabaselookup { peer, .. } = action else {
        panic!("the lookup must still be dispatchable");
    };
    assert!(
        peer != unknown,
        "a peer the flat store could not serve must never be asked"
    );
    assert!(
        peer == mesh.alpha || peer == mesh.beta || peer == mesh.gamma,
        "the flat store's own selection must still stand: {peer:?}"
    );

    // No preference at all: the flat store's own selection stands.
    let mut seam = i2pr_daemon::netdb_seam::NetDbSeam::new(LookupPolicy::default());
    let action = seam.begin_routerinfo_lookup(
        &mesh.store,
        3,
        mesh.theta,
        &routing_key,
        None,
        Some(reply_path()),
    );
    let LookupAction::SendDatabaselookup { peer, .. } = action else {
        panic!("the lookup must be dispatchable");
    };
    assert!(
        peer == mesh.alpha || peer == mesh.beta || peer == mesh.gamma,
        "the flat store's own selection must stand: {peer:?}"
    );
}

/// Requirement 5: every fallback is counted by reason.
///
/// A table that is switched off is a **counted** fallback, not a silent one.
#[test]
fn every_fallback_is_counted_by_reason() {
    let local = bundle(LOCAL_SEED);
    let mut driver = RoutingTableDriver::new(
        key_of(&local),
        Date::from_millis(T0),
        RoutingTableConfig::default(),
    );
    driver.advance_time(T0);
    let table = Arc::new(RoutingTableConsumer::new(driver, false));
    let spine = NetDbDiscoverySpine::new(Arc::clone(&table), LookupPolicy::default());
    spine.advance_time(T0);
    spine.set_reply_path(Some(reply_path()));

    // The flat store holds one floodfill. The request still starts on the
    // flat store's own selection: a table that is switched off changes the
    // *preference*, never the store.
    let alpha = bundle(ALPHA_SEED);
    let mut store = RouterInfoStore::with_config(RouterInfoStoreConfig::new(64, 1 << 20));
    let _ = store.insert(validated(&alpha, "Nf"));
    let target = RouterHash::from_bytes([0x11; 32]);
    let dispatch =
        spine.begin_peer_resolution(&store, target, routing_key_for(&target), Some(reply_path()));

    assert!(
        matches!(dispatch, DiscoveryDispatch::Send { .. }),
        "a table that is switched off does not stop the request: the flat store's own selection stands: {dispatch:?}"
    );
    assert_eq!(
        spine.counters().fell_back_disabled,
        1,
        "the fallback must be counted under its own reason"
    );
    assert_eq!(
        spine.counters().resolutions_started,
        1,
        "the request still starts on the flat store's own selection"
    );
    assert_eq!(
        table.counters().fell_back_disabled,
        1,
        "the table counts its own fallback too"
    );
}

/// Requirement 6: an exploration with no reply path is refused, and
/// the refusal is counted.
///
/// Without an inbound exploratory tunnel there is nowhere for the answer to
/// come back to, so the request is refused rather than sent.
#[test]
fn an_exploration_without_a_reply_path_is_refused_and_counted() {
    let mesh = mesh();
    // The router holds no inbound exploratory tunnel at all.
    mesh.spine.set_reply_path(None);
    let search_key = RouterHash::from_bytes([0x5e; 32]);

    let dispatch =
        mesh.spine
            .begin_exploration(&mesh.store, search_key, routing_key_for(&search_key), None);

    assert!(
        matches!(dispatch, DiscoveryDispatch::NeedsReplyPath { .. }),
        "without a reply path the request must not be composed: {dispatch:?}"
    );
    assert_eq!(
        mesh.spine.counters().fell_back_no_reply_path,
        1,
        "the refusal must be counted"
    );
    assert_eq!(
        mesh.spine.counters().explorations_started,
        0,
        "a refused request is not a started request"
    );

    // A refusal must not occupy the lookup. Once an inbound tunnel exists,
    // the next exploration has to be able to send.
    mesh.spine.set_reply_path(Some(reply_path()));
    let next_key = RouterHash::from_bytes([0x5f; 32]);
    let next =
        mesh.spine
            .begin_exploration(&mesh.store, next_key, routing_key_for(&next_key), None);
    assert!(
        matches!(next, DiscoveryDispatch::Send { .. }),
        "a refused exploration must leave the engine free once a reply path exists: {next:?}"
    );
}

/// A reachable filter that names nobody must not occupy the lookup.
#[test]
fn an_exploration_with_no_reachable_floodfill_leaves_the_engine_free() {
    let mesh = mesh();
    mesh.spine.set_reply_path(Some(reply_path()));
    let search_key = RouterHash::from_bytes([0x5e; 32]);
    let dispatch = mesh.spine.begin_exploration_reachable(
        &mesh.store,
        search_key,
        routing_key_for(&search_key),
        &[],
    );
    assert!(
        matches!(
            dispatch,
            DiscoveryDispatch::Terminal {
                final_state: i2pr_netdb::LookupFinalState::NoEligibleCandidates,
                ..
            }
        ),
        "a filter that names no peer must not send: {dispatch:?}"
    );
    let next = mesh.spine.begin_exploration(
        &mesh.store,
        RouterHash::from_bytes([0x5f; 32]),
        routing_key_for(&RouterHash::from_bytes([0x5f; 32])),
        Some(reply_path()),
    );
    assert!(
        matches!(next, DiscoveryDispatch::Send { .. }),
        "the empty filter must leave the engine free: {next:?}"
    );
}

/// Requirement 7: the exploration's answer queues the named peer for
/// resolution.
///
/// A named peer is a **name**, not a peer: the router cannot ask it until a
/// RouterInfo-kind lookup has returned its signed record.
#[test]
fn the_explorations_answer_queues_the_named_peer_for_resolution() {
    let mesh = mesh();
    let search_key = RouterHash::from_bytes([0x5e; 32]);
    let dispatch = mesh.spine.begin_exploration(
        &mesh.store,
        search_key,
        routing_key_for(&search_key),
        Some(reply_path()),
    );
    let _ = sent(&dispatch);

    let reply = DatabaseSearchReplyMessage {
        key: *search_key.as_hash(),
        peer_hashes: vec![*mesh.delta.as_hash()],
        from: *mesh.alpha.as_hash(),
    };
    let outcome = mesh
        .spine
        .ingest_search_reply(&reply)
        .expect("the exploration reply is ingested");

    assert_eq!(outcome.suggested, 1);
    assert!(
        !outcome.unknown_peer,
        "alpha is the peer the exploration asked"
    );
    assert_eq!(
        mesh.spine.pending_resolutions(),
        vec![mesh.delta],
        "the named peer must be queued for resolution"
    );
    assert_eq!(
        mesh.spine.counters().search_replies_ingested,
        1,
        "the ingested reply is counted"
    );
}

/// Requirement 8: a named peer enters the routing table as a
/// **suggestion**, never as signed evidence.
///
/// A suggestion is never evidence: the suggesting peer must itself be
/// indexed with signed evidence, or the table refuses the suggestion.
#[test]
fn a_named_peer_is_offered_to_the_table_as_a_suggestion_not_as_evidence() {
    let mesh = mesh();
    let search_key = RouterHash::from_bytes([0x5e; 32]);
    let dispatch = mesh.spine.begin_exploration(
        &mesh.store,
        search_key,
        routing_key_for(&search_key),
        Some(reply_path()),
    );
    let _ = sent(&dispatch);

    let (signed_before, suggested_before) = mesh.table.evidence_counts();
    let reply = DatabaseSearchReplyMessage {
        key: *search_key.as_hash(),
        peer_hashes: vec![*mesh.delta.as_hash()],
        from: *mesh.alpha.as_hash(),
    };
    let outcome = mesh
        .spine
        .ingest_search_reply(&reply)
        .expect("the exploration reply is ingested");

    assert_eq!(outcome.indexed, 1, "alpha's suggestion must be accepted");
    assert_eq!(outcome.refused, 0);
    let (signed_after, suggested_after) = mesh.table.evidence_counts();
    assert_eq!(
        signed_after, signed_before,
        "a suggestion must never become signed evidence"
    );
    assert_eq!(
        suggested_after,
        suggested_before + 1,
        "the named peer must enter the table as a suggestion"
    );
    assert_eq!(
        mesh.spine.counters().suggestions_offered,
        1,
        "the offered suggestion is counted"
    );
}

/// Requirement 9: a reply from a peer the exploration never asked
/// introduces nothing.
///
/// The reply's sender is **unauthenticated**, so a reply from an unknown peer
/// must not be able to name new peers into the router's table.
#[test]
fn a_reply_from_a_peer_the_exploration_never_asked_introduces_nothing() {
    let mesh = mesh();
    let search_key = RouterHash::from_bytes([0x5e; 32]);
    let dispatch = mesh.spine.begin_exploration(
        &mesh.store,
        search_key,
        routing_key_for(&search_key),
        Some(reply_path()),
    );
    let _ = sent(&dispatch);

    let stranger = RouterHash::from_bytes([0x66; 32]);
    let reply = DatabaseSearchReplyMessage {
        key: *search_key.as_hash(),
        peer_hashes: vec![*mesh.delta.as_hash()],
        from: *stranger.as_hash(),
    };
    let outcome = mesh
        .spine
        .ingest_search_reply(&reply)
        .expect("the reply is ingested and refused");

    assert!(
        outcome.unknown_peer,
        "a reply from a peer the exploration never asked must be flagged"
    );
    assert_eq!(outcome.indexed, 0, "no peer may be introduced");
    assert!(
        mesh.spine.pending_resolutions().is_empty(),
        "an unknown peer's names must not be queued for resolution"
    );
}

/// Requirement 10: the resolved record is ingested into the router's
/// NetDB.
///
/// The record is validated by the lookup engine's own rules, and only the
/// lookup's own target may be ingested.
#[test]
fn the_resolved_record_is_ingested_into_the_netdb() {
    let mesh = mesh();
    // The RouterInfo-kind validation clock is advanced by the transport
    // owner on every tick; without it a record published now would be
    // refused as being from the future.
    mesh.spine.set_routerinfo_now_seconds((T0 / 1000) as u32);
    let routing_key = routing_key_for(&mesh.theta);
    let dispatch =
        mesh.spine
            .begin_peer_resolution(&mesh.store, mesh.theta, routing_key, Some(reply_path()));
    let _ = sent(&dispatch);

    assert!(
        !mesh.store.contains(&mesh.theta),
        "the target is not known before the lookup answers"
    );

    let encoded = mesh
        .theta_record
        .encoded(MAX_ROUTER_INFO_BYTES)
        .expect("encode");
    let payload = DeferredPayload::new(gzip(&encoded), MAX_ROUTER_INFO_BYTES).expect("payload");
    let store_message = DatabaseStoreMessage {
        key: *mesh.theta.as_hash(),
        reply_token: 0,
        reply_tunnel_id: None,
        reply_gateway: None,
        data: DatabaseStoreData::RouterInfoCompressed(payload),
    };

    let mut store = mesh.store;
    let outcome = mesh
        .spine
        .ingest_routerinfo_store(&mut store, &store_message)
        .expect("the answer is ingested");

    assert!(outcome.resolved, "the record must complete the lookup");
    assert!(
        store.contains(&mesh.theta),
        "the resolved peer must enter the router's NetDB"
    );
    assert_eq!(
        mesh.spine.counters().records_ingested,
        1,
        "the ingested record is counted"
    );
}

/// A store that names a different key must not end the lookup.
///
/// The walk stays in flight, and the lookup's own record can still
/// complete it. Ending the walk on the unrelated store leaves the
/// engine holding the lookup, and every later start is then refused.
#[test]
fn an_unrelated_store_leaves_the_routerinfo_lookup_in_flight() {
    let mesh = mesh();
    mesh.spine.set_routerinfo_now_seconds((T0 / 1000) as u32);
    let routing_key = routing_key_for(&mesh.theta);
    let dispatch =
        mesh.spine
            .begin_peer_resolution(&mesh.store, mesh.theta, routing_key, Some(reply_path()));
    let _ = sent(&dispatch);
    assert!(mesh.spine.resolution_in_flight());

    let encoded = mesh
        .theta_record
        .encoded(MAX_ROUTER_INFO_BYTES)
        .expect("encode");
    let payload = DeferredPayload::new(gzip(&encoded), MAX_ROUTER_INFO_BYTES).expect("payload");
    let unrelated = DatabaseStoreMessage {
        key: *mesh.alpha.as_hash(),
        reply_token: 0,
        reply_tunnel_id: None,
        reply_gateway: None,
        data: DatabaseStoreData::RouterInfoCompressed(payload),
    };
    let mut store = mesh.store;
    let outcome = mesh
        .spine
        .ingest_routerinfo_store(&mut store, &unrelated)
        .expect("the unrelated store is ingested");
    assert!(!outcome.resolved);
    assert!(
        mesh.spine.resolution_in_flight(),
        "a store for a different key must leave the lookup in flight"
    );
    assert!(
        !store.contains(&mesh.theta),
        "the unrelated store must not install the target"
    );
    mesh.spine.advance_time(T0 + 1_000);
    assert!(
        mesh.spine.resolution_in_flight(),
        "the lookup's own deadline has not passed"
    );

    let matching_payload =
        DeferredPayload::new(gzip(&encoded), MAX_ROUTER_INFO_BYTES).expect("payload");
    let matching = DatabaseStoreMessage {
        key: *mesh.theta.as_hash(),
        reply_token: 0,
        reply_tunnel_id: None,
        reply_gateway: None,
        data: DatabaseStoreData::RouterInfoCompressed(matching_payload),
    };
    let outcome = mesh
        .spine
        .ingest_routerinfo_store(&mut store, &matching)
        .expect("the matching store is ingested");
    assert!(
        outcome.resolved,
        "the lookup's own record still completes it"
    );
    assert!(!mesh.spine.resolution_in_flight());
    assert!(store.contains(&mesh.theta));
}

/// Requirement 11: the spine's unresolved-peer queue is bounded.
#[test]
fn the_spine_is_bounded() {
    let mesh = mesh();
    let search_key = RouterHash::from_bytes([0x5e; 32]);
    let dispatch = mesh.spine.begin_exploration(
        &mesh.store,
        search_key,
        routing_key_for(&search_key),
        Some(reply_path()),
    );
    let _ = sent(&dispatch);

    // One reply names many peers. The queue must not grow past its bound.
    let many: Vec<i2pr_proto::Hash> = (0u8..64)
        .map(|index| i2pr_proto::Hash::from_bytes([index; 32]))
        .collect();
    let reply = DatabaseSearchReplyMessage {
        key: *search_key.as_hash(),
        peer_hashes: many,
        from: *mesh.alpha.as_hash(),
    };
    mesh.spine
        .ingest_search_reply(&reply)
        .expect("the exploration reply is ingested");

    assert!(
        mesh.spine.pending_resolutions().len()
            <= i2pr_daemon::netdb_participation::MAX_PENDING_RESOLUTIONS,
        "the unresolved-peer queue must stay bounded"
    );
}

/// Requirement 12: a delivery is counted as delivered or failed —
/// never silently.
#[test]
fn a_delivery_is_counted_as_delivered_or_failed() {
    let mesh = mesh();
    assert_eq!(mesh.spine.counters().requests_delivered, 0);

    mesh.spine.record_delivery(true);
    assert_eq!(mesh.spine.counters().requests_delivered, 1);
    assert_eq!(mesh.spine.counters().delivery_failures, 0);

    mesh.spine.record_delivery(false);
    assert_eq!(mesh.spine.counters().requests_delivered, 1);
    assert_eq!(
        mesh.spine.counters().delivery_failures,
        1,
        "a refused delivery must be counted"
    );
}

/// Requirement 13: an exploration is finished once its reply
/// arrives.
///
/// One exploration at a time means the next round may only start once the
/// previous one is over. An exploration that is never finished would stall
/// the cycle for good.
#[test]
fn an_exploration_is_finished_once_its_reply_arrives() {
    let mesh = mesh();
    let search_key = RouterHash::from_bytes([0x5e; 32]);
    let dispatch = mesh.spine.begin_exploration(
        &mesh.store,
        search_key,
        routing_key_for(&search_key),
        Some(reply_path()),
    );
    let _ = sent(&dispatch);

    assert!(
        mesh.spine.exploration_in_flight(),
        "the exploration is in flight until its reply arrives"
    );

    let reply = DatabaseSearchReplyMessage {
        key: *search_key.as_hash(),
        peer_hashes: vec![*mesh.delta.as_hash()],
        from: *mesh.alpha.as_hash(),
    };
    mesh.spine
        .ingest_search_reply(&reply)
        .expect("the exploration reply is ingested");

    assert!(
        !mesh.spine.exploration_in_flight(),
        "the answered exploration must be finished"
    );

    let next_key = RouterHash::from_bytes([0x5f; 32]);
    let next = mesh.spine.begin_exploration(
        &mesh.store,
        next_key,
        routing_key_for(&next_key),
        Some(reply_path()),
    );
    assert!(
        matches!(next, DiscoveryDispatch::Send { .. }),
        "a finished exploration must leave the engine free for the next round: {next:?}"
    );
}

/// Requirement 14: a request the wire never answered is abandoned
/// when its deadline passes, and counted.
///
/// A request that is never retried in a loop is what keeps the discovery
/// cycle alive when a peer goes silent.
#[test]
fn a_request_the_wire_never_answered_is_abandoned_when_its_deadline_passes() {
    let mesh = mesh();
    let search_key = RouterHash::from_bytes([0x5e; 32]);
    let dispatch = mesh.spine.begin_exploration(
        &mesh.store,
        search_key,
        routing_key_for(&search_key),
        Some(reply_path()),
    );
    let _ = sent(&dispatch);

    // A day is past every legal exploration deadline.
    mesh.spine.advance_time(T0 + 86_400_000);

    assert!(
        !mesh.spine.exploration_in_flight(),
        "an unanswered exploration must be abandoned"
    );
    assert_eq!(
        mesh.spine.counters().explorations_expired,
        1,
        "the abandoned request must be counted"
    );
    let next_key = RouterHash::from_bytes([0x5f; 32]);
    let next = mesh.spine.begin_exploration(
        &mesh.store,
        next_key,
        routing_key_for(&next_key),
        Some(reply_path()),
    );
    assert!(
        matches!(next, DiscoveryDispatch::Send { .. }),
        "an abandoned exploration must leave the engine free: {next:?}"
    );

    // The resolution's own deadline is the lookup policy's total deadline.
    let target = RouterHash::from_bytes([0x11; 32]);
    let dispatch = mesh.spine.begin_peer_resolution(
        &mesh.store,
        target,
        routing_key_for(&target),
        Some(reply_path()),
    );
    let _ = sent(&dispatch);
    assert!(
        mesh.spine.resolution_in_flight(),
        "the resolution is in flight until its reply arrives"
    );
    // The clock has already moved on, so the resolution's own deadline is
    // later than the exploration's was. A second day passes it too.
    mesh.spine.advance_time(T0 + 172_800_000);
    assert!(
        !mesh.spine.resolution_in_flight(),
        "an unanswered resolution must be abandoned"
    );
    assert_eq!(
        mesh.spine.counters().resolutions_expired,
        1,
        "the abandoned request must be counted"
    );
    let again = mesh.spine.begin_peer_resolution(
        &mesh.store,
        RouterHash::from_bytes([0x12; 32]),
        routing_key_for(&RouterHash::from_bytes([0x12; 32])),
        Some(reply_path()),
    );
    assert!(
        matches!(again, DiscoveryDispatch::Send { .. }),
        "an abandoned resolution must leave the engine free: {again:?}"
    );
}

/// A RouterInfo lookup that is answered with closer peers asks the
/// next of those peers instead of repeating the floodfill that referred.
#[test]
fn a_routerinfo_referral_asks_the_next_named_peer() {
    let mesh = mesh();
    let target = mesh.theta;
    let dispatch = mesh.spine.begin_peer_resolution(
        &mesh.store,
        target,
        routing_key_for(&target),
        Some(reply_path()),
    );
    let (first, _) = sent(&dispatch);
    let reply = DatabaseSearchReplyMessage {
        key: *target.as_hash(),
        peer_hashes: vec![*mesh.delta.as_hash()],
        from: *first.as_hash(),
    };
    let followed = mesh
        .spine
        .follow_routerinfo_referral(&mesh.store, &reply, &routing_key_for(&target))
        .expect("the referral belongs to the active resolution");
    let (next, message) = sent(&followed);
    assert_eq!(next, mesh.delta, "the next query asks the named peer");
    assert_ne!(next, first);
    assert_eq!(message.key, *target.as_hash());
    assert_eq!(message.lookup_type, 2);
    assert!(mesh.spine.resolution_in_flight());
    assert!(
        mesh.spine.pending_resolutions().contains(&mesh.delta),
        "a floodfill the referral names and the store does not hold is queued"
    );
    let queued = mesh
        .spine
        .take_dispatch()
        .expect("the next query is waiting for the transport");
    let (queued_peer, _) = sent(&queued);
    assert_eq!(queued_peer, mesh.delta);
}

/// An unanswered RouterInfo lookup gives up that name.
///
/// The name stays out of the queue, so the next cycle resolves a
/// different peer instead of asking the same floodfill again.
#[test]
fn an_unanswered_resolution_drops_the_name_it_was_resolving() {
    let mesh = mesh();
    let search_key = RouterHash::from_bytes([0x5e; 32]);
    let dispatch = mesh.spine.begin_exploration(
        &mesh.store,
        search_key,
        routing_key_for(&search_key),
        Some(reply_path()),
    );
    let _ = sent(&dispatch);
    let reply = DatabaseSearchReplyMessage {
        key: *search_key.as_hash(),
        peer_hashes: vec![*mesh.delta.as_hash(), *mesh.beta.as_hash()],
        from: *mesh.alpha.as_hash(),
    };
    mesh.spine
        .ingest_search_reply(&reply)
        .expect("the exploration reply is ingested");
    assert!(mesh.spine.pending_resolutions().contains(&mesh.delta));
    let resolution = mesh.spine.begin_peer_resolution(
        &mesh.store,
        mesh.delta,
        routing_key_for(&mesh.delta),
        Some(reply_path()),
    );
    let _ = sent(&resolution);
    mesh.spine.advance_time(T0 + 86_400_000);
    assert!(!mesh.spine.resolution_in_flight());
    assert_eq!(mesh.spine.counters().resolutions_expired, 1);
    assert!(
        !mesh.spine.pending_resolutions().contains(&mesh.delta),
        "the unanswered name must leave the queue"
    );
    assert!(
        mesh.spine.pending_resolutions().contains(&mesh.beta),
        "a name that was not being resolved stays queued"
    );
}

/// Requirement 15: a suggestion from a peer the table does not
/// hold with signed evidence is refused.
///
/// A suggestion is never evidence. The table accepts a suggestion only from
/// a peer it already holds with **signed** evidence, so a peer that is
/// merely in the flat store cannot introduce new peers.
///
/// Re-scoped this test. The exploratory request's target now comes
/// from the routing table, so the peer the exploration asks is a peer the
/// table holds — and the scenario this test used to drive, an exploration
/// that asks a peer the table cannot vouch for, is no longer reachable
/// through the public path. The rule is therefore asserted **where it
/// lives**, on the table's own public entry point, and the new structural
/// property is asserted beside it. The rule is also pinned by the table's
/// own unit test and by the structural guard.
#[test]
fn a_suggestion_from_a_peer_the_table_does_not_hold_is_refused() {
    let mesh = mesh();
    let search_key = RouterHash::from_bytes([0x5e; 32]);
    // Beta is in the flat store but **not** in the routing table: it is in
    // the store only, so the table holds no signed evidence for it.
    let dispatch = mesh.spine.begin_exploration(
        &mesh.store,
        search_key,
        routing_key_for(&search_key),
        Some(reply_path()),
    );
    let (peer, _) = sent(&dispatch);
    assert_ne!(
        peer, mesh.beta,
        "the table holds no signed evidence for beta, so the table cannot name it"
    );

    // The rule itself, on the table's public entry point: a suggestion
    // whose source the table cannot vouch for is refused.
    assert_eq!(
        mesh.table.index_suggested(mesh.delta, &mesh.beta),
        Some(i2pr_netdb::TableInsertOutcome::RejectedUnverifiedSource),
        "a suggestion from a peer the table cannot vouch for must be refused"
    );
    assert!(
        mesh.spine.pending_resolutions().is_empty(),
        "a refused suggestion must not be queued for resolution"
    );
}

#[test]
fn a_requested_resolution_is_bounded_and_skips_a_peer_the_store_holds() {
    // A requested target the store already holds is never offered as a
    // lookup target, and is not duplicated.
    {
        let mesh = mesh();
        assert!(mesh.spine.request_resolution(mesh.alpha));
        assert_eq!(mesh.spine.targeted_resolution_target(&mesh.store), None);
        assert_eq!(mesh.spine.pending_resolution_target(&mesh.store), None);
        assert_eq!(mesh.spine.counters().requested_resolutions_queued, 1);
        assert!(mesh.spine.request_resolution(mesh.alpha));
        assert_eq!(mesh.spine.counters().requested_resolutions_queued, 1);
    }

    let mesh = mesh();
    let target = |red: u8| RouterHash::from_bytes([red; 32]);
    let first = target(0xA0);
    assert!(mesh.spine.request_resolution(first));
    assert!(mesh.spine.request_resolution(first));
    assert_eq!(mesh.spine.counters().requested_resolutions_queued, 1);
    assert_eq!(mesh.spine.requested_resolutions().len(), 1);
    assert_eq!(
        mesh.spine.targeted_resolution_target(&mesh.store),
        Some(first)
    );
    let bound = u8::try_from(MAX_REQUESTED_RESOLUTIONS).expect("bound");
    for index in 1_u8..bound {
        assert!(mesh.spine.request_resolution(target(0xA0 + index)));
    }
    assert_eq!(
        mesh.spine.counters().requested_resolutions_queued,
        u64::try_from(MAX_REQUESTED_RESOLUTIONS).expect("bound")
    );
    assert_eq!(
        mesh.spine.requested_resolutions().len(),
        MAX_REQUESTED_RESOLUTIONS
    );
    assert_eq!(
        mesh.spine.requested_resolutions(),
        (0_u8..bound)
            .map(|index| target(0xA0 + index))
            .collect::<Vec<_>>()
    );
    // max+1 is refused and counted; the queue keeps its exact bound.
    assert!(!mesh.spine.request_resolution(target(0xFF)));
    assert_eq!(mesh.spine.counters().requested_resolutions_refused_bound, 1);
    assert_eq!(
        mesh.spine.requested_resolutions().len(),
        MAX_REQUESTED_RESOLUTIONS
    );
}

#[test]
fn a_requested_resolution_starts_ahead_of_an_exploration_named_peer() {
    let mesh = mesh();
    let search_key = RouterHash::from_bytes([0x5e; 32]);
    let dispatch = mesh.spine.begin_exploration(
        &mesh.store,
        search_key,
        routing_key_for(&search_key),
        Some(reply_path()),
    );
    let (asked, _) = sent(&dispatch);
    assert!(mesh.spine.exploration_in_flight());
    let named = RouterHash::from_bytes([0xA2; 32]);
    let reply = DatabaseSearchReplyMessage {
        key: *search_key.as_hash(),
        peer_hashes: vec![*named.as_hash()],
        from: *asked.as_hash(),
    };
    mesh.spine
        .ingest_search_reply(&reply)
        .expect("the exploration reply is ingested");
    assert!(mesh.spine.pending_resolutions().contains(&named));
    assert!(!mesh.spine.exploration_in_flight());
    // A target already queued by an exploration is not duplicated into
    // the requested queue.
    assert!(mesh.spine.request_resolution(named));
    assert_eq!(mesh.spine.counters().requested_resolutions_queued, 0);
    assert!(mesh.spine.requested_resolutions().is_empty());

    // Start an exploration, then request a helper while it is in flight.
    let second_key = RouterHash::from_bytes([0x5f; 32]);
    let second = mesh.spine.begin_exploration(
        &mesh.store,
        second_key,
        routing_key_for(&second_key),
        Some(reply_path()),
    );
    let _ = sent(&second);
    assert!(mesh.spine.exploration_in_flight());
    let requested = RouterHash::from_bytes([0xA1; 32]);
    assert!(mesh.spine.request_resolution(requested));
    assert_eq!(mesh.spine.counters().requested_resolutions_queued, 1);
    // The requested target is offered before the exploration's named peer.
    assert_eq!(
        mesh.spine.pending_resolution_target(&mesh.store),
        Some(requested)
    );
    assert_eq!(
        mesh.spine.targeted_resolution_target(&mesh.store),
        Some(requested)
    );
    // The requested lookup starts while the exploration stays in flight.
    let resolution = mesh.spine.begin_peer_resolution(
        &mesh.store,
        requested,
        routing_key_for(&requested),
        Some(reply_path()),
    );
    let (_, message) = sent(&resolution);
    assert_eq!(
        message.lookup_type, 2,
        "a requested lookup is RouterInfo-kind"
    );
    assert!(mesh.spine.resolution_in_flight());
    assert!(
        mesh.spine.exploration_in_flight(),
        "the exploration is untouched by the requested resolution"
    );
}

#[test]
fn a_requested_resolution_is_cleared_once_when_it_completes() {
    let mut mesh = mesh();
    mesh.spine.set_routerinfo_now_seconds((T0 / 1000) as u32);
    let target = mesh.theta;
    assert!(mesh.spine.request_resolution(target));
    let dispatch = mesh.spine.begin_peer_resolution(
        &mesh.store,
        target,
        routing_key_for(&target),
        Some(reply_path()),
    );
    let _ = sent(&dispatch);
    assert!(mesh.spine.requested_resolutions().contains(&target));
    let encoded = mesh
        .theta_record
        .encoded(MAX_ROUTER_INFO_BYTES)
        .expect("encode");
    let payload = DeferredPayload::new(gzip(&encoded), MAX_ROUTER_INFO_BYTES).expect("payload");
    let store_message = DatabaseStoreMessage {
        key: *target.as_hash(),
        reply_token: 0,
        reply_tunnel_id: None,
        reply_gateway: None,
        data: DatabaseStoreData::RouterInfoCompressed(payload),
    };
    let outcome = mesh
        .spine
        .ingest_routerinfo_store(&mut mesh.store, &store_message)
        .expect("the answer is ingested");
    assert!(outcome.resolved);
    assert!(!mesh.spine.requested_resolutions().contains(&target));
    assert_eq!(mesh.spine.counters().requested_resolutions_cleared, 1);
}

#[test]
fn a_requested_resolution_is_cleared_once_when_it_expires() {
    let mesh = mesh();
    let target = RouterHash::from_bytes([0xA3; 32]);
    assert!(mesh.spine.request_resolution(target));
    let dispatch = mesh.spine.begin_peer_resolution(
        &mesh.store,
        target,
        routing_key_for(&target),
        Some(reply_path()),
    );
    let _ = sent(&dispatch);
    assert!(mesh.spine.requested_resolutions().contains(&target));
    mesh.spine.advance_time(T0 + 86_400_000);
    assert!(!mesh.spine.resolution_in_flight());
    assert!(!mesh.spine.requested_resolutions().contains(&target));
    assert_eq!(mesh.spine.counters().requested_resolutions_cleared, 1);
    assert_eq!(mesh.spine.counters().resolutions_expired, 1);
}

#[test]
fn a_requested_resolution_is_cleared_once_when_its_start_is_terminal() {
    let mesh = mesh();
    let target = RouterHash::from_bytes([0xA4; 32]);
    assert!(mesh.spine.request_resolution(target));
    let empty = RouterInfoStore::with_config(RouterInfoStoreConfig::new(64, 1 << 20));
    let dispatch = mesh.spine.begin_peer_resolution(
        &empty,
        target,
        routing_key_for(&target),
        Some(reply_path()),
    );
    assert!(matches!(dispatch, DiscoveryDispatch::Terminal { .. }));
    assert!(!mesh.spine.requested_resolutions().contains(&target));
    assert_eq!(mesh.spine.counters().requested_resolutions_cleared, 1);
}

#[test]
fn a_requested_resolution_is_cleared_when_the_referral_walk_drops() {
    let mesh = mesh();
    let target = mesh.theta;
    assert!(mesh.spine.request_resolution(target));
    let mut dispatch = mesh.spine.begin_peer_resolution(
        &mesh.store,
        target,
        routing_key_for(&target),
        Some(reply_path()),
    );
    // Empty referrals walk the bounded candidate list until the policy's
    // attempt budget ends, and that terminal walk drops the name.
    for _ in 0..32 {
        let DiscoveryDispatch::Send { peer, .. } = &dispatch else {
            break;
        };
        let reply = DatabaseSearchReplyMessage {
            key: *target.as_hash(),
            peer_hashes: Vec::new(),
            from: *peer.as_hash(),
        };
        let Some(next) =
            mesh.spine
                .follow_routerinfo_referral(&mesh.store, &reply, &routing_key_for(&target))
        else {
            panic!("the reply belongs to the active walk");
        };
        dispatch = next;
    }
    assert!(
        matches!(dispatch, DiscoveryDispatch::Terminal { .. }),
        "the bounded walk must reach a terminal state: {dispatch:?}"
    );
    assert!(!mesh.spine.resolution_in_flight());
    assert!(!mesh.spine.requested_resolutions().contains(&target));
    assert_eq!(mesh.spine.counters().requested_resolutions_cleared, 1);
}

/// ADR 0052: with no reply path and a live-session snapshot, a
/// RouterInfo lookup uses the stock direct shape and carries `from=self`.
#[test]
fn a_direct_routerinfo_lookup_uses_the_stock_direct_shape() {
    let mesh = mesh();
    let local = key_of(&bundle(LOCAL_SEED));
    mesh.spine.set_reply_path(None);
    mesh.spine.set_direct_self_hash(Some(local));
    mesh.spine
        .set_direct_live_sessions(&[mesh.alpha, mesh.beta, mesh.gamma]);
    let target = mesh.theta;
    let dispatch =
        mesh.spine
            .begin_peer_resolution(&mesh.store, target, routing_key_for(&target), None);
    let (peer, message) = sent(&dispatch);

    assert!(
        peer == mesh.alpha || peer == mesh.beta || peer == mesh.gamma,
        "the direct lookup asks an eligible live-session peer"
    );
    assert_eq!(message.lookup_type, 2, "RouterInfo stays wire type 2");
    assert!(
        !message.delivery_flag,
        "a direct lookup has no delivery flag"
    );
    assert_eq!(
        message.reply_tunnel_id, None,
        "a direct lookup has no reply tunnel"
    );
    assert_eq!(
        message.from,
        *local.as_hash(),
        "from must be the router's own hash"
    );
    assert_eq!(message.reply_encryption, i2pr_proto::ReplyEncryption::None);
    assert!(
        matches!(
            dispatch,
            DiscoveryDispatch::Send {
                delivery: DiscoveryDelivery::Direct,
                ..
            }
        ),
        "a direct RouterInfo lookup uses direct delivery: {dispatch:?}"
    );
    assert_eq!(mesh.spine.counters().direct_lookups_started, 1);
    assert_eq!(mesh.spine.counters().resolutions_started, 1);
    assert_eq!(mesh.spine.counters().reply_path_default_lookups, 0);
}

/// ADR 0052: an exploratory lookup with no reply path keeps wire type
/// `3` and uses the stock direct shape; there is no type-2 downgrade.
#[test]
fn a_direct_exploratory_lookup_keeps_wire_type_three() {
    let mesh = mesh();
    let local = key_of(&bundle(LOCAL_SEED));
    mesh.spine.set_reply_path(None);
    mesh.spine.set_direct_self_hash(Some(local));
    mesh.spine
        .set_direct_live_sessions(&[mesh.alpha, mesh.gamma]);
    let search_key = RouterHash::from_bytes([0x5e; 32]);

    let dispatch =
        mesh.spine
            .begin_exploration(&mesh.store, search_key, routing_key_for(&search_key), None);
    let (_peer, message) = sent(&dispatch);

    assert_eq!(message.lookup_type, 3, "Exploratory stays wire type 3");
    assert!(!message.delivery_flag);
    assert_eq!(message.reply_tunnel_id, None);
    assert_eq!(message.from, *local.as_hash());
    assert!(
        matches!(
            dispatch,
            DiscoveryDispatch::Send {
                delivery: DiscoveryDelivery::Direct,
                ..
            }
        ),
        "an exploratory lookup is delivered directly: {dispatch:?}"
    );
    assert_eq!(mesh.spine.counters().direct_lookups_started, 1);
    assert_eq!(mesh.spine.counters().explorations_started, 1);
}

/// ADR 0052 reply-tunnel default: an available reply path always wins,
/// even when a direct eligibility snapshot is present.
#[test]
fn a_reply_path_stays_the_default_even_with_live_sessions() {
    let mesh = mesh();
    let local = key_of(&bundle(LOCAL_SEED));
    mesh.spine.set_direct_self_hash(Some(local));
    mesh.spine
        .set_direct_live_sessions(&[mesh.alpha, mesh.beta, mesh.gamma]);
    let target = mesh.theta;
    let routing_key = routing_key_for(&target);

    let dispatch =
        mesh.spine
            .begin_peer_resolution(&mesh.store, target, routing_key, Some(reply_path()));
    let (_peer, message) = sent(&dispatch);

    assert!(message.delivery_flag, "the reply-tunnel path sets the flag");
    assert_eq!(message.reply_tunnel_id, Some(REPLY_TUNNEL_ID));
    assert!(
        matches!(
            dispatch,
            DiscoveryDispatch::Send {
                delivery: DiscoveryDelivery::OutboundExploratoryTunnel,
                ..
            }
        ),
        "the reply-tunnel path stays the default: {dispatch:?}"
    );
    assert_eq!(mesh.spine.counters().reply_path_default_lookups, 1);
    assert_eq!(mesh.spine.counters().direct_lookups_started, 0);
}

/// ADR 0052: without a live-session snapshot the direct fallback is
/// refused and counted, and the lookup is left free.
#[test]
fn a_direct_lookup_without_a_live_session_is_refused_and_counted() {
    let mesh = mesh();
    let local = key_of(&bundle(LOCAL_SEED));
    mesh.spine.set_reply_path(None);
    mesh.spine.set_direct_self_hash(Some(local));
    let search_key = RouterHash::from_bytes([0x5e; 32]);

    let dispatch =
        mesh.spine
            .begin_exploration(&mesh.store, search_key, routing_key_for(&search_key), None);

    assert!(
        matches!(dispatch, DiscoveryDispatch::NeedsReplyPath { .. }),
        "without a live session the direct fallback is refused: {dispatch:?}"
    );
    assert_eq!(mesh.spine.counters().direct_refused_no_session, 1);
    assert_eq!(mesh.spine.counters().direct_lookups_started, 0);
    assert_eq!(mesh.spine.counters().fell_back_no_reply_path, 1);
    assert!(
        !mesh.spine.exploration_in_flight(),
        "a refused direct lookup must leave the engine free"
    );
}

/// ADR 0052: the live-session snapshot is bounded and deduplicated.
#[test]
fn the_direct_live_session_snapshot_is_bounded_and_deduplicated() {
    let mesh = mesh();
    let mut sessions = Vec::new();
    for index in 0_u32..300 {
        sessions.push(RouterHash::from_bytes([index as u8; 32]));
    }
    sessions.push(mesh.alpha);
    sessions.push(mesh.alpha);
    mesh.spine.set_direct_live_sessions(&sessions);
    assert_eq!(
        mesh.spine.direct_live_session_count(),
        i2pr_netdb::MAX_DIRECT_ELIGIBLE_PEERS,
        "the snapshot is capped at the 256-peer budget"
    );
}

/// ADR 0052: a direct referral rotates to another eligible live-session
/// candidate and deduplicates the tried peer in excluded_peers.
#[test]
fn a_direct_routerinfo_referral_rotates_and_deduplicates_excluded_peers() {
    let mesh = mesh();
    let local = key_of(&bundle(LOCAL_SEED));
    mesh.spine.set_reply_path(None);
    mesh.spine.set_direct_self_hash(Some(local));
    mesh.spine
        .set_direct_live_sessions(&[mesh.alpha, mesh.beta, mesh.gamma]);
    let target = mesh.theta;
    let routing_key = routing_key_for(&target);

    let dispatch = mesh
        .spine
        .begin_peer_resolution(&mesh.store, target, routing_key, None);
    let (first, first_message) = sent(&dispatch);
    assert!(!first_message.delivery_flag);

    let reply = DatabaseSearchReplyMessage {
        key: *target.as_hash(),
        peer_hashes: Vec::new(),
        from: *first.as_hash(),
    };
    let next = mesh
        .spine
        .follow_routerinfo_referral(&mesh.store, &reply, &routing_key)
        .expect("the referral belongs to the active direct lookup");
    let (second, second_message) = sent(&next);

    assert_ne!(second, first, "the direct walk rotates to another peer");
    assert!(!second_message.delivery_flag);
    assert_eq!(second_message.reply_tunnel_id, None);
    assert_eq!(second_message.from, *local.as_hash());
    assert!(matches!(
        next,
        DiscoveryDispatch::Send {
            delivery: DiscoveryDelivery::Direct,
            ..
        }
    ));
    let tried_appearances = second_message
        .excluded_peers
        .iter()
        .filter(|hash| **hash == *first.as_hash())
        .count();
    assert_eq!(
        tried_appearances, 1,
        "the tried peer is deduplicated in excluded_peers"
    );
}

/// ADR 0052: a matching direct RouterInfo reply is validated by the
/// engine, stored, and counted as accepted.
#[test]
fn a_direct_routerinfo_reply_is_validated_and_accepted() {
    let mesh = mesh();
    mesh.spine.set_routerinfo_now_seconds((T0 / 1000) as u32);
    let local = key_of(&bundle(LOCAL_SEED));
    mesh.spine.set_reply_path(None);
    mesh.spine.set_direct_self_hash(Some(local));
    mesh.spine
        .set_direct_live_sessions(&[mesh.alpha, mesh.beta, mesh.gamma]);
    let target = mesh.theta;
    let routing_key = routing_key_for(&target);
    let dispatch = mesh
        .spine
        .begin_peer_resolution(&mesh.store, target, routing_key, None);
    let _ = sent(&dispatch);

    let encoded = mesh
        .theta_record
        .encoded(MAX_ROUTER_INFO_BYTES)
        .expect("encode");
    let payload = DeferredPayload::new(gzip(&encoded), MAX_ROUTER_INFO_BYTES).expect("payload");
    let matching = DatabaseStoreMessage {
        key: *mesh.theta.as_hash(),
        reply_token: 0,
        reply_tunnel_id: None,
        reply_gateway: None,
        data: DatabaseStoreData::RouterInfoCompressed(payload),
    };
    let mut store = mesh.store;
    let outcome = mesh
        .spine
        .ingest_routerinfo_store(&mut store, &matching)
        .expect("the direct reply is ingested");

    assert!(outcome.resolved, "the matching record completes the lookup");
    assert!(store.contains(&mesh.theta));
    assert_eq!(mesh.spine.counters().direct_replies_accepted, 1);
    assert_eq!(mesh.spine.counters().direct_replies_rejected, 0);
    assert_eq!(mesh.spine.counters().records_ingested, 1);
    assert_eq!(mesh.spine.counters().direct_lookups_started, 1);
}
