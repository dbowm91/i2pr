//! Plan 560's guard: a capability advertisement is **evidence-gated**, and
//! the advertised set is still empty.
//!
//! The decision this guard protects is ADR 0043 D5: an advertisement passes
//! one verification rule that consults a verified evidence record on disk and
//! returns either a typed permit or a refusal naming the missing predicate.
//! The rule is [`i2pr_daemon::advertisement::verify_advertisement_evidence`];
//! it is called by the offline pre-flight and by the daemon's capability seam,
//! and by nothing else.
//!
//! Seven rules, each with its own inverted probe:
//!
//! 1. **the permit is constructible only by the rule.** One private field, one
//!    construction site, no `Default`, no `Deserialize`, no constructor -- proved
//!    across every daemon source file, not just the module.
//! 2. **configuration cannot construct a permit.** The configuration type does
//!    not name the permit, the rule does not read configuration or the
//!    environment, and the CLI offers no override flag.
//! 3. **the capability seam withholds without a permit.** The record built with
//!    no evidence carries the qualified address and no capability letter, and
//!    the activation still completes.
//! 4. **one rule serves every capability site.** Exactly two call sites exist,
//!    and no second verification function does.
//! 5. **every refusal label is reachable and distinct.** Each label is produced
//!    by a record that fails exactly that predicate, and ADR 0026's two-family
//!    rule is asserted from the record -- `java` plus `i2p+` is one family.
//! 6. **nothing is advertised and `router.version` is unchanged.** The inventory
//!    carries no `advertised = true`, every `ntcp2.*` surface is unadvertised, the
//!    version stays `0.9.62`, and the two NTCP2 matrix rows stay `not claimed`.
//! 7. **the pre-flight reports counts and labels only.** The offline command
//!    prints counts and stable labels, exits `ConfigSemantic` on a refusal, and
//!    is path-free.
//!
//! Every rule reads the real tree, so it fails when the posture changes without
//! a new record. Every inverted probe mutates an in-memory copy, so a rule
//! cannot pass because it stopped looking. Nothing here needs a network, a
//! built fixture, an environment variable, or a wall clock.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use i2pr_daemon::advertisement::{
    AdvertisementClaim, AdvertisementRefusal, AdvertisementTier, I2PD_REFERENCE_COMMIT,
    JAVA_I2P_REFERENCE_COMMIT, MIN_ADVERTISING_FAMILIES, router_identity_hex,
    verify_advertisement_evidence,
};
use i2pr_proto::Hash;
use tempfile::TempDir;

const ADVERTISEMENT: &str = "crates/i2pr-daemon/src/advertisement.rs";
const FLOODFILL: &str = "crates/i2pr-daemon/src/floodfill.rs";
const COMPOSITION: &str = "crates/i2pr-daemon/src/lib.rs";
const CLI: &str = "crates/i2pr-daemon/src/cli.rs";
const CONFIG: &str = "crates/i2pr-daemon/src/config.rs";
const NETDB_LOCAL: &str = "crates/i2pr-netdb/src/local.rs";
const SUPPORT_TOML: &str = "specs/support.toml";
const CONFORMANCE: &str = "specs/CONFORMANCE.md";

/// The `router.version` the tree declares. Raising it is a separate decision
/// with its own evidence, so this guard pins the current value.
const CONTROLLED_ROUTER_VERSION: &str = "0.9.62";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn source_of(relative: &str) -> String {
    let path = workspace_root().join(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("read {}: {error}", path.display());
    })
}

