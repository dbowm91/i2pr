//! Candidate V2 signature framing and transcript contract, not a verifier.
//! Existing package verification and launch policy do not accept this format.

use sha2::{Digest, Sha384};

use crate::{MAX_INVENTORY_BYTES, MAX_MANIFEST_BYTES};

pub const ENVELOPE_PATH: &str = "signature-envelope.v2";
pub const VERSION: u16 = 2;
pub const ML_DSA_CONTEXT: &[u8] = b"I2PR-APP-PACKAGE-V2";
const MAGIC: &[u8; 12] = b"I2PRAPP-SIG\0";
const HEADER_BYTES: usize = 24;
const PUBLISHER_DOMAIN: &[u8] = b"I2PR-APP-PUBLISHER-V2\0";
const TRANSCRIPT_DOMAIN: &[u8] = b"I2PR-APP-PACKAGE-V2\0";

/// Parameter sets use FIPS 204 final sizes, not draft Dilithium sizes.
/// IDs belong to this candidate package format, not an external registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    MlDsa65,
    MlDsa87,
}

impl Profile {
    pub const fn wire_id(self) -> u16 {
        match self {
            Self::MlDsa65 => 1,
            Self::MlDsa87 => 2,
        }
    }

    pub const fn public_key_bytes(self) -> usize {
        match self {
            Self::MlDsa65 => 1952,
            Self::MlDsa87 => 2592,
        }
    }

    pub const fn signature_bytes(self) -> usize {
        match self {
            Self::MlDsa65 => 3309,
            Self::MlDsa87 => 4627,
        }
    }
}

pub const MAX_ENVELOPE_BYTES: usize =
    HEADER_BYTES + Profile::MlDsa87.public_key_bytes() + Profile::MlDsa87.signature_bytes();

/// Distinct V2 publisher namespace; never a legacy SHA-256 publisher ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublisherFingerprint([u8; 48]);

impl PublisherFingerprint {
    pub const fn from_bytes(bytes: [u8; 48]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 48] {
        &self.0
    }
}

/// The caller must obtain both fields from trusted policy, never from a
/// candidate package's own unverified metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequiredPublisher {
    pub profile: Profile,
    pub fingerprint: PublisherFingerprint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatError {
    InvalidEnvelope,
    UnsupportedVersion,
    ProfileMismatch,
    InvalidKeyLength,
    InvalidSignatureLength,
    PublisherMismatch,
    MetadataBounds,
}

pub fn publisher_fingerprint(
    profile: Profile,
    public_key: &[u8],
) -> Result<PublisherFingerprint, FormatError> {
    if public_key.len() != profile.public_key_bytes() {
        return Err(FormatError::InvalidKeyLength);
    }
    let mut hash = Sha384::new();
    hash.update(PUBLISHER_DOMAIN);
    hash.update(VERSION.to_be_bytes());
    hash.update(profile.wire_id().to_be_bytes());
    hash.update((profile.public_key_bytes() as u32).to_be_bytes());
    hash.update(public_key);
    Ok(PublisherFingerprint(hash.finalize().into()))
}

fn header(profile: Profile) -> [u8; HEADER_BYTES] {
    let mut bytes = [0; HEADER_BYTES];
    bytes[..12].copy_from_slice(MAGIC);
    bytes[12..14].copy_from_slice(&VERSION.to_be_bytes());
    bytes[14..16].copy_from_slice(&profile.wire_id().to_be_bytes());
    bytes[16..20].copy_from_slice(&(profile.public_key_bytes() as u32).to_be_bytes());
    bytes[20..24].copy_from_slice(&(profile.signature_bytes() as u32).to_be_bytes());
    bytes
}

/// Serializes candidate bytes; no key or signature authenticity is established.
pub fn encode_unverified(
    profile: Profile,
    public_key: &[u8],
    signature: &[u8],
) -> Result<Vec<u8>, FormatError> {
    if public_key.len() != profile.public_key_bytes() {
        return Err(FormatError::InvalidKeyLength);
    }
    if signature.len() != profile.signature_bytes() {
        return Err(FormatError::InvalidSignatureLength);
    }
    let mut result = Vec::with_capacity(HEADER_BYTES + public_key.len() + signature.len());
    result.extend_from_slice(&header(profile));
    result.extend_from_slice(public_key);
    result.extend_from_slice(signature);
    Ok(result)
}

/// Parsed bytes that still require cryptographic verification and trust admission.
/// This type cannot be used as a VerifiedPackage or an InstalledPackage.
pub struct UnverifiedEnvelope<'a> {
    profile: Profile,
    public_key: &'a [u8],
    signature: &'a [u8],
}

impl<'a> UnverifiedEnvelope<'a> {
    pub const fn profile(&self) -> Profile {
        self.profile
    }

