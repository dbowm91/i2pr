//! ML-KEM-768 wrapper for Proposal 169 hybrid handshakes.
//!
//! This module is the only place `ml-kem` is named. Callers in
//! `i2pr-proto` and `i2pr-client` use the ECIES transcript in
//! [`crate::ecies`] and never import this crate's KEM types.
//!
//! The primitive is FIPS 203 ML-KEM-768 (RustCrypto `ml-kem`), not
//! CRYSTALS-Kyber round 3. Decapsulation keys zeroize on drop and
//! `Debug` does not print them. Shared secrets are returned in a
//! [`zeroize::Zeroizing`] buffer.

#![forbid(unsafe_code)]

use chacha20::ChaCha20;
use chacha20::cipher::{KeyIvInit, StreamCipher};
use ml_kem::kem::{Decapsulate, Encapsulate, Kem};
use ml_kem::{KeyExport, MlKem768};
use rand_core::TryCryptoRng;
use rand_core10::{Infallible, TryRng};
use zeroize::Zeroizing;

/// ML-KEM-512 encapsulation key length (FIPS 203).
#[allow(dead_code)] // Reserved for SSU2 ML-KEM-512 hybrid handshake (unused in v1).
pub const MLKEM512_ENCAP_KEY_LEN: usize = 800;
/// ML-KEM-512 ciphertext length (FIPS 203).
#[allow(dead_code)] // Reserved for SSU2 ML-KEM-512 hybrid handshake (unused in v1).
pub const MLKEM512_CIPHERTEXT_LEN: usize = 768;
/// ML-KEM-768 encapsulation key length (FIPS 203).
pub const MLKEM768_ENCAP_KEY_LEN: usize = 1184;
/// ML-KEM-768 ciphertext length (FIPS 203).
pub const MLKEM768_CIPHERTEXT_LEN: usize = 1088;
/// ML-KEM shared secret length. Every parameter set returns 32 bytes.
pub const MLKEM768_SHARED_SECRET_LEN: usize = 32;

/// Failures from the ML-KEM wrapper. No key bytes are included.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum MlKemError {
    /// The caller-supplied RNG could not fill a seed.
    #[error("ML-KEM randomness unavailable")]
    RandomnessUnavailable,
    /// An encapsulation key was not a valid ML-KEM-768 key.
    #[error("ML-KEM encapsulation key rejected")]
    RejectedKey,
    /// A ciphertext or shared secret had the wrong length.
    #[error("ML-KEM length mismatch")]
    Length,
}

/// ML-KEM-768 decapsulation key. Not cloneable. `Debug` is redacted.
pub struct MlKem768DecapsulationKey {
    inner: ml_kem::ml_kem_768::DecapsulationKey,
}

impl core::fmt::Debug for MlKem768DecapsulationKey {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("MlKem768DecapsulationKey")
            .finish_non_exhaustive()
    }
}

/// A freshly generated ML-KEM-768 keypair.
pub struct MlKem768Keypair {
    /// Decapsulation key retained by Alice until New Session Reply.
    pub decapsulation_key: MlKem768DecapsulationKey,
    /// Encapsulation key carried inside New Session.
    pub encapsulation_key: [u8; MLKEM768_ENCAP_KEY_LEN],
}

impl core::fmt::Debug for MlKem768Keypair {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("MlKem768Keypair")
            .field("encapsulation_key_len", &self.encapsulation_key.len())
            .finish_non_exhaustive()
    }
}

/// Ciphertext plus the shared secret from encapsulation.
pub struct MlKem768Encapsulation {
    /// Ciphertext carried inside New Session Reply.
    pub ciphertext: [u8; MLKEM768_CIPHERTEXT_LEN],
    /// Shared secret mixed into the Noise chaining key. Zeroizes on drop.
    pub shared_secret: Zeroizing<[u8; MLKEM768_SHARED_SECRET_LEN]>,
}

