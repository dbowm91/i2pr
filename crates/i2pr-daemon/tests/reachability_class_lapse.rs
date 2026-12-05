//! Plan 552 — the publication refusal names the class that lapsed.
//!
//! Plan 550 measured nineteen floodfill withdrawals in ninety-five
//! minutes and could not say **which** corroboration class had gone:
//! the snapshot carried a count, and the withdrawal line carried the
//! categorical reasons. The two candidate causes -- a peer test that
//! stopped arriving versus a validated path that expired -- have
//! opposite remedies, so the count alone was not diagnosable.
//!
//! This lane drives a live loopback SSU2 service into exactly Plan 550's
//! measured shape (the peer-observation class and the peer-test class
//! present, the validated-path class absent), calls the publication
//! gate, and asserts that the refusal line names both the present set
//! and the missing class. It binds loopback only and adds no listener,
//! no task and no timer.

#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex};

use i2pr_crypto::{RouterIdentityBundle, X25519PrivateKey};
use i2pr_daemon::config::Config;
use i2pr_daemon::router_i2np::Ssu2DaemonService;
use i2pr_proto::{Date, Mapping, RouterAddress};
use i2pr_runtime::{
    CancellationToken, ChildFailurePolicy, ChildScope, IntroKey, Ssu2IdentityMaterial,
};
use i2pr_runtime::{PeerTestOutcome, Ssu2Endpoint};
use i2pr_transport::AddressFamily;
use rand_core::{OsRng, TryRngCore};

fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

fn i2p_b64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-~";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let value = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((value >> 18) & 0x3f) as usize] as char);
        out.push(ALPHABET[((value >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((value >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(value & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[derive(Clone)]
struct LogCapture {
    buffer: Arc<Mutex<Vec<u8>>>,
}

impl std::io::Write for LogCapture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.buffer
            .lock()
            .expect("log capture poisoned")
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogCapture {
    type Writer = LogCapture;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

#[tokio::test]
async fn publication_refusal_names_the_lapsed_class() {
    let mut rng = OsRng;
    let bundle = RouterIdentityBundle::generate(&mut rng).expect("identity");
    let static_secret = X25519PrivateKey::generate(&mut rng).expect("static secret");
    let mut intro_bytes = [0_u8; 32];
    loop {
        rng.try_fill_bytes(&mut intro_bytes).expect("rng");
        if intro_bytes.iter().any(|byte| *byte != 0) {
            break;
        }
    }
    let hash = bundle.identity().hash().expect("identity hash");

    let text = "schema_version = 1\n[router]\ndata_dir = \"./state\"\n[ssu2]\nenabled = true\n";
    let config = Config::parse(text).expect("loopback SSU2 config parses");

    let options = Mapping::from_entries(vec![
        ("host".to_string(), "127.0.0.1".to_string()),
        ("port".to_string(), "44001".to_string()),
        ("v".to_string(), "2".to_string()),
        (
            "s".to_string(),
            i2p_b64_encode(&static_secret.public_bytes()),
        ),
        ("i".to_string(), i2p_b64_encode(&intro_bytes)),
    ])
    .expect("address options");
    let address = RouterAddress::new(
        10,
        Date::from_millis(9_999_999_999_999),
        "SSU2".to_string(),
        options,
    )
    .expect("router address");
    let initial = bundle
        .sign_router_info(
            Date::from_millis(wall_ms()),
            vec![address],
            Vec::new(),
            i2pr_netdb::controlled_router_options().expect("controlled options"),
        )
        .expect("sign initial RouterInfo")
        .encode_to_vec(i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES)
        .expect("encode initial RouterInfo");

    let service = Ssu2DaemonService::new(
        &config.ssu2,
        Ssu2IdentityMaterial {
            router_hash: hash,
            static_secret_bytes: *static_secret.secret_bytes(),
            intro_key: IntroKey::new(intro_bytes),
            router_info: initial,
        },
    )
    .expect("daemon service");
    let token = CancellationToken::new();
    let scope = ChildScope::for_test(&token, ChildFailurePolicy::FailParent);
    let handle = service
        .start(&scope, &config.ssu2)
        .await
        .expect("bind loopback socket");

    let family = AddressFamily::Ipv4;
    let endpoint = handle
        .service()
        .bound_peer_test_endpoint(family)
        .expect("bound IPv4 loopback endpoint");

    // Class 0 (the configured bind) is recorded by `start()`; class 3 is
    // this router's own confirmed peer test. Class 2 (a validated path) is
    // deliberately absent -- the exact shape Plan 550 measured, where the
    // state sat at the corroboration floor.
    let state =
        handle
            .service()
            .note_peer_test_outcome(PeerTestOutcome::DirectReachabilityConfirmed {
                family,
                observed: Ssu2Endpoint::new(endpoint.ip(), endpoint.port()).expect("endpoint"),
                evidence_peers: 2,
            });
    let evidence = handle.service().reachability_evidence();
    assert_eq!(
        state,
        i2pr_transport::ReachabilityState::CandidateReachable,
        "two classes must sit exactly at the corroboration floor; mask={} count={}",
        evidence.supporting_classes,
        evidence.corroboration
    );

    let capture = LogCapture {
        buffer: Arc::new(Mutex::new(Vec::new())),
    };
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .finish();
    let _guard = tracing::dispatcher::set_default(&tracing::Dispatch::new(subscriber));

    let refused = handle.service().publication_material(wall_ms());
    assert!(
        refused.is_err(),
        "a snapshot at the corroboration floor must not publish"
    );

    let log = String::from_utf8(capture.buffer.lock().expect("log capture poisoned").clone())
        .expect("log is UTF-8");
    assert!(
        log.contains("publication_material_refused"),
        "the refusal was not reported: {log}"
    );
    assert!(
        log.contains("supporting_class_set=local-configured-bind,peer-test-result"),
        "the present classes were not named: {log}"
    );
    assert!(
        log.contains("missing_classes=") && log.contains("validated-path"),
        "the lapsed class was not named: {log}"
    );
    assert!(
        log.contains("supporting_classes=2"),
        "the count and the set disagree: {log}"
    );
}
