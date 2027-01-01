//! Boundary guard: the advisory gate is green by **bumps**, and it
//! stays green without adding a dependency or suppressing an advisory.
//!
//! `cargo deny check advisories` passing is a statement about the locked graph
//! at one moment. It is not a statement about *how* the graph got there, and a
//! green gate can be bought three ways that this tree must not accept:
//!
//! 1. **add a dependency** (a second implementation of something the advisory
//!    names, or a shim that hides it) — rule 1 and rule 2;
//! 2. **suppress the advisory** (`[advisories] ignore = [...]` in `deny.toml`)
//!    — rule 4;
//! 3. **keep the vulnerable copy** while bumping something adjacent — rule 3.
//!
//! It exists because the `Cargo.toml`/`Cargo.lock` digests were re-pinned in
//! ten predecessor guards. A digest tripwire cannot tell a reviewed version bump
//! from a new dependency: once you re-pin, it accepts either. These rules carry
//! the part the digests cannot, so the re-pin cannot hide a dependency.
//!
//! The ten re-pinned guards are unchanged in **substance**: they still fail on
//! any manifest or lock edit until their digests are re-pinned, and they say so
//! in their own rule text. This file is what a re-pin must also satisfy.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};

/// The `[workspace.dependencies]` name set, exactly.
///
/// A version bump edits a value and leaves this set alone. **Adding** a
/// dependency adds a name, which requires explicit review and a list update.
/// EggServe primitives and static are the reviewed optional embedded-site pair.
const DECLARED_DEPENDENCY_NAMES: [&str; 57] = [
    "aes",
    "argon2",
    "axum",
    "base64ct",
    "bux-seccomp",
    "cbc",
    "chacha20",
    "chacha20poly1305",
    "clap",
    "crypto-common",
    "curve25519-dalek",
    "curve25519-elligator2",
    "dsa",
    "ed25519-dalek",
    "eggserve-primitives",
    "eggserve-server",
    "eggserve-static",
    "elligator2",
    "flate2",
    "futures-executor",
    "futures-util",
    "hmac",
    "landlock",
    "libc",
    "ml-kem",
    "p256",
    "quick-xml",
    "rand_chacha",
    "rand_core",
    "rand_core10",
    "rcgen",
    "rustix",
    "rustls",
    "rustls-pki-types",
    "sad-rsa",
    "serde",
    "serde_json",
    "sha1",
    "sha2",
    "siphasher",
    "subtle",
    "tempfile",
    "thiserror",
    "tokio",
    "tokio-app",
    "tokio-rustls",
    "tokio-util",
    "toml",
    "tracing",
    "tracing-subscriber",
    "webpki-roots",
    "x25519-dalek",
    "x509-cert",
    "x509-parser",
    "zeroize",
    "zip",
    "zip-stored",
];

/// The patched versions the advisory gate required, as `(name, version)`
/// pairs that must appear together in `Cargo.lock`.
const REQUIRED_LOCKED_VERSIONS: [(&str, &str); 4] = [
    ("curve25519-dalek", "5.1.0"),
    ("ed25519-dalek", "3.0.0"),
    ("sad-rsa", "0.10.6"),
    ("x25519-dalek", "3.0.0"),
];

/// The versions the advisories name, which the lock must **not** carry.
///
/// `curve25519-dalek 4.1.3` is the load-bearing one: it was not the workspace's
/// direct dependency, it was pinned by `ed25519-dalek` 2.x and `x25519-dalek`
/// 2.x, so bumping `curve25519-dalek` alone could never remove it.
const FORBIDDEN_LOCKED_VERSIONS: [(&str, &str); 2] =
    [("curve25519-dalek", "4.1.3"), ("sad-rsa", "0.10.2")];

/// The files the rules read.
#[derive(Clone, Debug)]
struct Sources {
    manifest: String,
    lock: String,
    deny: String,
}

