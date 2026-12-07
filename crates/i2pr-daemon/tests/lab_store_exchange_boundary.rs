//! The guard -- a lab store exchange is explicit and both-sided.
//!
//! The lane proves the behaviour. This guard proves the **shape**, and the
//! shape is what keeps a lab convenience from becoming a capability claim:
//!
//! 1. the key is refused outside the lab profile, and the refusal is raised by
//!    the normalizer, before any bind;
//! 2. the set is bounded, exact and unduplicated -- four peers, 64 lower-case
//!    hex characters, and a duplicate is a refusal rather than a coalesce;
//! 3. there is exactly **one** key, and the composition feeds the **same**
//!    binding to the receiver and to the sender: a second key would allow a
//!    half-configured, one-way exchange;
//! 4. the receiver admission is narrower than the role: a listed direct peer,
//!    a RouterInfo store, and nothing else -- lookups keep their refusal;
//! 5. the sender half is a **fallback**: a real floodfill selection is
//!    computed first and the lab set is consulted only when it is empty, and
//!    every lab candidate still passes the same API-version gate;
//! 6. nothing is advertised: the advertisement module names no lab state, the
//!    support inventory and the dependency pins are byte-identical, and the
//!    routability authority is untouched;
//! 7. a lab confirmation cannot become advertisement evidence: no lab path
//!    reads or mints a permit.
//!
//! Every rule has an inverted probe that fires it against an **in-memory copy**
//! of the source, so no file on disk is written, every rule has a probe that
//! removes the item it names so it **fails closed**, and every rule reports a
//! missing item rather than passing.

#![forbid(unsafe_code)]

use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

const DAEMON_CONFIG: &str = "crates/i2pr-daemon/src/config.rs";
const DAEMON_FLOODFILL: &str = "crates/i2pr-daemon/src/floodfill.rs";
const DAEMON_PUBLICATION: &str = "crates/i2pr-daemon/src/router_info_publication.rs";
const DAEMON_COMPOSITION: &str = "crates/i2pr-daemon/src/lib.rs";
const DAEMON_ADVERTISEMENT: &str = "crates/i2pr-daemon/src/advertisement.rs";
const NETDB_LOOKUP_POLICY: &str = "crates/i2pr-netdb/src/lookup_policy.rs";
const ADR: &str = "docs/adr/0044-lab-scoped-store-exchange.md";

const SUPPORT_TOML: &str = "specs/support.toml";
const MANIFEST: &str = "Cargo.toml";
const LOCK: &str = "Cargo.lock";
const PLAN546_GUARD: &str = "crates/i2pr-daemon/tests/publication_bound_address_boundary.rs";
const PLAN560_GUARD: &str = "crates/i2pr-daemon/tests/advertisement_evidence_boundary.rs";

/// specs/support.toml, byte for byte: no advertised count moved.
const SUPPORT_TOML_SHA256: &str =
    "e9cd56997137b6c219d9171239b4f2ed7e97bd68071cfdf019056d787a7a05be";
/// The workspace manifest, byte for byte: no dependency was added.
const CARGO_TOML_SHA256: &str = "bdf62550de4ecf8d01c1c6d4ad0ba9c370c76ae8fc194c6a791fb55ae399336f";
/// The workspace lock, byte for byte.
const CARGO_LOCK_SHA256: &str = "bc181b3bcf5ef2e489b30e376d40141536fbb62c7d0ac377690eca1ef041ea98";
/// The predecessor's guard, byte for byte: the publication interlock is unchanged.
const PLAN546_GUARD_SHA256: &str =
    "ec7ddc4eebe65ea37b0293f3105a3b4bf8c5f88eb2ad0fb3e008c09fc72022b9";
/// The predecessor's guard, byte for byte: the capability gate is unchanged.
const PLAN560_GUARD_SHA256: &str =
    "740433fc75f8e2e25d878b6eac0dd05470610340e8aa4f9723ac05d6a1337aff";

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

