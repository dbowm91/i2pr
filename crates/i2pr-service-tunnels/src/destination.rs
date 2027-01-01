//! Destination reference policy.
//!
//! Structural parsing and validation only. No DNS lookup, no
//! filesystem lookup, no network lookup, and no implicit clearnet
//! fallback. Resolution of a validated reference to a LeaseSet or a
//! remote runtime remains a daemon/client composition operation.

#![forbid(unsafe_code)]

use base64ct::{Base64, Encoding as _};
use i2pr_proto::{Destination, EncryptedServiceAddress, is_encrypted_service_address};
use zeroize::Zeroizing;

use crate::errors::ServiceTunnelError;

/// Canonical I2P Base32 suffix for destination hashes.
pub const B32_SUFFIX: &str = ".b32.i2p";
/// Canonical I2P suffix for static aliases.
pub const I2P_SUFFIX: &str = ".i2p";
/// Exact Base32 label length for a 32-byte destination hash.
pub const B32_LABEL_LEN: usize = 52;
/// Maximum static alias total length including the `.i2p` suffix.
pub const MAX_STATIC_ALIAS_LEN: usize = 67;
/// Maximum static alias label length excluding the `.i2p` suffix.
pub const MAX_STATIC_ALIAS_LABEL_LEN: usize = 63;
/// Maximum configured-destination public material length.
pub const MAX_CONFIGURED_DESTINATION_LEN: usize = 4096;

/// A validated I2P destination reference.
///
/// The three variants are:
/// canonical Base32 `.b32.i2p` hashes, bounded static aliases from
/// strict configuration, and explicitly configured full Destination
/// material carried only as public data.
///
/// Adds a fourth: an encrypted-service base-32 address. It is
/// **not** a fourth kind of hash — it carries the unblinded *signing*
/// public key plus both signature types, and its storage key is derived
/// per UTC day from that key plus an optional lookup secret. It therefore
/// has no destination hash at all, which is exactly why it gets its own
/// variant rather than being folded into [`Self::Base32Hash`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DestinationRef {
    /// Canonical 52-character Base32 label plus `.b32.i2p`.
    Base32Hash {
        /// Lower-case canonical label (52 characters).
        label: String,
        /// Decoded 32-byte destination hash.
        hash: [u8; 32],
    },
    /// Bounded lower-case `.i2p` static alias name.
    StaticAlias(String),
    /// Explicitly configured full Destination material as public
    /// data. Never carries private destination material.
    ConfiguredDestination(String),
    /// A validated encrypted-service address. This is *not*
    /// a destination hash and must never be treated as one — see
    /// [`EncryptedServiceAddress`], whose own documentation says the
    /// same thing at the protocol layer.
    EncryptedService {
        /// Lower-case canonical label without the `.b32.i2p` suffix
        /// (56 or 60 characters).
        label: String,
        /// Validated address: unblinded signing public key, both
        /// signature types, and the two structural flags.
        address: EncryptedServiceAddress,
    },
}

impl DestinationRef {
    /// Parses one destination reference string structurally.
    ///
    /// Dispatch:
    /// - an encrypted-service address (56- or 60-character
    ///   `.b32.i2p` body) -> [`Self::EncryptedService`], checked
    ///   **before** the 52-character Base32 branch so a valid b33 is
    ///   recognised rather than reported as a malformed Base32 label;
    /// - ends with `.b32.i2p` -> [`Self::Base32Hash`];
    /// - ends with `.i2p` -> [`Self::StaticAlias`];
    /// - otherwise -> [`Self::ConfiguredDestination`] when the value
    ///   is bounded public material and is not an IP literal.
    pub fn parse(value: &str) -> Result<Self, ServiceTunnelError> {
        if value.is_empty() {
            return Err(ServiceTunnelError::InvalidDestinationRef {
                value: String::new(),
                reason: "must not be empty",
            });
        }
        if value.len() > MAX_CONFIGURED_DESTINATION_LEN {
            return Err(ServiceTunnelError::InvalidDestinationRef {
                value: truncated(value),
                reason: "exceeds the destination reference ceiling",
            });
        }
        if contains_nul_control_or_whitespace(value) {
            return Err(ServiceTunnelError::InvalidDestinationRef {
                value: truncated(value),
                reason: "must not contain NUL, control, or whitespace",
            });
        }
        // IP literals are never valid I2P destination references,
        // even when they carry an `.i2p` suffix trick.
        if value.parse::<std::net::IpAddr>().is_ok() {
            return Err(ServiceTunnelError::InvalidDestinationRef {
                value: truncated(value),
                reason: "IP literals are rejected for I2P destination references",
            });
        }
        // An encrypted-service address is dispatched before the
        // 52-character Base32 branch. Without this, `parse_base32_hash`
        // rejects a valid 56/60-character b33 with the misleading reason
        // "Base32 label must be exactly 52 characters" — a b33 is not a
        // malformed Base32 hash, it is a different kind of value.
        if is_encrypted_service_address(value) {
            return parse_encrypted_service(value);
        }
        if let Some(label) = value.strip_suffix(B32_SUFFIX) {
            return parse_base32_hash(label, value);
        }
        // Mixed-suffix tricks such as `.i2p.example.com` do not end
        // with `.i2p` and therefore fall through to the configured
        // branch, which rejects them because they are not valid
        // alias spellings and are not valid public material either.
        // Handle them explicitly for a precise reason.
        if value.contains(".i2p.") || value.contains(".i2p:") {
            return Err(ServiceTunnelError::InvalidDestinationRef {
                value: truncated(value),
                reason: "mixed suffix tricks are rejected",
            });
        }
        if value.ends_with(I2P_SUFFIX) {
            validate_static_alias(value)?;
            return Ok(Self::StaticAlias(value.to_owned()));
        }
        parse_configured_destination(value)
    }