impl core::fmt::Debug for MlKem768Encapsulation {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("MlKem768Encapsulation")
            .field("ciphertext_len", &self.ciphertext.len())
            .finish_non_exhaustive()
    }
}

struct SeededChaCha {
    cipher: ChaCha20,
}

impl SeededChaCha {
    fn from_caller<R: TryCryptoRng + ?Sized>(rng: &mut R) -> Result<Self, MlKemError> {
        let mut key = Zeroizing::new([0_u8; 32]);
        let mut nonce = Zeroizing::new([0_u8; 12]);
        rng.try_fill_bytes(&mut key[..])
            .map_err(|_| MlKemError::RandomnessUnavailable)?;
        rng.try_fill_bytes(&mut nonce[..])
            .map_err(|_| MlKemError::RandomnessUnavailable)?;
        Ok(Self {
            cipher: ChaCha20::new(key.as_slice().into(), nonce.as_slice().into()),
        })
    }
}

impl TryRng for SeededChaCha {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        let mut bytes = [0_u8; 4];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let mut bytes = [0_u8; 8];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        dst.fill(0);
        self.cipher.apply_keystream(dst);
        Ok(())
    }
}

impl rand_core10::TryCryptoRng for SeededChaCha {}

/// Generates an ML-KEM-768 encapsulation/decapsulation keypair.
pub fn generate_mlkem768<R: TryCryptoRng + ?Sized>(
    rng: &mut R,
) -> Result<MlKem768Keypair, MlKemError> {
    let mut kem_rng = SeededChaCha::from_caller(rng)?;
    let (decapsulation_key, encapsulation_key) = MlKem768::generate_keypair_from_rng(&mut kem_rng);
    let encoded = encapsulation_key.to_bytes();
    if encoded.len() != MLKEM768_ENCAP_KEY_LEN {
        return Err(MlKemError::Length);
    }
    let mut encapsulation_key_bytes = [0_u8; MLKEM768_ENCAP_KEY_LEN];
    encapsulation_key_bytes.copy_from_slice(encoded.as_slice());
    Ok(MlKem768Keypair {
        decapsulation_key: MlKem768DecapsulationKey {
            inner: decapsulation_key,
        },
        encapsulation_key: encapsulation_key_bytes,
    })
}

/// Encapsulates to an ML-KEM-768 encapsulation key.
pub fn encapsulate_mlkem768<R: TryCryptoRng + ?Sized>(
    encapsulation_key: &[u8; MLKEM768_ENCAP_KEY_LEN],
    rng: &mut R,
) -> Result<MlKem768Encapsulation, MlKemError> {
    let encoded =
        ml_kem::Key::<ml_kem::ml_kem_768::EncapsulationKey>::try_from(encapsulation_key.as_slice())
            .map_err(|_| MlKemError::Length)?;
    let parsed =
        ml_kem::ml_kem_768::EncapsulationKey::new(&encoded).map_err(|_| MlKemError::RejectedKey)?;
    let mut kem_rng = SeededChaCha::from_caller(rng)?;
    let (ciphertext, shared) = parsed.encapsulate_with_rng(&mut kem_rng);
    if ciphertext.len() != MLKEM768_CIPHERTEXT_LEN || shared.len() != MLKEM768_SHARED_SECRET_LEN {
        return Err(MlKemError::Length);
    }
    let mut ciphertext_bytes = [0_u8; MLKEM768_CIPHERTEXT_LEN];
    ciphertext_bytes.copy_from_slice(ciphertext.as_slice());
    let mut shared_secret = Zeroizing::new([0_u8; MLKEM768_SHARED_SECRET_LEN]);
    shared_secret.copy_from_slice(shared.as_slice());
    Ok(MlKem768Encapsulation {
        ciphertext: ciphertext_bytes,
        shared_secret,
    })
}

/// ML-KEM-512 decapsulation key. Not cloneable. `Debug` is redacted.
#[allow(dead_code)] // Reserved for SSU2 ML-KEM-512 hybrid handshake (unused in v1).
pub struct MlKem512DecapsulationKey {
    inner: ml_kem::ml_kem_512::DecapsulationKey,
}

