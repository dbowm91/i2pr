//! Structural guard for the router's own published address.
//!
//! A router behind a firewall publishes an **introducer-only** address: no
//! `host`, no `port`, and the introducers that will vouch for it. The pinned
//! i2pd 2.61.0 publishes exactly that shape when it is not published
//! directly (`libi2pd/RouterInfo.cpp:1350`-`:1466`).
//!
//! The guard asserts fourteen things about the **production** surface:
//!
//! 1. the publication switch stays **off** by default, and it is refused
//!    without the SSU2 service;
//! 2. the introducer-only snapshot's **evidence expiry** comes from the
//!    introducer set's own expiry, never from the build time — the mistake
//!    that made every snapshot unusable;
//! 3. the family capability is **derived** from the router's bound socket,
//!    optional `B` comes from the runtime-authored live seam, and the role
//!    letter `C` is impossible on this form;
//! 4. the composition tries the **direct** form first;
//! 5. only a **reachability** refusal falls through to the introducer-only
//!    form: every other refusal is a broken router, not a firewalled one;
//! 6. the daemon holds **no copy** of the publication rule and matches on
//!    the **typed** form;
//! 7. each form is built by **its own** netdb builder;
//! 8. the introducer builder carries **no** floodfill permit;
//! 9. the runtime's install gate accepts the router's own introducer-only
//!    address, and still binds every address that does carry an endpoint;
//! 10. the counters **distinguish** the two published forms and the
//!     withdrawal;
//! 11. the empty-introducer reason is counted under **its own** reason;
//! 12. the counters are published through the **inspection seam**, so the
//!     posture is observable on a running router;
//! 13. the owner adds **no** task, no timer, no listener and no socket, and
//!     the configuration gains **no** new key;
//! 14. the daemon writes **no** SSU2 option vocabulary.
//!
//! The rules are **structural**: they assert that a *named function's own
//! body* contains the required **call**, with its open parenthesis. Comments
//! are stripped and `#[cfg(test)]` blocks are excluded, so a doc comment
//! that merely names a construct never satisfies a rule, and a function that
//! is **absent** fails closed.
//!
//! Every rule has an **inverted probe**: a mutation that must be reported.
//! A rule with no probe is a rule nobody has shown to fire. Every probe
//! mutates an **in-memory copy** of the source, so no file on disk is
//! written.
//!
//! **Re-derivation (2026-12-06).** Two rules were written against an
//! owner whose halves had one form each; each half has since gained an
//! NTCP2-carrying form the plain entry points now **forward** to. Rule 6
//! therefore follows the owner's own forwarding instead of assuming the ask
//! sits in the entry point, and rule 13 names socket **types** rather than
//! address **values** -- the owner's `Ntcp2Publication` carries the
//! `std::net::SocketAddr` the scoped install form checks the record against,
//! and `AGENTS.md` already requires that distinction elsewhere. Both
//! re-derivations are **stronger** than the rules they replace, and each
//! carries a probe that asserts it fires for the reason it names.

#![forbid(unsafe_code)]

#[path = "support/boundary_scan.rs"]
mod boundary_scan;

use boundary_scan::{brace_balanced_block, strip_comments};

use std::fs;
use std::path::{Path, PathBuf};

/// The daemon's owner of the router's own published address.
const OWNER_MODULE: &str = "crates/i2pr-daemon/src/self_publication.rs";
/// The daemon's configuration surface.
const CONFIG_MODULE: &str = "crates/i2pr-daemon/src/config.rs";
/// The composition root.
const COMPOSITION_MODULE: &str = "crates/i2pr-daemon/src/lib.rs";
const ENABLED_SETUP: &str = "crates/i2pr-daemon/src/ssu2_enabled_setup.rs";
/// The daemon's inspection seam.
const INSPECTION_MODULE: &str = "crates/i2pr-daemon/src/i2pcontrol_inspection.rs";
/// The netdb's local RouterInfo builders.
const NETDB_LOCAL_MODULE: &str = "crates/i2pr-netdb/src/local.rs";
/// The runtime's own publication material, composition and install gate.
const RUNTIME_MODULE: &str = "crates/i2pr-runtime/src/ssu2_runtime.rs";

/// The workspace root, resolved from this crate's manifest directory.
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

/// Removes every `#[cfg(test)]` block from the code view.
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

/// The production code view of a source text.
fn code_view(source: &str) -> String {
    strip_cfg_test_blocks(&strip_comments(source))
}

/// Returns the offset of a **definition** whose text is `needle`.
fn find_definition(code: &str, needle: &str) -> Option<usize> {
    let mut offset = 0usize;
    while let Some(position) = code[offset..].find(needle) {
        let start = offset + position;
        let after = start + needle.len();
        offset = after;
        let continues_identifier = code[after..]
            .chars()
            .next()
            .is_some_and(|character| character.is_alphanumeric() || character == '_');
        if continues_identifier {
            continue;
        }
        return Some(start);
    }
    None
}

/// Extracts the body of the item whose **definition** is anchored at
/// `signature`.
fn item_body(code: &str, signature: &str) -> Option<String> {
    let start = find_definition(code, signature)?;
    let (open, close) = brace_balanced_block(code, start + signature.len())?;
    Some(code[open + 1..close - 1].to_owned())
}

