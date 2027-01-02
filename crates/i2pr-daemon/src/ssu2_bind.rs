//! SSU2 enabled-service bind: identity, socket start, bound RouterInfo install.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;

use i2pr_storage::{IdentityStore, Ssu2TransportIdentityStore};

use crate::i2pcontrol_inspection::InspectionHandles;
use crate::router_i2np::{
    OperatorBindSessionParams, Ssu2DaemonService, Ssu2ServiceError,
    generate_controlled_identity_with_keys, generate_mtu_qualification_identity_with_keys,
    generate_operator_bind_identity_with_keys, generate_private_lan_identity_with_keys,
};

const SSU2_PREBIND_ROUTER_INFO_PORT: u16 = 44_001;

fn log_session_address_form(router_info: &[u8], bind_ip: std::net::IpAddr) {
    let Ok(info) = i2pr_proto::RouterInfo::decode(
        router_info,
        i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
    ) else {
        return;
    };
    let Some(address) = info
        .addresses()
        .iter()
        .find(|address| address.transport_style() == "SSU2")
    else {
        return;
    };
    let form = match address.options().get("host") {
        None => "unpublished",
        Some(host) if host == bind_ip.to_string() => "lan-bind",
        Some(_) => "declared-external",
    };
    tracing::info!(form, "operator session address");
}

fn identity_for_bind(
    ssu2_config: &crate::config::Ssu2Config,
    bundle: &i2pr_crypto::RouterIdentityBundle,
    host: &str,
    port: u16,
    transport: &i2pr_storage::Ssu2TransportIdentityMaterial,
    capabilities: i2pr_runtime::Ssu2LiveCapabilities,
) -> Result<i2pr_runtime::Ssu2IdentityMaterial, Ssu2ServiceError> {
    if ssu2_config.qualification_profile == crate::config::Ssu2QualificationProfile::PrivateLan {
        generate_private_lan_identity_with_keys(bundle, host, port, transport)
    } else if ssu2_config.public_bind {
        let params = OperatorBindSessionParams {
            external_ipv4: ssu2_config.external_ipv4,
            declared_external_suppressed: false,
            capabilities,
        };
        generate_operator_bind_identity_with_keys(bundle, host, port, transport, params)
    } else if let Some(mtu) = ssu2_config.qualification_mtu {
        generate_mtu_qualification_identity_with_keys(bundle, host, port, transport, mtu)
    } else {
        generate_controlled_identity_with_keys(bundle, host, port, transport)
    }
}

pub(crate) struct Ssu2BindInputs<'a> {
    pub ssu2_config: crate::config::Ssu2Config,
    pub data_dir: PathBuf,
    pub controlled_floodfill: bool,
    pub bandwidth: Option<i2pr_runtime::BandwidthGovernor>,
    pub children: &'a i2pr_runtime::ChildScope,
    pub inspection: &'a Arc<InspectionHandles>,
}

pub(crate) struct Ssu2BindOutcome {
    pub handle: crate::router_i2np::Ssu2DaemonHandle,
    pub bundle: Arc<i2pr_crypto::RouterIdentityBundle>,
    pub router_hash: i2pr_proto::Hash,
    pub local_router_hash: [u8; 32],
    pub base_router_info: Vec<u8>,
    pub transit_bandwidth: Option<i2pr_runtime::BandwidthGovernor>,
}

