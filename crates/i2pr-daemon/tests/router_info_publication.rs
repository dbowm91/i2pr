//! Plan 515 — the lane for the router's own RouterInfo publication.
//!
//! The lane proves the **schedule** and the **plan**:
//!
//! - a publication is due at the schedule's start, and then exactly one
//!   period after the last attempt;
//! - every outcome is counted by its own reason, and a refusal is never
//!   counted as a publication;
//! - the plan names the **closest** eligible floodfills, computed here
//!   from the store's own records rather than read back from the answer;
//! - a publication with no local record, or with no eligible floodfill,
//!   is refused rather than half-performed;
//! - a floodfill that publishes no usable version is never a target,
//!   which is Plan 503's API-version floor holding for the publication.
//!
//! The lane uses the public API only, fixed seeds, an explicit clock, no
//! socket, no environment variable, no `#[ignore]`, and no sleeping.

use i2pr_crypto::RouterIdentityBundle;
use i2pr_daemon::router_info_publication::{
    PUBLICATION_FLOODFILLS, PUBLICATION_INITIAL_INTERVAL_MS, PUBLICATION_INTERVAL_MS,
    RouterInfoPublicationOutcome, RouterInfoPublicationOwner, RouterInfoPublicationPlan,
    RouterInfoPublicationSchedule, record_has_direct_ssu2_address,
    record_has_publishable_direct_address,
};
use i2pr_netdb::{
    RouterHash, RouterInfoStore, RouterInfoStoreConfig, ValidatedRouterInfo, ValidationContext,
    router_hash,
};
use i2pr_proto::{Date, Mapping, RouterAddress};
use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;

/// The deterministic identity seeds of the lane's peers.
const LOCAL_SEED: u64 = 0x5150_0001;
const ALPHA_SEED: u64 = 0x5150_0002;
const BETA_SEED: u64 = 0x5150_0003;
const GAMMA_SEED: u64 = 0x5150_0004;
const DELTA_SEED: u64 = 0x5150_0005;
const THETA_SEED: u64 = 0x5150_0006;

/// The clock the lane runs on, in milliseconds.
const T0: u64 = 1_700_000_000_000;

/// The version a peer publishes when it is eligible for a DSM.
const ELIGIBLE_VERSION: &str = "0.9.62";

/// The lane's own identity.
fn bundle(seed: u64) -> RouterIdentityBundle {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    RouterIdentityBundle::generate(&mut rng).expect("deterministic test identity")
}

/// A loopback SSU2 address the publication admission accepts.
fn qualified_loopback_ssu2() -> RouterAddress {
    let options = Mapping::from_entries(vec![
        ("host".to_owned(), "127.0.0.1".to_owned()),
        ("port".to_owned(), "1701".to_owned()),
        ("mtu".to_owned(), "1280".to_owned()),
        ("v".to_owned(), "2".to_owned()),
        ("caps".to_owned(), "4".to_owned()),
        (
            "s".to_owned(),
            i2pr_netdb::encode(&[0x41; 32]).expect("static key"),
        ),
        (
            "i".to_owned(),
            i2pr_netdb::encode(&[0x42; 32]).expect("intro key"),
        ),
    ])
    .expect("address options");
    RouterAddress::new(
        10,
        Date::from_millis(9_999_999_999_999),
        "SSU2".to_owned(),
        options,
    )
    .expect("address")
}

/// A validated RouterInfo signed by `signer`.
///
/// `version` is the published `router.version`. When it is `None` the
/// record publishes no version at all, which the version gate refuses.
fn validated(signer: &RouterIdentityBundle, version: Option<&str>) -> ValidatedRouterInfo {
    let mut options = Mapping::builder();
    options.insert("caps".to_owned(), "f".to_owned()).unwrap();
    options.insert("netId".to_owned(), "2".to_owned()).unwrap();
    if let Some(version) = version {
        options
            .insert("router.version".to_owned(), version.to_owned())
            .unwrap();
    }
    let published = Date::from_millis(T0);
    let info = signer
        .sign_router_info(
            published,
            vec![qualified_loopback_ssu2()],
            Vec::new(),
            options.build().unwrap(),
        )
        .expect("sign");
    ValidatedRouterInfo::from_router_info(info, None, ValidationContext::new(published))
        .expect("validate")
}

/// The XOR distance between two hashes.
fn xor_distance(left: &RouterHash, right: &RouterHash) -> [u8; 32] {
    let mut distance = [0u8; 32];
    for (index, byte) in distance.iter_mut().enumerate() {
        *byte = left.as_bytes()[index] ^ right.as_bytes()[index];
    }
    distance
}

