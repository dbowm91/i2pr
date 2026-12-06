//! The one rule by which this router may assert a capability.
//!
//! ADR 0043 D5 says an advertisement is **machine-gated, not a flag**: a
//! capability claim has to pass a single verification rule that consults a
//! verified evidence record on disk and returns either a typed permit or a
//! refusal naming the missing predicate. This module is that rule.
//!
//! The boundary it draws is narrow on purpose. A permit answers one question
//! -- *is there verified stock-peer evidence that this claim is real?* -- and
//! it is not an operator preference, a configuration value, or an inventory
//! flag. The router can be configured to request a role, to bind an address,
//! and to publish that address; none of those authorities lets it assert a
//! capability. Only a record this rule admitted does.
//!
//! Three consequences follow, and each is enforced here rather than asserted
//! in prose:
//!
//! - **The record lives beside the files it cites.** A cited closure record is
//!   resolved relative to the record's own directory, so an installed router
//!   verifies its own evidence without a repository checkout. A path that
//!   leaves that directory is malformed, not merely unusual.
//! - **The two-family rule is read from the record.** ADR 0026 requires two
//!   independent router families for a router-to-router claim, and it is the
//!   predicate most likely to be quietly weakened. `MIN_ADVERTISING_FAMILIES`
//!   is counted from distinct family identifiers -- Java I2P and I2P+ collapse
//!   to one family, as ADR 0026 says they must.
//! - **A refusal is a label, never a path or a payload.** The operator's
//!   pre-flight and the router's own log both print counts and stable labels
//!   only; no record path, key, hash or peer datum leaves this module.
//!
//! The rule is synchronous over a bounded file. It starts no task, timer or
//! channel and makes no network call, so it can run in the offline pre-flight
//! `i2pr advertisement verify` and in the daemon's capability seam alike.

use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use i2pr_proto::Hash;
use serde::Deserialize;

/// Directory, under the router's data directory, that holds the evidence
/// record and the closure records it cites.
///
/// The location is derived from the existing `router.data_dir` key rather than
/// from a new configuration key: Plan 560 adds no key that could grant an
/// advertisement, and a fixed sub-directory cannot be mistaken for one.
pub const ADVERTISEMENT_EVIDENCE_DIR: &str = "advertisement";

/// File name of the evidence record inside [`ADVERTISEMENT_EVIDENCE_DIR`].
pub const ADVERTISEMENT_EVIDENCE_FILE: &str = "evidence.toml";

/// The only record schema this rule understands.
///
/// A record declaring anything else is refused as `schema-unsupported` and is
/// never partially interpreted: a future schema must be taught to this rule by
/// a plan, not admitted by a parse that happens to succeed.
pub const ADVERTISEMENT_RECORD_SCHEMA: u32 = 1;

/// Byte ceiling for one evidence record.
///
/// A record is a short list of rows; sixteen kibibytes is far above any
/// truthful record and small enough that the pre-flight cannot be turned into
/// a file-reading primitive by pointing it at something larger.
pub const MAX_ADVERTISEMENT_EVIDENCE_BYTES: usize = 16 * 1024;

/// Maximum evidence rows one record may carry.
///
/// Two families times two directions, with room for a claim recorded
/// separately per direction. A longer record is malformed rather than
/// truncated.
pub const MAX_ADVERTISEMENT_EVIDENCE_ROWS: usize = 8;

/// Byte ceiling for a cited closure record.
///
/// The cited file is a repository document; the rule only needs to prove it
/// exists as a bounded regular file beside the record. The ceiling stops a
/// link to a disk image from being read into the router.
pub const MAX_ADVERTISEMENT_CLOSURE_RECORD_BYTES: u64 = 1024 * 1024;

/// Byte ceiling for one cited closure-record name.
pub const MAX_ADVERTISEMENT_CLOSURE_NAME_BYTES: usize = 128;

/// How many independent router families a capability claim requires.
///
/// ADR 0026: a router-to-router claim needs at least two independent families.
/// Java I2P and I2P+ are one family; i2pd is independent. This number is
/// counted from the record's distinct family identifiers, so a record that
/// lists the Java family twice cannot satisfy it.
pub const MIN_ADVERTISING_FAMILIES: usize = 2;

