//! Ordinary runs compile the ignored public-join tests and execute only the
//! preflight. The ignored tests fail closed when their environment is
//! absent, and they refuse a config that is not the tier they measure
//! before any dial.

#![forbid(unsafe_code)]

use std::net::SocketAddr;

use i2pr_daemon::config::{Config, Ssu2QualificationProfile};
use i2pr_proto::Hash;
use i2pr_runtime::{IntroKey, Ssu2DialTarget, Ssu2PublicKey};
use i2pr_transport::PeerId;

fn env_or_fail(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing required env {name}"))
}

fn r1_config(dir: &std::path::Path, dial: bool, profile: &str, bind: &str) -> String {
    format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n[netdb]\nenabled = true\n[ssu2]\nenabled = true\nqualification_profile = \"{profile}\"\nbind_ipv4 = \"{bind}\"\nport = 12345\npublic_dial = {dial}\npublic_bind = false\npublish_bound_address = false\n[reseed]\nenabled = true\n[[reseed.sources]]\nurl = \"https://one.example/i2pseeds.su3?netid=2\"\nsigner_id = \"one\"\ncertificate_path = {:?}\n[[reseed.sources]]\nurl = \"https://two.example/i2pseeds.su3?netid=2\"\nsigner_id = \"two\"\ncertificate_path = {:?}\n",
        dir.join("state").to_string_lossy(),
        dir.join("one.der").to_string_lossy(),
        dir.join("two.der").to_string_lossy(),
    )
}

fn r1_preflight(config: &Config) -> Result<(), &'static str> {
    if !config.ssu2.enabled {
        return Err("ssu2 is disabled");
    }
    if config.ssu2.qualification_profile != Ssu2QualificationProfile::ControlledLoopback {
        return Err("the private-LAN profile is not R1");
    }
    if !config.ssu2.public_dial {
        return Err("public_dial is false");
    }
    if config.ssu2.public_bind || config.ssu2.publish_bound_address {
        return Err("R1 does not bind or publish an address");
    }
    if !config.reseed.enabled || !config.netdb.enabled {
        return Err("reseed and netdb must be enabled");
    }
    Ok(())
}

fn membership_preflight(config: &Config) -> Result<(), &'static str> {
    if !config.ssu2.enabled {
        return Err("ssu2 is disabled");
    }
    if config.ssu2.qualification_profile != Ssu2QualificationProfile::ControlledLoopback {
        return Err("the private-LAN profile is not the public join");
    }
    if !config.ssu2.public_dial {
        return Err("public_dial is false");
    }
    if config.ssu2.publish_bound_address {
        return Err("the join does not publish a bound address");
    }
    if config.ssu2.advertise || config.floodfill.enabled {
        return Err("the join does not advertise or serve as floodfill");
    }
    if !config.ssu2.peer_pool {
        return Err("peer_pool must be enabled");
    }
    if !config.reseed.enabled || !config.netdb.enabled {
        return Err("reseed and netdb must be enabled");
    }
    if config.transport.ntcp2.enabled {
        return Err("NTCP2 stays off");
    }
    Ok(())
}

fn membership_config(dir: &std::path::Path) -> String {
    r1_config(dir, true, "controlled_loopback", "127.0.0.1").replace(
        "public_bind = false",
        "public_bind = false\npeer_pool = true",
    )
}

fn address_is_globally_routable(address: SocketAddr) -> bool {
    let hash = Hash::from_bytes([0x71; 32]);
    let static_key = Ssu2PublicKey::new([0x72; 32]).expect("static");
    let intro = IntroKey::new([0x73; 32]);
    Ssu2DialTarget::new_public(PeerId::from_hash(hash), hash, address, static_key, intro).is_ok()
}

fn r2_preflight(config: &Config) -> Result<(), &'static str> {
    if !config.ssu2.enabled || !config.reseed.enabled || !config.netdb.enabled {
        return Err("reseed and netdb must be enabled");
    }
    if config.ssu2.qualification_profile != Ssu2QualificationProfile::ControlledLoopback {
        return Err("the private-LAN profile is not R2-public");
    }
    if !config.ssu2.public_dial {
        return Err("public_dial is false");
    }
    if !config.ssu2.public_bind || !config.ssu2.publish_bound_address {
        return Err("publish_bound_address requires public_bind");
    }
    let Some(bind) = config.ssu2.bind_ipv4 else {
        return Err("R2-public binds an IPv4 literal");
    };
    let address = SocketAddr::new(bind, config.ssu2.port);
    if !address_is_globally_routable(address) {
        return Err("the bind is loopback, RFC1918, or otherwise not globally routable");
    }
    Ok(())
}

