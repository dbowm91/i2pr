//! Guard for the reseeded-floodfill candidate rules. Each rule has one
//! inverted probe against an in-memory copy.

#![forbid(unsafe_code)]

#[path = "support/boundary_scan.rs"]
mod boundary_scan;

use std::path::Path;

fn source(path: &str) -> String {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = manifest
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    std::fs::read_to_string(repo.join(path)).unwrap_or_else(|error| {
        panic!("read {path}: {error}");
    })
}

fn function_body<'a>(source: &'a str, signature: &str) -> Option<&'a str> {
    let start = source.find(signature)?;
    let after = &source[start + signature.len()..];
    let open = after.find('{')?;
    let mut depth = 0i32;
    for (index, byte) in after[open..].bytes().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&after[open..=open + index]);
                }
            }
            _ => {}
        }
    }
    None
}

fn check_sparsity_gates_the_fetch(lib_rs: &str) -> Option<String> {
    let body = function_body(lib_rs, "pub async fn run_daemon(")?;
    let decision = body.find("reseed_sparsity(");
    let fetches = body.find(".fetches()");
    let fetch = body.find("fetch_online_reseed(");
    if !matches!((decision, fetches, fetch), (Some(decision), Some(fetches), Some(fetch)) if decision < fetches && fetches < fetch)
    {
        return Some("fetch_online_reseed must sit inside the reseed_sparsity decision".to_owned());
    }
    if !body.contains("reseed_skipped_sufficient")
        || !body.contains("reseed_attempted_sparse_routers")
        || !body.contains("reseed_attempted_sparse_floodfills")
    {
        return Some("the three sparsity counters must be recorded".to_owned());
    }
    None
}

fn check_admission_uses_the_transport_parser(admission: &str) -> Option<String> {
    let body = function_body(admission, "pub fn admit_ssu2_dial_targets(")?;
    if body.contains("is_qualified_ssu2_address") {
        return Some("admission must not apply the publication qualifier".to_owned());
    }
    if !body.contains("record_has_direct_ssu2") {
        return Some(
            "admission must delegate direct-endpoint detection to record_has_direct_ssu2"
                .to_owned(),
        );
    }
    if !body.contains("skipped_no_ssu2") {
        return Some("a peer with no dialable SSU2 address must be counted".to_owned());
    }
    if body.contains("ControlledProfile") {
        return Some("the skip must not be a profile refusal".to_owned());
    }
    let direct = function_body(admission, "pub fn record_has_direct_ssu2(")?;
    if !direct.contains("Ssu2RouterAddress::parse") {
        return Some("admission must parse with the transport SSU2 address parser".to_owned());
    }
    if !direct.contains("endpoint()") {
        return Some("admission must require a direct endpoint".to_owned());
    }
    None
}

fn check_the_dial_uses_a_bound_family(product: &str) -> Option<String> {
    let body = function_body(
        product,
        "pub(crate) async fn ensure_peer_session_for_record(",
    )?;
    if !body.contains("bound_families(") {
        return Some("the dial must stay on a bound address family".to_owned());
    }
    if !body.contains("Ssu2RouterAddress::parse") {
        return Some("the dial must parse the peer address with the transport parser".to_owned());
    }
    None
}

fn check_the_pool_counts_the_skip(pool: &str) -> Option<String> {
    let code = boundary_scan::strip_comments(pool);
    let Some(body) = function_body(&code, "pub fn plan(") else {
        return Some("the pool plan is absent".to_owned());
    };
    if !body.contains("admit_ssu2_dial_targets(") || !body.contains("skipped_no_ssu2") {
        return Some("the pool must count skipped_no_ssu2 through admission".to_owned());
    }
    let compact: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    let bounded = concat!(
        "letselected=&admission.targets",
        "[..admission.targets.len().min(MAX_POOLED_PEERS)];"
    );
    let retention = "self.peers.retain(|peer,state|state.dialing||selected.contains(peer));";
    let fallback = body.find("select_version_gated_peers(");
    let admission = body.rfind("admit_ssu2_dial_targets(");
    let selected = compact.find(bounded);
    let pruned = compact.find(retention);
    if !matches!((selected, pruned), (Some(selected), Some(pruned)) if selected < pruned)
        || compact.matches(".retain(").count() != 1
        || compact.contains(".remove(")
        || compact.contains(".clear(")
        || compact.contains(".drain(")
        || compact.contains(".split_off(")
        || compact.contains("self.peers=")
    {
        return Some("the pool must retain selected peers and outstanding dials".to_owned());
    }
    let floodfill = body.find("select_version_gated_floodfills(");
    let empty = body.find("targets().is_empty()");
    let ordered = matches!(
        (floodfill, empty, fallback, admission),
        (Some(floodfill), Some(empty), Some(fallback), Some(admission))
            if floodfill < empty && empty < fallback && fallback < admission
    );
    if !ordered {
        return Some("the floodfill preference and its empty-set fallback must stay".to_owned());
    }
    None
}

