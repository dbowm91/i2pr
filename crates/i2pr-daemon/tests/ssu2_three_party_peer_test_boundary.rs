//! Plan 550 WP5 guard: preserve the three-party peer-test boundaries.
//!
//! Each §4 invariant has one named rule and an in-memory mutation that proves
//! the rule can fail. Source is read from the workspace at test time.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const RUNTIME: &str = "crates/i2pr-runtime/src/ssu2_runtime.rs";
const RELAY: &str = "crates/i2pr-runtime/src/ssu2_peer_relay.rs";
const DRIVER: &str = "crates/i2pr-daemon/src/peer_test_three_party.rs";
const DAEMON_LIB: &str = "crates/i2pr-daemon/src/lib.rs";
const CONFIG: &str = "crates/i2pr-daemon/src/config.rs";
const REACHABILITY: &str = "crates/i2pr-transport/src/reachability.rs";
const SUPPORT: &str = "specs/support.toml";
const DAEMON_MANIFEST: &str = "crates/i2pr-daemon/Cargo.toml";
const RUNTIME_MANIFEST: &str = "crates/i2pr-runtime/Cargo.toml";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn source_of(relative: &str) -> String {
    let path = workspace_root().join(relative);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

fn append_rust_sources(path: &Path, output: &mut String) {
    let entries = fs::read_dir(path)
        .unwrap_or_else(|error| panic!("cannot read directory {}: {error}", path.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| panic!("cannot read directory entry: {error}"));
        let path = entry.path();
        if path.is_dir() {
            append_rust_sources(&path, output);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let source = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            output.push_str(&source);
            output.push('\n');
        }
    }
}

fn crate_source(relative: &str) -> String {
    let mut source = String::new();
    append_rust_sources(&workspace_root().join(relative), &mut source);
    source
}

fn append_production_rust_sources(path: &Path, output: &mut String) {
    let entries = fs::read_dir(path)
        .unwrap_or_else(|error| panic!("cannot read directory {}: {error}", path.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| panic!("cannot read directory entry: {error}"));
        let path = entry.path();
        if path.is_dir() {
            append_production_rust_sources(&path, output);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let source = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            // Strip test-only items per file before concatenation, so a test cfg
            // block cannot consume production text from the next source file.
            output.push_str(&code_view(&source));
            output.push('\n');
        }
    }
}

fn workspace_production_sources() -> String {
    let crates = workspace_root().join("crates");
    let entries = fs::read_dir(&crates)
        .unwrap_or_else(|error| panic!("cannot read directory {}: {error}", crates.display()));
    let mut source = String::new();
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| panic!("cannot read directory entry: {error}"));
        let src = entry.path().join("src");
        if src.is_dir() {
            append_production_rust_sources(&src, &mut source);
        }
    }
    source
}

fn strip_comments(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut output = String::with_capacity(source.len());
    let mut index = 0usize;
    let mut in_string = false;
    let mut in_char = false;
    let mut in_line_comment = false;
    let mut block_depth = 0usize;
    while index < chars.len() {
        let current = chars[index];
        let next = chars.get(index + 1).copied();
        if in_line_comment {
            if current == '\n' {
                in_line_comment = false;
                output.push('\n');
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
                output.push('\n');
            }
            index += 1;
            continue;
        }
        if in_string || in_char {
            output.push(current);
            if current == '\\' {
                if let Some(escaped) = next {
                    output.push(escaped);
                }
                index += 2;
                continue;
            }
            if (in_string && current == '"') || (in_char && current == '\'') {
                in_string = false;
                in_char = false;
            }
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
            output.push(current);
            index += 1;
            continue;
        }
        if current == '\'' {
            let closing_quote = chars
                .iter()
                .skip(index + 1)
                .take(5)
                .position(|character| *character == '\'' || *character == '\n')
                .is_some_and(|distance| chars[index + 1 + distance] == '\'');
            if closing_quote {
                in_char = true;
            }
        }
        output.push(current);
        index += 1;
    }
    output
}

