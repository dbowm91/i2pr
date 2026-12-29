//! `i2pr` executable entry point.

use std::process::ExitCode as ProcessExitCode;

use clap::Parser;
use i2pr_daemon::cli::{Cli, Command};
use i2pr_daemon::error::ExitCode;

fn main() -> ProcessExitCode {
    let cli = Cli::parse();
    match i2pr_daemon::execute(cli) {
        Ok(i2pr_daemon::CommandOutcome::Validated { dry_run, config }) => {
            i2pr_daemon::initialize_logging(&config.logging);
            if dry_run {
                println!(
                    "configuration is valid; dry run complete (no network or persistent state was touched)"
                );
            } else {
                println!("configuration is valid; no network or persistent state was touched");
            }
            if let Some(mtu) = config.ssu2.qualification_mtu {
                let family = if config.ssu2.bind_ipv6.is_some() {
                    "ipv6"
                } else {
                    "ipv4"
                };
                println!(
                    "ssu2 qualification_mtu={mtu} family={family} scope=loopback-only (configured handshake ceiling; not path MTU evidence)"
                );
            }
            ProcessExitCode::SUCCESS
        }
        Ok(i2pr_daemon::CommandOutcome::IdentityGenerated { path }) => {
            println!("router identity generated and stored at {}", path.display());
            ProcessExitCode::SUCCESS
        }
        Ok(i2pr_daemon::CommandOutcome::IdentityInspected { path, summary }) => {
            println!(
                "router identity is valid at {}; signing algorithm type {}, encryption algorithm type {}; private material was not displayed",
                path.display(),
                summary.signing_algorithm,
                summary.encryption_algorithm
            );
            ProcessExitCode::SUCCESS
        }
        Ok(i2pr_daemon::CommandOutcome::AnchorsVerified {
            configured,
            verified,
            // The audit refuses through `DaemonError::AnchorsRefused`, so an
            // `Ok` outcome carries no refusals by construction.
            refusals: _,
        }) => {
            // Counts and stable labels only. No path, no key, no
            // certificate byte reaches the operator's terminal or a log.
            println!(
                "reseed anchors verified: {verified} of {configured} configured anchor(s) admitted"
            );
            if configured == 0 {
                // An empty anchor set is *admissible and useless*: it is a
                // valid configuration that guarantees the typed
                // `no-peer-set` participation refusal, so say so here rather
                // than let the operator discover it at start-up.
                println!(
                    "no reseed anchors are configured: the router will refuse network participation (no-peer-set) until at least one is pinned"
                );
            }
            ProcessExitCode::SUCCESS
        }
        Ok(i2pr_daemon::CommandOutcome::AdvertisementVerified { counts, tier }) => {
            // Counts and stable labels only. No record path, no
            // router hash, no peer datum. Reporting the tier is what makes the
            // admission auditable: the operator sees which rung was satisfied,
            // not merely that some check passed.
            println!(
                "advertisement evidence verified: rows={} families={} inbound_families={} tier={}",
                counts.rows,
                counts.families,
                counts.inbound_families,
                tier.label()
            );
            ProcessExitCode::SUCCESS
        }
        Ok(i2pr_daemon::CommandOutcome::HealthReported { report }) => {
            // Counts and stable labels only. The identity is
            // described by its algorithm type codes, the NetDB by a count,
            // and the anchors by the same labels the pre-flight uses.
            match report.identity {
                i2pr_daemon::health::IdentityHealth::Present {
                    signing_algorithm,
                    encryption_algorithm,
                } => println!(
                    "identity=present signing_type={signing_algorithm} encryption_type={encryption_algorithm}"
                ),
                i2pr_daemon::health::IdentityHealth::Absent => println!("identity=absent"),
            }
            println!(
                "netdb_records={}{}",
                report.netdb_records,
                if report.netdb_truncated {
                    " (scan stopped at its ceiling)"
                } else {
                    ""
                }
            );
            let refusals = if report.anchor_refusals.is_empty() {
                "none".to_owned()
            } else {
                report
                    .anchor_refusals
                    .iter()
                    .map(|refusal| format!("{} x{}", refusal.reason, refusal.count))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            println!(
                "reseed_anchors configured={} verified={} refusals={}",
                report.anchors_configured, report.anchors_verified, refusals
            );
            match report.participation.refusal() {
                Some(reason) => println!(
                    "participation=refused reason={} remedy={} validated_peers={}",
                    reason.label(),
                    reason.remedy(),
                    report.participation.validated_peers()
                ),
                None => println!(
                    "participation=claimable validated_peers={}",
                    report.participation.validated_peers()
                ),
            }
            for listener in &report.listeners {
                println!(
                    "listener {} enabled={} loopback={}",
                    listener.label, listener.enabled, listener.loopback
                );
            }
            println!("non_loopback_binds={}", report.non_loopback_binds);
            // The report is printed in full **before** the exit decision, so a
            // router with no identity still tells the operator what it knows
            // and then fails with the identity category.
            match i2pr_daemon::health::require_runnable(&report) {
                Ok(()) => ProcessExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("error: {error}");
                    process_exit(error.exit_code())
                }
            }
        }
        Ok(i2pr_daemon::CommandOutcome::RunReady { config }) => {
            i2pr_daemon::initialize_logging(&config.logging);
            let result = i2pr_runtime::run_blocking(i2pr_daemon::run_daemon(config));
            match result {
                Ok(()) => {
                    println!("router shutdown cleanly");
                    ProcessExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("error: {error}");
                    process_exit(error.exit_code())
                }
            }
        }
        Err(error) => {
            eprintln!("error: {error}");
            process_exit(error.exit_code())
        }
    }
}

fn process_exit(code: ExitCode) -> ProcessExitCode {
    ProcessExitCode::from(code.as_i32() as u8)
}

#[allow(dead_code)]
fn _command_name(command: &Command) -> &'static str {
    match command {
        Command::CheckConfig(_) => "check-config",
        Command::Identity { .. } => "identity",
        Command::Run(_) => "run",
        Command::ReseedAnchors { .. } => "reseed-anchors",
        Command::Advertisement { .. } => "advertisement",
        Command::Health(_) => "health",
    }
}
