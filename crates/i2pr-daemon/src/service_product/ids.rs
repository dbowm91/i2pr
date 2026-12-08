//! Daemon-facing identifiers validated at parse.
//!
//! [`SpecId`] is the service-tunnel id the daemon already accepts.
//! [`B32Label`] is the canonical `<52-char base32>.b32.i2p` form of a
//! destination hash.

use std::fmt;

use i2pr_proto::base32_encode;
use i2pr_service_tunnels::{DestinationRef, ServiceTunnelError, ServiceTunnelId};

/// A service spec id validated with [`ServiceTunnelId`].
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct SpecId(ServiceTunnelId);

impl SpecId {
    /// Parses one daemon-facing spec id.
    pub fn parse(value: &str) -> Result<Self, ServiceTunnelError> {
        ServiceTunnelId::parse(value).map(Self)
    }
}

impl AsRef<str> for SpecId {
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for SpecId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0.as_str())
    }
}

/// Why a destination base32 string is not a canonical b32 label.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct B32LabelError;

impl fmt::Display for B32LabelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("destination base32 label is not canonical")
    }
}

/// Canonical `<52-char base32>.b32.i2p` destination label.
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct B32Label(String);

impl B32Label {
    /// Accepts one canonical base32 destination address.
    pub fn parse(value: &str) -> Result<Self, B32LabelError> {
        match DestinationRef::parse(value) {
            Ok(DestinationRef::Base32Hash { label, .. }) => Ok(Self(format!("{label}.b32.i2p"))),
            _ => Err(B32LabelError),
        }
    }

    /// Builds the canonical label for a destination hash.
    pub fn from_destination_hash(hash: &[u8; 32]) -> Self {
        let value = format!("{}.b32.i2p", base32_encode(hash));
        Self::parse(&value).expect("canonical destination base32 label")
    }
}

impl AsRef<str> for B32Label {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for B32Label {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::ops::Deref for B32Label {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::{B32Label, SpecId};

    #[test]
    fn spec_id_keeps_the_validated_text_and_rejects_non_canonical_ids() {
        let id = SpecId::parse("alpha-server").expect("id");
        assert_eq!(id.as_ref(), "alpha-server");
        assert_eq!(id.to_string(), "alpha-server");
        assert!(SpecId::parse("Alpha").is_err());
        assert!(SpecId::parse("").is_err());
        assert!(SpecId::parse("has.dot").is_err());
    }

    #[test]
    fn b32_label_round_trips_a_destination_hash() {
        let hash = *i2pr_crypto::sha256(b"destination-b32-label").as_bytes();
        let label = B32Label::from_destination_hash(&hash);
        assert_eq!(
            label.as_ref(),
            format!("{}.b32.i2p", i2pr_proto::base32_encode(&hash))
        );
        assert_eq!(B32Label::parse(label.as_ref()).expect("label"), label);
        assert!(label.contains(".b32.i2p"));
        assert!(B32Label::parse("not-a-label.b32.i2p").is_err());
        assert!(B32Label::parse(&format!("{label}.example")).is_err());
    }
}
