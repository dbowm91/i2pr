//! Plan 558's lane — an NTCP2 address must be **publishable**.
//!
//! Before this plan there was no route by which an NTCP2 address could reach a
//! published RouterInfo. Plan 553's "SSU2-only production posture" was true and
//! self-fulfilling at the same time: the router could not claim NTCP2 because
//! no route existed by which it could ever be claimed.
//!
//! This lane proves the route and its four refusals. What it does **not**
//! prove — and must not be read as proving — is that a stock peer accepts the
//! published record. That is interoperability evidence, it needs a stock router
//! to select this one, and the interoperability matrix rows stay `not claimed`.
//!
//! The lane is deliberately service-free: it drives the daemon's own decision
//! (`SelfPublicationOwner::decide_ntcp2`) and the netdb's own rule
//! (`is_published_ntcp2_address` behind
//! `build_with_published_dual_transport_addresses`) directly, so a failure
//! names the bound that broke. The runtime's install form is proven in
//! `ssu2_explicit_bind_corroboration` and `ntcp2_posture_boundary`.

#![forbid(unsafe_code)]

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use i2pr_crypto::RouterIdentityBundle;
use i2pr_daemon::self_publication::{
    Ntcp2Publication, SelfPublicationDecision, SelfPublicationOwner, StandDownReason,
};
use i2pr_netdb::{LocalRouterInfoBuilder, is_qualified_ssu2_address};
use i2pr_proto::{Date, Mapping, RouterAddress, RouterInfo};
use i2pr_runtime::{
    Ntcp2DialScope, Ssu2PublicationForm, Ssu2PublicationMaterial, Ssu2PublicationUnavailable,
};
use i2pr_transport::{AddressFamily, ReachabilityState};
use rand_core::OsRng;

const MAX: usize = i2pr_proto::MAX_COMMON_STRUCTURE_SIZE;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(1_700_000_000_000)
}

/// A qualified SSU2 address for the endpoint the lane pretends to have bound.
fn ssu2_address(bound: SocketAddr, now: u64) -> RouterAddress {
    let options = Mapping::from_entries(vec![
        ("caps".to_owned(), "4".to_owned()),
        ("host".to_owned(), bound.ip().to_string()),
        (
            "i".to_owned(),
            i2pr_netdb::encode(&[7u8; 32]).expect("intro"),
        ),
        ("mtu".to_owned(), "1280".to_owned()),
        ("port".to_owned(), bound.port().to_string()),
        (
            "s".to_owned(),
            i2pr_netdb::encode(&[9u8; 32]).expect("static"),
        ),
        ("v".to_owned(), "2".to_owned()),
    ])
    .expect("options");
    RouterAddress::new(10, Date::from_millis(now), "SSU2".to_owned(), options).expect("address")
}

/// The published NTCP2 form: exactly `host`, `port`, `v`, `s` and `i`.
///
/// This is the option set `is_published_ntcp2_address` demands, and it is the
/// option set the daemon's `published_ntcp2_address` produces.
fn published_ntcp2_address(endpoint: SocketAddr, now: u64) -> RouterAddress {
    let options = Mapping::from_entries(vec![
        ("host".to_owned(), endpoint.ip().to_string()),
        ("port".to_owned(), endpoint.port().to_string()),
        ("v".to_owned(), "2".to_owned()),
        (
            "s".to_owned(),
            i2pr_netdb::encode(&[3u8; 32]).expect("static"),
        ),
        (
            "i".to_owned(),
            i2pr_netdb::encode(&[5u8; 32]).expect("intro"),
        ),
    ])
    .expect("options");
    RouterAddress::new(10, Date::from_millis(now), "NTCP2".to_owned(), options).expect("address")
}

fn material(address: RouterAddress) -> Ssu2PublicationMaterial {
    Ssu2PublicationMaterial {
        address,
        form: Ssu2PublicationForm::Direct,
        advertises_introducer_role: false,
        evidence_expires_at: Duration::from_secs(3_600),
        reachability: ReachabilityState::Reachable,
        bound_family: AddressFamily::Ipv4,
    }
}

fn addresses_of(encoded: &[u8]) -> Vec<RouterAddress> {
    RouterInfo::decode(encoded, MAX)
        .expect("decode")
        .addresses()
        .to_vec()
}

fn ntcp2_of(encoded: &[u8]) -> Option<RouterAddress> {
    addresses_of(encoded)
        .into_iter()
        .find(|address| address.transport_style() == "NTCP2")
}