/// Frozen i2pd revision the evidence must cite.
///
/// These pins are the same ones `AGENTS.md` records for the external lanes.
/// They are constants, not configuration: a record that cites any other
/// revision is refused, because evidence produced against a different revision
/// is evidence about a different peer.
pub const I2PD_REFERENCE_COMMIT: &str = "635b013a612ff47278ef02acf8580a28e10e26c5";

/// Frozen Java I2P revision the evidence must cite.
pub const JAVA_I2P_REFERENCE_COMMIT: &str = "9134f808337b401e8e53c73734c81fab04280c9d";

/// Resolves the evidence-record path for one router data directory.
///
/// Both callers -- the offline pre-flight and the daemon's capability seam --
/// resolve the path through this function, so they cannot disagree about where
/// the record lives.
pub fn evidence_record_path(data_dir: &Path) -> PathBuf {
    data_dir
        .join(ADVERTISEMENT_EVIDENCE_DIR)
        .join(ADVERTISEMENT_EVIDENCE_FILE)
}

/// Renders a router hash the way an evidence record cites it.
///
/// The record's `router_identity` field binds the evidence to one router. It is
/// public data -- the hash other routers already see in this router's
/// RouterInfo -- and it is never printed by the pre-flight, which reports
/// counts and labels only.
pub fn router_identity_hex(reference: &Hash) -> String {
    let mut out = String::with_capacity(64);
    for byte in reference.as_bytes() {
        out.push(hex_digit(byte >> 4));
        out.push(hex_digit(byte & 0x0f));
    }
    out
}

const fn hex_digit(value: u8) -> char {
    match value {
        0..=9 => (b'0' + value) as char,
        _ => (b'a' + (value - 10)) as char,
    }
}

/// One rung of the ADR 0043 reach ladder.
///
/// The ladder is recorded in the evidence record so a refusal can say which
/// rung the evidence actually reached. Only [`AdvertisementTier::R3`] admits a
/// capability claim: R1 proves dialling, R2 proves addressability, and R3 is
/// the rung whose predicate is "a stock peer selected this router across two
/// independent families".
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdvertisementTier {
    /// The transport dialled a public peer.
    R1,
    /// A private-LAN address was published and confirmed.
    R2Lan,
    /// A globally routable address was published and confirmed.
    R2Public,
    /// A stock peer selected this router across two independent families.
    R3,
}

impl AdvertisementTier {
    /// Stable lowercase label used in records, logs and pre-flight output.
    pub const fn label(self) -> &'static str {
        match self {
            Self::R1 => "r1",
            Self::R2Lan => "r2-lan",
            Self::R2Public => "r2-public",
            Self::R3 => "r3",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "r1" => Some(Self::R1),
            "r2-lan" => Some(Self::R2Lan),
            "r2-public" => Some(Self::R2Public),
            "r3" => Some(Self::R3),
            _ => None,
        }
    }
}

impl fmt::Display for AdvertisementTier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// Typed reason a capability claim was not admitted.
///
/// One variant per unmet predicate, in the order the rule checks them. Every
/// label is stable, lowercase and operator-facing; none carries a path, a key,
/// a hash or a peer datum. A caller that logs a refusal logs the label and
/// nothing else.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdvertisementRefusal {
    /// No evidence record exists at the resolved path.
    NoRecord,
    /// The record exists but is a symlink, is not a regular file, or could not
    /// be read.
    UnreadableRecord,
    /// The record is empty or over [`MAX_ADVERTISEMENT_EVIDENCE_BYTES`].
    EmptyOrOversize,
    /// The record is not valid TOML for the declared schema: an unknown or
    /// missing field, a wrong type, an unknown direction, a malformed revision
    /// or an unusable closure-record name.
    RecordMalformed,
    /// The record declares a schema this rule does not understand.
    SchemaUnsupported,
    /// The record's `router_identity` is not this router.
    ForeignIdentity,
    /// A row names a router family that has no frozen reference pin here.
    FamilyUnsupported,
    /// A row's `counts_hash` is not 64 lowercase hexadecimal characters.
    CountsHashMalformed,
    /// A cited closure record does not exist as a bounded regular file beside
    /// the record.
    ClosureRecordMissing,
    /// A row cites a revision other than the family's frozen pin.
    ReferenceRevisionMismatch,
    /// Fewer than [`MIN_ADVERTISING_FAMILIES`] independent families are
    /// recorded (ADR 0026).
    SingleFamily,
    /// Fewer than [`MIN_ADVERTISING_FAMILIES`] families record a peer that
    /// selected this router, so no stock peer selected it in both families.
    NoInboundSelection,
    /// The record reached a rung below [`AdvertisementTier::R3`].
    TierNotReached,
}

