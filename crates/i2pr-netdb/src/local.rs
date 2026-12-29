//! Local RouterInfo construction.
//!
//! Owns the local signed RouterInfo. The builder borrows
//! the persistent [`RouterIdentityBundle`] long enough to sign the
//! record; it never clones private key material and never retains the
//! bundle across calls. The NTCP2 activation guard is
//! observed: a normal daemon must not advertise NTCP2 or any other
//! unqualified transport, so the local RouterInfo carries zero
//! `RouterAddress` entries.

use std::collections::BTreeMap;
use std::fmt;

use i2pr_crypto::RouterIdentityBundle;
use i2pr_proto::{Date, Mapping, RouterAddress, RouterInfo};
use thiserror::Error;

use crate::router_info::{RouterHash, RouterInfoValidationError, ValidatedRouterInfo, router_hash};
use crate::{
    FloodfillAdvertisementPermit, LoopbackReachabilityProof, PeerTestReachabilityProof,
    is_qualified_ssu2_address, is_qualified_ssu2_introducer_address,
    is_qualified_ssu2_relay_role_address,
};

/// Conservative Java-compatible bandwidth tier derived from configured
/// directional byte rates and the operator's integer share percentage.
/// This value is data only; it carries no RouterInfo publication authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BandwidthClass {
    /// Shared capacity below 12 KiB/s.
    K,
    /// Shared capacity through 48 KiB/s.
    L,
    /// Shared capacity through 64 KiB/s.
    M,
    /// Shared capacity through 128 KiB/s.
    N,
    /// Shared capacity through 256 KiB/s.
    O,
    /// Shared capacity through 2000 KiB/s.
    P,
    /// Shared capacity above 2000 KiB/s.
    X,
}

/// Why an operator bandwidth class cannot be derived.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BandwidthClassError {
    /// Share must be an integer percentage from 0 through 100.
    InvalidShare,
    /// Multiplying the limiting configured rate by share overflowed.
    ArithmeticOverflow,
}

impl BandwidthClass {
    /// Derives a class from the configured bottleneck rate in bytes per second.
    /// Rates are first integer-normalized to KiB/s, then the integer share
    /// percentage is applied before Java-compatible thresholds. A zero share
    /// yields no class.
    pub fn from_configured_rates(
        inbound_bytes_per_second: u64,
        outbound_bytes_per_second: u64,
        share_percent: u8,
    ) -> Result<Option<Self>, BandwidthClassError> {
        if share_percent > 100 {
            return Err(BandwidthClassError::InvalidShare);
        }
        if share_percent == 0 {
            return Ok(None);
        }
        let bottleneck_kib = inbound_bytes_per_second.min(outbound_bytes_per_second) / 1024;
        let shared_kib = bottleneck_kib
            .checked_mul(u64::from(share_percent))
            .ok_or(BandwidthClassError::ArithmeticOverflow)?
            / 100;
        Ok(Some(match shared_kib {
            0..12 => Self::K,
            12..=48 => Self::L,
            49..=64 => Self::M,
            65..=128 => Self::N,
            129..=256 => Self::O,
            257..=2000 => Self::P,
            _ => Self::X,
        }))
    }

    /// Returns the one-letter protocol representation.
    pub const fn as_capability(self) -> char {
        match self {
            Self::K => 'K',
            Self::L => 'L',
            Self::M => 'M',
            Self::N => 'N',
            Self::O => 'O',
            Self::P => 'P',
            Self::X => 'X',
        }
    }

    /// Whether Java's pinned floodfill policy accepts this class for the
    /// router's own floodfill role. Peer selection is separate: Java may
    /// still return a remote class-L floodfill as a last-resort candidate.
    pub const fn supports_floodfill_role(self) -> bool {
        matches!(self, Self::N | Self::O | Self::P | Self::X)
    }
}

/// Errors raised by [`LocalRouterInfoBuilder`].
#[derive(Debug, Error, Eq, PartialEq)]
pub enum LocalRouterInfoError {
    /// The supplied `RouterAddress` carries a transport style that is
    /// forbidden under the current daemon-activation guard.
    /// The local RouterInfo must not advertise any transport.
    #[error("forbidden transport style {style} for local router info")]
    ForbiddenTransport {
        /// The transport style string the caller attempted to add.
        style: String,
    },
    /// The supplied options mapping is malformed at the protocol
    /// layer.
    #[error("invalid mapping for local router info: {context}")]
    InvalidMapping {
        /// Static field category from the codec.
        context: &'static str,
    },
    /// The signature could not be produced for the constructed record.
    #[error("local router info signing failed")]
    SigningFailed,
    /// Controlled floodfill construction requires a qualified SSU2 address.
    #[error("floodfill RouterInfo requires one qualified SSU2 address")]
    UnqualifiedFloodfillAddress,
    /// The dual controlled-loopback profile requires exactly one live SSU2
    /// address and one live NTCP2 address, both with fixed loopback endpoints.
    #[error("controlled dual-transport floodfill addresses are invalid")]
    InvalidControlledTransportAddresses,
    /// The publishable dual-transport form requires exactly one
    /// qualified SSU2 address and one structurally qualified NTCP2 address,
    /// and neither address may carry an option the form does not name.
    ///
    /// This refusal is **separate** from
    /// [`Self::InvalidControlledTransportAddresses`]: the controlled form's
    /// addresses are fixed loopback endpoints that must never travel, and this
    /// form's addresses are published. One rule must not answer for both.
    #[error("publishable dual-transport addresses are invalid")]
    InvalidPublishedTransportAddresses,
    /// The supplied SSU2 address is not one the netdb's own qualification
    /// rule accepts.
    ///
    /// The router's own published record may carry one qualified
    /// SSU2 address, and the qualification rule is the netdb's own
    /// `is_qualified_ssu2_address`. An address that rule refuses is never
    /// signed and never installed.
    #[error("local router info requires one qualified SSU2 address")]
    UnqualifiedAddress,
    /// The constructed record did not pass the standard validator.
    #[error("local router info failed validation: {0}")]
    Validation(#[from] RouterInfoValidationError),
}

/// Local signed RouterInfo builder.
///
/// The builder is a transient owner: callers construct it, ask for
/// the latest signed snapshot via [`Self::build`], and let it drop.
/// No state lingers across calls; the persistent identity stays in
/// [`RouterIdentityBundle`].
pub struct LocalRouterInfoBuilder<'a> {
    bundle: &'a RouterIdentityBundle,
}

/// The I2NP feature/API version the controlled profile declares.
///
/// Per `specs/protocols/02-i2np.md`, `router.version` is an I2NP feature/API
/// version, not a release string, and it may only be as high as the message
/// surface `i2pr` actually implements. `i2pr` implements every I2NP type the
/// pinned reference enumerates, including peer testing (`TunnelTest`, wire code
/// 231), so the declaration names that level rather than a lower one that would
/// make peers skip peer testing for no reason.
///
/// Raising this constant above the implemented surface is a false claim and is
/// forbidden. It is pinned by `controlled_router_version_matches_the_implemented_i2np_surface`,
/// which fails if the declaration outruns the surface, and it must never be
/// edited to satisfy a peer's admission gate.
pub const CONTROLLED_ROUTER_VERSION: &str = "0.9.62";

/// The network identifier the controlled profile declares.
///
/// `i2pr` implements the mainnet (2) address and network behaviour, so the
/// controlled record declares netId 2. A controlled record that omits `netId`
/// is marked unreachable by the reference at parse time
/// (`libi2pd/RouterInfo.cpp:508`), and a `netId` that disagrees with the
/// peer's configured network is also treated as unreachable.
pub const CONTROLLED_NET_ID: &str = "2";

/// Builds the RouterInfo option declaration shared by every controlled
/// publication path.
///
/// The controlled SSU2 identity path and the controlled floodfill
/// publication path must not drift: both records are ingested by the same
/// reference, which rejects a record lacking `netId` or `router.version`.
pub fn controlled_router_options() -> Result<Mapping, LocalRouterInfoError> {
    Mapping::from_entries(vec![
        (
            "router.version".to_owned(),
            CONTROLLED_ROUTER_VERSION.to_owned(),
        ),
        ("netId".to_owned(), CONTROLLED_NET_ID.to_owned()),
    ])
    .map_err(|_| LocalRouterInfoError::InvalidMapping {
        context: "controlled options",
    })
}

impl<'a> fmt::Debug for LocalRouterInfoBuilder<'a> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LocalRouterInfoBuilder")
            .finish_non_exhaustive()
    }
}

impl<'a> LocalRouterInfoBuilder<'a> {
    /// Creates a builder bound to the supplied identity bundle.
    pub const fn new(bundle: &'a RouterIdentityBundle) -> Self {
        Self { bundle }
    }

    /// Constructs the local signed RouterInfo using the supplied
    /// publication time and options mapping.
    ///
    /// By policy, the local RouterInfo
    /// carries zero `RouterAddress` entries. Attempting to inject an
    /// address is rejected; the builder is intentionally not generic
    /// over addresses so callers cannot accidentally advertise an
    /// unqualified transport.
    pub fn build(
        &self,
        published: Date,
        options: Mapping,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        Self::validate_options(&options)?;
        let peers: Vec<i2pr_proto::Hash> = Vec::new();
        let addresses: Vec<RouterAddress> = Vec::new();
        let info = self
            .bundle
            .sign_router_info(published, addresses, peers, options)
            .map_err(|_| LocalRouterInfoError::SigningFailed)?;
        let validated = ValidatedRouterInfo::from_router_info(
            info,
            None,
            crate::router_info::ValidationContext::new(published),
        )?;
        Ok(LocalRouterInfo { validated })
    }

