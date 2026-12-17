//! Deterministic SSU2 RouterInfo address-publication snapshots.
//!
//! This module builds validated SSU2 address-publication material from
//! a reachability snapshot — never from mutable packet/session state.
//! Inputs:
//!
//! ```text
//! static SSU2 public key
//! intro key
//! version = 2
//! validated local/configured endpoint
//! reachability state
//! MTU/caps
//! introducer list (empty until validated introducers exist)
//! ```
//!
//! Rules enforced here:
//!
//! - private static/intro key material is never an input: only the
//!   public 32-byte values are accepted;
//! - direct host/port appears only when the reachability snapshot says
//!   `Reachable` and the policy explicitly opts into direct publication;
//! - the firewalled form never fabricates a direct address (it emits
//!   the unpublished static-only form while introducers are absent);
//! - introducers are included only when the policy explicitly allows
//!   validated introducers (the policy denies non-empty lists by
//!   default rather than silently dropping them);
//! - an address that publishes introducers omits host/port and carries
//!   the family capability the specification demands alongside them;
//! - output option entries are canonical (sorted by key) and
//!   deterministic for identical inputs;
//! - the snapshot carries the evidence expiry: publication must
//!   withdraw once the underlying reachability evidence expires;
//! - building a snapshot never publishes anything: actual network
//!   publication stays disabled in production (the daemon `[ssu2]`
//!   surface rejects advertisement; activation is a separate step).
//!
//! No sockets, no Tokio, no NetDB mutation, no async.

use std::fmt;

use i2pr_transport::{ReachabilitySnapshot, ReachabilityState};
use thiserror::Error;

use crate::address::{
    IntroKey as AddressIntroKey, Ssu2AddressClass, Ssu2Capabilities, Ssu2Endpoint, Ssu2Introducer,
    Ssu2RouterAddress, StaticPublicKey, encode_i2p_base64, pq_wire_for_mtu,
};
use crate::constants;

/// Publication policy for one snapshot build.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PublicationPolicy {
    allow_direct: bool,
    allow_introducers: bool,
    allow_pq_hybrid: bool,
}

impl PublicationPolicy {
    /// Builds an explicit publication policy.
    ///
    /// `allow_direct` opts into direct host/port publication (the
    /// default denial keeps advertisement off); `allow_introducers` opts
    /// into publishing validated introducer groups (the policy denies
    /// non-empty lists by default).
    pub const fn new(allow_direct: bool, allow_introducers: bool) -> Self {
        Self {
            allow_direct,
            allow_introducers,
            allow_pq_hybrid: false,
        }
    }

    /// Opts into hybrid `pq` advertisement (default builders omit `pq`).
    pub const fn with_pq_hybrid(mut self) -> Self {
        self.allow_pq_hybrid = true;
        self
    }

    /// Returns whether direct host/port publication is permitted.
    pub const fn allow_direct(self) -> bool {
        self.allow_direct
    }

    /// Returns whether validated introducers may be published.
    pub const fn allow_introducers(self) -> bool {
        self.allow_introducers
    }

    /// Returns whether hybrid `pq` may be published.
    pub const fn allow_pq_hybrid(self) -> bool {
        self.allow_pq_hybrid
    }
}

/// Typed publication-build failures.
#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum PublicationError {
    /// A public key input was all zero.
    #[error("SSU2 publication key material is invalid")]
    InvalidKey,
    /// The MTU is outside the SSU2 `1280..=9000` range.
    #[error("SSU2 publication MTU is out of range")]
    InvalidMtu,
    /// Non-empty introducers were supplied without validated
    /// introducer evidence.
    #[error("SSU2 publication introducers are not validated")]
    IntroducersUnvalidated,
    /// The supplied introducers exceed the protocol bound.
    #[error("SSU2 publication carries too many introducers")]
    TooManyIntroducers,
    /// The capability string cannot carry the required family flag.
    #[error("SSU2 publication capabilities are invalid")]
    InvalidCapabilities,
}

/// Why a snapshot build withheld publication.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WithholdReason {
    /// The reachability evidence expired; withdraw the address.
    EvidenceExpired,
    /// Direct publication is not permitted by policy/state.
    DirectNotAllowed,
}

impl fmt::Display for WithholdReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EvidenceExpired => formatter.write_str("reachability evidence expired"),
            Self::DirectNotAllowed => formatter.write_str("direct publication not permitted"),
        }
    }
}

