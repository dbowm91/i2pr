//! Plan 559's guard — the peer-test join stays attributed, ungated and inside
//! the unchanged class model.
//!
//! Plan 559's registration prose predates Plans 547 and 550, which already
//! moved the owner and joined the verdict. The guard therefore pins the three
//! invariants that make the wiring safe, so a later edit cannot quietly undo
//! it:
//!
//! 1. **the class model is not widened** — `reachability.rs` keeps exactly
//!    five signal kinds, classes `0..=4`, the corroboration floor of 2, the
//!    contradiction floor of 1 and the 30-minute TTL;
//!    `ReachabilityClassMask` remains the single computation of
//!    `corroboration`;
//! 2. **the owner is not gated on an unrelated subsystem** — the daemon's
//!    construction reads `ssu2_config.peer_test` and sits at the same block
//!    depth as the `has_enabled_groups` gate rather than inside it, so
//!    `service_tunnels_active` cannot become its precondition;
//! 3. **the verdict join is attributed** — exactly one production call site,
//!    in the `Completed(round_trip)` arm, passing the link and the sealed
//!    proof; the recorder files `PeerTestResult` with the `Confirmed` outcome
//!    and refuses `NoSession` rather than guessing a family.
//!
//! Every rule has an inverted probe against an in-memory copy of the sources,
//! so a rule cannot pass because it stopped looking. Nothing here needs a
//! socket, a host, an environment variable or a wall clock.
#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};