/// The lane's store: four eligible floodfills, nearest first is the
/// lane's own business, not the store's.
fn store_with_eligible_floodfills() -> (RouterInfoStore, RouterHash) {
    let local = bundle(LOCAL_SEED);
    let local_hash = router_hash(local.identity()).expect("hash");
    let mut store = RouterInfoStore::with_config(RouterInfoStoreConfig::new(64, 1 << 20));
    for seed in [ALPHA_SEED, BETA_SEED, GAMMA_SEED, DELTA_SEED] {
        let peer = bundle(seed);
        let record = validated(&peer, Some(ELIGIBLE_VERSION));
        let _ = store.insert(record);
    }
    (store, local_hash)
}

/// The closest eligible floodfills, computed here from the store.
fn expected_closest(store: &RouterInfoStore, local_hash: &RouterHash) -> Vec<RouterHash> {
    let mut candidates: Vec<(RouterHash, [u8; 32])> = store
        .floodfill_advertisers()
        .map(|record| {
            let key = record.key();
            let distance = xor_distance(&key, local_hash);
            (key, distance)
        })
        .collect();
    candidates.sort_by(|left, right| left.1.cmp(&right.1).then(left.0.cmp(&right.0)));
    candidates
        .into_iter()
        .map(|(key, _)| key)
        .take(PUBLICATION_FLOODFILLS)
        .collect()
}

#[test]
fn the_first_publication_is_due_at_the_schedule_start() {
    let schedule = RouterInfoPublicationSchedule::new(PUBLICATION_INTERVAL_MS);
    assert!(
        schedule.is_due(0),
        "the first publication must be due at the schedule's start"
    );
    assert!(
        schedule.is_due(T0),
        "a schedule that has not run is due whatever the clock says"
    );
}

#[test]
fn a_record_without_a_direct_address_waits_ten_seconds_and_then_returns_to_the_period() {
    let mut schedule = RouterInfoPublicationSchedule::new(PUBLICATION_INTERVAL_MS);
    schedule.note_awaiting_direct_address(T0);
    assert!(schedule.awaiting_direct_address());
    assert!(!schedule.is_due(T0), "noting the wait consumes the attempt");
    assert!(
        !schedule.is_due(T0 + PUBLICATION_INITIAL_INTERVAL_MS - 1),
        "the wait is the full ten seconds"
    );
    assert!(
        schedule.is_due(T0 + PUBLICATION_INITIAL_INTERVAL_MS),
        "the publisher looks again after ten seconds"
    );
    schedule.record(
        T0 + PUBLICATION_INITIAL_INTERVAL_MS,
        RouterInfoPublicationOutcome::Published {
            targets: 3,
            accepted: 3,
            floodfill_prefix: None,
        },
    );
    assert!(
        !schedule.awaiting_direct_address(),
        "a real publication leaves the ten-second wait"
    );
    assert!(
        !schedule.is_due(T0 + PUBLICATION_INITIAL_INTERVAL_MS + PUBLICATION_INITIAL_INTERVAL_MS),
        "after a publication the period is the long interval"
    );
    assert!(schedule.is_due(T0 + PUBLICATION_INITIAL_INTERVAL_MS + PUBLICATION_INTERVAL_MS));
}

#[test]
fn a_direct_ssu2_host_and_port_are_a_direct_address() {
    let signer = bundle(LOCAL_SEED);
    let with_host = validated(&signer, Some(ELIGIBLE_VERSION));
    let encoded = with_host
        .encoded(1 << 20)
        .expect("the addressed record encodes");
    assert!(record_has_direct_ssu2_address(&encoded));
    assert!(
        !record_has_publishable_direct_address(&encoded, false),
        "a loopback host is not published unless the operator publishes the bind"
    );
    assert!(record_has_publishable_direct_address(&encoded, true));
    let global = signer
        .sign_router_info(
            Date::from_millis(T0),
            vec![
                RouterAddress::new(
                    10,
                    Date::from_millis(9_999_999_999_999),
                    "SSU2".to_owned(),
                    Mapping::from_entries(vec![
                        ("host".to_owned(), "8.8.8.8".to_owned()),
                        ("port".to_owned(), "17654".to_owned()),
                    ])
                    .expect("options"),
                )
                .expect("address"),
            ],
            Vec::new(),
            Mapping::builder().build().expect("options"),
        )
        .expect("sign");
    let global = global.encode_to_vec(1 << 20).expect("encode");
    assert!(
        record_has_publishable_direct_address(&global, false),
        "a globally routable host is publishable without publishing the bind"
    );
    let bare = signer
        .sign_router_info(
            Date::from_millis(T0),
            Vec::new(),
            Vec::new(),
            Mapping::builder().build().expect("options"),
        )
        .expect("sign");
    let encoded = bare
        .encode_to_vec(1 << 20)
        .expect("the bare record encodes");
    assert!(!record_has_direct_ssu2_address(&encoded));
    assert!(!record_has_direct_ssu2_address(&[]));
}