impl AdvertisementRefusal {
    /// Stable lowercase label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::NoRecord => "no-record",
            Self::UnreadableRecord => "unreadable-record",
            Self::EmptyOrOversize => "empty-or-oversize",
            Self::RecordMalformed => "record-malformed",
            Self::SchemaUnsupported => "schema-unsupported",
            Self::ForeignIdentity => "foreign-identity",
            Self::FamilyUnsupported => "family-unsupported",
            Self::CountsHashMalformed => "counts-hash-malformed",
            Self::ClosureRecordMissing => "closure-record-missing",
            Self::ReferenceRevisionMismatch => "reference-revision-mismatch",
            Self::SingleFamily => "single-family",
            Self::NoInboundSelection => "no-inbound-selection",
            Self::TierNotReached => "tier-not-reached",
        }
    }
}

impl fmt::Display for AdvertisementRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// Proof that a verified evidence record admitted a capability claim.
///
/// The tier it satisfied is carried so a caller can report *what* was admitted
/// rather than merely that something was. The type is deliberately awkward to
/// forge:
///
/// - the field is private, and the only construction site in the crate is
///   [`verify_advertisement_evidence`];
/// - it is not `Default`, not `Deserialize`, and has no public constructor, so
///   no configuration value, environment variable or test helper can mint one;
/// - it is not `Copy` and not a unit struct, so a caller can only hold what the
///   rule handed it.
///
/// A permit is an in-memory answer for one evaluation. Nothing serializes it,
/// nothing caches it across a restart, and a deleted record demotes the claim
/// on the next evaluation because the rule runs again.
pub struct AdvertisementPermit {
    tier: AdvertisementTier,
}

impl AdvertisementPermit {
    /// The rung this permit satisfied. Always [`AdvertisementTier::R3`] under
    /// this rule; the accessor exists so a caller reports the admitted tier
    /// instead of assuming it.
    pub const fn tier(&self) -> AdvertisementTier {
        self.tier
    }
}

impl fmt::Debug for AdvertisementPermit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The tier is public data, but the permit is an authority token; the
        // house style for authority tokens is a redacted `Debug` so it can never
        // be printed as if it were evidence.
        formatter.write_str("AdvertisementPermit(..)")
    }
}

/// What a capability site is allowed to do with one evaluation's verdict.
///
/// The two arms are the whole policy: assert the letter, or withhold it and
/// carry the reason. A site that matches on this cannot accidentally advertise
/// on `None`, because there is no third arm in which it might.
#[derive(Debug)]
pub enum AdvertisementClaim {
    /// Verified evidence admitted the claim at this tier.
    Evidenced(AdvertisementPermit),
    /// No verified evidence: the record carries no capability letter.
    Withheld(AdvertisementRefusal),
}

impl AdvertisementClaim {
    /// True when a permit was issued.
    pub const fn is_evidenced(&self) -> bool {
        matches!(self, Self::Evidenced(_))
    }

    /// The refusal that withheld the claim, when there is one.
    pub const fn refusal(&self) -> Option<AdvertisementRefusal> {
        match self {
            Self::Evidenced(_) => None,
            Self::Withheld(refusal) => Some(*refusal),
        }
    }

    /// The issued permit, when there is one.
    pub const fn permit(&self) -> Option<&AdvertisementPermit> {
        match self {
            Self::Evidenced(permit) => Some(permit),
            Self::Withheld(_) => None,
        }
    }
}