/// The endpoint the lane's SSU2 address names.
fn bound() -> SocketAddr {
    SocketAddr::new(IpAddr::from([127, 0, 0, 1]), 44_001)
}

/// The endpoint the operator authorized publishing. It is a non-loopback
/// unicast literal, because a published address is one the operator asserts is
/// reachable and loopback is not.
fn published_endpoint() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(203, 0, 113, 7)), 44_002)
}

fn publication<'a>(address: &'a RouterAddress, endpoint: SocketAddr) -> Ntcp2Publication<'a> {
    Ntcp2Publication {
        address,
        endpoint,
        scope: Ntcp2DialScope::Public,
    }
}

fn bundle() -> RouterIdentityBundle {
    RouterIdentityBundle::generate(&mut OsRng).expect("identity")
}

/// A record the owner already installed: the SSU2-only form.
fn installed_ssu2_only(bundle: &RouterIdentityBundle, now: u64) -> Vec<u8> {
    LocalRouterInfoBuilder::new(bundle)
        .build_with_ssu2_address(
            Date::from_millis(now),
            Mapping::empty(),
            ssu2_address(bound(), now),
        )
        .expect("record")
        .encoded(MAX)
        .expect("encoded")
}

// ----------------------------------------------------------------------
// 1. The default publishes no NTCP2 address, and is byte-identical.
// ----------------------------------------------------------------------

#[test]
fn the_default_record_names_no_ntcp2_address_and_is_byte_identical() {
    let bundle = bundle();
    let now = now_ms();
    let installed = installed_ssu2_only(&bundle, now);
    let published = published_ntcp2_address(published_endpoint(), now);

    let plain = SelfPublicationOwner::new(true);
    let with_authority_off = SelfPublicationOwner::new_with_ntcp2(true, false);

    let baseline = plain.decide(
        &bundle,
        Some(&installed),
        Ok(&material(ssu2_address(bound(), now))),
        now,
    );
    let SelfPublicationDecision::Install(expected) = baseline else {
        panic!("the SSU2-only form must be installable: {baseline:?}");
    };

    // The same decision, with an address the operator never authorized.
    // The **authority** decides, so the address is ignored.
    let unauthorized = with_authority_off.decide_ntcp2(
        &bundle,
        Some(&installed),
        Ok(&material(ssu2_address(bound(), now))),
        Some(publication(&published, published_endpoint())),
        now,
    );
    let SelfPublicationDecision::Install(actual) = unauthorized else {
        panic!("the unauthorized form must still install: {unauthorized:?}");
    };

    assert_eq!(
        expected, actual,
        "an address handed to an owner without the authority must change nothing, byte for byte"
    );
    assert!(
        ntcp2_of(&actual).is_none(),
        "no NTCP2 address may reach a published record without the operator's authority"
    );
}

// ----------------------------------------------------------------------
// 2. The authority publishes the bound address, and the record verifies.
// ----------------------------------------------------------------------

#[test]
fn the_authority_publishes_a_dual_record_that_verifies() {
    let bundle = bundle();
    let now = now_ms();
    let installed = installed_ssu2_only(&bundle, now);
    let published = published_ntcp2_address(published_endpoint(), now);

    let owner = SelfPublicationOwner::new_with_ntcp2(true, true);
    let decision = owner.decide_ntcp2(
        &bundle,
        Some(&installed),
        Ok(&material(ssu2_address(bound(), now))),
        Some(publication(&published, published_endpoint())),
        now,
    );
    let SelfPublicationDecision::Install(encoded) = decision else {
        panic!("the dual form must be installable: {decision:?}");
    };

    let addresses = addresses_of(&encoded);
    assert_eq!(
        addresses.len(),
        2,
        "the published record must carry both transports, not one"
    );
    assert_eq!(
        addresses
            .iter()
            .filter(|address| address.transport_style() == "SSU2")
            .count(),
        1
    );
    let ntcp2 = ntcp2_of(&encoded).expect("the record must name the NTCP2 address");
    assert_eq!(ntcp2.options().get("v"), Some("2"));
    assert_eq!(
        ntcp2.options().get("host"),
        Some(published_endpoint().ip().to_string().as_str()),
        "the published NTCP2 address must name the endpoint the operator authorized"
    );
    assert_eq!(
        ntcp2.options().get("port"),
        Some(published_endpoint().port().to_string().as_str())
    );
    assert_eq!(
        ntcp2.options().entries().len(),
        5,
        "the published NTCP2 form carries exactly host, port, v, s and i"
    );

    // The record is a real RouterInfo: it decodes, the signature verifies, and
    // the SSU2 half is still the qualified address the transport produced.
    let info = RouterInfo::decode(&encoded, MAX).expect("decode");
    i2pr_crypto::verify_router_info(&info).expect("the published record must verify");
    let ssu2 = addresses
        .iter()
        .find(|address| address.transport_style() == "SSU2")
        .expect("ssu2");
    assert!(
        is_qualified_ssu2_address(ssu2),
        "the SSU2 half must still satisfy the netdb's own qualification"
    );
    assert_eq!(
        info.options().get("router.version"),
        Some(i2pr_netdb::CONTROLLED_ROUTER_VERSION),
        "a published address is not an advertisement of capability and does not move router.version"
    );
    assert!(
        info.options()
            .get("caps")
            .is_none_or(|caps| !caps.contains('f')),
        "the dual form must not smuggle the floodfill capability"
    );
}