/// The deterministic publication decision for one snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PublicationOutcome {
    /// Publish a direct SSU2 address (host/port present).
    Direct(Ssu2PublicationSnapshot),
    /// Publish the introducer-only form: no host/port, the introducer
    /// groups, and the family capability the specification demands
    /// alongside them.
    IntroducerOnly(Ssu2PublicationSnapshot),
    /// Publish the firewalled form (no fabricated direct address).
    Firewalled(Ssu2PublicationSnapshot),
    /// Publish nothing for the supplied inputs.
    Withheld(WithholdReason),
}

/// One deterministic validated SSU2 address-publication snapshot.
///
/// Option entries are canonical (sorted by key) so identical inputs
/// always render identical bytes. The snapshot carries the evidence
/// expiry: callers must treat an expired snapshot as withdrawn.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ssu2PublicationSnapshot {
    class: Ssu2AddressClass,
    options: Vec<(String, String)>,
    evidence_expires_secs: u64,
}

impl Ssu2PublicationSnapshot {
    /// Returns the structural address class of the snapshot.
    pub const fn address_class(&self) -> Ssu2AddressClass {
        self.class
    }

    /// Returns the canonical sorted option entries.
    pub fn option_entries(&self) -> &[(String, String)] {
        &self.options
    }

    /// Returns the monotonic evidence-expiry second.
    pub const fn evidence_expires_secs(&self) -> u64 {
        self.evidence_expires_secs
    }

    /// Returns whether the underlying evidence expired at `now_secs`.
    pub const fn is_expired(&self, now_secs: u64) -> bool {
        now_secs >= self.evidence_expires_secs
    }

    /// Returns whether a direct endpoint is present.
    pub const fn has_direct_endpoint(&self) -> bool {
        matches!(self.class, Ssu2AddressClass::Direct)
    }
}

/// One publication-snapshot request: policy plus validated inputs.
///
/// Bundling keeps the build entry point to a single argument as Plan
/// 160 extends the surface (introducers, caps negotiation).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublicationRequest<'a> {
    /// Direct/introducer publication opt-ins.
    pub policy: PublicationPolicy,
    /// Public SSU2 static key bytes (never secret material).
    pub static_public: [u8; 32],
    /// Public SSU2 intro key bytes (never secret material).
    pub intro_public: [u8; 32],
    /// Validated local/configured endpoint, when one may be claimed.
    pub endpoint: Option<Ssu2Endpoint>,
    /// Conservative reachability snapshot consumed by value.
    pub reachability: ReachabilitySnapshot,
    /// Router MTU to publish (`1280..=9000`).
    pub mtu: u16,
    /// Capability flags to publish.
    pub caps: &'a Ssu2Capabilities,
    /// Validated introducer groups (empty until validated material exists).
    pub introducers: &'a [Ssu2Introducer],
    /// Wall-clock second of the build.
    pub now_secs: u64,
    /// Wall-clock second the reachability evidence expires.
    pub evidence_expires_secs: u64,
}

/// Builds the deterministic publication decision for one request.
///
/// `introducers` must be empty until validated live introducer records
/// exist, unless `policy.allow_introducers` explicitly
/// opts in with validated material. `now_secs`/`evidence_expires_secs`
/// use the wall-clock seconds domain of the reachability snapshot.
pub fn build_publication_snapshot(
    request: PublicationRequest<'_>,
) -> Result<PublicationOutcome, PublicationError> {
    let PublicationRequest {
        policy,
        static_public,
        intro_public,
        endpoint,
        reachability,
        mtu,
        caps,
        introducers,
        now_secs,
        evidence_expires_secs,
    } = request;
    let static_key =
        StaticPublicKey::new(static_public).map_err(|_| PublicationError::InvalidKey)?;
    let _intro = AddressIntroKey::new(intro_public).map_err(|_| PublicationError::InvalidKey)?;
    if !(constants::SSU2_MIN_MTU..=constants::SSU2_MAX_MTU).contains(&mtu) {
        return Err(PublicationError::InvalidMtu);
    }
    if introducers.len() > constants::MAX_SSU2_INTRODUCERS {
        return Err(PublicationError::TooManyIntroducers);
    }
    if !introducers.is_empty() && !policy.allow_introducers() {
        return Err(PublicationError::IntroducersUnvalidated);
    }
    if now_secs >= evidence_expires_secs {
        return Ok(PublicationOutcome::Withheld(
            WithholdReason::EvidenceExpired,
        ));
    }
    let direct_allowed = policy.allow_direct()
        && reachability.state == ReachabilityState::Reachable
        && endpoint.is_some();
    // An address that publishes introducers omits host/port and
    // carries the `4`/`6` family capability the specification demands
    // alongside them. The rule follows the published introducer set, not
    // a caller boolean; the reachability state still gates the direct
    // form and the evidence expiry above.
    if !introducers.is_empty() {
        let family_caps = caps_with_family(caps, reachability.family)?;
        return Ok(PublicationOutcome::IntroducerOnly(introducer_snapshot(
            static_key,
            intro_public,
            mtu,
            &family_caps,
            introducers,
            evidence_expires_secs,
            policy.allow_pq_hybrid(),
            reachability.family == i2pr_transport::AddressFamily::Ipv6,
        )));
    }
    if direct_allowed {
        let endpoint = endpoint.expect("checked");
        return Ok(PublicationOutcome::Direct(direct_snapshot(
            static_key,
            intro_public,
            endpoint,
            mtu,
            caps,
            evidence_expires_secs,
            policy.allow_pq_hybrid(),
        )));
    }
    if reachability.state == ReachabilityState::Reachable || endpoint.is_some() {
        // Reachable-but-not-opted-in, or an endpoint without confirmed
        // reachability: the firewalled form, never a fabricated direct.
        return Ok(PublicationOutcome::Firewalled(firewalled_snapshot(
            static_key,
            evidence_expires_secs,
        )));
    }
    Ok(PublicationOutcome::Firewalled(firewalled_snapshot(
        static_key,
        evidence_expires_secs,
    )))
}