impl core::fmt::Debug for MlKem512DecapsulationKey {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("MlKem512DecapsulationKey")
            .finish_non_exhaustive()
    }
}

/// A freshly generated ML-KEM-512 keypair.
#[allow(dead_code)] // Reserved for SSU2 ML-KEM-512 hybrid handshake (unused in v1).
pub struct MlKem512Keypair {
    /// Decapsulation key retained until the peer's ciphertext arrives.
    pub decapsulation_key: MlKem512DecapsulationKey,
    /// Encapsulation key carried in the first hybrid message.
    pub encapsulation_key: [u8; MLKEM512_ENCAP_KEY_LEN],
}

/// Ciphertext plus the shared secret from ML-KEM-512 encapsulation.
#[allow(dead_code)] // Reserved for SSU2 ML-KEM-512 hybrid handshake (unused in v1).
pub struct MlKem512Encapsulation {
    /// Ciphertext carried in the second hybrid message.
    pub ciphertext: [u8; MLKEM512_CIPHERTEXT_LEN],
    /// Shared secret mixed into the Noise chaining key. Zeroizes on drop.
    pub shared_secret: Zeroizing<[u8; MLKEM768_SHARED_SECRET_LEN]>,
}

/// Generates an ML-KEM-512 encapsulation/decapsulation keypair.
#[allow(dead_code)] // Reserved for SSU2 ML-KEM-512 hybrid handshake (unused in v1).
pub fn generate_mlkem512<R: TryCryptoRng + ?Sized>(
    rng: &mut R,
) -> Result<MlKem512Keypair, MlKemError> {
    let mut kem_rng = SeededChaCha::from_caller(rng)?;
    let (decapsulation_key, encapsulation_key) =
        ml_kem::MlKem512::generate_keypair_from_rng(&mut kem_rng);
    let encoded = encapsulation_key.to_bytes();
    if encoded.len() != MLKEM512_ENCAP_KEY_LEN {
        return Err(MlKemError::Length);
    }
    let mut encapsulation_key_bytes = [0_u8; MLKEM512_ENCAP_KEY_LEN];
    encapsulation_key_bytes.copy_from_slice(encoded.as_slice());
    Ok(MlKem512Keypair {
        decapsulation_key: MlKem512DecapsulationKey {
            inner: decapsulation_key,
        },
        encapsulation_key: encapsulation_key_bytes,
    })
}

/// Encapsulates to an ML-KEM-512 encapsulation key.
#[allow(dead_code)] // Reserved for SSU2 ML-KEM-512 hybrid handshake (unused in v1).
pub fn encapsulate_mlkem512<R: TryCryptoRng + ?Sized>(
    encapsulation_key: &[u8; MLKEM512_ENCAP_KEY_LEN],
    rng: &mut R,
) -> Result<MlKem512Encapsulation, MlKemError> {
    let encoded =
        ml_kem::Key::<ml_kem::ml_kem_512::EncapsulationKey>::try_from(encapsulation_key.as_slice())
            .map_err(|_| MlKemError::Length)?;
    let parsed =
        ml_kem::ml_kem_512::EncapsulationKey::new(&encoded).map_err(|_| MlKemError::RejectedKey)?;
    let mut kem_rng = SeededChaCha::from_caller(rng)?;
    let (ciphertext, shared) = parsed.encapsulate_with_rng(&mut kem_rng);
    if ciphertext.len() != MLKEM512_CIPHERTEXT_LEN || shared.len() != MLKEM768_SHARED_SECRET_LEN {
        return Err(MlKemError::Length);
    }
    let mut ciphertext_bytes = [0_u8; MLKEM512_CIPHERTEXT_LEN];
    ciphertext_bytes.copy_from_slice(ciphertext.as_slice());
    let mut shared_secret = Zeroizing::new([0_u8; MLKEM768_SHARED_SECRET_LEN]);
    shared_secret.copy_from_slice(shared.as_slice());
    Ok(MlKem512Encapsulation {
        ciphertext: ciphertext_bytes,
        shared_secret,
    })
}