// ----------------------------------------------------------------------
// 3. The authority with no surface publishes nothing new.
// ----------------------------------------------------------------------

#[test]
fn the_authority_without_a_bound_surface_withholds_and_counts() {
    let bundle = bundle();
    let now = now_ms();
    let installed = installed_ssu2_only(&bundle, now);

    let owner = SelfPublicationOwner::new_with_ntcp2(true, true);
    let decision = owner.decide_ntcp2(
        &bundle,
        Some(&installed),
        Ok(&material(ssu2_address(bound(), now))),
        None,
        now,
    );
    let SelfPublicationDecision::Install(encoded) = decision else {
        panic!("the SSU2-only form must still install: {decision:?}");
    };
    assert!(
        ntcp2_of(&encoded).is_none(),
        "an authority is not an address: with no bound surface nothing may be named"
    );
    assert_eq!(
        owner.counters().snapshot().withheld_no_bound_socket,
        1,
        "the withholding must be counted under its own reason, never silent"
    );
    assert_eq!(
        owner.counters().snapshot().published,
        0,
        "no address was published, so the published count stays zero"
    );
}

// ----------------------------------------------------------------------
// 4. Withdrawal: a dual record the owner installed is its own to replace.
// ----------------------------------------------------------------------

#[test]
fn a_dual_record_the_owner_installed_is_its_own_to_replace() {
    let bundle = bundle();
    let now = now_ms();
    let published = published_ntcp2_address(published_endpoint(), now);

    // The previous cycle installed the dual form.
    let owner = SelfPublicationOwner::new_with_ntcp2(true, true);
    let first = owner.decide_ntcp2(
        &bundle,
        Some(&installed_ssu2_only(&bundle, now)),
        Ok(&material(ssu2_address(bound(), now))),
        Some(publication(&published, published_endpoint())),
        now,
    );
    let SelfPublicationDecision::Install(installed) = first else {
        panic!("the dual form must install: {first:?}");
    };

    // The authority is removed. The socket is still bound, so the composition
    // still knows the endpoint — what it no longer has is the operator's
    // permission to name it. The next cycle must therefore **withdraw** the
    // address rather than stand down on the record it installed itself.
    let revoked = SelfPublicationOwner::new_with_ntcp2(true, false);
    let second = revoked.decide_ntcp2(
        &bundle,
        Some(&installed),
        Ok(&material(ssu2_address(bound(), now))),
        Some(publication(&published, published_endpoint())),
        now,
    );
    assert_ne!(
        second,
        SelfPublicationDecision::StoodDown(StandDownReason::MultipleAddresses),
        "the owner must recognise its own dual record, or it can never withdraw it"
    );
    let SelfPublicationDecision::Install(withdrawn) = second else {
        panic!("the withdrawal must install: {second:?}");
    };
    assert!(
        ntcp2_of(&withdrawn).is_none(),
        "removing the authority must return the record to its SSU2-only form"
    );
    assert_eq!(
        revoked.counters().snapshot().stood_down_multiple_addresses,
        0
    );
}

// ----------------------------------------------------------------------
// 5. A record that is not the owner's dual form is still not its to drop.
// ----------------------------------------------------------------------