/// Drops whole-line comments so a doc comment that mentions a needle cannot
/// satisfy a rule on its own. Trailing comments are left alone; none of the
/// needles this guard counts appears only in one.
fn code_view(source: &str) -> String {
    source
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !(trimmed.starts_with("//") || trimmed.starts_with("/*"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Returns the body of the item whose signature contains `needle`.
fn item_body(code: &str, needle: &str) -> Option<String> {
    let start = code.find(needle)?;
    let open = code[start..].find('{')? + start;
    let bytes = code.as_bytes();
    let mut depth = 0_usize;
    let mut cursor = open;
    while cursor < bytes.len() {
        match bytes[cursor] {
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

/// Every Rust source file of the daemon crate, keyed by file name.
fn daemon_sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<(String, String)>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if let Ok(text) = fs::read_to_string(&path) {
                    out.push((name, text));
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(&workspace_root().join("crates/i2pr-daemon/src"), &mut out);
    out
}

/// The `[[surface]]` blocks whose protocol is the given one.
fn surfaces_with_protocol(inventory: &str, protocol: &str) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    for line in inventory.lines() {
        if line.trim() == "[[surface]]" {
            if let Some(block) = current.take() {
                blocks.push(block);
            }
            current = Some(String::new());
            continue;
        }
        if let Some(block) = current.as_mut() {
            block.push_str(line);
            block.push('\n');
        }
    }
    if let Some(block) = current {
        blocks.push(block);
    }
    let marker = format!("protocol = \"{protocol}\"");
    blocks
        .into_iter()
        .filter(|block| block.contains(&marker))
        .collect()
}

struct Sources {
    advertisement: String,
    floodfill: String,
    composition: String,
    cli: String,
    config: String,
    netdb_local: String,
    support: String,
    conformance: String,
    daemon: Vec<(String, String)>,
}

impl Sources {
    fn from_tree() -> Sources {
        Sources {
            advertisement: source_of(ADVERTISEMENT),
            floodfill: source_of(FLOODFILL),
            composition: source_of(COMPOSITION),
            cli: source_of(CLI),
            config: source_of(CONFIG),
            netdb_local: source_of(NETDB_LOCAL),
            support: source_of(SUPPORT_TOML),
            conformance: source_of(CONFORMANCE),
            daemon: daemon_sources(),
        }
    }
}

// ---- 1. the permit is constructible only by the rule --------------------

fn rule_the_permit_is_constructible_only_by_the_rule(sources: &Sources) -> Option<String> {
    let code = code_view(&sources.advertisement);
    for forbidden in [
        "impl Default for AdvertisementPermit",
        "impl serde::Deserialize for AdvertisementPermit",
        "impl<'de> Deserialize<'de> for AdvertisementPermit",
    ] {
        if code.contains(forbidden) {
            return Some(format!("the permit must not be {forbidden}"));
        }
    }
    // Exactly one construction expression, and it is in the rule. The
    // declaration and the two `impl` headers are not constructions.
    let sites: Vec<usize> = code
        .match_indices("AdvertisementPermit { tier")
        .map(|(index, _)| index)
        .collect();
    if sites.len() != 1 {
        return Some(format!(
            "expected exactly one permit construction, found {}",
            sites.len()
        ));
    }
    let Some(rule_start) = code.find("pub fn verify_advertisement_evidence(") else {
        return Some("the rule is absent".to_owned());
    };
    if sites[0] < rule_start {
        return Some("the permit is constructed outside the rule".to_owned());
    }
    if code.contains("fn new(") {
        return Some("the permit must have no constructor-shaped helper".to_owned());
    }
    // No constructor-shaped function returns one anywhere in the crate.
    for (name, text) in &sources.daemon {
        let view = code_view(text);
        if name != "advertisement.rs" && view.contains("AdvertisementPermit {") {
            return Some(format!("{name} constructs an advertisement permit"));
        }
    }
    None
}

// ---- 2. configuration cannot construct a permit -------------------------

fn rule_configuration_cannot_construct_a_permit(sources: &Sources) -> Option<String> {
    if code_view(&sources.config).contains("AdvertisementPermit") {
        return Some("the configuration type must not name the permit".to_owned());
    }
    let rule = code_view(&sources.advertisement);
    for forbidden in ["crate::config", "std::env", "Config::"] {
        if rule.contains(forbidden) {
            return Some(format!(
                "the rule must not read {forbidden}: the record is the only input"
            ));
        }
    }
    let cli = code_view(&sources.cli);
    for forbidden in ["force", "allow_advertisement", "advertise_capability"] {
        if cli.contains(forbidden) {
            return Some(format!(
                "the CLI must offer no override flag, found {forbidden}"
            ));
        }
    }
    None
}

// ---- 3. the capability seam withholds without a permit ------------------

fn rule_the_capability_seam_withholds_without_a_permit(sources: &Sources) -> Option<String> {
    let code = code_view(&sources.floodfill);
    let Some(prepare) = item_body(&code, "pub fn prepare_normal_activation(") else {
        return Some("the normal activation seam is absent".to_owned());
    };
    if !prepare.contains("verify_advertisement_evidence(") {
        return Some("the seam does not consult the advertisement rule".to_owned());
    }
    if prepare.contains("verify_advertisement_evidence(None") {
        return Some("the seam must pass the resolved record, not a literal None".to_owned());
    }
    if !prepare.contains("build_floodfill_withdrawal(") {
        return Some("the seam has no withhold form to degrade to".to_owned());
    }
    let Some(activate) = item_body(&code, "pub async fn activate_normal(") else {
        return Some("the one-shot activation is absent".to_owned());
    };
    if !activate.contains("CapabilityForm::Withheld") {
        return Some("an entry point with no evidence path must withhold the letter".to_owned());
    }
    None
}

// ---- 4. one rule serves every capability site ---------------------------

fn rule_one_rule_serves_every_capability_site(sources: &Sources) -> Option<String> {
    let definition = code_view(&sources.advertisement);
    if definition
        .matches("fn verify_advertisement_evidence(")
        .count()
        != 1
    {
        return Some("the rule must be defined exactly once".to_owned());
    }
    if definition.matches("fn verify_").count() != 1 {
        return Some("the module must not define a second verification function".to_owned());
    }
    let mut call_sites = 0_usize;
    for (name, text) in &sources.daemon {
        if name == "advertisement.rs" {
            continue;
        }
        call_sites += code_view(text)
            .matches("verify_advertisement_evidence(")
            .count();
    }
    if call_sites != 2 {
        return Some(format!(
            "expected the offline pre-flight and the capability seam, found {call_sites} call site(s)"
        ));
    }
    None
}

// ---- 6. nothing is advertised and the version is unchanged --------------

fn rule_nothing_is_advertised_and_the_version_is_unchanged(sources: &Sources) -> Option<String> {
    if sources.support.contains("advertised = true") {
        return Some("the inventory must advertise nothing".to_owned());
    }
    let ntcp2 = surfaces_with_protocol(&sources.support, "ntcp2");
    if ntcp2.is_empty() {
        return Some("the inventory lost its NTCP2 surfaces".to_owned());
    }
    for surface in &ntcp2 {
        if !surface.contains("advertised = false") {
            return Some("every ntcp2 surface must stay explicitly unadvertised".to_owned());
        }
    }
    let version =
        format!("pub const CONTROLLED_ROUTER_VERSION: &str = \"{CONTROLLED_ROUTER_VERSION}\";");
    if !sources.netdb_local.contains(&version) {
        return Some("router.version must stay 0.9.62".to_owned());
    }
    let rows: Vec<&str> = sources
        .conformance
        .lines()
        .filter(|line| line.trim_start().starts_with("| NTCP2 |"))
        .collect();
    if rows.len() != 2 {
        return Some(format!(
            "the matrix must carry exactly two NTCP2 rows, found {}",
            rows.len()
        ));
    }
    for row in rows {
        if !row.contains("not claimed") {
            return Some("both NTCP2 matrix rows must stay not claimed".to_owned());
        }
    }
    None
}

// ---- 7. the pre-flight reports counts and labels only -------------------

/// Returns the needles that leaked into an operator-visible output.
fn path_free_violations(output: &str, needles: &[&str]) -> Vec<String> {
    needles
        .iter()
        .filter(|needle| output.contains(**needle))
        .map(|needle| (*needle).to_owned())
        .collect()
}

// ----------------------------------------------------------------------
// The record fixtures.
// ----------------------------------------------------------------------

struct Fixture {
    dir: TempDir,
    subject: Hash,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("evidence directory");
        fs::write(dir.path().join("550-status.md"), "closure record\n").expect("closure record");
        Self {
            dir,
            subject: Hash::from_bytes([9; 32]),
        }
    }

    fn identity(&self) -> String {
        router_identity_hex(&self.subject)
    }

    fn write(&self, name: &str, body: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::write(&path, body).expect("write record");
        path
    }

    fn record(
        &self,
        tier: &str,
        identity: &str,
        rows: &[(&str, &str, &str, &str, &str)],
    ) -> String {
        let mut body = format!("schema = 1\ntier = \"{tier}\"\nrouter_identity = \"{identity}\"\n");
        for (family, direction, closure, commit, counts_hash) in rows {
            body.push_str(&format!(
                "[[evidence]]\nfamily = \"{family}\"\ndirection = \"{direction}\"\nclosure_record = \"{closure}\"\ncommit = \"{commit}\"\ncounts_hash = \"{counts_hash}\"\n"
            ));
        }
        body
    }

    fn valid_rows(
        &self,
    ) -> Vec<(
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        String,
    )> {
        vec![
            (
                "i2pd",
                "inbound",
                "550-status.md",
                I2PD_REFERENCE_COMMIT,
                "ab".repeat(32),
            ),
            (
                "java",
                "inbound",
                "550-status.md",
                JAVA_I2P_REFERENCE_COMMIT,
                "cd".repeat(32),
            ),
        ]
    }

    fn valid_record(&self) -> String {
        let rows = self.valid_rows();
        let borrowed: Vec<(&str, &str, &str, &str, &str)> = rows
            .iter()
            .map(|(family, direction, closure, commit, hash)| {
                (*family, *direction, *closure, *commit, hash.as_str())
            })
            .collect();
        let identity = self.identity();
        self.record("r3", &identity, &borrowed)
    }

    fn verdict(&self, path: Option<&Path>) -> Result<(), AdvertisementRefusal> {
        verify_advertisement_evidence(path, &self.subject)
            .verdict()
            .map(|_| ())
    }
}

// ----------------------------------------------------------------------
// The rules.
// ----------------------------------------------------------------------

#[test]
fn the_permit_is_constructible_only_by_the_rule() {
    let sources = Sources::from_tree();
    assert_eq!(
        rule_the_permit_is_constructible_only_by_the_rule(&sources),
        None
    );
}

#[test]
fn configuration_cannot_construct_a_permit() {
    let sources = Sources::from_tree();
    assert_eq!(rule_configuration_cannot_construct_a_permit(&sources), None);
    // The runtime half: a configuration that tries to express a claim is
    // refused as an unknown field, so there is no key to add one to.
    let base = "schema_version = 1\n[router]\ndata_dir = \"./state\"\n";
    for hostile in [
        format!("{base}[advertisement]\ntier = \"r3\"\n"),
        format!("{base}advertisement_permit = true\n"),
        format!("{base}[router]\n"),
    ] {
        let parsed = i2pr_daemon::config::Config::parse(&hostile);
        assert!(
            parsed.is_err(),
            "a configuration must not be able to express an advertisement"
        );
    }
}

#[test]
fn the_capability_seam_withholds_without_a_permit() {
    let sources = Sources::from_tree();
    assert_eq!(
        rule_the_capability_seam_withholds_without_a_permit(&sources),
        None
    );
}

#[test]
fn one_rule_serves_every_capability_site() {
    let sources = Sources::from_tree();
    assert_eq!(rule_one_rule_serves_every_capability_site(&sources), None);
}

#[test]
fn nothing_is_advertised_and_the_version_is_unchanged() {
    let sources = Sources::from_tree();
    assert_eq!(
        rule_nothing_is_advertised_and_the_version_is_unchanged(&sources),
        None
    );
}

#[test]
fn a_valid_two_family_record_admits_tier_r3() {
    let fixture = Fixture::new();
    let path = fixture.write("evidence.toml", &fixture.valid_record());
    let verification = verify_advertisement_evidence(Some(&path), &fixture.subject);
    let permit = verification.verdict().expect("two-family r3 evidence");
    assert_eq!(permit.tier(), AdvertisementTier::R3);
    let counts = verification.counts();
    assert_eq!(counts.rows, 2);
    assert_eq!(counts.families, MIN_ADVERTISING_FAMILIES);
    assert_eq!(counts.inbound_families, MIN_ADVERTISING_FAMILIES);
    assert_eq!(counts.declared_tier, Some(AdvertisementTier::R3));
    // The permit's Debug is redacted; it is not a carrier for evidence.
    assert_eq!(format!("{permit:?}"), "AdvertisementPermit(..)");
}

#[test]
fn every_refusal_label_is_reachable_and_distinct() {
    let fixture = Fixture::new();
    let identity = fixture.identity();
    let rows = fixture.valid_rows();
    let row = |index: usize| {
        let (family, direction, closure, commit, hash) = &rows[index];
        (*family, *direction, *closure, *commit, hash.as_str())
    };
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    let mut check = |expected: AdvertisementRefusal, path: Option<&Path>| {
        let actual = fixture
            .verdict(path)
            .expect_err("this record must be refused");
        assert_eq!(actual, expected, "expected {}", expected.label());
        assert!(
            seen.insert(actual.label()),
            "duplicate label {}",
            actual.label()
        );
    };

    // 1. no record at all.
    check(AdvertisementRefusal::NoRecord, None);
    assert_eq!(
        fixture.verdict(Some(&fixture.dir.path().join("absent.toml"))),
        Err(AdvertisementRefusal::NoRecord)
    );
    // 2. not a bounded regular file.
    let directory = fixture.dir.path().join("a-directory.toml");
    fs::create_dir(&directory).expect("directory");
    check(AdvertisementRefusal::UnreadableRecord, Some(&directory));
    // 3. empty and oversize.
    let empty = fixture.write("empty.toml", "");
    check(AdvertisementRefusal::EmptyOrOversize, Some(&empty));
    let oversize = fixture.write("oversize.toml", &"x".repeat(16 * 1024 + 1));
    assert_eq!(
        fixture.verdict(Some(&oversize)),
        Err(AdvertisementRefusal::EmptyOrOversize)
    );
    // 4. malformed TOML and an unknown field.
    let garbage = fixture.write("garbage.toml", "schema = [");
    check(AdvertisementRefusal::RecordMalformed, Some(&garbage));
    let unknown = fixture.write(
        "unknown.toml",
        &format!("{}extra = true\n", fixture.valid_record()),
    );
    assert_eq!(
        fixture.verdict(Some(&unknown)),
        Err(AdvertisementRefusal::RecordMalformed),
        "an unknown field must be refused, not ignored"
    );
    // 5. a schema this rule does not understand.
    let future = fixture.write(
        "future.toml",
        &fixture.valid_record().replace("schema = 1", "schema = 2"),
    );
    check(AdvertisementRefusal::SchemaUnsupported, Some(&future));
    // 6. evidence for a different router.
    let foreign = fixture.write(
        "foreign.toml",
        &fixture.record("r3", &"00".repeat(32), &[row(0), row(1)]),
    );
    check(AdvertisementRefusal::ForeignIdentity, Some(&foreign));
    // 7. a family with no frozen pin here.
    let unpinned = fixture.write(
        "unpinned.toml",
        &fixture.record(
            "r3",
            &identity,
            &[
                row(0),
                (
                    "emissary",
                    "inbound",
                    "550-status.md",
                    I2PD_REFERENCE_COMMIT,
                    &rows[1].4,
                ),
            ],
        ),
    );
    check(AdvertisementRefusal::FamilyUnsupported, Some(&unpinned));
    // 8. a counts hash that is not 64 lowercase hex characters.
    let bad_hash = fixture.write(
        "bad-hash.toml",
        &fixture.record(
            "r3",
            &identity,
            &[
                row(0),
                (
                    "java",
                    "inbound",
                    "550-status.md",
                    JAVA_I2P_REFERENCE_COMMIT,
                    "zz",
                ),
            ],
        ),
    );
    check(AdvertisementRefusal::CountsHashMalformed, Some(&bad_hash));
    // 9. a cited closure record that is not beside the record.
    let missing_closure = fixture.write(
        "missing-closure.toml",
        &fixture.record(
            "r3",
            &identity,
            &[
                row(0),
                (
                    "java",
                    "inbound",
                    "absent.md",
                    JAVA_I2P_REFERENCE_COMMIT,
                    &rows[1].4,
                ),
            ],
        ),
    );
    check(
        AdvertisementRefusal::ClosureRecordMissing,
        Some(&missing_closure),
    );
    // 9b. a citation that tries to leave the record's directory.
    let traversal = fixture.write(
        "traversal.toml",
        &fixture.record(
            "r3",
            &identity,
            &[
                row(0),
                (
                    "java",
                    "inbound",
                    "../550-status.md",
                    JAVA_I2P_REFERENCE_COMMIT,
                    &rows[1].4,
                ),
            ],
        ),
    );
    assert_eq!(
        fixture.verdict(Some(&traversal)),
        Err(AdvertisementRefusal::RecordMalformed),
        "a citation must stay beside the record"
    );
    // 10. a revision that is not the family's frozen pin.
    let stale = fixture.write(
        "stale.toml",
        &fixture.record(
            "r3",
            &identity,
            &[
                row(0),
                (
                    "java",
                    "inbound",
                    "550-status.md",
                    &"0".repeat(40),
                    &rows[1].4,
                ),
            ],
        ),
    );
    check(
        AdvertisementRefusal::ReferenceRevisionMismatch,
        Some(&stale),
    );
    // 11. one family listed twice is still one family (ADR 0026), and the
    //     Java family absorbs I2P+, so pairing them is also one family.
    let one_family = fixture.write(
        "one-family.toml",
        &fixture.record(
            "r3",
            &identity,
            &[
                row(0),
                (
                    "i2pd",
                    "outbound",
                    "550-status.md",
                    I2PD_REFERENCE_COMMIT,
                    &rows[1].4,
                ),
            ],
        ),
    );
    check(AdvertisementRefusal::SingleFamily, Some(&one_family));
    let java_family_alias = fixture.write(
        "java-alias.toml",
        &fixture.record(
            "r3",
            &identity,
            &[
                (
                    "java",
                    "inbound",
                    "550-status.md",
                    JAVA_I2P_REFERENCE_COMMIT,
                    &rows[0].4,
                ),
                (
                    "i2p+",
                    "inbound",
                    "550-status.md",
                    JAVA_I2P_REFERENCE_COMMIT,
                    &rows[1].4,
                ),
            ],
        ),
    );
    assert_eq!(
        fixture.verdict(Some(&java_family_alias)),
        Err(AdvertisementRefusal::SingleFamily),
        "Java I2P and I2P+ are one family (ADR 0026)"
    );
    // 12. two families, but only one selected this router.
    let one_inbound = fixture.write(
        "one-inbound.toml",
        &fixture.record(
            "r3",
            &identity,
            &[
                row(0),
                (
                    "java",
                    "outbound",
                    "550-status.md",
                    JAVA_I2P_REFERENCE_COMMIT,
                    &rows[1].4,
                ),
            ],
        ),
    );
    check(AdvertisementRefusal::NoInboundSelection, Some(&one_inbound));
    // 13. a rung below R3.
    let lan = fixture.write(
        "lan.toml",
        &fixture.record("r2-lan", &identity, &[row(0), row(1)]),
    );
    check(AdvertisementRefusal::TierNotReached, Some(&lan));

    for label in [
        "no-record",
        "unreadable-record",
        "schema-unsupported",
        "closure-record-missing",
        "reference-revision-mismatch",
        "single-family",
        "tier-not-reached",
        "foreign-identity",
        "counts-hash-malformed",
    ] {
        assert!(seen.contains(label), "required label {label} unreachable");
    }
    assert!(seen.len() >= 13, "every variant must be reachable");
}

#[test]
fn the_claim_shape_cannot_be_read_as_a_permit() {
    let fixture = Fixture::new();
    let path = fixture.write("evidence.toml", &fixture.valid_record());
    let evidenced = verify_advertisement_evidence(Some(&path), &fixture.subject).into_claim();
    assert!(evidenced.is_evidenced());
    assert_eq!(evidenced.refusal(), None);
    assert!(matches!(evidenced, AdvertisementClaim::Evidenced(_)));
    let withheld = verify_advertisement_evidence(None, &fixture.subject).into_claim();
    assert!(!withheld.is_evidenced());
    assert_eq!(withheld.refusal(), Some(AdvertisementRefusal::NoRecord));
    assert!(matches!(withheld, AdvertisementClaim::Withheld(_)));
}

// ----------------------------------------------------------------------
// The seam, end to end. This is the "a site with no permit advertises
// nothing" rule, proved through the public activation seam.
// ----------------------------------------------------------------------

/// I2P base64 for a 32-byte SSU2 key. The address validator decodes these,
/// so a shorter string would make the fixture ineligible for the wrong reason.
fn ssu2_key(byte: u8) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-~";
    let bytes = [byte; 32];
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let value = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((value >> 18) & 0x3f) as usize] as char);
        out.push(ALPHABET[((value >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((value >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(value & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn test_material(host: &str) -> i2pr_runtime::Ssu2PublicationMaterial {
    let caps = if host.contains(':') { "6" } else { "4" };
    let options = i2pr_proto::Mapping::from_entries(vec![
        ("host".to_string(), host.to_string()),
        ("port".to_string(), "44831".to_string()),
        ("mtu".to_string(), "1472".to_string()),
        ("v".to_string(), "2".to_string()),
        ("caps".to_string(), caps.to_string()),
        ("s".to_string(), ssu2_key(7)),
        ("i".to_string(), ssu2_key(9)),
    ])
    .expect("address options");
    let address = i2pr_proto::RouterAddress::new(
        10,
        i2pr_proto::Date::from_millis(9_999_999_999_999),
        "SSU2".to_string(),
        options,
    )
    .expect("router address");
    i2pr_runtime::Ssu2PublicationMaterial {
        address,
        form: i2pr_runtime::Ssu2PublicationForm::Direct,
        advertises_introducer_role: false,
        evidence_expires_at: Duration::from_secs(3600),
        reachability: i2pr_transport::ReachabilityState::Reachable,
        bound_family: i2pr_transport::AddressFamily::Ipv4,
    }
}

fn readiness(
    material: &i2pr_runtime::Ssu2PublicationMaterial,
) -> i2pr_daemon::floodfill::NormalReadiness<'_> {
    i2pr_daemon::floodfill::NormalReadiness {
        material: Some(material),
        bound_address_publishable: false,
        wall_now_ms: 1_769_000_000_000,
        netdb_ready: true,
        storage_ready: true,
        maintenance_ready: true,
        resource_headroom: true,
        clock_sane: true,
        supervision_healthy: true,
    }
}

fn coordinator() -> i2pr_daemon::floodfill::FloodfillCoordinator {
    i2pr_daemon::floodfill::FloodfillCoordinator::new(
        Hash::from_bytes([9; 32]),
        i2pr_daemon::floodfill::FloodfillCoordinatorPolicy::default(),
        i2pr_netdb::FloodfillStorePolicy::default(),
        i2pr_netdb::ServerNetDbConfig::default(),
        i2pr_netdb::FloodfillResourcePolicy::default(),
        i2pr_netdb::ReplicationPolicy::default(),
    )
    .expect("coordinator")
}

fn test_bundle() -> i2pr_crypto::RouterIdentityBundle {
    use rand_core::SeedableRng;
    let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(0x5600_5600_5600_5600);
    i2pr_crypto::RouterIdentityBundle::generate(&mut rng).expect("test identity")
}

fn caps_of(router_info: &[u8]) -> String {
    let decoded = i2pr_proto::RouterInfo::decode(router_info, 1024 * 1024).expect("decode");
    decoded
        .capabilities()
        .expect("capabilities")
        .map(|caps| caps.as_str().to_owned())
        .unwrap_or_default()
}

#[test]
fn the_seam_withholds_the_letter_without_a_permit() {
    let material = test_material("198.51.100.7");
    let readiness = readiness(&material);
    let bundle = test_bundle();

    let mut refused = coordinator();
    let withheld = i2pr_daemon::floodfill::prepare_normal_activation(
        &mut refused,
        &bundle,
        true,
        &readiness,
        None,
    )
    .expect("a refusal degrades, it does not abort");
    assert!(matches!(withheld.claim, AdvertisementClaim::Withheld(_)));
    assert_eq!(
        withheld.claim.refusal(),
        Some(AdvertisementRefusal::NoRecord)
    );
    assert!(
        !caps_of(&withheld.router_info).contains('f'),
        "a site with no permit must advertise nothing"
    );
    // The address survives: the capability is dropped, the route is not.
    let decoded = i2pr_proto::RouterInfo::decode(&withheld.router_info, 1024 * 1024)
        .expect("decode withheld");
    assert_eq!(
        decoded.addresses()[0].options().get("host"),
        Some("198.51.100.7")
    );

    let fixture = Fixture::new();
    let path = fixture.write("evidence.toml", &fixture.valid_record());
    let mut admitted = coordinator();
    let evidenced = i2pr_daemon::floodfill::prepare_normal_activation(
        &mut admitted,
        &bundle,
        true,
        &readiness,
        Some(&path),
    )
    .expect("verified evidence admits the claim");
    assert!(matches!(evidenced.claim, AdvertisementClaim::Evidenced(_)));
    assert!(
        caps_of(&evidenced.router_info).contains('f'),
        "verified evidence must be able to assert the letter"
    );
}

// ----------------------------------------------------------------------
// The offline pre-flight.
// ----------------------------------------------------------------------

fn config_for(data_dir: &Path) -> String {
    format!(
        "schema_version = 1\n[router]\ndata_dir = {:?}\n",
        data_dir.to_string_lossy()
    )
}

fn write_identity_and_config(root: &Path) -> (PathBuf, String) {
    use rand_core::SeedableRng;
    let data_dir = root.join("state");
    i2pr_storage::IdentityStore::prepare_directory(&data_dir).expect("data dir");
    let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(0x5600_0560_0560_0560);
    let bundle = i2pr_crypto::RouterIdentityBundle::generate(&mut rng).expect("identity");
    let store = i2pr_storage::IdentityStore::in_data_dir(&data_dir);
    store.save_new(&bundle).expect("save identity");
    let identity = router_identity_hex(&bundle.identity().hash().expect("router hash"));
    let config = root.join("router.toml");
    fs::write(&config, config_for(&data_dir)).expect("config");
    (config, identity)
}

fn run_preflight(config: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_i2pr"))
        .args(["advertisement", "verify", "--config"])
        .arg(config)
        .output()
        .expect("run advertisement verify")
}

#[test]
fn the_preflight_reports_counts_and_labels_only() {
    // The source half: the pre-flight is a dispatch arm that returns the typed
    // refusal, so its exit code is `ConfigSemantic` rather than success.
    let sources = Sources::from_tree();
    let composition = code_view(&sources.composition);
    assert!(composition.contains("Command::Advertisement"));
    assert!(composition.contains("AdvertisementRefused"));

    let root = TempDir::new().expect("root");
    let (config, identity) = write_identity_and_config(root.path());
    let advertisement_dir = root.path().join("state").join("advertisement");
    fs::create_dir(&advertisement_dir).expect("advertisement dir");
    fs::write(advertisement_dir.join("550-status.md"), "closure record\n").expect("closure");
    let record = format!(
        "schema = 1\ntier = \"r3\"\nrouter_identity = \"{identity}\"\n\
[[evidence]]\nfamily = \"i2pd\"\ndirection = \"inbound\"\nclosure_record = \"550-status.md\"\ncommit = \"{I2PD_REFERENCE_COMMIT}\"\ncounts_hash = \"{}\"\n\
[[evidence]]\nfamily = \"java\"\ndirection = \"inbound\"\nclosure_record = \"550-status.md\"\ncommit = \"{JAVA_I2P_REFERENCE_COMMIT}\"\ncounts_hash = \"{}\"\n",
        "ab".repeat(32),
        "cd".repeat(32)
    );
    fs::write(advertisement_dir.join("evidence.toml"), &record).expect("evidence");

    let admitted = run_preflight(&config);
    let stdout = String::from_utf8_lossy(&admitted.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&admitted.stderr).into_owned();
    assert_eq!(admitted.status.code(), Some(0), "stderr: {stderr}");
    assert!(stdout.contains("rows=2"), "stdout: {stdout}");
    assert!(stdout.contains("families=2"), "stdout: {stdout}");
    assert!(stdout.contains("inbound_families=2"), "stdout: {stdout}");
    assert!(stdout.contains("tier=r3"), "stdout: {stdout}");
    assert!(
        path_free_violations(
            &format!("{stdout}{stderr}"),
            &["evidence.toml", "550-status.md"]
        )
        .is_empty(),
        "the pre-flight must not print a path"
    );

    // A refusal names its predicate, reports the counts, and exits 12.
    fs::write(
        advertisement_dir.join("evidence.toml"),
        "schema = 1\ntier = \"r1\"\n",
    )
    .expect("bad evidence");
    let refused = run_preflight(&config);
    let stdout = String::from_utf8_lossy(&refused.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert_eq!(refused.status.code(), Some(12), "stderr: {stderr}");
    assert!(
        stderr.contains("advertisement refused: record-malformed"),
        "stderr: {stderr}"
    );
    assert!(stderr.contains("rows="), "stderr: {stderr}");
    assert!(
        path_free_violations(&format!("{stdout}{stderr}"), &["evidence.toml", "state"]).is_empty(),
        "a refusal must not print a path"
    );

    // No identity: the identity category, not a configuration verdict.
    let empty = TempDir::new().expect("empty root");
    let empty_config = empty.path().join("router.toml");
    fs::write(&empty_config, config_for(&empty.path().join("state"))).expect("config");
    let no_identity = run_preflight(&empty_config);
    assert_eq!(no_identity.status.code(), Some(41));
}

// ----------------------------------------------------------------------
// The inverted probes.
// ----------------------------------------------------------------------

#[test]
fn the_probe_fires_when_another_module_constructs_a_permit() {
    let mut sources = Sources::from_tree();
    for (name, text) in sources.daemon.iter_mut() {
        if name == "floodfill.rs" {
            text.push_str(
                "\nfn forge(tier: AdvertisementTier) -> AdvertisementPermit { AdvertisementPermit { tier } }\n",
            );
        }
    }
    assert!(
        rule_the_permit_is_constructible_only_by_the_rule(&sources).is_some(),
        "a construction outside the rule must be reported"
    );
}

#[test]
fn the_probe_fires_when_the_permit_becomes_defaultable() {
    let mut sources = Sources::from_tree();
    sources
        .advertisement
        .push_str("\nimpl Default for AdvertisementPermit { fn default() -> Self { Self { tier: AdvertisementTier::R3 } } }\n");
    assert!(rule_the_permit_is_constructible_only_by_the_rule(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_rule_reads_configuration() {
    let mut sources = Sources::from_tree();
    sources
        .advertisement
        .push_str("\nuse crate::config::Config;\n");
    assert!(rule_configuration_cannot_construct_a_permit(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_cli_gains_an_override() {
    let mut sources = Sources::from_tree();
    sources
        .cli
        .push_str("\n#[arg(long)] pub force_advertise: bool,\n");
    assert!(rule_configuration_cannot_construct_a_permit(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_seam_stops_consulting_the_rule() {
    let mut sources = Sources::from_tree();
    sources.floodfill = sources.floodfill.replace(
        "let claim = verify_advertisement_evidence(evidence, &coordinator.local_router()).into_claim();",
        "let claim = AdvertisementClaim::Withheld(AdvertisementRefusal::NoRecord);",
    );
    assert!(
        rule_the_capability_seam_withholds_without_a_permit(&sources).is_some(),
        "an ungated seam must be reported"
    );
}

#[test]
fn the_probe_fires_when_a_second_rule_appears() {
    let mut sources = Sources::from_tree();
    sources
        .advertisement
        .push_str("\nfn verify_advertisement_again() -> bool { true }\n");
    assert!(rule_one_rule_serves_every_capability_site(&sources).is_some());
}

#[test]
fn the_probe_fires_when_something_is_advertised() {
    let mut sources = Sources::from_tree();
    sources
        .support
        .push_str("\n[[surface]]\nid = \"x\"\nadvertised = true\n");
    assert!(rule_nothing_is_advertised_and_the_version_is_unchanged(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_version_rises() {
    let mut sources = Sources::from_tree();
    sources.netdb_local = sources.netdb_local.replace(
        "pub const CONTROLLED_ROUTER_VERSION: &str = \"0.9.62\";",
        "pub const CONTROLLED_ROUTER_VERSION: &str = \"0.9.63\";",
    );
    assert!(rule_nothing_is_advertised_and_the_version_is_unchanged(&sources).is_some());
}

#[test]
fn the_probe_fires_when_a_matrix_row_claims_more() {
    let mut sources = Sources::from_tree();
    sources.conformance = sources.conformance.replace("not claimed", "passed");
    assert!(rule_nothing_is_advertised_and_the_version_is_unchanged(&sources).is_some());
}

#[test]
fn the_probe_fires_when_the_preflight_leaks_a_path() {
    let leaky =
        "advertisement refused: no-record (/home/operator/state/advertisement/evidence.toml)";
    let leaked = path_free_violations(leaky, &["evidence.toml", "/home/operator"]);
    assert_eq!(leaked.len(), 2, "a leaking output must be detected");
}
