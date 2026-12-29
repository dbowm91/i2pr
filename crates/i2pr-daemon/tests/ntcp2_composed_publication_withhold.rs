//! The SSU2 publication task sees a composed NTCP2 socket. On the public
//! path the published NTCP2 host is the declared external address. The
//! bind stays unpublished while `publish_bound_address` is false, so the
//! withhold counter still moves.
//!
//! The composed-withhold row binds the operator lab address (`192.168.182.143`
//! on loopback). Ordinary runs compile it and return early when that address is
//! not assignable; explicit qualification on a host that carries the alias is
//! required to exercise the row.

#![forbid(unsafe_code)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::path::Path;
use std::time::Duration;

use i2pr_crypto::{OsRng, RouterIdentityBundle};
use i2pr_daemon::config::Config;
use i2pr_daemon::i2pcontrol_inspection::InspectionHandles;
use i2pr_daemon::router_info_publication::PUBLICATION_INITIAL_INTERVAL_MS;
use i2pr_proto::RouterInfo;
use i2pr_runtime::ShutdownReason;
use i2pr_storage::IdentityStore;
use tempfile::TempDir;

/// The operator NAT bind on the lab host; other CI machines fall back to a
/// local RFC1918 address the kernel will accept.
const LAB_BIND_IP: Ipv4Addr = Ipv4Addr::new(192, 168, 182, 143);
const EXTERNAL_HOST: Ipv4Addr = Ipv4Addr::new(8, 8, 8, 8);
const READY_DEADLINE: Duration = Duration::from_secs(30);
const TICK_MARGIN_MS: u64 = 2_000;

fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

fn host_rfc1918_address() -> Option<Ipv4Addr> {
    for destination in ["192.168.255.255:9", "172.31.255.255:9", "10.255.255.255:9"] {
        let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else {
            continue;
        };
        if socket.connect(destination).is_err() {
            continue;
        }
        let Ok(source) = socket.local_addr() else {
            continue;
        };
        if let IpAddr::V4(address) = source.ip()
            && address.is_private()
        {
            return Some(address);
        }
    }
    None
}

fn lab_bind_available() -> bool {
    UdpSocket::bind(SocketAddr::from((LAB_BIND_IP, 0))).is_ok()
}

/// RFC1918 bind for rows that only need any private endpoint (NTCP2 disabled).
fn any_rfc1918_bind_ipv4() -> Ipv4Addr {
    host_rfc1918_address().unwrap_or_else(|| {
        panic!("public-trial publication needs an RFC1918 bind; no private route was found")
    })
}

fn reserve_udp_port(bind: IpAddr) -> u16 {
    let socket = UdpSocket::bind(SocketAddr::new(bind, 0)).expect("reserve udp");
    socket.local_addr().expect("local udp").port()
}

fn reserve_tcp_port(bind: IpAddr) -> u16 {
    let listener = TcpListener::bind(SocketAddr::new(bind, 0)).expect("reserve tcp");
    listener.local_addr().expect("local tcp").port()
}

fn trial_config(
    data_dir: &Path,
    bind_ip: Ipv4Addr,
    ssu2_port: u16,
    ntcp2_port: u16,
    ntcp2_enabled: bool,
) -> String {
    let ntcp2_section = if ntcp2_enabled {
        format!(
            "[transport.ntcp2]\n\
             enabled = true\n\
             qualification_profile = \"controlled_loopback\"\n\
             bind_address = \"{bind}\"\n\
             listen_port = {ntcp2_port}\n\
             public_bind = true\n\
             public_dial = true\n\
             publish_bound_address = false\n",
            bind = bind_ip,
        )
    } else {
        "[transport.ntcp2]\nenabled = false\n".to_owned()
    };
    format!(
        "schema_version = 1\n\
         [router]\n\
         data_dir = \"{data}\"\n\
         [netdb]\n\
         enabled = false\n\
         [floodfill]\n\
         enabled = false\n\
         [reseed]\n\
         enabled = false\n\
         [ssu2]\n\
         enabled = true\n\
         advertise = true\n\
         qualification_profile = \"controlled_loopback\"\n\
         bind_ipv4 = \"{bind}\"\n\
         port = {ssu2_port}\n\
         public_bind = true\n\
         public_dial = true\n\
         external_ipv4 = \"{external}\"\n\
         publish_bound_address = false\n\
         {ntcp2_section}",
        data = data_dir.display(),
        bind = bind_ip,
        external = EXTERNAL_HOST,
    )
}