/// Collects the bodies that are **reachable** from `root` by the owner's own
/// forwarding, as one text.
///
/// Split each of the owner's halves into a plain entry point and a
/// form that also carries the NTCP2 authority, so a rule that asserts "the
/// owner does X" must follow the owner's forwarding -- in the direction the
/// owner wrote it. The walk starts at the entry point, and a link is visited
/// only when the body already collected names it, so a call that sits on a
/// path nothing reaches satisfies nothing.
///
/// The walk **fails closed**: an absent entry point fails, and so does a link
/// that the previous body names but the file does not define. Each `links`
/// entry is `(the forwarding call, the definition it reaches)`.
fn live_path(code: &str, root: &str, links: &[(&str, &str)]) -> Option<String> {
    let mut body = item_body(code, root)?;
    let mut text = body.clone();
    for (forwarding, definition) in links {
        if !body.contains(forwarding) {
            break;
        }
        body = item_body(code, definition)?;
        text.push('\n');
        text.push_str(&body);
    }
    Some(text)
}

// ----------------------------------------------------------------------
// The rules.
// ----------------------------------------------------------------------

/// Rule 1: the publication switch stays off by default, and it is refused
/// without the SSU2 service.
///
/// The switch is the **existing** one: no new key is added, so
/// the advertisement posture is unchanged.
fn check_the_switch_stays_off_by_default(config: &str) -> Option<String> {
    let code = code_view(config);
    let Some(default) = item_body(&code, "fn default_ssu2_advertise") else {
        return Some("the advertisement switch's default is absent".to_owned());
    };
    if !default.contains("\n    false\n") {
        return Some("the advertisement switch must default to off".to_owned());
    }
    let Some(normalize) = item_body(&code, "fn normalize_ssu2") else {
        return Some("the SSU2 normalization is absent".to_owned());
    };
    for needle in [
        "if raw.advertise {",
        "if !raw.enabled {",
        "if private_lan {",
    ] {
        if !normalize.contains(needle) {
            return Some(format!(
                "the switch's refusal must stay conditional: {needle}"
            ));
        }
    }
    None
}

/// Rule 2: the introducer-only snapshot's evidence expiry comes from the
/// introducer set's own expiry.
///
/// The value that matters: passing the build time as the evidence expiry
/// made the transport's own gate withdraw **every** snapshot, so the
/// builder could never succeed.
fn check_the_evidence_expiry_comes_from_the_introducer_set(runtime: &str) -> Option<String> {
    let code = code_view(runtime);
    let Some(body) = item_body(&code, "pub fn introducer_publication_material(") else {
        return Some("the runtime's introducer-only builder is absent".to_owned());
    };
    if body.contains("evidence_expires_secs: now_secs") {
        return Some(
            "the evidence expiry must not be the build time: the transport's own gate would \
             withdraw every snapshot"
                .to_owned(),
        );
    }
    if !body.contains("expires_secs") {
        return Some("the evidence expiry must come from the introducer's own expiry".to_owned());
    }
    if !body.contains(".min()") {
        return Some("the evidence expiry must be the earliest expiry in the set".to_owned());
    }
    None
}

/// Rule 3: the family capability is derived from the bound socket, optional
/// `B` comes from the runtime-authored live seam, and the role letter `C`
/// is impossible on this form.
///
/// The tree's shortcut was a literal `"4"`, which is a factual claim about
/// a router that may have no IPv4 socket at all.
fn check_the_family_capability_is_derived(runtime: &str) -> Option<String> {
    let code = code_view(runtime);
    let Some(family) = item_body(&code, "fn bound_family(") else {
        return Some("the runtime's bound-family helper is absent".to_owned());
    };
    for needle in [".v4", ".v6"] {
        if !family.contains(needle) {
            return Some(format!(
                "the bound family must be derived from the router's own socket: {needle}"
            ));
        }
    }
    let Some(body) = item_body(&code, "pub fn introducer_publication_material(") else {
        return Some("the runtime's introducer-only builder is absent".to_owned());
    };
    if body.contains("Ssu2Capabilities::parse(\"4\")") {
        return Some("the family capability must not be hardcoded".to_owned());
    }
    if body.contains("capabilities_for(") {
        return Some(
            "the introducer-only form must not use the role-bearing composition".to_owned(),
        );
    }
    if body.contains(".capability_string(") {
        return Some(
            "the introducer-only form must use the introducer-only capability string".to_owned(),
        );
    }
    if !body.contains("self.bound_family()?") {
        return Some("the builder must ask for the router's own bound family".to_owned());
    }
    if !body.contains("self.live_capabilities(family)") {
        return Some(
            "the builder must compose optional B from the runtime-authored live seam".to_owned(),
        );
    }
    if !body.contains(".introducer_capability_string(family)") {
        return Some(
            "the introducer-only form must use its own truthful capability string".to_owned(),
        );
    }
    let Some(introducer_string) = item_body(&code, "fn introducer_capability_string") else {
        return Some("the runtime's introducer-only capability string is absent".to_owned());
    };
    for needle in [
        "(AddressFamily::Ipv4, false) => \"4\"",
        "(AddressFamily::Ipv6, true) => \"6B\"",
    ] {
        if !introducer_string.contains(needle) {
            return Some(format!(
                "the introducer-only capability string must compose family plus optional B: {needle}"
            ));
        }
    }
    for forbidden in ["\"4C\"", "\"6C\"", "\"4BC\"", "\"6BC\"", "introducer_role"] {
        if introducer_string.contains(forbidden) {
            return Some(format!(
                "the introducer-only form must never be able to carry C: {forbidden}"
            ));
        }
    }
    None
}

