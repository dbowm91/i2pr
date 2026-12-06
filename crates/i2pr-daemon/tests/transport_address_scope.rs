//! Plan 557's lane: the transport address scope is an operator precondition.
//!
//! The plan grants exactly two permissions per surface and nothing else. This
//! lane is the behavioural matrix the plan asks for:
//!
//! - neither key: today's loopback scopes, byte for byte;
//! - `dial` only: a globally routable peer is admitted, the bind stays
//!   loopback;
//! - `bind` only: a non-loopback literal may be occupied, the dial scope
//!   stays loopback;
//! - both: both directions widen, and neither publication nor advertisement
//!   moves.
//!
//! Every case drives the real parser, the real activation gate, the real
//! socket-config selector and the real dial-target constructors. Nothing here
//! opens a socket, and nothing needs a host.
#![forbid(unsafe_code)]

use i2pr_daemon::config::{Config, Ntcp2QualificationProfile, Ssu2QualificationProfile};
use i2pr_daemon::ntcp2_activation::ntcp2_activation_scope;
use i2pr_daemon::router_i2np::{daemon_dial_target_for_profile, ssu2_socket_config_from};
use i2pr_proto::Hash;
use i2pr_runtime::{IntroKey, Ntcp2DialScope, Ssu2PublicKey};
use std::net::SocketAddr;

/// Parses one configuration with a fixed, non-existent data directory. The
/// parser is pure: it must not create the directory.
fn parse(body: &str) -> Result<Config, i2pr_daemon::config::ConfigError> {
    let data_dir = std::env::temp_dir().join("i2pr-plan-557-lane-state");
    Config::parse(&format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n{body}",
        data_dir.to_string_lossy()
    ))
}

fn config(body: &str) -> Config {
    parse(body).expect("configuration must parse")
}

/// Whether the SSU2 dial-target selector admits one literal under a profile
/// and the operator's dial authority.
fn ssu2_target(address: &str, profile: Ssu2QualificationProfile, public_dial: bool) -> bool {
    let hash = Hash::from_bytes([0x44; 32]);
    let static_key = Ssu2PublicKey::new([0x55; 32]).expect("static key");
    let intro = IntroKey::new([0x66; 32]);
    let address: SocketAddr = address.parse().expect("dial address");
    daemon_dial_target_for_profile(hash, address, static_key, intro, profile, public_dial).is_ok()
}

const NTCP2_BASE: &str = "[transport.ntcp2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_address = \"127.0.0.1\"\nlisten_port = 44321\n";
const SSU2_BASE: &str = "[ssu2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_ipv4 = \"127.0.0.1\"\nport = 44123\n";

#[test]
fn ntcp2_neither_key_keeps_the_loopback_scope() {
    let config = config(NTCP2_BASE);
    assert!(!config.transport.ntcp2.public_bind);
    assert!(!config.transport.ntcp2.public_dial);
    let scope = ntcp2_activation_scope(&config.transport.ntcp2).expect("controlled profile");
    assert_eq!(scope, Ntcp2DialScope::Loopback);
    assert!(scope.admits("127.0.0.1".parse().expect("address")));
    assert!(!scope.admits("192.168.10.25".parse().expect("address")));
    assert!(!scope.admits("8.8.8.8".parse().expect("address")));
}

#[test]
fn ntcp2_dial_only_widens_dial_not_bind() {
    let config = config(&format!("{NTCP2_BASE}public_dial = true\n"));
    assert!(config.transport.ntcp2.public_dial);
    assert!(!config.transport.ntcp2.public_bind);
    assert_eq!(
        config.transport.ntcp2.bind_address,
        "127.0.0.1".parse::<std::net::IpAddr>().expect("loopback")
    );
    let scope = ntcp2_activation_scope(&config.transport.ntcp2).expect("public dial");
    assert_eq!(scope, Ntcp2DialScope::Public);
    assert!(scope.admits("8.8.8.8".parse().expect("address")));
    assert!(!scope.admits("127.0.0.1".parse().expect("address")));
    assert!(!scope.admits("192.168.10.25".parse().expect("address")));
}

#[test]
fn ntcp2_bind_only_widens_bind_not_dial() {
    let config = config(&format!(
        "{}\n",
        NTCP2_BASE.replace("127.0.0.1", "198.51.100.9").replace(
            "listen_port = 44321",
            "listen_port = 44321\npublic_bind = true"
        )
    ));
    assert!(config.transport.ntcp2.public_bind);
    assert!(!config.transport.ntcp2.public_dial);
    let scope = ntcp2_activation_scope(&config.transport.ntcp2).expect("public bind");
    assert_eq!(scope, Ntcp2DialScope::Loopback);
    assert!(scope.admits("127.0.0.1".parse().expect("address")));
    assert!(!scope.admits("8.8.8.8".parse().expect("address")));
}

#[test]
fn ntcp2_both_keys_grant_both_directions() {
    let config = config(&format!(
        "{}\n",
        NTCP2_BASE.replace("127.0.0.1", "198.51.100.9").replace(
            "listen_port = 44321",
            "listen_port = 44321\npublic_bind = true\npublic_dial = true",
        )
    ));
    assert!(config.transport.ntcp2.public_bind);
    assert!(config.transport.ntcp2.public_dial);
    assert_eq!(
        ntcp2_activation_scope(&config.transport.ntcp2).expect("both"),
        Ntcp2DialScope::Public
    );
}