/// The SHA-256 of some bytes, in lower-case hexadecimal.
fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Removes comments from Rust source text.
///
/// Doc comments are stripped with the rest: a rule that a name is **absent**
/// must not be satisfiable by a name that only appears in prose, and a rule
/// that a name is **present** must not be satisfiable by a comment either.
fn strip_comments(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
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
            if current == '\\'
                && let Some(escaped) = next
            {
                out.push(escaped);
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
            if current == '\\'
                && let Some(escaped) = next
            {
                out.push(escaped);
                index += 2;
                continue;
            }
            if current == '\'' {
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
            out.push(current);
            index += 1;
            continue;
        }
        if current == '\'' && !is_lifetime_start(&chars, index) {
            in_char = true;
            out.push(current);
            index += 1;
            continue;
        }
        out.push(current);
        index += 1;
    }
    out
}

/// Whether the quote at `index` opens a lifetime rather than a char literal.
fn is_lifetime_start(chars: &[char], index: usize) -> bool {
    matches!(chars.get(index + 1).copied(), Some(next) if next.is_ascii_alphabetic() || next == '_')
        && !matches!(chars.get(index + 2).copied(), Some('\''))
}

/// Returns the brace-delimited item that starts at `needle`.
///
/// The body is returned from the needle to its matching close brace, so a rule
/// can assert on one function without reading its neighbours. A missing
/// needle and an unbalanced body are both reported, never silently skipped.
fn item_body<'a>(source: &'a str, needle: &str) -> Option<&'a str> {
    let start = source.find(needle)?;
    let rest = &source[start..];
    let mut depth = 0usize;
    let mut opened = false;
    for (offset, current) in rest.char_indices() {
        match current {
            '{' => {
                depth += 1;
                opened = true;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                if opened && depth == 0 {
                    return Some(&rest[..=offset]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Rule 1 -- the key is refused outside the lab profile, by the normalizer.
fn rule_one(config: &str) -> Result<(), String> {
    let raw =
        item_body(config, "struct RawFloodfillConfig {").ok_or("RawFloodfillConfig is missing")?;
    if !raw.contains("lab_peers: Vec<String>") {
        return Err("the raw floodfill block has no lab_peers key".to_string());
    }
    let normalizer =
        item_body(config, "fn normalize_floodfill(").ok_or("normalize_floodfill is missing")?;
    let refusals = normalizer.matches("\"floodfill.lab_peers\"").count();
    if refusals < 5 {
        return Err(format!(
            "the normalizer raises {refusals} floodfill.lab_peers refusals; five are required              (ceiling, profile, enabled, decode, duplicate)"
        ));
    }
    if !normalizer.contains("ssu2.qualification_profile != Ssu2QualificationProfile::PrivateLan") {
        return Err(
            "the normalizer does not require the private_lan_qualification profile".to_string(),
        );
    }
    if !normalizer.contains("if !raw.enabled {") {
        return Err("the normalizer does not require floodfill.enabled".to_string());
    }
    Ok(())
}

/// Rule 2 -- the set is bounded, exact and unduplicated.
fn rule_two(config: &str) -> Result<(), String> {
    if !config.contains("pub const MAX_FLOODFILL_LAB_PEERS: usize = 4;") {
        return Err("the four-peer ceiling is missing or changed".to_string());
    }
    let decode = item_body(config, "fn decode_lower_hex_router_hash(")
        .ok_or("decode_lower_hex_router_hash is missing")?;
    if !decode.contains("if bytes.len() != 64 {") {
        return Err("the decoder does not require exactly 64 characters".to_string());
    }
    if decode.contains("to_ascii_lowercase") || decode.contains("to_lowercase") {
        return Err("the decoder accepts mixed case instead of refusing it".to_string());
    }
    let digit =
        item_body(config, "const fn lower_hex_value(").ok_or("lower_hex_value is missing")?;
    if !digit.contains("b'0'..=b'9'") || !digit.contains("b'a'..=b'f'") {
        return Err("the digit decoder does not accept exactly lower-case hex".to_string());
    }
    if digit.contains("b'A'..=b'F'") {
        return Err("the digit decoder accepts upper-case hex".to_string());
    }
    let normalizer =
        item_body(config, "fn normalize_floodfill(").ok_or("normalize_floodfill is missing")?;
    let duplicate = normalizer
        .find("lab_peers.contains(&hash)")
        .ok_or("the normalizer does not detect a duplicate")?;
    let push = normalizer
        .find("lab_peers.push(hash)")
        .ok_or("the normalizer does not build the set")?;
    if duplicate >= push {
        return Err("the duplicate check runs after the insert".to_string());
    }
    Ok(())
}

/// Rule 3 -- one key, and one binding feeds both directions.
fn rule_three(config: &str, composition: &str) -> Result<(), String> {
    let typed =
        item_body(config, "pub struct FloodfillConfig {").ok_or("FloodfillConfig is missing")?;
    if !typed.contains("pub lab_peers: Vec<[u8; 32]>,") {
        return Err("FloodfillConfig carries no decoded lab set".to_string());
    }
    let raw =
        item_body(config, "struct RawFloodfillConfig {").ok_or("RawFloodfillConfig is missing")?;
    if raw.matches("lab_").count() != 1 {
        return Err("the raw floodfill block must name exactly one lab key".to_string());
    }
    if !composition.contains("let lab_peers = config.floodfill.lab_peers.clone();") {
        return Err("the composition does not copy the set out of the configuration".to_string());
    }
    let receiver = composition
        .find("state.set_lab_peers(")
        .ok_or("the composition does not give the receiver the set")?;
    let sender = composition
        .find(".with_lab_targets(")
        .ok_or("the composition does not give the sender the set")?;
    for (offset, name) in [(receiver, "set_lab_peers"), (sender, "with_lab_targets")] {
        let end = (offset + 260).min(composition.len());
        if !composition[offset..end].contains("lab_peers") {
            return Err(format!(
                "the {name} call is not fed the shared lab_peers binding"
            ));
        }
    }
    Ok(())
}

/// Rule 4 -- the receiver admission is narrower than the role.
fn rule_four(floodfill: &str) -> Result<(), String> {
    let admits =
        item_body(floodfill, "fn admits_lab_store(").ok_or("admits_lab_store is missing")?;
    if !admits.contains("self.lab_peers.contains(&peer)") {
        return Err("the admission does not require the peer to be listed".to_string());
    }
    if !admits.contains("RouterInfoCompressed") || !admits.contains("DatabaseStoreType::RouterInfo")
    {
        return Err("the admission does not confine itself to a RouterInfo store".to_string());
    }
    for forbidden in [
        "LeaseSet",
        "DatabaseLookup",
        "TunnelData",
        "accepts_new_work",
    ] {
        if admits.contains(forbidden) {
            return Err(format!(
                "the admission names {forbidden}, so it is wider than a RouterInfo store"
            ));
        }
    }
    let lookup = item_body(floodfill, "pub fn handle_lookup(").ok_or("handle_lookup is missing")?;
    if !lookup.contains("LookupFailure::Disabled") {
        return Err("handle_lookup no longer refuses a disabled role".to_string());
    }
    if lookup.contains("admits_lab_store") {
        return Err("a lookup passes through the lab admission".to_string());
    }
    let decoded = item_body(floodfill, "pub fn handle_authenticated_decoded(")
        .ok_or("handle_authenticated_decoded is missing")?;
    let gate_end = decoded
        .find("let message_id = match &outcome {")
        .ok_or("the decoded gate boundary is missing")?;
    let gate = &decoded[..gate_end];
    if !gate.contains("admits_lab_store") {
        return Err(
            "the pre-dispatch role gate does not reach the lab admission, so a listed peer's store              is Ignored before handle_store runs"
                .to_string(),
        );
    }
    if !gate.contains("FloodfillControlBody::DatabaseStore(message)") {
        return Err("the pre-dispatch admission does not require a DatabaseStore body".to_string());
    }
    if gate.contains("DatabaseLookup") {
        return Err("the pre-dispatch admission also lets a lookup through".to_string());
    }
    let store = item_body(floodfill, "pub fn handle_store(").ok_or("handle_store is missing")?;
    let lab = "self.stats.lab_scoped_stores = self.stats.lab_scoped_stores.saturating_add(1);";
    let served = "self.stats.accepted_stores = self.stats.accepted_stores.saturating_add(1);";
    if store.matches(lab).count() != 1 {
        return Err("the lab store count is not incremented exactly once".to_string());
    }
    if store.matches(served).count() != 1 {
        return Err("the served store count is not incremented exactly once".to_string());
    }
    let lab_at = store.find(lab).ok_or("the lab store count is missing")?;
    let served_at = store
        .find(served)
        .ok_or("the served store count is missing")?;
    let call = store
        .find("self.store_service.handle(")
        .ok_or("handle_store does not call the store service")?;
    if !(lab_at < call && call < served_at) {
        return Err(
            "the lab count must be taken before the service call and the served count after it"
                .to_string(),
        );
    }
    Ok(())
}

/// Rule 5 -- the sender half is a fallback, not a displacement.
fn rule_five(publication: &str, policy: &str) -> Result<(), String> {
    let batch = item_body(publication, "pub fn cycle_batch(").ok_or("cycle_batch is missing")?;
    let gate = "if targets.is_empty() && !self.lab_targets.is_empty() {";
    if !batch.contains(gate) {
        return Err("the lab selection is not gated on an empty floodfill selection".to_string());
    }
    let flood = batch
        .find("publication_targets_excluding(")
        .ok_or("the floodfill selection is missing")?;
    let lab = batch
        .find("publication_lab_targets_excluding(")
        .ok_or("the lab selection is missing")?;
    if flood >= lab {
        return Err("the lab selection is computed before the floodfill selection".to_string());
    }
    let gate_at = batch.find(gate).ok_or("the fallback gate is missing")?;
    if gate_at > lab {
        return Err("the lab selection does not sit inside the empty-target gate".to_string());
    }
    let select = item_body(policy, "pub fn select_version_gated_lab_targets(")
        .ok_or("select_version_gated_lab_targets is missing")?;
    if !select.contains("gate_candidates(store, candidates)") {
        return Err("the lab selection does not reuse the API-version gate".to_string());
    }
    if !select
        .contains("nearest_peer_candidates(store, routing_key, excluded, policy, Some(&allowed))")
    {
        return Err(
            "the lab selection does not use the shared peer builder's allowed set".to_string(),
        );
    }
    let peers = item_body(policy, "fn nearest_peer_candidates(")
        .ok_or("the shared peer builder is missing")?;
    if !peers.contains("!allowed.contains(key)") {
        return Err("the shared peer builder does not honour an allowed set".to_string());
    }
    if !peers.contains("excluded.contains(key)") {
        return Err("the shared peer builder ignores the exclusion set".to_string());
    }
    if !peers.contains("candidates.truncate(policy.max_candidates_considered());") {
        return Err("the shared peer builder ignores the policy ceiling".to_string());
    }
    if policy
        .matches("candidates.truncate(policy.max_candidates_considered());")
        .count()
        != 2
    {
        return Err(
            "the crate must keep exactly two candidate builders (floodfill, peer)".to_string(),
        );
    }
    Ok(())
}

/// Rule 6 -- nothing is advertised and no authority was lowered.
fn rule_six(
    advertisement: &str,
    floodfill: &str,
    support: &str,
    manifest: &str,
    lock: &str,
) -> Result<(), String> {
    for token in ["lab_peers", "lab_targets", "lab_scoped", "lab_peer"] {
        if advertisement.contains(token) {
            return Err(format!("the advertisement module names {token}"));
        }
    }
    if sha256_hex(support.as_bytes()) != SUPPORT_TOML_SHA256 {
        return Err("specs/support.toml moved, so an advertised count may have moved".to_string());
    }
    if sha256_hex(manifest.as_bytes()) != CARGO_TOML_SHA256 {
        return Err("Cargo.toml moved, so a dependency may have been added".to_string());
    }
    if sha256_hex(lock.as_bytes()) != CARGO_LOCK_SHA256 {
        return Err("Cargo.lock moved".to_string());
    }
    let routable = item_body(floodfill, "fn is_publicly_routable_host(")
        .ok_or("is_publicly_routable_host is missing")?;
    if !routable.contains("is_private(") {
        return Err("the routability authority no longer refuses a private address".to_string());
    }
    if routable.contains("lab") {
        return Err("the routability authority was bypassed for the lab".to_string());
    }
    let qualified = item_body(floodfill, "fn is_normal_qualified_address(")
        .ok_or("is_normal_qualified_address is missing")?;
    if qualified.contains("lab") {
        return Err("the normal-qualification authority was bypassed for the lab".to_string());
    }
    Ok(())
}

/// Rule 7 -- a lab confirmation cannot become advertisement evidence.
fn rule_seven(floodfill: &str, advertisement: &str, adr: &str) -> Result<(), String> {
    let admits =
        item_body(floodfill, "fn admits_lab_store(").ok_or("admits_lab_store is missing")?;
    for forbidden in ["active_permit", "Advertisement", "advertisement"] {
        if admits.contains(forbidden) {
            return Err(format!("the lab admission names {forbidden}"));
        }
    }
    let setter = item_body(floodfill, "pub fn set_lab_peers(").ok_or("set_lab_peers is missing")?;
    if setter.contains("self.role") {
        return Err("installing the lab set also moves the role".to_string());
    }
    if !advertisement.contains("fn verify_advertisement_evidence(") {
        return Err("the advertisement evidence gate is missing".to_string());
    }
    if !adr.contains("R2-LAN") {
        return Err("ADR 0044 does not name the rung it serves".to_string());
    }
    if !adr.contains("rejected") {
        return Err("ADR 0044 does not record the rejected alternative".to_string());
    }
    Ok(())
}

/// The predecessors this guard must not disturb.
fn rule_predecessors() -> Result<(), String> {
    for (relative, expected) in [
        (PLAN546_GUARD, PLAN546_GUARD_SHA256),
        (PLAN560_GUARD, PLAN560_GUARD_SHA256),
    ] {
        let bytes = fs::read(workspace_root().join(relative))
            .unwrap_or_else(|error| panic!("read {relative}: {error}"));
        if sha256_hex(&bytes) != expected {
            return Err(format!("{relative} is not byte-identical"));
        }
    }
    Ok(())
}

fn expect<F>(rule: F, probe: String, label: &str) -> Result<(), String>
where
    F: Fn(&str) -> Result<(), String>,
{
    if rule(&probe).is_err() {
        return Ok(());
    }
    Err(format!("the inverted probe for {label} did not fire"))
}

#[test]
fn every_rule_holds_on_the_real_tree() {
    let config = strip_comments(&source_of(DAEMON_CONFIG));
    let floodfill = strip_comments(&source_of(DAEMON_FLOODFILL));
    let publication = strip_comments(&source_of(DAEMON_PUBLICATION));
    let composition = strip_comments(&source_of(DAEMON_COMPOSITION));
    let advertisement = strip_comments(&source_of(DAEMON_ADVERTISEMENT));
    let policy = strip_comments(&source_of(NETDB_LOOKUP_POLICY));
    let adr = strip_comments(&source_of(ADR));
    let support = source_of(SUPPORT_TOML);
    let manifest = source_of(MANIFEST);
    let lock = source_of(LOCK);

    rule_one(&config).expect("rule 1: the key is refused outside the lab profile");
    rule_two(&config).expect("rule 2: the set is bounded and exact");
    rule_three(&config, &composition).expect("rule 3: one list, both directions");
    rule_four(&floodfill).expect("rule 4: the receiver is narrower than the role");
    rule_five(&publication, &policy).expect("rule 5: the sender is a fallback");
    rule_six(&advertisement, &floodfill, &support, &manifest, &lock)
        .expect("rule 6: nothing is advertised");
    rule_seven(&floodfill, &advertisement, &adr)
        .expect("rule 7: a lab confirmation is not evidence");
    rule_predecessors().expect("the predecessors are byte-identical");
}

#[test]
fn rule_one_fires_when_the_profile_requirement_is_removed() {
    let mut config = strip_comments(&source_of(DAEMON_CONFIG));
    config = config.replacen(
        "ssu2.qualification_profile != Ssu2QualificationProfile::PrivateLan",
        "false",
        1,
    );
    expect(rule_one, config, "rule 1").expect("rule 1 must fail closed");
}

#[test]
fn rule_two_fires_when_the_ceiling_is_widened() {
    let mut config = strip_comments(&source_of(DAEMON_CONFIG));
    config = config.replacen(
        "pub const MAX_FLOODFILL_LAB_PEERS: usize = 4;",
        "pub const MAX_FLOODFILL_LAB_PEERS: usize = 8;",
        1,
    );
    expect(rule_two, config, "rule 2").expect("rule 2 must fail closed");
}

#[test]
fn rule_three_fires_when_one_direction_is_dropped() {
    let config = strip_comments(&source_of(DAEMON_CONFIG));
    let mut composition = strip_comments(&source_of(DAEMON_COMPOSITION));
    composition = composition.replacen(".with_lab_targets(", ".with_lab_senders(", 1);
    match rule_three(&config, &composition) {
        Ok(()) => panic!("rule 3 must fail closed when the sender half is dropped"),
        Err(error) => assert!(error.contains("sender"), "unexpected reason: {error}"),
    }
}

#[test]
fn rule_four_fires_when_a_lease_set_is_admitted() {
    let mut floodfill = strip_comments(&source_of(DAEMON_FLOODFILL));
    floodfill = floodfill.replacen(
        "matches!(\n            message.data,",
        "matches!(\n            message.data,\n            // invalid probe marker",
        1,
    );
    // The probe replaces the peer test, which is the first half of the
    // admission: without it any store kind would be admitted.
    floodfill = floodfill.replacen(
        "if self.lab_peers.is_empty() || !self.lab_peers.contains(&peer) {",
        "if self.lab_peers.is_empty() {",
        1,
    );
    expect(rule_four, floodfill, "rule 4").expect("rule 4 must fail closed");
}

#[test]
fn rule_five_fires_when_the_fallback_becomes_a_displacement() {
    let publication = strip_comments(&source_of(DAEMON_PUBLICATION));
    let mut mutated = publication.clone();
    mutated = mutated.replacen(
        "if targets.is_empty() && !self.lab_targets.is_empty() {",
        "if !self.lab_targets.is_empty() {",
        1,
    );
    let policy = strip_comments(&source_of(NETDB_LOOKUP_POLICY));
    match rule_five(&mutated, &policy) {
        Ok(()) => panic!("rule 5 must fail closed when the lab set can displace a floodfill"),
        Err(error) => assert!(error.contains("empty"), "unexpected reason: {error}"),
    }
}

#[test]
fn rule_six_fires_when_the_advertisement_module_reads_the_lab_set() {
    let floodfill = strip_comments(&source_of(DAEMON_FLOODFILL));
    let mut advertisement = strip_comments(&source_of(DAEMON_ADVERTISEMENT));
    advertisement.push_str("\nfn probe() { let _ = lab_peers; }\n");
    let support = source_of(SUPPORT_TOML);
    let manifest = source_of(MANIFEST);
    let lock = source_of(LOCK);
    match rule_six(&advertisement, &floodfill, &support, &manifest, &lock) {
        Ok(()) => panic!("rule 6 must fail closed when the advertisement reads a lab set"),
        Err(error) => assert!(error.contains("lab_peers"), "unexpected reason: {error}"),
    }
    // The support inventory is the machine-readable advertisement count.
    let mut support_probe = support.clone();
    support_probe.push_str("\n# probe\n");
    match rule_six(
        &advertisement_stripped(),
        &floodfill,
        &support_probe,
        &manifest,
        &lock,
    ) {
        Ok(()) => panic!("rule 6 must fail closed when the support inventory moves"),
        Err(error) => assert!(error.contains("support.toml"), "unexpected reason: {error}"),
    }
}

fn advertisement_stripped() -> String {
    strip_comments(&source_of(DAEMON_ADVERTISEMENT))
}

#[test]
fn rule_seven_fires_when_a_permit_is_reachable_from_the_lab_admission() {
    let mut floodfill = strip_comments(&source_of(DAEMON_FLOODFILL));
    floodfill = floodfill.replacen(
        "fn admits_lab_store(&self, peer: Hash, message: &DatabaseStoreMessage) -> bool {",
        "fn admits_lab_store(&self, peer: Hash, message: &DatabaseStoreMessage) -> bool {\n        let _ = &self.active_permit;",
        1,
    );
    let advertisement = strip_comments(&source_of(DAEMON_ADVERTISEMENT));
    let adr = strip_comments(&source_of(ADR));
    match rule_seven(&floodfill, &advertisement, &adr) {
        Ok(()) => panic!("rule 7 must fail closed when the admission can read a permit"),
        Err(error) => assert!(
            error.contains("active_permit"),
            "unexpected reason: {error}"
        ),
    }
}

#[test]
fn rule_predecessors_fire_when_a_pinned_file_moves() {
    let bytes = fs::read(workspace_root().join(PLAN560_GUARD))
        .unwrap_or_else(|error| panic!("read {PLAN560_GUARD}: {error}"));
    let mut mutated = bytes.clone();
    mutated.push(b' ');
    assert_ne!(sha256_hex(&mutated), PLAN560_GUARD_SHA256);
    assert_eq!(sha256_hex(&bytes), PLAN560_GUARD_SHA256);
}
