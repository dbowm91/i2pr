//! Black-box product tests.
//!
//! The filtered HTTP server terminates inbound I2P Streaming at a
//! bounded loopback target: origin-form enforcement, required
//! `Host` with replacement (spoof protection), hop-by-hop +
//! identifying strip, forced close, `Transfer-Encoding` rejection,
//! response privacy stripping with framing preservation. Tests
//! drive behavior only through TCP after listener startup, using a
//! paired generic client (opaque bytes in) and a scripted HTTP
//! fixture as the local target:
//!
//! - `GET` round-trip with digest equality, `Host` replacement,
//!   `Server`/`Via` stripping, forced `Connection: close`;
//! - absolute-form rejected with `400`;
//! - missing `Host` rejected with `400`;
//! - `POST` body paced with digest equality;
//! - chunked request rejected (never dechunked);
//! - overlong head rejected by the retained ceiling (slowloris
//!   bound) without a 200;
//! - restart preserves the persistent server identity;
//! - sibling connections are isolated.

#![forbid(unsafe_code)]

#[path = "support/fixtures.rs"]
mod fixtures;

use fixtures::temp_data_dir;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use i2pr_runtime::{CancellationToken, ChildFailurePolicy, ChildScope};
use i2pr_service_tunnels::{
    DestinationPolicy, DestinationRef, LocalListenerSpec, ServerTarget, ServiceTimeouts,
    ServiceTunnelId, ServiceTunnelKind, ServiceTunnelSet, ServiceTunnelSpec, StaticAliasTable,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use i2pr_daemon::service_tunnels::{ServiceTunnelManager, ServiceTunnelManagerConfig};

fn client_spec(destination: DestinationRef) -> ServiceTunnelSpec {
    ServiceTunnelSpec {
        id: ServiceTunnelId::parse("alpha-client").expect("id"),
        kind: ServiceTunnelKind::GenericClient,
        enabled: true,
        listener: Some(LocalListenerSpec::parse_socket("127.0.0.1:0").expect("listener")),
        target: None,
        targets: Vec::new(),
        destination: Some(destination),
        policy: DestinationPolicy::Dedicated,
        inbound_port: None,
        max_connections: 8,
        max_buffered_bytes_per_direction: 65_536,
        timeouts: ServiceTimeouts::defaults(),
        shaping: i2pr_service_tunnels::TunnelShaping::balanced(),
        streaming_interactive: false,
        idle: i2pr_service_tunnels::IdlePolicy::disabled(),
        access: i2pr_service_tunnels::ServerAccessPolicy::default(),
        unique_local_address: false,
        multihoming: false,
        reply_bundling: false,
        use_ssl: false,
        http_policy: i2pr_service_tunnels::HttpServerPolicy::default(),
        http_options: None,
        socks5_options: None,
        irc_options: None,
        connect_options: None,
        streamr_options: None,
    }
}

fn http_server_spec(target: SocketAddr) -> ServiceTunnelSpec {
    http_server_spec_with_policy(target, i2pr_service_tunnels::HttpServerPolicy::default())
}

fn http_server_spec_with_policy(
    target: SocketAddr,
    policy: i2pr_service_tunnels::HttpServerPolicy,
) -> ServiceTunnelSpec {
    ServiceTunnelSpec {
        id: ServiceTunnelId::parse("alpha-web").expect("id"),
        kind: ServiceTunnelKind::HttpServer,
        enabled: true,
        listener: None,
        target: Some(ServerTarget::LoopbackTcp(target)),
        targets: Vec::new(),
        destination: None,
        policy: DestinationPolicy::Dedicated,
        inbound_port: None,
        max_connections: 8,
        max_buffered_bytes_per_direction: 65_536,
        timeouts: ServiceTimeouts::defaults(),
        shaping: i2pr_service_tunnels::TunnelShaping::balanced(),
        streaming_interactive: false,
        idle: i2pr_service_tunnels::IdlePolicy::disabled(),
        access: i2pr_service_tunnels::ServerAccessPolicy::default(),
        unique_local_address: false,
        multihoming: false,
        reply_bundling: false,
        use_ssl: false,
        http_policy: policy,
        http_options: None,
        socks5_options: None,
        irc_options: None,
        connect_options: None,
        streamr_options: None,
    }
}

fn build_manager(
    data_dir: &Path,
    specs: Vec<ServiceTunnelSpec>,
    aliases: StaticAliasTable,
) -> Arc<ServiceTunnelManager> {
    let manager_config = ServiceTunnelManagerConfig {
        data_dir: data_dir.to_path_buf(),
        aggregate_connection_ceiling: 64,
        per_service_connection_ceiling: 16,
        specs: Arc::new(ServiceTunnelSet { tunnels: specs }),
        aliases: Arc::new(aliases),
    };
    Arc::new(ServiceTunnelManager::new(manager_config).expect("manager builds"))
}

async fn start_supervisors(manager: &Arc<ServiceTunnelManager>) -> (ChildScope, CancellationToken) {
    let runtimes = manager.prepare().await.expect("prepare");
    let cancel = CancellationToken::new();
    let scope = ChildScope::for_test(&cancel, ChildFailurePolicy::FailParent);
    manager
        .start_supervisors(runtimes, &scope, cancel.clone())
        .expect("supervisors started");
    (scope, cancel)
}

/// One observed fixture request: raw head plus body bytes.
#[derive(Debug)]
struct ObservedRequest {
    head: String,
    body: Vec<u8>,
}

/// Scripted HTTP fixture: records each request (head + body) and
/// answers with the canned response. Accepts in a loop.
fn start_http_fixture(
    response: Vec<u8>,
) -> (
    SocketAddr,
    mpsc::UnboundedReceiver<ObservedRequest>,
    tokio::task::JoinHandle<()>,
) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let addr = listener.local_addr().expect("addr");
    let listener = TcpListener::from_std(listener).expect("tokio listener");
    let (observed_tx, observed_rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let observed = observed_tx.clone();
            let response = response.clone();
            tokio::spawn(async move {
                let mut buffer = Vec::new();
                let mut chunk = [0_u8; 4096];
                // Head.
                loop {
                    match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk))
                        .await
                    {
                        Ok(Ok(0)) | Err(_) => return,
                        Ok(Ok(n)) => {
                            buffer.extend_from_slice(&chunk[..n]);
                            if buffer.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                            if buffer.len() > 128 * 1024 {
                                return;
                            }
                        }
                        Ok(Err(_)) => return,
                    }
                }
                let end = buffer
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .expect("terminator")
                    + 4;
                let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
                // Body by declared Content-Length (0 when absent).
                let content_length = head
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        if name.trim().eq_ignore_ascii_case("content-length") {
                            value.trim().parse::<usize>().ok()
                        } else {
                            None
                        }
                    })
                    .unwrap_or(0);
                let mut body = buffer[end..].to_vec();
                while body.len() < content_length {
                    match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk))
                        .await
                    {
                        Ok(Ok(0)) | Err(_) => break,
                        Ok(Ok(n)) => body.extend_from_slice(&chunk[..n]),
                        Ok(Err(_)) => break,
                    }
                }
                body.truncate(content_length);
                let _ = observed.send(ObservedRequest { head, body });
                let _ = stream.write_all(&response).await;
            });
        }
    });
    (addr, observed_rx, task)
}