fn maybe_push_pq(options: &mut Vec<(String, String)>, allow_pq_hybrid: bool, mtu: u16, ipv6: bool) {
    if allow_pq_hybrid {
        options.push(("pq".to_owned(), pq_wire_for_mtu(mtu, ipv6).to_owned()));
    }
}

fn direct_snapshot(
    static_key: StaticPublicKey,
    intro_public: [u8; 32],
    endpoint: Ssu2Endpoint,
    mtu: u16,
    caps: &Ssu2Capabilities,
    evidence_expires_secs: u64,
    allow_pq_hybrid: bool,
) -> Ssu2PublicationSnapshot {
    let mut options = Vec::new();
    if !caps.as_str().is_empty() {
        options.push(("caps".to_owned(), caps.as_str().to_owned()));
    }
    options.push(("host".to_owned(), endpoint.ip().to_string()));
    options.push(("i".to_owned(), encode_i2p_base64(&intro_public)));
    options.push(("mtu".to_owned(), mtu.to_string()));
    maybe_push_pq(
        &mut options,
        allow_pq_hybrid,
        mtu,
        endpoint.family() == i2pr_transport::AddressFamily::Ipv6,
    );
    options.push(("port".to_owned(), endpoint.port().to_string()));
    options.push(("s".to_owned(), encode_i2p_base64(static_key.as_bytes())));
    options.push(("v".to_owned(), constants::SSU2_VERSION.to_string()));
    options.sort_by(|left, right| left.0.cmp(&right.0));
    Ssu2PublicationSnapshot {
        class: Ssu2AddressClass::Direct,
        options,
        evidence_expires_secs,
    }
}

/// Builds the specification's introducer-only address form.
///
/// The form omits `host`/`port` entirely, publishes the introducer
/// groups the specification defines **for SSU2** (`ihN`/`iexpN`/`itagN`)
/// together with the local intro and static keys, and carries the
/// family capability the specification demands alongside introducers.
/// The introducer order is the caller's validated order and is
/// therefore deterministic.
///
/// The SSU 1 introducer groups (`ihostN`/`iportN`/`ikeyN`) are not used
/// for SSU2: the introducer is identified by its router hash and
/// resolved through the network database.
#[allow(clippy::too_many_arguments)]
fn introducer_snapshot(
    static_key: StaticPublicKey,
    intro_public: [u8; 32],
    mtu: u16,
    caps: &Ssu2Capabilities,
    introducers: &[Ssu2Introducer],
    evidence_expires_secs: u64,
    allow_pq_hybrid: bool,
    ipv6: bool,
) -> Ssu2PublicationSnapshot {
    let mut options = Vec::new();
    if !caps.as_str().is_empty() {
        options.push(("caps".to_owned(), caps.as_str().to_owned()));
    }
    options.push(("i".to_owned(), encode_i2p_base64(&intro_public)));
    for (index, introducer) in introducers.iter().enumerate() {
        options.push((
            format!("ih{index}"),
            encode_i2p_base64(introducer.peer_hash()),
        ));
        // The expiry is optional in the specification's address table. A
        // zero expiry means "not published" and is omitted rather than
        // written as the epoch, which would read as already expired.
        if introducer.expires_secs() != 0 {
            options.push((
                format!("iexp{index}"),
                introducer.expires_secs().to_string(),
            ));
        }
        options.push((format!("itag{index}"), introducer.relay_tag().to_string()));
    }
    options.push(("mtu".to_owned(), mtu.to_string()));
    maybe_push_pq(&mut options, allow_pq_hybrid, mtu, ipv6);
    options.push(("s".to_owned(), encode_i2p_base64(static_key.as_bytes())));
    options.push(("v".to_owned(), constants::SSU2_VERSION.to_string()));
    options.sort_by(|left, right| left.0.cmp(&right.0));
    Ssu2PublicationSnapshot {
        class: Ssu2AddressClass::IntroducerOnly,
        options,
        evidence_expires_secs,
    }
}

