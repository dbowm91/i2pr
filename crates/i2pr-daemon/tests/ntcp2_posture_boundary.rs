//! The guard: the tree's recorded NTCP2 posture is **SSU2-only in
//! production**.
//!
//! The decision this guard protects is written in specs/CONFORMANCE.md
//! ("NTCP2 is SSU2-only in production"). It was derived from the
//! closure records, not from prose: the chain is stopped at
//! noise_authenticated, the one reverse attempt closed an
//! attributed responder read with no shared helper token, the
//! normal-i2pd control never isolated its fixture, the
//! stock-to-i2pr direction never had a stock-owned send at all, and the only
//! passes outside a lab are the controlled-loopback ones. No stock
//! interoperability at a stated scope exists,
//! so nothing may be claimed and nothing may be published.
//!
//! Four rules, each with its own inverted probe:
//!
//! 1. **the default configuration opens no NTCP2 surface.** The defaults are
//!    off, and the pure activation gate refuses the default shape and every
//!    shape without an explicit profile.
//! 2. **an NTCP2 address is confined to a qualification profile.** Every
//!    NTCP2 RouterInfo is built from a profile-derived switch, from the
//!    listener's own endpoint, or from an endpoint the dial scope admits --
//!    and no scope admits a publicly routable literal.
//! 3. **an NTCP2 address reaches a peer only through the operator's
//!    publication authority.** This rule replaced an earlier one. It used to say the
//!    router's own publication owner names no NTCP2 address at all, which was
//!    true when no route existed by which one could be claimed and was
//!    therefore self-fulfilling. The replacement is stronger in both
//!    directions: no NTCP2 address reaches the published record **without the
//!    authority**, and none reaches it **at all** when the authority is
//!    absent. The SSU2-only builder still refuses any other style, the plain
//!    install gate still refuses a record that names an NTCP2 address, and the
//!    controlled dual-transport record is still a **local** NetDB publication
//!    the planner never refloods.
//! 4. **nothing is advertised and the matrix states the posture.** Every
//!    ntcp2.* inventory surface is unadvertised, the interoperability
//!    matrix's NTCP2 rows must not say "pending" and must not say "passed"
//!    without a closure record that exists on disk.
//!
//! Every rule reads the real tree, so it fails when the posture changes
//! without a new record. Every inverted probe mutates an in-memory copy, so a
//! rule cannot pass because it stopped looking. Nothing here needs a network,
//! a built binary, an environment variable, or a wall clock.

#![forbid(unsafe_code)]

#[path = "support/boundary_scan.rs"]
mod boundary_scan;

use boundary_scan::{skip_string_literal, strip_comments};

use i2pr_daemon::config::{Config, ConfigError, Ntcp2Config, Ntcp2QualificationProfile};
use i2pr_daemon::ntcp2_activation::{Ntcp2ActivationRefusal, ntcp2_activation_scope};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

const CONFIG: &str = "crates/i2pr-daemon/src/config.rs";
const ACTIVATION: &str = "crates/i2pr-daemon/src/ntcp2_activation.rs";
const COMPOSITION: &str = "crates/i2pr-daemon/src/lib.rs";
const ROUTER_I2NP: &str = "crates/i2pr-daemon/src/router_i2np.rs";
const FLOODFILL: &str = "crates/i2pr-daemon/src/floodfill.rs";
const SELF_PUBLICATION: &str = "crates/i2pr-daemon/src/self_publication.rs";
const ROUTER_PUBLICATION: &str = "crates/i2pr-daemon/src/router_info_publication.rs";
const NETDB_LOCAL: &str = "crates/i2pr-netdb/src/local.rs";
const SSU2_RUNTIME: &str = "crates/i2pr-runtime/src/ssu2_runtime.rs";
const NTCP2_RUNTIME: &str = "crates/i2pr-runtime/src/ntcp2_runtime.rs";
const CONFORMANCE: &str = "specs/CONFORMANCE.md";
const SUPPORT_TOML: &str = "specs/support.toml";

/// The decision heading the conformance document carries.
const DECISION_HEADING: &str = "## NTCP2 is SSU2-only in production (Plan 553";

/// The number of NTCP2 surfaces the inventory carries.
const NTCP2_SURFACE_COUNT: usize = 7;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// Reads one source file from the real tree.
fn source_of(relative: &str) -> String {
    let path = workspace_root().join(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("read {}: {error}", path.display());
    })
}

/// The default-shaped NTCP2 configuration: exactly what a configuration file
/// that never mentions the NTCP2 section produces.
fn default_shaped_config() -> Ntcp2Config {
    Ntcp2Config {
        publish_bound_address: false,
        enabled: false,
        qualification_profile: Ntcp2QualificationProfile::Disabled,
        bind_address: IpAddr::from([127, 0, 0, 1]),
        listen_port: 0,
        public_bind: false,
        public_dial: false,
        pq_hybrid_enabled: false,
        connect_timeout: Duration::from_millis(5_000),
        handshake_timeout: Duration::from_millis(30_000),
        read_idle_timeout: Duration::from_millis(120_000),
        write_timeout: Duration::from_millis(30_000),
        queue_wait_timeout: Duration::from_millis(5_000),
        drain_timeout: Duration::from_millis(5_000),
        max_active_links: 128,
        max_replay_entries: 256,
        ipv4_prefix: 24,
        ipv6_prefix: 64,
    }
}