impl Sources {
    /// Reads the three files from the real tree.
    fn from_tree() -> Self {
        Self {
            manifest: source_of("Cargo.toml"),
            lock: source_of("Cargo.lock"),
            deny: source_of("deny.toml"),
        }
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn source_of(relative: &str) -> String {
    let path = workspace_root().join(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("read {}: {error}", path.display());
    })
}

/// The `[workspace.dependencies]` name set, parsed from `manifest`.
///
/// Returns `None` when the section is absent, which is a failure rather than an
/// empty set: an unparsed section must never satisfy a set comparison.
fn dependency_names(manifest: &str) -> Option<Vec<String>> {
    let mut names = Vec::new();
    let mut inside = false;
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == "[workspace.dependencies]";
            continue;
        }
        if !inside || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((name, _)) = trimmed.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if !name.is_empty() && !name.contains(' ') {
            names.push(name.to_owned());
        }
    }
    if names.is_empty() { None } else { Some(names) }
}

/// Rule 1: the dependency name set is the declared one -- nothing added,
/// nothing removed.
fn rule_the_dependency_name_set_is_the_declared_one(sources: &Sources) -> Option<String> {
    let Some(mut names) = dependency_names(&sources.manifest) else {
        return Some("[workspace.dependencies] is absent or unparseable".to_owned());
    };
    names.sort();
    let declared: Vec<String> = DECLARED_DEPENDENCY_NAMES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    if names == declared {
        return None;
    }
    let added: Vec<&String> = names.iter().filter(|n| !declared.contains(n)).collect();
    let removed: Vec<&&str> = DECLARED_DEPENDENCY_NAMES
        .iter()
        .filter(|n| !names.iter().any(|name| name == *n))
        .collect();
    Some(format!(
        "the dependency name set moved (added {added:?}, removed {removed:?}); a version bump does not change it",
    ))
}

/// Rule 2: every declared name has a version requirement that can reach the
/// locked version -- no name is declared twice, and no line is empty.
fn rule_every_declared_name_carries_a_requirement(sources: &Sources) -> Option<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut inside = false;
    for line in sources.manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == "[workspace.dependencies]";
            continue;
        }
        if !inside || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((name, rest)) = trimmed.split_once('=') else {
            return Some(format!("a dependency line has no `=`: {trimmed}"));
        };
        if !seen.insert(name.trim().to_owned()) {
            return Some(format!("{} is declared twice", name.trim()));
        }
        // A bare requirement (`bux-seccomp = "=0.2.0"`) is legal, as is a
        // table that carries `version`, `path` or `git`.
        let bare = rest.trim_start().starts_with('"');
        let keyed = ["version", "path", "git"]
            .iter()
            .any(|key| rest.contains(key));
        if !bare && !keyed {
            return Some(format!("{} carries no version requirement", name.trim()));
        }
    }
    None
}

/// Rule 3: the lock carries the patched versions and **not** the versions the
/// advisories name.
#[allow(clippy::case_sensitive_file_extension_comparisons)]
fn rule_the_lock_carries_the_patched_versions(sources: &Sources) -> Option<String> {
    for (name, version) in REQUIRED_LOCKED_VERSIONS {
        let wanted = format!("name = \"{name}\"\nversion = \"{version}\"\n");
        if !sources.lock.contains(&wanted) {
            return Some(format!("the lock must carry {name} {version}"));
        }
    }
    for (name, version) in FORBIDDEN_LOCKED_VERSIONS {
        let forbidden = format!("name = \"{name}\"\nversion = \"{version}\"\n");
        if sources.lock.contains(&forbidden) {
            return Some(format!(
                "the lock must not carry {name} {version}: an advisory names it",
            ));
        }
    }
    None
}

/// Rule 4: the gate is green because the graph is clean, not because an
/// advisory is suppressed.
fn rule_no_advisory_is_suppressed(sources: &Sources) -> Option<String> {
    if !sources.deny.contains("[advisories]") {
        return Some("deny.toml must keep its [advisories] section".to_owned());
    }
    for line in sources.deny.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with("ignore") {
            return Some(format!(
                "deny.toml must not suppress an advisory: {trimmed}",
            ));
        }
    }
    None
}

/// Rule 5: `ed25519-dalek` selects no feature that does not exist.
///
/// 3.0 dropped `std`, so a workspace that keeps selecting it fails to build;
/// this rule makes the reason nameable instead of a resolver error.
fn rule_the_ed25519_features_exist(sources: &Sources) -> Option<String> {
    let line = sources
        .manifest
        .lines()
        .find(|line| line.trim_start().starts_with("ed25519-dalek ="))?;
    let (_, features) = line.split_once("features = [")?;
    let listed = features.split(']').next().unwrap_or_default();
    for absent in ["std"] {
        if listed.contains(&format!("\"{absent}\"")) {
            return Some(format!(
                "ed25519-dalek 3.0 has no `{absent}` feature; select alloc/zeroize/signature",
            ));
        }
    }
    for required in ["alloc", "zeroize", "signature"] {
        if !listed.contains(&format!("\"{required}\"")) {
            return Some(format!("ed25519-dalek must select `{required}`"));
        }
    }
    None
}