/// Returns the caller's capabilities with the reachability family's
/// capability flag guaranteed present.
///
/// The builder adds only the family flag the specification requires
/// alongside introducers; it never invents a role capability (`B`, `C`)
/// and never drops a flag the caller asked for.
fn caps_with_family(
    caps: &Ssu2Capabilities,
    family: i2pr_transport::AddressFamily,
) -> Result<Ssu2Capabilities, PublicationError> {
    let required = match family {
        i2pr_transport::AddressFamily::Ipv4 | i2pr_transport::AddressFamily::Unknown => '4',
        i2pr_transport::AddressFamily::Ipv6 => '6',
    };
    if caps.as_str().contains(required) {
        return Ok(caps.clone());
    }
    let mut value = String::with_capacity(caps.as_str().len() + 1);
    value.push(required);
    value.push_str(caps.as_str());
    Ssu2Capabilities::parse(&value).map_err(|_| PublicationError::InvalidCapabilities)
}

fn firewalled_snapshot(
    static_key: StaticPublicKey,
    evidence_expires_secs: u64,
) -> Ssu2PublicationSnapshot {
    // Unpublished static-only form: no host/port fabrication, no intro
    // key without an endpoint (the parser forbids it), version pinned.
    let options = vec![
        ("s".to_owned(), encode_i2p_base64(static_key.as_bytes())),
        ("v".to_owned(), constants::SSU2_VERSION.to_string()),
    ];
    Ssu2PublicationSnapshot {
        class: Ssu2AddressClass::UnpublishedStatic,
        options,
        evidence_expires_secs,
    }
}

/// The MTU a published direct address omits.
///
/// A direct address whose MTU is the ordinary 1500-byte Ethernet MTU
/// leaves `mtu` out, which is how a published i2pd direct address looks.
/// Any other MTU in the transport's accepted range is written.
pub const ORDINARY_DIRECT_MTU: u16 = 1500;

/// Option entries for a peer-test-confirmed observed address.
///
/// This is not the bound-address builder. The host is the address a peer
/// reported and a peer test confirmed. Reachability state is not consulted:
/// the caller has already decided the address may be published. `mtu` is
/// omitted when it is [`ORDINARY_DIRECT_MTU`].
pub fn observed_direct_option_entries(
    static_public: [u8; 32],
    intro_public: [u8; 32],
    endpoint: Ssu2Endpoint,
    mtu: u16,
    caps: &Ssu2Capabilities,
) -> Result<Vec<(String, String)>, PublicationError> {
    let static_key =
        StaticPublicKey::new(static_public).map_err(|_| PublicationError::InvalidKey)?;
    let _intro = AddressIntroKey::new(intro_public).map_err(|_| PublicationError::InvalidKey)?;
    if mtu != ORDINARY_DIRECT_MTU
        && !(constants::SSU2_MIN_MTU..=constants::SSU2_MAX_MTU).contains(&mtu)
    {
        return Err(PublicationError::InvalidMtu);
    }
    let mut options = Vec::new();
    if !caps.as_str().is_empty() {
        options.push(("caps".to_owned(), caps.as_str().to_owned()));
    }
    options.push(("host".to_owned(), endpoint.ip().to_string()));
    options.push(("i".to_owned(), encode_i2p_base64(&intro_public)));
    if mtu != ORDINARY_DIRECT_MTU {
        options.push(("mtu".to_owned(), mtu.to_string()));
    }
    options.push(("port".to_owned(), endpoint.port().to_string()));
    options.push(("s".to_owned(), encode_i2p_base64(static_key.as_bytes())));
    options.push(("v".to_owned(), constants::SSU2_VERSION.to_string()));
    options.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(options)
}

