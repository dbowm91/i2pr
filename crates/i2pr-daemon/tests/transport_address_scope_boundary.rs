//! Plan 557's guard: the transports' address scope is an operator
//! precondition, and the four permissions stay four.
//!
//! The lane proves the **behaviour**. This guard proves the **shape**, which
//! is what keeps the boundary from drifting:
//!
//! 1. **the default posture is unchanged** — every operator authority is off
//!    by default, and the public admission is reachable only through it;
//! 2. **granting one permission never widens another** — the bind gate reads
//!    the bind key, the dial gate reads the dial key, and neither reads
//!    publication or advertisement;
//! 3. **the private-LAN profiles are not widened** — their admission arms
//!    still test the RFC1918 set, and a configuration that sets an operator
//!    key on one is refused;
//! 4. **Plan 546's predicates are untouched** — one publication authority,
//!    still called by the corroboration recorder, and the floodfill still
//!    re-checks routability;
//! 5. **client and administrative listeners are unchanged** — a non-loopback
//!    SAM or console bind is still refused;
//! 6. **nothing is advertised** — the inventory advertises nothing and
//!    `router.version` is unchanged;
//! 7. **one authority per question** — one bind predicate and one public-set
//!    predicate serve both transports.
//!
//! Every rule has an inverted probe against an in-memory copy, so a rule
//! cannot pass because it stopped looking. Nothing here needs a socket, a
//! host, an environment variable or a wall clock.
#![forbid(unsafe_code)]

use i2pr_daemon::config::Config;
use std::fs;
use std::path::{Path, PathBuf};

const CONFIG: &str = "crates/i2pr-daemon/src/config.rs";
const NTCP2_ACTIVATION: &str = "crates/i2pr-daemon/src/ntcp2_activation.rs";
const NTCP2_RUNTIME: &str = "crates/i2pr-runtime/src/ntcp2_runtime.rs";
const SSU2_RUNTIME: &str = "crates/i2pr-runtime/src/ssu2_runtime.rs";
const ROUTER_I2NP: &str = "crates/i2pr-daemon/src/router_i2np.rs";
const FLOODFILL: &str = "crates/i2pr-daemon/src/floodfill.rs";
const NETDB_LOCAL: &str = "crates/i2pr-netdb/src/local.rs";
const SUPPORT_TOML: &str = "specs/support.toml";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn source_of(relative: &str) -> String {
    let path = workspace_root().join(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("read {}: {error}", path.display());
    })
}

/// The production view of a source file: no comments and no test-only blocks.
fn code_view(source: &str) -> String {
    strip_cfg_test_blocks(&strip_comments(source))
}

fn strip_comments(source: &str) -> String {
    let characters: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut index = 0usize;
    let mut in_string = false;
    let mut in_char = false;
    let mut in_line_comment = false;
    let mut block_depth = 0usize;
    while index < characters.len() {
        let current = characters[index];
        let next = characters.get(index + 1).copied();
        if in_line_comment {
            if current == '\n' {
                in_line_comment = false;
                out.push('\n');
            }
            index += 1;
            continue;
        }
        if block_depth > 0 {
            if current == '/' && next == Some('*') {
                block_depth += 1;
                index += 2;
                continue;
            }
            if current == '*' && next == Some('/') {
                block_depth -= 1;
                index += 2;
                continue;
            }
            if current == '\n' {
                out.push('\n');
            }
            index += 1;
            continue;
        }
        if in_string {
            out.push(current);
            if current == '\\' {
                index += 2;
                continue;
            }
            if current == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if in_char {
            out.push(current);
            index += 1;
            continue;
        }
        if current == '/' && next == Some('/') {
            in_line_comment = true;
            index += 2;
            continue;
        }
        if current == '/' && next == Some('*') {
            block_depth = 1;
            index += 2;
            continue;
        }
        if current == '"' {
            in_string = true;
            out.push(current);
            index += 1;
            continue;
        }
        if current == '\'' {
            let is_char_literal = match next {
                Some('\\') => true,
                Some(_) => characters.get(index + 2) == Some(&'\''),
                None => false,
            };
            if is_char_literal {
                in_char = true;
            }
            out.push(current);
            index += 1;
            continue;
        }
        out.push(current);
        index += 1;
    }
    out
}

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

fn item_body(code: &str, signature: &str) -> Option<String> {
    let start = code.find(signature)?;
    let after = start + signature.len();
    // A signature that already ends with the opening brace has its body
    // immediately after it. Searching for the next `{` instead would return
    // the first *inner* block, which silently turns a rule into a check of
    // the wrong spans — a function whose body opens with an `if` would be
    // read as that `if`'s body alone.
    let open = if signature.ends_with('{') {
        after - 1
    } else {
        code[after..].find('{')? + after
    };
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

fn skip_string_literal(bytes: &[u8], start: usize) -> usize {
    let mut cursor = start + 1;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => cursor += 2,
            b'"' => return cursor + 1,
            _ => cursor += 1,
        }
    }
    cursor
}

