//! The operator's offline health surface.
//!
//! `i2pr health --config <path>` answers "what does this router know about
//! itself right now" from the configuration and the data directory alone. It
//! opens no listener, makes no network call, spawns no task and holds no lock
//! across an await, because there is no await.
//!
//! It reports **counts and stable labels only**. No key material, no peer
//! hash, no certificate byte and no per-record path reaches the operator's
//! terminal: the scan stops at the directory listing and the identity is
//! described by its algorithm type codes.

use std::path::Path;

use crate::bootstrap::{AnchorRefusalCount, ParticipationPosture, audit_reseed_anchors};
use crate::config::Config;
use crate::error::DaemonError;

/// The largest number of on-disk NetDB records the health scan counts.
///
/// This is the bootstrap pipeline's own record ceiling
/// (`MAX_ALLOWED_BOOTSTRAP_RECORDS`), so the scan cannot report a peer set
/// larger than the router could ever load.
pub const MAX_HEALTH_RECORDS: usize = 65_536;

/// Whether the router identity is present and readable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdentityHealth {
    /// The identity file loaded; described by its algorithm type codes.
    Present {
        /// I2P signing-key type code.
        signing_algorithm: u16,
        /// I2P encryption-key type code.
        encryption_algorithm: u16,
    },
    /// No usable identity was found. The router cannot run without one.
    Absent,
}

impl IdentityHealth {
    /// Whether the router can run with this identity state.
    pub const fn is_present(self) -> bool {
        matches!(self, Self::Present { .. })
    }
}

/// One listener the router can own, and what the configuration says about it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListenerHealth {
    /// Stable label, used as the printed field name.
    pub label: &'static str,
    /// Whether the operator enabled this listener.
    pub enabled: bool,
    /// Whether the configured bind address is loopback.
    pub loopback: bool,
}

/// The offline health report.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HealthReport {
    /// The identity state.
    pub identity: IdentityHealth,
    /// How many on-disk NetDB records the scan found.
    pub netdb_records: usize,
    /// Whether the scan stopped at [`MAX_HEALTH_RECORDS`].
    pub netdb_truncated: bool,
    /// Anchors the operator configured.
    pub anchors_configured: usize,
    /// Anchors the trust rules admitted.
    pub anchors_verified: usize,
    /// Anchor refusals, one per stable reason, sorted by label.
    pub anchor_refusals: Vec<AnchorRefusalCount>,
    /// The participation posture derived from the on-disk record count.
    pub participation: ParticipationPosture,
    /// Every listener, in a stable order.
    pub listeners: Vec<ListenerHealth>,
    /// How many **enabled** listeners bind a non-loopback address.
    pub non_loopback_binds: usize,
}

impl HealthReport {
    /// Collects the report. Read-only: nothing is created, truncated or
    /// locked.
    pub fn inspect(config: &Config) -> Self {
        let identity = inspect_identity(&config.router.data_dir);
        let (netdb_records, netdb_truncated) = count_netdb_records(&config.router.data_dir);
        let (anchors_verified, anchors_configured, anchor_refusals) =
            audit_reseed_anchors(&config.reseed.sources);
        // A router that has never reseeded has an empty set, and an empty set
        // is exactly what `ParticipationRefused::NoPeerSet` exists to name.
        let participation = if netdb_records == 0 {
            ParticipationPosture::Refused(crate::bootstrap::ParticipationRefused::NoPeerSet)
        } else {
            ParticipationPosture::Claimable {
                validated_peers: netdb_records,
            }
        };
        let listeners = listener_report(config);
        let non_loopback_binds = listeners
            .iter()
            .filter(|listener| listener.enabled && !listener.loopback)
            .count();
        Self {
            identity,
            netdb_records,
            netdb_truncated,
            anchors_configured,
            anchors_verified,
            anchor_refusals,
            participation,
            listeners,
            non_loopback_binds,
        }
    }
}

/// Loads the identity **without** displaying anything secret.
fn inspect_identity(data_dir: &Path) -> IdentityHealth {
    let store = i2pr_storage::IdentityStore::in_data_dir(data_dir);
    match store.load() {
        Ok(bundle) => IdentityHealth::Present {
            signing_algorithm: bundle.identity().signing_key().key_type().code(),
            encryption_algorithm: bundle.identity().public_key().key_type().code(),
        },
        Err(_) => IdentityHealth::Absent,
    }
}

/// Counts regular files in `<data_dir>/netdb/routers`.
///
/// Symlinks are never followed and never counted: a peer record is a file the
/// router wrote, and a link is not. Directories are skipped. The scan is
/// bounded, so a hostile data directory cannot make the health command walk
/// forever.
fn count_netdb_records(data_dir: &Path) -> (usize, bool) {
    let directory = data_dir.join("netdb").join("routers");
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return (0, false);
    };
    let mut count = 0_usize;
    for entry in entries {
        if count >= MAX_HEALTH_RECORDS {
            return (count, true);
        }
        let Ok(entry) = entry else {
            continue;
        };
        // `symlink_metadata` does not follow the link, so a symlink is
        // classified as a symlink rather than as its target.
        let Ok(metadata) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            continue;
        }
        count = count.saturating_add(1);
    }
    (count, false)
}