#[test]
fn r1_preflight_refuses_a_profile_that_cannot_dial_the_public_network() {
    let directory = tempfile::tempdir().expect("temp");
    let refused_dial = Config::parse(&r1_config(
        directory.path(),
        false,
        "controlled_loopback",
        "127.0.0.1",
    ))
    .expect("public_dial false parses");
    assert_eq!(r1_preflight(&refused_dial), Err("public_dial is false"));
    let private_lan = Config::parse(&r1_config(
        directory.path(),
        false,
        "private_lan_qualification",
        "192.168.1.20",
    ))
    .expect("private-LAN config parses");
    assert_eq!(
        r1_preflight(&private_lan),
        Err("the private-LAN profile is not R1")
    );
    let admitted = Config::parse(&r1_config(
        directory.path(),
        true,
        "controlled_loopback",
        "127.0.0.1",
    ))
    .expect("public dial parses");
    assert_eq!(r1_preflight(&admitted), Ok(()));
    let widened = Config::parse(&r1_config(
        directory.path(),
        true,
        "private_lan_qualification",
        "192.168.1.20",
    ));
    assert!(
        widened.is_err(),
        "public_dial on the private-LAN profile is refused at parse, before any dial"
    );
}

#[test]
fn r2_preflight_refuses_publish_without_a_globally_routable_bind() {
    let directory = tempfile::tempdir().expect("temp");
    let without_bind = Config::parse(&format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n[netdb]\nenabled = true\n[ssu2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_ipv4 = \"127.0.0.1\"\nport = 12345\npublic_dial = true\npublic_bind = false\npublish_bound_address = true\n[reseed]\nenabled = true\n[[reseed.sources]]\nurl = \"https://one.example/i2pseeds.su3?netid=2\"\nsigner_id = \"one\"\ncertificate_path = \"one.der\"\n[[reseed.sources]]\nurl = \"https://two.example/i2pseeds.su3?netid=2\"\nsigner_id = \"two\"\ncertificate_path = \"two.der\"\n",
        directory.path().join("state").to_string_lossy()
    ))
    .expect("publish without bind parses");
    assert_eq!(
        r2_preflight(&without_bind),
        Err("publish_bound_address requires public_bind")
    );
    // `public_bind` admits loopback and any other non-loopback unicast,
    // including RFC1918. R2-public is the stricter public-set rule, applied
    // here before any session.
    let loopback = Config::parse(&format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n[netdb]\nenabled = true\n[ssu2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_ipv4 = \"127.0.0.1\"\nport = 12345\npublic_dial = true\npublic_bind = true\npublish_bound_address = true\n[reseed]\nenabled = true\n[[reseed.sources]]\nurl = \"https://one.example/i2pseeds.su3?netid=2\"\nsigner_id = \"one\"\ncertificate_path = \"one.der\"\n[[reseed.sources]]\nurl = \"https://two.example/i2pseeds.su3?netid=2\"\nsigner_id = \"two\"\ncertificate_path = \"two.der\"\n",
        directory.path().join("state").to_string_lossy()
    ))
    .expect("loopback public_bind parses");
    assert_eq!(
        r2_preflight(&loopback),
        Err("the bind is loopback, RFC1918, or otherwise not globally routable")
    );
    let rfc1918 = Config::parse(&format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n[netdb]\nenabled = true\n[ssu2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_ipv4 = \"192.168.1.20\"\nport = 12345\npublic_dial = true\npublic_bind = true\npublish_bound_address = true\n[reseed]\nenabled = true\n[[reseed.sources]]\nurl = \"https://one.example/i2pseeds.su3?netid=2\"\nsigner_id = \"one\"\ncertificate_path = \"one.der\"\n[[reseed.sources]]\nurl = \"https://two.example/i2pseeds.su3?netid=2\"\nsigner_id = \"two\"\ncertificate_path = \"two.der\"\n",
        directory.path().join("state").to_string_lossy()
    ))
    .expect("RFC1918 public_bind parses");
    assert_eq!(
        r2_preflight(&rfc1918),
        Err("the bind is loopback, RFC1918, or otherwise not globally routable")
    );
    let documentation = Config::parse(&format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n[netdb]\nenabled = true\n[ssu2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_ipv4 = \"192.0.2.1\"\nport = 12345\npublic_dial = true\npublic_bind = true\npublish_bound_address = true\n[reseed]\nenabled = true\n[[reseed.sources]]\nurl = \"https://one.example/i2pseeds.su3?netid=2\"\nsigner_id = \"one\"\ncertificate_path = \"one.der\"\n[[reseed.sources]]\nurl = \"https://two.example/i2pseeds.su3?netid=2\"\nsigner_id = \"two\"\ncertificate_path = \"two.der\"\n",
        directory.path().join("state").to_string_lossy()
    ))
    .expect("documentation-range public_bind parses");
    assert_eq!(
        r2_preflight(&documentation),
        Err("the bind is loopback, RFC1918, or otherwise not globally routable")
    );
    let admitted = Config::parse(&format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n[netdb]\nenabled = true\n[ssu2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_ipv4 = \"8.8.8.8\"\nport = 12345\npublic_dial = true\npublic_bind = true\npublish_bound_address = true\n[reseed]\nenabled = true\n[[reseed.sources]]\nurl = \"https://one.example/i2pseeds.su3?netid=2\"\nsigner_id = \"one\"\ncertificate_path = \"one.der\"\n[[reseed.sources]]\nurl = \"https://two.example/i2pseeds.su3?netid=2\"\nsigner_id = \"two\"\ncertificate_path = \"two.der\"\n",
        directory.path().join("state").to_string_lossy()
    ))
    .expect("globally routable public_bind parses");
    assert_eq!(r2_preflight(&admitted), Ok(()));
    let private_lan = Config::parse(&format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n[netdb]\nenabled = true\n[ssu2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"192.168.1.20\"\nport = 12345\npublic_dial = true\npublic_bind = true\npublish_bound_address = true\n[reseed]\nenabled = true\n[[reseed.sources]]\nurl = \"https://one.example/i2pseeds.su3?netid=2\"\nsigner_id = \"one\"\ncertificate_path = \"one.der\"\n[[reseed.sources]]\nurl = \"https://two.example/i2pseeds.su3?netid=2\"\nsigner_id = \"two\"\ncertificate_path = \"two.der\"\n",
        directory.path().join("state").to_string_lossy()
    ));
    assert!(
        private_lan.is_err(),
        "public_bind on the private-LAN profile is refused at parse, before any session"
    );
}

