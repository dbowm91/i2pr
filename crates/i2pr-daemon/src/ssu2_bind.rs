//! SSU2 enabled-service bind: identity, socket start, bound RouterInfo install.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;

use i2pr_storage::{IdentityStore, Ssu2TransportIdentityStore};

use crate::i2pcontrol_inspection::InspectionHandles;
use crate::router_i2np::{
    OperatorBindSessionParams, Ssu2DaemonService, Ssu2ServiceError,
    generate_controlled_identity_with_keys, generate_operator_bind_identity_with_keys,
    generate_private_lan_identity_with_keys,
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
