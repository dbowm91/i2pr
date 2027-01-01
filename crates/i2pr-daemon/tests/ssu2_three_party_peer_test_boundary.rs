//! Guard: preserve the three-party peer-test boundaries.
//!
//! Each §4 invariant has one named rule and an in-memory mutation that proves
//! the rule can fail. Source is read from the workspace at test time.

#![forbid(unsafe_code)]

#[path = "support/boundary_scan.rs"]
mod boundary_scan;

use boundary_scan::strip_comments;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const RUNTIME: &str = "crates/i2pr-runtime/src/ssu2_runtime.rs";
const RELAY: &str = "crates/i2pr-runtime/src/ssu2_peer_relay.rs";
const DRIVER: &str = "crates/i2pr-daemon/src/peer_test_three_party.rs";
const DAEMON_LIB: &str = "crates/i2pr-daemon/src/lib.rs";
const PUMP_MODULE: &str = "crates/i2pr-daemon/src/ssu2_pump.rs";
const PARTICIPATION: &str = "crates/i2pr-daemon/src/netdb_participation.rs";
const SEAM: &str = "crates/i2pr-daemon/src/netdb_seam.rs";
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
    participation: String,
    seam: String,
    pump: String,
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
            participation: code_view(&source_of(PARTICIPATION)),
            seam: code_view(&source_of(SEAM)),
            pump: code_view(&source_of(PUMP_MODULE)),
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
        "select_bob",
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
        || !third.contains("resolve_target(service, Some(bootstrap), &charlie, family)")
    {
        return violation(
            "R06",
            "Charlie must skip Alice and resolve through the validated target lookup",
        );
    }
    let Some(bob) = function_body(&sources.driver, "select_bob") else {
        return violation("R06", "select_bob must remain explicit");
    };
    if !bob.contains("established_peers(service, local_hash).into_iter().next()")
        || bob.contains("charlie")
        || bob.contains("alice_hash")
        || bob.contains("resolve_target")
    {
        return violation(
            "R06",
            "Alice must pre-pick only Bob from established peers and no Charlie",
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
    if !target.contains("tunnel_peer_eligibility(published_version_of(record)).is_eligible()")
        || !target.contains("if !parsed.capabilities().supports_peer_test() {")
        || !target.contains("if !peer_test_endpoint_allowed(local_ip, host) {")
    {
        return violation(
            "R15",
            "helper targets must pass the stock B, version, family and endpoint eligibility",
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
    let Some(parse) = arm.find("parse_out_of_session_peer_test_datagram(") else {
        return violation(
            "R07",
            "the out-of-session arm must use the bounded stock peer-test parser",
        );
    };
    if admission >= parse {
        return violation(
            "R07",
            "admission must precede parse_out_of_session_peer_test_datagram",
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
    let daemon_loop = format!(
        "{}\n{}",
        sources.daemon_lib,
        code_view(&source_of(PUMP_MODULE))
    );
    if count(&daemon_loop, "three_party.drive(") != 1 {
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

/// R11: the requested resolution queue is bounded, deduped, served
/// before exploration-named peers, and cleared once.
fn rule_r11_bounded_requested_queue(sources: &Sources) -> Option<String> {
    let participation = &sources.participation;
    if count(
        participation,
        "pub const MAX_REQUESTED_RESOLUTIONS: usize = 8;",
    ) != 1
    {
        return violation("R11", "the requested queue must stay bounded at 8");
    }
    let Some(state) = struct_body(participation, "NetDbDiscoveryState") else {
        return violation("R11", "the discovery state must remain explicit");
    };
    if !state.contains("requested_resolutions: VecDeque<RouterHash>,") {
        return violation("R11", "the discovery state must hold the requested queue");
    }
    let Some(signature) = function_signature(participation, "request_resolution") else {
        return violation("R11", "request_resolution must remain explicit");
    };
    if !signature.contains("&self,")
        || !signature.contains("target: RouterHash")
        || signature.contains("Store")
    {
        return violation(
            "R11",
            "request_resolution must accept a target only and cannot reach a store",
        );
    }
    let Some(request) = function_body(participation, "request_resolution") else {
        return violation("R11", "request_resolution must remain explicit");
    };
    for pinned in [
        "guard.resolving == Some(target)",
        "|| guard.requested_resolutions.contains(&target)",
        "|| guard.pending_resolutions.contains(&target)",
        "if guard.requested_resolutions.len() >= MAX_REQUESTED_RESOLUTIONS {",
        "guard.counters.requested_resolutions_refused_bound = guard",
        "guard.requested_resolutions.push_back(target);",
        "guard.counters.requested_resolutions_queued = guard",
    ] {
        if !request.contains(pinned) {
            return violation(
                "R11",
                "requested targets must dedupe against both queues, bound, and count",
            );
        }
    }
    let Some(targeted) = function_body(participation, "targeted_resolution_target") else {
        return violation("R11", "targeted_resolution_target must remain explicit");
    };
    if !targeted.contains(".requested_resolutions")
        || !targeted.contains(".find(|peer| !store.contains(peer))")
    {
        return violation("R11", "requested targets must skip peers the store holds");
    }
    let Some(pending) = function_body(participation, "pending_resolution_target") else {
        return violation("R11", "pending_resolution_target must remain explicit");
    };
    let Some(requested_at) = pending.find(".requested_resolutions") else {
        return violation("R11", "the requested queue must remain a named source");
    };
    let Some(exploration_at) = pending.find(".chain(guard.pending_resolutions.iter().copied())")
    else {
        return violation("R11", "the exploration queue must remain the second source");
    };
    if requested_at >= exploration_at {
        return violation(
            "R11",
            "requested targets must precede exploration-named peers",
        );
    }
    let Some(clear) = function_body(participation, "clear_resolution_target") else {
        return violation("R11", "clear_resolution_target must remain explicit");
    };
    for pinned in [
        "let before = self.requested_resolutions.len();",
        "self.requested_resolutions.retain(|peer| *peer != target);",
        "if self.requested_resolutions.len() != before {",
        "self.pending_resolutions.retain(|peer| *peer != target);",
    ] {
        if !clear.contains(pinned) {
            return violation(
                "R11",
                "clearing must remove both queues and count a requested target once",
            );
        }
    }
    if count(participation, "clear_resolution_target(") != 6
        || count(participation, "pending_resolutions.retain(") != 1
    {
        return violation(
            "R11",
            "every cleanup site must clear both queues through the helper",
        );
    }
    None
}

/// R12: one validated RouterInfo lookup engine; the deferred path writes no
/// store and verifies the carried signature before ingestion.
fn rule_r12_single_validated_lookup_engine(sources: &Sources) -> Option<String> {
    if count(&sources.seam, "pub fn begin_routerinfo_lookup(") != 1 {
        return violation("R12", "there must be exactly one RouterInfo lookup engine");
    }
    if count(&sources.participation, "begin_routerinfo_lookup(") != 1 {
        return violation(
            "R12",
            "the discovery spine must call the one lookup engine once",
        );
    }
    let Some(begin) = function_body(&sources.participation, "begin_peer_resolution") else {
        return violation("R12", "the discovery spine must keep begin_peer_resolution");
    };
    if !begin.contains("guard.seam.begin_routerinfo_lookup(") {
        return violation(
            "R12",
            "the discovery spine must start only the existing lookup engine",
        );
    }
    if count(&sources.daemon_lib, "discovery.begin_peer_resolution(") != 1 {
        return violation(
            "R12",
            "the daemon must start the spine resolution from one site",
        );
    }
    for forbidden in [
        "begin_routerinfo_lookup(",
        "begin_peer_resolution(",
        "begin_exploration(",
    ] {
        if sources.driver.contains(forbidden) {
            return violation("R12", "the driver must not own a lookup engine");
        }
    }
    let Some(pending) = function_body(&sources.driver, "process_pending_charlie") else {
        return violation("R12", "process_pending_charlie must remain explicit");
    };
    if !pending.contains("bootstrap.and_then(|store| validated_signer(store, &charlie_hash))")
        || !pending.contains("self.complete_msg4(")
        || !pending.contains("&charlie_key,")
    {
        return violation(
            "R12",
            "the deferred completion must verify under a validated signer",
        );
    }
    let Some(complete) = function_body(&sources.driver, "complete_msg4") else {
        return violation("R12", "complete_msg4 must remain explicit");
    };
    let Some(verify) = complete.find("verify_peer_test_carrier(") else {
        return violation(
            "R12",
            "the shared completion must verify the carried signature",
        );
    };
    let Some(ingest) = complete.find("ingest_peer_test_block(") else {
        return violation(
            "R12",
            "the shared completion must ingest the verified block",
        );
    };
    if verify >= ingest {
        return violation("R12", "the carried signature must verify before ingest");
    }
    let Some(defer) = function_signature(&sources.driver, "defer_charlie_msg4") else {
        return violation("R12", "defer_charlie_msg4 must remain explicit");
    };
    if defer.contains("SigningPublicKey") || defer.contains("bootstrap") {
        return violation(
            "R12",
            "the deferral must not receive a signer or the validated store",
        );
    }
    for forbidden in ["block.router_identity(", "block.signing_key("] {
        if sources.driver.contains(forbidden) {
            return violation("R12", "the driver must never take a signer from a message");
        }
    }
    None
}

/// R13: discovery rides the existing pump and tick only; the driver adds
/// no task, timer, socket, await, or unsafe code.
fn rule_r13_existing_pump_and_tick(sources: &Sources) -> Option<String> {
    for forbidden in [
        "thread::spawn",
        "tokio::spawn",
        "tokio::time",
        "std::time",
        "spawn(",
        "sleep(",
        "Instant::now",
        "TcpListener",
        "UdpSocket",
        "unsafe",
        "async fn",
        ".await",
    ] {
        if sources.driver.contains(forbidden) {
            return violation(
                "R13",
                "the driver must add no task, timer, socket, await, or unsafe code",
            );
        }
    }
    for name in [
        "drive",
        "drive_once",
        "on_in_session_block",
        "on_in_session_block_once",
        "defer_charlie_msg4",
    ] {
        let Some(signature) = function_signature(&sources.driver, name) else {
            return violation(
                "R13",
                "the discovery-carrying signatures must remain explicit",
            );
        };
        if !signature.contains("Option<&NetDbDiscoverySpine>") {
            return violation(
                "R13",
                "the driver must receive the existing discovery spine",
            );
        }
    }
    let Some(drive_once) = function_body(&sources.driver, "drive_once") else {
        return violation("R13", "drive_once must remain explicit");
    };
    let Some(process_at) = drive_once.find("self.process_pending_charlie(") else {
        return violation("R13", "the existing tick must process deferred Msg 4s");
    };
    let Some(gate_at) = drive_once.find("if now_ms < self.next_at_ms || !self.live.is_empty() {")
    else {
        return violation("R13", "the existing due gate must remain explicit");
    };
    if process_at >= gate_at {
        return violation(
            "R13",
            "deferred Msg 4s must run before the nothing-due gate",
        );
    }
    let Some(inputs) = struct_body(&sources.pump, "Ssu2CentralPumpInputs") else {
        return violation("R13", "the pump inputs must remain explicit");
    };
    if !inputs
        .contains("pub discovery: Option<Arc<crate::netdb_participation::NetDbDiscoverySpine>>,")
    {
        return violation("R13", "the pump must receive the same discovery spine");
    }
    let Some(on_in_session_at) = sources.pump.find("three_party.on_in_session_block(") else {
        return violation("R13", "the pump must keep the in-session driver call");
    };
    let Some(drive_at) = sources.pump.find("three_party.drive(") else {
        return violation("R13", "the pump must keep the drive call");
    };
    let Some(peer_test_at) = sources.pump.find("peer_test.drive(") else {
        return violation("R13", "the pump must keep the existing peer-test cadence");
    };
    if on_in_session_at >= drive_at || drive_at >= peer_test_at {
        return violation("R13", "the pump driver calls must keep their order");
    }
    if !sources.pump[on_in_session_at..drive_at].contains("discovery.as_deref(),")
        || !sources.pump[drive_at..peer_test_at].contains("discovery.as_deref(),")
    {
        return violation(
            "R13",
            "the pump must pass the spine into both existing driver calls",
        );
    }
    None
}

/// R14: no wire construction is added; the deferral reuses the signed
/// block and only the shared completion builds one Msg 6.
fn rule_r14_no_wire_construction(sources: &Sources) -> Option<String> {
    let driver = &sources.driver;
    if count(driver, "build_block(") != 9 {
        return violation(
            "R14",
            "the driver must keep its eight stock builders plus the helper",
        );
    }
    if count(driver, "PeerTestBlock::new(") != 1 || count(driver, "PeerTestBlock {") != 0 {
        return violation(
            "R14",
            "blocks must be built only through the existing helper",
        );
    }
    let Some(defer) = function_body(driver, "defer_charlie_msg4") else {
        return violation("R14", "defer_charlie_msg4 must remain explicit");
    };
    for forbidden in [
        "build_block(",
        "sign(",
        "send_peer_test_out_of_session(",
        "PeerTestBlock::new(",
    ] {
        if defer.contains(forbidden) {
            return violation("R14", "the deferral must not construct or send a new block");
        }
    }
    if !defer.contains("block: block.clone(),") {
        return violation("R14", "the deferral must retain the signed block unchanged");
    }
    let Some(complete) = function_body(driver, "complete_msg4") else {
        return violation("R14", "complete_msg4 must remain explicit");
    };
    if complete.contains("build_block(")
        || complete.contains("sign(")
        || !complete.contains("self.send_msg6_now(service, entry.nonce, now_secs);")
        || !complete
            .contains("live.msg6_due_ms = Some(now_ms.saturating_add(THREE_PARTY_MSG6_DELAY_MS));")
    {
        return violation(
            "R14",
            "the completion must delegate Msg 6 or schedule the stock delay",
        );
    }
    let Some(immediate) = function_body(driver, "send_msg6_now") else {
        return violation("R14", "send_msg6_now must remain explicit");
    };
    if count(immediate, "build_block(") != 1
        || !immediate
            .contains("build_block(6, None, nonce, timestamp, entry.alice_endpoint, Vec::new())")
        || !immediate.contains("Vec::new()")
        || !immediate.contains("self.send_msg6(service, target, &intro, block6)")
    {
        return violation(
            "R14",
            "the immediate send must build one fresh unsigned Msg 6",
        );
    }
    let Some(delayed) = function_body(driver, "process_delayed_msg6") else {
        return violation("R14", "process_delayed_msg6 must remain explicit");
    };
    if count(delayed, "build_block(") != 1
        || !delayed
            .contains("build_block(6, None, nonce, timestamp, entry.alice_endpoint, Vec::new())")
        || !delayed.contains("Vec::new()")
        || !delayed.contains("self.send_msg6(service, target, &intro, block6)")
        || delayed.contains("sign(")
    {
        return violation(
            "R14",
            "the delayed send must build one fresh unsigned Msg 6",
        );
    }
    let Some(msg5) = function_body(driver, "send_msg5_answer") else {
        return violation("R14", "send_msg5_answer must remain explicit");
    };
    if !msg5.contains("build_block(\n            5,")
        || !msg5.contains("signature.to_vec(),")
        || !msg5.contains("send_peer_test_out_of_session(target, &intro, block5)")
    {
        return violation("R14", "Msg 5 must copy Charlie's signed Msg 3 data");
    }
    let Some(observation) = function_body(driver, "answer_observation") else {
        return violation("R14", "answer_observation must remain explicit");
    };
    if !observation.contains("build_block(7, None, entry.nonce, timestamp, observed, Vec::new())")
        || observation.contains("sign(")
        || !observation.contains("send_peer_test_out_of_session(target, &intro, block7)")
    {
        return violation(
            "R14",
            "Msg 7 must be one fresh unsigned block sent to the observed source",
        );
    }
    let Some(send_msg6) = function_body(driver, "send_msg6") else {
        return violation("R14", "send_msg6 must remain explicit");
    };
    if count(send_msg6, "send_peer_test_out_of_session(") != 1 {
        return violation(
            "R14",
            "the checked send must use the existing out-of-session send once",
        );
    }
    None
}

/// R15: out-of-session targets match a bound address family and come from
/// validated records; no matching target is a typed counted refusal.
fn rule_r15_family_matched_targets(sources: &Sources) -> Option<String> {
    let driver = &sources.driver;
    let Some(signature) = function_signature(driver, "resolve_target") else {
        return violation("R15", "resolve_target must remain explicit");
    };
    if !signature.contains("service: &Ssu2RuntimeService")
        || !signature.contains("family: AddressFamily")
    {
        return violation(
            "R15",
            "resolve_target must remain bound to the narrow service and an address family",
        );
    }
    let Some(target) = function_body(driver, "resolve_target") else {
        return violation("R15", "resolve_target must remain explicit");
    };
    let Some(bound) = target.find("let local_ip = service.bound_peer_test_endpoint(family)?.ip();")
    else {
        return violation(
            "R15",
            "resolve_target must require a bound peer-test family",
        );
    };
    let Some(lock) = target.find("let bootstrap = bootstrap?.lock().ok()?;") else {
        return violation("R15", "resolve_target must keep its validated lookup");
    };
    if bound >= lock {
        return violation(
            "R15",
            "the runtime family check must precede the NetDB lock",
        );
    }
    let Some(family) = target.find("if parsed.family() != Some(family) {") else {
        return violation("R15", "resolve_target must skip a mismatched family");
    };
    let Some(host) = target.find("let (Some(host), Some(port), Some(intro)) =") else {
        return violation("R15", "resolve_target must require host, port and intro");
    };
    if family >= host {
        return violation(
            "R15",
            "the family must match before host, port and intro are accepted",
        );
    }
    let Some(dialable) = function_body(driver, "dialable_target") else {
        return violation("R15", "dialable_target must remain explicit");
    };
    if !dialable.contains("let resolved = resolve_target(service, bootstrap, peer_hash, family);")
        || !dialable.contains("self.counters.refused_charlie_target =")
        || !dialable.contains("reason = \"no_dialable_target\"")
        || !dialable.contains("if resolved.is_none() {")
    {
        return violation(
            "R15",
            "a missing target must be counted with the stable no_dialable_target reason",
        );
    }
    let Some(complete) = function_body(driver, "complete_msg4") else {
        return violation("R15", "complete_msg4 must remain explicit");
    };
    if !complete.contains("entry.alice_endpoint.family(),\n            \"alice\",")
        || !complete.contains("self.dialable_target(")
    {
        return violation("R15", "Alice's Msg 6 must use the tested endpoint family");
    }
    let Some(observation) = function_body(driver, "answer_observation") else {
        return violation("R15", "answer_observation must remain explicit");
    };
    if !observation
        .contains("endpoint_allowed_for_peer_test(service, observed.family(), observed.ip())")
        || !observation.contains("validated_intro(store, &entry.alice_hash, observed.family())")
        || !observation.contains("let target = SocketAddr::new(observed.ip(), observed.port());")
        || !observation
            .contains("build_block(7, None, entry.nonce, timestamp, observed, Vec::new())")
        || !observation.contains("send_peer_test_out_of_session(target, &intro, block7)")
        || observation.contains("self.dialable_target(")
    {
        return violation(
            "R15",
            "Charlie's Msg 7 must target the observed source with Alice's validated key",
        );
    }
    let Some(third_body) = function_body(driver, "select_third_peer") else {
        return violation("R15", "select_third_peer must remain explicit");
    };
    if !third_body.contains("self.counters.refused_helper_ineligible =") {
        return violation(
            "R15",
            "an ineligible helper must be counted as a typed refusal",
        );
    }
    let Some(selection) = function_signature(driver, "select_third_peer") else {
        return violation("R15", "select_third_peer must remain explicit");
    };
    if !selection.contains("family: AddressFamily") {
        return violation("R15", "Bob's helper selection must carry the tested family");
    }
    None
}

/// R16: the out-of-session Msg 6 send result is checked; only an accepted
/// send resolves, refuses, or removes a pending lookup.
fn rule_r16_checked_send_outcome(sources: &Sources) -> Option<String> {
    let driver = &sources.driver;
    if driver.contains("let _ = service.send_peer_test_out_of_session(") {
        return violation("R16", "the Msg 6 send result must never be discarded");
    }
    let Some(send) = function_body(driver, "send_msg6") else {
        return violation("R16", "send_msg6 must remain explicit");
    };
    let Some(check) = send.find(
        "if service\n            .send_peer_test_out_of_session(target, intro, block6)\n            .is_err()\n        {",
    ) else {
        return violation("R16", "send_msg6 must check the runtime send result");
    };
    let Some(refused) = send.find("self.counters.refused_charlie_send =") else {
        return violation("R16", "a refused send must count refused_charlie_send");
    };
    let Some(reason) = send.find("reason = \"charlie_send\",") else {
        return violation(
            "R16",
            "a refused send must log the stable charlie_send reason",
        );
    };
    let Some(stop) = send.find("return false;") else {
        return violation("R16", "a refused send must not report success");
    };
    let Some(resolved) = send.find("transition = \"three_party_peer_test_resolved\",") else {
        return violation("R16", "an accepted send must log the resolved transition");
    };
    if !(check < refused && refused < reason && reason < stop && stop < resolved) {
        return violation(
            "R16",
            "only the accepted branch after the refusal may report resolved",
        );
    }
    let Some(complete) = function_body(driver, "complete_msg4") else {
        return violation("R16", "complete_msg4 must remain explicit");
    };
    if complete.contains("three_party_peer_test_resolved")
        || complete.contains("live.msg6_sent = true")
        || !complete.contains("self.send_msg6_now(service, entry.nonce, now_secs);")
    {
        return violation(
            "R16",
            "the completion must delegate to the checked immediate send",
        );
    }
    let Some(immediate) = function_body(driver, "send_msg6_now") else {
        return violation("R16", "send_msg6_now must remain explicit");
    };
    let Some(checked) = immediate.find(
        "if !self.send_msg6(service, target, &intro, block6) {\n            return false;\n        }",
    ) else {
        return violation(
            "R16",
            "the immediate Msg 6 send must check the runtime result",
        );
    };
    let Some(sent) = immediate.find("live.msg6_sent = true;") else {
        return violation("R16", "the accepted send must record the sent state");
    };
    if checked >= sent || immediate.contains("three_party_peer_test_resolved") {
        return violation(
            "R16",
            "only the accepted immediate send may mark Msg 6 sent and report resolved",
        );
    }
    let Some(delayed) = function_body(driver, "process_delayed_msg6") else {
        return violation("R16", "process_delayed_msg6 must remain explicit");
    };
    let Some(delayed_send) = delayed.find("if self.send_msg6(service, target, &intro, block6)")
    else {
        return violation("R16", "the delayed Msg 6 send must be checked");
    };
    let Some(delayed_sent) = delayed.find("live.msg6_sent = true;") else {
        return violation("R16", "the accepted delayed send must record its state");
    };
    if delayed_send >= delayed_sent || delayed.contains("three_party_peer_test_resolved") {
        return violation("R16", "only the accepted delayed send may mark Msg 6 sent");
    }
    let Some(pending) = function_body(driver, "process_pending_charlie") else {
        return violation("R16", "process_pending_charlie must remain explicit");
    };
    if pending.contains("three_party_peer_test_resolved") {
        return violation(
            "R16",
            "the deferred completion must not log resolved outside the checked send",
        );
    }
    let Some(done) = pending.find("if completed {") else {
        return violation("R16", "deferred cleanup must require a processed Msg 4");
    };
    let after = &pending[done..];
    let Some(remove) = after.find("self.pending_charlie.remove(&nonce);") else {
        return violation("R16", "deferred completion must remove its pending entry");
    };
    let Some(counted) = after.find("self.counters.completed_charlie_lookups =") else {
        return violation("R16", "deferred completion must count the processed lookup");
    };
    if remove >= counted {
        return violation(
            "R16",
            "the pending entry may be removed only after the Msg 4 is processed",
        );
    }
    None
}

/// R17: a peer-test datagram carries its message marker through staging so
/// the pump counts and logs a failed `send_to` without I2NP message ids.
fn rule_r17_pump_peer_test_failure(sources: &Sources) -> Option<String> {
    let runtime = &sources.runtime;
    let Some(trace) = struct_body(runtime, "TracedI2np") else {
        return violation("R17", "TracedI2np must remain explicit");
    };
    if !trace.contains("peer_test_message: Option<u8>") {
        return violation(
            "R17",
            "the staged trace must carry the peer-test message marker",
        );
    }
    let Some(stage) = function_body(runtime, "stage_peer_test_locked") else {
        return violation("R17", "stage_peer_test_locked must remain explicit");
    };
    if !stage.contains("peer_test_message: Some(message),") {
        return violation("R17", "the peer-test stager must mark the staged datagram");
    }
    let Some(entry) = function_body(runtime, "send_peer_test_out_of_session") else {
        return violation("R17", "send_peer_test_out_of_session must remain explicit");
    };
    let entry = entry.split_whitespace().collect::<String>();
    if entry
        != "self.send_peer_test_out_of_session_with_timestamp(target,receiver_intro,block,crate::wire_time::now_wire_timestamp(),)"
    {
        return violation(
            "R17",
            "the public sender must delegate the rounded timestamp to the single checked seam",
        );
    }
    let Some(send) = function_body(runtime, "send_peer_test_out_of_session_with_timestamp") else {
        return violation(
            "R17",
            "the timestamp-aware checked sender must remain explicit",
        );
    };
    let Some(family) = send.find(
        "if self.bound_peer_test_endpoint(family).is_none() {\n            return Err(ProductionPeerTestError::InvalidTarget);\n        }",
    ) else {
        return violation("R17", "the out-of-session send must require a bound family");
    };
    let Some(stage_at) = send.find("if !stage_peer_test_locked(") else {
        return violation(
            "R17",
            "the out-of-session send must stage through the marked stager",
        );
    };
    if family >= stage_at {
        return violation("R17", "the bound family must be checked before staging");
    }
    let Some(flush) = function_body(runtime, "flush_staged") else {
        return violation("R17", "flush_staged must remain explicit");
    };
    if count(
        flush,
        "peer_test_message: datagram.trace.peer_test_message,",
    ) != 1
        || count(flush, "peer_test_message: first.peer_test_message,") != 2
    {
        return violation(
            "R17",
            "the peer-test marker must survive the pump and reorder staging",
        );
    }
    let Some(failed) = flush.find("if let Some(message) = send.peer_test_message {") else {
        return violation("R17", "the pump must observe a failed peer-test send");
    };
    if !flush[failed..].contains("self.note_peer_test_send_failure(message);") {
        return violation("R17", "the peer-test failure must reach the counted logger");
    }
    if !flush.contains("if let Some(message) = previous.trace.peer_test_message {") {
        return violation("R17", "the released held datagram must observe its failure");
    }
    let Some(note) = function_body(runtime, "note_peer_test_send_failure") else {
        return violation("R17", "note_peer_test_send_failure must remain explicit");
    };
    if !note.contains(".peer_test_send_failures")
        || !note.contains("fetch_add(1, Ordering::Relaxed)")
        || !note.contains("transition = \"udp_peer_test_send_failed\"")
        || !note.contains("reason = \"send_failed\"")
    {
        return violation(
            "R17",
            "the failed peer-test send must be counted with a stable reason",
        );
    }
    if note.contains("message_ids") {
        return violation(
            "R17",
            "the peer-test failure line must not require I2NP message ids",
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

const RULES: [Rule; 17] = [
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
        pins: "Alice pre-picks only Bob; Bob's Charlie skips Alice; targets and signer from validated records",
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
    Rule {
        id: "R11",
        name: "bounded-requested-queue",
        pins: "requested queue bound 8; dedupe; requested-first; clear both queues once",
        check: rule_r11_bounded_requested_queue,
    },
    Rule {
        id: "R12",
        name: "single-validated-lookup-engine",
        pins: "one RouterInfo engine; validated signer only; verify before ingest; no store write",
        check: rule_r12_single_validated_lookup_engine,
    },
    Rule {
        id: "R13",
        name: "existing-pump-and-tick",
        pins: "no task/timer/socket/await/unsafe; pump passes the spine to both existing calls",
        check: rule_r13_existing_pump_and_tick,
    },
    Rule {
        id: "R14",
        name: "no-wire-construction",
        pins: "eight stock builders; deferral reuses the signed block; unsigned Msg 6/7 and copied signed Msg 5",
        check: rule_r14_no_wire_construction,
    },
    Rule {
        id: "R15",
        name: "family-matched-targets",
        pins: "stock B/version/family/endpoint eligibility; bound family before the NetDB lock; observed source Msg 7",
        check: rule_r15_family_matched_targets,
    },
    Rule {
        id: "R16",
        name: "checked-send-outcome",
        pins: "immediate/delayed Msg 6 results checked; refusal counted and logged; resolved only on accepted send",
        check: rule_r16_checked_send_outcome,
    },
    Rule {
        id: "R17",
        name: "pump-peer-test-failure",
        pins: "peer-test marker survives staging; failed send_to counted without message ids",
        check: rule_r17_pump_peer_test_failure,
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
    let early_parse = "\n            parse_out_of_session_peer_test_datagram(&mut peer_probe, &self.shared.local_intro);";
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

#[test]
fn r11_probe_catches_an_unbounded_requested_queue() {
    let mut sources = current();
    let bounded = "pub const MAX_REQUESTED_RESOLUTIONS: usize = 8;";
    assert!(
        sources.participation.contains(bounded),
        "R11: queue bound mutation must match production text"
    );
    sources.participation = sources
        .participation
        .replace(bounded, "pub const MAX_REQUESTED_RESOLUTIONS: usize = 64;");
    assert!(
        rule_r11_bounded_requested_queue(&sources).is_some(),
        "R11: an unbounded requested queue must be reported"
    );
}

#[test]
fn r12_probe_catches_a_second_lookup_engine() {
    let mut sources = current();
    sources.participation.push_str(
        "\nguard.seam.begin_routerinfo_lookup(store, 0, target, &routing_key, None, None);\n",
    );
    assert!(
        rule_r12_single_validated_lookup_engine(&sources).is_some(),
        "R12: a second lookup engine call must be reported"
    );
}

#[test]
fn r13_probe_catches_driver_owned_timer() {
    let mut sources = current();
    sources.driver.push_str("\nstd::time::Instant::now();\n");
    assert!(
        rule_r13_existing_pump_and_tick(&sources).is_some(),
        "R13: a driver-owned timer must be reported"
    );
}

#[test]
fn r14_probe_catches_a_new_block_builder() {
    let mut sources = current();
    sources
        .driver
        .push_str("\nlet _ = build_block(8, None, 0, 0, endpoint, Vec::new());\n");
    assert!(
        rule_r14_no_wire_construction(&sources).is_some(),
        "R14: a new block construction must be reported"
    );
}

#[test]
fn r15_probe_catches_a_fixed_family_target() {
    let mut sources = current();
    let family = "            entry.alice_endpoint.family(),\n            \"alice\",";
    assert!(
        sources.driver.contains(family),
        "R15: family mutation must match production text"
    );
    sources.driver = sources.driver.replace(
        family,
        "            AddressFamily::Ipv4,\n            \"alice\",",
    );
    assert!(
        rule_r15_family_matched_targets(&sources).is_some(),
        "R15: a fixed-family Msg 6 target must be reported"
    );
}

#[test]
fn r16_probe_catches_a_discarded_send_result() {
    let mut sources = current();
    let checked = "if service\n            .send_peer_test_out_of_session(target, intro, block6)\n            .is_err()\n        {";
    assert!(
        sources.driver.contains(checked),
        "R16: send-result mutation must match production text"
    );
    sources.driver = sources.driver.replace(
        checked,
        "let _ = service.send_peer_test_out_of_session(target, intro, block6);\n        if false {",
    );
    assert!(
        rule_r16_checked_send_outcome(&sources).is_some(),
        "R16: a discarded send result must be reported"
    );
}

#[test]
fn r17_probe_catches_a_silent_peer_test_send_failure() {
    let mut sources = current();
    let observed = "                    if let Some(message) = send.peer_test_message {\n                        self.note_peer_test_send_failure(message);\n                    }\n";
    assert!(
        sources.runtime.contains(observed),
        "R17: pump failure mutation must match production text"
    );
    sources.runtime = sources.runtime.replacen(observed, "", 1);
    assert!(
        rule_r17_pump_peer_test_failure(&sources).is_some(),
        "R17: a silent failed peer-test send must be reported"
    );
}

#[test]
fn r17_probe_catches_the_unchecked_timestamp_sender() {
    let mut sources = current();
    assert!(rule_r17_pump_peer_test_failure(&sources).is_none());
    let entry = "self.send_peer_test_out_of_session_with_timestamp(\n            target,\n            receiver_intro,\n            block,\n            crate::wire_time::now_wire_timestamp(),\n        )";
    assert_eq!(count(&sources.runtime, entry), 1);
    sources.runtime = sources.runtime.replace(entry, "Ok(())");
    assert!(
        rule_r17_pump_peer_test_failure(&sources).is_some(),
        "R17: the public sender must not skip the checked seam"
    );
}

#[test]
fn r17_probe_catches_unbound_family_bypass() {
    let mut sources = current();
    assert!(rule_r17_pump_peer_test_failure(&sources).is_none());
    let family = "if self.bound_peer_test_endpoint(family).is_none() {\n            return Err(ProductionPeerTestError::InvalidTarget);\n        }";
    assert_eq!(count(&sources.runtime, family), 1);
    sources.runtime = sources.runtime.replace(
        family,
        "if false {\n            return Err(ProductionPeerTestError::InvalidTarget);\n        }",
    );
    assert!(
        rule_r17_pump_peer_test_failure(&sources).is_some(),
        "R17: the new seam must still reject an unbound family"
    );
}

#[test]
fn r17_probe_catches_unmarked_timestamp_staging() {
    let mut sources = current();
    assert!(rule_r17_pump_peer_test_failure(&sources).is_none());
    let staged = "if !stage_peer_test_locked(";
    assert_eq!(count(&sources.runtime, staged), 1);
    sources.runtime = sources.runtime.replace(staged, "if !stage_one_locked(");
    assert!(
        rule_r17_pump_peer_test_failure(&sources).is_some(),
        "R17: the timestamp-aware sender must still stage through the marked path"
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