struct Sources {
    config: String,
    activation: String,
    ntcp2_runtime: String,
    ssu2_runtime: String,
    router_i2np: String,
    floodfill: String,
    netdb_local: String,
    support: String,
}

impl Sources {
    fn from_tree() -> Self {
        Self {
            config: code_view(&source_of(CONFIG)),
            activation: code_view(&source_of(NTCP2_ACTIVATION)),
            ntcp2_runtime: code_view(&source_of(NTCP2_RUNTIME)),
            ssu2_runtime: code_view(&source_of(SSU2_RUNTIME)),
            router_i2np: code_view(&source_of(ROUTER_I2NP)),
            floodfill: code_view(&source_of(FLOODFILL)),
            netdb_local: code_view(&source_of(NETDB_LOCAL)),
            support: source_of(SUPPORT_TOML),
        }
    }
}

// ---- 1. the default posture is unchanged ---------------------------------

fn rule_the_default_posture_is_unchanged(sources: &Sources) -> Option<String> {
    for (name, default) in [
        ("default_ntcp2_public_bind", "ntcp2"),
        ("default_ntcp2_public_dial", "ntcp2"),
        ("default_ssu2_public_bind", "ssu2"),
        ("default_ssu2_public_dial", "ssu2"),
    ] {
        let signature = format!("const fn {name}() -> bool {{");
        let Some(body) = item_body(&sources.config, &signature) else {
            return Some(format!("{default}: the {name} default is absent"));
        };
        if body.trim() != "false" {
            return Some(format!("{default}: the {name} default must be false"));
        }
    }
    let Some(admits) = item_body(
        &sources.ntcp2_runtime,
        "pub fn admits(&self, ip: IpAddr) -> bool {",
    ) else {
        return Some("the NTCP2 dial admission is absent".to_owned());
    };
    if !admits.contains("Self::Public => is_globally_routable_unicast(ip)") {
        return Some("the public dial scope must use the shared public-set rule".to_owned());
    }
    let Some(public) = item_body(&sources.ssu2_runtime, "pub fn new_public(") else {
        return Some("the SSU2 public dial constructor is absent".to_owned());
    };
    if !public.contains("crate::ntcp2_runtime::is_globally_routable_unicast(address.ip())") {
        return Some("the SSU2 public constructor must use the shared public-set rule".to_owned());
    }
    let Some(gate) = item_body(&sources.activation, "pub fn ntcp2_activation_scope(") else {
        return Some("the NTCP2 activation gate is absent".to_owned());
    };
    if !gate.contains("if config.public_dial {") || !gate.contains("Ntcp2DialScope::Public") {
        return Some(
            "the public dial scope must be reachable only through the dial key".to_owned(),
        );
    }
    None
}

// ---- 2. granting one permission never widens another ---------------------

fn rule_the_permissions_stay_separate(sources: &Sources) -> Option<String> {
    let Some(gate) = item_body(&sources.activation, "pub fn ntcp2_activation_scope(") else {
        return Some("the NTCP2 activation gate is absent".to_owned());
    };
    for forbidden in ["publish_bound_address", "advertise"] {
        if gate.contains(forbidden) {
            return Some(format!(
                "the dial/bind gate must not read the {forbidden} permission"
            ));
        }
    }
    let Some(socket) = item_body(&sources.router_i2np, "pub fn ssu2_socket_config_from(") else {
        return Some("the SSU2 socket selector is absent".to_owned());
    };
    if socket.contains("public_dial") {
        return Some("the bind selector must not read the dial key".to_owned());
    }
    let Some(dial) = item_body(
        &sources.router_i2np,
        "pub fn daemon_dial_target_for_profile(",
    ) else {
        return Some("the SSU2 dial selector is absent".to_owned());
    };
    if dial.contains("public_bind") {
        return Some("the dial selector must not read the bind key".to_owned());
    }
    None
}