/// Decapsulates an ML-KEM-512 ciphertext.
#[allow(dead_code)] // Reserved for SSU2 ML-KEM-512 hybrid handshake (unused in v1).
pub fn decapsulate_mlkem512(
    decapsulation_key: &MlKem512DecapsulationKey,
    ciphertext: &[u8; MLKEM512_CIPHERTEXT_LEN],
) -> Result<Zeroizing<[u8; MLKEM768_SHARED_SECRET_LEN]>, MlKemError> {
    let parsed = ml_kem::Ciphertext::<ml_kem::MlKem512>::try_from(ciphertext.as_slice())
        .map_err(|_| MlKemError::Length)?;
    let shared = decapsulation_key.inner.decapsulate(&parsed);
    if shared.len() != MLKEM768_SHARED_SECRET_LEN {
        return Err(MlKemError::Length);
    }
    let mut shared_secret = Zeroizing::new([0_u8; MLKEM768_SHARED_SECRET_LEN]);
    shared_secret.copy_from_slice(shared.as_slice());
    Ok(shared_secret)
}

/// Decapsulates an ML-KEM-768 ciphertext.
///
/// FIPS 203 decapsulation is implicit-rejection: a malformed
/// ciphertext still returns 32 bytes. Handshake authentication is the
/// surrounding AEAD, not this function.
pub fn decapsulate_mlkem768(
    decapsulation_key: &MlKem768DecapsulationKey,
    ciphertext: &[u8; MLKEM768_CIPHERTEXT_LEN],
) -> Result<Zeroizing<[u8; MLKEM768_SHARED_SECRET_LEN]>, MlKemError> {
    let parsed = ml_kem::Ciphertext::<MlKem768>::try_from(ciphertext.as_slice())
        .map_err(|_| MlKemError::Length)?;
    let shared = decapsulation_key.inner.decapsulate(&parsed);
    if shared.len() != MLKEM768_SHARED_SECRET_LEN {
        return Err(MlKemError::Length);
    }
    let mut shared_secret = Zeroizing::new([0_u8; MLKEM768_SHARED_SECRET_LEN]);
    shared_secret.copy_from_slice(shared.as_slice());
    Ok(shared_secret)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::OsRng;

    #[test]
    fn mlkem768_round_trip_lengths() {
        let mut rng = OsRng;
        let keypair = generate_mlkem768(&mut rng).expect("keygen");
        assert_eq!(keypair.encapsulation_key.len(), 1184);
        let encapsulated =
            encapsulate_mlkem768(&keypair.encapsulation_key, &mut rng).expect("encaps");
        assert_eq!(encapsulated.ciphertext.len(), 1088);
        assert_eq!(encapsulated.shared_secret.len(), 32);
        let opened = decapsulate_mlkem768(&keypair.decapsulation_key, &encapsulated.ciphertext)
            .expect("decaps");
        assert_eq!(opened.as_slice(), encapsulated.shared_secret.as_slice());
    }

    #[test]
    fn mlkem512_round_trip_lengths() {
        let mut rng = OsRng;
        let keypair = generate_mlkem512(&mut rng).expect("keygen");
        assert_eq!(keypair.encapsulation_key.len(), MLKEM512_ENCAP_KEY_LEN);
        let encapsulated =
            encapsulate_mlkem512(&keypair.encapsulation_key, &mut rng).expect("encaps");
        assert_eq!(encapsulated.ciphertext.len(), MLKEM512_CIPHERTEXT_LEN);
        assert_eq!(encapsulated.shared_secret.len(), 32);
        let opened = decapsulate_mlkem512(&keypair.decapsulation_key, &encapsulated.ciphertext)
            .expect("decaps");
        assert_eq!(opened.as_slice(), encapsulated.shared_secret.as_slice());
    }
}