    /// Returns the canonical string form.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Base32Hash { label, .. } => label,
            Self::StaticAlias(alias) => alias,
            Self::ConfiguredDestination(material) => material,
            Self::EncryptedService { label, .. } => label,
        }
    }

    /// Returns the full canonical spelling including suffix for the
    /// Base32, encrypted-service, and alias forms.
    pub fn canonical_string(&self) -> String {
        match self {
            Self::Base32Hash { label, .. } => format!("{label}{B32_SUFFIX}"),
            Self::StaticAlias(alias) => alias.clone(),
            Self::ConfiguredDestination(material) => material.clone(),
            Self::EncryptedService { label, .. } => format!("{label}{B32_SUFFIX}"),
        }
    }

    /// Returns the validated encrypted-service address, if this is one.
    ///
    /// The single accessor for the variant, so a caller that wants the
    /// address has to ask for it explicitly rather than pattern-matching
    /// the variant into existence. `i2pr-service-tunnels` never derives a
    /// blinded storage key; that is the daemon owner's job, and it owns the
    /// lookup secret as well.
    pub fn encrypted_service(&self) -> Option<&EncryptedServiceAddress> {
        match self {
            Self::EncryptedService { address, .. } => Some(address),
            _ => None,
        }
    }
}

/// Validates a bounded lower-case `.i2p` static alias name.
pub fn validate_static_alias(value: &str) -> Result<(), ServiceTunnelError> {
    let rejected = |reason: &'static str| ServiceTunnelError::InvalidAlias {
        value: truncated(value),
        reason,
    };
    if value.is_empty() {
        return Err(rejected("must not be empty"));
    }
    if value.len() > MAX_STATIC_ALIAS_LEN {
        return Err(rejected("exceeds the static alias ceiling"));
    }
    if !value.ends_with(I2P_SUFFIX) {
        return Err(rejected("must end with .i2p"));
    }
    // `.b32.i2p` spellings are Base32 references, not aliases.
    if value.ends_with(B32_SUFFIX) {
        return Err(rejected("b32 references are not static aliases"));
    }
    let label = &value[..value.len() - I2P_SUFFIX.len()];
    if label.is_empty() {
        return Err(rejected("alias label must not be empty"));
    }
    if label.len() > MAX_STATIC_ALIAS_LABEL_LEN {
        return Err(rejected("alias label exceeds 63 bytes"));
    }
    if label.starts_with('-') || label.ends_with('-') {
        return Err(rejected("alias label must not start or end with hyphen"));
    }
    if label.contains("..") {
        return Err(rejected("alias label must not contain empty labels"));
    }
    if label.parse::<std::net::IpAddr>().is_ok() {
        return Err(rejected("IP literals are rejected for aliases"));
    }
    for part in label.split('.') {
        if part.is_empty() {
            return Err(rejected("alias label must not contain empty labels"));
        }
        if part.len() > MAX_STATIC_ALIAS_LABEL_LEN {
            return Err(rejected("alias sub-label exceeds 63 bytes"));
        }
        for byte in part.bytes() {
            let ok = byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
            if !ok {
                return Err(rejected(
                    "alias labels must be lower-case alphanumeric or hyphen",
                ));
            }
        }
        if part.starts_with('-') || part.ends_with('-') {
            return Err(rejected(
                "alias sub-label must not start or end with hyphen",
            ));
        }
    }
    Ok(())
}