// ---- 3. the private-LAN profiles are not widened -------------------------

fn rule_the_private_lan_profiles_are_not_widened(sources: &Sources) -> Option<String> {
    let Some(admits) = item_body(
        &sources.ntcp2_runtime,
        "pub fn admits(&self, ip: IpAddr) -> bool {",
    ) else {
        return Some("the NTCP2 dial admission is absent".to_owned());
    };
    if !admits
        .contains("Self::PrivateLan => matches!(ip, IpAddr::V4(address) if address.is_private())")
    {
        return Some("the private-LAN NTCP2 scope must keep its RFC1918 arm".to_owned());
    }
    let Some(private) = item_body(&sources.ssu2_runtime, "pub fn new_private_lan(") else {
        return Some("the SSU2 private-LAN constructor is absent".to_owned());
    };
    if !private.contains("if ip.is_private()") {
        return Some("the private-LAN SSU2 constructor must keep its RFC1918 test".to_owned());
    }
    let refusals = sources
        .config
        .matches("the private_lan_qualification profile is not widened")
        .count();
    if refusals < 2 {
        return Some(format!(
            "both surfaces must refuse the operator keys on the private-LAN profile, found {refusals}"
        ));
    }
    None
}

// ---- 4. Plan 546's predicates are untouched ------------------------------

fn rule_the_publication_predicates_are_untouched(sources: &Sources) -> Option<String> {
    let Some(publish) = item_body(
        &sources.ssu2_runtime,
        "pub fn may_publish_bound_address(bound: std::net::SocketAddr, publish_bound_address: bool) -> bool {",
    ) else {
        return Some("Plan 546's publication authority is absent".to_owned());
    };
    if !publish.contains("bound.ip().is_loopback() || publish_bound_address") {
        return Some("Plan 546's publication authority must not be widened".to_owned());
    }
    let Some(recorder) = item_body(
        &sources.ssu2_runtime,
        "fn note_explicit_bind_for_controlled_qualification(",
    ) else {
        return Some("the corroboration recorder is absent".to_owned());
    };
    if !recorder.contains("may_publish_bound_address(") {
        return Some("the corroboration recorder must keep using the one authority".to_owned());
    }
    let Some(qualified) = item_body(&sources.floodfill, "fn is_normal_qualified_address(") else {
        return Some("the floodfill address qualification is absent".to_owned());
    };
    if !qualified.contains("is_publicly_routable_host") {
        return Some("the floodfill must keep its own routability re-check".to_owned());
    }
    None
}

// ---- 5. client and administrative listeners are unchanged -----------------

fn rule_the_client_listeners_are_unchanged() -> Option<String> {
    let data_dir = std::env::temp_dir().join("i2pr-plan-557-guard-state");
    let data_dir = data_dir.to_string_lossy();
    let parse = |section: &str| {
        Config::parse(&format!(
            "schema_version = 1\n[router]\ndata_dir = {data_dir:?}\n{section}"
        ))
        .is_ok()
    };
    for (name, section) in [
        ("sam", "[sam]\nbind_address = \"0.0.0.0\"\n"),
        ("console", "[console]\nbind_address = \"0.0.0.0\"\n"),
    ] {
        if parse(section) {
            return Some(format!("a non-loopback {name} bind must still be refused"));
        }
        if !parse(&section.replace("0.0.0.0", "127.0.0.1")) {
            return Some(format!("a loopback {name} bind must still be accepted"));
        }
    }
    None
}

// ---- 6. nothing is advertised -------------------------------------------

fn rule_nothing_is_advertised(sources: &Sources) -> Option<String> {
    if sources.support.contains("advertised = true") {
        return Some("the inventory must advertise nothing".to_owned());
    }
    if !sources.netdb_local.contains("\"0.9.62\"") {
        return Some("router.version must stay 0.9.62".to_owned());
    }
    None
}

// ---- 7. one authority per question --------------------------------------