    pub const fn public_key(&self) -> &'a [u8] {
        self.public_key
    }

    pub const fn signature(&self) -> &'a [u8] {
        self.signature
    }

    pub fn transcript(&self, manifest: &[u8], inventory: &[u8]) -> Result<Vec<u8>, FormatError> {
        signing_transcript(self.profile, self.public_key, manifest, inventory)
    }
}

/// Strictly parse against the caller-required profile and full publisher pin.
/// No legacy format, alternate parameter set, or trailing bytes are accepted.
pub fn decode_unverified(
    bytes: &[u8],
    required: RequiredPublisher,
) -> Result<UnverifiedEnvelope<'_>, FormatError> {
    if bytes.len() < HEADER_BYTES || bytes.len() > MAX_ENVELOPE_BYTES || &bytes[..12] != MAGIC {
        return Err(FormatError::InvalidEnvelope);
    }
    if u16::from_be_bytes([bytes[12], bytes[13]]) != VERSION {
        return Err(FormatError::UnsupportedVersion);
    }
    if u16::from_be_bytes([bytes[14], bytes[15]]) != required.profile.wire_id() {
        return Err(FormatError::ProfileMismatch);
    }
    let expected_header = header(required.profile);
    if bytes[..HEADER_BYTES] != expected_header {
        return Err(FormatError::InvalidEnvelope);
    }
    let end_key = HEADER_BYTES + required.profile.public_key_bytes();
    if bytes.len() != end_key + required.profile.signature_bytes() {
        return Err(FormatError::InvalidEnvelope);
    }
    let public_key = &bytes[HEADER_BYTES..end_key];
    if publisher_fingerprint(required.profile, public_key)? != required.fingerprint {
        return Err(FormatError::PublisherMismatch);
    }
    Ok(UnverifiedEnvelope {
        profile: required.profile,
        public_key,
        signature: &bytes[end_key..],
    })
}

