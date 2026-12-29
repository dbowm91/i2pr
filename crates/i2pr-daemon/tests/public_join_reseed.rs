//! A reseeded floodfill with qualified public SSU2 is the dial candidate.
//! The fixture never opens a socket.

#![forbid(unsafe_code)]

use std::io::Write as _;

use i2pr_crypto::RouterIdentityBundle;
use i2pr_daemon::bootstrap::{Bootstrap, BootstrapPolicy};
use i2pr_daemon::config::{Config, Ssu2QualificationProfile};
use i2pr_daemon::peer_pool::PeerPoolOwner;
use i2pr_daemon::router_i2np::{Ssu2ServiceError, daemon_dial_target_for_profile};
use i2pr_daemon::router_info_publication::{RouterInfoPublicationOwner, RouterInfoPublicationPlan};
use i2pr_netdb::{CONTROLLED_ROUTER_VERSION, LocalRouterInfoBuilder, RouterInfoStoreConfig};
use i2pr_proto::{Date, Hash, Mapping, RouterAddress};
use i2pr_runtime::{
    IntroKey, Ssu2DialTarget, Ssu2DialTargetError, Ssu2PublicKey, Ssu2RouterAddress,
};
use i2pr_transport::PeerId;
use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;

const PUBLIC_HOST: &str = "8.8.8.8";
const PUBLIC_PORT: u16 = 12_345;

#[test]
fn the_controlled_router_version_stays_at_the_specification_floor() {
    assert_eq!(CONTROLLED_ROUTER_VERSION, "0.9.62");
}

#[test]
fn a_documentation_range_literal_is_still_not_public_unicast() {
    let hash = Hash::from_bytes([0x57; 32]);
    let static_key = Ssu2PublicKey::new([0x58; 32]).expect("static key");
    let intro = IntroKey::new([0x59; 32]);
    let documentation: std::net::SocketAddr = "192.0.2.1:1234".parse().expect("address");
    let error = Ssu2DialTarget::new_public(
        PeerId::from_hash(hash),
        hash,
        documentation,
        static_key,
        intro,
    )
    .expect_err("documentation range");
    assert_eq!(error, Ssu2DialTargetError::NotPublicUnicast);
}