/// Removes every test-only block, so a test mention cannot make a production
/// rule look satisfied (or violated).
fn strip_cfg_test_blocks(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(position) = rest.find("#[cfg(test)]") {
        out.push_str(&rest[..position]);
        let after_attribute = &rest[position + "#[cfg(test)]".len()..];
        let Some(open) = after_attribute.find('{') else {
            out.push_str(after_attribute);
            rest = "";
            break;
        };
        let mut depth = 0usize;
        let mut cursor = open;
        let bytes = after_attribute.as_bytes();
        while cursor < bytes.len() {
            match bytes[cursor] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        cursor += 1;
                        break;
                    }
                }
                _ => {}
            }
            cursor += 1;
        }
        for _ in after_attribute[..cursor].matches('\n') {
            out.push('\n');
        }
        rest = &after_attribute[cursor..];
    }
    out.push_str(rest);
    out
}

/// The production code view of a source file: no comments and no test-only
/// blocks.
fn code_view(source: &str) -> String {
    strip_cfg_test_blocks(&strip_comments(source))
}

/// Returns the body of the item whose text starts at the signature.
///
/// The body is the brace-balanced block that opens at the first open brace at
/// or after the signature. String literals are skipped, so a brace inside one
/// cannot unbalance the scan.
fn item_body(code: &str, signature: &str) -> Option<String> {
    let start = code.find(signature)?;
    let open = code[start + signature.len()..].find('{')? + start + signature.len();
    let bytes = code.as_bytes();
    let mut depth = 0usize;
    let mut cursor = open;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'"' => {
                cursor = skip_string_literal(bytes, cursor);
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(code[open + 1..cursor].to_owned());
                }
            }
            _ => {}
        }
        cursor += 1;
    }
    None
}

/// The surface blocks of the support inventory whose protocol is the given
/// one.
fn surfaces_with_protocol(inventory: &str, protocol: &str) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    for line in inventory.lines() {
        if line.trim() == "[[surface]]" {
            if let Some(block) = current.take() {
                blocks.push(block);
            }
            current = Some(String::new());
            continue;
        }
        if let Some(block) = current.as_mut() {
            block.push_str(line);
            block.push('\n');
        }
    }
    if let Some(block) = current {
        blocks.push(block);
    }
    let marker = format!("protocol = \"{protocol}\"");
    blocks
        .into_iter()
        .filter(|block| block.contains(&marker))
        .collect()
}

/// The id of one inventory surface, for a failure message.
fn surface_id(block: &str) -> &str {
    block
        .lines()
        .find_map(|line| line.trim().strip_prefix("id = \""))
        .and_then(|rest| rest.split('"').next())
        .unwrap_or("<unnamed surface>")
}

/// The separators a matrix row is split on when looking for a closure path.
const MATRIX_SEPARATORS: [char; 4] = ['|', '(', ')', '`'];

/// Returns whether one matrix row cites a closure record that exists on disk.
fn row_cites_an_existing_closure(row: &str) -> bool {
    let root = workspace_root();
    row.split(|character: char| character.is_whitespace() || MATRIX_SEPARATORS.contains(&character))
        .filter(|token| token.starts_with("plans/closure/") && token.ends_with(".md"))
        .any(|token| root.join(token).is_file())
}

/// The interoperability matrix's NTCP2 rows that contradict the posture.
///
/// A row contradicts the posture when it still says "pending" (the ambiguity
/// Ends), when it claims "passed" without a closure record, or when
/// it states neither "not claimed" nor a closure record at all.
fn dishonest_matrix_rows(document: &str) -> Vec<String> {
    let mut offenders = Vec::new();
    for line in document.lines() {
        let row = line.trim_start();
        if !row.starts_with("| NTCP2 |") {
            continue;
        }
        let cites_closure = row_cites_an_existing_closure(row);
        let states_posture = cites_closure || row.contains("not claimed");
        if row.contains("pending") || !states_posture || (row.contains("passed") && !cites_closure)
        {
            offenders.push(row.to_owned());
        }
    }
    offenders
}

struct Sources {
    config: String,
    activation: String,
    composition: String,
    router_i2np: String,
    floodfill: String,
    self_publication: String,
    router_publication: String,
    netdb_local: String,
    ssu2_runtime: String,
    ntcp2_runtime: String,
    conformance: String,
    support: String,
}

impl Sources {
    fn from_tree() -> Sources {
        Sources {
            config: source_of(CONFIG),
            activation: source_of(ACTIVATION),
            composition: source_of(COMPOSITION),
            router_i2np: source_of(ROUTER_I2NP),
            floodfill: source_of(FLOODFILL),
            self_publication: source_of(SELF_PUBLICATION),
            router_publication: source_of(ROUTER_PUBLICATION),
            netdb_local: source_of(NETDB_LOCAL),
            ssu2_runtime: source_of(SSU2_RUNTIME),
            ntcp2_runtime: source_of(NTCP2_RUNTIME),
            conformance: source_of(CONFORMANCE),
            support: source_of(SUPPORT_TOML),
        }
    }
}