// ----------------------------------------------------------------------
// The rules, against the real tree.
// ----------------------------------------------------------------------

#[test]
fn the_dependency_name_set_is_the_declared_one() {
    let sources = Sources::from_tree();
    assert_eq!(
        rule_the_dependency_name_set_is_the_declared_one(&sources),
        None
    );
}

#[test]
fn every_declared_name_carries_a_requirement() {
    let sources = Sources::from_tree();
    assert_eq!(
        rule_every_declared_name_carries_a_requirement(&sources),
        None
    );
}

#[test]
fn the_lock_carries_the_patched_versions() {
    let sources = Sources::from_tree();
    assert_eq!(rule_the_lock_carries_the_patched_versions(&sources), None);
}

#[test]
fn no_advisory_is_suppressed() {
    let sources = Sources::from_tree();
    assert_eq!(rule_no_advisory_is_suppressed(&sources), None);
}

#[test]
fn the_ed25519_features_exist() {
    let sources = Sources::from_tree();
    assert_eq!(rule_the_ed25519_features_exist(&sources), None);
}

// ----------------------------------------------------------------------
// The inverted probes: each fires its rule against an in-memory copy.
// ----------------------------------------------------------------------

#[test]
fn the_probe_fires_when_a_dependency_is_added() {
    let mut sources = Sources::from_tree();
    sources.manifest = sources.manifest.replace(
        "zeroize = {",
        "hidden-shim = { version = \"1\" }\nzeroize = {",
    );
    assert!(
        rule_the_dependency_name_set_is_the_declared_one(&sources).is_some(),
        "an added dependency must fail the rule"
    );
}

#[test]
fn the_probe_fires_when_a_dependency_is_removed() {
    let mut sources = Sources::from_tree();
    sources.manifest = sources
        .manifest
        .lines()
        .filter(|line| !line.trim_start().starts_with("quick-xml ="))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        rule_the_dependency_name_set_is_the_declared_one(&sources).is_some(),
        "a removed dependency must fail the rule"
    );
}

#[test]
fn the_probe_fires_when_the_section_is_unparseable() {
    let mut sources = Sources::from_tree();
    sources.manifest = sources
        .manifest
        .replace("[workspace.dependencies]", "[workspace.deps]");
    assert!(
        rule_the_dependency_name_set_is_the_declared_one(&sources).is_some(),
        "an absent section must fail closed, not read as an empty set"
    );
}

#[test]
fn the_probe_fires_when_a_name_is_declared_twice() {
    let mut sources = Sources::from_tree();
    sources.manifest = sources
        .manifest
        .replace("zeroize = {", "tokio = { version = \"1.48\" }\nzeroize = {");
    assert!(
        rule_every_declared_name_carries_a_requirement(&sources).is_some(),
        "a duplicate declaration must fail the rule"
    );
}

#[test]
fn the_probe_fires_when_the_vulnerable_copy_is_back() {
    let mut sources = Sources::from_tree();
    sources.lock.push_str(
        "\n[[package]]\nname = \"curve25519-dalek\"\nversion = \"4.1.3\"\nsource = \"registry\"\n",
    );
    assert!(
        rule_the_lock_carries_the_patched_versions(&sources).is_some(),
        "the advisory-named copy must fail the rule however it arrives"
    );
}

#[test]
fn the_probe_fires_when_the_patched_version_is_missing() {
    let mut sources = Sources::from_tree();
    sources.lock = sources.lock.replace(
        "name = \"sad-rsa\"\nversion = \"0.10.6\"",
        "name = \"sad-rsa\"\nversion = \"0.10.5\"",
    );
    assert!(
        rule_the_lock_carries_the_patched_versions(&sources).is_some(),
        "an unpatched version must fail the rule"
    );
}

