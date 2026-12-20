//! Daemon-owned floodfill eligibility and advertisement authority vocabulary.

use std::collections::BTreeMap;

use i2pr_proto::RouterAddress;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FloodfillRoleState {
    Disabled,
    Eligible,
    Activating,
    Active,
    Draining,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FloodfillEligibilitySnapshot {
    pub controlled_qualification_permit: bool,
    pub qualified_ssu2_address: bool,
    pub direct_reachability: bool,
    pub netdb_ready: bool,
    pub storage_ready: bool,
    pub maintenance_ready: bool,
    pub resource_headroom: bool,
    pub clock_sane: bool,
    pub supervision_healthy: bool,
}

impl FloodfillEligibilitySnapshot {
    pub const fn eligible(self) -> bool {
        self.controlled_qualification_permit
            && self.qualified_ssu2_address
            && self.direct_reachability
            && self.netdb_ready
            && self.storage_ready
            && self.maintenance_ready
            && self.resource_headroom
            && self.clock_sane
            && self.supervision_healthy
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FloodfillRoleEffect {
    None,
    ReadyToActivate,
    WithdrawAdvertisementAndStopAdmission,
    FailedClosed,
}

#[derive(Debug)]
pub struct FloodfillRoleController {
    state: FloodfillRoleState,
    snapshot: Option<FloodfillEligibilitySnapshot>,
}

impl Default for FloodfillRoleController {
    fn default() -> Self {
        Self::new()
    }
}

impl FloodfillRoleController {
    pub const fn new() -> Self {
        Self {
            state: FloodfillRoleState::Disabled,
            snapshot: None,
        }
    }
    pub const fn state(&self) -> FloodfillRoleState {
        self.state
    }
    pub const fn accepts_new_work(&self) -> bool {
        matches!(self.state, FloodfillRoleState::Active)
    }

    pub fn update(&mut self, snapshot: FloodfillEligibilitySnapshot) -> FloodfillRoleEffect {
        self.snapshot = Some(snapshot);
        if !snapshot.eligible() {
            return match self.state {
                FloodfillRoleState::Active
                | FloodfillRoleState::Activating
                | FloodfillRoleState::Eligible => {
                    self.state = FloodfillRoleState::Draining;
                    FloodfillRoleEffect::WithdrawAdvertisementAndStopAdmission
                }
                _ => {
                    self.state = FloodfillRoleState::Disabled;
                    FloodfillRoleEffect::None
                }
            };
        }
        match self.state {
            FloodfillRoleState::Disabled | FloodfillRoleState::Failed => {
                self.state = FloodfillRoleState::Eligible;
                FloodfillRoleEffect::ReadyToActivate
            }
            _ => FloodfillRoleEffect::None,
        }
    }

    pub fn begin_activation(&mut self) -> bool {
        if self.state != FloodfillRoleState::Eligible
            || !self
                .snapshot
                .is_some_and(FloodfillEligibilitySnapshot::eligible)
        {
            return false;
        }
        self.state = FloodfillRoleState::Activating;
        true
    }

    pub fn complete_activation(&mut self) -> Option<FloodfillAdvertisementPermit> {
        if self.state != FloodfillRoleState::Activating
            || !self
                .snapshot
                .is_some_and(FloodfillEligibilitySnapshot::eligible)
        {
            return None;
        }
        self.state = FloodfillRoleState::Active;
        Some(FloodfillAdvertisementPermit { _sealed: () })
    }

    pub fn complete_drain(&mut self) -> bool {
        if self.state != FloodfillRoleState::Draining {
            return false;
        }
        self.state = FloodfillRoleState::Disabled;
        true
    }

    pub fn fail(&mut self) -> FloodfillRoleEffect {
        let had_advertisement = self.state == FloodfillRoleState::Active;
        self.state = FloodfillRoleState::Failed;
        if had_advertisement {
            FloodfillRoleEffect::WithdrawAdvertisementAndStopAdmission
        } else {
            FloodfillRoleEffect::FailedClosed
        }
    }

    pub fn advertisement_permit(&self) -> Option<FloodfillAdvertisementPermit> {
        (self.state == FloodfillRoleState::Active
            && self
                .snapshot
                .is_some_and(FloodfillEligibilitySnapshot::eligible))
        .then_some(FloodfillAdvertisementPermit { _sealed: () })
    }
}

/// Opaque proof that the role controller reached Active from a complete eligibility snapshot.
#[derive(Clone)]
pub struct FloodfillAdvertisementPermit {
    _sealed: (),
}

impl std::fmt::Debug for FloodfillAdvertisementPermit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FloodfillAdvertisementPermit(..)")
    }
}

/// Opaque proof that a controlled peer-test exchange confirmed inbound
/// reachability of the advertised bound address.
///
/// The token carries no evidence itself: only the controlled activation
/// owner may mint it, and only beside a
/// `ControlledPeerTestOutcome::Confirmed` for the exact bound address
/// being advertised (mint site confined by
/// `scripts/check-m12-floodfill-boundaries.sh`, mirroring the
/// advertisement permit). Unit tests mint it freely to prove the
/// builder's admission shape.
#[derive(Clone)]
pub struct LoopbackReachabilityProof {
    _sealed: (),
}

impl LoopbackReachabilityProof {
    /// Attests a confirmed controlled peer-test exchange for the
    /// advertised bound address. Callers outside the controlled
    /// activation owner must not call this (boundary-script-gated).
    pub fn attest_confirmed_peer_test() -> Self {
        Self { _sealed: () }
    }
}

impl std::fmt::Debug for LoopbackReachabilityProof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LoopbackReachabilityProof(..)")
    }
}