/// Builds a paired manager: generic client -> http-server ->
/// fixture. Returns the manager, the fixture observer, and the
/// fixture address (for `Host` expectations).
async fn build_paired_manager(
    data_dir: &Path,
    response: Vec<u8>,
) -> (
    Arc<ServiceTunnelManager>,
    mpsc::UnboundedReceiver<ObservedRequest>,
    SocketAddr,
) {
    build_paired_manager_with_policy(
        data_dir,
        response,
        i2pr_service_tunnels::HttpServerPolicy::default(),
    )
    .await
}

/// Policy-parameterized paired manager (the presentation-layer
/// gates); the probe and the committed server share the policy.
async fn build_paired_manager_with_policy(
    data_dir: &Path,
    response: Vec<u8>,
    policy: i2pr_service_tunnels::HttpServerPolicy,
) -> (
    Arc<ServiceTunnelManager>,
    mpsc::UnboundedReceiver<ObservedRequest>,
    SocketAddr,
) {
    build_paired_manager_with_policy_and_spoofed_host(data_dir, response, policy, None).await
}

async fn build_paired_manager_with_policy_and_spoofed_host(
    data_dir: &Path,
    response: Vec<u8>,
    policy: i2pr_service_tunnels::HttpServerPolicy,
    spoofed_host: Option<String>,
) -> (
    Arc<ServiceTunnelManager>,
    mpsc::UnboundedReceiver<ObservedRequest>,
    SocketAddr,
) {
    let (fixture_addr, observed_rx, _fixture) = start_http_fixture(response);
    let make_server = || {
        let mut spec = http_server_spec_with_policy(fixture_addr, policy.clone());
        spec.http_policy.spoofed_host = spoofed_host.clone();
        spec
    };
    let probe = build_manager(data_dir, vec![make_server()], StaticAliasTable::new());
    probe.prepare().await.expect("probe prepare");
    let server_b64 = probe
        .service_destination_b64("alpha-web")
        .expect("server b64");
    drop(probe);
    let destination = DestinationRef::ConfiguredDestination(server_b64);
    let manager = build_manager(
        data_dir,
        vec![client_spec(destination), make_server()],
        StaticAliasTable::new(),
    );
    (manager, observed_rx, fixture_addr)
}

