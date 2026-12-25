//! Inbound Existing Session delivery ordering.
//!
//! Exercises the ECIES destination session manager when authenticated
//! Existing Session messages arrive out of tag order: a tag still in
//! the managed look-ahead window must decrypt even after a higher tag
//! was already opened.

use i2pr_client::{
    DestinationId, EciesOutboundMessage, EciesSessionConfig, EciesSessionError,
    EciesSessionManager, decode_decrypted_payload, encode_garlic_clove_payload,
};
use i2pr_crypto::{BoundNewSessionMessage, ExistingSessionMessage, NewSessionReplyMessage};
use i2pr_proto::{GarlicCloveBlock, GarlicDelivery, MAX_I2NP_PAYLOAD_SIZE};
use rand_chacha::ChaCha8Rng;
use rand_core::{RngCore, SeedableRng};
use zeroize::Zeroizing;

const NOW_SECONDS: u32 = 1_000;

struct TestIdentity {
    id: DestinationId,
    public: [u8; 32],
    secret: [u8; 32],
}

fn identity_with_static(seed: u64) -> TestIdentity {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let mut signing = [0_u8; 32];
    let mut static_secret = [0_u8; 32];
    let mut filler = [0_u8; i2pr_client::DESTINATION_LEGACY_PUBLIC_LENGTH];
    let mut padding = vec![0_u8; i2pr_client::DESTINATION_LEGACY_PADDING_LENGTH];
    rng.fill_bytes(&mut signing);
    rng.fill_bytes(&mut static_secret);
    rng.fill_bytes(&mut filler);
    rng.fill_bytes(&mut padding);
    let identity = i2pr_client::DestinationIdentity::from_private_bytes(
        signing,
        static_secret,
        filler,
        Zeroizing::new(padding),
    )
    .expect("destination identity");
    TestIdentity {
        id: identity.id(),
        public: identity.static_public_bytes(),
        secret: *identity.static_secret_bytes(),
    }
}

fn payload_for(marker: u8) -> Vec<u8> {
    let clove = GarlicCloveBlock {
        delivery: GarlicDelivery::Local,
        message: vec![marker; 12],
    };
    encode_garlic_clove_payload(clove).expect("payload")
}

fn established_pair(
    rng: &mut ChaCha8Rng,
    alice: &TestIdentity,
    bob: &TestIdentity,
) -> (EciesSessionManager, EciesSessionManager) {
    let mut alice_manager = EciesSessionManager::new(EciesSessionConfig::balanced());
    let outbound = alice_manager
        .encrypt_to_remote(
            alice.id,
            &alice.secret,
            &bob.public,
            &bob.public,
            &payload_for(0x01),
            NOW_SECONDS,
            rng,
        )
        .expect("initiate");
    let ns_bytes = match outbound {
        EciesOutboundMessage::NewSession { message } => message
            .encode_to_vec(MAX_I2NP_PAYLOAD_SIZE)
            .expect("encode ns"),
        other => panic!("expected NewSession, got {other:?}"),
    };

    let mut bob_manager = EciesSessionManager::new(EciesSessionConfig::balanced());
    let ns = BoundNewSessionMessage::decode(&ns_bytes, MAX_I2NP_PAYLOAD_SIZE).expect("decode ns");
    let accepted = bob_manager
        .accept_new_session(bob.id, &bob.secret, &bob.public, &ns, NOW_SECONDS)
        .expect("accept ns");
    let reply = bob_manager
        .seal_new_session_reply_for(
            bob.id,
            &bob.secret,
            &accepted.alice_static_public,
            &payload_for(0x02),
            NOW_SECONDS,
            rng,
        )
        .expect("seal reply");
    let reply_bytes = reply
        .message
        .as_ref()
        .expect("classical reply")
        .encode_to_vec(MAX_I2NP_PAYLOAD_SIZE)
        .expect("encode nsr");
    let parsed =
        NewSessionReplyMessage::decode(&reply_bytes, MAX_I2NP_PAYLOAD_SIZE).expect("decode nsr");
    alice_manager
        .accept_new_session_reply(alice.id, &alice.secret, &parsed, NOW_SECONDS)
        .expect("accept reply");

    (alice_manager, bob_manager)
}