#[test]
fn a_publication_is_due_exactly_one_period_after_the_last_attempt() {
    let mut schedule = RouterInfoPublicationSchedule::new(PUBLICATION_INTERVAL_MS);
    schedule.record(
        T0,
        RouterInfoPublicationOutcome::Published {
            targets: 3,
            accepted: 3,
            floodfill_prefix: None,
        },
    );
    assert!(
        !schedule.is_due(T0),
        "the schedule must not be due again immediately"
    );
    assert!(
        !schedule.is_due(T0 + PUBLICATION_INTERVAL_MS - 1),
        "the schedule must not be due before the period elapses"
    );
    assert!(
        schedule.is_due(T0 + PUBLICATION_INTERVAL_MS),
        "the schedule must be due exactly one period after the last attempt"
    );
}

#[test]
fn every_outcome_is_counted_by_its_own_reason() {
    let mut schedule = RouterInfoPublicationSchedule::new(PUBLICATION_INTERVAL_MS);
    let outcomes = [
        RouterInfoPublicationOutcome::Published {
            targets: 3,
            accepted: 2,
            floodfill_prefix: None,
        },
        RouterInfoPublicationOutcome::RefusedNoLocalRecord,
        RouterInfoPublicationOutcome::RefusedNoTarget,
        RouterInfoPublicationOutcome::DeliveryRefused {
            targets: 3,
            floodfill_prefix: None,
        },
        RouterInfoPublicationOutcome::Cancelled,
    ];
    for (index, outcome) in outcomes.iter().enumerate() {
        schedule.record(T0 + index as u64, *outcome);
    }
    let counters = schedule.counters();
    assert_eq!(counters.attempts, 5, "every attempt is counted");
    assert_eq!(counters.published, 1, "one publication succeeded");
    assert_eq!(counters.refused_no_local_record, 1);
    assert_eq!(counters.refused_no_target, 1);
    assert_eq!(counters.deliveries_refused, 1);
    assert_eq!(counters.cancelled, 1);
}

#[test]
fn a_refused_publication_is_never_counted_as_a_publication() {
    let mut schedule = RouterInfoPublicationSchedule::new(PUBLICATION_INTERVAL_MS);
    schedule.record(T0, RouterInfoPublicationOutcome::RefusedNoTarget);
    let counters = schedule.counters();
    assert_eq!(counters.attempts, 1);
    assert_eq!(
        counters.published, 0,
        "a refusal must never be counted as a publication"
    );
    assert_eq!(counters.refused_no_target, 1);
    assert!(
        !RouterInfoPublicationOutcome::RefusedNoTarget.is_published(),
        "a refusal is not a publication"
    );
    assert!(
        RouterInfoPublicationOutcome::Published {
            targets: 1,
            accepted: 1,
            floodfill_prefix: None,
        }
        .is_published(),
        "a publication that reached a peer is a publication"
    );
}

#[test]
fn the_plan_names_the_closest_eligible_floodfills() {
    let (store, local_hash) = store_with_eligible_floodfills();
    let owner = RouterInfoPublicationOwner::new(local_hash, PUBLICATION_INTERVAL_MS);
    let plan = owner.plan(&store, Some(b"router info bytes"));
    let RouterInfoPublicationPlan::Publish { targets, record: _ } = &plan else {
        panic!("the plan must publish when a record and a floodfill exist");
    };
    let expected = expected_closest(&store, &local_hash);
    assert_eq!(
        *targets, expected,
        "the publication must name the closest eligible floodfills"
    );
    assert!(
        targets.len() <= PUBLICATION_FLOODFILLS,
        "the fan-out must stay bounded"
    );
}

#[test]
fn a_publication_without_a_local_record_is_refused() {
    let (store, local_hash) = store_with_eligible_floodfills();
    let owner = RouterInfoPublicationOwner::new(local_hash, PUBLICATION_INTERVAL_MS);
    let plan = owner.plan(&store, None);
    assert_eq!(
        plan.refusal(),
        Some(RouterInfoPublicationOutcome::RefusedNoLocalRecord),
        "a publication with no local record must be refused"
    );
    assert!(plan.targets().is_empty(), "a refused plan names no target");
}