async fn read_head_bounded(stream: &mut TcpStream) -> Vec<u8> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 1024];
    let started = std::time::Instant::now();
    loop {
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "timed out reading a head"
        );
        match tokio::time::timeout(Duration::from_secs(2), stream.read(&mut chunk)).await {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => {
                buffer.extend_from_slice(&chunk[..n]);
                if buffer.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            _ => break,
        }
    }
    buffer
}

async fn read_body_bounded(stream: &mut TcpStream, head: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(head);
    let content_length = text
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.trim().eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    // Bytes already buffered past the head terminator belong to
    // the body.
    let end = head
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|index| index + 4)
        .unwrap_or(head.len());
    let mut body = head[end..].to_vec();
    let mut chunk = [0_u8; 4096];
    let started = std::time::Instant::now();
    while body.len() < content_length {
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "timed out reading a body"
        );
        match tokio::time::timeout(Duration::from_secs(2), stream.read(&mut chunk)).await {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => body.extend_from_slice(&chunk[..n]),
            _ => break,
        }
    }
    body.truncate(content_length);
    body
}

async fn next_observed(rx: &mut mpsc::UnboundedReceiver<ObservedRequest>) -> ObservedRequest {
    tokio::time::timeout(Duration::from_secs(15), rx.recv())
        .await
        .expect("request arrives")
        .expect("channel open")
}

const CANNED_RESPONSE: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nServer: secret/1.0\r\nVia: 1.1 evil\r\nContent-Length: 5\r\nConnection: keep-alive\r\n\r\nhello";

#[tokio::test(flavor = "current_thread")]
async fn http_server_get_roundtrip_filters() {
    let directory = temp_data_dir("http-server-get");
    let (manager, mut observed, fixture_addr) =
        build_paired_manager(directory.path(), CANNED_RESPONSE.to_vec()).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"GET /path?q=1 HTTP/1.1\r\nHost: example.i2p\r\nVia: 1.1 browser\r\n\r\n")
        .await
        .expect("write GET");
    // Fixture observes the filtered request: Host replaced with
    // the loopback target, identifying headers stripped.
    let request = next_observed(&mut observed).await;
    assert!(
        request.head.starts_with("GET /path?q=1 HTTP/1.1\r\n"),
        "origin-form preserved: {}",
        request.head
    );
    assert!(
        request.head.contains(&format!("host: {fixture_addr}\r\n")),
        "Host replaced with the local target: {}",
        request.head
    );
    assert!(
        !request.head.contains("example.i2p"),
        "client Host never reaches the target: {}",
        request.head
    );
    assert!(
        !request.head.to_ascii_lowercase().contains("via:"),
        "Via stripped: {}",
        request.head
    );
    assert!(
        request.head.contains("connection: close\r\n"),
        "close forced: {}",
        request.head
    );
    // Client observes the filtered response: framing preserved,
    // Server/Via stripped, close forced.
    let head = read_head_bounded(&mut stream).await;
    let text = String::from_utf8_lossy(&head);
    assert!(text.starts_with("HTTP/1.1 200 OK\r\n"), "status: {text}");
    assert!(text.contains("content-length: 5\r\n"), "framing: {text}");
    assert!(
        !text.to_ascii_lowercase().contains("server:"),
        "Server stripped: {text}"
    );
    assert!(
        !text.to_ascii_lowercase().contains("via:"),
        "Via stripped: {text}"
    );
    assert!(
        !text.to_ascii_lowercase().contains("keep-alive"),
        "keep-alive gone: {text}"
    );
    assert!(text.contains("connection: close\r\n"), "close: {text}");
    let body = read_body_bounded(&mut stream, &head).await;
    assert_eq!(body, b"hello");
}

