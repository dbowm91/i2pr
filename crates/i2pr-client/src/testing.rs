//! Deterministic destination fixtures.
//!
//! Production placeholder established tunnels are forbidden. The
//! helpers below therefore drive the real `i2pr-tunnel` short tunnel-build
//! state machine to `Established` with a deterministic responder and hand back
//! the genuine one-shot [`EstablishedMaterial`]. They exist so unit tests and
//! the integration trajectory exercise the same production seams; they
//! are never used by the destination runtime itself.

use i2pr_proto::{Date, Hash};
use i2pr_tunnel::{
    BuildAttemptId, BuildEvent, BuildOptions, EPHEMERAL_KEY_LEN, EciesX25519BuildCryptography,
    EstablishedMaterial, HopRole, HopSpec, MessageHopProcessor, ShortBuildOutcome, ShortBuildPath,
    ShortBuildStateMachine, ShortResponseCode, TunnelDirection, TunnelId,
};
use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use thiserror::Error;
use zeroize::Zeroizing;

/// Failure of a deterministic established-tunnel fixture.
///
/// The messages match the checks the fixture used to panic on, so a
/// regression still names the step that failed.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum FixtureError {
    /// `seed` wrapped the creator tunnel id through zero.
    #[error("nonzero creator tunnel id")]
    ZeroCreatorTunnelId,
    /// The fixture path failed validation.
    #[error("fixture path is valid")]
    InvalidPath(#[source] Box<i2pr_tunnel::short::ShortBuildConstructionError>),
    /// The short-build state machine rejected `prepare`.
    #[error("prepare")]
    Prepare(#[source] Box<i2pr_tunnel::short::ShortBuildConstructionError>),
    /// The short-build state machine rejected the delivery action.
    #[error("deliver action")]
    DeliverAction(#[source] Box<i2pr_tunnel::short::ShortBuildConstructionError>),
    /// The short-build state machine rejected dispatch.
    #[error("dispatch")]
    Dispatch(#[source] Box<i2pr_tunnel::short::ShortBuildConstructionError>),
    /// `prepare` did not retain a payload.
    #[error("prepared payload")]
    MissingPayload,
    /// A scripted hop rejected the payload.
    #[error("deterministic hop processing")]
    HopProcessing(#[source] Box<i2pr_tunnel::multirecord::MultiRecordError>),
    /// The build-reply event was rejected.
    #[error("build reply")]
    BuildReply(#[source] Box<i2pr_tunnel::short::ShortBuildConstructionError>),
    /// The reply did not reach `Established`.
    #[error("deterministic fixture must reach Established")]
    NotEstablished,
    /// Established material was not available after `Established`.
    #[error("established material")]
    MissingMaterial(#[source] Box<i2pr_tunnel::short::ShortBuildConstructionError>),
}

const FIXTURE_HOP_COUNT: u8 = 2;

/// Deterministic X25519 private key for the fixture hop `index` of the tunnel
/// identified by `seed`.
fn hop_private_key(seed: u64, index: u8) -> [u8; EPHEMERAL_KEY_LEN] {
    let mut bytes = [0_u8; EPHEMERAL_KEY_LEN];
    let mut cursor = (seed as usize)
        .wrapping_mul(31)
        .wrapping_add(index as usize);
    for byte in bytes.iter_mut() {
        cursor = cursor.wrapping_mul(17).wrapping_add(11) % 251;
        *byte = cursor as u8;
    }
    bytes
}

fn hop_public_key(seed: u64, index: u8) -> [u8; EPHEMERAL_KEY_LEN] {
    let secret = x25519_dalek::StaticSecret::from(hop_private_key(seed, index));
    x25519_dalek::PublicKey::from(&secret).to_bytes()
}

fn hop_router_hash(seed: u64, index: u8) -> Hash {
    let mut bytes = [0_u8; 32];
    for (offset, byte) in bytes.iter_mut().enumerate() {
        *byte = index.wrapping_add(offset as u8) ^ (seed as u8).wrapping_add(offset as u8);
    }
    Hash::from_bytes(bytes)
}

/// Builds a deterministic two-hop [`ShortBuildPath`] for the requested
/// direction. Every tunnel identifier is derived from `seed` so two fixtures
/// never collide inside one bounded pool.
pub fn fixture_path(seed: u64, direction: TunnelDirection) -> Result<ShortBuildPath, FixtureError> {
    let mut hops = Vec::new();
    for index in 1..=FIXTURE_HOP_COUNT {
        // The receive id is `0x0010_0000` plus a multiple of `0x100` plus
        // `index`, and `index` is 1 or 2, so the low byte cannot be 0.
        let receive = TunnelId::new(
            0x0010_0000_u32
                .wrapping_add((seed as u32).wrapping_mul(0x100))
                .wrapping_add(u32::from(index)),
        )
        .expect("nonzero receive tunnel id");
        let role = match (direction, index) {
            (TunnelDirection::Inbound, 1) => HopRole::InboundGateway,
            (TunnelDirection::Outbound, value) if value == FIXTURE_HOP_COUNT => {
                HopRole::OutboundEndpoint
            }
            _ => HopRole::Participant,
        };
        hops.push(HopSpec::new(
            hop_router_hash(seed, index),
            hop_public_key(seed, index),
            role,
            receive,
            receive,
        ));
    }
    // Every intermediate hop forwards into the following hop's
    // receive tunnel.
    for index in 0..hops.len().saturating_sub(1) {
        hops[index].next_tunnel = hops[index + 1].receive_tunnel;
    }
    let (originator_hash, outbound_reply_router) = match direction {
        TunnelDirection::Outbound => (None, Some(hop_router_hash(seed, 0xCD))),
        TunnelDirection::Inbound => (Some(hop_router_hash(seed, 0xAB)), None),
    };
    Ok(ShortBuildPath {
        attempt_id: BuildAttemptId::new(seed),
        direction,
        originator_hash,
        outbound_reply_router,
        creator_tunnel_id: TunnelId::new(0x0100_0000_u32.wrapping_add(seed as u32))
            .map_err(|_| FixtureError::ZeroCreatorTunnelId)?,
        hops,
        request_time: Date::from_millis(60_000),
        next_message_id: 0x1234_5678,
        options: BuildOptions::empty(),
    })
}

/// Drives a deterministic short tunnel build to `Established` and returns the
/// genuine [`EstablishedMaterial`] the destination pool consumes.
///
/// # Errors
///
/// Returns [`FixtureError`] when `seed` wraps the creator tunnel id to zero
/// or the short-build trajectory fails to reach `Established`.
pub fn established_material(
    seed: u64,
    direction: TunnelDirection,
) -> Result<EstablishedMaterial, FixtureError> {
    let path = fixture_path(seed, direction)?;
    path.validate()
        .map_err(|error| FixtureError::InvalidPath(Box::new(error)))?;
    let mut machine = ShortBuildStateMachine::new(path, 60_000);
    let mut rng = ChaCha8Rng::seed_from_u64(seed ^ 0x5EED);
    let message = machine
        .prepare(&mut rng)
        .map_err(|error| FixtureError::Prepare(Box::new(error)))?;
    let _action = machine
        .deliver_action(message)
        .map_err(|error| FixtureError::DeliverAction(Box::new(error)))?;
    machine
        .mark_dispatched()
        .map_err(|error| FixtureError::Dispatch(Box::new(error)))?;
    let cryptography = EciesX25519BuildCryptography::new();
    let mut payload = machine
        .last_payload()
        .ok_or(FixtureError::MissingPayload)?
        .to_vec();
    for index in 1..=FIXTURE_HOP_COUNT {
        let (next_payload, _result) = MessageHopProcessor::process_hop(
            &cryptography,
            &payload,
            &hop_private_key(seed, index),
            &hop_router_hash(seed, index),
            ShortResponseCode::Accepted,
            &mut rng,
        )
        .map_err(|error| FixtureError::HopProcessing(Box::new(error)))?;
        payload = next_payload;
    }
    let outcome = machine
        .handle_event(BuildEvent::BuildReply {
            reply: Zeroizing::new(payload),
        })
        .map_err(|error| FixtureError::BuildReply(Box::new(error)))?;
    if !matches!(outcome, Some(ShortBuildOutcome::Established { .. })) {
        return Err(FixtureError::NotEstablished);
    }
    machine
        .take_established_material(0)
        .map_err(|error| FixtureError::MissingMaterial(Box::new(error)))
}

/// Deterministic inbound established material.
///
/// # Errors
///
/// See [`established_material`].
pub fn established_inbound(seed: u64) -> Result<EstablishedMaterial, FixtureError> {
    established_material(seed, TunnelDirection::Inbound)
}

/// Deterministic outbound established material.
///
/// # Errors
///
/// See [`established_material`].
pub fn established_outbound(seed: u64) -> Result<EstablishedMaterial, FixtureError> {
    established_material(seed, TunnelDirection::Outbound)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbound_fixture_produces_real_inbound_material() {
        let material = established_inbound(1).expect("established material");
        assert_eq!(material.direction(), TunnelDirection::Inbound);
        assert_eq!(material.hops().len(), usize::from(FIXTURE_HOP_COUNT));
        assert_eq!(
            material.inbound_gateway().0.hash(),
            hop_router_hash(1, 1),
            "the inbound gateway is the first remote hop"
        );
    }

    #[test]
    fn outbound_fixture_produces_real_outbound_material() {
        let material = established_outbound(2).expect("established material");
        assert_eq!(material.direction(), TunnelDirection::Outbound);
        assert_eq!(material.hops().len(), usize::from(FIXTURE_HOP_COUNT));
    }

    #[test]
    fn distinct_seeds_produce_distinct_gateways_and_tunnel_ids() {
        let first = established_inbound(3).expect("established material");
        let second = established_inbound(4).expect("established material");
        assert_ne!(
            first.inbound_gateway().0.hash(),
            second.inbound_gateway().0.hash()
        );
        assert_ne!(first.creator_tunnel_id(), second.creator_tunnel_id());
    }

    #[test]
    fn creator_tunnel_id_wrap_returns_error() {
        let error = established_inbound(0xFF00_0000).expect_err("wrapped creator id");
        assert!(matches!(error, FixtureError::ZeroCreatorTunnelId));
    }
}
