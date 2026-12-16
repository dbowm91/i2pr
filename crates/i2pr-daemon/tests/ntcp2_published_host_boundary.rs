//! The published NTCP2 `host` option names the external host, withholds, or
//! names the private-LAN bind.

#![forbid(unsafe_code)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use i2pr_crypto::{OsRng, RouterIdentityBundle};
use i2pr_daemon::router_i2np::{
    PublishedNtcp2HostPolicy, PublishedNtcp2Outcome, attach_public_ntcp2_address,
    published_ntcp2_address, ssu2_record_names_external_host,
};
use i2pr_storage::{IdentityStore, Ntcp2TransportIdentityMaterial, Ntcp2TransportIdentityStore};
use tempfile::TempDir;

const LAN_BIND: Ipv4Addr = Ipv4Addr::new(192, 168, 182, 143);
const EXTERNAL_HOST: Ipv4Addr = Ipv4Addr::new(8, 8, 8, 8);
const LISTEN_PORT: u16 = 17_654;

struct Keys {
    _directory: TempDir,
    router_hash: [u8; 32],
    transport: Ntcp2TransportIdentityMaterial,
}

fn keys() -> Keys {
    let directory = tempfile::tempdir().expect("temp directory");
    let data_dir = directory.path().join("state");
    std::fs::create_dir(&data_dir).expect("data dir");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&data_dir, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    }
    let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
    IdentityStore::in_data_dir(&data_dir)
        .save(&bundle)
        .expect("identity");
    let router_hash = *bundle.identity().hash().expect("hash").as_bytes();
    let transport = Ntcp2TransportIdentityStore::in_data_dir(&data_dir)
        .load_or_generate(router_hash, &mut OsRng)
        .expect("NTCP2 transport");
    Keys {
        _directory: directory,
        router_hash,
        transport,
    }
}

fn ntcp2_host(address: &i2pr_proto::RouterAddress) -> Option<&str> {
    address.options().get("host").map(|host| host.as_ref())
}

#[test]
fn the_public_path_encodes_the_declared_external_host() {
    let Keys {
        router_hash,
        transport,
        ..
    } = keys();
    let bind = SocketAddr::new(IpAddr::V4(LAN_BIND), LISTEN_PORT);
    let PublishedNtcp2Outcome::Address(address) = published_ntcp2_address(
        bind,
        &router_hash,
        &transport,
        PublishedNtcp2HostPolicy::PublicDeclaredExternal {
            external_ipv4: Some(EXTERNAL_HOST),
        },
        false,
    )
    .expect("address outcome") else {
        panic!("expected a published address");
    };
    assert_eq!(ntcp2_host(&address), Some("8.8.8.8"));
    assert_eq!(
        address.options().get("port"),
        Some(LISTEN_PORT.to_string().as_str())
    );
    assert_ne!(ntcp2_host(&address), Some("192.168.182.143"));
    assert_ne!(ntcp2_host(&address), Some("127.0.0.1"));
}

#[test]
fn the_public_path_without_external_encodes_no_host() {
    let Keys {
        router_hash,
        transport,
        ..
    } = keys();
    let bind = SocketAddr::new(IpAddr::V4(LAN_BIND), LISTEN_PORT);
    assert_eq!(
        published_ntcp2_address(
            bind,
            &router_hash,
            &transport,
            PublishedNtcp2HostPolicy::PublicDeclaredExternal {
                external_ipv4: None
            },
            false,
        )
        .expect("withhold outcome"),
        PublishedNtcp2Outcome::Withheld
    );
}

#[test]
fn pq_hybrid_opt_in_emits_pq_four() {
    let Keys {
        router_hash,
        transport,
        ..
    } = keys();
    let bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 10, 25)), 44_321);
    let PublishedNtcp2Outcome::Address(address) = published_ntcp2_address(
        bind,
        &router_hash,
        &transport,
        PublishedNtcp2HostPolicy::BoundEndpoint,
        true,
    )
    .expect("pq hybrid address") else {
        panic!("expected a published address");
    };
    assert_eq!(address.options().get("pq"), Some("4"));
}

#[test]
fn the_private_lan_path_encodes_the_rfc1918_bind() {
    let Keys {
        router_hash,
        transport,
        ..
    } = keys();
    let bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 10, 25)), 44_321);
    let PublishedNtcp2Outcome::Address(address) = published_ntcp2_address(
        bind,
        &router_hash,
        &transport,
        PublishedNtcp2HostPolicy::BoundEndpoint,
        false,
    )
    .expect("private-LAN address") else {
        panic!("expected a published address");
    };
    assert_eq!(ntcp2_host(&address), Some("192.168.10.25"));
}

#[test]
fn attaching_ntcp2_keeps_the_external_ssu2_host_and_omits_the_bind() {
    let directory = tempfile::tempdir().expect("temp directory");
    let data_dir = directory.path().join("state");
    std::fs::create_dir(&data_dir).expect("data dir");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&data_dir, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    }
    let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
    IdentityStore::in_data_dir(&data_dir)
        .save(&bundle)
        .expect("identity");
    let router_hash = *bundle.identity().hash().expect("hash").as_bytes();
    let transport = Ntcp2TransportIdentityStore::in_data_dir(&data_dir)
        .load_or_generate(router_hash, &mut OsRng)
        .expect("NTCP2 transport");
    let ssu2 = i2pr_proto::RouterAddress::new(
        10,
        i2pr_proto::Date::from_millis(9_999_999_999_999),
        "SSU2".to_owned(),
        i2pr_proto::Mapping::from_entries(vec![
            ("host".to_owned(), EXTERNAL_HOST.to_string()),
            ("port".to_owned(), LISTEN_PORT.to_string()),
            ("v".to_owned(), "2".to_owned()),
        ])
        .expect("ssu2 options"),
    )
    .expect("ssu2 address");
    let info = bundle
        .sign_router_info(
            i2pr_proto::Date::from_millis(1_700_000_000_000),
            vec![ssu2],
            Vec::new(),
            i2pr_proto::Mapping::builder().build().expect("options"),
        )
        .expect("sign");
    let encoded = info
        .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
        .expect("encode");
    assert!(ssu2_record_names_external_host(&encoded, EXTERNAL_HOST));
    let bind = SocketAddr::new(IpAddr::V4(LAN_BIND), LISTEN_PORT);
    let updated = attach_public_ntcp2_address(
        &bundle,
        &encoded,
        bind,
        EXTERNAL_HOST,
        &transport,
        1_700_000_000_000,
    )
    .expect("attach");
    let decoded = i2pr_proto::RouterInfo::decode(&updated, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
        .expect("decode");
    let ntcp2 = decoded
        .addresses()
        .iter()
        .find(|address| address.transport_style() == "NTCP2")
        .expect("ntcp2 address");
    assert_eq!(ntcp2_host(ntcp2), Some("8.8.8.8"));
    assert_eq!(
        ntcp2.options().get("port"),
        Some(LISTEN_PORT.to_string().as_str())
    );
    let ssu2_host = decoded
        .addresses()
        .iter()
        .find(|address| address.transport_style() == "SSU2")
        .and_then(|address| address.options().get("host"));
    assert_eq!(ssu2_host, Some("8.8.8.8"));
    assert!(
        decoded
            .addresses()
            .iter()
            .all(|address| { address.options().get("host") != Some("192.168.182.143") })
    );
}