// ---- 1. the default configuration opens no NTCP2 surface ----------------

fn rule_the_default_configuration_opens_no_ntcp2_surface(sources: &Sources) -> Option<String> {
    let config = code_view(&sources.config);
    let Some(enabled) = item_body(&config, "const fn default_ntcp2_enabled() -> bool") else {
        return Some("the NTCP2 enabled default helper is absent".to_owned());
    };
    if enabled.trim() != "false" {
        return Some("the NTCP2 transport must stay off by default".to_owned());
    }
    let Some(profile) = item_body(
        &config,
        "fn default_ntcp2_qualification_profile() -> String",
    ) else {
        return Some("the NTCP2 profile default helper is absent".to_owned());
    };
    if !profile.contains("String::from(\"disabled\")") {
        return Some("the NTCP2 qualification profile must default to disabled".to_owned());
    }
    let Some(port) = item_body(&config, "const fn default_ntcp2_listen_port() -> u16") else {
        return Some("the NTCP2 listen-port default helper is absent".to_owned());
    };
    if port.trim() != "0" {
        return Some("the NTCP2 listen port must default to the unset sentinel".to_owned());
    }
    // The service is registered only behind the switch: no other call site
    // exists, so a default configuration composes no NTCP2 owner at all.
    let composition = code_view(&sources.composition);
    let Some(call) = composition.find("register_ntcp2_service(") else {
        return Some("the composition root no longer registers an NTCP2 owner".to_owned());
    };
    let line_start = composition[..call]
        .rfind('\n')
        .map(|at| at + 1)
        .unwrap_or(0);
    let guard = composition[..line_start]
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    if guard.trim() != "if config.transport.ntcp2.enabled {" {
        return Some("the NTCP2 owner must be registered behind its own switch".to_owned());
    }
    // The pure gate is the authority on every activation, and it refuses the
    // default shape and every shape without an explicit profile.
    if ntcp2_activation_scope(&default_shaped_config()) != Err(Ntcp2ActivationRefusal::Disabled) {
        return Some("the activation gate must refuse the default configuration".to_owned());
    }
    let mut explicit_profile = default_shaped_config();
    explicit_profile.enabled = true;
    if ntcp2_activation_scope(&explicit_profile) != Err(Ntcp2ActivationRefusal::NoExplicitProfile) {
        return Some("an enabled surface without a profile must be refused".to_owned());
    }
    // The positive control: a profile that is admitted still activates, so
    // the rule above is a refusal and not a permanently closed gate.
    let mut admitted = default_shaped_config();
    admitted.enabled = true;
    admitted.qualification_profile = Ntcp2QualificationProfile::ControlledLoopback;
    admitted.listen_port = 40_123;
    if ntcp2_activation_scope(&admitted).is_err() {
        return Some("the controlled-loopback profile must still be admitted".to_owned());
    }
    if !code_view(&sources.activation).contains("NoExplicitProfile") {
        return Some("the activation gate must keep its named refusals".to_owned());
    }
    None
}

// ---- 2. an NTCP2 address is confined to a qualification profile --------