fn check_publication_admits_ssu2(publication: &str) -> Option<String> {
    let body = function_body(publication, "pub fn plan(")?;
    if !body.contains("admit_ssu2_dial_targets(") {
        return Some("publication must admit only qualified SSU2 targets".to_owned());
    }
    if !body.contains("take(PUBLICATION_FLOODFILLS)") {
        return Some("the publication fan-out must stay bounded".to_owned());
    }
    None
}

fn check_the_version_floor(local_rs: &str) -> Option<String> {
    if !local_rs.contains("pub const CONTROLLED_ROUTER_VERSION: &str = \"0.9.62\"") {
        return Some("router.version must stay 0.9.62".to_owned());
    }
    None
}

fn check_publication_passes_the_operator_dial_grant(publication: &str) -> Option<String> {
    let Some(body) = function_body(publication, "async fn deliver_publication_attempt<") else {
        return Some("deliver_publication_attempt is absent".to_owned());
    };
    if !body.contains("public_dial") {
        return Some("the publication dial must take the operator's public_dial grant".to_owned());
    }
    if body.contains("\n            false,") {
        return Some(
            "the publication dial must not pass a literal false public-dial argument".to_owned(),
        );
    }
    None
}

fn check_the_nat_observation_is_a_candidate(runtime: &str) -> Option<String> {
    let Some(candidate) = function_body(runtime, "fn is_external_address_candidate(") else {
        return Some("is_external_address_candidate is absent".to_owned());
    };
    if candidate.contains("FirewalledLikely") {
        return Some(
            "a globally routable observation against a non-routable bind must not record FirewalledLikely"
                .to_owned(),
        );
    }
    if !candidate.contains("address_is_globally_routable(") {
        return Some("the candidate comparison must use the globally routable test".to_owned());
    }
    let Some(routable) = function_body(runtime, "fn address_is_globally_routable(") else {
        return Some("address_is_globally_routable is absent".to_owned());
    };
    if !routable.contains("is_globally_routable_unicast(") {
        return Some(
            "the candidate must use the router's globally routable unicast test".to_owned(),
        );
    }
    let Some(observed) = function_body(runtime, "fn note_observed_external_address_locked(") else {
        return Some("note_observed_external_address_locked is absent".to_owned());
    };
    if !observed.contains("is_external_address_candidate(") {
        return Some("the observation must consult the external-address candidate".to_owned());
    }
    if !observed.contains("FirewalledLikely")
        || !observed.contains("AuthenticatedPeerObservedExternalAddress")
    {
        return Some(
            "agreement still corroborates and a same-scope disagreement stays firewalled"
                .to_owned(),
        );
    }
    None
}

#[test]
fn the_reseeded_candidate_rules_hold() {
    let lib_rs = source("crates/i2pr-daemon/src/lib.rs");
    let admission = source("crates/i2pr-daemon/src/ssu2_admission.rs");
    let pool = source("crates/i2pr-daemon/src/peer_pool.rs");
    let publication = source("crates/i2pr-daemon/src/router_info_publication.rs");
    let local_rs = source("crates/i2pr-netdb/src/local.rs");
    let product = source("crates/i2pr-daemon/src/service_product.rs");
    let runtime = source("crates/i2pr-runtime/src/ssu2_runtime.rs");
    assert_eq!(check_sparsity_gates_the_fetch(&lib_rs), None);
    assert_eq!(check_admission_uses_the_transport_parser(&admission), None);
    assert_eq!(check_the_dial_uses_a_bound_family(&product), None);
    assert_eq!(check_the_pool_counts_the_skip(&pool), None);
    assert_eq!(check_publication_admits_ssu2(&publication), None);
    assert_eq!(check_the_version_floor(&local_rs), None);
    assert_eq!(
        check_publication_passes_the_operator_dial_grant(&publication),
        None
    );
    assert_eq!(check_the_nat_observation_is_a_candidate(&runtime), None);
}