fn parse_base32_hash(label: &str, full: &str) -> Result<DestinationRef, ServiceTunnelError> {
    let rejected = |reason: &'static str| ServiceTunnelError::InvalidDestinationRef {
        value: truncated(full),
        reason,
    };
    if label.len() != B32_LABEL_LEN {
        return Err(rejected("Base32 label must be exactly 52 characters"));
    }
    for byte in label.bytes() {
        // Canonical form is lower-case `a-z2-7` only. Upper-case,
        // `0`/`1`/`8`/`9`, hyphen, and other alphabet bytes are
        // rejected here.
        if !matches!(byte, b'a'..=b'z' | b'2'..=b'7') {
            return Err(rejected(
                "Base32 label must use the canonical a-z2-7 alphabet",
            ));
        }
    }
    let hash = decode_base32_label(label).ok_or_else(|| rejected("Base32 label is malformed"))?;
    Ok(DestinationRef::Base32Hash {
        label: label.to_owned(),
        hash,
    })
}

/// Parses and validates one encrypted-service base-32 address.
///
/// `EncryptedServiceAddress::from_text` is the whole policy: the body
/// length, the Base32 alphabet, canonical trailing bits, the CRC-32
/// checksum, both signature types, and the two reserved flags. This
/// function adds nothing to it and therefore cannot weaken it — it only
/// maps the protocol error onto the service-layer error, and it is
/// reached only when the 56/60-character length already matched.
fn parse_encrypted_service(value: &str) -> Result<DestinationRef, ServiceTunnelError> {
    let rejected = |reason: &'static str| ServiceTunnelError::InvalidDestinationRef {
        value: truncated(value),
        reason,
    };
    let address = EncryptedServiceAddress::from_text(value)
        .map_err(|_| rejected("encrypted-service address is malformed"))?;
    // `from_text` lower-cases before decoding, so the canonical label is
    // re-derived rather than sliced out of the caller's spelling.
    let label = value
        .to_ascii_lowercase()
        .strip_suffix(B32_SUFFIX)
        .map(str::to_owned)
        .ok_or_else(|| rejected("encrypted-service address must end with .b32.i2p"))?;
    Ok(DestinationRef::EncryptedService { label, address })
}

fn parse_configured_destination(value: &str) -> Result<DestinationRef, ServiceTunnelError> {
    let rejected = |reason: &'static str| ServiceTunnelError::InvalidDestinationRef {
        value: truncated(value),
        reason,
    };
    // Mixed-suffix and clearnet forms never reach here as valid
    // configured material.
    if value.contains("://") || value.contains('@') || value.contains('/') || value.contains(':') {
        // Allow `config:`-prefixed explicit material below; bare
        // URIs, user-info, paths, and ports are rejected.
        if !value.starts_with("config:") {
            return Err(rejected(
                "configured destinations must not carry URIs or ports",
            ));
        }
    }
    if value.parse::<std::net::IpAddr>().is_ok() {
        return Err(rejected(
            "IP literals are rejected for I2P destination references",
        ));
    }
    if value
        .as_bytes()
        .windows(4)
        .any(|part| part.eq_ignore_ascii_case(b"priv"))
        && !is_exact_public_destination(value)
    {
        return Err(rejected(
            "configured destinations must not carry private destination material",
        ));
    }
    if value.len() > MAX_CONFIGURED_DESTINATION_LEN {
        return Err(rejected("exceeds the destination reference ceiling"));
    }
    // Configured material must be printable ASCII without control.
    if !value.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return Err(rejected("configured destinations must be printable ASCII"));
    }
    Ok(DestinationRef::ConfiguredDestination(value.to_owned()))
}

// A bare I2P Base64 public Destination can spell "priv" by chance. Only
// exempt a complete public frame, never a token or a frame with trailing keys.
fn is_exact_public_destination(value: &str) -> bool {
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'~' | b'='))
    {
        return false;
    }
    let mut standard = Zeroizing::new([0u8; MAX_CONFIGURED_DESTINATION_LEN]);
    for (dest, src) in standard.iter_mut().zip(value.bytes()) {
        *dest = match src {
            b'-' => b'+',
            b'~' => b'/',
            byte => byte,
        };
    }
    let mut decoded = Zeroizing::new([0u8; MAX_CONFIGURED_DESTINATION_LEN]);
    let Ok(public_frame) = Base64::decode(&standard[..value.len()], &mut decoded[..]) else {
        return false;
    };
    Destination::decode(public_frame, MAX_CONFIGURED_DESTINATION_LEN).is_ok()
}