fn rule_an_ntcp2_address_is_confined_to_a_qualification_profile(
    sources: &Sources,
) -> Option<String> {
    let composition = code_view(&sources.composition);
    for needle in [
        "let dual_transport = controlled_dual_transport || private_lan_dual_transport;",
        "let private_lan_dual_transport = config.qualification_profile",
        "== crate::config::Ntcp2QualificationProfile::PrivateLanQualification",
        "controlled_dual_transport: config.floodfill.qualification_profile",
        "== crate::config::FloodfillQualificationProfile::ControlledLoopback,",
    ] {
        if !composition.contains(needle) {
            return Some(format!(
                "the dual-transport record must stay profile-derived: {needle}"
            ));
        }
    }
    // The single-transport NTCP2 record carries the listener's own endpoint,
    // so it cannot name an address the process does not hold.
    let Some(call) = composition.find("generate_controlled_ntcp2_router_info(") else {
        return Some("the controlled NTCP2 record generator has no call site".to_owned());
    };
    let call_text: String = composition[call..].chars().take(400).collect();
    for needle in ["listener.local_addr().ip()", "listener.local_addr().port()"] {
        if !call_text.contains(needle) {
            return Some(format!(
                "the single-transport record must use the listener endpoint: {needle}"
            ));
        }
    }
    // Every generator refuses an endpoint outside its scope.
    let router = code_view(&sources.router_i2np);
    let Some(single) = item_body(&router, "pub fn generate_controlled_ntcp2_router_info(") else {
        return Some("the controlled NTCP2 record generator is absent".to_owned());
    };
    if !single.contains("if !host.is_loopback() || port < 1024 {") {
        return Some("the controlled NTCP2 record must refuse a non-loopback host".to_owned());
    }
    let Some(scoped) = item_body(
        &router,
        "fn generate_scoped_dual_transport_router_info_with_policy(",
    ) else {
        return Some("the scoped dual-transport record generator is absent".to_owned());
    };
    for needle in [
        "if !scope.admits(ssu2_endpoint.ip())",
        "|| !scope.admits(ntcp2_endpoint.ip())",
        "|| (emit_pq_hybrid && scope != i2pr_runtime::Ntcp2DialScope::Loopback)",
    ] {
        if !scoped.contains(needle) {
            return Some(format!(
                "the dual-transport record must stay inside its scope: {needle}"
            ));
        }
    }
    let Some(controlled_call) =
        composition.find("generate_controlled_dual_transport_router_info_with_ntcp2_pq(")
    else {
        return Some(
            "the controlled dual record must receive the runtime hybrid policy".to_owned(),
        );
    };
    let controlled_call_text: String = composition[controlled_call..].chars().take(500).collect();
    if !controlled_call_text.contains("runtime_config.pq_hybrid_enabled,") {
        return Some(
            "the controlled record must follow the actual responder hybrid policy".to_owned(),
        );
    }
    // No scope admits a publicly routable literal, which is what makes the
    // confinement a posture rather than a naming convention.
    let ntcp2_runtime = code_view(&sources.ntcp2_runtime);
    let Some(admits) = item_body(&ntcp2_runtime, "pub fn admits(&self, ip: IpAddr) -> bool") else {
        return Some("the NTCP2 dial scope admission is absent".to_owned());
    };
    for needle in [
        "Self::Loopback => ip.is_loopback(),",
        "Self::PrivateLan => matches!(ip, IpAddr::V4(address) if address.is_private()),",
    ] {
        if !admits.contains(needle) {
            return Some(format!(
                "no NTCP2 scope may admit a public literal: {needle}"
            ));
        }
    }
    // The configuration layer refuses the same shapes before the gate runs.
    let config = code_view(&sources.config);
    if !config
        .contains("|| ntcp2.qualification_profile != Ntcp2QualificationProfile::ControlledLoopback")
    {
        return Some(
            "the controlled floodfill profile must require the controlled NTCP2 profile".to_owned(),
        );
    }
    if !config.contains("if !address.is_private() {") {
        return Some("the private-LAN profile must refuse a non-RFC1918 bind".to_owned());
    }
    None
}

// ---- 3. an NTCP2 address never reaches a peer --------------------------

fn rule_an_ntcp2_address_never_reaches_a_peer(sources: &Sources) -> Option<String> {
    // The router publication owner names no NTCP2 address of its own: the
    // dual record is built by the self-publication owner, which is the only
    // owner the operator's authority reaches.
    if code_view(&sources.router_publication).contains("NTCP2") {
        return Some("the router publication owner must name no NTCP2 address".to_owned());
    }
    // The replacement, direction one: the owner **has** an NTCP2 path,
    // and it is gated. Without the gate the owner would attach an address it
    // was merely handed, which is a publication nobody authorised.
    let owner = code_view(&sources.self_publication);
    let Some(decide) = item_body(&owner, "pub fn decide_ntcp2(") else {
        return Some("the self-publication owner has no NTCP2-aware decision".to_owned());
    };
    if !decide.contains("let published = if self.ntcp2_publish { ntcp2 } else { None };") {
        return Some(
            "the owner must gate the attached NTCP2 address on the operator's publication authority"
                .to_owned(),
        );
    }
    for ungated in [
        "build_record(bundle, None, ntcp2,",
        "build_record(bundle, Some(material), ntcp2,",
    ] {
        if owner.contains(ungated) {
            return Some(format!(
                "the owner must build from the gated address, not the supplied one: {ungated}"
            ));
        }
    }
    if !decide.contains("build_record(bundle, Some(material), published, now_ms)") {
        return Some("the owner must build the addressed record from the gated address".to_owned());
    }
    // Direction two: the address is published through **one** builder, the one
    // whose rule asks the structural question this crate can answer. A second
    // build site would be a second rule.
    let dual_sites = owner
        .matches("build_with_published_dual_transport_addresses(")
        .count();
    if dual_sites != 1 {
        return Some(format!(
            "the publishable dual record must have exactly one builder call, found {dual_sites}"
        ));
    }
    if !code_view(&sources.netdb_local).contains("fn is_published_ntcp2_address(") {
        return Some("the netdb's published-NTCP2 rule is absent".to_owned());
    }
    // Direction three: the authority is never inferred. A configuration that
    // asks to publish without the bind authority is refused, which is what
    // makes "no address at all when the authority is absent" true.
    if !code_view(&sources.config)
        .contains("public_bind = true; a record must not name an address the router may not occupy")
    {
        return Some(
            "the publication authority must be refused without the bind authority".to_owned(),
        );
    }
    if !code_view(&sources.self_publication).contains("build_with_ssu2_address(") {
        return Some("the self-publication owner must keep the SSU2-only builder".to_owned());
    }
    let local = code_view(&sources.netdb_local);
    let Some(ssu2_only) = item_body(&local, "pub fn build_with_ssu2_address(") else {
        return Some("the SSU2-only local builder is absent".to_owned());
    };
    for needle in [
        "if !is_qualified_ssu2_address(&address) {",
        "LocalRouterInfoError::UnqualifiedAddress",
    ] {
        if !ssu2_only.contains(needle) {
            return Some(format!(
                "the SSU2-only builder must refuse every other style: {needle}"
            ));
        }
    }
    // The plain install form refuses a record that names an NTCP2 address.
    let ssu2_runtime = code_view(&sources.ssu2_runtime);
    let Some(install) = item_body(&ssu2_runtime, "fn install_local_router_info_inner(") else {
        return Some("the local RouterInfo install gate is absent".to_owned());
    };
    if !install.contains("LocalNtcp2Install::Absent => ntcp2_addresses.is_empty(),") {
        return Some(
            "the plain install form must refuse a record that names an NTCP2 address".to_owned(),
        );
    }
    if [
        &sources.composition,
        &sources.router_i2np,
        &sources.self_publication,
        &sources.router_publication,
        &sources.floodfill,
    ]
    .iter()
    .any(|source| activates_static_only_install(&code_view(source)))
    {
        return Some(
            "the static-only install authority must stay within its dedicated initiator owner"
                .to_owned(),
        );
    }
    // The controlled dual-transport record is a local publication: it enters
    // the coordinator's own NetDB and the planner never refloods it.
    let floodfill = code_view(&sources.floodfill);
    let Some(publish) = item_body(&floodfill, "fn publish_local_router_info(") else {
        return Some("the local publication helper is absent".to_owned());
    };
    if !publish.contains("netdb_mut()") {
        return Some("the controlled record must stay in the local NetDB".to_owned());
    }
    if !sources
        .floodfill
        .contains("here the planner honestly yields no reflood")
    {
        return Some("the local publication must keep its no-reflood contract".to_owned());
    }
    None
}