fn encrypt_existing(
    manager: &mut EciesSessionManager,
    from: &TestIdentity,
    to: &TestIdentity,
    marker: u8,
    rng: &mut ChaCha8Rng,
) -> ExistingSessionMessage {
    let outbound = manager
        .encrypt_to_remote(
            from.id,
            &from.secret,
            &to.public,
            &to.public,
            &payload_for(marker),
            NOW_SECONDS,
            rng,
        )
        .expect("encrypt existing");
    match outbound {
        EciesOutboundMessage::Existing(message) => {
            let bytes = message
                .encode_to_vec(MAX_I2NP_PAYLOAD_SIZE)
                .expect("encode es");
            ExistingSessionMessage::decode(&bytes, MAX_I2NP_PAYLOAD_SIZE).expect("decode es")
        }
        other => panic!("expected Existing, got {other:?}"),
    }
}

fn accept_marker(manager: &mut EciesSessionManager, message: &ExistingSessionMessage) -> Vec<u8> {
    let accepted = manager
        .accept_existing_session(message)
        .expect("out-of-order existing session must decrypt");
    decode_decrypted_payload(&accepted.payload)
        .expect("clove")
        .message
}

#[test]
fn out_of_order_existing_session_delivery_decrypts_without_panic() {
    let mut rng = ChaCha8Rng::seed_from_u64(0x626_001);
    let alice = identity_with_static(0xC6);
    let bob = identity_with_static(0xD6);
    let (mut alice_manager, mut bob_manager) = established_pair(&mut rng, &alice, &bob);

    let first = encrypt_existing(&mut alice_manager, &alice, &bob, 0x31, &mut rng);
    let second = encrypt_existing(&mut alice_manager, &alice, &bob, 0x32, &mut rng);
    let third = encrypt_existing(&mut alice_manager, &alice, &bob, 0x33, &mut rng);

    // The highest tag of the three arrives first, then the oldest, then
    // the middle one. Every tag is still inside the managed tag window.
    assert_eq!(accept_marker(&mut bob_manager, &third), vec![0x33_u8; 12]);
    assert_eq!(accept_marker(&mut bob_manager, &first), vec![0x31_u8; 12]);
    assert_eq!(accept_marker(&mut bob_manager, &second), vec![0x32_u8; 12]);

    // Out-of-order acceptance must not weaken remove-on-hit replay
    // rejection.
    assert!(matches!(
        bob_manager.accept_existing_session(&first),
        Err(EciesSessionError::UnknownSessionTag)
    ));
}

#[test]
fn skipped_tag_expires_behind_the_bounded_window_without_panic() {
    let mut rng = ChaCha8Rng::seed_from_u64(0x626_002);
    let alice = identity_with_static(0xC7);
    let bob = identity_with_static(0xD7);
    let (mut alice_manager, mut bob_manager) = established_pair(&mut rng, &alice, &bob);

    let skipped = encrypt_existing(&mut alice_manager, &alice, &bob, 0x40, &mut rng);
    let mut messages = Vec::with_capacity(900);
    for marker in 1..=900_u32 {
        messages.push(encrypt_existing(
            &mut alice_manager,
            &alice,
            &bob,
            (marker & 0xFF) as u8,
            &mut rng,
        ));
    }

    // Deliver every message except the first one for 900 steps. The
    // skipped tag must expire behind the trim-behind watermark instead
    // of growing retained keys without bound or panicking later.
    for message in &messages {
        let _ = bob_manager
            .accept_existing_session(message)
            .expect("ordered existing session must decrypt");
    }

    assert!(matches!(
        bob_manager.accept_existing_session(&skipped),
        Err(EciesSessionError::UnknownSessionTag)
    ));
}