/// Opaque proof that a three-party peer test confirmed this router's
/// declared public endpoint with fresh reachability evidence.
///
/// The token carries no evidence itself: only the publication task's
/// single mint site may construct it, after the runtime's evidence gate
/// returned `Some`, and only the reachable dual-transport builder
/// consumes it. Unit tests may mint it to prove the builder's admission
/// shape.
#[derive(Clone)]
pub struct PeerTestReachabilityProof {
    _sealed: (),
}

impl PeerTestReachabilityProof {
    /// Attests fresh peer-test-confirmed evidence for the declared public
    /// endpoint. Callers outside the publication task must not call this
    /// (boundary-script-gated).
    pub fn attest_public_peer_test() -> Self {
        Self { _sealed: () }
    }
}

impl std::fmt::Debug for PeerTestReachabilityProof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PeerTestReachabilityProof(..)")
    }
}

/// One locally validated set of known SSU2 capability letters.
///
/// Remote parsing stays stock-permissive in `Ssu2Capabilities::parse` (any
/// unique known order, unknown bytes ignored). Local qualification is stricter:
/// only `4`, `6`, `B` and `C` are accepted, each at most once, with no
/// family-first canonical order. An absent `caps` option is no claims; an
/// explicit empty string is refused.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct LocalSsu2Capabilities {
    ipv4: bool,
    ipv6: bool,
    peer_test: bool,
    relay: bool,
}

impl LocalSsu2Capabilities {
    fn parse(caps: Option<&str>) -> Option<Self> {
        let Some(caps) = caps else {
            return Some(Self::default());
        };
        if caps.is_empty() || caps.len() > 4 {
            return None;
        }
        let mut parsed = Self::default();
        for byte in caps.bytes() {
            let slot = match byte {
                b'4' => &mut parsed.ipv4,
                b'6' => &mut parsed.ipv6,
                b'B' => &mut parsed.peer_test,
                b'C' => &mut parsed.relay,
                _ => return None,
            };
            if std::mem::replace(slot, true) {
                return None;
            }
        }
        Some(parsed)
    }

    /// If any family digit is present, the endpoint host's family must be one
    /// of them. Stock family-optional `B`/`C`/`BC` carry no family digit and
    /// leave the host authoritative.
    fn covers_host_family(self, host: core::net::IpAddr) -> bool {
        if !self.ipv4 && !self.ipv6 {
            return true;
        }
        match host {
            core::net::IpAddr::V4(_) => self.ipv4,
            core::net::IpAddr::V6(_) => self.ipv6,
        }
    }
}