/// Non-authoritative counts from one evaluation.
///
/// These exist so the offline pre-flight can report *how much* evidence was
/// examined without exposing what it said. They never decide anything: a
/// caller that reads them instead of the verdict has no authority to
/// advertise.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AdvertisementEvidenceCounts {
    /// Evidence rows the record carried.
    pub rows: usize,
    /// Distinct independent families the rows named.
    pub families: usize,
    /// Distinct families that recorded a peer which selected this router.
    pub inbound_families: usize,
    /// The rung the record declared, when it parsed far enough to say.
    pub declared_tier: Option<AdvertisementTier>,
}

/// One evaluation: the counts and the verdict.
///
/// The verdict is the authority and the counts are diagnostics, kept together
/// because they come from one read of one file. Splitting them would invite a
/// second parser, and a second parser is a second rule.
pub struct AdvertisementVerification {
    counts: AdvertisementEvidenceCounts,
    verdict: Result<AdvertisementPermit, AdvertisementRefusal>,
}

impl AdvertisementVerification {
    /// The verdict: a permit, or the first unmet predicate's label.
    pub fn verdict(&self) -> Result<&AdvertisementPermit, AdvertisementRefusal> {
        match &self.verdict {
            Ok(permit) => Ok(permit),
            Err(refusal) => Err(*refusal),
        }
    }

    /// The diagnostic counts from the same read.
    pub const fn counts(&self) -> AdvertisementEvidenceCounts {
        self.counts
    }

    /// The refusal that withheld the claim, when there is one.
    pub fn refusal(&self) -> Option<AdvertisementRefusal> {
        self.verdict.as_ref().err().copied()
    }

    /// Consumes the evaluation, yielding the permit if one was issued.
    pub fn into_permit(self) -> Option<AdvertisementPermit> {
        self.verdict.ok()
    }

    /// Consumes the evaluation as a caller's claim: the permit when one was
    /// issued, the refusal otherwise.
    ///
    /// Every capability site maps the verdict through this one method, so a
    /// caller cannot pair a permit with the wrong refusal or read a refusal as
    /// an empty advertisement permit.
    pub fn into_claim(self) -> AdvertisementClaim {
        match self.verdict {
            Ok(permit) => AdvertisementClaim::Evidenced(permit),
            Err(refusal) => AdvertisementClaim::Withheld(refusal),
        }
    }

    fn refused(counts: AdvertisementEvidenceCounts, refusal: AdvertisementRefusal) -> Self {
        Self {
            counts,
            verdict: Err(refusal),
        }
    }
}