#[test]
fn a_reseeded_public_ssu2_floodfill_is_the_only_dial_and_publication_candidate() {
    let now_seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let directory = tempfile::tempdir().expect("temp directory");
    let (bundle, certificate) = signed_bundle(now_seconds, "plan570");
    let signer_path = directory.path().join("signer.der");
    let spare_path = directory.path().join("spare.der");
    std::fs::write(&signer_path, &certificate).expect("signer");
    std::fs::write(&spare_path, &certificate).expect("spare");
    let data_dir = directory.path().join("state");
    let config_text = format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n[reseed]\nenabled = true\nmax_su3_bytes = 1048576\n[[reseed.sources]]\nurl = \"https://one.example/i2pseeds.su3?netid=2\"\nsigner_id = \"plan570\"\ncertificate_path = {:?}\n[[reseed.sources]]\nurl = \"https://two.example/i2pseeds.su3?netid=2\"\nsigner_id = \"plan570-spare\"\ncertificate_path = {:?}\n",
        data_dir.to_string_lossy(),
        signer_path.to_string_lossy(),
        spare_path.to_string_lossy(),
    );
    // The spare source needs its own signer id. The trust set rejects a
    // duplicate signer, so the spare certificate is a second self-signed
    // identity with a distinct common name. Rebuild it.
    let (_spare_bundle, spare_certificate) = signed_bundle(now_seconds, "plan570-spare");
    std::fs::write(&spare_path, spare_certificate).expect("spare certificate");
    let _ = _spare_bundle;
    let config = Config::parse(&config_text).expect("config");
    let identity = {
        let mut rng = ChaCha8Rng::seed_from_u64(0x570);
        RouterIdentityBundle::generate(&mut rng).expect("local identity")
    };
    let builder = LocalRouterInfoBuilder::new(&identity);
    let mut bootstrap = Bootstrap::new(
        RouterInfoStoreConfig::new(config.netdb.max_records, config.netdb.max_encoded_bytes),
        config.reseed.clone(),
    )
    .with_online_reseed_bundle(bundle);
    let report = bootstrap
        .run(
            &data_dir,
            &builder,
            BootstrapPolicy::from_config(&config),
            now_seconds,
        )
        .expect("ingest");
    assert_eq!(
        report.snapshot.record_count, 4,
        "all four fixture records ingest"
    );
    let local_hash = bootstrap.local_hash().expect("local hash");
    let store = bootstrap.store();

    let mut owner = PeerPoolOwner::new(true);
    let planned = owner.plan(store, &local_hash, &[]);
    assert_eq!(planned.len(), 1, "one peer-pool candidate");
    assert_eq!(
        owner.counters().skipped_no_ssu2,
        1,
        "the NTCP2-only floodfill is a counted skip"
    );

    let publication = RouterInfoPublicationOwner::new(local_hash, 60_000);
    let plan = publication.plan(store, Some(b"local-record"));
    let RouterInfoPublicationPlan::Publish { targets, .. } = plan else {
        panic!("the qualified floodfill must be a publication target");
    };
    assert_eq!(
        targets, planned,
        "publication and the pool name the same peer"
    );

    let record = store.get(&planned[0]).expect("candidate record");
    assert_eq!(record.router_info().options().get("netId"), Some("2"));
    assert_eq!(
        record.router_info().options().get("router.version"),
        Some("0.9.62")
    );
    assert!(
        record
            .router_info()
            .options()
            .get("caps")
            .is_some_and(|caps| caps.contains('f'))
    );
    let parsed = record
        .router_info()
        .addresses()
        .iter()
        .find_map(|address| Ssu2RouterAddress::parse(address).ok())
        .expect("qualified SSU2 address");
    let endpoint = parsed.endpoint().expect("endpoint");
    assert_eq!(endpoint.ip().to_string(), PUBLIC_HOST);
    assert_eq!(endpoint.port(), PUBLIC_PORT);
    let static_key = Ssu2PublicKey::new(*parsed.static_public_key().as_bytes()).expect("static");
    let intro = IntroKey::new(*parsed.intro_key().expect("intro").as_bytes());
    let address = std::net::SocketAddr::new(endpoint.ip(), endpoint.port());
    let hash = *planned[0].as_hash();

    let dialed = daemon_dial_target_for_profile(
        hash,
        address,
        static_key,
        intro,
        Ssu2QualificationProfile::ControlledLoopback,
        true,
    )
    .expect("public dial builds a target");
    assert_eq!(dialed.address(), address);
    assert!(
        matches!(
            daemon_dial_target_for_profile(
                hash,
                address,
                static_key,
                intro,
                Ssu2QualificationProfile::ControlledLoopback,
                false,
            ),
            Err(Ssu2ServiceError::ControlledProfile(_))
        ),
        "public_dial false refuses the literal"
    );
    assert!(
        matches!(
            daemon_dial_target_for_profile(
                hash,
                address,
                static_key,
                intro,
                Ssu2QualificationProfile::PrivateLan,
                false,
            ),
            Err(Ssu2ServiceError::ControlledProfile(_))
        ),
        "the private-LAN profile refuses the literal"
    );
}