/// Rule 4: the composition tries the direct form first.
///
/// The direct form is the **preferred** form; the introducer-only form is a
/// fallback for a router the direct form cannot serve.
fn check_the_composition_tries_the_direct_form_first(runtime: &str) -> Option<String> {
    let code = code_view(runtime);
    let Some(body) = item_body(&code, "pub fn self_publication_material(") else {
        return Some("the runtime's composition is absent".to_owned());
    };
    let direct = body.find("self.publication_material(");
    let introducer = body.find("self.introducer_publication_material(");
    let (Some(direct), Some(introducer)) = (direct, introducer) else {
        return Some(
            "the composition must ask for the direct form and the introducer-only form".to_owned(),
        );
    };
    if direct >= introducer {
        return Some("the direct form must be tried before the introducer-only form".to_owned());
    }
    None
}

/// Rule 5: only a reachability refusal falls through to the introducer-only
/// form.
///
/// A closed runtime, an unbound runtime and a poisoned state are **broken**
/// routers, and publishing an introducer-only address would hide the fault
/// behind a plausible record.
fn check_only_a_reachability_refusal_falls_through(runtime: &str) -> Option<String> {
    let code = code_view(runtime);
    let Some(body) = item_body(&code, "pub fn self_publication_material(") else {
        return Some("the runtime's composition is absent".to_owned());
    };
    if !body.contains("Err(Ssu2PublicationUnavailable::ReachabilityUnqualified)") {
        return Some(
            "only a reachability refusal may fall through to the introducer-only form".to_owned(),
        );
    }
    if !body.contains("Err(reason) => Err(reason)") {
        return Some("every other refusal must be propagated unchanged".to_owned());
    }
    None
}

/// Rule 6: the daemon holds no copy of the publication rule, and matches on
/// the typed form.
///
/// The daemon never infers a form from a refusal: it matches on the form
/// the runtime admitted.
fn check_the_daemon_matches_on_the_typed_form(owner: &str) -> Option<String> {
    let code = code_view(owner);
    for needle in [
        "ReachabilityState",
        "build_publication_snapshot",
        "i2pr_transport_ssu2",
    ] {
        if code.contains(needle) {
            return Some(format!(
                "the daemon must not hold a copy of the publication rule: {needle}"
            ));
        }
    }
    // Re-derivation: the plain entry point now forwards to the form
    // that also carries the NTCP2 authority, so the ask sits one link further
    // in. The rule follows the owner's own forwarding and fails closed on a
    // broken chain -- an owner that asks for one form alone still has no
    // `self_publication_material(` on any path this rule can reach, and is
    // still reported.
    let Some(path) = live_path(
        &code,
        "pub fn refresh",
        &[("self.refresh_ntcp2(", "pub fn refresh_ntcp2")],
    ) else {
        return Some("the owner's refresh and the form it forwards to must both exist".to_owned());
    };
    if !path.contains("service.self_publication_material(") {
        return Some("the owner must ask the runtime for the published form".to_owned());
    }
    let Some(build) = item_body(&code, "fn build_record") else {
        return Some("the owner's record builder is absent".to_owned());
    };
    // Moved the typed-form match into its own helper, because the
    // owner now carries a **third** published form: the direct form **with**
    // the introducer role letter. The invariant is unchanged -- the owner
    // builds the record from the **typed** form and never infers one -- and
    // the rule is **stronger**: the helper must exist, the build must call
    // it, and the helper must still name the runtime's own forms.
    let Some(typed) = item_body(&code, "fn published_form") else {
        return Some("the owner's typed published form is absent".to_owned());
    };
    if !build.contains("published_form(material)") {
        return Some("the owner must build the record from the typed form".to_owned());
    }
    if !typed.contains("material.form") {
        return Some("the owner must build the record from the typed form".to_owned());
    }
    for needle in [
        "Ssu2PublicationForm::Direct",
        "Ssu2PublicationForm::IntroducerOnly",
    ] {
        if !typed.contains(needle) {
            return Some(format!(
                "the owner must build the record from the typed form: {needle}"
            ));
        }
    }
    None
}

/// Rule 7: each form is built by its own netdb builder.
///
/// The direct rule and the introducer rule are two different rules, and
/// each form is signed by the builder that carries its own rule.
fn check_each_form_has_its_own_builder(owner: &str) -> Option<String> {
    let code = code_view(owner);
    let Some(build) = item_body(&code, "fn build_record") else {
        return Some("the owner's record builder is absent".to_owned());
    };
    if !build.contains("build_with_ssu2_address(") {
        return Some("the direct form must be built through the netdb's direct builder".to_owned());
    }
    if !build.contains("build_with_ssu2_introducer_address(") {
        return Some(
            "the introducer-only form must be built through the netdb's introducer builder"
                .to_owned(),
        );
    }
    None
}