#[test]
fn the_probe_fires_when_an_advisory_is_ignored() {
    let mut sources = Sources::from_tree();
    sources.deny = sources.deny.replace(
        "[advisories]",
        "[advisories]\nignore = [\"RUSTSEC-2026-0620\"]",
    );
    assert!(
        rule_no_advisory_is_suppressed(&sources).is_some(),
        "a suppressed advisory must fail the rule"
    );
}

#[test]
fn the_probe_fires_when_the_std_feature_is_selected() {
    let mut sources = Sources::from_tree();
    sources.manifest = sources.manifest.replace(
        "features = [\"alloc\", \"zeroize\", \"signature\"]",
        "features = [\"alloc\", \"zeroize\", \"signature\", \"std\"]",
    );
    assert!(
        rule_the_ed25519_features_exist(&sources).is_some(),
        "a feature that does not exist must fail the rule"
    );
}

// Removing the two independently scoped graph changes must reconstruct
// the predecessor workspace and lockfile byte for byte.
const PLAN555_MANIFEST_SHA256: &str =
    "9117920e67e406588c46dead6c90df56ca2d0956593fe86fac3179bc93d2932d";
const PLAN555_LOCK_SHA256: &str =
    "8c578475d037da8c5b01d27a9aa813225a83a592ec4c7af61363cd96df25df59";
const PLAN676_CLIENT_MANIFEST_SHA256: &str =
    "295dd2683e6e78c3d0c7651dd8ad5b1de1f2671d95f32fd014bf7c99959d830d";
const PLAN676_MEMBER: &str = "    \"crates/i2pr-i2pcontrol-client\",\n";
const PLAN676_MEMBER_WITH_PREDECESSOR: &str =
    "    \"crates/i2pr-i2pcontrol\",\n    \"crates/i2pr-i2pcontrol-client\",\n";
const PLAN676_LOCK_STANZA: &str = concat!(
    "[[package]]\n",
    "name = \"i2pr-i2pcontrol-client\"\n",
    "version = \"0.1.0\"\n",
    "dependencies = [\n",
    " \"i2pr-i2pcontrol\",\n",
    " \"serde\",\n",
    " \"serde_json\",\n",
    " \"thiserror\",\n",
    " \"zeroize\",\n",
    "]\n\n",
);

fn plan676_sha256(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn rule_plan676_local_member_only(
    manifest: &str,
    lock: &str,
    client_manifest: &str,
) -> Option<&'static str> {
    if manifest.matches(PLAN676_MEMBER).count() != 1
        || manifest.matches(PLAN676_MEMBER_WITH_PREDECESSOR).count() != 1
        || plan676_sha256(&manifest.replacen(PLAN676_MEMBER, "", 1)) != PLAN555_MANIFEST_SHA256
    {
        return Some("workspace manifest differs beyond the approved Plan 676 member");
    }
    if lock.matches(PLAN676_LOCK_STANZA).count() != 1
        || !lock.contains(&format!(
            "{PLAN676_LOCK_STANZA}[[package]]\nname = \"i2pr-interop\"\n"
        ))
        || !rule_integrated_lock_posture(lock)
    {
        return Some("workspace lock differs beyond the approved Plan 676 package");
    }
    if plan676_sha256(client_manifest) != PLAN676_CLIENT_MANIFEST_SHA256 {
        return Some("the approved offline client's local-only manifest changed");
    }
    None
}

#[test]
fn plan676_local_member_preserves_the_exact_predecessor_posture() {
    let sources = Sources::from_tree();
    let client = source_of("crates/i2pr-i2pcontrol-client/Cargo.toml");
    assert_eq!(
        rule_plan676_local_member_only(&sources.manifest, &sources.lock, &client),
        None
    );
}

#[test]
fn plan676_posture_refuses_other_manifest_edits() {
    let sources = Sources::from_tree();
    let client = source_of("crates/i2pr-i2pcontrol-client/Cargo.toml");
    for mutation in [
        sources.manifest.replace(
            "[workspace.dependencies]",
            "[workspace.dependencies]\nextra = \"1\"",
        ),
        sources
            .manifest
            .replace("version = \"1.48\"", "version = \"1.49\""),
        sources.manifest.replace(
            "features = [\"alloc\", \"zeroize\", \"signature\"]",
            "features = [\"alloc\", \"zeroize\"]",
        ),
        sources.manifest.replacen(PLAN676_MEMBER, "", 1),
        sources.manifest.replacen(
            PLAN676_MEMBER,
            &format!("{PLAN676_MEMBER}{PLAN676_MEMBER}"),
            1,
        ),
    ] {
        assert_ne!(
            mutation, sources.manifest,
            "the mutation must actually fire"
        );
        assert_eq!(
            rule_plan676_local_member_only(&mutation, &sources.lock, &client),
            Some("workspace manifest differs beyond the approved Plan 676 member")
        );
    }
}