/// The SSU2 address fields shared by the direct and relay-role forms.
struct Ssu2Fields<'a> {
    host: core::net::IpAddr,
    caps: Option<&'a str>,
}

/// Parses and validates the host/port/mtu/version/key prologue shared by the
/// direct and relay-role SSU2 address forms. Returns `None` when a field is
/// missing, malformed, non-canonical, or outside the accepted bounds. The
/// optional `caps` option is left to the local capability rules.
fn parse_ssu2_fields(address: &RouterAddress) -> Option<Ssu2Fields<'_>> {
    if address.transport_style() != "SSU2" {
        return None;
    }
    let options = address.options();
    let host = options.get("host")?.parse::<core::net::IpAddr>().ok()?;
    let port = options
        .get("port")?
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)?;
    let mtu = options
        .get("mtu")?
        .parse::<u16>()
        .ok()
        .filter(|mtu| (1280..=9000).contains(mtu))?;
    let version = options.get("v")?;
    let caps = options.get("caps");
    let static_key = crate::base64::decode(options.get("s")?).ok()?;
    let intro_key = crate::base64::decode(options.get("i")?).ok()?;
    if host.is_unspecified()
        || port.to_string() != options.get("port").unwrap_or_default()
        || mtu.to_string() != options.get("mtu").unwrap_or_default()
        || version != "2"
        || static_key.len() != 32
        || static_key.iter().all(|byte| *byte == 0)
        || intro_key.len() != 32
        || intro_key.iter().all(|byte| *byte == 0)
        || host.to_string() != options.get("host").unwrap_or_default()
    {
        return None;
    }
    Some(Ssu2Fields { host, caps })
}

/// Whether every option belongs to the SSU2 address vocabulary.
fn has_ssu2_option_vocabulary(address: &RouterAddress) -> bool {
    address.options().entries().iter().all(|entry| {
        matches!(
            entry.key(),
            "host" | "port" | "mtu" | "v" | "caps" | "s" | "i"
        )
    })
}

/// Validates an SSU2 address in the **direct** form.
///
/// A direct address carries `host` and `port`. Its `caps` option is optional
/// (stock i2pd omits it when it claims no capabilities) and, when present,
/// accepts any unique order of known letters `4`, `6` and optional `B`, with
/// no `C`: `4`, `6`, `4B`, `6B`, family-optional stock `B` and
/// host-covering `46` are accepted. If any family digit is
/// present, the endpoint host's family must be among them. Duplicate known
/// letters, unknown letters (including `f`, `R` and class letters), an
/// explicit empty `caps` value and a family/host mismatch are refused.
///
/// The form is exclusive from the role-bearing and introducer-only rules:
/// this rule refuses any `C`, and requires host and port.
pub fn is_qualified_ssu2_address(address: &RouterAddress) -> bool {
    let Some(fields) = parse_ssu2_fields(address) else {
        return false;
    };
    let Some(caps) = LocalSsu2Capabilities::parse(fields.caps) else {
        return false;
    };
    if caps.relay || !caps.covers_host_family(fields.host) {
        return false;
    }
    has_ssu2_option_vocabulary(address)
}