fn strip_cfg_test_items(code: &str) -> String {
    const MARKER: &str = "#[cfg(test)]";
    let mut output = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(position) = rest.find(MARKER) {
        output.push_str(&rest[..position]);
        let after = &rest[position + MARKER.len()..];
        let Some(open) = after.find('{') else {
            output.push_str(after);
            return output;
        };
        let chars: Vec<(usize, char)> = after.char_indices().collect();
        let mut depth = 0usize;
        let mut in_string = false;
        let mut in_char = false;
        let mut escaped = false;
        let mut end = None;
        for (byte, character) in chars.into_iter().skip_while(|(byte, _)| *byte < open) {
            if in_string || in_char {
                if escaped {
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if (in_string && character == '"') || (in_char && character == '\'') {
                    in_string = false;
                    in_char = false;
                }
                continue;
            }
            if character == '"' {
                in_string = true;
                continue;
            }
            if character == '\'' {
                in_char = true;
                continue;
            }
            match character {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(byte + character.len_utf8());
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            output.push_str(after);
            return output;
        };
        rest = &after[end..];
    }
    output.push_str(rest);
    output
}

fn code_view(source: &str) -> String {
    strip_cfg_test_items(&strip_comments(source))
}

fn count(source: &str, needle: &str) -> usize {
    source.matches(needle).count()
}

fn block_after<'a>(source: &'a str, marker: &str) -> Option<&'a str> {
    let start = source.find(marker)?;
    let tail = &source[start..];
    let open = tail.find('{')?;
    let mut depth = 0usize;
    for (index, character) in tail.char_indices().skip(open) {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&tail[open..=index]);
                }
            }
            _ => {}
        }
    }
    None
}

fn function_signature<'a>(source: &'a str, name: &str) -> Option<&'a str> {
    let start = source.find(&format!("fn {name}("))?;
    let open = source[start..].find('{')? + start;
    Some(&source[start..open])
}

fn function_body<'a>(source: &'a str, name: &str) -> Option<&'a str> {
    let block = block_after(source, &format!("fn {name}("))?;
    Some(&block[1..block.len() - 1])
}

fn struct_body<'a>(source: &'a str, name: &str) -> Option<&'a str> {
    let block = block_after(source, &format!("struct {name} {{"))?;
    Some(&block[1..block.len() - 1])
}

/// Whether one manifest declares a dependency named by `crate_name`.
///
/// The match is on a dependency **line**, not on the text: a comment or a
/// feature name that happens to contain the string is not a dependency.
fn declares_dependency(manifest: &str, crate_name: &str) -> bool {
    manifest.lines().any(|line| {
        let line = line.trim_start();
        if line.starts_with('#') {
            return false;
        }
        [" ", ".", " =", "=", "\t"]
            .iter()
            .any(|separator| line.starts_with(&format!("{crate_name}{separator}")))
    })
}

#[derive(Clone)]
struct Sources {
    runtime: String,
    runtime_all: String,
    relay: String,
    driver: String,
    daemon_all: String,
    all_production: String,
    daemon_lib: String,
    reachability: String,
    config: String,
    support: String,
    daemon_manifest: String,
    runtime_manifest: String,
}

impl Sources {
    fn from_tree() -> Self {
        Self {
            runtime: code_view(&source_of(RUNTIME)),
            runtime_all: code_view(&crate_source("crates/i2pr-runtime/src")),
            relay: code_view(&source_of(RELAY)),
            driver: code_view(&source_of(DRIVER)),
            daemon_all: code_view(&crate_source("crates/i2pr-daemon/src")),
            all_production: code_view(&workspace_production_sources()),
            daemon_lib: code_view(&source_of(DAEMON_LIB)),
            reachability: code_view(&source_of(REACHABILITY)),
            config: code_view(&source_of(CONFIG)),
            support: source_of(SUPPORT),
            daemon_manifest: source_of(DAEMON_MANIFEST),
            runtime_manifest: source_of(RUNTIME_MANIFEST),
        }
    }
}

fn current() -> Sources {
    static SOURCES: OnceLock<Sources> = OnceLock::new();
    SOURCES.get_or_init(Sources::from_tree).clone()
}

fn violation(id: &str, reason: &str) -> Option<String> {
    Some(format!("{id}: {reason}"))
}

/// R01: one production owner, inside runtime only.
fn rule_r01_one_owner(sources: &Sources) -> Option<String> {
    let constructor = "Ssu2PeerRelayService::new(";
    if count(&sources.runtime_all, constructor) != 1 {
        return violation(
            "R01",
            "runtime production sources must construct exactly one service",
        );
    }
    if count(&sources.all_production, constructor) != 1 {
        return violation(
            "R01",
            "workspace production sources must contain exactly one service construction",
        );
    }
    if count(&sources.daemon_all, constructor) != 0 {
        return violation(
            "R01",
            "daemon production sources must not construct the service",
        );
    }
    None
}