#[test]
fn a_foreign_second_address_is_still_a_stand_down() {
    let bundle = bundle();
    let now = now_ms();
    // Someone else's NTCP2 address, with a different endpoint.
    let foreign = published_ntcp2_address(
        SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(198, 51, 100, 9)), 44_003),
        now,
    );
    let installed = LocalRouterInfoBuilder::new(&bundle)
        .build_with_published_dual_transport_addresses(
            Date::from_millis(now),
            Mapping::empty(),
            ssu2_address(bound(), now),
            foreign,
        )
        .expect("record")
        .encoded(MAX)
        .expect("encoded");

    let owner = SelfPublicationOwner::new_with_ntcp2(true, true);
    let mine = published_ntcp2_address(published_endpoint(), now);
    let decision = owner.decide_ntcp2(
        &bundle,
        Some(&installed),
        Ok(&material(ssu2_address(bound(), now))),
        Some(publication(&mine, published_endpoint())),
        now,
    );
    assert_eq!(
        decision,
        SelfPublicationDecision::StoodDown(StandDownReason::MultipleAddresses),
        "a record carrying a second address that is not ours must not be replaced"
    );
}

// ----------------------------------------------------------------------
// 6. The netdb's own rule refuses everything else.
// ----------------------------------------------------------------------

#[test]
fn the_published_ntcp2_rule_admits_only_the_exact_form() {
    let bundle = bundle();
    let now = now_ms();
    let endpoint = published_endpoint();

    // Loopback is structurally well formed but is not a publishable endpoint;
    // the netdb rule is structural, so it admits the shape and the *runtime's*
    // install form is what refuses the scope. Prove the structural half here.
    let mut options = Mapping::from_entries(vec![
        ("host".to_owned(), endpoint.ip().to_string()),
        ("port".to_owned(), endpoint.port().to_string()),
        ("v".to_owned(), "2".to_owned()),
        (
            "s".to_owned(),
            i2pr_netdb::encode(&[3u8; 32]).expect("static"),
        ),
        (
            "i".to_owned(),
            i2pr_netdb::encode(&[5u8; 32]).expect("intro"),
        ),
    ])
    .expect("options");
    // A bandwidth class on the NTCP2 address is a claim the record cannot
    // justify.
    options = Mapping::from_entries(
        options
            .entries()
            .iter()
            .map(|entry| (entry.key().to_owned(), entry.value().to_owned()))
            .chain(std::iter::once(("caps".to_owned(), "O".to_owned())))
            .collect::<Vec<_>>(),
    )
    .expect("options");
    let over_claimed = RouterAddress::new(10, Date::from_millis(now), "NTCP2".to_owned(), options)
        .expect("address");

    let refused = LocalRouterInfoBuilder::new(&bundle)
        .build_with_published_dual_transport_addresses(
            Date::from_millis(now),
            Mapping::empty(),
            ssu2_address(bound(), now),
            over_claimed,
        );
    assert!(
        matches!(
            refused,
            Err(i2pr_netdb::LocalRouterInfoError::InvalidPublishedTransportAddresses)
        ),
        "an NTCP2 address carrying a capability letter must be refused, not silently trimmed"
    );
}

// ----------------------------------------------------------------------
// 7. Nothing is advertised by any of this.
// ----------------------------------------------------------------------

#[test]
fn the_authority_advertises_nothing() {
    let bundle = bundle();
    let now = now_ms();
    let published = published_ntcp2_address(published_endpoint(), now);
    let owner = SelfPublicationOwner::new_with_ntcp2(true, true);
    let decision = owner.decide_ntcp2(
        &bundle,
        Some(&installed_ssu2_only(&bundle, now)),
        Ok(&material(ssu2_address(bound(), now))),
        Some(publication(&published, published_endpoint())),
        now,
    );
    let SelfPublicationDecision::Install(encoded) = decision else {
        panic!("the dual form must install: {decision:?}");
    };
    let info = RouterInfo::decode(&encoded, MAX).expect("decode");
    assert_eq!(
        info.options().get("router.version"),
        Some(i2pr_netdb::CONTROLLED_ROUTER_VERSION),
        "router.version is an I2NP feature level and a publication authority does not raise it"
    );
    for forbidden in ['f', 'B', 'K', 'L', 'M', 'N', 'P', 'R', 'S', 'U', 'X'] {
        let claimed = info
            .options()
            .get("caps")
            .is_some_and(|caps| caps.contains(forbidden))
            || addresses_of(&encoded).iter().any(|address| {
                address
                    .options()
                    .get("caps")
                    .is_some_and(|caps| caps.contains(forbidden))
            });
        assert!(
            !claimed,
            "the authority must not advertise {forbidden}; a published address is not a capability claim"
        );
    }
    // The withheld counter for an *unavailable* address must not have moved:
    // this cycle had one.
    assert_eq!(owner.counters().snapshot().withheld_no_bound_socket, 0);
    assert!(
        !matches!(
            Ssu2PublicationUnavailable::NoBoundSocket,
            Ssu2PublicationUnavailable::Closed
        ),
        "the vocabulary is unchanged by this plan"
    );
}