#[test]
fn ssu2_neither_key_keeps_the_loopback_bind_and_dial() {
    let config = config(SSU2_BASE);
    assert!(!config.ssu2.public_bind);
    assert!(!config.ssu2.public_dial);
    let sockets = ssu2_socket_config_from(&config.ssu2).expect("loopback sockets");
    assert_eq!(
        sockets.ipv4,
        Some("127.0.0.1:44123".parse().expect("socket"))
    );
    assert!(ssu2_target(
        "127.0.0.1:19002",
        Ssu2QualificationProfile::ControlledLoopback,
        false
    ));
    assert!(!ssu2_target(
        "8.8.8.8:19002",
        Ssu2QualificationProfile::ControlledLoopback,
        false
    ));
}

#[test]
fn ssu2_dial_only_admits_a_public_literal_and_keeps_the_loopback_bind() {
    let config = config(&format!("{SSU2_BASE}public_dial = true\n"));
    assert!(config.ssu2.public_dial);
    assert!(!config.ssu2.public_bind);
    assert_eq!(
        ssu2_socket_config_from(&config.ssu2)
            .expect("loopback sockets")
            .ipv4,
        Some("127.0.0.1:44123".parse().expect("socket"))
    );
    assert!(ssu2_target(
        "8.8.8.8:19002",
        Ssu2QualificationProfile::ControlledLoopback,
        true
    ));
    for refused in ["127.0.0.1:19002", "192.168.1.10:19002", "192.0.2.1:19002"] {
        assert!(
            !ssu2_target(refused, Ssu2QualificationProfile::ControlledLoopback, true),
            "{refused}"
        );
    }
}

#[test]
fn ssu2_bind_only_admits_a_non_loopback_bind_and_keeps_the_loopback_dial() {
    let config = config(&format!(
        "{}\n",
        SSU2_BASE
            .replace("127.0.0.1", "198.51.100.9")
            .replace("port = 44123", "port = 44123\npublic_bind = true")
    ));
    assert!(config.ssu2.public_bind);
    assert!(!config.ssu2.public_dial);
    assert_eq!(
        ssu2_socket_config_from(&config.ssu2)
            .expect("operator bind")
            .ipv4,
        Some("198.51.100.9:44123".parse().expect("socket"))
    );
    assert!(!ssu2_target(
        "8.8.8.8:19002",
        Ssu2QualificationProfile::ControlledLoopback,
        false
    ));
}

#[test]
fn ssu2_both_keys_grant_both_directions() {
    let config = config(&format!(
        "{}\n",
        SSU2_BASE.replace("127.0.0.1", "198.51.100.9").replace(
            "port = 44123",
            "port = 44123\npublic_bind = true\npublic_dial = true",
        )
    ));
    assert!(config.ssu2.public_bind);
    assert!(config.ssu2.public_dial);
    assert!(ssu2_socket_config_from(&config.ssu2).is_ok());
    assert!(ssu2_target(
        "8.8.8.8:19002",
        Ssu2QualificationProfile::ControlledLoopback,
        true
    ));
}

#[test]
fn the_keys_grant_neither_publication_nor_advertisement() {
    let ntcp2 = config(&format!("{NTCP2_BASE}public_dial = true\n"));
    assert!(!ntcp2.ssu2.advertise);
    assert!(!ntcp2.ssu2.publish_bound_address);
    let ssu2 = config(&format!(
        "{}\n",
        SSU2_BASE.replace(
            "port = 44123",
            "port = 44123\npublic_dial = true\npublic_bind = true",
        )
    ));
    assert!(!ssu2.ssu2.advertise);
    assert!(!ssu2.ssu2.publish_bound_address);
}

#[test]
fn non_unicast_bind_literals_are_refused_under_every_bind_authority() {
    for literal in ["0.0.0.0", "224.0.0.1", "::", "ff02::1"] {
        let ntcp2 = format!(
            "{}\n",
            NTCP2_BASE.replace("127.0.0.1", literal).replace(
                "listen_port = 44321",
                "listen_port = 44321\npublic_bind = true"
            )
        );
        assert!(parse(&ntcp2).is_err(), "NTCP2 {literal}");
        let ssu2 = format!(
            "{}\n",
            SSU2_BASE
                .replace("127.0.0.1", literal)
                .replace("port = 44123", "port = 44123\npublic_bind = true")
        );
        assert!(parse(&ssu2).is_err(), "SSU2 {literal}");
    }
}

#[test]
fn the_operator_keys_are_refused_on_both_private_lan_profiles() {
    let ntcp2 = "[transport.ntcp2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_address = \"192.168.10.25\"\nlisten_port = 44321\npublic_dial = true\n[ssu2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"192.168.10.25\"\nport = 44123\n";
    assert!(parse(ntcp2).is_err());
    let ntcp2 = "[transport.ntcp2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_address = \"127.0.0.1\"\nlisten_port = 44321\n[ssu2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"192.168.10.25\"\nport = 44123\npublic_bind = true\n";
    assert!(parse(ntcp2).is_err());
}

#[test]
fn the_private_lan_profiles_keep_their_own_admission_sets() {
    let config = config(
        "[transport.ntcp2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_address = \"192.168.10.25\"\nlisten_port = 44321\n[ssu2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"192.168.10.25\"\nport = 44123\n",
    );
    assert_eq!(
        config.transport.ntcp2.qualification_profile,
        Ntcp2QualificationProfile::PrivateLanQualification
    );
    let scope = ntcp2_activation_scope(&config.transport.ntcp2).expect("private LAN");
    assert_eq!(scope, Ntcp2DialScope::PrivateLan);
    assert!(scope.admits("10.0.0.1".parse().expect("address")));
    assert!(!scope.admits("8.8.8.8".parse().expect("address")));
    assert!(!scope.admits("127.0.0.1".parse().expect("address")));
    assert!(ssu2_target(
        "192.168.10.25:19002",
        Ssu2QualificationProfile::PrivateLan,
        false
    ));
    assert!(!ssu2_target(
        "8.8.8.8:19002",
        Ssu2QualificationProfile::PrivateLan,
        false
    ));
}