    /// Convenience constructor that uses an empty options mapping.
    pub fn build_default(&self, published: Date) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        self.build(published, Mapping::empty())
    }

    /// Builds the local signed RouterInfo carrying **one** qualified SSU2
    /// address.
    ///
    /// The router publishes its own record to the network, and a
    /// record that names no endpoint cannot be found. This builder is the
    /// **non-floodfill** way to carry an address: it takes no permit, so the
    /// `f` capability stays unreachable here, and it refuses every capability
    /// letter the ordinary builder refuses.
    ///
    /// The address is accepted only when the netdb's **own** qualification
    /// rule accepts it (`is_qualified_ssu2_address`): the transport style is
    /// `SSU2`, the options are `host`, `port`, `mtu`, `v`, `s` and `i` with
    /// an optional `caps`, the port is non-zero, the MTU is within
    /// `1280..=9000`, `v` is `2`, and `caps` is absent or a unique stock
    /// `4`/`6`/`B` string with no `C` and any family digit covering the host.
    /// An address the rule refuses is never signed and never installed.
    ///
    /// The record carries no peer list: the ordinary builder carries none
    /// either, and the router's own introducer set is not this builder's
    /// business.
    pub fn build_with_ssu2_address(
        &self,
        published: Date,
        options: Mapping,
        address: RouterAddress,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        Self::validate_options(&options)?;
        if !is_qualified_ssu2_address(&address) {
            return Err(LocalRouterInfoError::UnqualifiedAddress);
        }
        self.sign_addressed_many(published, options, vec![address])
    }

    /// Builds a signed RouterInfo carrying one **introducer-only** SSU2
    /// address.
    ///
    /// The specification's introducer-only form omits `host` and
    /// `port` and publishes the introducer groups instead, so the direct
    /// builder's rule cannot accept it. This builder's authority is the
    /// netdb's own `is_qualified_ssu2_introducer_address`: an address that
    /// rule refuses is never signed and never installed.
    ///
    /// The builder carries no floodfill permit, so it cannot produce
    /// `caps=f`, and a record it builds is an ordinary router's record.
    pub fn build_with_ssu2_introducer_address(
        &self,
        published: Date,
        options: Mapping,
        address: RouterAddress,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        Self::validate_options(&options)?;
        if !is_qualified_ssu2_introducer_address(&address) {
            return Err(LocalRouterInfoError::UnqualifiedAddress);
        }
        self.sign_addressed_many(published, options, vec![address])
    }

    /// Builds a signed RouterInfo carrying one **role-bearing** SSU2
    /// address.
    ///
    /// The specification's Relay capability is advertised with a
    /// `"C"` in the `caps` option, and the reference publishes it on the
    /// **published** form only (`libi2pd/RouterInfo.cpp:1350`-`:1373`). The
    /// netdb's **direct** rule refuses any role letter, so a router that
    /// advertises the role needs a builder of its own.
    ///
    /// This builder's authority is the netdb's own
    /// `is_qualified_ssu2_relay_role_address`: an address that rule refuses
    /// is never signed and never installed. The **direct** builder and the
    /// **introducer** builder are unchanged and still refuse this form.
    ///
    /// The builder carries no floodfill permit, so it cannot produce
    /// `caps=f`. That matches the reference, which clears the introducer
    /// role for a floodfill router (`libi2pd/RouterContext.cpp:655`).
    pub fn build_with_ssu2_relay_role_address(
        &self,
        published: Date,
        options: Mapping,
        address: RouterAddress,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        Self::validate_options(&options)?;
        if !is_qualified_ssu2_relay_role_address(&address) {
            return Err(LocalRouterInfoError::UnqualifiedAddress);
        }
        self.sign_addressed_many(published, options, vec![address])
    }

    /// Builds a **publishable** dual-transport RouterInfo carrying one
    /// qualified SSU2 address and one structurally qualified NTCP2 address.
    ///
    /// This is the fourth builder for a fourth artifact. The three
    /// that exist before it are the professional **local** forms — the
    /// listener-derived record, the private-LAN record and the
    /// controlled-loopback record — and every one of them is contractually
    /// held locally. This one is the record that may travel, so the difference
    /// between it and the others is not a wider address rule: it is that this
    /// builder's caller has an operator publication authority.
    ///
    /// Two authorities, neither of them this builder:
    ///
    /// * the SSU2 address must satisfy the netdb's own direct
    ///   `is_qualified_ssu2_address` or role-bearing
    ///   `is_qualified_ssu2_relay_role_address` (so a truthful `4B`, `4C` or
    ///   `4BC` published address is accepted);
    /// * the NTCP2 address must satisfy `is_published_ntcp2_address`.
    ///
    /// Whether the NTCP2 host is the endpoint the socket is **actually bound
    /// to**, and whether it falls inside the scope the operator authorized, are
    /// answered by the runtime's install form, which holds the bound endpoint
    /// and the scope. This builder cannot answer either question and does not
    /// pretend to: it refuses an address it cannot qualify and signs nothing it
    /// was not given.
    ///
    /// The record carries no router-level capability letter: `validate_options`
    /// refuses every forbidden flag, and the two addresses' own option sets are
    /// exact, so a bandwidth class or a relay role cannot ride in on either at
    /// the router level. An SSU2 address's own truthful `B`/`C` remains the
    /// runtime's responsibility and is qualified by the matching address rule.
    pub fn build_with_published_dual_transport_addresses(
        &self,
        published: Date,
        options: Mapping,
        ssu2: RouterAddress,
        ntcp2: RouterAddress,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        Self::validate_options(&options)?;
        if !is_qualified_published_dual_ssu2_address(&ssu2) || !is_published_ntcp2_address(&ntcp2) {
            return Err(LocalRouterInfoError::InvalidPublishedTransportAddresses);
        }
        // The two transports of one router share one host family: a record
        // that named an IPv4 SSU2 endpoint and an IPv6 NTCP2 endpoint would
        // describe two machines. The install form re-checks this against the
        // real endpoints; the structural proxy here keeps the builder from
        // signing a form it already knows is incoherent.
        if ssu2.options().get("host").map(|host| host.contains(':'))
            != ntcp2.options().get("host").map(|host| host.contains(':'))
        {
            return Err(LocalRouterInfoError::InvalidPublishedTransportAddresses);
        }
        self.sign_addressed_many(published, options, vec![ssu2, ntcp2])
    }

    /// Builds the published dual-transport record with the enforced capacity
    /// tier on the declared public host. This form never carries `caps=f`.
    pub fn build_with_published_dual_transport_bandwidth_class(
        &self,
        published: Date,
        options: Mapping,
        ssu2: RouterAddress,
        ntcp2: RouterAddress,
        class: BandwidthClass,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        Self::validate_options(&options)?;
        if !is_qualified_published_dual_ssu2_address(&ssu2) || !is_published_ntcp2_address(&ntcp2) {
            return Err(LocalRouterInfoError::InvalidPublishedTransportAddresses);
        }
        if ssu2.options().get("host").map(|host| host.contains(':'))
            != ntcp2.options().get("host").map(|host| host.contains(':'))
        {
            return Err(LocalRouterInfoError::InvalidPublishedTransportAddresses);
        }
        if !published_dual_transport_public_hosts_valid(&ssu2, &ntcp2) {
            return Err(LocalRouterInfoError::InvalidPublishedTransportAddresses);
        }
        let mut entries: Vec<_> = options
            .entries()
            .iter()
            .map(|entry| (entry.key().to_owned(), entry.value().to_owned()))
            .filter(|(key, _)| key != "caps")
            .collect();
        let mut tiered_caps = options.get("caps").unwrap_or("").to_owned();
        tiered_caps.push(class.as_capability());
        if tiered_caps.bytes().any(|byte| byte == b'f') {
            return Err(LocalRouterInfoError::InvalidMapping { context: "caps" });
        }
        entries.push(("caps".to_owned(), tiered_caps));
        let options = Mapping::from_entries(entries)
            .map_err(|_| LocalRouterInfoError::InvalidMapping { context: "caps" })?;
        self.sign_addressed_many(published, options, vec![ssu2, ntcp2])
    }

    /// Builds the published dual-transport record with `R` beside the
    /// enforced capacity tier (`RN`, `RO`, ...).
    ///
    /// Admission repeats the bandwidth builder's checks: the SSU2 address
    /// is qualified, the NTCP2 address is publishable, the two hosts share
    /// one family, and the public host is globally routable. Caller `caps`
    /// is stripped and cannot name a forbidden letter; `R` is appended
    /// only here, only beside the opaque [`PeerTestReachabilityProof`] and
    /// a class, and any `f` is refused. `validate_options` and every
    /// existing builder stay unchanged.
    pub fn build_with_published_dual_transport_reachable_bandwidth_class(
        &self,
        published: Date,
        options: Mapping,
        ssu2: RouterAddress,
        ntcp2: RouterAddress,
        _proof: &PeerTestReachabilityProof,
        class: BandwidthClass,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        Self::validate_options(&options)?;
        if !is_qualified_published_dual_ssu2_address(&ssu2) || !is_published_ntcp2_address(&ntcp2) {
            return Err(LocalRouterInfoError::InvalidPublishedTransportAddresses);
        }
        if ssu2.options().get("host").map(|host| host.contains(':'))
            != ntcp2.options().get("host").map(|host| host.contains(':'))
        {
            return Err(LocalRouterInfoError::InvalidPublishedTransportAddresses);
        }
        if !published_dual_transport_public_hosts_valid(&ssu2, &ntcp2) {
            return Err(LocalRouterInfoError::InvalidPublishedTransportAddresses);
        }
        let mut entries: Vec<_> = options
            .entries()
            .iter()
            .map(|entry| (entry.key().to_owned(), entry.value().to_owned()))
            .filter(|(key, _)| key != "caps")
            .collect();
        let mut tiered_caps = options.get("caps").unwrap_or("").to_owned();
        tiered_caps.push('R');
        tiered_caps.push(class.as_capability());
        if tiered_caps.bytes().any(|byte| byte == b'f') {
            return Err(LocalRouterInfoError::InvalidMapping { context: "caps" });
        }
        entries.push(("caps".to_owned(), tiered_caps));
        let options = Mapping::from_entries(entries)
            .map_err(|_| LocalRouterInfoError::InvalidMapping { context: "caps" })?;
        self.sign_addressed_many(published, options, vec![ssu2, ntcp2])
    }

    /// Builds a floodfill RouterInfo only from an opaque active-role permit and a qualified SSU2
    /// address. Ordinary `build` remains unable to produce `caps=f`.
    pub fn build_floodfill(
        &self,
        published: Date,
        options: Mapping,
        address: RouterAddress,
        permit: &FloodfillAdvertisementPermit,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        self.build_floodfill_with_caps(published, options, address, permit, "f")
    }

    /// Builds a controlled-loopback floodfill RouterInfo with one SSU2 and
    /// one NTCP2 address. This publishes only `caps=f`; reachability and
    /// bandwidth claims require their separate evidence-gated builders.
    /// Both addresses must name fixed loopback endpoints and carry the
    /// address options required by their transport.
    pub fn build_controlled_floodfill_with_dual_loopback_addresses(
        &self,
        published: Date,
        options: Mapping,
        addresses: Vec<RouterAddress>,
        permit: &FloodfillAdvertisementPermit,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        if !Self::dual_loopback_addresses_valid(&addresses) {
            return Err(LocalRouterInfoError::InvalidControlledTransportAddresses);
        }
        self.build_floodfill_with_addresses(published, options, addresses, permit, "f")
    }

    /// Dual-loopback counterpart to
    /// [`Self::build_floodfill_with_bandwidth_class`]: the enforced
    /// capacity tier is appended beside `f` (`fN`, `fO`, ...) only when
    /// the daemon's eligibility gate derived it from a current healthy
    /// shaper. Address gates are identical to the classless dual form.
    pub fn build_controlled_floodfill_with_bandwidth_class_dual(
        &self,
        published: Date,
        options: Mapping,
        addresses: Vec<RouterAddress>,
        permit: &FloodfillAdvertisementPermit,
        class: BandwidthClass,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        if !class.supports_floodfill_role() {
            return Err(LocalRouterInfoError::InvalidMapping {
                context: "floodfill bandwidth class below pinned Java floor",
            });
        }
        if !Self::dual_loopback_addresses_valid(&addresses) {
            return Err(LocalRouterInfoError::InvalidControlledTransportAddresses);
        }
        let mut suffix = String::from("f");
        suffix.push(class.as_capability());
        self.build_floodfill_with_addresses(published, options, addresses, permit, &suffix)
    }

    /// Builds a controlled-loopback addressed RouterInfo carrying only
    /// the enforced capacity tier (`L`, `M`, ...) and no floodfill
    /// flag. This is the truthful-tier comparator form for candidates
    /// whose derived class sits below the pinned Java floodfill floor:
    /// the daemon publishes a reachable, biddable record without ever
    /// claiming the `f` role the guard refuses. Address gates are
    /// identical to the dual floodfill form, caller-supplied
    /// capability letters stay forbidden, and no advertisement permit
    /// is consumed because no floodfill role is advertised.
    pub fn build_controlled_addressed_with_bandwidth_class(
        &self,
        published: Date,
        options: Mapping,
        addresses: Vec<RouterAddress>,
        class: BandwidthClass,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        if !Self::dual_loopback_addresses_valid(&addresses) {
            return Err(LocalRouterInfoError::InvalidControlledTransportAddresses);
        }
        Self::validate_options(&options)?;
        let mut entries: Vec<_> = options
            .entries()
            .iter()
            .map(|entry| (entry.key().to_owned(), entry.value().to_owned()))
            .filter(|(key, _)| key != "caps")
            .collect();
        let mut tiered_caps = options.get("caps").unwrap_or("").to_owned();
        tiered_caps.push(class.as_capability());
        entries.push(("caps".to_owned(), tiered_caps));
        let options = Mapping::from_entries(entries)
            .map_err(|_| LocalRouterInfoError::InvalidMapping { context: "caps" })?;
        self.sign_addressed_many(published, options, addresses)
    }

    /// Shared controlled-loopback transport gate: exactly one qualified
    /// SSU2 address and one loopback NTCP2 address, no more, no less.
    fn dual_loopback_addresses_valid(addresses: &[RouterAddress]) -> bool {
        addresses.len() == 2
            && addresses
                .iter()
                .filter(|address| address.transport_style() == "SSU2")
                .count()
                == 1
            && addresses
                .iter()
                .filter(|address| address.transport_style() == "NTCP2")
                .count()
                == 1
            && addresses.iter().any(is_qualified_ssu2_address)
            && addresses
                .iter()
                .filter(|address| address.transport_style() == "NTCP2")
                .all(is_controlled_loopback_ntcp2_address)
    }

    /// Builds a floodfill RouterInfo with a capacity tier supplied by the
    /// daemon's current enforcement-eligibility gate. The class is appended
    /// only beside the existing opaque role permit and qualified address gate.
    /// Ordinary `build` and `build_floodfill` do not acquire a tier implicitly.
    pub fn build_floodfill_with_bandwidth_class(
        &self,
        published: Date,
        options: Mapping,
        address: RouterAddress,
        permit: &FloodfillAdvertisementPermit,
        class: BandwidthClass,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        let mut suffix = String::from("f");
        suffix.push(class.as_capability());
        self.build_floodfill_with_caps(published, options, address, permit, &suffix)
    }

    /// Builds a floodfill RouterInfo carrying `caps=fR` for a
    /// peer-test-confirmed loopback address.
    ///
    /// Admission is identical to [`Self::build_floodfill`] plus the
    /// opaque [`LoopbackReachabilityProof`]: caller-supplied options
    /// still cannot contain `R` (or any other forbidden letter) —
    /// `validate_options` rejects them first — so the `R` is appended
    /// only here, only beside proof of a confirmed controlled
    /// peer-test exchange for the advertised address. Bandwidth tiers
    /// and every other letter stay forbidden. Ordinary `build` and
    /// the withdrawal form are unaffected.
    pub fn build_floodfill_reachable(
        &self,
        published: Date,
        options: Mapping,
        address: RouterAddress,
        permit: &FloodfillAdvertisementPermit,
        _proof: &LoopbackReachabilityProof,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        self.build_floodfill_with_caps(published, options, address, permit, "fR")
    }

    /// Reachable counterpart to [`Self::build_floodfill_with_bandwidth_class`].
    /// Both the floodfill-role permit and address-bound reachability proof are
    /// required before the enforced capacity tier is appended.
    pub fn build_floodfill_reachable_with_bandwidth_class(
        &self,
        published: Date,
        options: Mapping,
        address: RouterAddress,
        permit: &FloodfillAdvertisementPermit,
        _proof: &LoopbackReachabilityProof,
        class: BandwidthClass,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        let mut suffix = String::from("fR");
        suffix.push(class.as_capability());
        self.build_floodfill_with_caps(published, options, address, permit, &suffix)
    }

    fn build_floodfill_with_caps(
        &self,
        published: Date,
        options: Mapping,
        address: RouterAddress,
        permit: &FloodfillAdvertisementPermit,
        caps_suffix: &str,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        self.build_floodfill_with_addresses(published, options, vec![address], permit, caps_suffix)
    }

    fn build_floodfill_with_addresses(
        &self,
        published: Date,
        options: Mapping,
        addresses: Vec<RouterAddress>,
        _permit: &FloodfillAdvertisementPermit,
        caps_suffix: &str,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        if addresses
            .iter()
            .filter(|address| address.transport_style() == "SSU2")
            .count()
            != 1
            || !addresses.iter().any(is_qualified_ssu2_address)
        {
            return Err(LocalRouterInfoError::UnqualifiedFloodfillAddress);
        }
        Self::validate_options(&options)?;
        let mut entries: Vec<_> = options
            .entries()
            .iter()
            .map(|entry| (entry.key().to_owned(), entry.value().to_owned()))
            .filter(|(key, _)| key != "caps")
            .collect();
        let caps = options.get("caps").unwrap_or("");
        let mut floodfill_caps = caps.to_owned();
        for letter in caps_suffix.bytes() {
            floodfill_caps.push(letter as char);
        }
        entries.push(("caps".to_owned(), floodfill_caps));
        let options = Mapping::from_entries(entries)
            .map_err(|_| LocalRouterInfoError::InvalidMapping { context: "caps" })?;
        self.sign_addressed_many(published, options, addresses)
    }

    /// Builds the withdrawal RouterInfo for the same qualified SSU2 address without `caps=f`.
    ///
    /// Health-withdrawal counterpart to [`Self::build_floodfill`]: the address stays
    /// qualified and bound so peers keep a reachable route, but the floodfill flag is gone.
    /// Like `build_floodfill` this requires the opaque activation permit (threaded through
    /// the activation record), so withdrawing is only possible after activating; ordinary
    /// `build` still cannot carry any address at all.
    pub fn build_floodfill_withdrawal(
        &self,
        published: Date,
        options: Mapping,
        address: RouterAddress,
        _permit: &FloodfillAdvertisementPermit,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        if !is_qualified_ssu2_address(&address) {
            return Err(LocalRouterInfoError::UnqualifiedFloodfillAddress);
        }
        // `validate_options` refuses any `caps` value containing `f`,
        // so the withdrawal record cannot re-advertise floodfill.
        Self::validate_options(&options)?;
        let options = Mapping::from_entries(
            options
                .entries()
                .iter()
                .map(|entry| (entry.key().to_owned(), entry.value().to_owned()))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| LocalRouterInfoError::InvalidMapping { context: "caps" })?;
        self.sign_addressed(published, options, address)
    }

    /// Builds the no-floodfill withdrawal form for a controlled dual-loopback
    /// RouterInfo while preserving both live transport addresses.
    pub fn build_controlled_dual_loopback_floodfill_withdrawal(
        &self,
        published: Date,
        options: Mapping,
        addresses: Vec<RouterAddress>,
        _permit: &FloodfillAdvertisementPermit,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        if addresses.len() != 2
            || addresses
                .iter()
                .filter(|address| address.transport_style() == "SSU2")
                .count()
                != 1
            || addresses
                .iter()
                .filter(|address| address.transport_style() == "NTCP2")
                .count()
                != 1
            || !addresses.iter().any(is_qualified_ssu2_address)
            || !addresses
                .iter()
                .filter(|address| address.transport_style() == "NTCP2")
                .all(is_controlled_loopback_ntcp2_address)
        {
            return Err(LocalRouterInfoError::InvalidControlledTransportAddresses);
        }
        Self::validate_options(&options)?;
        let entries = options
            .entries()
            .iter()
            .map(|entry| (entry.key().to_owned(), entry.value().to_owned()))
            .filter(|(key, _)| key != "caps")
            .collect();
        let options = Mapping::from_entries(entries)
            .map_err(|_| LocalRouterInfoError::InvalidMapping { context: "caps" })?;
        self.sign_addressed_many(published, options, addresses)
    }

    fn sign_addressed(
        &self,
        published: Date,
        options: Mapping,
        address: RouterAddress,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        self.sign_addressed_many(published, options, vec![address])
    }

    fn sign_addressed_many(
        &self,
        published: Date,
        options: Mapping,
        addresses: Vec<RouterAddress>,
    ) -> Result<LocalRouterInfo, LocalRouterInfoError> {
        let info = self
            .bundle
            .sign_router_info(published, addresses, Vec::new(), options)
            .map_err(|_| LocalRouterInfoError::SigningFailed)?;
        let validated = ValidatedRouterInfo::from_router_info(
            info,
            None,
            crate::router_info::ValidationContext::new(published),
        )?;
        Ok(LocalRouterInfo { validated })
    }

    /// Returns the local RouterHash for this bundle without
    /// constructing a full RouterInfo.
    pub fn local_router_hash(&self) -> Result<RouterHash, LocalRouterInfoError> {
        Ok(router_hash(self.bundle.identity())?)
    }

    fn validate_options(options: &Mapping) -> Result<(), LocalRouterInfoError> {
        // `Mapping` is already validated by the codec; the local
        // builder just needs to refuse forbidden capability flags.
        if let Some(caps) = options.get("caps") {
            // The same authority forbids advertising floodfill,
            // bandwidth tiering, or unreviewed transport capability
            // letters. Refuse the obvious false-advertising flags.
            for forbidden in ['f', 'B', 'K', 'L', 'M', 'N', 'O', 'P', 'R', 'S', 'U', 'X'] {
                if caps.bytes().any(|byte| byte == forbidden as u8) {
                    return Err(LocalRouterInfoError::InvalidMapping { context: "caps" });
                }
            }
        }
        Ok(())
    }
}