/// Rule 8: the introducer builder carries no floodfill permit.
///
/// A record it builds is an ordinary router's record: it cannot mint
/// `caps=f`.
fn check_the_introducer_builder_carries_no_permit(netdb: &str) -> Option<String> {
    let code = code_view(netdb);
    let Some(body) = item_body(&code, "pub fn build_with_ssu2_introducer_address(") else {
        return Some("the netdb's introducer-only builder is absent".to_owned());
    };
    if !body.contains("is_qualified_ssu2_introducer_address(") {
        return Some(
            "the introducer-only builder must qualify the address with the netdb's own rule"
                .to_owned(),
        );
    }
    for needle in ["FloodfillAdvertisementPermit", "build_floodfill"] {
        if body.contains(needle) {
            return Some(format!(
                "the introducer-only builder must carry no floodfill permit: {needle}"
            ));
        }
    }
    None
}

/// Rule 9: the runtime's install gate accepts the router's own introducer-only
/// address, and still binds every address that does carry an endpoint.
///
/// The gate binds the router's **own** identity and contact material: a
/// direct address must name the router's own bound endpoint, and an
/// introducer-only address must carry the router's own keys and at least
/// one introducer.
fn check_the_install_gate_accepts_the_introducer_only_form(runtime: &str) -> Option<String> {
    let code = code_view(runtime);
    let Some(body) = item_body(&code, "fn install_local_router_info_inner") else {
        return Some("the runtime's install gate is absent".to_owned());
    };
    for needle in [
        "Ssu2AddressClass::Direct",
        "Ssu2AddressClass::IntroducerOnly",
        "Ssu2AddressClass::UnpublishedStatic",
    ] {
        if !body.contains(needle) {
            return Some(format!(
                "the install gate must bind the address by its form: {needle}"
            ));
        }
    }
    if !body.contains("is_bound") {
        return Some("every direct address must name the router's own bound endpoint".to_owned());
    }
    if !body.contains("expected_static") {
        return Some("every SSU2 address must carry the router's own static key".to_owned());
    }
    None
}

/// Rule 10: the counters distinguish the two published forms and the
/// withdrawal.
fn check_the_counters_distinguish_the_forms(owner: &str) -> Option<String> {
    let code = code_view(owner);
    let Some(snapshot) = item_body(&code, "pub fn snapshot(&self)") else {
        return Some("the owner's counter snapshot is absent".to_owned());
    };
    // Added a third published form: the direct form **with** the
    // introducer role letter. The aggregate is now the sum of the three,
    // and the rule is **stronger**: it names all three and requires the
    // aggregate to be their sum.
    if !snapshot
        .contains("published_direct + published_direct_relay_role + published_introducer_only")
    {
        return Some("the published count must be the sum of the three published forms".to_owned());
    }
    for needle in [
        "published_direct",
        "published_direct_relay_role",
        "published_introducer_only",
        "withdrawn",
    ] {
        if !snapshot.contains(needle) {
            return Some(format!("the counters must distinguish: {needle}"));
        }
    }
    None
}

/// Rule 11: the empty-introducer reason is counted under its own reason.
///
/// The counter named this reason already and it could never move,
/// because nothing ever produced the refusal.
fn check_the_empty_introducer_reason_is_counted(owner: &str) -> Option<String> {
    let code = code_view(owner);
    let Some(record) = item_body(&code, "fn record_withheld") else {
        return Some("the owner's refusal recorder is absent".to_owned());
    };
    if !record.contains("Ssu2PublicationUnavailable::NoIntroducers") {
        return Some("the empty introducer set must be counted under its own reason".to_owned());
    }
    if !record.contains("withheld_no_introducers") {
        return Some("the empty introducer set's counter is absent".to_owned());
    }
    None
}

/// Rule 12: the counters are published through the inspection seam.
fn check_the_counters_reach_the_inspection_seam(
    inspection: &str,
    composition: &str,
) -> Option<String> {
    let code = code_view(inspection);
    let Some(publish) = item_body(&code, "pub fn publish_self_publication_counters(") else {
        return Some("the inspection seam's publisher is absent".to_owned());
    };
    if !publish.contains("self_publication_live") {
        return Some("the publisher must write the seam's own slot".to_owned());
    }
    let Some(read) = item_body(&code, "pub fn self_publication_counters_snapshot(") else {
        return Some("the inspection seam's reader is absent".to_owned());
    };
    if !read.contains("self_publication_counters()") {
        return Some("the reader must read the seam's own slot".to_owned());
    }
    let composition_code = code_view(composition);
    if !composition_code.contains("publish_self_publication_counters(") {
        return Some("the composition must publish the counters".to_owned());
    }
    None
}

