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

fn check_the_established_arm_hands_the_lookup(task: &str) -> Option<String> {
    let Some(body) = function_body(task, "pub async fn run_peer_pool_task(") else {
        return Some("run_peer_pool_task is absent".to_owned());
    };
    let Some(ok_arm) = body.find("Ok(()) =>") else {
        return Some("the established arm is absent".to_owned());
    };
    let Some(handoff) = body.find("hand_participant_lookup(") else {
        return Some("the established session must hand the participant lookup".to_owned());
    };
    let Some(established) = body.find("PeerPoolDialOutcome::Established") else {
        return Some("the established outcome is absent".to_owned());
    };
    if !(ok_arm < handoff && handoff < established) {
        return Some("the lookup must be handed in the established arm".to_owned());
    }
    if !body[ok_arm..handoff].contains("public_dial") {
        return Some("the handoff must follow the public dial grant".to_owned());
    }
    rejects_publication_gates(&body[ok_arm..established], "the established arm")
}

#[test]
fn the_participant_lookup_handoff_ignores_address_publication() {
    let router_i2np = source("crates/i2pr-daemon/src/router_i2np.rs");
    let task = source("crates/i2pr-daemon/src/peer_pool_task.rs");
    assert_eq!(check_the_handoff_ignores_publication(&router_i2np), None);
    assert_eq!(check_the_established_arm_hands_the_lookup(&task), None);
}