/// Whether `address` is an NTCP2 address the **publishable** form may carry.
///
/// This is the sibling of `is_controlled_loopback_ntcp2_address`
/// and deliberately not a widening of it: the controlled rule admits two
/// canonical loopback literals and nothing else, because its record never
/// travels. This rule admits any host literal, because the record does travel,
/// and it is **structural only**.
///
/// The address scope — whether the host is one the operator authorized and
/// whether it is the endpoint the socket is actually bound to — is answered by
/// the runtime, which owns the bound endpoint. This crate is runtime-neutral
/// and keeps no `std::net` dependency, so it asks the structural question and
/// leaves the scope question to the one authority that can answer it
/// (`Ssu2RuntimeService::install_scoped_dual_router_info`).
///
/// The option set is exact: `host`, `port`, `v`, `s` and `i`, in the
/// specification's NTCP2 order. Anything else — a capability letter, a
/// bandwidth class, an introducer group — is a claim this record cannot
/// justify and is refused rather than dropped.
pub fn is_published_ntcp2_address(address: &RouterAddress) -> bool {
    if address.transport_style() != "NTCP2" || address.options().get("v") != Some("2") {
        return false;
    }
    let options = address.options();
    let entry_count = options.entries().len();
    if entry_count != 5 && entry_count != 6 {
        return false;
    }
    for key in ["host", "port", "v", "s", "i"] {
        if options.get(key).is_none() {
            return false;
        }
    }
    if entry_count == 6 && options.get("pq") != Some("4") {
        return false;
    }
    if entry_count == 5 && options.get("pq").is_some() {
        return false;
    }
    let Some(host) = options.get("host") else {
        return false;
    };
    // A host that carries a scheme, a path or a port is not an address
    // literal, and this crate does not resolve names.
    if host.is_empty()
        || host.contains('/')
        || host.contains(':')
        || host.contains('%')
        || host.chars().any(char::is_whitespace)
    {
        return false;
    }
    let Some(port) = options
        .get("port")
        .and_then(|value| value.parse::<u16>().ok())
    else {
        return false;
    };
    port != 0
        && options.get("s").is_some_and(|value| !value.is_empty())
        && options.get("i").is_some_and(|value| !value.is_empty())
}