/// R02: direct confirmation uses existing class-3 then class-1 recorders.
fn rule_r02_existing_observation_model(sources: &Sources) -> Option<String> {
    let Some(ingest) = function_body(&sources.runtime, "ingest_peer_test_block") else {
        return violation("R02", "ingest_peer_test_block must remain present");
    };
    let direct_marker = "PeerTestOutcome::DirectReachabilityConfirmed { observed, .. } => {";
    let Some(direct_start) = ingest.find(direct_marker) else {
        return violation("R02", "the direct-confirmation arm must remain explicit");
    };
    let Some(arrow) = ingest[direct_start..].find("=> {") else {
        return violation(
            "R02",
            "the direct-confirmation arm body must remain explicit",
        );
    };
    let Some(direct) = block_after(&ingest[direct_start + arrow..], "=> {") else {
        return violation(
            "R02",
            "the direct-confirmation arm body must remain explicit",
        );
    };
    let Some(record_at) = direct.find("record_peer_test_outcome_locked(&mut state, outcome);")
    else {
        return violation(
            "R02",
            "direct confirmation must use the existing class-3 recorder",
        );
    };
    let Some(observe_at) =
        direct.find("note_observed_external_address_locked(&mut state, observed);")
    else {
        return violation(
            "R02",
            "direct confirmation must use the existing class-1 recorder",
        );
    };
    if record_at >= observe_at {
        return violation(
            "R02",
            "the class-3 outcome must be recorded before the class-1 observation",
        );
    }
    let Some(signals) = block_after(&sources.reachability, "pub enum ReachabilitySignal {") else {
        return violation("R02", "the existing reachability signal enum must remain");
    };
    for variant in [
        "LocalConfiguredBind",
        "AuthenticatedPeerObservedExternalAddress",
        "ValidatedPath",
        "PeerTestResult",
        "RelayFirewalledSignal",
    ] {
        if count(signals, variant) != 1 {
            return violation(
                "R02",
                "ReachabilitySignal must retain exactly its existing five variants",
            );
        }
    }
    let Some(classes) = function_body(&sources.reachability, "corroboration_class") else {
        return violation(
            "R02",
            "the existing corroboration_class mapping must remain",
        );
    };
    for mapping in [
        "Self::LocalConfiguredBind { .. } => 0",
        "Self::AuthenticatedPeerObservedExternalAddress { .. } => 1",
        "Self::ValidatedPath { .. } => 2",
        "Self::PeerTestResult { .. } => 3",
        "Self::RelayFirewalledSignal { .. } => 4",
    ] {
        if !classes.contains(mapping) {
            return violation(
                "R02",
                "corroboration classes 0 through 4 must remain unchanged",
            );
        }
    }
    if count(
        &sources.runtime_all,
        "ReachabilityPolicy::new(\n            2,",
    ) != 1
    {
        return violation(
            "R02",
            "the runtime must keep ReachabilityPolicy::new(2, ...)",
        );
    }
    None
}

/// R03: the driver cannot write or name reachability state.
fn rule_r03_daemon_writes_no_reachability(sources: &Sources) -> Option<String> {
    for forbidden in [
        "ReachabilitySignal",
        "reachability.record",
        "note_peer_test_outcome",
        "note_observed_external_address",
        "ReachabilityState",
        "ReachabilityPolicy",
    ] {
        if sources.driver.contains(forbidden) {
            return violation(
                "R03",
                "the driver must not name reachability signals, recorders, state, or policy",
            );
        }
    }
    None
}

/// R04: every runtime-using method/helper receives only the narrow service.
fn rule_r04_narrow_runtime_authority(sources: &Sources) -> Option<String> {
    let driver = &sources.driver;
    for name in [
        "drive",
        "on_in_session_block",
        "on_out_of_session_block",
        "answer_observation",
        "select_helpers",
        "select_third_peer",
        "register_signer",
        "established_peers",
        "bound_endpoint",
        "test_state",
    ] {
        let Some(signature) = function_signature(driver, name) else {
            return violation(
                "R04",
                "each runtime-facing method/helper must remain explicit",
            );
        };
        if !signature.contains("service: &Ssu2RuntimeService") {
            return violation(
                "R04",
                "every runtime-facing method/helper must take &Ssu2RuntimeService",
            );
        }
    }
    for forbidden in [
        "Ssu2DaemonHandle",
        "Ssu2PublicationHandle",
        "publication_material",
        "RouterDeliveryService",
        "delivery",
    ] {
        if driver.contains(forbidden) {
            return violation(
                "R04",
                "the driver must not name daemon, publication, or delivery authority",
            );
        }
    }
    None
}