/// Parses a snapshot back through the strict production parser.
///
/// Test and composition helper proving the snapshot is well-formed
/// without duplicating parser rules here.
pub fn parse_snapshot(
    snapshot: &Ssu2PublicationSnapshot,
) -> Result<Ssu2RouterAddress, crate::address::Ssu2AddressError> {
    let borrowed: Vec<(&str, &str)> = snapshot
        .options
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    Ssu2RouterAddress::from_option_entries("SSU2", &borrowed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use i2pr_transport::{AddressFamily, ReachabilitySnapshot};
    // `core::net` path per the static boundary script: pure endpoint
    // literals for snapshots, never sockets.
    use core::net::{IpAddr, Ipv4Addr};
    use std::time::Duration;

    const STATIC: [u8; 32] = [0x42; 32];
    const INTRO: [u8; 32] = [0x24; 32];

    fn endpoint() -> Ssu2Endpoint {
        Ssu2Endpoint::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 12345).expect("endpoint")
    }

    fn reachable_snapshot() -> ReachabilitySnapshot {
        ReachabilitySnapshot {
            state: ReachabilityState::Reachable,
            corroboration: 3,
            supporting_classes: i2pr_transport::ReachabilityClassMask::from_bits(0b0_0111),
            expires_at: Duration::from_secs(3600),
            family: AddressFamily::Ipv4,
        }
    }

    fn unconfirmed_snapshot() -> ReachabilitySnapshot {
        ReachabilitySnapshot {
            state: ReachabilityState::ObservedUnconfirmed,
            corroboration: 1,
            supporting_classes: i2pr_transport::ReachabilityClassMask::from_bits(0b0_0001),
            expires_at: Duration::from_secs(3600),
            family: AddressFamily::Ipv4,
        }
    }

    fn build(
        policy: PublicationPolicy,
        state: ReachabilitySnapshot,
        endpoint: Option<Ssu2Endpoint>,
        now: u64,
        expires: u64,
    ) -> Result<PublicationOutcome, PublicationError> {
        build_publication_snapshot(PublicationRequest {
            policy,
            static_public: STATIC,
            intro_public: INTRO,
            endpoint,
            reachability: state,
            mtu: 1280,
            caps: &Ssu2Capabilities::empty(),
            introducers: &[],
            now_secs: now,
            evidence_expires_secs: expires,
        })
    }

    #[test]
    fn direct_snapshot_is_deterministic_and_round_trips() {
        let policy = PublicationPolicy::new(true, false);
        let first =
            build(policy, reachable_snapshot(), Some(endpoint()), 100, 3600).expect("build");
        let second =
            build(policy, reachable_snapshot(), Some(endpoint()), 100, 3600).expect("build");
        assert_eq!(first, second);
        let PublicationOutcome::Direct(snapshot) = first else {
            panic!("expected direct");
        };
        assert_eq!(snapshot.address_class(), Ssu2AddressClass::Direct);
        assert!(snapshot.has_direct_endpoint());
        // Canonical order: keys sorted.
        let keys: Vec<&str> = snapshot
            .option_entries()
            .iter()
            .map(|(key, _)| key.as_str())
            .collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        assert_eq!(keys, sorted);
        // Strict production parse accepts the snapshot unchanged.
        let parsed = parse_snapshot(&snapshot).expect("parse");
        assert_eq!(parsed.address_class(), Ssu2AddressClass::Direct);
        assert_eq!(parsed.endpoint(), Some(endpoint()));
        assert_eq!(parsed.mtu(), Some(1280));
        assert!(!snapshot.is_expired(3599));
        assert!(snapshot.is_expired(3600));
    }

    #[test]
    fn unconfirmed_state_yields_firewalled_form_without_direct_address() {
        let outcome = build(
            PublicationPolicy::new(true, false),
            unconfirmed_snapshot(),
            Some(endpoint()),
            100,
            3600,
        )
        .expect("build");
        let PublicationOutcome::Firewalled(snapshot) = outcome else {
            panic!("expected firewalled");
        };
        assert!(!snapshot.has_direct_endpoint());
        assert_eq!(
            snapshot.address_class(),
            Ssu2AddressClass::UnpublishedStatic
        );
        let parsed = parse_snapshot(&snapshot).expect("parse");
        assert_eq!(parsed.endpoint(), None);
        assert_eq!(parsed.address_class(), Ssu2AddressClass::UnpublishedStatic);
    }

    #[test]
    fn direct_opt_out_never_fabricates_direct_address() {
        let outcome = build(
            PublicationPolicy::default(),
            reachable_snapshot(),
            Some(endpoint()),
            100,
            3600,
        )
        .expect("build");
        assert!(matches!(outcome, PublicationOutcome::Firewalled(_)));
    }

    #[test]
    fn expired_evidence_withdraws() {
        let outcome = build(
            PublicationPolicy::new(true, false),
            reachable_snapshot(),
            Some(endpoint()),
            3600,
            3600,
        )
        .expect("build");
        assert_eq!(
            outcome,
            PublicationOutcome::Withheld(WithholdReason::EvidenceExpired)
        );
        // And a live snapshot expires exactly at its evidence second.
        let PublicationOutcome::Direct(snapshot) = build(
            PublicationPolicy::new(true, false),
            reachable_snapshot(),
            Some(endpoint()),
            100,
            3600,
        )
        .expect("build") else {
            panic!("expected direct");
        };
        assert!(snapshot.is_expired(3600));
    }

    #[test]
    fn unvalidated_introducers_are_rejected_not_dropped() {
        let introducer = Ssu2Introducer::new([0x5A; 32], 1_800_000_000, 7).expect("introducer");
        let outcome = build_publication_snapshot(PublicationRequest {
            policy: PublicationPolicy::new(true, false),
            static_public: STATIC,
            intro_public: INTRO,
            endpoint: Some(endpoint()),
            reachability: reachable_snapshot(),
            mtu: 1280,
            caps: &Ssu2Capabilities::empty(),
            introducers: &[introducer],
            now_secs: 100,
            evidence_expires_secs: 3600,
        });
        assert_eq!(outcome, Err(PublicationError::IntroducersUnvalidated));
    }

    #[test]
    fn zero_keys_and_bad_mtu_fail_closed() {
        let bad_static = build_publication_snapshot(PublicationRequest {
            policy: PublicationPolicy::new(true, false),
            static_public: [0_u8; 32],
            intro_public: INTRO,
            endpoint: Some(endpoint()),
            reachability: reachable_snapshot(),
            mtu: 1280,
            caps: &Ssu2Capabilities::empty(),
            introducers: &[],
            now_secs: 100,
            evidence_expires_secs: 3600,
        });
        assert_eq!(bad_static, Err(PublicationError::InvalidKey));
        let bad_mtu = build_publication_snapshot(PublicationRequest {
            policy: PublicationPolicy::new(true, false),
            static_public: STATIC,
            intro_public: INTRO,
            endpoint: Some(endpoint()),
            reachability: reachable_snapshot(),
            mtu: 1279,
            caps: &Ssu2Capabilities::empty(),
            introducers: &[],
            now_secs: 100,
            evidence_expires_secs: 3600,
        });
        assert_eq!(bad_mtu, Err(PublicationError::InvalidMtu));
    }

    #[test]
    fn snapshots_expose_no_private_material() {
        let PublicationOutcome::Direct(snapshot) = build(
            PublicationPolicy::new(true, false),
            reachable_snapshot(),
            Some(endpoint()),
            100,
            3600,
        )
        .expect("build") else {
            panic!("expected direct");
        };
        let rendered = format!("{snapshot:?}");
        // Only public option values appear; labels stay structural.
        assert!(rendered.contains("Direct"));
        assert!(!rendered.contains("private"));
        assert!(!rendered.contains("secret"));
    }

    /// The i2pr publication path must never emit a `pq`
    /// option. ML-KEM key exchange is not implemented and not
    /// silently enabled by this corrective. i2pd 2.61.0 does not
    /// publish `pq`; Java I2P 2.13.0 does, but i2pr is the policy
    /// authority for its own publication path.
    #[test]
    fn publication_never_emits_pq() {
        let PublicationOutcome::Direct(direct_snapshot) = build(
            PublicationPolicy::new(true, false),
            reachable_snapshot(),
            Some(endpoint()),
            100,
            3600,
        )
        .expect("direct build") else {
            panic!("expected direct");
        };
        for (key, _value) in direct_snapshot.option_entries() {
            assert_ne!(key, "pq", "i2pr must never publish pq");
        }

        let PublicationOutcome::Firewalled(firewalled_snapshot) = build(
            PublicationPolicy::default(),
            reachable_snapshot(),
            Some(endpoint()),
            100,
            3600,
        )
        .expect("firewalled build") else {
            panic!("expected firewalled");
        };
        for (key, _value) in firewalled_snapshot.option_entries() {
            assert_ne!(key, "pq", "i2pr must never publish pq");
        }
    }

    #[test]
    fn opt_in_mtu_1500_emits_pq_four_three() {
        let snapshot = build_publication_snapshot(PublicationRequest {
            policy: PublicationPolicy::new(true, false).with_pq_hybrid(),
            static_public: STATIC,
            intro_public: INTRO,
            endpoint: Some(endpoint()),
            reachability: reachable_snapshot(),
            mtu: 1500,
            caps: &Ssu2Capabilities::empty(),
            introducers: &[],
            now_secs: 100,
            evidence_expires_secs: 3600,
        })
        .expect("build");
        let PublicationOutcome::Direct(snapshot) = snapshot else {
            panic!("expected direct");
        };
        let pq = snapshot
            .option_entries()
            .iter()
            .find(|(key, _)| key == "pq")
            .map(|(_, value)| value.as_str());
        assert_eq!(pq, Some("4,3"));
    }

    #[test]
    fn opt_in_mtu_1280_emits_pq_three_only() {
        let snapshot = build_publication_snapshot(PublicationRequest {
            policy: PublicationPolicy::new(true, false).with_pq_hybrid(),
            static_public: STATIC,
            intro_public: INTRO,
            endpoint: Some(endpoint()),
            reachability: reachable_snapshot(),
            mtu: 1280,
            caps: &Ssu2Capabilities::empty(),
            introducers: &[],
            now_secs: 100,
            evidence_expires_secs: 3600,
        })
        .expect("build");
        let PublicationOutcome::Direct(snapshot) = snapshot else {
            panic!("expected direct");
        };
        let pq = snapshot
            .option_entries()
            .iter()
            .find(|(key, _)| key == "pq")
            .map(|(_, value)| value.as_str());
        assert_eq!(pq, Some("3"));
    }

    // -------------------------------------------------------------------
    // The specification's introducer-only address form.
    // -------------------------------------------------------------------

    /// One SSU2 introducer: the introducer's router hash, its expiry and
    /// its relay tag. The SSU 1 tuple has no place in an SSU2 address.
    fn introducer(index: u8, tag: u32) -> Ssu2Introducer {
        Ssu2Introducer::new([0x30 + index; 32], 1_800_000_000 + u64::from(index), tag)
            .expect("introducer")
    }

    fn build_with_introducers(
        policy: PublicationPolicy,
        state: ReachabilitySnapshot,
        caps: &Ssu2Capabilities,
        introducers: &[Ssu2Introducer],
    ) -> Result<PublicationOutcome, PublicationError> {
        build_publication_snapshot(PublicationRequest {
            policy,
            static_public: STATIC,
            intro_public: INTRO,
            endpoint: Some(endpoint()),
            reachability: state,
            mtu: 1280,
            caps,
            introducers,
            now_secs: 100,
            evidence_expires_secs: 3600,
        })
    }

    #[test]
    fn the_introducer_only_form_omits_host_and_port() {
        let introducers = [introducer(1, 11), introducer(2, 12)];
        let outcome = build_with_introducers(
            PublicationPolicy::new(true, true),
            unconfirmed_snapshot(),
            &Ssu2Capabilities::empty(),
            &introducers,
        )
        .expect("build");
        let PublicationOutcome::IntroducerOnly(snapshot) = outcome else {
            panic!("expected the introducer-only form");
        };
        assert_eq!(snapshot.address_class(), Ssu2AddressClass::IntroducerOnly);
        assert!(!snapshot.has_direct_endpoint());
        let keys: Vec<&str> = snapshot
            .option_entries()
            .iter()
            .map(|(key, _)| key.as_str())
            .collect();
        assert!(!keys.contains(&"host"), "an introducer address omits host");
        assert!(!keys.contains(&"port"), "an introducer address omits port");
        assert!(keys.contains(&"caps"));
        assert!(keys.contains(&"i"));
        assert!(keys.contains(&"s"));
        assert!(keys.contains(&"v"));
        for index in 0..introducers.len() {
            assert!(keys.contains(&format!("ih{index}").as_str()));
            assert!(keys.contains(&format!("iexp{index}").as_str()));
            assert!(keys.contains(&format!("itag{index}").as_str()));
        }
        // The SSU 1 introducer options are not part of an SSU2 address.
        for key in keys {
            assert!(
                !key.starts_with("ihost") && !key.starts_with("iport") && !key.starts_with("ikey"),
                "an SSU2 address carries no SSU 1 introducer option: {key}"
            );
        }
    }

    #[test]
    fn the_introducer_only_form_carries_the_family_capability() {
        let introducers = [introducer(1, 11)];
        let outcome = build_with_introducers(
            PublicationPolicy::new(true, true),
            unconfirmed_snapshot(),
            &Ssu2Capabilities::empty(),
            &introducers,
        )
        .expect("build");
        let PublicationOutcome::IntroducerOnly(snapshot) = outcome else {
            panic!("expected the introducer-only form");
        };
        let caps = snapshot
            .option_entries()
            .iter()
            .find(|(key, _)| key == "caps")
            .map(|(_, value)| value.clone())
            .expect("caps option");
        assert!(caps.contains('4'), "the IPv4 posture publishes `4`");
        assert!(!caps.contains('6'));
        let parsed = parse_snapshot(&snapshot).expect("parse");
        assert!(parsed.capabilities().supports_ipv4());
        assert!(!parsed.capabilities().supports_ipv6());
    }

    #[test]
    fn the_introducer_only_form_round_trips_through_the_strict_parser() {
        let introducers = [introducer(1, 11), introducer(2, 12), introducer(3, 13)];
        let outcome = build_with_introducers(
            PublicationPolicy::new(true, true),
            unconfirmed_snapshot(),
            &Ssu2Capabilities::empty(),
            &introducers,
        )
        .expect("build");
        let PublicationOutcome::IntroducerOnly(snapshot) = outcome else {
            panic!("expected the introducer-only form");
        };
        let parsed = parse_snapshot(&snapshot).expect("parse");
        assert_eq!(parsed.address_class(), Ssu2AddressClass::IntroducerOnly);
        assert_eq!(parsed.endpoint(), None);
        assert_eq!(parsed.introducers().len(), 3);
        // The deterministic order is the validated order.
        for (index, introducer) in parsed.introducers().iter().enumerate() {
            assert_eq!(introducer.relay_tag(), introducers[index].relay_tag());
            assert_eq!(introducer.peer_hash(), introducers[index].peer_hash());
            assert_eq!(introducer.expires_secs(), introducers[index].expires_secs());
        }
    }

    #[test]
    fn the_introducer_only_form_refuses_more_than_three_introducers() {
        let introducers = [
            introducer(1, 11),
            introducer(2, 12),
            introducer(3, 13),
            introducer(4, 14),
        ];
        let outcome = build_with_introducers(
            PublicationPolicy::new(true, true),
            unconfirmed_snapshot(),
            &Ssu2Capabilities::empty(),
            &introducers,
        );
        assert_eq!(outcome, Err(PublicationError::TooManyIntroducers));
    }

    #[test]
    fn the_introducer_only_form_is_deterministic() {
        let introducers = [introducer(1, 11), introducer(2, 12)];
        let policy = PublicationPolicy::new(true, true);
        let caps = Ssu2Capabilities::empty();
        let first = build_with_introducers(policy, unconfirmed_snapshot(), &caps, &introducers)
            .expect("build");
        let second = build_with_introducers(policy, unconfirmed_snapshot(), &caps, &introducers)
            .expect("build");
        assert_eq!(first, second);
    }

    #[test]
    fn the_introducer_only_form_never_publishes_a_floodfill_capability() {
        let introducers = [introducer(1, 11)];
        let outcome = build_with_introducers(
            PublicationPolicy::new(true, true),
            unconfirmed_snapshot(),
            &Ssu2Capabilities::empty(),
            &introducers,
        )
        .expect("build");
        let PublicationOutcome::IntroducerOnly(snapshot) = outcome else {
            panic!("expected the introducer-only form");
        };
        for (key, value) in snapshot.option_entries() {
            assert_ne!(key, "pq");
            if key == "caps" {
                assert!(!value.contains('f'), "i2pr never publishes caps=f");
            }
        }
    }

    #[test]
    fn an_ordinary_mtu_is_omitted_from_an_observed_direct_address() {
        let caps = Ssu2Capabilities::parse("B").expect("caps");
        let ordinary = observed_direct_option_entries(STATIC, INTRO, endpoint(), 1500, &caps)
            .expect("ordinary");
        assert!(ordinary.iter().all(|(key, _)| key != "mtu"));
        assert!(
            ordinary
                .iter()
                .any(|(key, value)| key == "v" && value == "2")
        );
        let explicit = observed_direct_option_entries(STATIC, INTRO, endpoint(), 1280, &caps)
            .expect("explicit");
        assert!(
            explicit
                .iter()
                .any(|(key, value)| key == "mtu" && value == "1280")
        );
    }
}