fn rule_one_authority_per_question(sources: &Sources) -> Option<String> {
    let definitions = sources
        .activation
        .matches("pub fn operator_bind_address_permitted(")
        .count();
    if definitions != 1 {
        return Some(format!(
            "the bind authority must have exactly one definition, found {definitions}"
        ));
    }
    for (name, body) in [
        (
            "parse_ssu2_bind",
            item_body(&sources.config, "fn parse_ssu2_bind("),
        ),
        (
            "ntcp2_activation_scope",
            item_body(&sources.activation, "pub fn ntcp2_activation_scope("),
        ),
        (
            "ssu2_socket_config_from",
            item_body(&sources.router_i2np, "pub fn ssu2_socket_config_from("),
        ),
    ] {
        let Some(body) = body else {
            return Some(format!("{name} is absent"));
        };
        if !body.contains("operator_bind_address_permitted(") {
            return Some(format!("{name} must call the one bind authority"));
        }
    }
    let public_rule = sources
        .ntcp2_runtime
        .matches("pub fn is_globally_routable_unicast(")
        .count()
        + sources
            .ssu2_runtime
            .matches("pub fn is_globally_routable_unicast(")
            .count();
    if public_rule != 1 {
        return Some(format!(
            "the public-set rule must have exactly one definition, found {public_rule}"
        ));
    }
    None
}

// ----------------------------------------------------------------------
// The rules.
// ----------------------------------------------------------------------

#[test]
fn the_default_posture_is_unchanged() {
    let sources = Sources::from_tree();
    assert_eq!(rule_the_default_posture_is_unchanged(&sources), None);
}

#[test]
fn the_permissions_stay_separate() {
    let sources = Sources::from_tree();
    assert_eq!(rule_the_permissions_stay_separate(&sources), None);
}

#[test]
fn the_private_lan_profiles_are_not_widened() {
    let sources = Sources::from_tree();
    assert_eq!(
        rule_the_private_lan_profiles_are_not_widened(&sources),
        None
    );
}

#[test]
fn the_publication_predicates_are_untouched() {
    let sources = Sources::from_tree();
    assert_eq!(
        rule_the_publication_predicates_are_untouched(&sources),
        None
    );
}

#[test]
fn the_client_listeners_are_unchanged() {
    assert_eq!(rule_the_client_listeners_are_unchanged(), None);
}

#[test]
fn nothing_is_advertised() {
    let sources = Sources::from_tree();
    assert_eq!(rule_nothing_is_advertised(&sources), None);
}

#[test]
fn one_authority_per_question() {
    let sources = Sources::from_tree();
    assert_eq!(rule_one_authority_per_question(&sources), None);
}

// ----------------------------------------------------------------------
// The inverted probes.
// ----------------------------------------------------------------------

#[test]
fn the_probe_fires_when_a_default_turns_on() {
    let mut sources = Sources::from_tree();
    sources.config = sources.config.replace(
        "const fn default_ntcp2_public_bind() -> bool {\n    false\n}",
        "const fn default_ntcp2_public_bind() -> bool {\n    true\n}",
    );
    assert!(rule_the_default_posture_is_unchanged(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_public_scope_stops_using_the_shared_rule() {
    let mut sources = Sources::from_tree();
    sources.ntcp2_runtime = sources.ntcp2_runtime.replace(
        "Self::Public => is_globally_routable_unicast(ip)",
        "Self::Public => true",
    );
    assert!(rule_the_default_posture_is_unchanged(&sources).is_some());
}

#[test]
fn the_probe_fires_when_a_permission_reads_another() {
    let mut sources = Sources::from_tree();
    sources.activation = sources.activation.replace(
        "if config.public_dial {",
        "if config.public_dial || config.ssu2_publish_bound_address {",
    );
    assert!(rule_the_permissions_stay_separate(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_private_lan_arm_widens() {
    let mut sources = Sources::from_tree();
    sources.ntcp2_runtime = sources.ntcp2_runtime.replace(
        "Self::PrivateLan => matches!(ip, IpAddr::V4(address) if address.is_private()),",
        "Self::PrivateLan => true,",
    );
    assert!(rule_the_private_lan_profiles_are_not_widened(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_546_authority_widens() {
    let mut sources = Sources::from_tree();
    sources.ssu2_runtime = sources
        .ssu2_runtime
        .replace("bound.ip().is_loopback() || publish_bound_address", "true");
    assert!(rule_the_publication_predicates_are_untouched(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_inventory_advertises() {
    let mut sources = Sources::from_tree();
    sources.support.push_str("\nadvertised = true\n");
    assert!(rule_nothing_is_advertised(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_bind_authority_is_duplicated() {
    let mut sources = Sources::from_tree();
    sources
        .activation
        .push_str("\npub fn operator_bind_address_permitted(address: IpAddr) -> bool { true }\n");
    assert!(rule_one_authority_per_question(&sources).is_some());
}
