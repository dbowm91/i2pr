//! Plan 554 lane: the daemon's LOCAL transit consumer.
//!
//! Plan 502 recorded that a LOCAL OBEP delivery action had **no** production
//! consumer, so every one of them fell through to
//! `TransitLiveError::NoLocalConsumer` — one opaque refusal, no counter, and no
//! statement about *why* there was no consumer. This lane measures the consumer
//! that replaces it, and it measures the refusals that remain.
//!
//! The rows are ordered by what they protect:
//!
//! 1. a `DatabaseStore` carrying a `RouterInfo` reaches the router's **own**
//!    validated store (the delivery the composition can actually complete);
//! 2. a repeat is idempotent, not a second insert;
//! 3. a client-owned record class and a malformed envelope are *different*
//!    counted refusals, because they are different facts;
//! 4. the real `TransitLiveOwner` pump reaches the consumer, so the refusal is
//!    gone **because a consumer exists**, not because the gate was removed;
//! 5. an owner with no consumer still refuses with `NoLocalConsumer`, which is
//!    the regression guard for row 4.
//!
//! Every row is deterministic and loopback-only. Nothing here binds a socket,
//! spawns a task, or adds a configuration key.

#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use i2pr_crypto::{OsRng, RouterIdentityBundle};
use i2pr_daemon::bootstrap::Bootstrap;
use i2pr_daemon::router_i2np::{RouterDeliveryService, generate_controlled_identity};
use i2pr_daemon::transit_local::{LocalConsumerCounters, LocalRefusal, TransitLocalConsumer};
use i2pr_daemon::transit_owner::{ObepDeliveryOutcome, TransitLiveError, TransitLiveOwner};
use i2pr_netdb::RouterInfoStoreConfig;
use i2pr_proto::{
    DatabaseStoreData, DatabaseStoreMessage, Date, DeferredPayload, Hash, I2npBody, I2npMessage,
    MAX_COMMON_STRUCTURE_SIZE, MAX_I2NP_PAYLOAD_SIZE, Mapping, RouterInfo,
};
use i2pr_runtime::{CancellationToken, Ssu2RuntimeConfig, Ssu2RuntimeService};
use i2pr_tunnel::{RouterDeliveryAction, RouterDeliveryKind};
use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;

/// Wall-clock milliseconds; the netdb validator never reads the clock itself,
/// so the lane supplies "now" the same way the production consumer does.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// A real bootstrap store, disabled reseed: nothing in this lane reaches the
/// network, and the store is the router's own.
fn bootstrap() -> Arc<Mutex<Bootstrap>> {
    Arc::new(Mutex::new(Bootstrap::new(
        RouterInfoStoreConfig::default(),
        i2pr_daemon::config::ReseedConfig {
            enabled: false,
            max_sources: 0,
            max_su3_bytes: 0,
            sources: Vec::new(),
        },
    )))
}

/// A signed RouterInfo for a deterministic identity, published at
/// `published_ms`. The same `seed` yields the same identity, so two calls
/// differ only in their publication time — which is exactly the fact the
/// store's staleness rule reads.
fn signed_router_info_at(seed: u64, published_ms: u64) -> RouterInfo {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let bundle = RouterIdentityBundle::generate(&mut rng).expect("deterministic identity");
    let mut options = Mapping::builder();
    options
        .insert("caps".to_owned(), "f".to_owned())
        .expect("caps");
    bundle
        .sign_router_info(
            Date::from_millis(published_ms),
            Vec::new(),
            Vec::new(),
            options.build().expect("options"),
        )
        .expect("sign")
}

/// A signed RouterInfo published now.
fn signed_router_info(seed: u64) -> RouterInfo {
    signed_router_info_at(seed, now_ms())
}

/// The store key a RouterInfo's identity derives.
fn router_hash(info: &RouterInfo) -> i2pr_netdb::RouterHash {
    i2pr_netdb::RouterHash::from_bytes(
        *info
            .router_identity()
            .hash()
            .expect("identity hash")
            .as_bytes(),
    )
}

/// Gzips an encoded RouterInfo, exactly as the wire carries it.
fn gzip(encoded: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(encoded).expect("compress");
    encoder.finish().expect("finish")
}