pub(crate) async fn bind_ssu2_service(
    inputs: Ssu2BindInputs<'_>,
) -> Result<Ssu2BindOutcome, i2pr_runtime::ServiceResult> {
    let Ssu2BindInputs {
        ssu2_config,
        data_dir,
        controlled_floodfill,
        bandwidth,
        children,
        inspection,
    } = inputs;

    let store = IdentityStore::in_data_dir(&data_dir);
    let bundle = match store.load() {
        Ok(bundle) => bundle,
        Err(error) => {
            let detail =
                i2pr_core::HealthDetail::new(format!("SSU2 router identity unavailable: {error}"))
                    .ok();
            return Err(i2pr_runtime::ServiceResult::Failed(
                i2pr_core::ServiceFailure::new(
                    i2pr_core::ServiceFailureCategory::InvalidState,
                    detail,
                ),
            ));
        }
    };
    let bundle = Arc::new(bundle);
    let router_hash = match bundle.identity().hash() {
        Ok(hash) => hash,
        Err(_) => {
            let detail = i2pr_core::HealthDetail::new("SSU2 router identity hash unavailable").ok();
            return Err(i2pr_runtime::ServiceResult::Failed(
                i2pr_core::ServiceFailure::new(
                    i2pr_core::ServiceFailureCategory::InvalidState,
                    detail,
                ),
            ));
        }
    };
    let transport_store = Ssu2TransportIdentityStore::in_data_dir(&data_dir);
    let transport_identity =
        match transport_store.load_or_generate(*router_hash.as_bytes(), &mut i2pr_crypto::OsRng) {
            Ok(identity) => identity,
            Err(error) => {
                let detail = i2pr_core::HealthDetail::new(format!(
                    "SSU2 transport identity unavailable: {error}"
                ))
                .ok();
                return Err(i2pr_runtime::ServiceResult::Failed(
                    i2pr_core::ServiceFailure::new(
                        i2pr_core::ServiceFailureCategory::InvalidState,
                        detail,
                    ),
                ));
            }
        };
    // Seed the runtime with a valid local identity, then replace
    // its RouterInfo from the OS-reported socket endpoint before
    // readiness or any owned product receives the handle.
    let bind_ip = ssu2_config.bind_ipv4.or(ssu2_config.bind_ipv6);
    let Some(bind_ip) = bind_ip else {
        let detail = i2pr_core::HealthDetail::new("SSU2 service has no loopback bind").ok();
        return Err(i2pr_runtime::ServiceResult::Failed(
            i2pr_core::ServiceFailure::new(i2pr_core::ServiceFailureCategory::InvalidState, detail),
        ));
    };
    let initial_host = bind_ip.to_string();
    let initial_port = if ssu2_config.port == 0 {
        SSU2_PREBIND_ROUTER_INFO_PORT
    } else {
        ssu2_config.port
    };
    let identity = match identity_for_bind(
        &ssu2_config,
        &bundle,
        &initial_host,
        initial_port,
        &transport_identity,
        i2pr_runtime::Ssu2LiveCapabilities::NONE,
    ) {
        Ok(identity) => identity,
        Err(error) => {
            let detail =
                i2pr_core::HealthDetail::new(format!("SSU2 identity failed: {error}")).ok();
            return Err(i2pr_runtime::ServiceResult::Failed(
                i2pr_core::ServiceFailure::new(
                    i2pr_core::ServiceFailureCategory::InvalidState,
                    detail,
                ),
            ));
        }
    };
    // The introducer (Bob) role owner needs this
    // router's own hash to bind the relay blocks it admits.
    // The identity is moved into the runtime service below,
    // so the hash is taken first.
    let local_router_hash = *identity.router_hash.as_bytes();
    // The transit composition needs the same
    // bandwidth governor the SSU2 owner enforces against.
    // The governor is moved into the SSU2 service below, so
    // the composition keeps its own handle.
    let transit_bandwidth = bandwidth.clone();
    let daemon_service =
        match Ssu2DaemonService::new_with_bandwidth(&ssu2_config, identity, bandwidth) {
            Ok(service) => service,
            Err(error) => {
                tracing::warn!(reason = %error, "SSU2 service construction failed");
                let detail =
                    i2pr_core::HealthDetail::new(format!("SSU2 service failed: {error}")).ok();
                return Err(i2pr_runtime::ServiceResult::Failed(
                    i2pr_core::ServiceFailure::new(
                        i2pr_core::ServiceFailureCategory::InvalidState,
                        detail,
                    ),
                ));
            }
        };
    let handle = match daemon_service.start(children, &ssu2_config).await {
        Ok(handle) => handle,
        Err(error) => {
            tracing::warn!(reason = %error, "SSU2 service startup failed");
            let detail = i2pr_core::HealthDetail::new(format!("SSU2 bind failed: {error}")).ok();
            return Err(i2pr_runtime::ServiceResult::Failed(
                i2pr_core::ServiceFailure::new(i2pr_core::ServiceFailureCategory::Internal, detail),
            ));
        }
    };
    let bound = handle.local_v4().or_else(|| handle.local_v6());
    let Some(bound) = bound else {
        handle.shutdown();
        let detail = i2pr_core::HealthDetail::new("SSU2 runtime reported no bound endpoint").ok();
        return Err(i2pr_runtime::ServiceResult::Failed(
            i2pr_core::ServiceFailure::new(i2pr_core::ServiceFailureCategory::InvalidState, detail),
        ));
    };
    if controlled_floodfill
        && ssu2_config
            .bind_ipv4
            .or(ssu2_config.bind_ipv6)
            .is_none_or(|ip| std::net::SocketAddr::new(ip, ssu2_config.port) != bound)
    {
        tracing::warn!("controlled dual-transport SSU2 endpoint did not match the live bind");
        handle.shutdown();
        let detail = i2pr_core::HealthDetail::new(
            "controlled dual-transport SSU2 bound endpoint differs from configuration",
        )
        .ok();
        return Err(i2pr_runtime::ServiceResult::Failed(
            i2pr_core::ServiceFailure::new(i2pr_core::ServiceFailureCategory::InvalidState, detail),
        ));
    }
    // Capability letters come from the runtime's own live seam after the
    // bind; configuration is never read directly for B or C.
    let bind_capabilities = if ssu2_config.public_bind {
        crate::router_i2np::operator_bind_published_family(
            bound.ip(),
            ssu2_config.external_ipv4,
            false,
        )
        .map_or(i2pr_runtime::Ssu2LiveCapabilities::NONE, |family| {
            handle.service().live_capabilities(family)
        })
    } else {
        i2pr_runtime::Ssu2LiveCapabilities::NONE
    };
    let signed = match identity_for_bind(
        &ssu2_config,
        &bundle,
        &bound.ip().to_string(),
        bound.port(),
        &transport_identity,
        bind_capabilities,
    ) {
        Ok(identity) => identity,
        Err(error) => {
            handle.shutdown();
            let detail =
                i2pr_core::HealthDetail::new(format!("SSU2 bound RouterInfo failed: {error}")).ok();
            return Err(i2pr_runtime::ServiceResult::Failed(
                i2pr_core::ServiceFailure::new(
                    i2pr_core::ServiceFailureCategory::InvalidState,
                    detail,
                ),
            ));
        }
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0);
    let base_router_info = signed.router_info.clone();
    if handle
        .service()
        .install_local_router_info(signed.router_info, now_ms)
        .is_err()
    {
        handle.shutdown();
        let detail = i2pr_core::HealthDetail::new(
            "SSU2 bound RouterInfo did not match the live socket and keys",
        )
        .ok();
        return Err(i2pr_runtime::ServiceResult::Failed(
            i2pr_core::ServiceFailure::new(i2pr_core::ServiceFailureCategory::InvalidState, detail),
        ));
    }
    log_session_address_form(&base_router_info, bound.ip());
    if let Some(mtu) = ssu2_config.qualification_mtu {
        tracing::info!(
            mtu,
            ipv6 = bound.is_ipv6(),
            "isolated SSU2 handshake qualification ceiling"
        );
    }
    inspection.publish_ssu2(handle.service().clone());

    Ok(Ssu2BindOutcome {
        handle,
        bundle,
        router_hash,
        local_router_hash,
        base_router_info,
        transit_bandwidth,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::i2pcontrol_inspection::ServiceEndpoint;
    use crate::router_i2np::verify_reference_router_info;
    use i2pr_runtime::{
        CancellationToken, ChildFailurePolicy, ChildScope, IntroKey, Ssu2DialTarget, Ssu2PublicKey,
        Ssu2SendOutcome,
    };
    use i2pr_transport::{EncodedI2npMessage, PeerId};
    use std::time::Duration;

    const BASE: &str = "schema_version = 1\n[router]\ndata_dir = \"./state\"\n";

    #[test]
    fn qualification_mtu_is_explicit_and_refuses_other_scopes() {
        assert_eq!(Config::parse(BASE).unwrap().ssu2.qualification_mtu, None);
        let good = format!(
            "{BASE}[ssu2]\nenabled = true\npq_hybrid_enabled = true\nqualification_mtu = 1500\n"
        );
        assert_eq!(
            Config::parse(&good).unwrap().ssu2.qualification_mtu,
            Some(1500)
        );
        for bad in [
            good.replace("1500", "1279"),
            good.replace("1500", "1501"),
            good.replace("ssu2]\nenabled = true", "ssu2]\nenabled = false"),
            good.replace("pq_hybrid_enabled = true", "pq_hybrid_enabled = false"),
            format!("{good}bind_ipv6 = \"::1\"\n"),
            format!("{good}public_dial = true\n"),
            format!("{good}public_bind = true\nport = 17654\n"),
            format!("{good}advertise = true\n"),
            format!("{good}publish_bound_address = true\n"),
            format!("{good}peer_test = true\n"),
            format!("{good}introducer_service = true\n"),
            format!("{good}introducer_request = true\n"),
            format!("{good}relay_requester = true\n"),
            format!("{good}relay_target = true\n"),
            format!(
                "{good}port = 40123\n[transport.ntcp2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_address = \"127.0.0.1\"\nlisten_port = 40124\n"
            ),
            format!("{good}external_ipv4 = \"8.8.8.8\"\n"),
            format!("{good}qualification_profile = \"private_lan_qualification\"\n"),
        ] {
            assert!(Config::parse(&bad).is_err(), "{bad}");
        }
    }

    async fn bind_fixture(mtu: u16, ipv6: bool, scope: &ChildScope) -> Ssu2BindOutcome {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("router");
        IdentityStore::prepare_directory(&path).unwrap();
        let bundle = i2pr_crypto::RouterIdentityBundle::generate(&mut i2pr_crypto::OsRng).unwrap();
        IdentityStore::in_data_dir(&path).save_new(&bundle).unwrap();
        let binds = if ipv6 {
            "bind_ipv4 = \"\"\nbind_ipv6 = \"::1\"\n"
        } else {
            ""
        };
        let config = Config::parse(&format!("{BASE}[ssu2]\nenabled = true\npq_hybrid_enabled = true\nqualification_mtu = {mtu}\n{binds}")).unwrap();
        let endpoint = ServiceEndpoint {
            enabled: false,
            bind: None,
        };
        let inspection = Arc::new(InspectionHandles::new(2, endpoint, endpoint, Vec::new()));
        let outcome = bind_ssu2_service(Ssu2BindInputs {
            ssu2_config: config.ssu2,
            data_dir: path,
            controlled_floodfill: false,
            bandwidth: None,
            children: scope,
            inspection: &inspection,
        })
        .await
        .expect("daemon configuration binds isolated UDP");
        let (_, parsed) = verify_reference_router_info(&outcome.base_router_info).unwrap();
        let info = i2pr_proto::RouterInfo::decode(
            &outcome.base_router_info,
            i2pr_runtime::constants::MAX_ESTABLISHMENT_ROUTER_INFO_BYTES,
        )
        .unwrap();
        i2pr_crypto::verify_router_info(&info).unwrap();
        let ep = parsed.endpoint().unwrap();
        assert_eq!(ep.ip().is_ipv6(), ipv6);
        assert_eq!(Some(mtu), parsed.mtu());
        assert_eq!(
            parsed.pq_capabilities().as_wire(),
            if mtu == 1500 { "4,3" } else { "3" }
        );
        assert_eq!(parsed.capabilities().as_str(), if ipv6 { "6" } else { "4" });
        assert_eq!(
            Some(std::net::SocketAddr::new(ep.ip(), ep.port())),
            outcome.handle.local_v4().or(outcome.handle.local_v6())
        );
        assert_eq!(
            outcome
                .handle
                .service()
                .installed_local_router_info()
                .unwrap(),
            outcome.base_router_info
        );
        outcome
    }

    #[tokio::test]
    async fn qualification_mtu_daemon_bind_selects_hybrid_from_signed_family_records() {
        for ipv6 in [false, true] {
            for (responder_mtu, version) in [(1500, 4), (1280, 3)] {
                let token = CancellationToken::new();
                let scope = ChildScope::for_test(&token, ChildFailurePolicy::FailParent);
                let a = bind_fixture(1500, ipv6, &scope).await;
                let mut b = bind_fixture(responder_mtu, ipv6, &scope).await;
                let (hash, addr) = verify_reference_router_info(&b.base_router_info).unwrap();
                let ep = addr.endpoint().unwrap();
                let target = Ssu2DialTarget::new(
                    PeerId::from_hash(hash),
                    hash,
                    std::net::SocketAddr::new(ep.ip(), ep.port()),
                    Ssu2PublicKey::new(*addr.static_public_key().as_bytes()).unwrap(),
                    IntroKey::new(*addr.intro_key().unwrap().as_bytes()),
                )
                .unwrap()
                .with_peer_router_address(&addr);
                let link = a
                    .handle
                    .dial(target, Duration::from_secs(10), &token)
                    .await
                    .unwrap();
                assert_eq!(
                    a.handle
                        .service()
                        .session_handshake_version(link.link.link_id()),
                    Some(version)
                );
                let peer = PeerId::from_hash(a.router_hash);
                let inbound = tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        if let Some(link) = b.handle.service().session_peer_links(peer).first() {
                            break *link;
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                })
                .await
                .unwrap();
                assert_eq!(
                    b.handle.service().session_handshake_version(inbound),
                    Some(version)
                );
                for snapshot in [a.handle.service().snapshot(), b.handle.service().snapshot()] {
                    assert_eq!(snapshot.sessions_established, 1);
                    assert_eq!(snapshot.sessions_established_classical, 0);
                    assert_eq!(
                        snapshot.sessions_established_mlkem512,
                        u64::from(version == 3)
                    );
                    assert_eq!(
                        snapshot.sessions_established_mlkem768,
                        u64::from(version == 4)
                    );
                    assert_eq!(snapshot.sessions_established_unknown, 0);
                }
                assert_eq!(
                    b.handle
                        .service()
                        .session_peer_router_info(inbound)
                        .unwrap(),
                    a.base_router_info
                );
                let mut message = vec![6u8];
                message.extend_from_slice(&42u32.to_be_bytes());
                let expiration = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs()
                    .saturating_add(60) as u32;
                message.extend_from_slice(&expiration.to_be_bytes());
                message.extend_from_slice(&[0x42; 1800]);
                assert_eq!(
                    a.handle.service().send_i2np(
                        PeerId::from_hash(b.router_hash),
                        EncodedI2npMessage::new(message.clone()).unwrap(),
                        Duration::from_secs(5)
                    ),
                    Ssu2SendOutcome::Accepted
                );
                let received =
                    tokio::time::timeout(Duration::from_secs(5), b.handle.next_inbound())
                        .await
                        .unwrap()
                        .unwrap();
                assert_eq!(received.peer, peer);
                assert_eq!(received.bytes, message);
                a.handle.shutdown();
                b.handle.shutdown();
                let _ = scope.shutdown().await;
            }
        }
    }
}