/// Builds a domain-separated message for pure FIPS 204 ML-DSA using
/// ML_DSA_CONTEXT. This only binds the supplied bounded raw metadata; a
/// future package verifier must also validate its semantic schema and inventory.
pub fn signing_transcript(
    profile: Profile,
    public_key: &[u8],
    manifest: &[u8],
    inventory: &[u8],
) -> Result<Vec<u8>, FormatError> {
    if manifest.is_empty()
        || inventory.is_empty()
        || manifest.len() > MAX_MANIFEST_BYTES
        || inventory.len() > MAX_INVENTORY_BYTES
    {
        return Err(FormatError::MetadataBounds);
    }
    let publisher = publisher_fingerprint(profile, public_key)?;
    let capacity = TRANSCRIPT_DOMAIN.len()
        + HEADER_BYTES
        + public_key.len()
        + publisher.as_bytes().len()
        + 4
        + manifest.len()
        + 4
        + inventory.len();
    let mut result = Vec::with_capacity(capacity);
    result.extend_from_slice(TRANSCRIPT_DOMAIN);
    result.extend_from_slice(&header(profile));
    result.extend_from_slice(public_key);
    result.extend_from_slice(publisher.as_bytes());
    result.extend_from_slice(&(manifest.len() as u32).to_be_bytes());
    result.extend_from_slice(manifest);
    result.extend_from_slice(&(inventory.len() as u32).to_be_bytes());
    result.extend_from_slice(inventory);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(profile: Profile) -> (Vec<u8>, Vec<u8>, RequiredPublisher) {
        let key: Vec<u8> = (0..profile.public_key_bytes())
            .map(|i| (i % 251) as u8)
            .collect();
        let signature = vec![0xa5; profile.signature_bytes()];
        let required = RequiredPublisher {
            profile,
            fingerprint: publisher_fingerprint(profile, &key).unwrap(),
        };
        (key, signature, required)
    }

    #[test]
    fn both_parameter_sets_match_independent_framing_and_transcript_golden() {
        for (profile, fingerprint, transcript_hash) in [
            (
                Profile::MlDsa65,
                "1a13d6b39d52eb5f73e8783050868dbe542980327bfb72a57d5949e02ccf744e2946107c7ebbd11c99c8d837883a1106",
                "50c1c0bb677d8611f31c5119a664cfeb704beecf9e1e1cc5fc72dc569be6bfb6ef8d7d1abf8243ba5bcdccd96e661dea",
            ),
            (
                Profile::MlDsa87,
                "d5a2800ac568a410f533c6c8bf3ce3babac819616d006a86c087fba11c730aff4e88151ad84c1119636945c58714cf2b",
                "9eb0de95cbb800445900546143bdd8d3b055e843173cb88e4c19c7feb0d08f9a74416fd5f041edf4adfee830ec33c1b5",
            ),
        ] {
            let (key, signature, required) = fixture(profile);
            let encoded = encode_unverified(profile, &key, &signature).unwrap();
            let parsed = decode_unverified(&encoded, required).unwrap();
            assert_eq!(parsed.profile(), profile);
            assert_eq!(parsed.public_key(), key);
            assert_eq!(parsed.signature(), signature);
            assert_eq!(crate::hex(required.fingerprint.as_bytes()), fingerprint);
            let manifest = br#"{"schema_version":2,"app_id":"golden.app"}"#;
            let transcript = parsed.transcript(manifest, b"[]").unwrap();
            assert_eq!(
                transcript,
                signing_transcript(profile, &key, manifest, b"[]").unwrap()
            );
            assert_eq!(crate::hex(&Sha384::digest(&transcript)), transcript_hash);
        }
    }

    #[test]
    fn required_profile_and_publisher_cannot_be_reinterpreted() {
        let (key, signature, required) = fixture(Profile::MlDsa87);
        let encoded = encode_unverified(required.profile, &key, &signature).unwrap();
        let (_, _, weaker) = fixture(Profile::MlDsa65);
        assert_eq!(
            decode_unverified(&encoded, weaker).err(),
            Some(FormatError::ProfileMismatch)
        );
        let mut changed_key = encoded.clone();
        changed_key[HEADER_BYTES] ^= 1;
        assert_eq!(
            decode_unverified(&changed_key, required).err(),
            Some(FormatError::PublisherMismatch)
        );
        let mut bad_version = encoded.clone();
        bad_version[13] = 1;
        assert_eq!(
            decode_unverified(&bad_version, required).err(),
            Some(FormatError::UnsupportedVersion)
        );
        let mut unknown_alg = encoded.clone();
        unknown_alg[15] = 255;
        assert_eq!(
            decode_unverified(&unknown_alg, required).err(),
            Some(FormatError::ProfileMismatch)
        );
        assert!(decode_unverified(&[0; 96], required).is_err());
        let mut changed_signature = encoded.clone();
        *changed_signature.last_mut().unwrap() ^= 1;
        // Framing cannot detect a cryptographically invalid signature.
        let parsed = decode_unverified(&changed_signature, required).unwrap();
        assert_ne!(parsed.signature(), signature);
    }

    #[test]
    fn malformed_lengths_trailing_and_truncation_are_rejected() {
        for profile in [Profile::MlDsa65, Profile::MlDsa87] {
            let (key, signature, required) = fixture(profile);
            let encoded = encode_unverified(profile, &key, &signature).unwrap();
            for length in [0, HEADER_BYTES - 1, HEADER_BYTES, encoded.len() - 1] {
                assert!(decode_unverified(&encoded[..length], required).is_err());
            }
            for offset in [16, 20] {
                let mut changed = encoded.clone();
                changed[offset] = 255;
                assert!(decode_unverified(&changed, required).is_err());
            }
            let mut extra = encoded.clone();
            extra.push(0);
            assert!(decode_unverified(&extra, required).is_err());
            assert_eq!(
                encode_unverified(profile, &key[..key.len() - 1], &signature),
                Err(FormatError::InvalidKeyLength)
            );
            assert_eq!(
                encode_unverified(profile, &key, &signature[..signature.len() - 1]),
                Err(FormatError::InvalidSignatureLength)
            );
        }
    }

    #[test]
    fn transcript_separates_metadata_fields_and_bounds_all_inputs() {
        let profile = Profile::MlDsa87;
        let (key, _, _) = fixture(profile);
        let transcript = signing_transcript(profile, &key, b"abc", b"d").unwrap();
        assert_ne!(
            transcript,
            signing_transcript(profile, &key, b"ab", b"cd").unwrap()
        );
        assert_ne!(
            transcript,
            signing_transcript(profile, &key, b"abc", b"e").unwrap()
        );
        let mut changed_key = key.clone();
        changed_key[0] ^= 1;
        assert_ne!(
            transcript,
            signing_transcript(profile, &changed_key, b"abc", b"d").unwrap()
        );
        assert_eq!(
            signing_transcript(profile, &key, &vec![0; MAX_MANIFEST_BYTES + 1], b"[]"),
            Err(FormatError::MetadataBounds)
        );
        assert_eq!(
            signing_transcript(profile, &key, b"{}", &vec![0; MAX_INVENTORY_BYTES + 1]),
            Err(FormatError::MetadataBounds)
        );
        assert_eq!(
            signing_transcript(profile, &key, b"", b"[]"),
            Err(FormatError::MetadataBounds)
        );
        assert!(
            signing_transcript(
                profile,
                &key,
                &vec![0; MAX_MANIFEST_BYTES],
                &vec![0; MAX_INVENTORY_BYTES]
            )
            .is_ok()
        );
    }
}