#[test]
fn a_publication_with_no_eligible_floodfill_is_refused() {
    let local = bundle(LOCAL_SEED);
    let local_hash = router_hash(local.identity()).expect("hash");
    let mut store = RouterInfoStore::with_config(RouterInfoStoreConfig::new(64, 1 << 20));
    // A peer that publishes no version is refused by the version gate,
    // so the store holds no eligible floodfill at all.
    let unversioned = bundle(ALPHA_SEED);
    let _ = store.insert(validated(&unversioned, None));
    let owner = RouterInfoPublicationOwner::new(local_hash, PUBLICATION_INTERVAL_MS);
    let plan = owner.plan(&store, Some(b"router info bytes"));
    assert_eq!(
        plan.refusal(),
        Some(RouterInfoPublicationOutcome::RefusedNoTarget),
        "a publication with no eligible floodfill must be refused"
    );
}

#[test]
fn a_floodfill_that_publishes_no_version_is_never_a_target() {
    let (mut store, local_hash) = store_with_eligible_floodfills();
    // A peer that is **not** already in the store: the store keys on the
    // identity, so a second record for the same identity would be
    // refused and the unversioned one would never land.
    let unversioned = bundle(THETA_SEED);
    let _ = store.insert(validated(&unversioned, None));
    let owner = RouterInfoPublicationOwner::new(local_hash, PUBLICATION_INTERVAL_MS);
    let plan = owner.plan(&store, Some(b"router info bytes"));
    let RouterInfoPublicationPlan::Publish { targets, record: _ } = &plan else {
        panic!("the eligible floodfills must still be publishable");
    };
    let unversioned_hash = router_hash(unversioned.identity()).expect("hash");
    assert!(
        !targets.contains(&unversioned_hash),
        "a floodfill that publishes no version must never be a target"
    );
}

#[test]
fn a_confirmed_external_ssu2_host_leaves_the_direct_address_wait() {
    let mut schedule = RouterInfoPublicationSchedule::new(PUBLICATION_INTERVAL_MS);
    schedule.note_awaiting_direct_address(T0);
    let signer = bundle(LOCAL_SEED);
    let external = signer
        .sign_router_info(
            Date::from_millis(T0),
            vec![
                RouterAddress::new(
                    10,
                    Date::from_millis(9_999_999_999_999),
                    "SSU2".to_owned(),
                    Mapping::from_entries(vec![
                        ("host".to_owned(), "8.8.8.8".to_owned()),
                        ("port".to_owned(), "17654".to_owned()),
                        ("v".to_owned(), "2".to_owned()),
                    ])
                    .expect("options"),
                )
                .expect("address"),
            ],
            Vec::new(),
            Mapping::builder().build().expect("options"),
        )
        .expect("sign");
    let encoded = external.encode_to_vec(1 << 20).expect("encode");
    assert!(
        record_has_publishable_direct_address(&encoded, false),
        "the confirmed external host is publishable without publishing the bind"
    );
    schedule.record(
        T0 + PUBLICATION_INITIAL_INTERVAL_MS,
        RouterInfoPublicationOutcome::Published {
            targets: 1,
            accepted: 1,
            floodfill_prefix: Some([0x01, 0x23, 0xab, 0xcd]),
        },
    );
    assert!(
        !schedule.awaiting_direct_address(),
        "a publishable external host leaves the ten-second wait"
    );
    let info = i2pr_proto::RouterInfo::decode(&encoded, 1 << 20).expect("decode");
    let host = info
        .addresses()
        .iter()
        .find(|entry| entry.transport_style() == "SSU2")
        .and_then(|entry| entry.options().get("host"))
        .expect("ssu2 host");
    assert_eq!(host, "8.8.8.8");
}

#[test]
fn a_lan_ssu2_host_stays_behind_the_direct_address_wait() {
    let signer = bundle(LOCAL_SEED);
    let lan = signer
        .sign_router_info(
            Date::from_millis(T0),
            vec![
                RouterAddress::new(
                    10,
                    Date::from_millis(9_999_999_999_999),
                    "SSU2".to_owned(),
                    Mapping::from_entries(vec![
                        ("host".to_owned(), "192.168.182.143".to_owned()),
                        ("port".to_owned(), "17654".to_owned()),
                        ("v".to_owned(), "2".to_owned()),
                    ])
                    .expect("options"),
                )
                .expect("address"),
            ],
            Vec::new(),
            Mapping::builder().build().expect("options"),
        )
        .expect("sign");
    let encoded = lan.encode_to_vec(1 << 20).expect("encode");
    assert!(
        !record_has_publishable_direct_address(&encoded, false),
        "a LAN SSU2 host is not publishable when the bind is unpublished"
    );
    let mut schedule = RouterInfoPublicationSchedule::new(PUBLICATION_INTERVAL_MS);
    schedule.note_awaiting_direct_address(T0);
    assert!(
        schedule.awaiting_direct_address(),
        "a LAN observation keeps the publisher waiting"
    );
}