#[test]
fn plan676_posture_refuses_other_lock_edits() {
    let sources = Sources::from_tree();
    let client = source_of("crates/i2pr-i2pcontrol-client/Cargo.toml");
    for mutation in [
        format!(
            "{}\n[[package]]\nname = \"hidden-shim\"\nversion = \"1.0.0\"\n",
            sources.lock
        ),
        sources.lock.replace(
            "name = \"sad-rsa\"\nversion = \"0.10.6\"",
            "name = \"sad-rsa\"\nversion = \"0.10.5\"",
        ),
        sources.lock.replacen(PLAN676_LOCK_STANZA, "", 1),
        sources.lock.replacen(
            PLAN676_LOCK_STANZA,
            &format!("{PLAN676_LOCK_STANZA}{PLAN676_LOCK_STANZA}"),
            1,
        ),
        sources.lock.replacen(
            PLAN676_LOCK_STANZA,
            &PLAN676_LOCK_STANZA.replace(" \"zeroize\",", " \"tokio\","),
            1,
        ),
    ] {
        assert_ne!(mutation, sources.lock, "the mutation must actually fire");
        assert_eq!(
            rule_plan676_local_member_only(&sources.manifest, &mutation, &client),
            Some("workspace lock differs beyond the approved Plan 676 package")
        );
    }
}

#[test]
fn plan676_posture_refuses_other_client_dependencies_or_activation() {
    let sources = Sources::from_tree();
    let client = source_of("crates/i2pr-i2pcontrol-client/Cargo.toml");
    for mutation in [
        client.replace("publish = false", "publish = true"),
        client.replace("[dependencies]", "[dependencies]\ntokio.workspace = true"),
        client.replace(
            "features = [\"alloc\"]",
            "features = [\"alloc\", \"derive\"]",
        ),
        client.replace("serde.workspace = true", "serde = \"1\""),
    ] {
        assert_ne!(mutation, client, "the mutation must actually fire");
        assert_eq!(
            rule_plan676_local_member_only(&sources.manifest, &sources.lock, &mutation),
            Some("the approved offline client's local-only manifest changed")
        );
    }
}

// The test-only OS edge must be exactly reversible to the preceding graph.
const PREVIOUS_LOCK: &str = "8c578475d037da8c5b01d27a9aa813225a83a592ec4c7af61363cd96df25df59";
const PREVIOUS_APP_MANIFEST: &str =
    "b67d979c0ba90fb5ad0d1dc962874d798dc5e57c63503afef5e160da1bb56266";
const APP_DEV_EDGE: &str = "\n[target.'cfg(any(target_os = \"linux\", target_os = \"macos\"))'.dev-dependencies]\nlibc.workspace = true\n";
const APP_LOCK_PREFIX: &str =
    "[[package]]\nname = \"i2pr-app-proto\"\nversion = \"0.1.0\"\ndependencies = [\n";
const APP_LOCK_EDGE: &str = " \"libc\",\n";