// ---- 4. nothing is advertised and the matrix states the posture ---------

fn rule_nothing_is_advertised_and_the_matrix_matches_the_posture(
    sources: &Sources,
) -> Option<String> {
    if sources.support.contains("advertised = true") {
        return Some("the inventory must advertise nothing".to_owned());
    }
    let surfaces = surfaces_with_protocol(&sources.support, "ntcp2");
    if surfaces.len() < NTCP2_SURFACE_COUNT {
        return Some(format!(
            "the inventory must still carry its {} NTCP2 surfaces, found {}",
            NTCP2_SURFACE_COUNT,
            surfaces.len()
        ));
    }
    for surface in &surfaces {
        if !surface.contains("advertised = false") {
            return Some(format!(
                "the {} surface must stay unadvertised",
                surface_id(surface)
            ));
        }
    }
    if !sources.conformance.contains(DECISION_HEADING) {
        return Some("the conformance document must carry the Plan 553 decision".to_owned());
    }
    let offenders = dishonest_matrix_rows(&sources.conformance);
    if !offenders.is_empty() {
        return Some(format!(
            "the interoperability matrix must state the posture: {}",
            offenders.join(" / ")
        ));
    }
    None
}

// ----------------------------------------------------------------------
// The rules.
// ----------------------------------------------------------------------

#[test]
fn the_default_configuration_opens_no_ntcp2_surface() {
    let sources = Sources::from_tree();
    assert_eq!(
        rule_the_default_configuration_opens_no_ntcp2_surface(&sources),
        None
    );
}

#[test]
fn an_ntcp2_address_is_confined_to_a_qualification_profile() {
    let sources = Sources::from_tree();
    assert_eq!(
        rule_an_ntcp2_address_is_confined_to_a_qualification_profile(&sources),
        None
    );
}

#[test]
fn an_ntcp2_address_never_reaches_a_peer() {
    let sources = Sources::from_tree();
    assert_eq!(rule_an_ntcp2_address_never_reaches_a_peer(&sources), None);
}

#[test]
fn nothing_is_advertised_and_the_matrix_matches_the_posture() {
    let sources = Sources::from_tree();
    assert_eq!(
        rule_nothing_is_advertised_and_the_matrix_matches_the_posture(&sources),
        None
    );
}

// ----------------------------------------------------------------------
// The inverted probes.
// ----------------------------------------------------------------------

#[test]
fn the_probe_fires_when_the_default_turns_on() {
    let mut sources = Sources::from_tree();
    sources.config = sources.config.replace(
        "const fn default_ntcp2_enabled() -> bool {\n    false",
        "const fn default_ntcp2_enabled() -> bool {\n    true",
    );
    assert!(
        rule_the_default_configuration_opens_no_ntcp2_surface(&sources).is_some(),
        "a default that turns on must be reported"
    );
}

#[test]
fn the_probe_fires_when_the_default_profile_activates() {
    let mut sources = Sources::from_tree();
    sources.config = sources.config.replace(
        "fn default_ntcp2_qualification_profile() -> String {\n    String::from(\"disabled\")",
        "fn default_ntcp2_qualification_profile() -> String {\n    String::from(\"controlled_loopback\")",
    );
    assert!(
        rule_the_default_configuration_opens_no_ntcp2_surface(&sources).is_some(),
        "a default profile that activates must be reported"
    );
}