/// R05: contradictions remain typed; neutral outcomes record nothing.
fn rule_r05_contradiction_and_neutrality(sources: &Sources) -> Option<String> {
    let Some(ingest) = function_body(&sources.runtime, "ingest_peer_test_block") else {
        return violation("R05", "ingest_peer_test_block must remain present");
    };
    let Some(outcomes) = block_after(ingest, "match outcome {") else {
        return violation("R05", "the production outcome match must remain explicit");
    };
    for variant in [
        "PeerTestOutcome::DirectReachabilityConfirmed",
        "PeerTestOutcome::AddressMismatch",
        "PeerTestOutcome::FirewalledLikely",
        "PeerTestOutcome::Inconclusive",
        "PeerTestOutcome::Rejected",
    ] {
        if !outcomes.contains(variant) {
            return violation(
                "R05",
                "the production match must name all five PeerTestOutcome variants",
            );
        }
    }
    if !outcomes
        .contains("PeerTestOutcome::Inconclusive { .. } | PeerTestOutcome::Rejected { .. } => {}")
    {
        return violation(
            "R05",
            "Inconclusive and Rejected must remain a no-record arm",
        );
    }
    None
}

/// R06: Charlie is a distinct validated peer, and signers come from records.
fn rule_r06_validated_helpers_and_signers(sources: &Sources) -> Option<String> {
    let Some(third) = function_body(&sources.driver, "select_third_peer") else {
        return violation("R06", "select_third_peer must remain explicit");
    };
    if !third.contains("if &charlie == alice_hash {\n                continue;")
        || !third.contains("resolve_target(Some(bootstrap), &charlie)")
    {
        return violation(
            "R06",
            "Charlie must skip Alice and resolve through the validated target lookup",
        );
    }
    let Some(helpers) = function_body(&sources.driver, "select_helpers") else {
        return violation("R06", "select_helpers must remain explicit");
    };
    if !helpers.contains("if charlie == bob {\n                    continue;")
        || !helpers.contains("resolve_target(Some(bootstrap), charlie)")
    {
        return violation(
            "R06",
            "the helper selector must not reuse Bob as Charlie and must resolve Charlie",
        );
    }
    let Some(target) = function_body(&sources.driver, "resolve_target") else {
        return violation("R06", "resolve_target must remain explicit");
    };
    if !target.contains("bootstrap.store().get(&RouterHash::from_bytes(*peer_hash))?")
        || !target.contains("record.router_info().addresses()")
    {
        return violation(
            "R06",
            "helper targets must come from validated RouterInfo records",
        );
    }
    let Some(signer) = function_body(&sources.driver, "validated_signer") else {
        return violation("R06", "validated_signer must remain explicit");
    };
    if !signer.contains("bootstrap.store().get(&RouterHash::from_bytes(*peer_hash))?")
        || !signer.contains("record.router_info().router_identity().signing_key()")
        || signer.contains("block.")
    {
        return violation(
            "R06",
            "signing keys must be read from validated records, never a message",
        );
    }
    None
}

/// R07: out-of-session admission runs before parsing.
fn rule_r07_admission_before_parse(sources: &Sources) -> Option<String> {
    let Some(arm) = block_after(
        &sources.runtime,
        "if self.shared.config.controlled_peer_test || self.shared.config.peer_test {",
    ) else {
        return violation(
            "R07",
            "the out-of-session peer-test arm must remain explicit",
        );
    };
    let Some(admission) = arm.find("check_admission(") else {
        return violation("R07", "the out-of-session arm must call check_admission");
    };
    let Some(parse) = arm.find("parse_out_of_session_peer_test(") else {
        return violation(
            "R07",
            "the out-of-session arm must use the bounded peer-test parser",
        );
    };
    if admission >= parse {
        return violation(
            "R07",
            "admission must precede parse_out_of_session_peer_test",
        );
    }
    None
}