fn posture_sha256(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

// Independent pins for both original qualification trees; both reductions must
// also reconstruct the exact original lock.
const CLIENT_ONLY_LOCK: &str = "abb9e3d625d668ed2be41b8c89ebb7222bf065b70ce8a7aa466d68182cb2b896";
const APP_EDGE_ONLY_LOCK: &str = "4fb683fbfb68fc2b3076a81b52748c112368ba49e6563a2bd54e358d35d52834";

fn rule_integrated_lock_posture(lock: &str) -> bool {
    let with_edge = format!("{APP_LOCK_PREFIX}{APP_LOCK_EDGE}");
    if lock.matches(&with_edge).count() != 1 || lock.matches(PLAN676_LOCK_STANZA).count() != 1 {
        return false;
    }
    let without_edge = lock.replacen(&with_edge, APP_LOCK_PREFIX, 1);
    let without_client = lock.replacen(PLAN676_LOCK_STANZA, "", 1);
    let original_from_client = without_edge.replacen(PLAN676_LOCK_STANZA, "", 1);
    let original_from_edge = without_client.replacen(&with_edge, APP_LOCK_PREFIX, 1);
    posture_sha256(&without_edge) == CLIENT_ONLY_LOCK
        && posture_sha256(&without_client) == APP_EDGE_ONLY_LOCK
        && posture_sha256(&original_from_client) == PREVIOUS_LOCK
        && plan676_sha256(&original_from_edge) == PLAN555_LOCK_SHA256
        && original_from_client == original_from_edge
}

fn rule_only_app_dev_edge(lock: &str, app_manifest: &str) -> bool {
    rule_integrated_lock_posture(lock)
        && app_manifest.matches(APP_DEV_EDGE).count() == 1
        && app_manifest.ends_with(APP_DEV_EDGE)
        && posture_sha256(&app_manifest.replacen(APP_DEV_EDGE, "", 1)) == PREVIOUS_APP_MANIFEST
}

#[test]
fn durable_fixture_dependency_is_only_the_existing_test_edge() {
    let lock = source_of("Cargo.lock");
    let app = source_of("crates/i2pr-app-proto/Cargo.toml");
    assert!(rule_only_app_dev_edge(&lock, &app));
}

#[test]
fn durable_fixture_dependency_rejects_unrelated_graph_changes() {
    let lock = source_of("Cargo.lock");
    let app = source_of("crates/i2pr-app-proto/Cargo.toml");
    let with_edge = format!("{APP_LOCK_PREFIX}{APP_LOCK_EDGE}");
    for mutated in [
        lock.replacen(&with_edge, APP_LOCK_PREFIX, 1),
        lock.replacen(&with_edge, &format!("{with_edge}{APP_LOCK_EDGE}"), 1),
        lock.replacen(&with_edge, &format!("{APP_LOCK_PREFIX} \"tokio\",\n"), 1),
        format!("{lock}\n[[package]]\nname = \"hidden-shim\"\nversion = \"1.0.0\"\n"),
        lock.replace(
            "name = \"sad-rsa\"\nversion = \"0.10.6\"",
            "name = \"sad-rsa\"\nversion = \"0.10.5\"",
        ),
    ] {
        assert_ne!(mutated, lock);
        assert!(!rule_only_app_dev_edge(&mutated, &app));
    }
    for mutated in [
        app.replace(APP_DEV_EDGE, ""),
        app.replace(APP_DEV_EDGE, &format!("{APP_DEV_EDGE}{APP_DEV_EDGE}")),
        app.replace("[dependencies]", "[dependencies]\nlibc.workspace = true"),
        app.replace("target_os = \"macos\"", "target_os = \"windows\""),
        app.replace("libc.workspace = true", "libc = \"0.2\""),
    ] {
        assert_ne!(mutated, app);
        assert!(!rule_only_app_dev_edge(&lock, &mutated));
    }
}

#[test]
fn integrated_posture_refuses_a_missing_or_duplicated_other_approved_delta() {
    let sources = Sources::from_tree();
    let client = source_of("crates/i2pr-i2pcontrol-client/Cargo.toml");
    let app = source_of("crates/i2pr-app-proto/Cargo.toml");
    let with_edge = format!("{APP_LOCK_PREFIX}{APP_LOCK_EDGE}");
    for mutation in [
        sources.lock.replacen(&with_edge, APP_LOCK_PREFIX, 1),
        sources
            .lock
            .replacen(&with_edge, &format!("{with_edge}{APP_LOCK_EDGE}"), 1),
        sources.lock.replacen(PLAN676_LOCK_STANZA, "", 1),
        sources.lock.replacen(
            PLAN676_LOCK_STANZA,
            &format!("{PLAN676_LOCK_STANZA}{PLAN676_LOCK_STANZA}"),
            1,
        ),
    ] {
        assert_ne!(mutation, sources.lock);
        assert_eq!(
            rule_plan676_local_member_only(&sources.manifest, &mutation, &client),
            Some("workspace lock differs beyond the approved Plan 676 package")
        );
        assert!(!rule_only_app_dev_edge(&mutation, &app));
    }
}