/// Validates an SSU2 address in the **role-bearing** direct form.
///
/// The specification's Relay capability is advertised with a
/// `"C"` in the address's `caps` option, and the reference publishes it on
/// the **published** form only (`libi2pd/RouterInfo.cpp:1350`-`1373`),
/// because its peer-side check demands an endpoint for an introducer
/// (`libi2pd/RouterInfo.cpp:1059`).
///
/// This is the netdb's **third** rule, beside [`is_qualified_ssu2_address`]
/// and [`is_qualified_ssu2_introducer_address`], and neither of the first two
/// is weakened by it: the direct rule refuses any role-bearing address and the
/// introducer rule refuses any role letter at all.
///
/// A role-bearing address has `host`, `port` and a `caps` value containing
/// `C`, with optional `B` and optional family digits in any unique order:
/// `C`, `BC`, `4C`, `6C`, `4BC`, `6BC`, `4CB`, `46C` are all accepted when
/// the family digit rule covers the host. If any family digit is present,
/// the host's family must be among them, so `6C` and `6BC` are refused on an
/// IPv4 host and `4C`/`4BC` on an IPv6 host. Duplicate known letters, unknown
/// letters (including `f`, `R` and class letters) and an explicit empty
/// `caps` value are refused; there is no family-first canonical order.
pub fn is_qualified_ssu2_relay_role_address(address: &RouterAddress) -> bool {
    let Some(fields) = parse_ssu2_fields(address) else {
        return false;
    };
    let Some(caps) = LocalSsu2Capabilities::parse(fields.caps) else {
        return false;
    };
    if !caps.relay || !caps.covers_host_family(fields.host) {
        return false;
    }
    has_ssu2_option_vocabulary(address)
}

/// Validates an SSU2 address in the specification's introducer-only form.
///
/// The SSU2 specification forbids publishing a host or a port
/// in an address that publishes introducers, and defines the SSU2
/// introducer group as `ih[N]` (the introducer's router hash), `iexp[N]`
/// (its expiry) and `itag[N]` (its relay tag). The SSU 1 introducer
/// options (`ihost`/`iport`/`ikey`) are not part of an SSU2 address and
/// are refused here.
///
/// This is the netdb's **own** rule, beside
/// [`is_qualified_ssu2_address`]. The direct form and the introducer-only
/// form are exclusive, and neither rule is weakened by the other: the
/// direct rule still demands a host and a port, and this one still
/// forbids them.
/// Parses and validates the mtu/version/capability/key prologue of the
/// introducer-only SSU2 address form, which forbids a host and a port.
fn parse_ssu2_introducer_fields(address: &RouterAddress) -> Option<()> {
    if address.transport_style() != "SSU2" {
        return None;
    }
    let options = address.options();
    // The specification forbids a host or a port in an address that
    // publishes introducers.
    if options.get("host").is_some() || options.get("port").is_some() {
        return None;
    }
    let mtu = options
        .get("mtu")?
        .parse::<u16>()
        .ok()
        .filter(|mtu| (1280..=9000).contains(mtu))?;
    if mtu.to_string() != options.get("mtu").unwrap_or_default() {
        return None;
    }
    if options.get("v") != Some("2") {
        return None;
    }
    // The introducer-only form requires at least one family letter and
    // accepts optional `B` in any unique order; it never carries the role
    // `C`. Family-optional `B` and the other direct/role forms belong to
    // their own rules.
    let caps = LocalSsu2Capabilities::parse(options.get("caps"))?;
    if caps.relay || (!caps.ipv4 && !caps.ipv6) {
        return None;
    }
    let static_key = crate::base64::decode(options.get("s")?).ok()?;
    let intro_key = crate::base64::decode(options.get("i")?).ok()?;
    if static_key.len() != 32
        || static_key.iter().all(|byte| *byte == 0)
        || intro_key.len() != 32
        || intro_key.iter().all(|byte| *byte == 0)
    {
        return None;
    }
    Some(())
}

