//! Typed errors and stable process exit-code mapping for the CLI boundary.

use std::io;
use std::path::PathBuf;

use thiserror::Error;

use crate::config::ConfigError;
use i2pr_crypto::CryptoError;
use i2pr_storage::StorageError;

/// Stable initial exit-code categories.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ExitCode {
    /// The requested command completed successfully.
    Success = 0,
    /// The configuration file could not be read.
    ConfigUnavailable = 10,
    /// The configuration file was not valid TOML/schema data.
    ConfigParse = 11,
    /// The configuration was syntactically valid but semantically invalid.
    ConfigSemantic = 12,
    /// The requested live router capability is not in this milestone.
    RuntimeNotImplemented = 20,
    /// Identity persistence failed validation or an operating-system operation.
    IdentityStorage = 30,
    /// Identity cryptographic execution failed.
    IdentityCrypto = 31,
    /// The router identity was not found or invalid.
    RuntimeIdentity = 41,
    /// TCP listener could not bind the configured address.
    RuntimeBindFailed = 40,
    /// Listener accept loop failed.
    RuntimeListenerFailed = 42,
    /// Outbound connection failed.
    RuntimeDialFailed = 43,
    /// NTCP2 Noise handshake failed.
    RuntimeHandshakeFailed = 44,
    /// Supervised shutdown exceeded deadline.
    RuntimeShutdownTimeout = 45,
    /// Child task crashed and supervisor terminated.
    RuntimeSupervisorFailed = 46,
    /// Bootstrap pipeline failed.
    RuntimeBootstrap = 47,
    /// An unexpected internal failure occurred.
    Internal = 70,
}

impl ExitCode {
    /// Returns the process representation of this code.
    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

/// Errors returned while loading or executing the non-networked daemon shell.
#[derive(Debug, Error)]
pub enum DaemonError {
    /// A configuration path could not be read.
    #[error("configuration file unavailable: {path}: {source}")]
    ConfigUnavailable {
        /// Path requested by the operator.
        path: PathBuf,
        /// Underlying filesystem error.
        #[source]
        source: io::Error,
    },
    /// A configuration was found but failed parsing or validation.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A live run was requested before daemon composition is enabled.
    #[error(
        "live daemon execution is not enabled in this milestone; use --dry-run to validate configuration"
    )]
    RuntimeNotImplemented,
    /// Identity persistence failed.
    #[error(transparent)]
    IdentityStorage(#[from] StorageError),
    /// Identity cryptographic execution failed.
    #[error(transparent)]
    IdentityCrypto(#[from] CryptoError),
    /// The router identity was not found or invalid.
    #[error("router identity not found or invalid: {0}")]
    RuntimeIdentity(String),
    /// TCP listener could not bind the configured address.
    #[error("failed to bind TCP listener: {0}")]
    RuntimeBindFailed(io::Error),
    /// Listener accept loop failed.
    #[error("listener accept loop failed: {0}")]
    RuntimeListenerFailed(String),
    /// Outbound connection failed.
    #[error("outbound connection failed: {0}")]
    RuntimeDialFailed(String),
    /// NTCP2 Noise handshake failed.
    #[error("NTCP2 handshake failed: {0}")]
    RuntimeHandshakeFailed(String),
    /// Supervised shutdown exceeded deadline.
    #[error("supervised shutdown exceeded deadline")]
    RuntimeShutdownTimeout,
    /// Child task crashed and supervisor terminated.
    #[error("supervisor terminated: {0}")]
    RuntimeSupervisorFailed(String),
    /// Bootstrap pipeline failed.
    #[error("bootstrap pipeline failed: {0}")]
    RuntimeBootstrap(String),
    /// One or more configured reseed anchors failed the trust rules.
    ///
    /// Plan 551: the operator's pre-flight reports every refusal, so the
    /// message names counts and stable reasons and never a path, a key or a
    /// certificate byte.
    #[error(
        "reseed anchors refused: {} of {} configured anchor(s) failed the trust rules ({})",
        .configured - .verified,
        .configured,
        refusal_labels(.refusals)
    )]
    AnchorsRefused {
        /// Anchors the operator configured.
        configured: usize,
        /// Anchors the trust rules admitted.
        verified: usize,
        /// Refusals, one per stable reason.
        refusals: Vec<crate::bootstrap::AnchorRefusalCount>,
    },
    /// Plan 560: `i2pr advertisement verify` found no admissible evidence.
    ///
    /// The message names the first unmet predicate plus the counts the same
    /// read produced, so the operator can tell an absent record from a record
    /// that reached the wrong rung. It never names the record path, a key, a
    /// hash or a peer: the pre-flight and the router's own log speak the same
    /// vocabulary.
    #[error(
        "advertisement refused: {} (rows={}, families={}, inbound_families={}, declared_tier={})",
        .refusal.label(),
        .counts.rows,
        .counts.families,
        .counts.inbound_families,
        .counts.declared_tier.map(|tier| tier.label()).unwrap_or("none")
    )]
    AdvertisementRefused {
        /// The first unmet predicate.
        refusal: crate::advertisement::AdvertisementRefusal,
        /// Counts from the same read of the record.
        counts: crate::advertisement::AdvertisementEvidenceCounts,
    },
    /// Plan 560: the advertisement pre-flight could not load this router's
    /// identity.
    ///
    /// An evidence record is bound to one router, so verification cannot
    /// decide `foreign-identity` without the router's own hash. A missing key
    /// file is the identity category, not a configuration defect: no
    /// configuration value is wrong, the state it points at is absent.
    #[error(
        "advertisement evidence cannot be matched to this router: the router identity is missing or invalid; run `i2pr identity generate` first"
    )]
    AdvertisementIdentityMissing,
    /// Plan 555: `i2pr health` found no usable router identity.
    ///
    /// The health report itself is not an error: an empty peer set is a
    /// posture the operator must be able to read. A missing identity is
    /// different -- the router cannot run at all -- so it is the one health
    /// outcome that leaves a non-zero exit code.
    #[error(
        "health: the router identity is missing or invalid; run `i2pr identity generate` first"
    )]
    HealthIdentityMissing,
}