struct Router {
    _directory: TempDir,
    bind_ip: Ipv4Addr,
    config: Config,
}

impl Router {
    fn new(bind_ip: Ipv4Addr, ntcp2_enabled: bool) -> Self {
        let directory = tempfile::tempdir().expect("temp directory");
        let data_dir = directory.path().join("state");
        std::fs::create_dir(&data_dir).expect("data dir");
        set_mode(&data_dir, 0o700);
        let bundle = RouterIdentityBundle::generate(&mut OsRng).expect("identity");
        IdentityStore::in_data_dir(&data_dir)
            .save(&bundle)
            .expect("identity");
        let ssu2_port = reserve_udp_port(IpAddr::V4(bind_ip));
        let ntcp2_port = reserve_tcp_port(IpAddr::V4(bind_ip));
        let text = trial_config(&data_dir, bind_ip, ssu2_port, ntcp2_port, ntcp2_enabled);
        let config = Config::parse(&text).expect("public-trial config");
        assert!(!config.transport.ntcp2.publish_bound_address);
        assert_eq!(
            config.ssu2.external_ipv4,
            Some(EXTERNAL_HOST),
            "the published host literal is globally routable"
        );
        Self {
            _directory: directory,
            bind_ip,
            config,
        }
    }
}

async fn wait_for_local_router_info(
    inspection: &i2pr_daemon::i2pcontrol_inspection::InspectionHandles,
    deadline: Duration,
) -> Option<Vec<u8>> {
    let started = std::time::Instant::now();
    while started.elapsed() < deadline {
        if let Some(encoded_b64) = inspection.local_router_info_b64_snapshot() {
            return Some(i2pr_netdb::decode(&encoded_b64).expect("decode local RouterInfo"));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

async fn wait_until_ready(handle: &i2pr_runtime::SupervisorHandle, deadline: Duration) -> bool {
    let started = std::time::Instant::now();
    while started.elapsed() < deadline {
        if handle.snapshot().ready {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

fn ssu2_host(encoded: &[u8]) -> Option<String> {
    let info = RouterInfo::decode(encoded, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE).expect("decode");
    info.addresses()
        .iter()
        .find(|address| address.transport_style() == "SSU2")
        .and_then(|address| address.options().get("host").map(|host| host.to_owned()))
}

fn names_ntcp2(encoded: &[u8]) -> bool {
    let info = RouterInfo::decode(encoded, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE).expect("decode");
    info.addresses()
        .iter()
        .any(|address| address.transport_style() == "NTCP2")
}

fn ntcp2_host(encoded: &[u8]) -> Option<String> {
    let info = RouterInfo::decode(encoded, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE).expect("decode");
    info.addresses()
        .iter()
        .find(|address| address.transport_style() == "NTCP2")
        .and_then(|address| address.options().get("host").map(|host| host.to_owned()))
}

fn address_hosts(encoded: &[u8]) -> Vec<String> {
    let info = RouterInfo::decode(encoded, i2pr_proto::MAX_COMMON_STRUCTURE_SIZE).expect("decode");
    info.addresses()
        .iter()
        .filter_map(|address| address.options().get("host").map(|host| host.to_owned()))
        .collect()
}

async fn capture_plan575_session_record(
    inspection: &std::sync::Arc<InspectionHandles>,
    deadline: Duration,
) -> Option<Vec<u8>> {
    let started = std::time::Instant::now();
    while started.elapsed() < deadline {
        if let Some(service) = inspection.ssu2_runtime_service()
            && let Some(encoded) = service.installed_local_router_info()
            && ssu2_host(&encoded).as_deref() == Some(EXTERNAL_HOST.to_string().as_str())
        {
            return Some(encoded);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    None
}

#[tokio::test]
async fn the_public_trial_shape_publishes_the_external_ntcp2_host() {
    if !lab_bind_available() {
        return;
    }
    let router = Router::new(LAB_BIND_IP, true);
    let (graph, inspection) =
        i2pr_daemon::build_daemon_graph_with_inspection(&router.config).expect("graph");
    let session_capture = {
        let inspection_wait = std::sync::Arc::clone(&inspection);
        tokio::spawn(async move {
            capture_plan575_session_record(&inspection_wait, READY_DEADLINE).await
        })
    };
    let supervisor =
        i2pr_runtime::Supervisor::new(graph, Duration::from_secs(30)).expect("supervisor");
    let handle = supervisor.handle();
    let runner = tokio::spawn(async move { supervisor.run().await });
    assert!(
        wait_until_ready(&handle, READY_DEADLINE).await,
        "the composed daemon must reach ready"
    );
    let session_record = session_capture
        .await
        .expect("session capture task")
        .expect("Plan 575 SessionConfirmed must name the declared external host");
    assert_eq!(
        ssu2_host(&session_record).as_deref(),
        Some(EXTERNAL_HOST.to_string().as_str()),
        "Plan 575 SessionConfirmed must name the declared external host"
    );
    let deadline = tokio::time::Instant::now()
        + Duration::from_millis(PUBLICATION_INITIAL_INTERVAL_MS + TICK_MARGIN_MS);
    let mut counters = inspection
        .self_publication_counters_snapshot()
        .expect("self-publication counters");
    while tokio::time::Instant::now() < deadline {
        counters = inspection
            .self_publication_counters_snapshot()
            .expect("self-publication counters");
        if counters.withheld_no_bound_socket > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        counters.withheld_no_bound_socket > 0,
        "the bind grant stays off, so the withhold counter still moves: counters={counters:?}"
    );
    let encoded = inspection
        .ssu2_runtime_service()
        .expect("ssu2 live")
        .installed_local_router_info()
        .expect("installed local RouterInfo after the publication tick");
    assert_eq!(
        ntcp2_host(&encoded).as_deref(),
        Some(EXTERNAL_HOST.to_string().as_str()),
        "the published NTCP2 host is the declared external address"
    );
    assert_eq!(
        ssu2_host(&encoded).as_deref(),
        Some(EXTERNAL_HOST.to_string().as_str()),
        "the published SSU2 host stays the declared external address"
    );
    assert!(
        address_hosts(&encoded)
            .iter()
            .all(|host| host != &router.bind_ip.to_string()),
        "the NAT bind is not a published host"
    );
    handle.shutdown(ShutdownReason::Test);
    let outcome = tokio::time::timeout(Duration::from_secs(20), runner).await;
    assert!(
        matches!(outcome, Ok(Ok(Ok(_)))),
        "clean shutdown: {outcome:?}"
    );
}

#[tokio::test]
async fn disabled_ntcp2_leaves_the_withhold_counter_unmoved() {
    let router = Router::new(any_rfc1918_bind_ipv4(), false);
    let (graph, inspection) =
        i2pr_daemon::build_daemon_graph_with_inspection(&router.config).expect("graph");
    let supervisor =
        i2pr_runtime::Supervisor::new(graph, Duration::from_secs(30)).expect("supervisor");
    let handle = supervisor.handle();
    let runner = tokio::spawn(async move { supervisor.run().await });
    assert!(
        wait_until_ready(&handle, READY_DEADLINE).await,
        "the SSU2-only daemon must reach ready"
    );
    tokio::time::sleep(Duration::from_millis(
        PUBLICATION_INITIAL_INTERVAL_MS + TICK_MARGIN_MS,
    ))
    .await;
    let counters = inspection
        .self_publication_counters_snapshot()
        .expect("self-publication counters");
    assert_eq!(
        counters.withheld_no_bound_socket, 0,
        "with NTCP2 disabled the publication tick must not hand the owner a composed endpoint"
    );
    if let Some(encoded) = wait_for_local_router_info(&inspection, Duration::from_secs(5)).await {
        assert!(
            !names_ntcp2(&encoded),
            "disabled NTCP2 must not add an NTCP2 address"
        );
    }
    handle.shutdown(ShutdownReason::Test);
    let outcome = tokio::time::timeout(Duration::from_secs(20), runner).await;
    assert!(
        matches!(outcome, Ok(Ok(Ok(_)))),
        "clean shutdown: {outcome:?}"
    );
}
