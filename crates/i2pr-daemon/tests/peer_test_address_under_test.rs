//! Alice's peer-test request names the declared external host when
//! `ssu2.external_ipv4` is set, and names the bind when the key is absent.

use i2pr_crypto::{RouterIdentityBundle, X25519PrivateKey};
use i2pr_proto::{Date, Hash, Mapping, RouterAddress};
use i2pr_runtime::{
    IntroKey, Ssu2IdentityMaterial, Ssu2RuntimeConfig, Ssu2RuntimeService,
    constants as ssu2_constants,
};
use rand_core::OsRng;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use i2pr_daemon::peer_test_three_party::address_under_test;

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

struct Keys {
    hash: Hash,
    static_bytes: [u8; 32],
    intro_bytes: [u8; 32],
    router_info: Vec<u8>,
}

fn keys(port: u16) -> Keys {
    let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
    let hash = bundle.identity().hash().expect("hash");
    let static_key = X25519PrivateKey::generate(&mut OsRng).expect("static");
    let static_bytes = *static_key.secret_bytes();
    let intro_bytes = [0x6B_u8; 32];
    let options = Mapping::from_entries(vec![
        ("host".to_string(), "127.0.0.1".to_string()),
        ("port".to_string(), port.to_string()),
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
            Date::from_millis(1),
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
        static_bytes,
        intro_bytes,
        router_info,
    }
}

fn service(external: Option<Ipv4Addr>, bind: SocketAddr) -> Ssu2RuntimeService {
    let material = keys(bind.port());
    let config = Ssu2RuntimeConfig {
        configured_ssu2_port: bind.port(),
        external_ipv4: external,
        ..Ssu2RuntimeConfig::default()
    };
    let service = Ssu2RuntimeService::new(
        config,
        Ssu2IdentityMaterial {
            router_hash: material.hash,
            static_secret_bytes: material.static_bytes,
            intro_key: IntroKey::new(material.intro_bytes),
            router_info: material.router_info,
        },
    )
    .expect("service");
    service.qualification_override_bound_v4(bind);
    service
}

#[test]
fn address_under_test_names_the_declared_external_host() {
    let bind = SocketAddr::from(([192, 168, 182, 143], 17_654));
    let external = Ipv4Addr::new(8, 8, 8, 8);
    let service = service(Some(external), bind);
    let under_test = address_under_test(&service).expect("endpoint");
    assert_eq!(under_test.ip(), IpAddr::V4(external));
    assert_eq!(under_test.port(), 17_654);
    assert_ne!(under_test.ip(), bind.ip(), "must not fall back to the bind");
}

#[test]
fn address_under_test_names_the_bind_when_external_ipv4_is_absent() {
    let bind = SocketAddr::from(([192, 168, 182, 143], 17_654));
    let service = service(None, bind);
    let under_test = address_under_test(&service).expect("endpoint");
    assert_eq!(under_test.ip(), bind.ip());
    assert_eq!(under_test.port(), bind.port());
}