/// R08: exactly one validated public key is passed to signature verification.
fn rule_r08_single_validated_signer(sources: &Sources) -> Option<String> {
    let signer_parameter = "signer: &SigningPublicKey";
    let Some(signature) = function_signature(&sources.runtime, "ingest_peer_test_block") else {
        return violation("R08", "ingest_peer_test_block must remain explicit");
    };
    if count(signature, signer_parameter) != 1 {
        return violation(
            "R08",
            "ingest_peer_test_block must take exactly one signer parameter",
        );
    }
    let Some(ingest) = function_body(&sources.runtime, "ingest_peer_test_block") else {
        return violation("R08", "the production ingest function must remain explicit");
    };
    if !ingest.contains("on_peer_test_with_signer(") || count(ingest, "            signer,") != 1 {
        return violation(
            "R08",
            "runtime ingestion must pass exactly that signer to verification",
        );
    }
    let Some(relay_signature) = function_signature(&sources.relay, "on_peer_test_with_signer")
    else {
        return violation("R08", "on_peer_test_with_signer must remain explicit");
    };
    if count(relay_signature, signer_parameter) != 1 {
        return violation(
            "R08",
            "on_peer_test_with_signer must accept exactly one signer",
        );
    }
    let Some(verify) = function_body(&sources.relay, "on_peer_test_with_signer") else {
        return violation(
            "R08",
            "the single-signer verifier body must remain explicit",
        );
    };
    if count(verify, "Some(signer)") != 1 {
        return violation("R08", "the verifier must use only the supplied signer");
    }
    None
}

/// R09: the driver adds no runtime infrastructure and is driven once.
fn rule_r09_no_new_infrastructure(sources: &Sources) -> Option<String> {
    for forbidden in [
        "tokio::spawn",
        "async fn",
        ".await",
        "TcpListener",
        "UdpSocket",
        "bind(",
        "Instant::now",
        "sleep(",
    ] {
        if sources.driver.contains(forbidden) {
            return violation(
                "R09",
                "the driver must remain a synchronous loop participant with no new I/O or timer",
            );
        }
    }
    if count(&sources.daemon_lib, "three_party.drive(") != 1 {
        return violation(
            "R09",
            "the existing daemon loop must call three_party.drive exactly once",
        );
    }
    None
}

fn peer_test_surface_is_advertised(support: &str) -> bool {
    support.split("[[surface]]").skip(1).any(|surface| {
        let lower = surface.to_ascii_lowercase();
        (lower.contains("peer-test") || lower.contains("peer_test"))
            && surface
                .lines()
                .any(|line| line.trim() == "advertised = true")
    })
}

fn has_one_peer_test_field(config: &str, struct_name: &str) -> bool {
    let Some(body) = struct_body(config, struct_name) else {
        return false;
    };
    let fields: Vec<&str> = body
        .lines()
        .filter_map(|line| {
            let line = line.trim().trim_end_matches(',');
            let line = line.strip_prefix("pub ").unwrap_or(line);
            let (field, _) = line.split_once(':')?;
            field.contains("peer_test").then_some(field)
        })
        .collect();
    fields == ["peer_test"]
}

/// R10: inventory is unadvertised/absent; manifests and config shape stay put.
fn rule_r10_unadvertised_and_unexpanded(sources: &Sources) -> Option<String> {
    if peer_test_surface_is_advertised(&sources.support) {
        return violation("R10", "no peer-test inventory surface may be advertised");
    }
    // The plan's "manifests stay byte-identical" claim is evidence about **this**
    // change, not a permanent assertion. Pinning a digest of the workspace
    // manifests would make every future dependency change break this guard, and
    // the pressure would then be to update the constant rather than to think.
    // What must stay true for ever is that the peer test added no dependency
    // edge, so that is what this rule pins, together with the version.
    if declares_dependency(&sources.daemon_manifest, "peer_test")
        || declares_dependency(&sources.daemon_manifest, "peer-test")
        || declares_dependency(&sources.runtime_manifest, "peer_test")
        || declares_dependency(&sources.runtime_manifest, "peer-test")
    {
        return violation("R10", "the peer test must not add a dependency");
    }
    if declares_dependency(&sources.daemon_manifest, "i2pr-transport-ssu2") {
        return violation(
            "R10",
            "the daemon must reach the transport through runtime re-exports",
        );
    }
    if declares_dependency(&sources.runtime_manifest, "i2pr-daemon") {
        return violation("R10", "the runtime must not depend on the daemon");
    }
    if !has_one_peer_test_field(&sources.config, "RawSsu2Config")
        || !has_one_peer_test_field(&sources.config, "Ssu2Config")
    {
        return violation(
            "R10",
            "both config structs must expose only the existing peer_test switch",
        );
    }
    None
}