/// The published dual-transport builders accept either the direct SSU2 rule
/// or the role-bearing SSU2 rule, because a truthful `4BC`/`6BC` record carries
/// both runtime-authored capabilities. Neither rule is weakened: the union is
/// only the disjunction of the two exclusive forms.
fn is_qualified_published_dual_ssu2_address(address: &RouterAddress) -> bool {
    is_qualified_ssu2_address(address) || is_qualified_ssu2_relay_role_address(address)
}

/// Whether both published transports name the same globally routable unicast host.
fn published_dual_transport_public_hosts_valid(
    ssu2: &RouterAddress,
    ntcp2: &RouterAddress,
) -> bool {
    let Some(ssu2_host) = ssu2.options().get("host") else {
        return false;
    };
    let Some(ntcp2_host) = ntcp2.options().get("host") else {
        return false;
    };
    if ssu2_host != ntcp2_host {
        return false;
    }
    let Ok(host) = ssu2_host.parse::<core::net::IpAddr>() else {
        return false;
    };
    published_public_unicast_host_valid(host)
}

/// Admission rule for a published host literal on the public trial path.
fn published_public_unicast_host_valid(ip: core::net::IpAddr) -> bool {
    match ip {
        core::net::IpAddr::V4(address) => {
            let octets = address.octets();
            !(address.is_loopback()
                || address.is_private()
                || address.is_unspecified()
                || address.is_multicast()
                || address.is_link_local()
                || address.is_broadcast()
                || address.is_documentation()
                || (octets[0] == 100 && (octets[1] & 0xC0) == 64)
                || (octets[0] == 198 && (octets[1] & 0xFE) == 18)
                || octets[0] >= 240)
        }
        core::net::IpAddr::V6(address) => {
            let segments = address.segments();
            !(address.is_loopback()
                || address.is_unspecified()
                || address.is_multicast()
                || (segments[0] & 0xFE00) == 0xFC00
                || (segments[0] & 0xFFC0) == 0xFE80
                || (segments[0] == 0x2001 && segments[1] == 0x0DB8)
                || address.to_ipv4_mapped().is_some())
        }
    }
}

fn is_controlled_loopback_ntcp2_address(address: &RouterAddress) -> bool {
    if address.transport_style() != "NTCP2" || address.options().get("v") != Some("2") {
        return false;
    }
    let Some(host) = address.options().get("host") else {
        return false;
    };
    // Keep this runtime-neutral crate free of `std::net`; the controlled
    // profile uses canonical loopback literals, and non-canonical spellings
    // are not needed for the fixed endpoints it signs.
    if !matches!(host, "127.0.0.1" | "::1") {
        return false;
    }
    let Some(port) = address
        .options()
        .get("port")
        .and_then(|value| value.parse::<u16>().ok())
    else {
        return false;
    };
    port >= 1024
        && address
            .options()
            .get("s")
            .is_some_and(|value| !value.is_empty())
        && address
            .options()
            .get("i")
            .is_some_and(|value| !value.is_empty())
}

/// A locally signed, validated RouterInfo snapshot.
///
/// The type owns a [`ValidatedRouterInfo`]; the previous snapshot is
/// retained until a fresh snapshot replaces it through composition
/// code so a signing failure does not silently clear the last valid
/// record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalRouterInfo {
    validated: ValidatedRouterInfo,
}

impl LocalRouterInfo {
    /// Returns the canonical local RouterHash.
    pub fn router_hash(&self) -> RouterHash {
        self.validated.key()
    }

    /// Borrows the validated `RouterInfo`.
    pub fn router_info(&self) -> &RouterInfo {
        self.validated.router_info()
    }

    /// Returns the validated wrapper directly.
    pub fn validated(&self) -> &ValidatedRouterInfo {
        &self.validated
    }

    /// Returns the canonical encoded RouterInfo bytes.
    pub fn encoded(&self, maximum: usize) -> Result<Vec<u8>, i2pr_proto::CodecError> {
        self.validated.encoded(maximum)
    }
}