pub(crate) fn decode_base32_label(label: &str) -> Option<[u8; 32]> {
    let mut out = [0_u8; 32];
    let mut accumulator: u32 = 0;
    let mut bits: u8 = 0;
    let mut offset: usize = 0;
    for byte in label.bytes() {
        let value = match byte {
            b'a'..=b'z' => byte - b'a',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return None,
        };
        accumulator = (accumulator << 5) | u32::from(value);
        bits += 5;
        while bits >= 8 {
            bits -= 8;
            if offset >= out.len() {
                if accumulator & ((1_u32 << bits) - 1) != 0 {
                    return None;
                }
                return Some(out);
            }
            out[offset] = ((accumulator >> bits) & 0xff) as u8;
            offset += 1;
        }
    }
    if offset != out.len() {
        return None;
    }
    if bits > 0 && accumulator & ((1_u32 << bits) - 1) != 0 {
        return None;
    }
    Some(out)
}

fn contains_nul_control_or_whitespace(value: &str) -> bool {
    value.bytes().any(|b| b == 0 || b < 0x21 || b == 0x7f)
}

fn truncated(value: &str) -> String {
    const MAX: usize = 128;
    if value.len() <= MAX {
        value.to_owned()
    } else {
        format!("{}…", &value[..MAX])
    }
}

/// Bounded static alias table with duplicate and conflict rejection.
///
/// The table maps validated `.i2p` aliases to validated destination
/// references. It performs no lookup; resolution remains a
/// daemon/client composition operation.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StaticAliasTable {
    entries: Vec<(String, DestinationRef)>,
}

impl StaticAliasTable {
    /// Creates an empty alias table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts one alias mapping, rejecting duplicates, conflicts,
    /// and malformed inputs.
    pub fn insert(
        &mut self,
        alias: &str,
        target: DestinationRef,
    ) -> Result<(), ServiceTunnelError> {
        validate_static_alias(alias)?;
        if self.entries.len() >= crate::config::MAX_STATIC_ALIASES {
            return Err(ServiceTunnelError::ExceedsCeiling {
                field: "alias_count",
                reason: "exceeds the static alias ceiling",
            });
        }
        if self.entries.iter().any(|(existing, _)| existing == alias) {
            return Err(ServiceTunnelError::DuplicateAlias {
                value: alias.to_owned(),
            });
        }
        // An alias target that is itself an alias must be a valid
        // alias spelling; malformed alias targets are rejected here
        // so configuration cannot smuggle an invalid reference
        // through the table.
        if let DestinationRef::StaticAlias(inner) = &target {
            validate_static_alias(inner).map_err(|_| ServiceTunnelError::InvalidAlias {
                value: truncated(inner),
                reason: "alias target is malformed",
            })?;
        }
        // Gate 1: an encrypted-service address must not be
        // reachable through a static alias. The containment rule is a
        // *per-service* property — an encrypted remote target is only
        // permitted on a `DelayOpen` client — and an alias is global. If
        // an alias could name a b33, the rule would be enforced on the
        // alias spelling rather than on the address the service
        // actually resolves, and a service without `delay_open` could
        // reach the encrypted path by naming an alias instead of the
        // address. Making the pair unrepresentable is the honest
        // containment: it closes the bypass instead of trusting every
        // caller to re-check after resolution.
        if matches!(target, DestinationRef::EncryptedService { .. }) {
            return Err(ServiceTunnelError::InvalidAlias {
                value: truncated(alias),
                reason: "an encrypted-service address must not be reachable through a static alias",
            });
        }
        self.entries.push((alias.to_owned(), target));
        Ok(())
    }

    /// Returns the destination reference for one alias, if present.
    pub fn get(&self, alias: &str) -> Option<&DestinationRef> {
        self.entries
            .iter()
            .find(|(existing, _)| existing == alias)
            .map(|(_, target)| target)
    }