/// The listener posture, in a stable order.
fn listener_report(config: &Config) -> Vec<ListenerHealth> {
    // Both literals are already `Option<IpAddr>` after normalisation, so a
    // disabled socket cannot hide a non-loopback bind: `None` means there is
    // no socket, and a socket that exists is checked.
    let ssu2_loopback = config.ssu2.bind_ipv4.is_none_or(|ip| ip.is_loopback())
        && config.ssu2.bind_ipv6.is_none_or(|ip| ip.is_loopback());
    vec![
        ListenerHealth {
            label: "ssu2",
            enabled: config.ssu2.enabled,
            loopback: ssu2_loopback,
        },
        ListenerHealth {
            label: "ntcp2",
            enabled: config.transport.ntcp2.listener_endpoint().is_some(),
            loopback: config.transport.ntcp2.bind_address.is_loopback(),
        },
        ListenerHealth {
            label: "sam",
            enabled: config.sam.enabled,
            loopback: config.sam.bind_address.is_loopback(),
        },
        ListenerHealth {
            label: "i2cp",
            enabled: config.i2cp.enabled,
            loopback: config.i2cp.bind_address.is_loopback(),
        },
        ListenerHealth {
            label: "i2pcontrol",
            enabled: config.i2pcontrol.enabled,
            loopback: config.i2pcontrol.bind_address.is_loopback(),
        },
        ListenerHealth {
            label: "console",
            enabled: config.console.enabled,
            loopback: config.console.bind_address.is_loopback(),
        },
        ListenerHealth {
            label: "service-tunnels",
            enabled: config.service_tunnels.enabled,
            // Service tunnels own no listener of their own: the dials they
            // open are outbound and gated by the destination set. Reporting
            // loopback is a statement about this router, not about a peer.
            loopback: true,
        },
    ]
}

/// Fails the command when the local state would prevent the router from
/// running at all.
///
/// An empty peer set is **not** a failure: a router that has not reseeded yet
/// is expected to look exactly like that, and the report says so with the
/// same `no-peer-set` label start-up uses.
pub fn require_runnable(report: &HealthReport) -> Result<(), DaemonError> {
    if report.identity.is_present() {
        Ok(())
    } else {
        Err(DaemonError::HealthIdentityMissing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use i2pr_crypto::OsRng;

    fn config_for(directory: &Path) -> Config {
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n",
            directory.to_str().expect("utf-8 temp path")
        );
        Config::parse(&text).expect("valid default configuration")
    }

    fn write_records(data_dir: &Path, count: usize) {
        let directory = data_dir.join("netdb").join("routers");
        std::fs::create_dir_all(&directory).expect("create netdb directory");
        for index in 0..count {
            std::fs::write(directory.join(format!("{index:064x}")), [0_u8; 4])
                .expect("write record");
        }
    }

    #[test]
    fn an_empty_data_dir_reports_an_absent_identity_and_a_refusal() {
        let directory = tempfile::tempdir().expect("temp dir");
        let report = HealthReport::inspect(&config_for(directory.path()));
        assert_eq!(report.identity, IdentityHealth::Absent);
        assert_eq!(report.netdb_records, 0);
        assert!(!report.netdb_truncated);
        assert_eq!(
            report.participation.refusal(),
            Some(crate::bootstrap::ParticipationRefused::NoPeerSet)
        );
        // The refusal is the *report*, not the command: an identity is what
        // the router cannot run without.
        assert!(require_runnable(&report).is_err());
    }

    #[test]
    fn a_present_identity_and_records_are_claimable() {
        let directory = tempfile::tempdir().expect("temp dir");
        // A fresh subdirectory: `prepare_directory` requires 0700, and a
        // tempdir root is not.
        let data_dir = &directory.path().join("state");
        i2pr_storage::IdentityStore::prepare_directory(data_dir).expect("prepare data dir");
        let identity =
            i2pr_crypto::RouterIdentityBundle::generate(&mut OsRng).expect("fresh local identity");
        i2pr_storage::IdentityStore::in_data_dir(data_dir)
            .save_new(&identity)
            .expect("persist identity");
        write_records(data_dir, 3);

        let report = HealthReport::inspect(&config_for(data_dir));
        assert!(report.identity.is_present());
        assert_eq!(report.netdb_records, 3);
        assert_eq!(report.participation.validated_peers(), 3);
        assert!(report.participation.is_claimable());
        assert!(require_runnable(&report).is_ok());
    }

    #[test]
    fn a_symlink_or_a_directory_is_not_a_record() {
        let directory = tempfile::tempdir().expect("temp dir");
        let data_dir = directory.path();
        write_records(data_dir, 2);
        let netdb = data_dir.join("netdb").join("routers");
        // A directory and a symlink are both refused: a record is a regular
        // file the router wrote, so neither can inflate the count.
        std::fs::create_dir(netdb.join("not-a-record")).expect("create nested directory");
        #[cfg(unix)]
        std::os::unix::fs::symlink(netdb.join(format!("{:064x}", 0)), netdb.join("link"))
            .expect("create symlink");

        let report = HealthReport::inspect(&config_for(data_dir));
        assert_eq!(report.netdb_records, 2);
    }

    #[test]
    fn the_default_configuration_binds_loopback_only_and_enables_nothing() {
        let directory = tempfile::tempdir().expect("temp dir");
        let report = HealthReport::inspect(&config_for(directory.path()));
        assert_eq!(report.non_loopback_binds, 0);
        assert!(
            report.listeners.iter().all(|listener| !listener.enabled),
            "the default posture enables no listener"
        );
        assert!(
            report
                .listeners
                .iter()
                .all(|listener| listener.loopback || !listener.enabled)
        );
    }
}
