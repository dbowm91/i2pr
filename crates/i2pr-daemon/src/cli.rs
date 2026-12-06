//! CLI vocabulary and command execution boundary.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

/// Minimal foreground CLI for the workspace bootstrap.
#[derive(Debug, Parser)]
#[command(
    name = "i2pr",
    version,
    about = "Experimental I2P router (NTCP2 disabled while support is experimental)"
)]
pub struct Cli {
    /// Subcommand to execute.
    #[command(subcommand)]
    pub command: Command,
}

/// Commands with a defined bootstrap output contract.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Parse and semantically validate a configuration without side effects.
    CheckConfig(CheckConfigArgs),
    /// Explicitly create or inspect the local router identity.
    Identity {
        /// Nested identity lifecycle command.
        #[command(subcommand)]
        command: IdentityCommand,
    },
    /// Validate configuration and optionally perform the future daemon startup path.
    Run(RunArgs),
    /// Inspect the configured reseed anchors without touching the network.
    ReseedAnchors {
        /// Nested anchor command.
        #[command(subcommand)]
        command: ReseedAnchorsCommand,
    },
    /// Verify the advertisement evidence record without touching the network.
    ///
    /// Plan 560: this is the operator's pre-flight for a capability claim. It
    /// applies exactly the rule the daemon's capability seam applies, reports
    /// counts and stable refusal labels only, and never issues a permit on the
    /// strength of configuration.
    Advertisement {
        /// Nested advertisement command.
        #[command(subcommand)]
        command: AdvertisementCommand,
    },
    /// Report the router's own health from its data directory, offline.
    ///
    /// Plan 555: this is the operator's surface. It opens no listener, makes
    /// no network call and reports counts and stable labels only, so it can be
    /// run against a stopped router, a router on a host with no console, and a
    /// data directory copied off a dead machine.
    Health(HealthArgs),
}

/// Offline reseed-anchor operations.
#[derive(Debug, Subcommand)]
pub enum ReseedAnchorsCommand {
    /// Verify every configured anchor against the router's own trust rules.
    ///
    /// This is the pre-flight an operator runs **before** `i2pr run`: it
    /// applies exactly the rule start-up uses and reports one line per
    /// stable refusal reason. It makes no network call and writes nothing.
    Verify(ReseedAnchorsVerifyArgs),
}

/// Arguments for `reseed-anchors verify`.
#[derive(Debug, Args)]
pub struct ReseedAnchorsVerifyArgs {
    /// Configuration TOML path.
    #[arg(long)]
    pub config: PathBuf,
}

/// Offline advertisement-evidence operations.
#[derive(Debug, Subcommand)]
pub enum AdvertisementCommand {
    /// Verify the router's evidence record against the advertisement rule.
    ///
    /// This is the pre-flight an operator runs **before** `i2pr run`: it
    /// applies the same single rule the daemon applies at its capability
    /// seam, and reports one stable label for the first unmet predicate. It
    /// makes no network call and writes nothing.
    Verify(AdvertisementVerifyArgs),
}

/// Arguments for `advertisement verify`.
#[derive(Debug, Args)]
pub struct AdvertisementVerifyArgs {
    /// Configuration TOML path.
    #[arg(long)]
    pub config: PathBuf,
}

/// Arguments for `health`.
#[derive(Debug, Args)]
pub struct HealthArgs {
    /// Configuration TOML path.
    #[arg(long)]
    pub config: PathBuf,
}

/// Explicit router identity lifecycle operations.
#[derive(Debug, Subcommand)]
pub enum IdentityCommand {
    /// Generate and atomically persist a new router identity.
    Generate(IdentityArgs),
    /// Load and validate the existing router identity without displaying secrets.
    Inspect(IdentityArgs),
}

/// Arguments for `check-config`.
#[derive(Debug, Args)]
pub struct CheckConfigArgs {
    /// Configuration TOML path.
    #[arg(long)]
    pub config: PathBuf,
}

/// Arguments shared by identity lifecycle operations.
#[derive(Debug, Args)]
pub struct IdentityArgs {
    /// Configuration TOML path.
    #[arg(long)]
    pub config: PathBuf,
}

/// Arguments for `run`.
#[derive(Debug, Args)]
pub struct RunArgs {
    /// Configuration TOML path.
    #[arg(long)]
    pub config: PathBuf,
    /// Validate and normalize configuration without starting a router runtime.
    #[arg(long)]
    pub dry_run: bool,
}