/// A `DatabaseStore`-carrying-RouterInfo envelope for `info`.
fn router_info_store_message(info: &RouterInfo) -> Vec<u8> {
    let encoded = info
        .encode_to_vec(MAX_COMMON_STRUCTURE_SIZE)
        .expect("encode router info");
    let compressed = gzip(&encoded);
    let compressed_len = compressed.len();
    let store = DatabaseStoreMessage {
        key: Hash::from_bytes([0x11; 32]),
        reply_token: 0,
        reply_tunnel_id: None,
        reply_gateway: None,
        data: DatabaseStoreData::RouterInfoCompressed(
            DeferredPayload::new(compressed, compressed_len).expect("bounded payload"),
        ),
    };
    standard_message(I2npBody::DatabaseStore(Box::new(store)))
}

/// A well-formed envelope whose body has no local owner here.
///
/// A `DatabaseSearchReply` is a real, decodable body. It is *not* a malformed
/// envelope and it is *not* a record this consumer owns, which is exactly the
/// distinction the counters have to keep.
fn search_reply_message() -> Vec<u8> {
    standard_message(I2npBody::DatabaseSearchReply(
        i2pr_proto::DatabaseSearchReplyMessage {
            key: Hash::from_bytes([0x22; 32]),
            peer_hashes: Vec::new(),
            from: Hash::from_bytes([0x23; 32]),
        },
    ))
}

fn standard_message(body: I2npBody) -> Vec<u8> {
    I2npMessage::new_standard(0x554, Date::from_millis(now_ms() + 60_000), body)
        .expect("standard envelope")
        .encode_standard_to_vec(MAX_I2NP_PAYLOAD_SIZE)
        .expect("encode")
}

fn local_action(message: Vec<u8>) -> RouterDeliveryAction {
    RouterDeliveryAction {
        target_router: Hash::from_bytes([0x44; 32]),
        kind: RouterDeliveryKind::Local,
        tunnel_id: None,
        message,
        message_id: 0x554,
        expiration_ms: now_ms(),
    }
}

/// A real `TransitLiveOwner`, disabled: no participation, no listener, no task.
fn live_owner() -> TransitLiveOwner<ChaCha8Rng> {
    let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
    let identity =
        generate_controlled_identity(&bundle, "127.0.0.1", 44_002).expect("controlled identity");
    let runtime = Ssu2RuntimeService::new(Ssu2RuntimeConfig::default(), identity).expect("runtime");
    TransitLiveOwner::new_disabled(
        RouterDeliveryService::new(runtime),
        CancellationToken::new(),
        ChaCha8Rng::seed_from_u64(0x554),
    )
}

#[test]
fn plan554_a_routerinfo_store_reaches_the_routers_own_store() {
    let handle = bootstrap();
    let counters = Arc::new(LocalConsumerCounters::default());
    let mut consumer = TransitLocalConsumer::new(Arc::clone(&handle), Arc::clone(&counters));

    let info = signed_router_info(0x554);
    let expected_key = router_hash(&info);
    consumer
        .deliver(&local_action(router_info_store_message(&info)))
        .expect("a RouterInfo store is the record class this consumer owns");

    let counts = counters.snapshot();
    assert_eq!(counts.delivered, 1);
    assert_eq!(counts.inserted, 1);
    assert_eq!(counts.refusals(), 0);
    assert_eq!(counts.store_refused, 0);
    let store = handle
        .lock()
        .expect("store")
        .store()
        .contains(&expected_key);
    assert!(store, "the router's own validated store holds the record");
}

#[test]
fn plan554_a_repeated_delivery_is_idempotent_not_a_second_insert() {
    let handle = bootstrap();
    let counters = Arc::new(LocalConsumerCounters::default());
    let mut consumer = TransitLocalConsumer::new(Arc::clone(&handle), Arc::clone(&counters));

    let info = signed_router_info(0x555);
    let message = router_info_store_message(&info);
    consumer
        .deliver(&local_action(message.clone()))
        .expect("first");
    consumer.deliver(&local_action(message)).expect("second");

    let counts = counters.snapshot();
    assert_eq!(counts.delivered, 2);
    assert_eq!(counts.inserted, 1);
    assert_eq!(counts.idempotent, 1);
    assert_eq!(counts.refusals(), 0);
}

#[test]
fn plan554_a_valid_body_with_no_local_owner_is_a_counted_unsupported_refusal() {
    let handle = bootstrap();
    let counters = Arc::new(LocalConsumerCounters::default());
    let mut consumer = TransitLocalConsumer::new(Arc::clone(&handle), Arc::clone(&counters));

    let error = consumer
        .deliver(&local_action(search_reply_message()))
        .expect_err("a body with no local owner is refused, not silently dropped");
    assert_eq!(error, TransitLiveError::LocalDeliveryFailed);

    let counts = counters.snapshot();
    assert_eq!(counts.delivered, 0);
    assert_eq!(counts.refused_unsupported, 1);
    // The distinctions matter: this is *not* a malformed envelope, and the
    // consumer never silently dropped it.
    assert_eq!(counts.refused_malformed, 0);
    assert_eq!(counts.store_refused, 0);
    assert!(handle.lock().expect("store").store().is_empty());
}