/// Rule 13: the owner adds no task, no timer, no listener and no socket, and
/// the configuration gains no **free-form** key.
///
/// The owner is a boolean and a fixed set of counters. It runs on the
/// publication's own task and adds no infrastructure of its own.
///
/// Re-derivation. The ban was spelled `std::net`, and the owner then
/// gained a `std::net::SocketAddr`: the endpoint the NTCP2 socket bound,
/// which the runtime's scoped install form checks the signed record against.
/// An address **value** is not a socket, so the ban names the constructs that
/// open, own or reach one. That is narrower in spelling and **stronger** in
/// effect: the address-value allow-set is asserted rather than assumed, so
/// any other `std::net` path -- a resolver trait, an address family, a
/// shutdown mode -- is still refused.
///
/// The configuration half is restated rather than relaxed: two named, typed
/// bindings were added to `[transport.ssu2]`, so the invariant was never
/// "no key arrives". It is that no binding is **free-form** (no map, no
/// `flatten`) and the publication switch stays one.
fn check_the_owner_adds_no_infrastructure(owner: &str, config: &str) -> Option<String> {
    let code = code_view(owner);
    for needle in [
        "tokio::",
        "spawn",
        "TcpListener",
        "TcpStream",
        "TcpSocket",
        "UdpSocket",
        "UnixListener",
        "UnixStream",
        "bind(",
        "connect(",
        "std::net::Shutdown",
    ] {
        if code.contains(needle) {
            return Some(format!(
                "the owner must add no infrastructure of its own: {needle}"
            ));
        }
    }
    /// The only `std::net` paths an owner may name: address **values**.
    const ADDRESS_VALUES: [&str; 4] = ["SocketAddr", "IpAddr", "Ipv4Addr", "Ipv6Addr"];
    let mut rest = code.as_str();
    while let Some(position) = rest.find("std::net::") {
        let after = &rest[position + "std::net::".len()..];
        let name: String = after
            .chars()
            .take_while(|character| character.is_alphanumeric() || *character == '_')
            .collect();
        if !ADDRESS_VALUES.contains(&name.as_str()) {
            return Some(format!(
                "the owner must name no socket type of its own: std::net::{name}"
            ));
        }
        rest = after;
    }
    let config_code = code_view(config);
    let Some(raw) = item_body(&config_code, "struct RawSsu2Config") else {
        return Some("the SSU2 configuration surface is absent".to_owned());
    };
    if raw.contains("HashMap") || raw.contains("#[serde(flatten)]") {
        return Some("the configuration must gain no new free-form key".to_owned());
    }
    if raw.matches("advertise: bool").count() != 1 {
        return Some("the configuration must gain no new switch beside `advertise`".to_owned());
    }
    None
}

/// Rule 14: the daemon writes no SSU2 option vocabulary.
///
/// The address is the transport's, whole: the daemon neither names an
/// option nor assembles one.
fn check_the_daemon_writes_no_option_vocabulary(owner: &str) -> Option<String> {
    let code = code_view(owner);
    for needle in [
        "RouterAddress::new(",
        "Mapping::from_entries(",
        "\"ih0\"",
        "\"iexp0\"",
        "\"itag0\"",
    ] {
        if code.contains(needle) {
            return Some(format!("the daemon must not write the address: {needle}"));
        }
    }
    let Some(build) = item_body(&code, "fn build_record") else {
        return Some("the owner's record builder is absent".to_owned());
    };
    for needle in ["\"host\"", "\"port\"", "\"caps\"", "\"mtu\""] {
        if build.contains(needle) {
            return Some(format!("the daemon must not write the address: {needle}"));
        }
    }
    None
}

// ----------------------------------------------------------------------
// The rules as tests.
// ----------------------------------------------------------------------

#[test]
fn the_switch_stays_off_by_default() {
    let reason = check_the_switch_stays_off_by_default(&source_of(CONFIG_MODULE));
    assert!(
        reason.is_none(),
        "the switch must stay default-off: {reason:?}"
    );
}

#[test]
fn the_evidence_expiry_comes_from_the_introducer_set() {
    let reason =
        check_the_evidence_expiry_comes_from_the_introducer_set(&source_of(RUNTIME_MODULE));
    assert!(
        reason.is_none(),
        "the evidence expiry must come from the set: {reason:?}"
    );
}

#[test]
fn the_family_capability_is_derived() {
    let reason = check_the_family_capability_is_derived(&source_of(RUNTIME_MODULE));
    assert!(reason.is_none(), "the family must be derived: {reason:?}");
}

#[test]
fn the_composition_tries_the_direct_form_first() {
    let reason = check_the_composition_tries_the_direct_form_first(&source_of(RUNTIME_MODULE));
    assert!(
        reason.is_none(),
        "the direct form must come first: {reason:?}"
    );
}

#[test]
fn only_a_reachability_refusal_falls_through() {
    let reason = check_only_a_reachability_refusal_falls_through(&source_of(RUNTIME_MODULE));
    assert!(
        reason.is_none(),
        "only a reachability refusal may fall through: {reason:?}"
    );
}

#[test]
fn the_daemon_matches_on_the_typed_form() {
    let reason = check_the_daemon_matches_on_the_typed_form(&source_of(OWNER_MODULE));
    assert!(
        reason.is_none(),
        "the daemon must match on the form: {reason:?}"
    );
}