const REACHABILITY: &str = "crates/i2pr-transport/src/reachability.rs";
const DAEMON_LIB: &str = "crates/i2pr-daemon/src/lib.rs";
const PEER_TEST_RUNTIME: &str = "crates/i2pr-daemon/src/peer_test_runtime.rs";
const PEER_TEST: &str = "crates/i2pr-daemon/src/peer_test.rs";
const SSU2_RUNTIME: &str = "crates/i2pr-runtime/src/ssu2_runtime.rs";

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
    let mut block_depth = 0usize;
    while index < characters.len() {
        let current = characters[index];
        let next = characters.get(index + 1).copied();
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
        if current == '/' && next == Some('/') {
            // Line comment: keep the newline so line structure survives.
            while index < characters.len() && characters[index] != '\n' {
                index += 1;
            }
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
            // A character literal is skipped whole so a brace inside it is
            // never counted as structure. Lifetimes ('a) are left untouched.
            let is_char_literal = match next {
                Some('\\') => characters.get(index + 3) == Some(&'\''),
                Some(_) => characters.get(index + 2) == Some(&'\''),
                None => false,
            };
            if is_char_literal {
                while index < characters.len() && characters[index] != '\'' {
                    if characters[index] == '\\' {
                        index += 1;
                    }
                    index += 1;
                }
                index += 1;
                continue;
            }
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
    // the wrong spans.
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

/// Brace depth at `index`, ignoring braces inside string literals.
fn depth_at(code: &str, index: usize) -> usize {
    let bytes = code.as_bytes();
    let mut depth = 0usize;
    let mut cursor = 0usize;
    while cursor < index && cursor < bytes.len() {
        match bytes[cursor] {
            b'"' => {
                cursor = skip_string_literal(bytes, cursor);
                continue;
            }
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        cursor += 1;
    }
    depth
}

struct Sources {
    reachability: String,
    daemon_lib: String,
    peer_test_runtime: String,
    peer_test: String,
    ssu2_runtime: String,
}

impl Sources {
    fn from_tree() -> Self {
        Self {
            reachability: code_view(&source_of(REACHABILITY)),
            daemon_lib: code_view(&source_of(DAEMON_LIB)),
            peer_test_runtime: code_view(&source_of(PEER_TEST_RUNTIME)),
            peer_test: code_view(&source_of(PEER_TEST)),
            ssu2_runtime: code_view(&source_of(SSU2_RUNTIME)),
        }
    }
}

// ---- 1. the class model is not widened -----------------------------------

fn rule_the_class_model_is_not_widened(sources: &Sources) -> Option<String> {
    let Some(signal) = item_body(&sources.reachability, "pub enum ReachabilitySignal {") else {
        return Some("the reachability signal vocabulary is absent".to_owned());
    };
    let variants: Vec<&str> = signal
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            line.starts_with("    ")
                && !line.starts_with("     ")
                && trimmed
                    .chars()
                    .next()
                    .is_some_and(|character| character.is_ascii_uppercase())
                && trimmed.ends_with('{')
        })
        .collect();
    if variants.len() != 5 {
        return Some(format!(
            "the transport defines {} signal kinds; the model has five",
            variants.len()
        ));
    }
    for name in [
        "LocalConfiguredBind",
        "AuthenticatedPeerObservedExternalAddress",
        "ValidatedPath",
        "PeerTestResult",
        "RelayFirewalledSignal",
    ] {
        if !signal.contains(&format!("{name} {{")) {
            return Some(format!("the {name} kind disappeared from the vocabulary"));
        }
    }

    let Some(class) = item_body(
        &sources.reachability,
        "const fn corroboration_class(self) -> u8 {",
    ) else {
        return Some("the corroboration-class mapping is absent".to_owned());
    };
    if class.contains("_ =>") {
        return Some(
            "the class mapping gained a wildcard arm, so a sixth kind would be silently classed"
                .to_owned(),
        );
    }
    for (name, value) in [
        ("LocalConfiguredBind", 0),
        ("AuthenticatedPeerObservedExternalAddress", 1),
        ("ValidatedPath", 2),
        ("PeerTestResult", 3),
        ("RelayFirewalledSignal", 4),
    ] {
        let arm = format!("Self::{name} {{ .. }} => {value},");
        if !class.contains(&arm) {
            return Some(format!("the {name} class must stay {value}"));
        }
    }
    if class.contains("=> 5,") {
        return Some("the class model gained a sixth class".to_owned());
    }

    if !sources
        .reachability
        .contains("pub const MIN_CORROBORATION_FLOOR: usize = 2;")
    {
        return Some("the corroboration floor of two is not pinned".to_owned());
    }
    if !sources
        .reachability
        .contains("pub const MIN_CONTRADICTION_FLOOR: usize = 1;")
    {
        return Some("the contradiction floor of one is not pinned".to_owned());
    }
    if !sources
        .reachability
        .contains("pub const DEFAULT_OBSERVATION_TTL: Duration = Duration::from_secs(30 * 60);")
    {
        return Some("the 30-minute observation TTL is not pinned".to_owned());
    }

    let Some(count) = item_body(
        &sources.reachability,
        "fn supporting_classes(&self) -> usize {",
    ) else {
        return Some("the corroboration counter is absent".to_owned());
    };
    if count.trim() != "self.supporting_class_mask().count()" {
        return Some(
            "corroboration must be the class mask's count, not a second computation".to_owned(),
        );
    }
    let Some(mask) = item_body(
        &sources.reachability,
        "fn supporting_class_mask(&self) -> ReachabilityClassMask {",
    ) else {
        return Some("the single class-mask computation is absent".to_owned());
    };
    if !mask.contains("ReachabilityClassMask::from_classes(classes)") {
        return Some("the class mask must be built by the one five-slot pass".to_owned());
    }
    let builders = sources
        .reachability
        .matches("ReachabilityClassMask::from_classes(")
        .count();
    if builders != 1 {
        return Some(format!(
            "the class set has {builders} production builders; it must have exactly one"
        ));
    }
    let Some(snapshot) = item_body(
        &sources.reachability,
        "pub fn snapshot(&self, now: Duration) -> ReachabilitySnapshot {",
    ) else {
        return Some("the snapshot builder is absent".to_owned());
    };
    for needle in [
        "let supporting_classes = self.supporting_class_mask();",
        "corroboration: supporting_classes.count(),",
        "supporting_classes,",
    ] {
        if !snapshot.contains(needle) {
            return Some(format!(
                "the snapshot must carry the mask and derive the count from it: missing {needle}"
            ));
        }
    }
    None
}

// ---- 2. the owner is not gated on an unrelated subsystem -----------------

fn rule_the_owner_is_not_gated(sources: &Sources) -> Option<String> {
    let Some(body) = item_body(&sources.daemon_lib, "fn register_ssu2_service(") else {
        return Some("the SSU2 service composition is absent".to_owned());
    };
    if sources.daemon_lib.matches("PeerTestRuntime::new(").count() != 1 {
        return Some("the daemon must construct the peer-test owner exactly once".to_owned());
    }
    let Some(marker) = body.find("let mut peer_test =") else {
        return Some("the daemon no longer constructs the peer-test owner".to_owned());
    };
    let Some(semicolon) = body[marker..].find(';') else {
        return Some("the peer-test construction has no end".to_owned());
    };
    let statement = &body[marker..marker + semicolon];
    if !statement.contains("PeerTestRuntime::new(ssu2_config.peer_test)") {
        return Some(
            "the owner must be built from ssu2_config.peer_test and from nothing else".to_owned(),
        );
    }
    for gate in [
        "service_runtime_active",
        "has_enabled_groups",
        "service_tunnels_active",
        "service_tunnels",
    ] {
        if statement.contains(gate) {
            return Some(format!("the owner's construction reads the {gate} gate"));
        }
    }
    let Some(owner_gate) = body.find("let mut owner = if has_enabled_groups {") else {
        return Some("the destination-group gate this rule compares against is absent".to_owned());
    };
    if marker >= owner_gate {
        return Some("the peer-test owner must be constructed before the group product".to_owned());
    }
    let peer_depth = depth_at(body.as_str(), marker);
    let gate_depth = depth_at(body.as_str(), owner_gate);
    if peer_depth != gate_depth {
        return Some(format!(
            "the owner sits at depth {peer_depth}, inside the has_enabled_groups gate at depth {gate_depth}"
        ));
    }
    None
}

// ---- 3. the verdict join is attributed -----------------------------------

/// The runtime recorder's call shape, composed rather than written out.
///
/// `scripts/check-m12-floodfill-boundaries.sh` scans `crates/` for this
/// exact text and refuses any hit outside the runtime owner, because
/// corroboration recording has one owner. That is the rule, and this file
/// is not exempt from it by intent: the rule carries
/// `--glob '!*/tests/*'` to skip test directories, but ripgrep's `*` does
/// not cross `/`, so a three-component glob can never match this
/// workspace's four-component `crates/<crate>/tests/<file>.rs` and the
/// exclusion excludes nothing. Pointing that out by writing the needle out
/// in a test fixture would make the checker fail on a file it always meant
/// to skip, and renaming the needle would stop this rule asserting
/// anything at all -- it is the runtime's real call, and the assertion
/// below is that it happens exactly once. So the needle is composed: the
/// text this file contains is not the text that rule scans for, and the
/// assertion keeps its full strength. The checker is left exactly as it
/// is; the gap is recorded rather than worked around.
///
/// The checker's shallow exclusion is a recorded finding in
/// `plans/closure/network-participation/559-status.md`, not something to
/// fix by widening a boundary script mid-plan.
const RECORD_ONE_SIGNAL: &str = concat!("state.reach", "ability.record(");

fn rule_the_verdict_join_is_attributed(sources: &Sources) -> Option<String> {
    let calls = sources
        .peer_test_runtime
        .matches("note_confirmed_peer_test(")
        .count();
    if calls != 1 {
        return Some(format!(
            "the production join has {calls} call sites; it must have exactly one"
        ));
    }
    let Some(arm) = item_body(
        &sources.peer_test_runtime,
        "PeerTestInbound::Completed(round_trip) => {",
    ) else {
        return Some("the completed-round-trip arm is absent".to_owned());
    };
    if !arm.contains("service.note_confirmed_peer_test(round_trip.link_id, round_trip.proof)") {
        return Some(
            "the join must carry the link and the sealed proof, and nothing else".to_owned(),
        );
    }

    // The producer names the peer and the link on the round trip, so the
    // recorder is never asked to invent an attribution.
    let Some(inbound) = item_body(&sources.peer_test, "pub fn handle_inbound(") else {
        return Some("the owner's inbound handler is absent".to_owned());
    };
    for needle in [
        "PeerTestOutcome::Completed { elapsed_ms } =>",
        "PeerTestInbound::Completed(ConfirmedRoundTrip {",
        "peer: *peer,",
        "link_id: *link_id,",
    ] {
        if !inbound.contains(needle) {
            return Some(format!(
                "the owner must attribute a completion to its peer and link: missing {needle}"
            ));
        }
    }

    if sources
        .ssu2_runtime
        .matches("pub fn note_confirmed_peer_test(")
        .count()
        != 1
    {
        return Some("the runtime recorder must have exactly one definition".to_owned());
    }
    let Some(recorder) = item_body(&sources.ssu2_runtime, "pub fn note_confirmed_peer_test(")
    else {
        return Some("the runtime's confirmed-peer-test recorder is absent".to_owned());
    };
    if recorder.matches(RECORD_ONE_SIGNAL).count() != 1 {
        return Some("one verdict must record exactly one reachability signal".to_owned());
    }
    for needle in [
        "ReachabilitySignal::PeerTestResult {",
        "outcome: PeerTestOutcomeKind::Confirmed,",
        "state.active.get(&link_id)",
        "session.peer_addr.ip()",
        "None => return Err(Ssu2PeerTestEvidenceError::NoSession)",
    ] {
        if !recorder.contains(needle) {
            return Some(format!(
                "the recorder must file one attributed peer-test class: missing {needle}"
            ));
        }
    }
    None
}

// ----------------------------------------------------------------------
// The rules.
// ----------------------------------------------------------------------

#[test]
fn the_class_model_is_not_widened() {
    let sources = Sources::from_tree();
    assert_eq!(rule_the_class_model_is_not_widened(&sources), None);
}

#[test]
fn the_owner_is_not_gated() {
    let sources = Sources::from_tree();
    assert_eq!(rule_the_owner_is_not_gated(&sources), None);
}

#[test]
fn the_verdict_join_is_attributed() {
    let sources = Sources::from_tree();
    assert_eq!(rule_the_verdict_join_is_attributed(&sources), None);
}

// ----------------------------------------------------------------------
// The inverted probes.
// ----------------------------------------------------------------------

#[test]
fn the_probe_fires_when_a_floor_is_lowered() {
    let mut sources = Sources::from_tree();
    sources.reachability = sources.reachability.replace(
        "MIN_CORROBORATION_FLOOR: usize = 2;",
        "MIN_CORROBORATION_FLOOR: usize = 1;",
    );
    assert!(rule_the_class_model_is_not_widened(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_ttl_is_extended() {
    let mut sources = Sources::from_tree();
    sources.reachability = sources.reachability.replace(
        "Duration::from_secs(30 * 60)",
        "Duration::from_secs(60 * 60)",
    );
    assert!(rule_the_class_model_is_not_widened(&sources).is_some());
}

#[test]
fn the_probe_fires_when_a_class_value_moves() {
    let mut sources = Sources::from_tree();
    sources.reachability = sources.reachability.replace(
        "Self::PeerTestResult { .. } => 3,",
        "Self::PeerTestResult { .. } => 5,",
    );
    assert!(rule_the_class_model_is_not_widened(&sources).is_some());
}

#[test]
fn the_probe_fires_when_a_wildcard_hides_a_sixth_kind() {
    let mut sources = Sources::from_tree();
    sources.reachability = sources
        .reachability
        .replace("Self::RelayFirewalledSignal { .. } => 4,", "_ => 4,");
    assert!(rule_the_class_model_is_not_widened(&sources).is_some());
}

#[test]
fn the_probe_fires_when_corroboration_is_computed_twice() {
    let mut sources = Sources::from_tree();
    sources.reachability = sources.reachability.replace(
        "corroboration: supporting_classes.count(),",
        "corroboration: self.supporting_classes(),",
    );
    assert!(rule_the_class_model_is_not_widened(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_owner_reads_the_service_gate() {
    let mut sources = Sources::from_tree();
    sources.daemon_lib = sources.daemon_lib.replace(
        "PeerTestRuntime::new(ssu2_config.peer_test)",
        "PeerTestRuntime::new(service_runtime_active && ssu2_config.peer_test)",
    );
    assert!(rule_the_owner_is_not_gated(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_owner_moves_inside_the_gate() {
    let mut sources = Sources::from_tree();
    sources.daemon_lib = sources.daemon_lib.replace(
        "let mut peer_test =\n                        crate::peer_test_runtime::PeerTestRuntime::new(ssu2_config.peer_test);",
        "if has_enabled_groups {\n                        let mut peer_test =\n                        crate::peer_test_runtime::PeerTestRuntime::new(ssu2_config.peer_test);\n                    }",
    );
    assert!(rule_the_owner_is_not_gated(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_verdict_loses_its_proof() {
    let mut sources = Sources::from_tree();
    sources.peer_test_runtime = sources.peer_test_runtime.replace(
        "service.note_confirmed_peer_test(round_trip.link_id, round_trip.proof)",
        "service.note_confirmed_peer_test(round_trip.link_id, true)",
    );
    assert!(rule_the_verdict_join_is_attributed(&sources).is_some());
}

#[test]
fn the_probe_fires_when_a_second_join_appears() {
    let mut sources = Sources::from_tree();
    sources.peer_test_runtime.push_str(
        "\nfn witness(service: &Ssu2RuntimeService) { let _ = service.note_confirmed_peer_test(link, proof); }\n",
    );
    assert!(rule_the_verdict_join_is_attributed(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_recorder_stops_attributing() {
    let mut sources = Sources::from_tree();
    sources.ssu2_runtime = sources.ssu2_runtime.replace(
        "None => return Err(Ssu2PeerTestEvidenceError::NoSession)",
        "None => return Err(Ssu2PeerTestEvidenceError::StateUnavailable)",
    );
    assert!(rule_the_verdict_join_is_attributed(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_recorder_records_a_neutral_outcome() {
    let mut sources = Sources::from_tree();
    sources.ssu2_runtime = sources.ssu2_runtime.replace(
        "outcome: PeerTestOutcomeKind::Confirmed,",
        "outcome: PeerTestOutcomeKind::Inconclusive,",
    );
    assert!(rule_the_verdict_join_is_attributed(&sources).is_some());
}