/// Helper that produces a stable, ordered view of the local
/// options mapping suitable for serialization into the daemon
/// `RouterInfo` publication state.
///
/// The helper returns `None` for an empty mapping so callers can
/// branch without a separate check.
#[allow(dead_code)]
pub fn options_to_sorted_entries(options: &Mapping) -> Option<Vec<(&str, &str)>> {
    if options.entries().is_empty() {
        return None;
    }
    let mut pairs: Vec<(&str, &str)> = options
        .entries()
        .iter()
        .map(|entry| (entry.key(), entry.value()))
        .collect();
    pairs.sort_by(|left, right| left.0.cmp(right.0));
    Some(pairs)
}

/// Lightweight privacy-safe summary of the local RouterInfo.
///
/// The summary exposes only the local RouterHash, the number of
/// `RouterAddress` entries, and the publication timestamp. It is the
/// preferred value for `i2pr-daemon` health/snapshot output.
#[allow(dead_code)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalRouterInfoSummary {
    /// Canonical local RouterHash.
    pub router_hash: RouterHash,
    /// Number of `RouterAddress` entries.
    ///
    /// Zero for the ordinary builder's record; one for the
    /// Addressed builder's record.
    pub address_count: usize,
    /// Publication timestamp carried by the local RouterInfo.
    pub published: Date,
}

#[allow(dead_code)]
impl LocalRouterInfoSummary {
    /// Builds a summary from a local snapshot.
    pub fn from_local(local: &LocalRouterInfo) -> Self {
        Self {
            router_hash: local.router_hash(),
            address_count: local.router_info().addresses().len(),
            published: local.router_info().published(),
        }
    }
}

/// Diagnostic helper: confirm a `Mapping` does not advertise
/// forbidden capability flags. The builder already enforces this
/// rule, but daemon composition code that produces options mappings
/// in a different path can call the helper to assert the same
/// invariant.
#[allow(dead_code)]
pub fn assert_no_forbidden_caps(options: &Mapping) -> Result<(), LocalRouterInfoError> {
    LocalRouterInfoBuilder::validate_options(options)
}

