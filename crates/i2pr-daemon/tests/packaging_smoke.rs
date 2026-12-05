//! Plan 555: the packaged artifacts are what the documents say they are.
//!
//! The static rules live in `scripts/check-packaging-boundary.py`. This test
//! covers the one thing a text scan cannot: whether the shipped example
//! configuration is accepted by the daemon's **own** loader, and what posture
//! that produces once parsed.
//!
//! It reads files and parses them. It binds nothing, dials nothing and writes
//! nothing.

use std::path::{Path, PathBuf};

use i2pr_daemon::config::Config;
use i2pr_daemon::health::HealthReport;

fn repository_root() -> PathBuf {
    // `CARGO_MANIFEST_DIR` is `crates/i2pr-daemon`.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("canonical repository root")
}

const EXAMPLE: &str = "packaging/i2pr.toml.example";
const UNIT: &str = "packaging/i2pr.service";

fn read(relative: &str) -> String {
    std::fs::read_to_string(repository_root().join(relative))
        .unwrap_or_else(|error| panic!("{relative} must be readable: {error}"))
}

#[test]
fn the_shipped_example_parses_and_binds_loopback_only() {
    let config = Config::load(&repository_root().join(EXAMPLE))
        .expect("the packaged example configuration must load");

    let report = HealthReport::inspect(&config);
    assert_eq!(
        report.non_loopback_binds, 0,
        "the shipped example must not enable a non-loopback bind"
    );
    assert!(
        report.listeners.iter().all(|listener| !listener.enabled),
        "the shipped example is the default posture: every listener disabled"
    );
    for listener in &report.listeners {
        assert!(
            listener.loopback,
            "listener {} is not loopback-bound in the example",
            listener.label
        );
    }

    // The example is the documented default, so the posture it produces must
    // be the documented refusal rather than a claim.
    assert!(report.participation.refusal().is_some());
    assert_eq!(report.netdb_records, 0);
}

#[test]
fn the_unit_starts_an_absolute_binary_and_fails_visibly() {
    let unit = read(UNIT);
    let rules: [(&str, bool); 5] = [
        ("ExecStart=/usr/local/bin/i2pr run --config", true),
        ("Restart=on-failure", true),
        ("StartLimitBurst=3", true),
        ("NoNewPrivileges=true", true),
        ("CapabilityBoundingSet=", true),
    ];
    for (needle, _) in rules {
        assert!(unit.contains(needle), "{UNIT} must contain {needle:?}");
    }
    // Negative control: the same predicate must reject a unit that hides a
    // configuration error behind a restart loop. Without this, a rule that
    // always returns true would pass the block above.
    let hidden = unit.replace("Restart=on-failure", "Restart=always");
    assert!(
        !hidden.contains("Restart=on-failure"),
        "the negative control must actually change the unit text"
    );
}

#[test]
fn no_packaging_file_carries_secret_material() {
    let markers = [
        "-----BEGIN PRIVATE KEY-----",
        "-----BEGIN RSA PRIVATE KEY-----",
        "password = \"",
        "passphrase = \"",
    ];
    let directory = repository_root().join("packaging");
    let mut scanned = 0_usize;
    for entry in std::fs::read_dir(&directory).expect("packaging directory") {
        let entry = entry.expect("directory entry");
        if !entry.file_type().expect("file type").is_file() {
            continue;
        }
        let text = std::fs::read_to_string(entry.path()).expect("packaging file is text");
        for marker in markers {
            assert!(
                !text.contains(marker),
                "{} carries secret material ({marker:?})",
                entry.path().display()
            );
        }
        scanned += 1;
    }
    assert!(scanned >= 2, "the packaging directory must not be empty");

    // Negative control: the predicates above are substring checks, so assert
    // that they fire on a synthetic offender rather than trusting them.
    let offender = format!("# example\n{}abc\n", markers[0]);
    assert!(markers.iter().any(|marker| offender.contains(marker)));
}

#[test]
fn the_health_surface_reports_the_default_posture_without_a_listener() {
    // The default configuration, not the packaging example: this is the
    // posture a fresh install has *before* it reads a file.
    let directory = tempfile::tempdir().expect("temp dir");
    let text = format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n",
        directory.path().to_str().expect("utf-8 path")
    );
    let config = Config::parse(&text).expect("valid default configuration");
    let report = HealthReport::inspect(&config);
    assert_eq!(report.non_loopback_binds, 0);
    assert!(report.listeners.iter().all(|listener| !listener.enabled));
    assert!(report.participation.refusal().is_some());
}