#[test]
fn the_probe_fires_when_the_owner_is_registered_unconditionally() {
    let mut sources = Sources::from_tree();
    sources.composition = sources
        .composition
        .replace("if config.transport.ntcp2.enabled {", "if true {");
    assert!(
        rule_the_default_configuration_opens_no_ntcp2_surface(&sources).is_some(),
        "an unconditional NTCP2 owner must be reported"
    );
}

#[test]
fn the_probe_fires_when_the_dual_record_stops_being_profile_derived() {
    let mut sources = Sources::from_tree();
    sources.composition = sources.composition.replace(
        "let dual_transport = controlled_dual_transport || private_lan_dual_transport;",
        "let dual_transport = true;",
    );
    assert!(
        rule_an_ntcp2_address_is_confined_to_a_qualification_profile(&sources).is_some(),
        "a dual record built outside a profile must be reported"
    );
}

#[test]
fn the_probe_fires_when_the_single_record_accepts_a_non_loopback_host() {
    let mut sources = Sources::from_tree();
    sources.router_i2np = sources.router_i2np.replace(
        "if !host.is_loopback() || port < 1024 {",
        "if port < 1024 {",
    );
    assert!(
        rule_an_ntcp2_address_is_confined_to_a_qualification_profile(&sources).is_some(),
        "a record that accepts a non-loopback host must be reported"
    );
}

#[test]
fn the_probe_fires_when_the_dual_record_leaves_its_scope() {
    let mut sources = Sources::from_tree();
    sources.router_i2np = sources
        .router_i2np
        .replace("|| !scope.admits(ntcp2_endpoint.ip())", "");
    assert!(
        rule_an_ntcp2_address_is_confined_to_a_qualification_profile(&sources).is_some(),
        "a dual record that ignores its scope must be reported"
    );
}