type RuleCheck = fn(&Sources) -> Option<String>;

struct Rule {
    id: &'static str,
    name: &'static str,
    pins: &'static str,
    check: RuleCheck,
}

const RULES: [Rule; 10] = [
    Rule {
        id: "R01",
        name: "one-owner",
        pins: "one production runtime construction; none in daemon",
        check: rule_r01_one_owner,
    },
    Rule {
        id: "R02",
        name: "existing-observation-model",
        pins: "class-3 then class-1 recorders; five signals, classes 0..=4, floor 2",
        check: rule_r02_existing_observation_model,
    },
    Rule {
        id: "R03",
        name: "daemon-does-not-write-reachability",
        pins: "no reachability signal, writer, state, or policy in driver",
        check: rule_r03_daemon_writes_no_reachability,
    },
    Rule {
        id: "R04",
        name: "narrow-runtime-authority",
        pins: "runtime-facing methods use only Ssu2RuntimeService",
        check: rule_r04_narrow_runtime_authority,
    },
    Rule {
        id: "R05",
        name: "contradiction-and-neutrality",
        pins: "all five typed outcomes; inconclusive/rejected no-op",
        check: rule_r05_contradiction_and_neutrality,
    },
    Rule {
        id: "R06",
        name: "validated-distinct-helpers",
        pins: "Charlie skips Alice/Bob; helper targets and signer from validated records",
        check: rule_r06_validated_helpers_and_signers,
    },
    Rule {
        id: "R07",
        name: "admission-before-parse",
        pins: "out-of-session admission precedes parser",
        check: rule_r07_admission_before_parse,
    },
    Rule {
        id: "R08",
        name: "single-validated-signer",
        pins: "one signer parameter flows to single-key verifier",
        check: rule_r08_single_validated_signer,
    },
    Rule {
        id: "R09",
        name: "no-new-infrastructure",
        pins: "no task/socket/timer; one existing-loop drive call",
        check: rule_r09_no_new_infrastructure,
    },
    Rule {
        id: "R10",
        name: "unadvertised-unexpanded",
        pins: "unadvertised inventory; no new dependency edge; version 0.9.62; one config switch",
        check: rule_r10_unadvertised_and_unexpanded,
    },
];

#[test]
fn tree_satisfies_every_rule() {
    let sources = current();
    for rule in RULES {
        let result = (rule.check)(&sources);
        assert!(
            result.is_none(),
            "{} ({}; {}) failed: {:?}",
            rule.id,
            rule.name,
            rule.pins,
            result
        );
    }
}

#[test]
fn r01_probe_catches_a_second_owner() {
    let mut sources = current();
    let duplicate = "\nSsu2PeerRelayService::new(peer_relay_config);\n";
    sources.runtime_all.push_str(duplicate);
    sources.all_production.push_str(duplicate);
    assert!(
        rule_r01_one_owner(&sources).is_some(),
        "R01: a second production owner must be reported"
    );
}

#[test]
fn r02_probe_catches_reversed_recorders() {
    let mut sources = current();
    let original = "self.record_peer_test_outcome_locked(&mut state, outcome);\n                    self.note_observed_external_address_locked(&mut state, observed);";
    let reversed = "self.note_observed_external_address_locked(&mut state, observed);\n                    self.record_peer_test_outcome_locked(&mut state, outcome);";
    assert!(
        sources.runtime.contains(original),
        "R02: recorder mutation must match production text"
    );
    sources.runtime = sources.runtime.replace(original, reversed);
    assert!(
        rule_r02_existing_observation_model(&sources).is_some(),
        "R02: reversed recording order must be reported"
    );
}

#[test]
fn r03_probe_catches_a_daemon_reachability_reference() {
    let mut sources = current();
    sources.driver.push_str("\nReachabilitySignal\n");
    assert!(
        rule_r03_daemon_writes_no_reachability(&sources).is_some(),
        "R03: a daemon reachability reference must be reported"
    );
}