pub fn is_qualified_ssu2_introducer_address(address: &RouterAddress) -> bool {
    if parse_ssu2_introducer_fields(address).is_none() {
        return false;
    }
    let options = address.options();

    // Every option must be part of the SSU2 vocabulary, and every
    // introducer group must be complete.
    let mut hashes: BTreeMap<usize, bool> = BTreeMap::new();
    let mut expiries: BTreeMap<usize, bool> = BTreeMap::new();
    let mut tags: BTreeMap<usize, bool> = BTreeMap::new();
    for entry in options.entries().iter() {
        match entry.key() {
            "s" | "i" | "v" | "caps" | "mtu" => {}
            key => {
                let Some((index, kind)) = introducer_option(key) else {
                    return false;
                };
                if index >= MAX_SSU2_PUBLISHED_INTRODUCERS {
                    return false;
                }
                let valid = match kind {
                    IntroducerOptionKind::Hash => crate::base64::decode(entry.value())
                        .map(|bytes| bytes.len() == 32 && !bytes.iter().all(|byte| *byte == 0))
                        .unwrap_or(false),
                    IntroducerOptionKind::Expiry => canonical_decimal(entry.value()).is_some(),
                    IntroducerOptionKind::Tag => canonical_decimal(entry.value())
                        .filter(|tag| *tag != 0)
                        .is_some(),
                };
                if !valid {
                    return false;
                }
                let slot = match kind {
                    IntroducerOptionKind::Hash => &mut hashes,
                    IntroducerOptionKind::Expiry => &mut expiries,
                    IntroducerOptionKind::Tag => &mut tags,
                };
                if slot.insert(index, true).is_some() {
                    // A duplicated introducer option.
                    return false;
                }
            }
        }
    }

    // At least one complete group: a hash and a tag. The expiry is
    // optional in the specification's address table.
    hashes.keys().any(|index| tags.contains_key(index))
}

/// The maximum number of introducer groups the specification's address
/// table allows (`[0-2]`).
const MAX_SSU2_PUBLISHED_INTRODUCERS: usize = 3;

/// One indexed introducer option of an SSU2 address.
#[derive(Clone, Copy)]
enum IntroducerOptionKind {
    /// `ih[N]`: the introducer's router hash.
    Hash,
    /// `iexp[N]`: the introducer's expiry.
    Expiry,
    /// `itag[N]`: the introducer's relay tag.
    Tag,
}

/// Classifies one indexed introducer option key.
///
/// The SSU 1 introducer options (`ihostN`/`iportN`/`ikeyN`) do not
/// classify: `ih` only matches a one-digit suffix, so `ihost0` falls
/// through and is refused as an unknown option.
fn introducer_option(key: &str) -> Option<(usize, IntroducerOptionKind)> {
    const KINDS: [(&str, IntroducerOptionKind); 3] = [
        ("ih", IntroducerOptionKind::Hash),
        ("iexp", IntroducerOptionKind::Expiry),
        ("itag", IntroducerOptionKind::Tag),
    ];
    for (prefix, kind) in KINDS {
        if let Some(suffix) = key.strip_prefix(prefix)
            && suffix.len() == 1
            && suffix.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Some((usize::from(suffix.bytes().next()? - b'0'), kind));
        }
    }
    None
}