/// The single verification rule.
///
/// Checks the predicates in a fixed order and returns the first refusal, or a
/// permit carrying the tier the record satisfied. Order matters for the
/// operator's remedy, so it is documented rather than incidental:
///
/// 1. the record exists ([`AdvertisementRefusal::NoRecord`]);
/// 2. it is a bounded regular file that can be read
///    ([`AdvertisementRefusal::UnreadableRecord`],
///    [`AdvertisementRefusal::EmptyOrOversize`]);
/// 3. it parses for its declared schema
///    ([`AdvertisementRefusal::RecordMalformed`],
///    [`AdvertisementRefusal::SchemaUnsupported`]);
/// 4. it is about this router ([`AdvertisementRefusal::ForeignIdentity`]);
/// 5. its rows are well formed: a pinned family, a known direction, a
///    well-formed revision and counts hash, a closure-record name that stays
///    beside the record ([`AdvertisementRefusal::FamilyUnsupported`],
///    [`AdvertisementRefusal::CountsHashMalformed`],
///    [`AdvertisementRefusal::RecordMalformed`]);
/// 6. each cited closure record exists
///    ([`AdvertisementRefusal::ClosureRecordMissing`]);
/// 7. each row cites the family's frozen revision
///    ([`AdvertisementRefusal::ReferenceRevisionMismatch`]);
/// 8. two independent families are recorded
///    ([`AdvertisementRefusal::SingleFamily`]);
/// 9. both families record a peer that selected this router
///    ([`AdvertisementRefusal::NoInboundSelection`]);
/// 10. the record reached R3 ([`AdvertisementRefusal::TierNotReached`]).
///
/// `record_path` is resolved by the caller through [`evidence_record_path`];
/// `None` means the caller has no resolved location and is treated exactly like
/// an absent record.
pub fn verify_advertisement_evidence(
    record_path: Option<&Path>,
    subject: &Hash,
) -> AdvertisementVerification {
    let mut counts = AdvertisementEvidenceCounts::default();
    let Some(path) = record_path else {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::NoRecord);
    };
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return AdvertisementVerification::refused(counts, AdvertisementRefusal::NoRecord);
        }
        Err(_) => {
            return AdvertisementVerification::refused(
                counts,
                AdvertisementRefusal::UnreadableRecord,
            );
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::UnreadableRecord);
    }
    if metadata.len() == 0 || metadata.len() > MAX_ADVERTISEMENT_EVIDENCE_BYTES as u64 {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::EmptyOrOversize);
    }
    let Ok(file) = fs::File::open(path) else {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::UnreadableRecord);
    };
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    if Read::take(file, (MAX_ADVERTISEMENT_EVIDENCE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::UnreadableRecord);
    }
    if bytes.is_empty() || bytes.len() > MAX_ADVERTISEMENT_EVIDENCE_BYTES {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::EmptyOrOversize);
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::RecordMalformed);
    };
    // The schema is read before the strict shape so that a record written for
    // a future schema is reported as such instead of as a malformed v1 record.
    match toml::from_str::<SchemaProbe>(text) {
        Ok(probe) if probe.schema == Some(ADVERTISEMENT_RECORD_SCHEMA) => {}
        Ok(_) => {
            return AdvertisementVerification::refused(
                counts,
                AdvertisementRefusal::SchemaUnsupported,
            );
        }
        Err(_) => {
            return AdvertisementVerification::refused(
                counts,
                AdvertisementRefusal::RecordMalformed,
            );
        }
    }
    // `deny_unknown_fields` is the exact-consumption half of the parse: a record
    // that carries a field this rule does not read is refused, so a key cannot
    // be added in the hope that something downstream honours it.
    let record: EvidenceRecord = match toml::from_str(text) {
        Ok(record) => record,
        Err(_) => {
            return AdvertisementVerification::refused(
                counts,
                AdvertisementRefusal::RecordMalformed,
            );
        }
    };
    if record.schema != ADVERTISEMENT_RECORD_SCHEMA {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::SchemaUnsupported);
    }
    if !is_lower_hex(&record.router_identity, 64) {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::RecordMalformed);
    }
    if record.router_identity != router_identity_hex(subject) {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::ForeignIdentity);
    }
    let Some(tier) = AdvertisementTier::parse(&record.tier) else {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::RecordMalformed);
    };
    counts.declared_tier = Some(tier);
    if record.evidence.is_empty() || record.evidence.len() > MAX_ADVERTISEMENT_EVIDENCE_ROWS {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::RecordMalformed);
    }
    counts.rows = record.evidence.len();
    let record_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut families: Vec<&'static str> = Vec::new();
    let mut inbound_families: Vec<&'static str> = Vec::new();
    for row in &record.evidence {
        let Some(family) = reference_family(&row.family) else {
            return AdvertisementVerification::refused(
                counts,
                AdvertisementRefusal::FamilyUnsupported,
            );
        };
        let inbound = match row.direction.as_str() {
            "inbound" => true,
            "outbound" => false,
            _ => {
                return AdvertisementVerification::refused(
                    counts,
                    AdvertisementRefusal::RecordMalformed,
                );
            }
        };
        if !is_lower_hex(&row.counts_hash, 64) {
            return AdvertisementVerification::refused(
                counts,
                AdvertisementRefusal::CountsHashMalformed,
            );
        }
        if !is_lower_hex(&row.commit, 40) {
            return AdvertisementVerification::refused(
                counts,
                AdvertisementRefusal::RecordMalformed,
            );
        }
        if !closure_name_is_bounded(&row.closure_record) {
            return AdvertisementVerification::refused(
                counts,
                AdvertisementRefusal::RecordMalformed,
            );
        }
        // Families are counted by identifier, never by row: a record that
        // names one family twice still has one family, and the Java aliases
        // collapse before they are counted (ADR 0026).
        if !families.contains(&family.id) {
            families.push(family.id);
        }
        if inbound && !inbound_families.contains(&family.id) {
            inbound_families.push(family.id);
        }
        counts.families = families.len();
        counts.inbound_families = inbound_families.len();
        if !closure_record_is_present(record_dir, &row.closure_record) {
            return AdvertisementVerification::refused(
                counts,
                AdvertisementRefusal::ClosureRecordMissing,
            );
        }
        if row.commit != family.commit {
            return AdvertisementVerification::refused(
                counts,
                AdvertisementRefusal::ReferenceRevisionMismatch,
            );
        }
    }
    if families.len() < MIN_ADVERTISING_FAMILIES {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::SingleFamily);
    }
    if inbound_families.len() < MIN_ADVERTISING_FAMILIES {
        return AdvertisementVerification::refused(
            counts,
            AdvertisementRefusal::NoInboundSelection,
        );
    }
    if tier != AdvertisementTier::R3 {
        return AdvertisementVerification::refused(counts, AdvertisementRefusal::TierNotReached);
    }
    AdvertisementVerification {
        counts,
        verdict: Ok(AdvertisementPermit { tier }),
    }
}

