//! Verification-only legacy I2P signature algorithms.
//!
//! DSA-SHA1 (signing type 0) and ECDSA-SHA256-P256 (signing type 1) are
//! verified here from already-parsed public-key and signature bytes. The
//! generated identity algorithms stay Ed25519 and X25519; nothing in this
//! module signs, generates keys, or imports a key container. The DSA group is
//! the fixed I2P 1024/160 domain both pinned reference routers use.

use dsa::signature::hazmat::PrehashVerifier as DsaPrehashVerifier;
use i2pr_proto::SigningKeyType;
use p256::ecdsa::{Signature as P256Signature, VerifyingKey as P256VerifyingKey};
use sha1::{Digest as _, Sha1};
use sha2::{Digest as _, Sha256};

use crate::CryptoError;

/// The fixed I2P DSA prime `p`, big-endian.
const DSA_P: [u8; 128] = [
    0x9c, 0x05, 0xb2, 0xaa, 0x96, 0x0d, 0x9b, 0x97, 0xb8, 0x93, 0x19, 0x63, 0xc9, 0xcc, 0x9e, 0x8c,
    0x30, 0x26, 0xe9, 0xb8, 0xed, 0x92, 0xfa, 0xd0, 0xa6, 0x9c, 0xc8, 0x86, 0xd5, 0xbf, 0x80, 0x15,
    0xfc, 0xad, 0xae, 0x31, 0xa0, 0xad, 0x18, 0xfa, 0xb3, 0xf0, 0x1b, 0x00, 0xa3, 0x58, 0xde, 0x23,
    0x76, 0x55, 0xc4, 0x96, 0x4a, 0xfa, 0xa2, 0xb3, 0x37, 0xe9, 0x6a, 0xd3, 0x16, 0xb9, 0xfb, 0x1c,
    0xc5, 0x64, 0xb5, 0xae, 0xc5, 0xb6, 0x9a, 0x9f, 0xf6, 0xc3, 0xe4, 0x54, 0x87, 0x07, 0xfe, 0xf8,
    0x50, 0x3d, 0x91, 0xdd, 0x86, 0x02, 0xe8, 0x67, 0xe6, 0xd3, 0x5d, 0x22, 0x35, 0xc1, 0x86, 0x9c,
    0xe2, 0x47, 0x9c, 0x3b, 0x9d, 0x54, 0x01, 0xde, 0x04, 0xe0, 0x72, 0x7f, 0xb3, 0x3d, 0x65, 0x11,
    0x28, 0x5d, 0x4c, 0xf2, 0x95, 0x38, 0xd9, 0xe3, 0xb6, 0x05, 0x1f, 0x5b, 0x22, 0xcc, 0x1c, 0x93,
];

/// The fixed I2P DSA subgroup order `q`, big-endian.
const DSA_Q: [u8; 20] = [
    0xa5, 0xdf, 0xc2, 0x8f, 0xef, 0x4c, 0xa1, 0xe2, 0x86, 0x74, 0x4c, 0xd8, 0xee, 0xd9, 0xd2, 0x9d,
    0x68, 0x40, 0x46, 0xb7,
];

/// The fixed I2P DSA generator `g`, big-endian.
const DSA_G: [u8; 128] = [
    0x0c, 0x1f, 0x4d, 0x27, 0xd4, 0x00, 0x93, 0xb4, 0x29, 0xe9, 0x62, 0xd7, 0x22, 0x38, 0x24, 0xe0,
    0xbb, 0xc4, 0x7e, 0x7c, 0x83, 0x2a, 0x39, 0x23, 0x6f, 0xc6, 0x83, 0xaf, 0x84, 0x88, 0x95, 0x81,
    0x07, 0x5f, 0xf9, 0x08, 0x2e, 0xd3, 0x23, 0x53, 0xd4, 0x37, 0x4d, 0x73, 0x01, 0xcd, 0xa1, 0xd2,
    0x3c, 0x43, 0x1f, 0x46, 0x98, 0x59, 0x9d, 0xda, 0x02, 0x45, 0x18, 0x24, 0xff, 0x36, 0x97, 0x52,
    0x59, 0x36, 0x47, 0xcc, 0x3d, 0xdc, 0x19, 0x7d, 0xe9, 0x85, 0xe4, 0x3d, 0x13, 0x6c, 0xdc, 0xfc,
    0x6b, 0xd5, 0x40, 0x9c, 0xd2, 0xf4, 0x50, 0x82, 0x11, 0x42, 0xa5, 0xe6, 0xf8, 0xeb, 0x1c, 0x3a,
    0xb5, 0xd0, 0x48, 0x4b, 0x81, 0x29, 0xfc, 0xf1, 0x7b, 0xce, 0x4f, 0x7f, 0x33, 0x32, 0x1c, 0x3c,
    0xb3, 0xdb, 0xb1, 0x4a, 0x90, 0x5e, 0x7b, 0x2b, 0x3e, 0x93, 0xbe, 0x47, 0x08, 0xcb, 0xcc, 0x82,
];

const DSA_PUBLIC_KEY_LENGTH: usize = 128;
const DSA_COMPONENT_LENGTH: usize = 20;
const DSA_SIGNATURE_LENGTH: usize = 40;
const DSA_PUBLIC_KEY_BITS: u32 = 1024;
const DSA_Q_BITS: u32 = 160;