#[test]
fn plan554_garbage_is_a_counted_malformed_refusal() {
    let handle = bootstrap();
    let counters = Arc::new(LocalConsumerCounters::default());
    let mut consumer = TransitLocalConsumer::new(Arc::clone(&handle), Arc::clone(&counters));

    let error = consumer
        .deliver(&local_action(vec![0x02; 16]))
        .expect_err("sixteen bytes are not a standard I2NP envelope");
    assert_eq!(error, TransitLiveError::LocalDeliveryFailed);

    let counts = counters.snapshot();
    assert_eq!(counts.delivered, 0);
    assert_eq!(counts.refused_malformed, 1);
    assert_eq!(counts.refused_unsupported, 0);
    assert_eq!(LocalRefusal::MalformedMessage.label(), "malformed-message");
}

#[test]
fn plan554_the_owner_pump_reaches_the_consumer() {
    let handle = bootstrap();
    let counters = Arc::new(LocalConsumerCounters::default());
    let mut consumer = TransitLocalConsumer::new(Arc::clone(&handle), Arc::clone(&counters));
    let mut owner = live_owner();
    owner.install_local_sink(move |action| consumer.deliver(action));

    let info = signed_router_info(0x556);
    let expected_key = router_hash(&info);
    let action = local_action(router_info_store_message(&info));
    assert_eq!(
        owner
            .deliver_obep_action(&action, 0x554, now_ms())
            .expect("the pump reaches the installed consumer"),
        ObepDeliveryOutcome::LocalOk
    );
    assert!(
        handle
            .lock()
            .expect("store")
            .store()
            .contains(&expected_key),
        "the pump's delivery landed in the router's own store"
    );

    // The same pump now refuses *inside* the consumer, not at the gate: the
    // error is `LocalDeliveryFailed`, never `NoLocalConsumer`.
    let refused = owner.deliver_obep_action(&local_action(vec![0x02; 16]), 0x555, now_ms());
    assert_eq!(refused, Err(TransitLiveError::LocalDeliveryFailed));
    let counts = counters.snapshot();
    assert_eq!(counts.delivered, 1);
    assert_eq!(counts.refused_malformed, 1);
    assert_eq!(counts.refusals(), 1);
}

#[test]
fn plan554_without_an_installed_consumer_the_refusal_is_unchanged() {
    // Regression guard for the row above: Plan 554 installs a consumer, it
    // does not delete the refusal. An owner that never had one installed still
    // says exactly what Plan 502 said.
    let mut owner = live_owner();
    let action = local_action(vec![0x02; 16]);
    assert_eq!(
        owner.deliver_obep_action(&action, 0x554, now_ms()),
        Err(TransitLiveError::NoLocalConsumer)
    );
}

#[test]
fn plan554_a_store_refusal_is_counted_separately_from_a_delivery() {
    // The consumer does its job and the **store** makes a decision. A stale
    // record is delivered (the consumer refused nothing) and refused by the
    // store; the counters keep those two facts apart rather than reporting a
    // delivery as a success the store never made.
    let handle = bootstrap();
    let counters = Arc::new(LocalConsumerCounters::default());
    let mut consumer = TransitLocalConsumer::new(Arc::clone(&handle), Arc::clone(&counters));

    let current = now_ms();
    let newer = signed_router_info_at(0x557, current);
    consumer
        .deliver(&local_action(router_info_store_message(&newer)))
        .expect("first delivery inserts");

    // Same identity, strictly older publication: `StaleReplacement`.
    let older = signed_router_info_at(0x557, current - 60_000);
    consumer
        .deliver(&local_action(router_info_store_message(&older)))
        .expect("the consumer delivered; the store decided");

    let counts = counters.snapshot();
    assert_eq!(counts.delivered, 2);
    assert_eq!(counts.inserted, 1);
    assert_eq!(counts.store_refused, 1);
    assert_eq!(counts.refusals(), 0);
    // The store kept the newer record, not the stale one.
    let key = router_hash(&newer);
    let published = handle
        .lock()
        .expect("store")
        .store()
        .get(&key)
        .expect("record")
        .published()
        .as_millis();
    assert_eq!(published, current);
}