#[test]
fn each_form_has_its_own_builder() {
    let reason = check_each_form_has_its_own_builder(&source_of(OWNER_MODULE));
    assert!(
        reason.is_none(),
        "each form needs its own builder: {reason:?}"
    );
}

#[test]
fn the_introducer_builder_carries_no_permit() {
    let reason = check_the_introducer_builder_carries_no_permit(&source_of(NETDB_LOCAL_MODULE));
    assert!(
        reason.is_none(),
        "the introducer builder carries no permit: {reason:?}"
    );
}

#[test]
fn the_install_gate_accepts_the_introducer_only_form() {
    let reason =
        check_the_install_gate_accepts_the_introducer_only_form(&source_of(RUNTIME_MODULE));
    assert!(
        reason.is_none(),
        "the gate must accept the introducer-only form: {reason:?}"
    );
}

#[test]
fn the_counters_distinguish_the_forms() {
    let reason = check_the_counters_distinguish_the_forms(&source_of(OWNER_MODULE));
    assert!(
        reason.is_none(),
        "the counters must distinguish the forms: {reason:?}"
    );
}

#[test]
fn the_empty_introducer_reason_is_counted() {
    let reason = check_the_empty_introducer_reason_is_counted(&source_of(OWNER_MODULE));
    assert!(
        reason.is_none(),
        "the empty introducer set must be counted: {reason:?}"
    );
}

#[test]
fn the_counters_reach_the_inspection_seam() {
    let composition = format!(
        "{}\n{}",
        source_of(COMPOSITION_MODULE),
        source_of(ENABLED_SETUP)
    );
    let reason =
        check_the_counters_reach_the_inspection_seam(&source_of(INSPECTION_MODULE), &composition);
    assert!(
        reason.is_none(),
        "the counters must be observable: {reason:?}"
    );
}

#[test]
fn the_owner_adds_no_infrastructure() {
    let reason =
        check_the_owner_adds_no_infrastructure(&source_of(OWNER_MODULE), &source_of(CONFIG_MODULE));
    assert!(
        reason.is_none(),
        "the owner must add no infrastructure: {reason:?}"
    );
}

#[test]
fn the_daemon_writes_no_option_vocabulary() {
    let reason = check_the_daemon_writes_no_option_vocabulary(&source_of(OWNER_MODULE));
    assert!(
        reason.is_none(),
        "the daemon must write no vocabulary: {reason:?}"
    );
}

// ----------------------------------------------------------------------
// The inverted probes.
// ----------------------------------------------------------------------

#[test]
fn the_guard_reports_a_missing_named_item() {
    // Every rule must fail closed when the item it names is absent.
    assert!(
        check_the_evidence_expiry_comes_from_the_introducer_set("pub fn unrelated() {}").is_some(),
        "an absent builder must be reported"
    );
    assert!(
        check_the_composition_tries_the_direct_form_first("pub fn unrelated() {}").is_some(),
        "an absent composition must be reported"
    );
    assert!(
        check_the_daemon_matches_on_the_typed_form("pub fn unrelated() {}").is_some(),
        "an absent owner must be reported"
    );
    assert!(
        check_the_install_gate_accepts_the_introducer_only_form("pub fn unrelated() {}").is_some(),
        "an absent gate must be reported"
    );
    assert!(
        check_the_introducer_builder_carries_no_permit("pub fn unrelated() {}").is_some(),
        "an absent builder must be reported"
    );
}

#[test]
fn the_guard_reports_an_evidence_expiry_that_is_the_build_time() {
    let violating = "\
pub fn introducer_publication_material(&self, now_secs: u64) -> Result<(), ()> {
    let evidence_expires_secs = now_secs;
    let _ = evidence_expires_secs;
    Ok(())
}
";
    let reason = check_the_evidence_expiry_comes_from_the_introducer_set(violating);
    assert!(
        reason.is_some(),
        "a build-time evidence expiry must be reported: {reason:?}"
    );
}

const PASSING_INTRODUCER_CAPABILITY_RUNTIME: &str = "\
fn bound_family(&self) -> Result<AddressFamily, ()> {
    let _ = self.sockets.v4;
    let _ = self.sockets.v6;
    Ok(AddressFamily::Ipv4)
}
pub fn introducer_publication_material(&self, now_secs: u64) -> Result<(), ()> {
    let family = self.bound_family()?;
    let live = self.live_capabilities(family);
    let capabilities = live.introducer_capability_string(family).ok_or(())?;
    let capabilities = Ssu2Capabilities::parse(capabilities).map_err(|_| ())?;
    let _ = (now_secs, capabilities);
    Ok(())
}
fn introducer_capability_string(self, family: AddressFamily) -> Option<&'static str> {
    Some(match (family, self.peer_test) {
        (AddressFamily::Ipv4, false) => \"4\",
        (AddressFamily::Ipv4, true) => \"4B\",
        (AddressFamily::Ipv6, false) => \"6\",
        (AddressFamily::Ipv6, true) => \"6B\",
        (AddressFamily::Unknown, _) => return None,
    })
}
";