/// The `schema` field read before the strict shape parse.
#[derive(Deserialize)]
struct SchemaProbe {
    #[serde(default)]
    schema: Option<u32>,
}

/// The schema-1 record. Unknown fields are refused: the record is
/// exact-consumption input, not a bag of hints.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvidenceRecord {
    schema: u32,
    router_identity: String,
    tier: String,
    evidence: Vec<EvidenceRow>,
}

/// One family's evidence inside a schema-1 record.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvidenceRow {
    family: String,
    direction: String,
    closure_record: String,
    commit: String,
    counts_hash: String,
}

/// One family with a frozen reference pin.
struct ReferenceFamily {
    id: &'static str,
    commit: &'static str,
}

const I2PD: ReferenceFamily = ReferenceFamily {
    id: "i2pd",
    commit: I2PD_REFERENCE_COMMIT,
};

const JAVA: ReferenceFamily = ReferenceFamily {
    id: "java",
    commit: JAVA_I2P_REFERENCE_COMMIT,
};

/// Maps a record's family identifier to its pinned family.
///
/// ADR 0026 puts Java I2P and I2P+ in **one** family, so both spellings
/// collapse to `java`; a record that pairs them has one family, not two.
/// Emissary and go-i2p have no frozen pin in this tree, so they are not
/// representable in schema 1 rather than being admitted unpinned.
fn reference_family(value: &str) -> Option<&'static ReferenceFamily> {
    match value {
        "i2pd" => Some(&I2PD),
        "java" | "i2p+" => Some(&JAVA),
        _ => None,
    }
}

/// True when `value` is exactly `width` lowercase hexadecimal characters.
fn is_lower_hex(value: &str, width: usize) -> bool {
    value.len() == width
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// True when a cited closure-record name stays beside the record.
///
/// A citation is one file name, not a path: an absolute path, a directory
/// component, `..`, or a leading dot would let the record point at something
/// other than its own directory, which is precisely the property that lets an
/// installed router verify evidence without a checkout.
fn closure_name_is_bounded(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ADVERTISEMENT_CLOSURE_NAME_BYTES
        && name != "."
        && name != ".."
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

/// True when the cited record exists as a bounded regular file beside the
/// evidence record.
///
/// Presence is checked, not content: the closure record is the operator's
/// audit trail, and this rule's job is to prove the citation resolves. Its
/// bytes never enter the router and never reach a log.
fn closure_record_is_present(record_dir: &Path, name: &str) -> bool {
    let path = record_dir.join(name);
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            !metadata.file_type().is_symlink()
                && metadata.is_file()
                && metadata.len() > 0
                && metadata.len() <= MAX_ADVERTISEMENT_CLOSURE_RECORD_BYTES
        }
        Err(_) => false,
    }
}
