//! Public NTCP2 dial admission — parsed RouterInfo fixtures only; no sockets.

#![forbid(unsafe_code)]

use i2pr_crypto::RouterIdentityBundle;
use i2pr_daemon::ssu2_admission::{
    Ntcp2DialSkipReason, admit_ntcp2_dial_target, admit_ntcp2_dial_targets, admit_ssu2_dial_targets,
};
use i2pr_netdb::{RouterHash, RouterInfoStore, RouterInfoStoreConfig, ValidationContext};
use i2pr_proto::{Date, Mapping, RouterAddress};
use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

const AT_FLOOR_VERSION: &str = "0.9.62";
const ROUTABLE_HOST: &str = "8.8.8.8";
const PUBLIC_PORT: u16 = 12_345;

fn identity(seed: u64) -> RouterIdentityBundle {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    RouterIdentityBundle::generate(&mut rng).expect("identity")
}

fn qualified_ssu2(host: &str, port: u16) -> RouterAddress {
    let options = Mapping::from_entries(vec![
        ("host".to_owned(), host.to_owned()),
        ("port".to_owned(), port.to_string()),
        ("mtu".to_owned(), "1280".to_owned()),
        ("v".to_owned(), "2".to_owned()),
        ("caps".to_owned(), "4".to_owned()),
        (
            "s".to_owned(),
            i2pr_netdb::encode(&[0x31; 32]).expect("static"),
        ),
        (
            "i".to_owned(),
            i2pr_netdb::encode(&[0x32; 32]).expect("intro"),
        ),
    ])
    .expect("options");
    RouterAddress::new(
        10,
        Date::from_millis(9_999_999_999_999),
        "SSU2".to_owned(),
        options,
    )
    .expect("address")
}

fn published_ntcp2(host: &str, port: u16) -> RouterAddress {
    let options = Mapping::from_entries(vec![
        ("host".to_owned(), host.to_owned()),
        ("port".to_owned(), port.to_string()),
        ("v".to_owned(), "2".to_owned()),
        (
            "s".to_owned(),
            i2pr_netdb::encode(&[0x41; 32]).expect("static"),
        ),
        ("i".to_owned(), i2pr_netdb::encode(&[0x42; 16]).expect("iv")),
    ])
    .expect("options");
    RouterAddress::new(
        10,
        Date::from_millis(9_999_999_999_999),
        "NTCP2".to_owned(),
        options,
    )
    .expect("address")
}

fn floodfill_record(
    seed: u64,
    version: &str,
    net_id: &str,
    addresses: Vec<RouterAddress>,
) -> (RouterHash, i2pr_netdb::ValidatedRouterInfo) {
    let bundle = identity(seed);
    let mut options = Mapping::builder();
    options
        .insert("caps".to_owned(), "f".to_owned())
        .expect("caps");
    options
        .insert("netId".to_owned(), net_id.to_owned())
        .expect("netId");
    options
        .insert("router.version".to_owned(), version.to_owned())
        .expect("version");
    let published = Date::from_millis(1_700_000_000_000);
    let info = bundle
        .sign_router_info(
            published,
            addresses,
            Vec::new(),
            options.build().expect("options"),
        )
        .expect("sign");
    let hash = i2pr_netdb::router_hash(info.router_identity()).expect("hash");
    let validated = i2pr_netdb::ValidatedRouterInfo::from_router_info(
        info,
        None,
        ValidationContext::new(published),
    )
    .expect("validate");
    (hash, validated)
}

fn store_with(records: Vec<(RouterHash, i2pr_netdb::ValidatedRouterInfo)>) -> RouterInfoStore {
    let mut store = RouterInfoStore::with_config(RouterInfoStoreConfig::default());
    for (_hash, record) in records {
        store.insert(record);
    }
    store
}

#[test]
fn a_dual_address_floodfill_is_admitted_by_both_families() {
    let addresses = vec![
        qualified_ssu2(ROUTABLE_HOST, PUBLIC_PORT),
        published_ntcp2(ROUTABLE_HOST, PUBLIC_PORT + 1),
    ];
    let (hash, record) = floodfill_record(0x580_0001, AT_FLOOR_VERSION, "2", addresses);
    let store = store_with(vec![(hash, record.clone())]);

    let ssu2 = admit_ssu2_dial_targets(&store, &[hash]);
    assert_eq!(ssu2.targets, vec![hash]);
    assert_eq!(ssu2.skipped_no_ssu2, 0);

    assert_eq!(admit_ntcp2_dial_target(&record, true), Ok(()));
    let ntcp2 = admit_ntcp2_dial_targets(&store, &[hash], true);
    assert_eq!(ntcp2.targets, vec![hash]);
}

#[test]
fn an_ntcp2_only_floodfill_is_skipped_by_ssu2_and_admitted_by_ntcp2() {
    let (hash, record) = floodfill_record(
        0x580_0002,
        AT_FLOOR_VERSION,
        "2",
        vec![published_ntcp2(ROUTABLE_HOST, PUBLIC_PORT)],
    );
    let store = store_with(vec![(hash, record.clone())]);

    let ssu2 = admit_ssu2_dial_targets(&store, &[hash]);
    assert!(ssu2.targets.is_empty());
    assert_eq!(ssu2.skipped_no_ssu2, 1);

    assert_eq!(admit_ntcp2_dial_target(&record, true), Ok(()));
    let ntcp2 = admit_ntcp2_dial_targets(&store, &[hash], true);
    assert_eq!(ntcp2.targets, vec![hash]);
}

#[test]
fn a_private_ntcp2_host_is_skipped_by_public_admission() {
    let (hash, record) = floodfill_record(
        0x580_0003,
        AT_FLOOR_VERSION,
        "2",
        vec![published_ntcp2("192.168.1.50", PUBLIC_PORT)],
    );
    assert_eq!(
        admit_ntcp2_dial_target(&record, true),
        Err(Ntcp2DialSkipReason::HostNotGloballyRoutable)
    );
    let store = store_with(vec![(hash, record)]);
    let ntcp2 = admit_ntcp2_dial_targets(&store, &[hash], true);
    assert!(ntcp2.targets.is_empty());
    assert_eq!(ntcp2.skips.skipped_host_not_globally_routable, 1);
}

#[test]
fn public_dial_false_admits_nobody() {
    let (hash, record) = floodfill_record(
        0x580_0004,
        AT_FLOOR_VERSION,
        "2",
        vec![published_ntcp2(ROUTABLE_HOST, PUBLIC_PORT)],
    );
    assert_eq!(
        admit_ntcp2_dial_target(&record, false),
        Err(Ntcp2DialSkipReason::DialNotGranted)
    );
    let store = store_with(vec![(hash, record)]);
    let ntcp2 = admit_ntcp2_dial_targets(&store, &[hash], false);
    assert!(ntcp2.targets.is_empty());
}

#[test]
fn documentation_hosts_are_not_globally_routable() {
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10)), PUBLIC_PORT);
    assert!(!i2pr_runtime::is_globally_routable_unicast(addr.ip()));
}