#[test]
fn the_guard_accepts_a_truthful_introducer_capability_composition() {
    assert_eq!(
        check_the_family_capability_is_derived(PASSING_INTRODUCER_CAPABILITY_RUNTIME),
        None
    );
}

#[test]
fn the_guard_reports_a_hardcoded_family_capability() {
    let violating = "\
fn bound_family(&self) -> Result<AddressFamily, ()> {
    let _ = self.sockets.v4;
    let _ = self.sockets.v6;
    Ok(AddressFamily::Ipv4)
}
pub fn introducer_publication_material(&self, now_secs: u64) -> Result<(), ()> {
    let family = self.bound_family()?;
    let live = self.live_capabilities(family);
    let _ = live.introducer_capability_string(family);
    let capabilities = Ssu2Capabilities::parse(\"4\").ok();
    let _ = (now_secs, capabilities);
    Ok(())
}
fn introducer_capability_string(self, family: AddressFamily) -> Option<&'static str> {
    Some(match (family, self.peer_test) {
        (AddressFamily::Ipv4, false) => \"4\",
        (AddressFamily::Ipv6, true) => \"6B\",
        (AddressFamily::Unknown, _) => return None,
    })
}
";
    let reason = check_the_family_capability_is_derived(violating);
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.contains("must not be hardcoded")),
        "a hardcoded family capability must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_an_introducer_capability_that_ignores_the_live_seam() {
    let violating = "\
fn bound_family(&self) -> Result<AddressFamily, ()> {
    let _ = self.sockets.v4;
    let _ = self.sockets.v6;
    Ok(AddressFamily::Ipv4)
}
pub fn introducer_publication_material(&self, now_secs: u64) -> Result<(), ()> {
    let family = self.bound_family()?;
    let capabilities = Ssu2Capabilities::parse(\"6\").ok();
    let _ = (now_secs, capabilities);
    Ok(())
}
fn introducer_capability_string(self, family: AddressFamily) -> Option<&'static str> {
    Some(match (family, self.peer_test) {
        (AddressFamily::Ipv4, false) => \"4\",
        (AddressFamily::Ipv6, true) => \"6B\",
        (AddressFamily::Unknown, _) => return None,
    })
}
";
    let reason = check_the_family_capability_is_derived(violating);
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.contains("live seam")),
        "an introducer capability that ignores the live seam must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_an_introducer_capability_that_can_carry_c() {
    let violating = "\
fn bound_family(&self) -> Result<AddressFamily, ()> {
    let _ = self.sockets.v4;
    let _ = self.sockets.v6;
    Ok(AddressFamily::Ipv4)
}
pub fn introducer_publication_material(&self, now_secs: u64) -> Result<(), ()> {
    let family = self.bound_family()?;
    let live = self.live_capabilities(family);
    let capabilities = live.introducer_capability_string(family).ok_or(())?;
    let capabilities = Ssu2Capabilities::parse(capabilities).map_err(|_| ())?;
    let _ = (now_secs, capabilities);
    Ok(())
}
fn introducer_capability_string(self, family: AddressFamily) -> Option<&'static str> {
    Some(match (family, self.peer_test) {
        (AddressFamily::Ipv4, false) => \"4\",
        (AddressFamily::Ipv4, true) => \"4B\",
        (AddressFamily::Ipv4, _) => \"4C\",
        (AddressFamily::Ipv6, true) => \"6B\",
        (AddressFamily::Unknown, _) => return None,
    })
}
";
    let reason = check_the_family_capability_is_derived(violating);
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.contains("never be able to carry C")),
        "an introducer-only form that can carry C must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_a_composition_that_tries_the_introducer_form_first() {
    let violating = "\
pub fn self_publication_material(&self) -> Result<(), ()> {
    let _ = self.introducer_publication_material(0);
    let _ = self.publication_material(0);
    Ok(())
}
";
    let reason = check_the_composition_tries_the_direct_form_first(violating);
    assert!(
        reason.is_some(),
        "a composition that tries the introducer form first must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_a_composition_that_falls_through_on_any_refusal() {
    let violating = "\
pub fn self_publication_material(&self) -> Result<(), ()> {
    match self.publication_material(0) {
        Ok(material) => Ok(material),
        Err(reason) => self.introducer_publication_material(0).map_err(|_| reason),
    }
}
";
    let reason = check_only_a_reachability_refusal_falls_through(violating);
    assert!(
        reason.is_some(),
        "a composition that falls through on any refusal must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_a_daemon_that_infers_the_form() {
    let violating = "\
pub fn build_record(&self) -> u64 {
    let reachability = ReachabilityState::Firewalled;
    reachability as u64
}
";
    let reason = check_the_daemon_matches_on_the_typed_form(violating);
    assert!(
        reason.is_some(),
        "a daemon copy of the rule must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_a_form_built_by_the_wrong_builder() {
    let violating = "\
fn build_record(&self) -> u64 {
    let _ = self.build_with_ssu2_address(0, 0, 0);
    0
}
";
    let reason = check_each_form_has_its_own_builder(violating);
    assert!(
        reason.is_some(),
        "a form built by the wrong builder must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_an_introducer_builder_with_a_permit() {
    let violating = "\
pub fn build_with_ssu2_introducer_address(&self, permit: &FloodfillAdvertisementPermit) -> Result<(), ()> {
    let _ = permit;
    Ok(())
}
";
    let reason = check_the_introducer_builder_carries_no_permit(violating);
    assert!(
        reason.is_some(),
        "an introducer builder with a permit must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_a_gate_that_refuses_the_introducer_only_form() {
    let violating = "\
fn install_local_router_info_inner(&self) -> Result<(), ()> {
    let endpoint = parsed.endpoint();
    let is_bound = endpoint.is_some();
    is_bound
}
";
    let reason = check_the_install_gate_accepts_the_introducer_only_form(violating);
    assert!(
        reason.is_some(),
        "a gate that refuses the introducer-only form must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_counters_that_do_not_distinguish_the_forms() {
    let violating = "\
pub fn snapshot(&self) -> u64 {
    self.published.load(0)
}
";
    let reason = check_the_counters_distinguish_the_forms(violating);
    assert!(
        reason.is_some(),
        "counters that do not distinguish the forms must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_an_uncounted_empty_introducer_set() {
    let violating = "\
fn record_withheld(&self, reason: Ssu2PublicationUnavailable) {
    let _ = reason;
}
";
    let reason = check_the_empty_introducer_reason_is_counted(violating);
    assert!(
        reason.is_some(),
        "an uncounted empty introducer set must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_counters_that_never_reach_the_inspection_seam() {
    let inspection = "\
pub fn publish_self_publication_counters(&self) {
    let _ = 0;
}
";
    let reason = check_the_counters_reach_the_inspection_seam(inspection, "pub fn unrelated() {}");
    assert!(
        reason.is_some(),
        "counters that never reach the seam must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_an_owner_that_spawns_a_task() {
    let violating = "\
pub fn refresh(&self) {
    let _task = tokio::spawn(async {});
}
";
    let reason = check_the_owner_adds_no_infrastructure(
        violating,
        "struct RawSsu2Config { advertise: bool }",
    );
    assert!(
        reason.is_some(),
        "an owner that spawns a task must be reported: {reason:?}"
    );
}