fn qualified_ssu2(host: &str, port: u16, static_byte: u8, intro_byte: u8) -> RouterAddress {
    let options = Mapping::from_entries(vec![
        ("host".to_owned(), host.to_owned()),
        ("port".to_owned(), port.to_string()),
        ("mtu".to_owned(), "1280".to_owned()),
        ("v".to_owned(), "2".to_owned()),
        ("caps".to_owned(), "4".to_owned()),
        (
            "s".to_owned(),
            i2pr_netdb::encode(&[static_byte; 32]).expect("static"),
        ),
        (
            "i".to_owned(),
            i2pr_netdb::encode(&[intro_byte; 32]).expect("intro"),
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

fn ntcp2_only() -> RouterAddress {
    let options = Mapping::from_entries(vec![
        ("host".to_owned(), "8.8.4.4".to_owned()),
        ("port".to_owned(), "1234".to_owned()),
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

struct FixtureRecord {
    seed: u64,
    version: &'static str,
    net_id: &'static str,
    addresses: Vec<RouterAddress>,
}

fn signed_bundle(now_seconds: u64, signer_id: &str) -> (Vec<u8>, Vec<u8>) {
    use sad_rsa::pkcs8::EncodePrivateKey;
    use sad_rsa::rand_core::SeedableRng as _;

    let mut rng = rand_chacha_10::ChaCha8Rng::seed_from_u64(0x570_51A0);
    let private_key = sad_rsa::RsaPrivateKey::new(&mut rng, 4096).expect("RSA-4096");
    let pkcs8 = private_key.to_pkcs8_der().expect("pkcs8");
    let key_der = rustls_pki_types::PrivatePkcs8KeyDer::from(pkcs8.as_bytes());
    let key_pair = rcgen::KeyPair::from_pkcs8_der_and_sign_algo(&key_der, &rcgen::PKCS_RSA_SHA512)
        .expect("rcgen");
    let mut certificate_params = rcgen::CertificateParams::new(Vec::new()).expect("params");
    certificate_params
        .distinguished_name
        .push(rcgen::DnType::CommonName, signer_id);
    let certificate = certificate_params
        .self_signed(&key_pair)
        .expect("certificate");

    let records = [
        FixtureRecord {
            seed: 0x570_0001,
            version: "0.9.62",
            net_id: "2",
            addresses: vec![qualified_ssu2(PUBLIC_HOST, PUBLIC_PORT, 0x11, 0x22)],
        },
        FixtureRecord {
            seed: 0x570_0002,
            version: "0.9.62",
            net_id: "2",
            addresses: vec![ntcp2_only()],
        },
        FixtureRecord {
            seed: 0x570_0003,
            version: "0.9.61",
            net_id: "2",
            addresses: vec![qualified_ssu2("1.1.1.1", 12_345, 0x33, 0x44)],
        },
        FixtureRecord {
            seed: 0x570_0004,
            version: "0.9.62",
            net_id: "7",
            addresses: vec![qualified_ssu2("9.9.9.9", 12_345, 0x55, 0x66)],
        },
    ];
    let mut archive = Vec::new();
    {
        let cursor = std::io::Cursor::new(&mut archive);
        let mut zip = zip::ZipWriter::new(cursor);
        let options: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let published = Date::from_millis(now_seconds.saturating_mul(1000));
        for record in &records {
            let mut identity_rng = ChaCha8Rng::seed_from_u64(record.seed);
            let identity = RouterIdentityBundle::generate(&mut identity_rng).expect("identity");
            let mut router_options = Mapping::builder();
            router_options
                .insert("caps".to_owned(), "f".to_owned())
                .unwrap();
            router_options
                .insert("netId".to_owned(), record.net_id.to_owned())
                .unwrap();
            router_options
                .insert("router.version".to_owned(), record.version.to_owned())
                .unwrap();
            let info = identity
                .sign_router_info(
                    published,
                    record.addresses.clone(),
                    Vec::new(),
                    router_options.build().unwrap(),
                )
                .expect("sign");
            let hash = i2pr_netdb::router_hash(info.router_identity()).expect("hash");
            let name = format!(
                "routerInfo-{}.dat",
                i2pr_netdb::encode(hash.as_bytes()).expect("name")
            );
            let bytes = info
                .encode_to_vec(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
                .expect("encode");
            zip.start_file(name, options).expect("start");
            zip.write_all(&bytes).expect("write");
        }
        zip.finish().expect("zip");
    }

    let signature_length = 512_usize;
    let version = now_seconds.to_string();
    let mut padded_version = [0_u8; 16];
    padded_version[..version.len()].copy_from_slice(version.as_bytes());
    let mut su3 = Vec::new();
    su3.extend_from_slice(b"I2Psu3");
    su3.extend_from_slice(&[0, 0]);
    su3.extend_from_slice(&6_u16.to_be_bytes());
    su3.extend_from_slice(&(signature_length as u16).to_be_bytes());
    su3.extend_from_slice(&[0, 16, 0, signer_id.len() as u8]);
    su3.extend_from_slice(&(archive.len() as u64).to_be_bytes());
    su3.extend_from_slice(&[0, 0, 0, 3]);
    su3.extend_from_slice(&[0; 12]);
    su3.extend_from_slice(&padded_version);
    su3.extend_from_slice(signer_id.as_bytes());
    su3.extend_from_slice(&archive);
    let signature = i2pr_su3::sign_rsa_sha512(&private_key, &su3).expect("SU3 signature");
    assert_eq!(signature.len(), signature_length);
    su3.extend_from_slice(&signature);
    (su3, certificate.der().to_vec())
}