const P256_PUBLIC_KEY_LENGTH: usize = 64;
const P256_SIGNATURE_LENGTH: usize = 64;
const P256_UNCOMPRESSED_POINT_LENGTH: usize = 65;
const P256_UNCOMPRESSED_PREFIX: u8 = 0x04;

/// Verifies a legacy signature with the declared public-key algorithm.
///
/// The caller has already checked that the signature's declared type equals
/// the public key's declared type. Types other than DSA-SHA1 and
/// ECDSA-SHA256-P256 return an unsupported-algorithm error.
pub(crate) fn verify_legacy_signature(
    key_type: SigningKeyType,
    public_key: &[u8],
    message: &[u8],
    signature: &[u8],
) -> Result<(), CryptoError> {
    match key_type {
        SigningKeyType::DsaSha1 => verify_dsa_sha1(public_key, message, signature),
        SigningKeyType::EcdsaSha256P256 => verify_ecdsa_p256(public_key, message, signature),
        other => Err(CryptoError::UnsupportedAlgorithm {
            algorithm: other.code(),
            context: "signature verification",
        }),
    }
}

/// Verifies a DSA-SHA1 signature under the fixed I2P 1024/160 group.
///
/// The public key is the 128-byte big-endian `y`; the signature is the
/// 40-byte big-endian `r || s` pair.
fn verify_dsa_sha1(public_key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), CryptoError> {
    let public_bytes: [u8; DSA_PUBLIC_KEY_LENGTH] =
        public_key.try_into().map_err(|_| CryptoError::InvalidKey {
            context: "signing public",
        })?;
    let signature_bytes: [u8; DSA_SIGNATURE_LENGTH] = signature
        .try_into()
        .map_err(|_| CryptoError::InvalidSignature)?;

    let components = dsa_components()?;
    let y = dsa::BoxedUint::from_be_slice(&public_bytes, DSA_PUBLIC_KEY_BITS).map_err(|_| {
        CryptoError::InvalidKey {
            context: "signing public",
        }
    })?;
    let verifying_key =
        dsa::VerifyingKey::from_components(components, y).map_err(|_| CryptoError::InvalidKey {
            context: "signing public",
        })?;

    let r = dsa::BoxedUint::from_be_slice(&signature_bytes[..DSA_COMPONENT_LENGTH], DSA_Q_BITS)
        .map_err(|_| CryptoError::InvalidSignature)?;
    let s = dsa::BoxedUint::from_be_slice(&signature_bytes[DSA_COMPONENT_LENGTH..], DSA_Q_BITS)
        .map_err(|_| CryptoError::InvalidSignature)?;
    let signature = dsa::Signature::from_components(r, s).ok_or(CryptoError::InvalidSignature)?;

    let digest = Sha1::digest(message);
    verifying_key
        .verify_prehash(digest.as_slice(), &signature)
        .map_err(|_| CryptoError::InvalidSignature)
}

fn dsa_components() -> Result<dsa::Components, CryptoError> {
    let p = dsa::BoxedUint::from_be_slice(&DSA_P, DSA_PUBLIC_KEY_BITS).map_err(|_| {
        CryptoError::InvalidKey {
            context: "signing public",
        }
    })?;
    let q =
        dsa::BoxedUint::from_be_slice(&DSA_Q, DSA_Q_BITS).map_err(|_| CryptoError::InvalidKey {
            context: "signing public",
        })?;
    let g = dsa::BoxedUint::from_be_slice(&DSA_G, DSA_PUBLIC_KEY_BITS).map_err(|_| {
        CryptoError::InvalidKey {
            context: "signing public",
        }
    })?;
    dsa::Components::from_components(p, q, g).map_err(|_| CryptoError::InvalidKey {
        context: "signing public",
    })
}

/// Verifies an ECDSA-SHA256-P256 signature.
///
/// The public key is the 64-byte big-endian `x || y` pair, prefixed for
/// the standard uncompressed SEC1 point form; the signature is the 64-byte
/// big-endian `r || s` pair.
fn verify_ecdsa_p256(
    public_key: &[u8],
    message: &[u8],
    signature: &[u8],
) -> Result<(), CryptoError> {
    let public_bytes: [u8; P256_PUBLIC_KEY_LENGTH] =
        public_key.try_into().map_err(|_| CryptoError::InvalidKey {
            context: "signing public",
        })?;
    let signature_bytes: [u8; P256_SIGNATURE_LENGTH] = signature
        .try_into()
        .map_err(|_| CryptoError::InvalidSignature)?;

    let mut point = [0_u8; P256_UNCOMPRESSED_POINT_LENGTH];
    point[0] = P256_UNCOMPRESSED_PREFIX;
    point[1..].copy_from_slice(&public_bytes);
    let verifying_key =
        P256VerifyingKey::from_sec1_bytes(&point).map_err(|_| CryptoError::InvalidKey {
            context: "signing public",
        })?;
    let signature =
        P256Signature::from_slice(&signature_bytes).map_err(|_| CryptoError::InvalidSignature)?;

    let digest = Sha256::digest(message);
    verifying_key
        .verify_prehash(digest.as_slice(), &signature)
        .map_err(|_| CryptoError::InvalidSignature)
}