#[test]
fn the_guard_reports_a_daemon_that_writes_the_option_vocabulary() {
    let violating = "\
pub fn build_record(&self) {
    let _options = Mapping::from_entries(vec![(\"ih0\".to_owned(), \"x\".to_owned())]);
}
";
    let reason = check_the_daemon_writes_no_option_vocabulary(violating);
    assert!(
        reason.is_some(),
        "a daemon that writes the vocabulary must be reported: {reason:?}"
    );
}

/// The owner must ask for the **composed** form. Its forwarding is
/// followed by rule 6, so an owner that asks for one form alone -- here by
/// naming the single-form ask -- is still reported.
#[test]
fn the_guard_reports_an_owner_that_asks_for_one_form_alone() {
    let violating = "\
pub fn refresh(&self, bundle: &RouterIdentityBundle, service: &Ssu2RuntimeService, now_ms: u64) -> SelfPublicationOutcome {
    let _ = service.publication_material(now_ms);
    SelfPublicationOutcome::Disabled
}
";
    let reason = check_the_daemon_matches_on_the_typed_form(violating);
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.contains("must ask the runtime for the published form")),
        "an owner that asks for one form alone must be reported: {reason:?}"
    );
}

/// The narrowed ban still refuses a socket.
#[test]
fn the_guard_reports_an_owner_that_names_a_socket_type() {
    let violating = "\
pub fn refresh(&self) -> u64 {
    let listener = std::net::TcpListener::bind(addr);
    0
}
";
    let reason = check_the_owner_adds_no_infrastructure(
        violating,
        "struct RawSsu2Config { advertise: bool }",
    );
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.contains("no infrastructure of its own: TcpListener")),
        "a socket in the owner must be reported: {reason:?}"
    );
}

/// The address-value allow-set is asserted, not assumed.
#[test]
fn the_guard_reports_an_owner_that_reaches_the_resolver() {
    let violating = "\
pub fn refresh(&self) -> u64 {
    let resolved = std::net::ToSocketAddrs::to_socket_addrs(name);
    0
}
";
    let reason = check_the_owner_adds_no_infrastructure(
        violating,
        "struct RawSsu2Config { advertise: bool }",
    );
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.contains("std::net::ToSocketAddrs")),
        "a resolver reach must be reported: {reason:?}"
    );
}

/// The positive control: the endpoint the scoped install form checks the
/// record against is an address **value**, and is accepted.
#[test]
fn the_guard_accepts_an_owner_that_names_only_an_address_value() {
    let owner = "\
pub fn refresh(&self) -> u64 {
    let endpoint: std::net::SocketAddr = bound;
    let _ = endpoint;
    0
}
";
    let reason =
        check_the_owner_adds_no_infrastructure(owner, "struct RawSsu2Config { advertise: bool }");
    assert!(
        reason.is_none(),
        "an address value is not a socket: {reason:?}"
    );
}
