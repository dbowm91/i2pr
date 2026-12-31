//! The participant lookup is handed to the established session without
//! consulting address publication.

#![forbid(unsafe_code)]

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

fn rejects_publication_gates(body: &str, name: &str) -> Option<String> {
    if body.contains("record_has_publishable_direct_address") {
        return Some(format!(
            "{name} must not read record_has_publishable_direct_address"
        ));
    }
    if body.contains("DirectReachabilityConfirmed") {
        return Some(format!(
            "{name} must not require DirectReachabilityConfirmed"
        ));
    }
    None
}

fn check_the_handoff_ignores_publication(router_i2np: &str) -> Option<String> {
    let Some(body) = function_body(router_i2np, "pub(crate) fn hand_participant_lookup(") else {
        return Some("hand_participant_lookup is absent".to_owned());
    };
    if let Some(failure) = rejects_publication_gates(body, "hand_participant_lookup") {
        return Some(failure);
    }
    if !body.contains("deliver_with_transport") {
        return Some("the handoff must deliver through the router delivery selector".to_owned());
    }
    if body.contains("begin_cycle") {
        return Some("the handoff must not start a publication cycle".to_owned());
    }
    let Some(select) = function_body(router_i2np, "fn select_participant_lookup_target(") else {
        return Some("select_participant_lookup_target is absent".to_owned());
    };
    if let Some(failure) = rejects_publication_gates(select, "select_participant_lookup_target") {
        return Some(failure);
    }
    let Some(encode) = function_body(router_i2np, "fn encode_participant_router_lookup(") else {
        return Some("encode_participant_router_lookup is absent".to_owned());
    };
    if let Some(failure) = rejects_publication_gates(encode, "encode_participant_router_lookup") {
        return Some(failure);
    }
    if !encode.contains("LookupKind::RouterInfo") {
        return Some("the lookup must be a RouterInfo lookup".to_owned());
    }
    if !encode.contains("delivery_flag: false") || !encode.contains("reply_tunnel_id: None") {
        return Some("the reply route must be direct on the session".to_owned());
    }
    None
}

fn compact(source: &str) -> String {
    source.split_whitespace().collect()
}

fn check_the_established_arm_hands_the_lookup(task: &str) -> Option<String> {
    let Some(body) = function_body(task, "pub async fn run_peer_pool_task(") else {
        return Some("run_peer_pool_task is absent".to_owned());
    };
    if let Some(failure) = rejects_publication_gates(body, "run_peer_pool_task") {
        return Some(failure);
    }
    let Some((_, call)) = body.split_once("drive_planned_dials(") else {
        return Some("the peer pool must drive its planned dials".to_owned());
    };
    let Some(dial) = function_body(call, "|peer| async move") else {
        return Some("the dial callback is absent".to_owned());
    };
    let dial_code = compact(dial);
    if !dial_code.contains("Ok(())=>PeerPoolDialOutcome::Established,")
        || !dial_code.ends_with("PlannedDial::Outcome(outcome)}")
    {
        return Some("the successful dial must return the established outcome".to_owned());
    }
    let Some((_, tail)) = call.split_once(dial) else {
        return Some("the dial callback is not in the batch call".to_owned());
    };
    if !compact(tail).starts_with(",|peer|{") {
        return Some("the lookup callback must follow the dial callback".to_owned());
    }
    let Some(lookup) = function_body(tail, "|peer|") else {
        return Some("the lookup callback is absent".to_owned());
    };
    let Some(granted) = function_body(lookup, "if public_dial") else {
        return Some("the handoff must follow the public dial grant".to_owned());
    };
    if !compact(lookup).starts_with("{ifpublic_dial{")
        || granted.matches("hand_participant_lookup(").count() != 1
        || body.matches("hand_participant_lookup(").count() != 1
    {
        return Some("the lookup must be handed only in the granted callback".to_owned());
    }
    let Some(driver) = function_body(task, "async fn drive_planned_dials<F>(") else {
        return Some("the planned dial driver is absent".to_owned());
    };
    if let Some(failure) = rejects_publication_gates(driver, "the planned dial driver") {
        return Some(failure);
    }
    let Some(established) = function_body(driver, "PlannedDial::Outcome(outcome) =>") else {
        return Some("the dial outcome arm is absent".to_owned());
    };
    let established = compact(established);
    let condition = concat!(
        "ifoutcome==PeerPoolDialOutcome::Established",
        "&&admission.load(Ordering::Acquire)&&!cancellation.is_cancelled()"
    );
    let Some(gated) = function_body(&established, condition) else {
        return Some(
            "the established arm must require open admission and no cancellation".to_owned(),
        );
    };
    let prefix = format!("{{{condition}{{");
    if !established.starts_with(prefix.as_str())
        || gated.matches("lookup(peer)").count() != 1
        || driver.matches("lookup(peer)").count() != 1
    {
        return Some("the lookup must be handed only in the gated established arm".to_owned());
    }
    None
}

#[test]
fn the_participant_lookup_handoff_ignores_address_publication() {
    let router_i2np = source("crates/i2pr-daemon/src/router_i2np.rs");
    let task = source("crates/i2pr-daemon/src/peer_pool_task.rs");
    assert_eq!(check_the_handoff_ignores_publication(&router_i2np), None);
    assert_eq!(check_the_established_arm_hands_the_lookup(&task), None);
}

#[test]
fn the_established_arm_guard_rejects_detached_or_ungated_handoffs() {
    let task = source("crates/i2pr-daemon/src/peer_pool_task.rs");
    assert_eq!(check_the_established_arm_hands_the_lookup(&task), None);
    for (from, to) in [
        (
            "Ok(()) => PeerPoolDialOutcome::Established",
            "Ok(()) => PeerPoolDialOutcome::Failed",
        ),
        ("if public_dial {", "if true {"),
        (
            "outcome == PeerPoolDialOutcome::Established",
            "outcome == PeerPoolDialOutcome::Failed",
        ),
        ("&& admission.load(Ordering::Acquire)", ""),
        ("&& !cancellation.is_cancelled()", ""),
        ("lookup(peer);", "lookup(peer); lookup(peer);"),
        ("if public_dial {", "if public_dial || true {"),
        ("&& !cancellation.is_cancelled()", "|| true"),
        (
            "if public_dial {",
            "if public_dial && record_has_publishable_direct_address {",
        ),
    ] {
        let mutated = task.replacen(from, to, 1);
        assert_ne!(mutated, task, "mutation did not reach its target: {from}");
        assert!(
            check_the_established_arm_hands_the_lookup(&mutated).is_some(),
            "guard accepted mutation: {from} -> {to}"
        );
    }
}