/// Sorted view of a mapping; provided for symmetry with
/// [`options_to_sorted_entries`]. The wrapper returns a `BTreeMap`
/// so callers can re-build mappings deterministically.
#[allow(dead_code)]
pub fn options_to_btree(options: &Mapping) -> BTreeMap<String, String> {
    options
        .entries()
        .iter()
        .map(|entry| (entry.key().to_owned(), entry.value().to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bandwidth_class_uses_integer_kib_boundaries_and_share() {
        let class = |kib: u64| {
            BandwidthClass::from_configured_rates(kib * 1024, kib * 1024, 100)
                .expect("valid rates")
                .expect("nonzero share")
        };
        assert_eq!(class(11), BandwidthClass::K);
        assert_eq!(class(12), BandwidthClass::L);
        assert_eq!(class(48), BandwidthClass::L);
        assert_eq!(class(49), BandwidthClass::M);
        assert_eq!(class(64), BandwidthClass::M);
        assert_eq!(class(65), BandwidthClass::N);
        assert_eq!(class(128), BandwidthClass::N);
        assert_eq!(class(129), BandwidthClass::O);
        assert_eq!(class(256), BandwidthClass::O);
        assert_eq!(class(257), BandwidthClass::P);
        assert_eq!(class(2000), BandwidthClass::P);
        assert_eq!(class(2001), BandwidthClass::X);
        assert_eq!(
            BandwidthClass::from_configured_rates(512 * 1024, 256 * 1024, 50),
            Ok(Some(BandwidthClass::N))
        );
        assert_eq!(
            BandwidthClass::from_configured_rates(13 * 1024 + 900, 13 * 1024 + 900, 90),
            Ok(Some(BandwidthClass::K))
        );
        assert_eq!(
            BandwidthClass::from_configured_rates(10 * 1024, 10 * 1024, 0),
            Ok(None)
        );
        assert_eq!(
            BandwidthClass::from_configured_rates(12 * 1024, 12 * 1024, 101),
            Err(BandwidthClassError::InvalidShare)
        );
    }
    use i2pr_crypto::RouterIdentityBundle;
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    fn bundle(seed: u64) -> RouterIdentityBundle {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        RouterIdentityBundle::generate(&mut rng).expect("deterministic test identity")
    }

    fn active_role_permit() -> crate::FloodfillAdvertisementPermit {
        let mut role = crate::FloodfillRoleController::new();
        role.update(crate::FloodfillEligibilitySnapshot {
            controlled_qualification_permit: true,
            qualified_ssu2_address: true,
            direct_reachability: true,
            netdb_ready: true,
            storage_ready: true,
            maintenance_ready: true,
            resource_headroom: true,
            clock_sane: true,
            supervision_healthy: true,
        });
        assert!(role.begin_activation());
        role.complete_activation().expect("active role")
    }

    #[test]
    fn builder_emits_a_validated_router_info_with_zero_addresses() {
        let signer = bundle(0x400);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let published = Date::from_millis(1);
        let local = builder.build_default(published).expect("build local");
        assert_eq!(local.router_info().addresses().len(), 0);
        assert_eq!(local.router_hash(), builder.local_router_hash().unwrap());
    }

    #[test]
    fn builder_rejects_floodfill_capability_advertisement() {
        let signer = bundle(0x401);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let mut options = Mapping::builder();
        options.insert("caps".to_owned(), "f".to_owned()).unwrap();
        let error = builder
            .build(Date::from_millis(1), options.build().unwrap())
            .unwrap_err();
        assert!(matches!(error, LocalRouterInfoError::InvalidMapping { .. }));
    }

    /// The controlled declaration is a single source of truth: every
    /// controlled publication path must emit `netId` and `router.version`.
    /// The pinned reference marks a record lacking either one unreachable at
    /// parse time (`libi2pd/RouterInfo.cpp:508`), which is the boundary
    /// Stopped at.
    #[test]
    fn controlled_router_options_declare_net_id_and_router_version() {
        let options = controlled_router_options().expect("controlled options");
        assert_eq!(options.get("netId"), Some(CONTROLLED_NET_ID));
        assert_eq!(
            options.get("router.version"),
            Some(CONTROLLED_ROUTER_VERSION)
        );
    }

    /// The declared level must track the implemented I2NP surface in both
    /// directions. If the surface loses a type the declaration claims, the
    /// claim is false. If the surface implements peer testing but the
    /// declaration stays below the level that introduced it, peers will skip
    /// peer testing for a router that answers it, which is the defect the
    /// M12 qualification exists to correct.
    #[test]
    fn controlled_router_version_matches_the_implemented_i2np_surface() {
        fn level(value: &str) -> u32 {
            let digits: String = value.chars().filter(char::is_ascii_digit).collect();
            digits.parse().expect("decimal version")
        }
        // The reference pairs the 0.9.62 level with peer testing, and
        // `RouterInfo::IsEligibleFloodfill` requires at least 0.9.62.
        const PEER_TESTING_LEVEL: u32 = 962;
        const PEER_TESTING_WIRE_CODE: u8 = 231;

        // The declared level must not outrun the peer-testing surface.
        assert!(
            i2pr_proto::MessageType::from_code(PEER_TESTING_WIRE_CODE)
                == i2pr_proto::MessageType::TunnelTest,
            "the declared level requires peer testing, so TunnelTest must exist"
        );
        // The declaration must reach the peer-testing level while the surface
        // has it, so a peer does not skip peer testing for this router.
        assert_eq!(level(CONTROLLED_ROUTER_VERSION), PEER_TESTING_LEVEL);
    }

    #[test]
    fn controlled_floodfill_builder_requires_role_permit_and_ssu2_address() {
        let signer = bundle(0x405);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let options =
            Mapping::from_entries(vec![("router.version".into(), "0.9.69".into())]).unwrap();
        let address_options = Mapping::from_entries(vec![
            ("caps".into(), "4".into()),
            ("host".into(), "127.0.0.1".into()),
            ("i".into(), crate::base64::encode(&[2; 32]).unwrap()),
            ("mtu".into(), "1280".into()),
            ("port".into(), "1234".into()),
            ("s".into(), crate::base64::encode(&[1; 32]).unwrap()),
            ("v".into(), "2".into()),
        ])
        .unwrap();
        let address =
            RouterAddress::new(10, Date::from_millis(100), "SSU2".into(), address_options).unwrap();
        let mut role = crate::FloodfillRoleController::new();
        let eligible = crate::FloodfillEligibilitySnapshot {
            controlled_qualification_permit: true,
            qualified_ssu2_address: true,
            direct_reachability: true,
            netdb_ready: true,
            storage_ready: true,
            maintenance_ready: true,
            resource_headroom: true,
            clock_sane: true,
            supervision_healthy: true,
        };
        assert_eq!(
            role.update(eligible),
            crate::FloodfillRoleEffect::ReadyToActivate
        );
        assert!(role.begin_activation());
        let permit = role.complete_activation().unwrap();
        let local = builder
            .build_floodfill(Date::from_millis(101), options, address, &permit)
            .unwrap();
        assert_eq!(local.router_info().options().get("caps"), Some("f"));
        assert_eq!(local.router_info().addresses().len(), 1);
    }

    fn qualified_ntcp2_test_address() -> RouterAddress {
        let options = Mapping::from_entries(vec![
            ("host".into(), "127.0.0.1".into()),
            ("i".into(), crate::base64::encode(&[3; 16]).unwrap()),
            ("port".into(), "23456".into()),
            ("s".into(), crate::base64::encode(&[4; 32]).unwrap()),
            ("v".into(), "2".into()),
        ])
        .unwrap();
        RouterAddress::new(10, Date::from_millis(100), "NTCP2".into(), options).unwrap()
    }

    #[test]
    fn controlled_dual_loopback_floodfill_builder_emits_only_f_with_both_addresses() {
        let signer = bundle(0x415);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let permit = active_role_permit();
        let local = builder
            .build_controlled_floodfill_with_dual_loopback_addresses(
                Date::from_millis(101),
                controlled_router_options().unwrap(),
                vec![
                    qualified_ssu2_test_address(),
                    qualified_ntcp2_test_address(),
                ],
                &permit,
            )
            .unwrap();
        assert_eq!(local.router_info().options().get("caps"), Some("f"));
        assert_eq!(local.router_info().addresses().len(), 2);
        assert!(
            local
                .router_info()
                .addresses()
                .iter()
                .any(|address| address.transport_style() == "SSU2")
        );
        assert!(
            local
                .router_info()
                .addresses()
                .iter()
                .any(|address| address.transport_style() == "NTCP2")
        );
        i2pr_crypto::verify_router_info(local.router_info()).unwrap();
    }

    /// The dual class-bearing floodfill form appends the
    /// enforced tier beside `f` and refuses a below-floor class with
    /// the same context the single-address capacity path uses.
    #[test]
    fn controlled_dual_floodfill_builder_appends_enforced_tier_beside_f() {
        let signer = bundle(0x417);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let permit = active_role_permit();
        let local = builder
            .build_controlled_floodfill_with_bandwidth_class_dual(
                Date::from_millis(101),
                controlled_router_options().unwrap(),
                vec![
                    qualified_ssu2_test_address(),
                    qualified_ntcp2_test_address(),
                ],
                &permit,
                BandwidthClass::N,
            )
            .unwrap();
        assert_eq!(local.router_info().options().get("caps"), Some("fN"));
        assert_eq!(local.router_info().addresses().len(), 2);
        i2pr_crypto::verify_router_info(local.router_info()).unwrap();
        assert_eq!(
            builder
                .build_controlled_floodfill_with_bandwidth_class_dual(
                    Date::from_millis(102),
                    controlled_router_options().unwrap(),
                    vec![
                        qualified_ssu2_test_address(),
                        qualified_ntcp2_test_address(),
                    ],
                    &permit,
                    BandwidthClass::L,
                )
                .unwrap_err(),
            LocalRouterInfoError::InvalidMapping {
                context: "floodfill bandwidth class below pinned Java floor"
            }
        );
    }

    /// The truthful-tier comparator form carries the class
    /// letter with no `f`, keeps both loopback addresses, verifies,
    /// and still refuses caller-supplied capability letters.
    #[test]
    fn controlled_addressed_builder_carries_tier_without_floodfill_flag() {
        let signer = bundle(0x418);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let local = builder
            .build_controlled_addressed_with_bandwidth_class(
                Date::from_millis(101),
                controlled_router_options().unwrap(),
                vec![
                    qualified_ssu2_test_address(),
                    qualified_ntcp2_test_address(),
                ],
                BandwidthClass::L,
            )
            .unwrap();
        assert_eq!(local.router_info().options().get("caps"), Some("L"));
        assert_eq!(local.router_info().addresses().len(), 2);
        i2pr_crypto::verify_router_info(local.router_info()).unwrap();
        let smuggled = Mapping::from_entries(vec![
            ("router.version".into(), "0.9.69".into()),
            ("netId".into(), "2".into()),
            ("caps".into(), "L".into()),
        ])
        .unwrap();
        assert_eq!(
            builder
                .build_controlled_addressed_with_bandwidth_class(
                    Date::from_millis(102),
                    smuggled,
                    vec![
                        qualified_ssu2_test_address(),
                        qualified_ntcp2_test_address(),
                    ],
                    BandwidthClass::L,
                )
                .unwrap_err(),
            LocalRouterInfoError::InvalidMapping { context: "caps" }
        );
        assert_eq!(
            builder
                .build_controlled_addressed_with_bandwidth_class(
                    Date::from_millis(103),
                    controlled_router_options().unwrap(),
                    vec![qualified_ssu2_test_address()],
                    BandwidthClass::L,
                )
                .unwrap_err(),
            LocalRouterInfoError::InvalidControlledTransportAddresses
        );
    }

    #[test]
    fn controlled_dual_loopback_floodfill_builder_rejects_unbound_ntcp2_shapes() {
        let signer = bundle(0x416);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let permit = active_role_permit();
        let options = controlled_router_options().unwrap();
        let invalid_host = Mapping::from_entries(vec![
            ("host".into(), "192.0.2.1".into()),
            ("i".into(), crate::base64::encode(&[3; 16]).unwrap()),
            ("port".into(), "23456".into()),
            ("s".into(), crate::base64::encode(&[4; 32]).unwrap()),
            ("v".into(), "2".into()),
        ])
        .unwrap();
        let bad_host =
            RouterAddress::new(10, Date::from_millis(100), "NTCP2".into(), invalid_host).unwrap();
        assert_eq!(
            builder
                .build_controlled_floodfill_with_dual_loopback_addresses(
                    Date::from_millis(101),
                    options.clone(),
                    vec![qualified_ssu2_test_address(), bad_host],
                    &permit,
                )
                .unwrap_err(),
            LocalRouterInfoError::InvalidControlledTransportAddresses
        );
        assert_eq!(
            builder
                .build_controlled_floodfill_with_dual_loopback_addresses(
                    Date::from_millis(101),
                    options.clone(),
                    vec![
                        qualified_ssu2_test_address(),
                        qualified_ntcp2_test_address(),
                        qualified_ntcp2_test_address()
                    ],
                    &permit,
                )
                .unwrap_err(),
            LocalRouterInfoError::InvalidControlledTransportAddresses
        );
        assert_eq!(
            builder
                .build_controlled_floodfill_with_dual_loopback_addresses(
                    Date::from_millis(101),
                    options,
                    vec![
                        qualified_ssu2_test_address(),
                        qualified_ntcp2_test_address()
                    ],
                    &permit,
                )
                .unwrap()
                .router_info()
                .options()
                .get("caps"),
            Some("f")
        );
    }

    fn qualified_ssu2_test_address() -> RouterAddress {
        let address_options = Mapping::from_entries(vec![
            ("caps".into(), "4".into()),
            ("host".into(), "127.0.0.1".into()),
            ("i".into(), crate::base64::encode(&[2; 32]).unwrap()),
            ("mtu".into(), "1280".into()),
            ("port".into(), "1234".into()),
            ("s".into(), crate::base64::encode(&[1; 32]).unwrap()),
            ("v".into(), "2".into()),
        ])
        .unwrap();
        RouterAddress::new(10, Date::from_millis(100), "SSU2".into(), address_options).unwrap()
    }

    /// The router's own published record must be able to name the
    /// endpoint at which a peer reaches it. The builder that carries the
    /// address is **not** the floodfill builder, so the `f` capability stays
    /// unreachable through it.
    #[test]
    fn the_addressed_builder_carries_one_qualified_ssu2_address() {
        let signer = bundle(0x520);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let options = controlled_router_options().expect("controlled options");
        let address = qualified_ssu2_test_address();
        let local = builder
            .build_with_ssu2_address(Date::from_millis(101), options, address.clone())
            .expect("the qualified address is accepted");
        assert_eq!(local.router_info().addresses().len(), 1);
        assert_eq!(
            local.router_info().addresses()[0].options().get("host"),
            Some("127.0.0.1")
        );
        assert_eq!(
            local.router_info().addresses()[0].options().get("caps"),
            Some("4")
        );
        // The builder signs the address list and no peer list: the router's
        // own introducer set is not this builder's business.
        assert_eq!(local.router_info().addresses().len(), 1);
    }

    /// The netdb's own qualification rule is the authority: an address it
    /// refuses is never signed.
    #[test]
    fn an_unqualified_address_is_never_signed() {
        let signer = bundle(0x521);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let options = controlled_router_options().expect("controlled options");
        // A capability string that is not exactly the family letter.
        let wrong_caps = Mapping::from_entries(vec![
            ("caps".into(), "4f".into()),
            ("host".into(), "127.0.0.1".into()),
            ("i".into(), crate::base64::encode(&[2; 32]).unwrap()),
            ("mtu".into(), "1280".into()),
            ("port".into(), "1234".into()),
            ("s".into(), crate::base64::encode(&[1; 32]).unwrap()),
            ("v".into(), "2".into()),
        ])
        .unwrap();
        let refused = RouterAddress::new(10, Date::from_millis(100), "SSU2".into(), wrong_caps)
            .expect("the address itself is well formed");
        assert!(matches!(
            builder.build_with_ssu2_address(Date::from_millis(101), options.clone(), refused),
            Err(LocalRouterInfoError::UnqualifiedAddress)
        ));
        // A transport style that is not SSU2.
        let ntcp2 = qualified_ntcp2_test_address();
        assert!(matches!(
            builder.build_with_ssu2_address(Date::from_millis(101), options, ntcp2),
            Err(LocalRouterInfoError::UnqualifiedAddress)
        ));
    }

    /// The capability letters the ordinary builder refuses stay refused
    /// here: the addressed builder is not a route to `caps=f`.
    #[test]
    fn the_addressed_builder_still_refuses_the_f_capability() {
        let signer = bundle(0x522);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let options = Mapping::from_entries(vec![
            ("caps".into(), "f".into()),
            ("router.version".into(), CONTROLLED_ROUTER_VERSION.into()),
        ])
        .unwrap();
        assert!(matches!(
            builder.build_with_ssu2_address(
                Date::from_millis(101),
                options,
                qualified_ssu2_test_address()
            ),
            Err(LocalRouterInfoError::InvalidMapping { context: "caps" })
        ));
    }

    /// The ordinary builder is unchanged: it still carries no address.
    #[test]
    fn the_ordinary_builder_still_carries_no_address() {
        let signer = bundle(0x523);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let options = controlled_router_options().expect("controlled options");
        let local = builder
            .build(Date::from_millis(101), options)
            .expect("the ordinary build succeeds");
        assert!(local.router_info().addresses().is_empty());
    }

    /// ADR 0030: the proof-gated builder emits exactly `fR` —
    /// the appended `R` is the only widening over the plain path.
    #[test]
    fn reachable_builder_emits_exactly_f_r_with_proof() {
        let signer = bundle(0x407);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let options = controlled_router_options().expect("controlled options");
        let address = qualified_ssu2_test_address();
        let permit = active_role_permit();
        let proof = LoopbackReachabilityProof::attest_confirmed_peer_test();
        let local = builder
            .build_floodfill_reachable(Date::from_millis(101), options, address, &permit, &proof)
            .expect("reachable build");
        assert_eq!(local.router_info().options().get("caps"), Some("fR"));
        assert_eq!(local.router_info().addresses().len(), 1);
    }

    #[test]
    fn capacity_tier_is_appended_only_with_role_and_address_gates() {
        let signer = bundle(0x410);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let options = controlled_router_options().expect("controlled options");
        let permit = active_role_permit();
        let tiered = builder
            .build_floodfill_with_bandwidth_class(
                Date::from_millis(101),
                options.clone(),
                qualified_ssu2_test_address(),
                &permit,
                BandwidthClass::N,
            )
            .expect("role-qualified floodfill with enforced class");
        assert_eq!(tiered.router_info().options().get("caps"), Some("fN"));

        let proof = LoopbackReachabilityProof::attest_confirmed_peer_test();
        let reachable = builder
            .build_floodfill_reachable_with_bandwidth_class(
                Date::from_millis(101),
                options,
                qualified_ssu2_test_address(),
                &permit,
                &proof,
                BandwidthClass::N,
            )
            .expect("role and reachability qualified tier");
        assert_eq!(reachable.router_info().options().get("caps"), Some("fRN"));

        assert!(matches!(
            builder.build_floodfill_with_bandwidth_class(
                Date::from_millis(101),
                controlled_router_options().unwrap(),
                RouterAddress::new(10, Date::from_millis(100), "SSU2".into(), Mapping::empty(),)
                    .unwrap(),
                &permit,
                BandwidthClass::N,
            ),
            Err(LocalRouterInfoError::UnqualifiedFloodfillAddress)
        ));
    }

    /// ADR 0030: the proof does not launder caller bytes. Any
    /// forbidden letter in the input options — including `R` itself —
    /// is rejected on both floodfill builders before anything is
    /// appended, so tiers and all other letters stay forbidden.
    #[test]
    fn reachable_builder_rejects_smuggled_letters() {
        for smuggled in ["R", "f", "L", "fR"] {
            let signer = bundle(0x408);
            let builder = LocalRouterInfoBuilder::new(&signer);
            let options =
                Mapping::from_entries(vec![("caps".to_owned(), smuggled.to_owned())]).unwrap();
            let permit = active_role_permit();
            let proof = LoopbackReachabilityProof::attest_confirmed_peer_test();
            assert!(
                matches!(
                    builder.build_floodfill(
                        Date::from_millis(101),
                        options.clone(),
                        qualified_ssu2_test_address(),
                        &permit,
                    ),
                    Err(LocalRouterInfoError::InvalidMapping { .. })
                ),
                "plain builder must reject caps={smuggled}"
            );
            assert!(
                matches!(
                    builder.build_floodfill_reachable(
                        Date::from_millis(101),
                        options,
                        qualified_ssu2_test_address(),
                        &permit,
                        &proof,
                    ),
                    Err(LocalRouterInfoError::InvalidMapping { .. })
                ),
                "reachable builder must reject caps={smuggled}"
            );
        }
    }

    /// ADR 0030: without proof there is no `R`. The
    /// reachable builder requires the proof argument by type, so this
    /// row pins the plain builder's output at exactly `f`.
    #[test]
    fn plain_builder_still_emits_f_only() {
        let signer = bundle(0x409);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let options = controlled_router_options().expect("controlled options");
        let permit = active_role_permit();
        let local = builder
            .build_floodfill(
                Date::from_millis(101),
                options,
                qualified_ssu2_test_address(),
                &permit,
            )
            .expect("plain build");
        assert_eq!(local.router_info().options().get("caps"), Some("f"));
    }

    #[test]
    fn controlled_floodfill_builder_rejects_style_only_ssu2_addresses() {
        let signer = bundle(0x406);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let options = Mapping::empty();
        let address =
            RouterAddress::new(10, Date::from_millis(100), "SSU2".into(), Mapping::empty())
                .unwrap();
        let role = active_role_permit();
        assert!(matches!(
            builder.build_floodfill(Date::from_millis(101), options, address, &role),
            Err(LocalRouterInfoError::UnqualifiedFloodfillAddress)
        ));
    }

    #[test]
    fn builder_rejects_unreviewed_capability_letters() {
        for forbidden in ['B', 'K', 'L', 'M', 'N', 'P', 'R', 'S', 'U', 'X'] {
            let signer = bundle(0x402);
            let builder = LocalRouterInfoBuilder::new(&signer);
            let mut options = Mapping::builder();
            let caps = format!("L{forbidden}");
            options.insert("caps".to_owned(), caps.clone()).unwrap();
            let error = builder
                .build(Date::from_millis(1), options.build().unwrap())
                .unwrap_err();
            assert!(
                matches!(error, LocalRouterInfoError::InvalidMapping { .. }),
                "expected rejection for caps={caps}, got {error:?}"
            );
        }
    }

    #[test]
    fn local_router_info_self_validates_through_normal_path() {
        let signer = bundle(0x403);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let local = builder
            .build_default(Date::from_millis(1))
            .expect("build local");
        // Round-trip through the validator with the router's own hash as
        // the expected key. This proves the §4.4 contract: there
        // is no privileged local bypass.
        let info = local.router_info().clone();
        let validated = ValidatedRouterInfo::from_router_info(
            info,
            Some(local.router_hash()),
            crate::router_info::ValidationContext::new(Date::from_millis(1)),
        )
        .expect("self-validate");
        assert_eq!(validated.key(), local.router_hash());
    }

    #[test]
    fn local_router_info_summary_reports_zero_addresses() {
        let signer = bundle(0x404);
        let local = LocalRouterInfoBuilder::new(&signer)
            .build_default(Date::from_millis(2))
            .expect("build local");
        let summary = LocalRouterInfoSummary::from_local(&local);
        assert_eq!(summary.address_count, 0);
        assert_eq!(summary.published, Date::from_millis(2));
        assert_eq!(summary.router_hash, local.router_hash());
    }

    #[test]
    fn builder_succeeds_with_allowed_router_version_option() {
        let signer = bundle(0x405);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let mut options = Mapping::builder();
        options
            .insert("router.version".to_owned(), "0.9.68".to_owned())
            .unwrap();
        let local = builder
            .build(Date::from_millis(1), options.build().unwrap())
            .expect("build with router.version");
        assert_eq!(
            local
                .router_info()
                .protocol_version()
                .unwrap()
                .unwrap()
                .as_str(),
            "0.9.68"
        );
    }

    fn public_qualified_ssu2_test_address() -> RouterAddress {
        let address_options = Mapping::from_entries(vec![
            ("caps".into(), "4".into()),
            ("host".into(), "9.9.9.9".into()),
            ("i".into(), crate::base64::encode(&[2; 32]).unwrap()),
            ("mtu".into(), "1280".into()),
            ("port".into(), "1234".into()),
            ("s".into(), crate::base64::encode(&[1; 32]).unwrap()),
            ("v".into(), "2".into()),
        ])
        .unwrap();
        RouterAddress::new(10, Date::from_millis(100), "SSU2".into(), address_options).unwrap()
    }

    fn public_published_ntcp2_test_address() -> RouterAddress {
        let options = Mapping::from_entries(vec![
            ("host".into(), "9.9.9.9".into()),
            ("i".into(), crate::base64::encode(&[3; 16]).unwrap()),
            ("port".into(), "23456".into()),
            ("s".into(), crate::base64::encode(&[4; 32]).unwrap()),
            ("v".into(), "2".into()),
        ])
        .unwrap();
        RouterAddress::new(10, Date::from_millis(100), "NTCP2".into(), options).unwrap()
    }

    #[test]
    fn public_bandwidth_letter_builder_carries_class_on_public_host() {
        let signer = bundle(0x5901);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let local = builder
            .build_with_published_dual_transport_bandwidth_class(
                Date::from_millis(101),
                controlled_router_options().unwrap(),
                public_qualified_ssu2_test_address(),
                public_published_ntcp2_test_address(),
                BandwidthClass::N,
            )
            .unwrap();
        let caps = local.router_info().options().get("caps").expect("caps");
        assert!(caps.contains('N'));
        assert!(!caps.contains('f'));
        assert_eq!(
            local.router_info().options().get("router.version"),
            Some(CONTROLLED_ROUTER_VERSION)
        );
        i2pr_crypto::verify_router_info(local.router_info()).unwrap();
    }

    #[test]
    fn public_bandwidth_letter_builder_refuses_loopback_host() {
        let signer = bundle(0x5902);
        let builder = LocalRouterInfoBuilder::new(&signer);
        assert_eq!(
            builder
                .build_with_published_dual_transport_bandwidth_class(
                    Date::from_millis(102),
                    controlled_router_options().unwrap(),
                    qualified_ssu2_test_address(),
                    qualified_ntcp2_test_address(),
                    BandwidthClass::N,
                )
                .unwrap_err(),
            LocalRouterInfoError::InvalidPublishedTransportAddresses
        );
    }

    #[test]
    fn public_bandwidth_letter_dual_loopback_still_rejects_public_host() {
        let addresses = vec![
            public_qualified_ssu2_test_address(),
            public_published_ntcp2_test_address(),
        ];
        assert!(
            !LocalRouterInfoBuilder::dual_loopback_addresses_valid(&addresses),
            "the loopback gate must not admit a public host"
        );
    }

    #[test]
    fn public_bandwidth_letter_builder_refuses_smuggled_floodfill_flag() {
        let signer = bundle(0x5903);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let smuggled = Mapping::from_entries(vec![
            ("router.version".into(), CONTROLLED_ROUTER_VERSION.into()),
            ("netId".into(), "2".into()),
            ("caps".into(), "f".into()),
        ])
        .unwrap();
        assert!(matches!(
            builder.build_with_published_dual_transport_bandwidth_class(
                Date::from_millis(103),
                smuggled,
                public_qualified_ssu2_test_address(),
                public_published_ntcp2_test_address(),
                BandwidthClass::N,
            ),
            Err(LocalRouterInfoError::InvalidMapping { context: "caps" })
        ));
    }

    #[test]
    fn public_bandwidth_letter_builder_refuses_smuggled_capacity_letter() {
        let signer = bundle(0x5904);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let smuggled = Mapping::from_entries(vec![
            ("router.version".into(), CONTROLLED_ROUTER_VERSION.into()),
            ("netId".into(), "2".into()),
            ("caps".into(), "O".into()),
        ])
        .unwrap();
        // The classed builder validates first and then appends the letter
        // its own governor issued. A caller that already carries a
        // bandwidth tier would publish two on one record, so the shared
        // authority refuses it before either builder composes.
        assert!(matches!(
            builder.build_with_published_dual_transport_bandwidth_class(
                Date::from_millis(104),
                smuggled.clone(),
                public_qualified_ssu2_test_address(),
                public_published_ntcp2_test_address(),
                BandwidthClass::N,
            ),
            Err(LocalRouterInfoError::InvalidMapping { context: "caps" })
        ));
        assert!(matches!(
            builder.build(Date::from_millis(104), smuggled),
            Err(LocalRouterInfoError::InvalidMapping { context: "caps" })
        ));
    }

    #[test]
    fn public_reachable_bandwidth_builder_emits_r_beside_class() {
        let signer = bundle(0x5905);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let proof = PeerTestReachabilityProof::attest_public_peer_test();
        let local = builder
            .build_with_published_dual_transport_reachable_bandwidth_class(
                Date::from_millis(105),
                controlled_router_options().unwrap(),
                public_qualified_ssu2_test_address(),
                public_published_ntcp2_test_address(),
                &proof,
                BandwidthClass::N,
            )
            .expect("the reachable classed record builds");
        assert_eq!(local.router_info().options().get("caps"), Some("RN"));
        assert_eq!(
            local.router_info().options().get("router.version"),
            Some(CONTROLLED_ROUTER_VERSION)
        );
        assert_eq!(local.router_info().addresses().len(), 2);
        i2pr_crypto::verify_router_info(local.router_info()).unwrap();
    }

    #[test]
    fn public_reachable_bandwidth_builder_refuses_smuggled_letters_and_loopback() {
        let signer = bundle(0x5906);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let proof = PeerTestReachabilityProof::attest_public_peer_test();
        for smuggled in ["R", "f", "fR", "O"] {
            let options = Mapping::from_entries(vec![
                ("router.version".into(), CONTROLLED_ROUTER_VERSION.into()),
                ("netId".into(), "2".into()),
                ("caps".into(), smuggled.into()),
            ])
            .unwrap();
            assert!(
                matches!(
                    builder.build_with_published_dual_transport_reachable_bandwidth_class(
                        Date::from_millis(106),
                        options,
                        public_qualified_ssu2_test_address(),
                        public_published_ntcp2_test_address(),
                        &proof,
                        BandwidthClass::N,
                    ),
                    Err(LocalRouterInfoError::InvalidMapping { context: "caps" })
                ),
                "reachable builder must reject caps={smuggled}"
            );
        }
        assert_eq!(
            builder
                .build_with_published_dual_transport_reachable_bandwidth_class(
                    Date::from_millis(107),
                    controlled_router_options().unwrap(),
                    qualified_ssu2_test_address(),
                    qualified_ntcp2_test_address(),
                    &proof,
                    BandwidthClass::N,
                )
                .unwrap_err(),
            LocalRouterInfoError::InvalidPublishedTransportAddresses
        );
    }

    #[test]
    fn public_classless_dual_builder_never_emits_r() {
        let signer = bundle(0x5907);
        let builder = LocalRouterInfoBuilder::new(&signer);
        let local = builder
            .build_with_published_dual_transport_addresses(
                Date::from_millis(108),
                controlled_router_options().unwrap(),
                public_qualified_ssu2_test_address(),
                public_published_ntcp2_test_address(),
            )
            .expect("the classless dual record builds");
        assert!(
            local
                .router_info()
                .options()
                .get("caps")
                .is_none_or(str::is_empty),
            "a classless record must never carry R"
        );
        assert_eq!(
            local.router_info().options().get("router.version"),
            Some(CONTROLLED_ROUTER_VERSION)
        );
    }

    fn public_ssu2_test_address_with_caps(host: &str, caps: &str) -> RouterAddress {
        let address_options = Mapping::from_entries(vec![
            ("caps".into(), caps.into()),
            ("host".into(), host.into()),
            ("i".into(), crate::base64::encode(&[2; 32]).unwrap()),
            ("mtu".into(), "1280".into()),
            ("port".into(), "1234".into()),
            ("s".into(), crate::base64::encode(&[1; 32]).unwrap()),
            ("v".into(), "2".into()),
        ])
        .unwrap();
        RouterAddress::new(10, Date::from_millis(100), "SSU2".into(), address_options).unwrap()
    }

    fn public_ntcp2_test_address_with_host(host: &str) -> RouterAddress {
        let options = Mapping::from_entries(vec![
            ("host".into(), host.into()),
            ("i".into(), crate::base64::encode(&[3; 16]).unwrap()),
            ("port".into(), "23456".into()),
            ("s".into(), crate::base64::encode(&[4; 32]).unwrap()),
            ("v".into(), "2".into()),
        ])
        .unwrap();
        RouterAddress::new(10, Date::from_millis(100), "NTCP2".into(), options).unwrap()
    }

    #[test]
    fn public_dual_builders_accept_truthful_direct_and_role_caps() {
        let signer = bundle(0x5908);
        let builder = LocalRouterInfoBuilder::new(&signer);
        for caps in ["4", "4B", "B", "BC", "4BC"] {
            let ssu2 = public_ssu2_test_address_with_caps("9.9.9.9", caps);
            let ntcp2 = public_ntcp2_test_address_with_host("9.9.9.9");
            let local = builder
                .build_with_published_dual_transport_addresses(
                    Date::from_millis(109),
                    controlled_router_options().unwrap(),
                    ssu2.clone(),
                    ntcp2.clone(),
                )
                .unwrap_or_else(|error| panic!("dual builder refused caps={caps}: {error:?}"));
            assert_eq!(
                local.router_info().addresses()[0].options().get("caps"),
                Some(caps)
            );
            let classed = builder
                .build_with_published_dual_transport_bandwidth_class(
                    Date::from_millis(110),
                    controlled_router_options().unwrap(),
                    ssu2.clone(),
                    ntcp2.clone(),
                    BandwidthClass::N,
                )
                .unwrap_or_else(|error| panic!("classed builder refused caps={caps}: {error:?}"));
            assert_eq!(
                classed.router_info().addresses()[0].options().get("caps"),
                Some(caps)
            );
            let proof = PeerTestReachabilityProof::attest_public_peer_test();
            let reachable = builder
                .build_with_published_dual_transport_reachable_bandwidth_class(
                    Date::from_millis(111),
                    controlled_router_options().unwrap(),
                    ssu2,
                    ntcp2,
                    &proof,
                    BandwidthClass::N,
                )
                .unwrap_or_else(|error| panic!("reachable builder refused caps={caps}: {error:?}"));
            assert_eq!(
                reachable.router_info().addresses()[0].options().get("caps"),
                Some(caps)
            );
        }
        let v6 = "2606:4700:4700::1111";
        let local = builder
            .build_with_ssu2_relay_role_address(
                Date::from_millis(112),
                controlled_router_options().unwrap(),
                public_ssu2_test_address_with_caps(v6, "6BC"),
            )
            .expect("IPv6 role-qualified SSU2 address builds");
        assert_eq!(
            local.router_info().addresses()[0].options().get("caps"),
            Some("6BC")
        );
        let relay = public_ssu2_test_address_with_caps("9.9.9.9", "4BC");
        assert!(
            builder
                .build_with_ssu2_relay_role_address(
                    Date::from_millis(113),
                    controlled_router_options().unwrap(),
                    relay.clone(),
                )
                .is_ok()
        );
        assert!(matches!(
            builder.build_with_ssu2_address(
                Date::from_millis(114),
                controlled_router_options().unwrap(),
                relay,
            ),
            Err(LocalRouterInfoError::UnqualifiedAddress)
        ));
    }
}