#[test]
fn the_probe_fires_when_the_dual_hybrid_record_leaves_loopback_scope() {
    let mut sources = Sources::from_tree();
    sources.router_i2np = sources.router_i2np.replace(
        "|| (emit_pq_hybrid && scope != i2pr_runtime::Ntcp2DialScope::Loopback)",
        "",
    );
    assert!(rule_an_ntcp2_address_is_confined_to_a_qualification_profile(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_controlled_record_loses_the_runtime_hybrid_policy() {
    let mut sources = Sources::from_tree();
    sources.composition = sources
        .composition
        .replace("runtime_config.pq_hybrid_enabled,", "false,");
    assert!(rule_an_ntcp2_address_is_confined_to_a_qualification_profile(&sources).is_some());
}

#[test]
fn the_probe_fires_when_a_scope_admits_a_public_literal() {
    let mut sources = Sources::from_tree();
    sources.ntcp2_runtime = sources.ntcp2_runtime.replace(
        "Self::PrivateLan => matches!(ip, IpAddr::V4(address) if address.is_private()),",
        "Self::PrivateLan => true,",
    );
    assert!(
        rule_an_ntcp2_address_is_confined_to_a_qualification_profile(&sources).is_some(),
        "a scope that admits a public literal must be reported"
    );
}

#[test]
fn the_probe_fires_when_the_router_publication_owner_names_an_ntcp2_address() {
    // Retargeted this probe. It used to inject the token into the
    // **self-publication** owner, which asserts the blanket ban the plan
    // replaced. The owner that must still name no NTCP2 address of its own is
    // the router publication owner, so that is where the token goes.
    let mut sources = Sources::from_tree();
    sources
        .router_publication
        .push_str("\nconst NTCP2_PUBLICATION_PROBE: u8 = 0;\n");
    assert!(
        rule_an_ntcp2_address_never_reaches_a_peer(&sources).is_some(),
        "a router publication owner that names NTCP2 must be reported"
    );
}

#[test]
fn the_probe_fires_when_the_owner_drops_the_authority_gate() {
    let mut sources = Sources::from_tree();
    sources.self_publication = sources.self_publication.replace(
        "let published = if self.ntcp2_publish { ntcp2 } else { None };",
        "let published = ntcp2;",
    );
    assert!(
        rule_an_ntcp2_address_never_reaches_a_peer(&sources).is_some(),
        "an owner that attaches an address without the operator's authority must be reported"
    );
}

#[test]
fn the_probe_fires_when_the_plain_install_admits_an_ntcp2_address() {
    let mut sources = Sources::from_tree();
    sources.ssu2_runtime = sources.ssu2_runtime.replace(
        "LocalNtcp2Install::Absent => ntcp2_addresses.is_empty(),",
        "LocalNtcp2Install::Absent => true,",
    );
    assert!(
        rule_an_ntcp2_address_never_reaches_a_peer(&sources).is_some(),
        "a plain install that admits an NTCP2 address must be reported"
    );
}

fn activates_static_only_install(source: &str) -> bool {
    source.contains("install_unpublished_ntcp2_router_info")
        || source.contains("suppress_ssu2_host_in_pinned_router_info")
}

#[test]
fn the_probe_fires_when_static_only_install_gains_an_unscoped_daemon_caller() {
    for method in [
        "install_unpublished_ntcp2_router_info",
        "suppress_ssu2_host_in_pinned_router_info",
    ] {
        let mut sources = Sources::from_tree();
        sources.composition.push_str(&format!(
            "\nfn accidental_activation() {{ owner.{method}(); }}\n",
        ));
        assert!(rule_an_ntcp2_address_never_reaches_a_peer(&sources).is_some());
    }
}

#[test]
fn static_only_install_authority_stays_in_the_explicit_initiator_owner() {
    fn scan(path: &Path) {
        for file in fs::read_dir(path).expect("daemon source directory") {
            let file = file.expect("source entry");
            let path = file.path();
            if file.file_type().expect("source file type").is_dir() {
                scan(&path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let source = fs::read_to_string(&path).expect("source file");
                let code = code_view(&source);
                if path
                    .file_name()
                    .is_some_and(|name| name == "ntcp2_initiator.rs")
                {
                    assert_eq!(
                        code.matches("install_unpublished_ntcp2_router_info")
                            .count(),
                        1
                    );
                    assert!(!code.contains("suppress_ssu2_host_in_pinned_router_info"));
                    let install =
                        item_body(&code, "fn install(").expect("dedicated install authority");
                    assert!(install.contains("self.offer.lifetime.is_cancelled()"));
                    assert!(install.contains("service.install_unpublished_ntcp2_router_info("));
                    let bind =
                        item_body(&code, "pub(crate) fn bind(").expect("bound owner composition");
                    assert!(bind.contains("service.committed_router_info()"));
                    assert!(bind.contains(
                        "material.transport().key().public_bytes() != offer.static_public"
                    ));
                    assert!(bind.contains("Ntcp2TransportIdentityStore::in_data_dir"));
                } else {
                    assert!(
                        !activates_static_only_install(&code),
                        "static-only authority unexpectedly used in {}",
                        path.display()
                    );
                }
            }
        }
    }
    scan(&workspace_root().join("crates/i2pr-daemon/src"));
}

#[test]
fn the_probe_fires_when_the_local_publication_refloods() {
    let mut sources = Sources::from_tree();
    sources.floodfill = sources.floodfill.replace(
        "here the planner honestly yields no reflood",
        "here the planner refloods the record",
    );
    assert!(
        rule_an_ntcp2_address_never_reaches_a_peer(&sources).is_some(),
        "a local publication that refloods must be reported"
    );
}

#[test]
fn the_probe_fires_when_an_ntcp2_surface_is_advertised() {
    let mut sources = Sources::from_tree();
    sources.support = sources.support.replace(
        "id = \"ntcp2.handshake-codecs\"",
        "id = \"ntcp2.handshake-codecs\"\nadvertised = true",
    );
    assert!(
        rule_nothing_is_advertised_and_the_matrix_matches_the_posture(&sources).is_some(),
        "an advertised NTCP2 surface must be reported"
    );
}

#[test]
fn the_probe_fires_when_the_decision_is_removed() {
    let mut sources = Sources::from_tree();
    sources.conformance = sources.conformance.replace(DECISION_HEADING, "## Removed");
    assert!(
        rule_nothing_is_advertised_and_the_matrix_matches_the_posture(&sources).is_some(),
        "a missing decision must be reported"
    );
}

// ----------------------------------------------------------------------
// The matrix probe's own controls.
// ----------------------------------------------------------------------

#[test]
fn the_matrix_probe_fires_on_a_bare_pass() {
    let document = "| Protocol | Direction | Java | i2pd | I2P+ | Other | Evidence |\n\
                    |---|---|---|---|---|---|---|\n\
                    | NTCP2 | initiator | passed | passed | family duplicate | optional | test log |\n";
    assert!(
        !dishonest_matrix_rows(document).is_empty(),
        "a passed token without a closure record must be reported"
    );
}

#[test]
fn the_matrix_probe_fires_on_a_pending_ambiguity() {
    let document = "| NTCP2 | initiator | pending | pending | family duplicate | optional | test log/vector |\n";
    assert!(
        !dishonest_matrix_rows(document).is_empty(),
        "a pending NTCP2 row is the ambiguity Plan 553 ends and must be reported"
    );
}

#[test]
fn the_matrix_probe_accepts_a_closure_backed_pass() {
    let document = "| NTCP2 | initiator | passed | passed | family duplicate | optional | `plans/closure/ntcp2-transport/099-status.md` |\n";
    assert!(
        dishonest_matrix_rows(document).is_empty(),
        "a passed token backed by a real closure record must be accepted"
    );
}

#[test]
fn the_matrix_probe_accepts_the_recorded_posture() {
    let document = "| NTCP2 | initiator | not claimed | not claimed | not claimed | not claimed | SSU2-only posture |\n";
    assert!(
        dishonest_matrix_rows(document).is_empty(),
        "a row that states the posture must be accepted"
    );
}

#[test]
fn the_matrix_probe_fires_on_a_row_that_states_nothing() {
    let document = "| NTCP2 | initiator | n/a | n/a | n/a | n/a | none |\n";
    assert!(
        !dishonest_matrix_rows(document).is_empty(),
        "a row that states neither the posture nor a closure record must be reported"
    );
}

// ----------------------------------------------------------------------
// The accepted opt-in beside the SSU2 public-trial keys.
//
// The published host is a globally routable literal. Documentation space
// (`203.0.113.10`) is refused by the external-host gate, so the fixture
// uses `8.8.8.8` and does not name an operator address. The bind is not
// that host. A published host on loopback or in RFC1918 is a refusal.
// ----------------------------------------------------------------------

fn public_trial_ntcp2_fixture(
    ntcp2_bind: &str,
    publish_bound_address: bool,
    external_ipv4: &str,
) -> String {
    format!(
        "schema_version = 1\n\
         [router]\n\
         data_dir = \"./state\"\n\
         [ssu2]\n\
         enabled = true\n\
         qualification_profile = \"controlled_loopback\"\n\
         bind_ipv4 = \"192.168.10.25\"\n\
         port = 17654\n\
         public_bind = true\n\
         public_dial = true\n\
         external_ipv4 = \"{external_ipv4}\"\n\
         publish_bound_address = false\n\
         [transport.ntcp2]\n\
         enabled = true\n\
         qualification_profile = \"controlled_loopback\"\n\
         bind_address = \"{ntcp2_bind}\"\n\
         listen_port = 17654\n\
         public_bind = true\n\
         public_dial = true\n\
         publish_bound_address = {publish_bound_address}\n"
    )
}

#[test]
fn the_ntcp2_opt_in_beside_ssu2_public_keys_is_accepted() {
    let fixture = public_trial_ntcp2_fixture("192.168.10.25", false, "8.8.8.8");
    assert!(
        !fixture.contains("96.236.59.180"),
        "the accepted fixture must not require an operator address"
    );
    let config = Config::parse(&fixture).expect("NTCP2 opt-in beside SSU2 public keys");
    assert!(config.transport.ntcp2.enabled);
    assert!(config.transport.ntcp2.public_dial);
    assert!(config.transport.ntcp2.listen_port >= 1024);
    assert!(!config.transport.ntcp2.publish_bound_address);
    assert_eq!(
        config.transport.ntcp2.qualification_profile,
        Ntcp2QualificationProfile::ControlledLoopback
    );
    assert!(config.ssu2.public_bind);
    assert!(config.ssu2.public_dial);
    let published = config.ssu2.external_ipv4.expect("published host");
    assert!(i2pr_runtime::is_globally_routable_unicast(published.into()));
    assert!(!published.is_loopback());
    assert!(!published.is_private());
    assert_ne!(config.transport.ntcp2.bind_address, IpAddr::from(published));
    assert_ne!(config.ssu2.bind_ipv4, Some(IpAddr::from(published)));

    let conformance = source_of(CONFORMANCE);
    assert!(conformance.contains(DECISION_HEADING));
    assert!(conformance.contains("ADR 0048"));
    assert!(conformance.contains("The default stays NTCP2 off"));
    assert!(conformance.contains("binds no NTCP2 listener and publishes no NTCP2 address"));
}

#[test]
fn a_non_routable_public_bind_cannot_be_published() {
    let lan = public_trial_ntcp2_fixture("192.168.10.25", true, "8.8.8.8");
    assert!(matches!(
        Config::parse(&lan),
        Err(ConfigError::Semantic {
            field: "transport.ntcp2.publish_bound_address",
            reason: "publishing the bound address on the public path requires a globally routable bind",
        })
    ));
    let documentation = public_trial_ntcp2_fixture("203.0.113.10", true, "8.8.8.8");
    assert!(matches!(
        Config::parse(&documentation),
        Err(ConfigError::Semantic {
            field: "transport.ntcp2.publish_bound_address",
            ..
        })
    ));
}

#[test]
fn a_loopback_or_rfc1918_published_host_is_a_refusal() {
    for host in ["127.0.0.1", "192.168.1.20", "192.168.182.143"] {
        let fixture = public_trial_ntcp2_fixture("192.168.10.25", false, host);
        assert!(
            matches!(
                Config::parse(&fixture),
                Err(ConfigError::Semantic {
                    field: "ssu2.external_ipv4",
                    ..
                })
            ),
            "a published host of {host} is a refusal, not the accepted fixture"
        );
    }
}

#[test]
fn the_private_lan_rfc1918_bind_stays_valid() {
    let fixture = "schema_version = 1\n\
         [router]\n\
         data_dir = \"./state\"\n\
         [transport.ntcp2]\n\
         enabled = true\n\
         qualification_profile = \"private_lan_qualification\"\n\
         bind_address = \"192.168.10.25\"\n\
         listen_port = 44321\n\
         [ssu2]\n\
         enabled = true\n\
         qualification_profile = \"private_lan_qualification\"\n\
         bind_ipv4 = \"192.168.10.25\"\n\
         bind_ipv6 = \"\"\n\
         port = 44123\n";
    let config = Config::parse(fixture).expect("private-LAN RFC1918 bind");
    assert_eq!(
        config.transport.ntcp2.qualification_profile,
        Ntcp2QualificationProfile::PrivateLanQualification
    );
    assert!(matches!(
        config.transport.ntcp2.bind_address,
        IpAddr::V4(address) if address.is_private()
    ));
    assert!(!config.transport.ntcp2.publish_bound_address);
    assert!(!config.transport.ntcp2.public_dial);
}