#[tokio::test(flavor = "current_thread")]
async fn proposal_spoofed_host_and_referer_policy_reach_http_server_target() {
    let directory = temp_data_dir("http-server-spoofed-host");
    let policy = i2pr_service_tunnels::HttpServerPolicy {
        block_referers: false,
        ..i2pr_service_tunnels::HttpServerPolicy::default()
    };
    let (manager, mut observed, _fixture_addr) = build_paired_manager_with_policy_and_spoofed_host(
        directory.path(),
        CANNED_RESPONSE.to_vec(),
        policy,
        Some("site.example.i2p".to_owned()),
    )
    .await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"GET /path HTTP/1.1\r\nHost: attacker.example\r\nReferer: https://source.example/path\r\n\r\n")
        .await
        .expect("request");
    let head = read_head_bounded(&mut stream).await;
    let body = read_body_bounded(&mut stream, &head).await;
    assert_eq!(body, b"hello");
    let forwarded = next_observed(&mut observed).await;
    assert!(forwarded.head.contains("host: site.example.i2p\r\n"));
    assert!(!forwarded.head.contains("attacker.example"));
    assert!(
        forwarded
            .head
            .contains("referer: https://source.example/path\r\n")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn proposal_post_limits_reject_excess_peer_requests_before_target() {
    let directory = temp_data_dir("http-server-post-limits");
    let policy = i2pr_service_tunnels::HttpServerPolicy {
        post_limits: i2pr_service_tunnels::HttpPostLimits {
            window_seconds: 300,
            client_max: 1,
            ..i2pr_service_tunnels::HttpPostLimits::default()
        },
        ..i2pr_service_tunnels::HttpServerPolicy::default()
    };
    let (manager, mut observed, _fixture_addr) =
        build_paired_manager_with_policy(directory.path(), CANNED_RESPONSE.to_vec(), policy).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");

    let mut first = TcpStream::connect(listener).await.expect("first connect");
    first
        .write_all(b"POST /submit HTTP/1.1\r\nHost: example.i2p\r\nContent-Length: 0\r\n\r\n")
        .await
        .expect("first post");
    let first_response = read_head_bounded(&mut first).await;
    assert!(
        String::from_utf8_lossy(&first_response).starts_with("HTTP/1.1 200 OK\r\n"),
        "first POST is admitted"
    );
    let _ = next_observed(&mut observed).await;

    let mut second = TcpStream::connect(listener).await.expect("second connect");
    second
        .write_all(b"POST /submit HTTP/1.1\r\nHost: example.i2p\r\nContent-Length: 0\r\n\r\n")
        .await
        .expect("second post");
    let second_response = read_head_bounded(&mut second).await;
    assert!(
        String::from_utf8_lossy(&second_response).starts_with("HTTP/1.1 403 Forbidden\r\n"),
        "excess peer POST is rejected"
    );
    assert!(
        observed.try_recv().is_err(),
        "rejected POST never reaches target"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn proposal_user_agent_blocklist_rejects_before_local_target() {
    let directory = temp_data_dir("http-server-user-agent-blocklist");
    let policy = i2pr_service_tunnels::HttpServerPolicy {
        block_user_agents: true,
        user_agents: vec!["crawler".to_owned()],
        ..i2pr_service_tunnels::HttpServerPolicy::default()
    };
    let (manager, mut observed, _fixture_addr) =
        build_paired_manager_with_policy(directory.path(), CANNED_RESPONSE.to_vec(), policy).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: example.i2p\r\nUser-Agent: example crawler\r\n\r\n")
        .await
        .expect("request");
    let head = read_head_bounded(&mut stream).await;
    let response = String::from_utf8_lossy(&head);
    assert!(
        response.starts_with("HTTP/1.1 403 Forbidden\r\n"),
        "configured User-Agent substring is refused: {response:?}"
    );
    assert!(
        tokio::time::timeout(Duration::from_secs(2), observed.recv())
            .await
            .is_err(),
        "blocked request never reaches the local target"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn proposal_block_access_in_proxies_rejects_before_local_target() {
    let directory = temp_data_dir("http-server-block-inproxy");
    let policy = i2pr_service_tunnels::HttpServerPolicy {
        block_access_in_proxies: true,
        ..i2pr_service_tunnels::HttpServerPolicy::default()
    };
    let (manager, mut observed, _fixture_addr) =
        build_paired_manager_with_policy(directory.path(), CANNED_RESPONSE.to_vec(), policy).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: example.i2p\r\nX-Forwarded-For: 192.0.2.1\r\n\r\n")
        .await
        .expect("request");
    let head = read_head_bounded(&mut stream).await;
    let response = String::from_utf8_lossy(&head);
    assert!(
        response.starts_with("HTTP/1.1 403 Forbidden\r\n"),
        "inproxy-identifying header is refused: {response:?}"
    );
    assert!(
        tokio::time::timeout(Duration::from_secs(2), observed.recv())
            .await
            .is_err(),
        "blocked request never reaches the local target"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn http_server_absolute_form_is_400() {
    let directory = temp_data_dir("http-server-absolute");
    let (manager, _observed, _addr) =
        build_paired_manager(directory.path(), CANNED_RESPONSE.to_vec()).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"GET http://example.i2p/path HTTP/1.1\r\nHost: example.i2p\r\n\r\n")
        .await
        .expect("write");
    let head = read_head_bounded(&mut stream).await;
    let text = String::from_utf8_lossy(&head);
    assert!(
        text.starts_with("HTTP/1.1 400 Bad Request\r\n"),
        "absolute-form is a framing mismatch: {text}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn http_server_missing_host_is_400() {
    let directory = temp_data_dir("http-server-nohost");
    let (manager, _observed, _addr) =
        build_paired_manager(directory.path(), CANNED_RESPONSE.to_vec()).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"GET /path HTTP/1.1\r\nX-Custom: yes\r\n\r\n")
        .await
        .expect("write");
    let head = read_head_bounded(&mut stream).await;
    let text = String::from_utf8_lossy(&head);
    assert!(
        text.starts_with("HTTP/1.1 400 Bad Request\r\n"),
        "missing Host is 400: {text}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn http_server_post_body_is_paced_with_digest() {
    let directory = temp_data_dir("http-server-post");
    let (manager, mut observed, _addr) =
        build_paired_manager(directory.path(), CANNED_RESPONSE.to_vec()).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    let body = vec![0x55_u8; 4096];
    let head = format!(
        "POST /submit HTTP/1.1\r\nHost: example.i2p\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await.expect("head");
    stream.write_all(&body).await.expect("body");
    let request = next_observed(&mut observed).await;
    assert_eq!(request.body, body, "POST body arrives byte-exact");
    let response_head = read_head_bounded(&mut stream).await;
    assert!(
        String::from_utf8_lossy(&response_head).starts_with("HTTP/1.1 200 OK\r\n"),
        "response follows the body"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn http_server_chunked_request_is_rejected() {
    let directory = temp_data_dir("http-server-chunked");
    let (manager, _observed, _addr) =
        build_paired_manager(directory.path(), CANNED_RESPONSE.to_vec()).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"POST /submit HTTP/1.1\r\nHost: example.i2p\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n")
        .await
        .expect("write");
    let head = read_head_bounded(&mut stream).await;
    let text = String::from_utf8_lossy(&head);
    assert!(
        text.starts_with("HTTP/1.1 400 Bad Request\r\n"),
        "chunked is never dechunked: {text}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn http_server_overlong_head_is_rejected_by_ceiling() {
    let directory = temp_data_dir("http-server-overlong");
    let (manager, _observed, _addr) =
        build_paired_manager(directory.path(), CANNED_RESPONSE.to_vec()).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    // 70 KiB of header bytes with no terminator: exceeds the
    // 64 KiB retained ceiling (slowloris bound) without waiting
    // for the 30 s deadline.
    let filler = vec![b'x'; 70 * 1024];
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: example.i2p\r\nX-Filler: ")
        .await
        .expect("head");
    stream.write_all(&filler).await.expect("filler");
    let head = read_head_bounded(&mut stream).await;
    let text = String::from_utf8_lossy(&head);
    assert!(
        !text.starts_with("HTTP/1.1 200"),
        "overlong head never reaches the target: {text:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn http_server_restart_preserves_identity() {
    let directory = temp_data_dir("http-server-identity");
    let (fixture_addr, _observed, _fixture) = start_http_fixture(CANNED_RESPONSE.to_vec());
    let first = build_manager(
        directory.path(),
        vec![http_server_spec(fixture_addr)],
        StaticAliasTable::new(),
    );
    first.prepare().await.expect("prepare");
    let before = first
        .service_destination_b64("alpha-web")
        .expect("server b64");
    assert!(!before.is_empty());
    drop(first);
    let second = build_manager(
        directory.path(),
        vec![http_server_spec(fixture_addr)],
        StaticAliasTable::new(),
    );
    second.prepare().await.expect("prepare");
    let after = second
        .service_destination_b64("alpha-web")
        .expect("server b64");
    assert_eq!(before, after, "no identity churn across restart");
}

#[tokio::test(flavor = "current_thread")]
async fn http_server_siblings_are_isolated() {
    let directory = temp_data_dir("http-server-siblings");
    let (manager, _observed, _addr) =
        build_paired_manager(directory.path(), CANNED_RESPONSE.to_vec()).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    let mut first = TcpStream::connect(listener).await.expect("first");
    let mut second = TcpStream::connect(listener).await.expect("second");
    first
        .write_all(b"GET /one HTTP/1.1\r\nHost: example.i2p\r\n\r\n")
        .await
        .expect("write");
    second
        .write_all(b"GET /two HTTP/1.1\r\nHost: example.i2p\r\n\r\n")
        .await
        .expect("write");
    for stream in [&mut first, &mut second] {
        let head = read_head_bounded(stream).await;
        let text = String::from_utf8_lossy(&head);
        assert!(
            text.starts_with("HTTP/1.1 200 OK\r\n"),
            "both serve: {text}"
        );
        let body = read_body_bounded(stream, &head).await;
        assert_eq!(body, b"hello");
    }
}

/// A closed helper gate refuses the helper class with
/// 403 before the local target is touched, while the jump class
/// and ordinary content still forward.
#[tokio::test(flavor = "current_thread")]
async fn http_server_closed_helper_gate_refuses() {
    let directory = temp_data_dir("http-server-nohelper");
    let policy = i2pr_service_tunnels::HttpServerPolicy {
        address_helper: false,
        ..i2pr_service_tunnels::HttpServerPolicy::default()
    };
    let (manager, mut observed, _fixture) =
        build_paired_manager_with_policy(directory.path(), CANNED_RESPONSE.to_vec(), policy).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    // Helper path: 403, and the fixture never sees the request.
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"GET /addresshelper HTTP/1.1\r\nHost: example.i2p\r\n\r\n")
        .await
        .expect("write helper");
    let head = read_head_bounded(&mut stream).await;
    let text = String::from_utf8_lossy(&head);
    assert!(
        text.starts_with("HTTP/1.1 403 "),
        "helper class refused: {text:?}"
    );
    assert!(
        tokio::time::timeout(Duration::from_secs(2), observed.recv())
            .await
            .is_err(),
        "refused request never reaches the target"
    );
    // Jump class still forwards under the open jump gate.
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"GET /jump/example.i2p HTTP/1.1\r\nHost: example.i2p\r\n\r\n")
        .await
        .expect("write jump");
    let head = read_head_bounded(&mut stream).await;
    assert!(
        String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200 "),
        "jump class forwards"
    );
    let request = next_observed(&mut observed).await;
    assert!(
        request
            .head
            .starts_with("GET /jump/example.i2p HTTP/1.1\r\n"),
        "jump target preserved: {}",
        request.head
    );
    // Ordinary content is unaffected by either gate.
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"GET /index.html HTTP/1.1\r\nHost: example.i2p\r\n\r\n")
        .await
        .expect("write ordinary");
    let head = read_head_bounded(&mut stream).await;
    assert!(
        String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200 "),
        "ordinary content forwards"
    );
}

/// A closed jump gate refuses the jump class with 403
/// before the local target is touched, while the helper class
/// still forwards.
#[tokio::test(flavor = "current_thread")]
async fn http_server_closed_jump_gate_refuses() {
    let directory = temp_data_dir("http-server-nojump");
    let policy = i2pr_service_tunnels::HttpServerPolicy {
        jump_list: false,
        ..i2pr_service_tunnels::HttpServerPolicy::default()
    };
    let (manager, mut observed, _fixture) =
        build_paired_manager_with_policy(directory.path(), CANNED_RESPONSE.to_vec(), policy).await;
    let (_scope, _cancel) = start_supervisors(&manager).await;
    let listener = manager
        .client_listener_address("alpha-client")
        .expect("listener");
    // Jump query key: 403, and the fixture never sees the request.
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"GET /?jump=example.i2p HTTP/1.1\r\nHost: example.i2p\r\n\r\n")
        .await
        .expect("write jump");
    let head = read_head_bounded(&mut stream).await;
    let text = String::from_utf8_lossy(&head);
    assert!(
        text.starts_with("HTTP/1.1 403 "),
        "jump class refused: {text:?}"
    );
    assert!(
        tokio::time::timeout(Duration::from_secs(2), observed.recv())
            .await
            .is_err(),
        "refused request never reaches the target"
    );
    // Helper class still forwards under the open helper gate.
    let mut stream = TcpStream::connect(listener).await.expect("connect");
    stream
        .write_all(b"GET /?i2paddresshelper=example.i2p HTTP/1.1\r\nHost: example.i2p\r\n\r\n")
        .await
        .expect("write helper");
    let head = read_head_bounded(&mut stream).await;
    assert!(
        String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200 "),
        "helper class forwards"
    );
    let request = next_observed(&mut observed).await;
    assert!(
        request
            .head
            .starts_with("GET /?i2paddresshelper=example.i2p HTTP/1.1\r\n"),
        "helper target preserved: {}",
        request.head
    );
}

#[cfg(feature = "embedded-eepsites")]
#[tokio::test(flavor = "current_thread")]
async fn embedded_static_site_authenticated_streams() {
    let data = temp_data_dir("embedded-static-router");
    let site = temp_data_dir("embedded-static-site");
    std::fs::write(site.path().join("index.html"), b"hello embedded").unwrap();
    std::fs::write(site.path().join(".secret"), b"hidden-secret").unwrap();
    std::fs::create_dir(site.path().join("empty")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(site.path().join(".secret"), site.path().join("alias")).unwrap();
    let mut server = http_server_spec("127.0.0.1:0".parse().unwrap());
    server.target =
        Some(ServerTarget::parse(&format!("static:{}", site.path().display())).unwrap());
    let probe = build_manager(data.path(), vec![server.clone()], StaticAliasTable::new());
    probe.prepare().await.expect("probe prepare");
    let destination = DestinationRef::ConfiguredDestination(
        probe
            .service_destination_b64("alpha-web")
            .expect("server destination"),
    );
    drop(probe);
    let manager = build_manager(
        data.path(),
        vec![client_spec(destination), server],
        StaticAliasTable::new(),
    );
    let (_scope, cancel) = start_supervisors(&manager).await;
    assert!(manager.server_target_address("alpha-web").is_none());
    let listener = manager.client_listener_address("alpha-client").unwrap();
    async fn request(listener: SocketAddr, bytes: &[u8]) -> (Vec<u8>, TcpStream) {
        let mut stream = TcpStream::connect(listener).await.unwrap();
        stream.write_all(bytes).await.unwrap();
        let response = read_head_bounded(&mut stream).await;
        assert!(!response.is_empty(), "response missing");
        let end = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let head = String::from_utf8_lossy(&response[..end]).to_ascii_lowercase();
        for forbidden in [
            "date:",
            "server:",
            "x-powered-by:",
            "etag:",
            "last-modified:",
            "via:",
            "x-http-proxy-reason:",
        ] {
            assert!(
                !head.lines().any(|line| line.starts_with(forbidden)),
                "{head}"
            );
        }
        assert!(head.contains("connection: close"), "{head}");
        (response, stream)
    }
    let (head, mut stream) =
        request(listener, b"GET / HTTP/1.1\r\nHost: example.i2p\r\n\r\n").await;
    assert!(head.starts_with(b"HTTP/1.1 200"));
    assert_eq!(
        read_body_bounded(&mut stream, &head).await,
        b"hello embedded"
    );
    drop(stream);
    let (head, mut stream) = request(
        listener,
        b"GET /index.html HTTP/1.1\r\nHost: example.i2p\r\nRange: bytes=1-3\r\n\r\n",
    )
    .await;
    assert!(head.starts_with(b"HTTP/1.1 206"));
    assert_eq!(read_body_bounded(&mut stream, &head).await, b"ell");
    drop(stream);
    let (head, stream) = request(listener, b"HEAD / HTTP/1.1\r\nHost: example.i2p\r\n\r\n").await;
    assert!(head.starts_with(b"HTTP/1.1 200"));
    assert!(head.ends_with(b"\r\n\r\n"));
    drop(stream);
    for path in ["/.secret", "/empty/", "/missing", "/../index.html"] {
        let body = format!("GET {path} HTTP/1.1\r\nHost: example.i2p\r\n\r\n");
        let (head, mut stream) = request(listener, body.as_bytes()).await;
        assert!(
            head.starts_with(b"HTTP/1.1 4"),
            "{:?}",
            String::from_utf8_lossy(&head)
        );
        let response = read_body_bounded(&mut stream, &head).await;
        assert!(!String::from_utf8_lossy(&response).contains("hidden-secret"));
    }
    #[cfg(unix)]
    {
        let (head, _) = request(
            listener,
            b"GET /alias HTTP/1.1\r\nHost: example.i2p\r\n\r\n",
        )
        .await;
        assert!(head.starts_with(b"HTTP/1.1 4"));
    }
    for bad in [
        &b"POST / HTTP/1.1\r\nHost: example.i2p\r\nContent-Length: 0\r\n\r\n"[..],
        &b"GET http://example.i2p/ HTTP/1.1\r\nHost: example.i2p\r\n\r\n"[..],
        &b"GET / HTTP/1.1\r\nHost: example.i2p\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"[..],
        &b"GET / HTTP/1.1\r\n\r\n"[..],
    ] {
        let (head, _) = request(listener, bad).await;
        assert!(head.starts_with(b"HTTP/1.1 4"));
    }
    // A fresh exchange after the rejected requests still uses the same site.
    let (head, mut stream) =
        request(listener, b"GET / HTTP/1.1\r\nHost: example.i2p\r\n\r\n").await;
    assert_eq!(
        read_body_bounded(&mut stream, &head).await,
        b"hello embedded"
    );
    assert!(manager.snapshot().server_syns_accepted_total > 0);
    assert_eq!(manager.snapshot().server_target_dials_succeeded_total, 0);
    cancel.cancel(i2pr_core::CancellationReason::ParentScope);
}