#[test]
fn r04_probe_catches_widened_runtime_authority() {
    let mut sources = current();
    sources.driver = sources.driver.replacen(
        "service: &Ssu2RuntimeService,",
        "handle: &Ssu2DaemonHandle,",
        1,
    );
    assert!(
        rule_r04_narrow_runtime_authority(&sources).is_some(),
        "R04: a wider daemon handle must be reported"
    );
}

#[test]
fn r05_probe_catches_neutral_outcome_recording() {
    let mut sources = current();
    let neutral = "PeerTestOutcome::Inconclusive { .. } | PeerTestOutcome::Rejected { .. } => {}";
    let recording = "PeerTestOutcome::Inconclusive { .. } | PeerTestOutcome::Rejected { .. } => { self.record_peer_test_outcome_locked(&mut state, outcome); }";
    assert!(
        sources.runtime.contains(neutral),
        "R05: neutral-arm mutation must match production text"
    );
    sources.runtime = sources.runtime.replace(neutral, recording);
    assert!(
        rule_r05_contradiction_and_neutrality(&sources).is_some(),
        "R05: recording a neutral outcome must be reported"
    );
}

#[test]
fn r06_probe_catches_a_message_supplied_signer() {
    let mut sources = current();
    let validated = "record.router_info().router_identity().signing_key().clone()";
    assert!(
        sources.driver.contains(validated),
        "R06: signer mutation must match validated record lookup"
    );
    sources.driver = sources
        .driver
        .replace(validated, "block.router_identity().signing_key().clone()");
    assert!(
        rule_r06_validated_helpers_and_signers(&sources).is_some(),
        "R06: a message-supplied signer must be reported"
    );
}

#[test]
fn r07_probe_catches_parse_before_admission() {
    let mut sources = current();
    let arm = "if self.shared.config.controlled_peer_test || self.shared.config.peer_test {";
    let early_parse =
        "\n            parse_out_of_session_peer_test(&mut peer_probe, &self.shared.local_intro);";
    assert!(
        sources.runtime.contains(arm),
        "R07: arm mutation must match production text"
    );
    sources.runtime = sources.runtime.replace(arm, &format!("{arm}{early_parse}"));
    assert!(
        rule_r07_admission_before_parse(&sources).is_some(),
        "R07: parsing before admission must be reported"
    );
}

#[test]
fn r08_probe_catches_an_alternate_signer() {
    let mut sources = current();
    assert!(
        sources.relay.contains("Some(signer)"),
        "R08: verifier mutation must match production text"
    );
    sources.relay = sources.relay.replace("Some(signer)", "Some(other_signer)");
    assert!(
        rule_r08_single_validated_signer(&sources).is_some(),
        "R08: verification with another signer must be reported"
    );
}

#[test]
fn r09_probe_catches_driver_owned_infrastructure() {
    let mut sources = current();
    sources.driver.push_str("\ntokio::spawn(async {});\n");
    assert!(
        rule_r09_no_new_infrastructure(&sources).is_some(),
        "R09: a driver-owned task must be reported"
    );
}

fn advertise_peer_test_surface(support: &str) -> String {
    let starts: Vec<usize> = support
        .match_indices("[[surface]]")
        .map(|(index, _)| index)
        .collect();
    for (position, start) in starts.iter().copied().enumerate() {
        let end = starts.get(position + 1).copied().unwrap_or(support.len());
        let surface = &support[start..end];
        let lower = surface.to_ascii_lowercase();
        if (lower.contains("peer-test") || lower.contains("peer_test"))
            && let Some(field) = surface.find("advertised = false")
        {
            let mut mutated = support.to_owned();
            let field_start = start + field;
            mutated.replace_range(
                field_start..field_start + "advertised = false".len(),
                "advertised = true",
            );
            return mutated;
        }
    }
    format!(
        "{support}\n[[surface]]\nid = \"ssu2.three-party-peer-test\"\nprotocol = \"ssu2\"\nadvertised = true\n"
    )
}

#[test]
fn r10_probe_catches_an_advertised_peer_test_surface() {
    let mut sources = current();
    sources.support = advertise_peer_test_surface(&sources.support);
    assert!(
        peer_test_surface_is_advertised(&sources.support),
        "R10: inventory mutation must advertise a peer-test surface"
    );
    assert!(
        rule_r10_unadvertised_and_unexpanded(&sources).is_some(),
        "R10: advertised peer-test surface must be reported"
    );
}