/// Renders one `label x count` pair per refusal reason, in the order the
/// audit produced (already sorted by label).
fn refusal_labels(refusals: &[crate::bootstrap::AnchorRefusalCount]) -> String {
    refusals
        .iter()
        .map(|refusal| format!("{} x{}", refusal.reason, refusal.count))
        .collect::<Vec<_>>()
        .join(", ")
}

impl DaemonError {
    /// Maps an error to the stable initial process exit-code category.
    pub const fn exit_code(&self) -> ExitCode {
        match self {
            Self::ConfigUnavailable { .. } => ExitCode::ConfigUnavailable,
            Self::Config(error) => error.exit_code(),
            Self::RuntimeNotImplemented => ExitCode::RuntimeNotImplemented,
            Self::IdentityStorage(_) => ExitCode::IdentityStorage,
            Self::IdentityCrypto(_) => ExitCode::IdentityCrypto,
            Self::RuntimeIdentity(_) => ExitCode::RuntimeIdentity,
            Self::RuntimeBindFailed(_) => ExitCode::RuntimeBindFailed,
            Self::RuntimeListenerFailed(_) => ExitCode::RuntimeListenerFailed,
            Self::RuntimeDialFailed(_) => ExitCode::RuntimeDialFailed,
            Self::RuntimeHandshakeFailed(_) => ExitCode::RuntimeHandshakeFailed,
            Self::RuntimeShutdownTimeout => ExitCode::RuntimeShutdownTimeout,
            Self::RuntimeSupervisorFailed(_) => ExitCode::RuntimeSupervisorFailed,
            Self::RuntimeBootstrap(_) => ExitCode::RuntimeBootstrap,
            // An anchor set that cannot be admitted is a semantic
            // configuration defect, not a runtime failure: no network call
            // was made and no state was written.
            Self::AnchorsRefused { .. } => ExitCode::ConfigSemantic,
            // Plan 560: the record was read and refused by a named predicate.
            // No network call was made and no state was written, so this is a
            // semantic verdict, not a runtime failure. A refusal is data the
            // operator must see; it is never silently upgraded to success.
            Self::AdvertisementRefused { .. } => ExitCode::ConfigSemantic,
            // A pre-flight without an identity cannot match the record to this
            // router at all, which is the identity category -- the same
            // category `i2pr health` uses for a missing key file.
            Self::AdvertisementIdentityMissing => ExitCode::RuntimeIdentity,
            // The identity category, not the configuration category: the
            // configuration is valid, the state it points at is not.
            Self::HealthIdentityMissing => ExitCode::RuntimeIdentity,
        }
    }
}