#[test]
fn membership_preflight_admits_only_the_ssu2_only_join_posture() {
    let directory = tempfile::tempdir().expect("temp");
    let base = membership_config(directory.path());
    let admitted = Config::parse(&base).expect("membership config parses");
    assert_eq!(membership_preflight(&admitted), Ok(()));
    let without_pool = Config::parse(&r1_config(
        directory.path(),
        true,
        "controlled_loopback",
        "127.0.0.1",
    ))
    .expect("config without pool parses");
    assert_eq!(
        membership_preflight(&without_pool),
        Err("peer_pool must be enabled")
    );
    let ntcp2 = Config::parse(&format!(
        "{base}\n[transport.ntcp2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_address = \"127.0.0.1\"\nlisten_port = 44321\n"
    ))
    .expect("ntcp2 config parses");
    assert_eq!(membership_preflight(&ntcp2), Err("NTCP2 stays off"));
    let published = Config::parse(&base.replace(
        "publish_bound_address = false",
        "publish_bound_address = true",
    ))
    .expect("published config parses");
    assert_eq!(
        membership_preflight(&published),
        Err("the join does not publish a bound address")
    );
}

#[tokio::test]
#[ignore = "Plan 574 public join; requires I2PR_PUBLIC_JOIN_MEMBERSHIP_CONFIG and I2PR_PUBLIC_JOIN_MEMBERSHIP_EVIDENCE"]
async fn public_join_membership_three_facts() {
    let config_path = env_or_fail("I2PR_PUBLIC_JOIN_MEMBERSHIP_CONFIG");
    let evidence_path = env_or_fail("I2PR_PUBLIC_JOIN_MEMBERSHIP_EVIDENCE");
    let text = std::fs::read_to_string(&config_path).expect("read config");
    let config = Config::parse(&text).unwrap_or_else(|error| {
        panic!("config refused before dial: {error}");
    });
    membership_preflight(&config).unwrap_or_else(|reason| panic!("refused before dial: {reason}"));
    let evidence = std::fs::read_to_string(&evidence_path).expect("read evidence");
    let lines: Vec<&str> = evidence.lines().collect();
    for required in [
        "tier=join",
        "ignore_gate=1",
        "session_established=1",
        "participant_i2np=DatabaseLookup",
        "participant_i2np_before_shutdown=1",
        "local_caps_f=0",
    ] {
        assert!(
            lines.contains(&required),
            "membership evidence lacks {required}"
        );
    }
    for key in [
        "confirmed_address_required",
        "self_store_required",
        "correlated_self_lookup_required",
        "delivery_status_required",
        "peer_test_required",
        "sessions_after_shutdown_required",
    ] {
        let expected = format!("{key}=0");
        assert!(
            lines.contains(&expected.as_str()),
            "membership evidence lacks {expected}"
        );
    }
    let field = |name: &str| -> Option<String> {
        lines
            .iter()
            .find_map(|line| line.strip_prefix(&format!("{name}=")).map(str::to_owned))
    };
    let routers: u32 = field("netdb_routers")
        .expect("netdb_routers")
        .parse()
        .expect("netdb_routers integer");
    let floodfills: u32 = field("netdb_floodfills")
        .expect("netdb_floodfills")
        .parse()
        .expect("netdb_floodfills integer");
    assert!(routers >= 50);
    assert!(floodfills >= 5);
    let prefix = field("peer_hash_prefix").expect("peer_hash_prefix");
    assert_eq!(prefix.len(), 8);
    assert!(
        prefix
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
    let reply = field("lookup_reply").expect("lookup_reply");
    assert!(matches!(
        reply.as_str(),
        "none" | "DatabaseStore" | "DatabaseSearchReply"
    ));
}

#[tokio::test]
#[ignore = "Plan 571 public R1; requires I2PR_PUBLIC_JOIN_R1_CONFIG and I2PR_PUBLIC_JOIN_R1_EVIDENCE"]
async fn public_join_r1_one_session_to_a_public_floodfill() {
    let config_path = env_or_fail("I2PR_PUBLIC_JOIN_R1_CONFIG");
    let _evidence_path = env_or_fail("I2PR_PUBLIC_JOIN_R1_EVIDENCE");
    let text = std::fs::read_to_string(&config_path).expect("read config");
    let config = Config::parse(&text).unwrap_or_else(|error| {
        panic!("config refused before dial: {error}");
    });
    r1_preflight(&config).unwrap_or_else(|reason| panic!("refused before dial: {reason}"));
    panic!(
        "Plan 571 stage session-not-measured: the config passed the gate and this process has no operator-authorized public egress measurement"
    );
}

#[tokio::test]
#[ignore = "Plan 572 public R2; requires I2PR_PUBLIC_JOIN_R2_CONFIG and I2PR_PUBLIC_JOIN_R2_EVIDENCE"]
async fn public_join_r2_publish_a_globally_routable_address() {
    let config_path = env_or_fail("I2PR_PUBLIC_JOIN_R2_CONFIG");
    let _evidence_path = env_or_fail("I2PR_PUBLIC_JOIN_R2_EVIDENCE");
    let text = std::fs::read_to_string(&config_path).expect("read config");
    let config = Config::parse(&text).unwrap_or_else(|error| {
        panic!("config refused before any session: {error}");
    });
    r2_preflight(&config).unwrap_or_else(|reason| panic!("refused before any session: {reason}"));
    panic!(
        "Plan 572 stage delivery-status-not-measured: Plan 549 and Plan 571 have no passing public measurement on this host"
    );
}
