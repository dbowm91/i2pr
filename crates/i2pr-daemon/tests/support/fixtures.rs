//! Fixtures shared by the daemon integration tests.
//!
//! Each test binary includes this file with
//! `#[path = "support/fixtures.rs"] mod fixtures;` (adjust the relative prefix
//! from a nested test file), so each fixture has exactly one definition. These
//! are test fixtures; they stay out of `i2pr-testkit` because that crate's
//! dependency allowlist does not include the client or service-tunnel crates.

#![allow(dead_code)]

use i2pr_client::DestinationIdentity;
use rand_core::OsRng;

/// A private data directory under the system temporary directory, created with
/// owner-only permissions on Unix.
pub(crate) fn temp_data_dir(name: &str) -> tempfile::TempDir {
    let directory = tempfile::Builder::new()
        .prefix(name)
        .tempdir()
        .expect("tempdir");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))
            .expect("set tempdir permissions");
    }
    directory
}

/// A fresh destination identity from the operating system's random source.
pub(crate) fn ephemeral_destination() -> DestinationIdentity {
    let mut rng = OsRng;
    DestinationIdentity::generate(&mut rng).expect("ephemeral identity")
}