#[test]
fn the_guard_reports_a_fetch_that_ignores_sparsity() {
    let violating = "pub async fn run_daemon(config: ()) { fetch_online_reseed(); }";
    assert!(check_sparsity_gates_the_fetch(violating).is_some());
}

#[test]
fn the_guard_reports_an_admission_that_drops_the_transport_parser() {
    let violating = "\
pub fn admit_ssu2_dial_targets() {
    let skipped_no_ssu2 = 0;
    let _ = skipped_no_ssu2;
}
pub fn record_has_direct_ssu2() {
    return false;
}
";
    assert!(check_admission_uses_the_transport_parser(violating).is_some());
}

#[test]
fn the_guard_reports_an_admission_that_uses_the_publication_qualifier() {
    let violating = "\
pub fn admit_ssu2_dial_targets() {
    record_has_direct_ssu2();
    let skipped_no_ssu2 = 0;
    let _ = is_qualified_ssu2_address();
}
pub fn record_has_direct_ssu2() {
    let _ = Ssu2RouterAddress::parse();
    endpoint()
}
";
    assert!(check_admission_uses_the_transport_parser(violating).is_some());
}

#[test]
fn the_guard_reports_a_pool_that_does_not_count_the_skip() {
    let violating = "\
pub fn plan() {
    select_version_gated_floodfills();
    if selection.targets().is_empty() {
        select_version_gated_peers();
    }
}
";
    assert!(check_the_pool_counts_the_skip(violating).is_some());
}

#[test]
fn the_guard_reports_a_pool_that_evicts_outstanding_dials() {
    let pool = source("crates/i2pr-daemon/src/peer_pool.rs");
    for replacement in ["selected.contains(peer)", "true", "false"] {
        let mutated = pool.replacen("state.dialing || selected.contains(peer)", replacement, 1);
        assert_ne!(pool, mutated);
        assert!(check_the_pool_counts_the_skip(&mutated).is_some());
    }
    let mutated = pool.replacen(
        "let mut planned = Vec::new();",
        "self.peers.clear(); let mut planned = Vec::new();",
        1,
    );
    assert_ne!(pool, mutated);
    assert!(check_the_pool_counts_the_skip(&mutated).is_some());
    let mutated = pool.replacen(
        "admission.targets.len().min(MAX_POOLED_PEERS)",
        "admission.targets.len()",
        1,
    );
    assert_ne!(pool, mutated);
    assert!(check_the_pool_counts_the_skip(&mutated).is_some());
}

#[test]
fn the_guard_reports_a_publication_that_skips_admission() {
    let violating = "\
pub fn plan() {
    take(PUBLICATION_FLOODFILLS);
}
";
    assert!(check_publication_admits_ssu2(violating).is_some());
}

#[test]
fn the_guard_reports_a_raised_router_version() {
    let violating = "pub const CONTROLLED_ROUTER_VERSION: &str = \"0.9.68\";";
    assert!(check_the_version_floor(violating).is_some());
}

#[test]
fn the_guard_reports_a_literal_false_publication_dial() {
    let violating = "\
async fn deliver_publication_attempt<R>() {
            false,
}
";
    assert!(check_publication_passes_the_operator_dial_grant(violating).is_some());
}

#[test]
fn the_guard_reports_a_nat_comparison_that_records_firewalled() {
    let violating = "\
fn address_is_globally_routable() {
    is_globally_routable_unicast()
}
fn is_external_address_candidate() {
    address_is_globally_routable();
    FirewalledLikely
}
fn note_observed_external_address_locked() {
    is_external_address_candidate();
    FirewalledLikely
    AuthenticatedPeerObservedExternalAddress
}
";
    assert!(check_the_nat_observation_is_a_candidate(violating).is_some());
}