    /// Returns the number of configured aliases.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no aliases are configured.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterates over alias mappings in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &DestinationRef)> {
        self.entries
            .iter()
            .map(|(alias, target)| (alias.as_str(), target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical_b32() -> String {
        format!("{}{B32_SUFFIX}", "a".repeat(B32_LABEL_LEN))
    }

    #[test]
    fn canonical_b32_parses() {
        let value = canonical_b32();
        let parsed = DestinationRef::parse(&value).expect("canonical b32 must parse");
        assert!(matches!(parsed, DestinationRef::Base32Hash { .. }));
        assert_eq!(parsed.canonical_string(), value);
    }

    #[test]
    fn b32_wrong_length_rejected() {
        let short = format!("{}{B32_SUFFIX}", "a".repeat(51));
        assert!(DestinationRef::parse(&short).is_err());
        let long = format!("{}{B32_SUFFIX}", "a".repeat(53));
        assert!(DestinationRef::parse(&long).is_err());
    }

    #[test]
    fn b32_wrong_alphabet_rejected() {
        // `0`, `1`, `8`, `9`, upper-case, and hyphen are outside
        // the canonical `a-z2-7` alphabet.
        for bad in ["0", "1", "8", "9", "A", "-", "~"] {
            let label: String = std::iter::repeat_n(bad, B32_LABEL_LEN).collect::<String>();
            let value = format!("{label}{B32_SUFFIX}");
            assert!(
                DestinationRef::parse(&value).is_err(),
                "alphabet byte {bad:?} must be rejected"
            );
        }
    }

    #[test]
    fn mixed_suffix_tricks_rejected() {
        assert!(DestinationRef::parse("example.i2p.example.com").is_err());
        assert!(DestinationRef::parse("example.i2p:8080").is_err());
        assert!(DestinationRef::parse("a.i2p./evil").is_err());
    }

    #[test]
    fn nul_control_whitespace_rejected() {
        assert!(DestinationRef::parse("exam\0ple.i2p").is_err());
        assert!(DestinationRef::parse("exam ple.i2p").is_err());
        assert!(DestinationRef::parse("exam\nple.i2p").is_err());
        assert!(DestinationRef::parse("exam\tple.i2p").is_err());
    }

    #[test]
    fn ip_literals_rejected() {
        assert!(DestinationRef::parse("127.0.0.1").is_err());
        assert!(DestinationRef::parse("::1").is_err());
        assert!(DestinationRef::parse("1.2.3.4").is_err());
    }

    #[test]
    fn overlong_alias_rejected() {
        let label = "a".repeat(MAX_STATIC_ALIAS_LABEL_LEN + 1);
        let value = format!("{label}.i2p");
        assert!(validate_static_alias(&value).is_err());
        assert!(DestinationRef::parse(&value).is_err());
    }

    #[test]
    fn duplicate_aliases_rejected() {
        let mut table = StaticAliasTable::new();
        let target = DestinationRef::parse(&canonical_b32()).expect("b32");
        table.insert("example.i2p", target.clone()).expect("first");
        let err = table.insert("example.i2p", target).expect_err("duplicate");
        assert!(matches!(err, ServiceTunnelError::DuplicateAlias { .. }));
    }

    #[test]
    fn alias_pointing_to_malformed_reference_rejected() {
        let mut table = StaticAliasTable::new();
        let malformed = DestinationRef::StaticAlias("BAD_UPPER.i2p".to_owned());
        assert!(table.insert("good.i2p", malformed).is_err());
    }

    #[test]
    fn alias_table_ceiling_enforced() {
        let mut table = StaticAliasTable::new();
        let target = DestinationRef::parse(&canonical_b32()).expect("b32");
        for index in 0..crate::config::MAX_STATIC_ALIASES {
            let alias = format!("host{index}.i2p");
            table
                .insert(&alias, target.clone())
                .expect("within ceiling");
        }
        let err = table
            .insert("overflow.i2p", target)
            .expect_err("ceiling must hold");
        assert!(matches!(err, ServiceTunnelError::ExceedsCeiling { .. }));
    }
}

#[cfg(test)]
mod configured_public_regression {
    use super::*;

    #[test]
    fn public_destination_with_priv_text_requires_an_exact_public_frame() {
        // Synthetic public fields and a null certificate, with a first
        // base64 quartet that happens to spell "priv". No private keys.
        let mut public = vec![0; 387];
        public[..3].copy_from_slice(&Base64::decode_vec("priv").unwrap());
        let encode = |bytes: &[u8]| {
            Base64::encode_string(bytes)
                .replace('+', "-")
                .replace('/', "~")
        };
        let encoded = encode(&public);
        assert!(encoded.starts_with("priv"));
        assert_eq!(
            DestinationRef::parse(&encoded).unwrap(),
            DestinationRef::ConfiguredDestination(encoded.clone()),
        );

        assert!(DestinationRef::parse(&encoded[..encoded.len() - 4]).is_err());
        public.extend_from_slice(&[0; 32]);
        assert!(DestinationRef::parse(&encode(&public)).is_err());
        assert!(DestinationRef::parse("config:private-key").is_err());
    }
}