/// Parses a canonical decimal value: digits only, no leading zeros, no
/// sign, and a bounded width.
fn canonical_decimal(value: &str) -> Option<u64> {
    if value.is_empty() || value.len() > 20 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if value.len() > 1 && value.starts_with('0') {
        return None;
    }
    value.parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn eligible() -> FloodfillEligibilitySnapshot {
        FloodfillEligibilitySnapshot {
            controlled_qualification_permit: true,
            qualified_ssu2_address: true,
            direct_reachability: true,
            netdb_ready: true,
            storage_ready: true,
            maintenance_ready: true,
            resource_headroom: true,
            clock_sane: true,
            supervision_healthy: true,
        }
    }
    #[test]
    fn config_without_controlled_eligibility_never_activates_and_health_loss_withdraws_first() {
        let mut controller = FloodfillRoleController::new();
        let mut snapshot = eligible();
        snapshot.controlled_qualification_permit = false;
        assert_eq!(controller.update(snapshot), FloodfillRoleEffect::None);
        assert!(controller.advertisement_permit().is_none());
        snapshot = eligible();
        assert_eq!(
            controller.update(snapshot),
            FloodfillRoleEffect::ReadyToActivate
        );
        assert!(controller.begin_activation());
        assert!(controller.complete_activation().is_some());
        assert!(controller.accepts_new_work());
        snapshot.resource_headroom = false;
        assert_eq!(
            controller.update(snapshot),
            FloodfillRoleEffect::WithdrawAdvertisementAndStopAdmission
        );
        assert!(!controller.accepts_new_work());
        assert!(controller.complete_drain());
        assert_eq!(controller.state(), FloodfillRoleState::Disabled);
    }

    fn ssu2_address(host: &str, caps: Option<&str>) -> RouterAddress {
        let mut entries = vec![
            ("host".to_owned(), host.to_owned()),
            ("i".to_owned(), crate::base64::encode(&[2; 32]).unwrap()),
            ("mtu".to_owned(), "1280".to_owned()),
            ("port".to_owned(), "1234".to_owned()),
            ("s".to_owned(), crate::base64::encode(&[1; 32]).unwrap()),
            ("v".to_owned(), "2".to_owned()),
        ];
        if let Some(caps) = caps {
            entries.push(("caps".to_owned(), caps.to_owned()));
        }
        RouterAddress::new(
            10,
            i2pr_proto::Date::from_millis(100),
            "SSU2".to_owned(),
            i2pr_proto::Mapping::from_entries(entries).unwrap(),
        )
        .unwrap()
    }

    fn introducer_address(caps: Option<&str>) -> RouterAddress {
        let mut entries = vec![
            ("i".to_owned(), crate::base64::encode(&[2; 32]).unwrap()),
            ("ih0".to_owned(), crate::base64::encode(&[3; 32]).unwrap()),
            ("itag0".to_owned(), "42".to_owned()),
            ("mtu".to_owned(), "1280".to_owned()),
            ("s".to_owned(), crate::base64::encode(&[1; 32]).unwrap()),
            ("v".to_owned(), "2".to_owned()),
        ];
        if let Some(caps) = caps {
            entries.push(("caps".to_owned(), caps.to_owned()));
        }
        RouterAddress::new(
            10,
            i2pr_proto::Date::from_millis(100),
            "SSU2".to_owned(),
            i2pr_proto::Mapping::from_entries(entries).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn direct_ssu2_qualifier_accepts_stock_shapes_and_refuses_invalid_caps() {
        for caps in [
            None,
            Some("4"),
            Some("4B"),
            Some("B4"),
            Some("B"),
            Some("46"),
            Some("46B"),
            Some("B46"),
            Some("64B"),
            Some("6B4"),
        ] {
            assert!(
                is_qualified_ssu2_address(&ssu2_address("127.0.0.1", caps)),
                "IPv4 direct caps {caps:?} must qualify"
            );
        }
        for caps in [
            Some(""),
            Some("6"),
            Some("6B"),
            Some("B6"),
            Some("C"),
            Some("4C"),
            Some("BC"),
            Some("46C"),
            Some("44"),
            Some("BB"),
            Some("4B4"),
            Some("4f"),
            Some("f"),
            Some("R"),
            Some("N"),
            Some("L"),
            Some("4R"),
            Some("4N"),
            Some("4X"),
            Some("4 "),
            Some(" 4"),
            Some("4B6C"),
            Some("4B6C4"),
        ] {
            assert!(
                !is_qualified_ssu2_address(&ssu2_address("127.0.0.1", caps)),
                "IPv4 direct caps {caps:?} must be refused"
            );
        }
        for caps in [
            None,
            Some("6"),
            Some("6B"),
            Some("B6"),
            Some("B"),
            Some("46"),
            Some("64"),
            Some("6B4"),
            Some("46B"),
        ] {
            assert!(
                is_qualified_ssu2_address(&ssu2_address("::1", caps)),
                "IPv6 direct caps {caps:?} must qualify"
            );
        }
        for caps in [
            Some(""),
            Some("4"),
            Some("4B"),
            Some("B4"),
            Some("C"),
            Some("6C"),
            Some("4C"),
            Some("4BC"),
            Some("66"),
            Some("6N"),
            Some("6R"),
            Some("6f"),
        ] {
            assert!(
                !is_qualified_ssu2_address(&ssu2_address("::1", caps)),
                "IPv6 direct caps {caps:?} must be refused"
            );
        }
    }

    #[test]
    fn relay_role_ssu2_qualifier_is_c_only_and_family_covered_any_order() {
        for caps in [
            Some("C"),
            Some("BC"),
            Some("CB"),
            Some("4C"),
            Some("C4"),
            Some("4BC"),
            Some("4CB"),
            Some("B4C"),
            Some("C4B"),
            Some("46C"),
            Some("C46"),
            Some("4C6"),
            Some("6C4"),
            Some("6CB4"),
            Some("46BC"),
        ] {
            let address = ssu2_address("127.0.0.1", caps);
            assert!(
                is_qualified_ssu2_relay_role_address(&address),
                "IPv4 relay caps {caps:?} must qualify"
            );
            assert!(
                !is_qualified_ssu2_address(&address),
                "IPv4 relay caps {caps:?} must stay out of the direct rule"
            );
        }
        for caps in [
            None,
            Some(""),
            Some("B"),
            Some("4"),
            Some("4B"),
            Some("6"),
            Some("C6"),
            Some("6C"),
            Some("6BC"),
            Some("4C4"),
            Some("BCB"),
            Some("4CB4"),
            Some("4CR"),
            Some("4Cf"),
            Some("fC"),
            Some("44C"),
            Some("CC"),
        ] {
            assert!(
                !is_qualified_ssu2_relay_role_address(&ssu2_address("127.0.0.1", caps)),
                "IPv4 relay caps {caps:?} must be refused"
            );
        }
        for caps in [
            Some("C"),
            Some("BC"),
            Some("CB"),
            Some("6C"),
            Some("C6"),
            Some("6BC"),
            Some("6CB"),
            Some("46C"),
            Some("C46"),
            Some("B6C"),
            Some("46BC"),
            Some("C6B4"),
        ] {
            let address = ssu2_address("::1", caps);
            assert!(
                is_qualified_ssu2_relay_role_address(&address),
                "IPv6 relay caps {caps:?} must qualify"
            );
            assert!(
                !is_qualified_ssu2_address(&address),
                "IPv6 relay caps {caps:?} must stay out of the direct rule"
            );
        }
        for caps in [
            None,
            Some(""),
            Some("4C"),
            Some("4BC"),
            Some("4CB"),
            Some("C4"),
            Some("4"),
            Some("B"),
            Some("6C6"),
            Some("CR"),
            Some("6CO"),
            Some("6N"),
            Some("6f"),
        ] {
            assert!(
                !is_qualified_ssu2_relay_role_address(&ssu2_address("::1", caps)),
                "IPv6 relay caps {caps:?} must be refused"
            );
        }
    }

    #[test]
    fn introducer_only_ssu2_qualifier_requires_family_optional_b_and_no_c() {
        for caps in [
            Some("4"),
            Some("6"),
            Some("46"),
            Some("64"),
            Some("B4"),
            Some("4B"),
            Some("B6"),
            Some("6B"),
            Some("B46"),
            Some("46B"),
            Some("B64"),
            Some("6B4"),
        ] {
            let address = introducer_address(caps);
            assert!(
                is_qualified_ssu2_introducer_address(&address),
                "introducer caps {caps:?} must qualify"
            );
            assert!(
                !is_qualified_ssu2_address(&address),
                "introducer caps {caps:?} must stay out of the direct rule"
            );
            assert!(
                !is_qualified_ssu2_relay_role_address(&address),
                "introducer caps {caps:?} must stay out of the role rule"
            );
        }
        for caps in [
            None,
            Some(""),
            Some("B"),
            Some("4C"),
            Some("BC"),
            Some("4BC"),
            Some("C"),
            Some("44"),
            Some("46B4"),
            Some("4B6B"),
            Some("4f"),
            Some("R4"),
            Some("N4"),
            Some("4R"),
            Some("Bf"),
            Some("4 "),
            Some("4X"),
        ] {
            assert!(
                !is_qualified_ssu2_introducer_address(&introducer_address(caps)),
                "introducer caps {caps:?} must be refused"
            );
        }
        let direct = ssu2_address("127.0.0.1", Some("4"));
        assert!(is_qualified_ssu2_address(&direct));
        assert!(!is_qualified_ssu2_introducer_address(&direct));
    }
}
