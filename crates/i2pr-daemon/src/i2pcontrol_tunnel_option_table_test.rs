//! Round-trip coverage for every accepted control option outside pool shaping.
//!
//! Kind gates are checked with a value that would fail parsing, so a
//! contradictory or unsupported error means the gate ran first.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};

use i2pr_i2pcontrol::{MAX_OPTION_VALUE_LEN, TunnelType};
use i2pr_service_tunnels::ServiceTunnelKind::{
    GenericClient, GenericServer, HttpBidirServer, HttpClient, HttpServer, IrcClient, IrcServer,
    SocksIrc, StreamrClient, StreamrServer,
};
use i2pr_service_tunnels::{DestinationRef, ServiceKeyReference, ServiceTunnelKind};

use super::super::{
    ControlDefinition, ControlError, POOL_SHAPING_KEYS, SUPPORTED_289_OPTIONS,
    SUPPORTED_291_OPTIONS, SUPPORTED_292_OPTIONS, SUPPORTED_296_OPTIONS, SUPPORTED_297_OPTIONS,
    SUPPORTED_323_OPTIONS, SUPPORTED_324_OPTIONS, SUPPORTED_334_OPTIONS, SUPPORTED_342_OPTIONS,
    SUPPORTED_380_OPTIONS,
};
use super::{ControlSpecInputs, control_option_names, parse_control_options};

const BOOL_BAD: &[(&str, &str)] = &[
    ("yes", "must be true or false"),
    ("TRUE", "must be true or false"),
];
const HTTP_BOOL_BAD: &[(&str, &str)] = &[("yes", "HTTP filter must be a boolean")];
const RATE_BAD: &[(&str, &str)] = &[
    ("x", "connection rate must be an integer within 0..=100000"),
    (
        "100001",
        "connection rate must be an integer within 0..=100000",
    ),
];

struct Case {
    key: &'static str,
    kind: ServiceTunnelKind,
    valid: &'static str,
    invalid: &'static [(&'static str, &'static str)],
    denied: Option<Denied>,
}

struct Denied {
    kind: ServiceTunnelKind,
    expect: DenyExpect,
}

enum DenyExpect {
    Contradictory(&'static str),
    Unsupported,
}

fn deny(kind: ServiceTunnelKind, reason: &'static str) -> Option<Denied> {
    Some(Denied {
        kind,
        expect: DenyExpect::Contradictory(reason),
    })
}

fn deny_unsupported(kind: ServiceTunnelKind) -> Option<Denied> {
    Some(Denied {
        kind,
        expect: DenyExpect::Unsupported,
    })
}

fn localhost() -> IpAddr {
    IpAddr::V4(Ipv4Addr::LOCALHOST)
}

fn expected_after(key: &str) -> ControlSpecInputs {
    let mut inputs = ControlSpecInputs::default();
    match key {
        "sig_type" => inputs.sig_type_selected = true,
        "enc_type" => inputs.enc_type_selected = true,
        "shared" => inputs.shared_client = true,
        "persistent_client_key" => {
            inputs.persistent_client_key = true;
            inputs.persistent_client_key_declared = Some(true);
        }
        "priv_key_file" => {
            inputs.priv_key_file = Some(ServiceKeyReference::parse("client-key").expect("key"));
        }
        "new_dest" => inputs.proposal_new_dest = Some(0),
        "connect_delay" => inputs.connect_delay = true,
        "delay_open" => inputs.delay_open = true,
        "allow_user_agent" => inputs.allow_user_agent = Some(false),
        "allow_referer" => inputs.allow_referer = Some(false),
        "allow_accept" => inputs.allow_accept = Some(false),
        "allow_internal_ssl" => inputs.allow_internal_ssl = Some(false),
        "block_user_agents" => inputs.http_policy.block_user_agents = true,
        "block_access_in_proxies" => inputs.http_policy.block_access_in_proxies = true,
        "user_agents" => inputs.http_policy.user_agents = vec!["Mozilla".to_owned()],
        "post_limit" => inputs.http_policy.post_limits.window_seconds = 2,
        "post_limit_time" => inputs.http_policy.post_limits.client_ban_seconds = 2,
        "per_client_period" => inputs.http_policy.post_limits.client_max = 2,
        "total_period" => inputs.http_policy.post_limits.total_max = 2,
        "total_ban_time" => inputs.http_policy.post_limits.total_ban_seconds = 2,
        "address_helper" => inputs.http_policy.address_helper = false,
        "jump_list" => inputs.http_policy.jump_list = false,
        "spoofed_host" => inputs.http_policy.spoofed_host = Some("site.example".to_owned()),
        "block_referers" => inputs.http_policy.block_referers = false,
        "target_destination" => {
            inputs.destination = Some(DestinationRef::parse("example.i2p").expect("alias"));
        }
        "target_host" => inputs.target_host = Some(localhost()),
        "target_port" => inputs.target_port = Some(80),
        "listen_host" => inputs.listen_host = Some(localhost()),
        "listen_port" => inputs.listen_port = 9,
        "max_streams" => inputs.max_connections = 8,
        "client_per_minute" => inputs.connection_rates.client_per_minute = 2,
        "client_per_hour" => inputs.connection_rates.client_per_hour = 2,
        "client_per_day" => inputs.connection_rates.client_per_day = 2,
        "total_in_per_minute" => inputs.connection_rates.total_per_minute = 2,
        "total_in_per_hour" => inputs.connection_rates.total_per_hour = 2,
        "total_in_per_day" => inputs.connection_rates.total_per_day = 2,
        "profile" | "interactive" => inputs.profile_interactive = true,
        "idle_timeout" => inputs.idle_timeout_ms = Some(1_000),
        "close_on_idle" => inputs.idle_close = true,
        "new_dest_on_idle" => inputs.idle_new_dest = true,
        "reduce_on_idle" => inputs.idle_reduce = true,
        "close_time" => inputs.idle_close_timeout_ms = Some(60_000),
        "reduce_time" => inputs.idle_reduce_timeout_ms = Some(60_000),
        "reduce_count" => inputs.idle_reduce_count = Some(0),
        "proxy_username" => inputs.proxy_username = Some("user".to_owned()),
        "proxy_password" => inputs.proxy_password = Some("secret".to_owned()),
        "proxy_auth" => inputs.proxy_auth_declared = Some(false),
        "access_option" => inputs.proposal_access_option = Some("deny".to_owned()),
        "filter_file_path" => inputs.filter_file_path = Some("peers.txt".to_owned()),
        "access_list" => inputs.proposal_access_list = Some("abc".to_owned()),
        "white_list" => inputs
            .access_allow_sources
            .push(("white_list".to_owned(), "abc".to_owned())),
        "black_list" => inputs
            .access_deny_sources
            .push(("black_list".to_owned(), "abc".to_owned())),
        "local_udp_host" => inputs.local_udp_host = Some(localhost()),
        "local_udp_port" => inputs.local_udp_port = Some(9),
        "remote_udp_host" => inputs.remote_udp_host = Some(localhost()),
        "target_i2p_port" => inputs.target_i2p_port = 9,
        "streamr_subscribe_interval" => inputs.subscribe_interval_ms = Some(4),
        "streamr_expiry" => inputs.subscription_expiry_ms = Some(4),
        "streamr_max_subscribers" => inputs.max_subscribers = Some(4),
        "streamr_payload_limit" => inputs.payload_limit_bytes = Some(4),
        "unique_local_address" => inputs.unique_local_address = true,
        "multihoming" => inputs.multihoming = true,
        "reply_bundling" => inputs.reply_bundling = true,
        "use_ssl" => inputs.use_ssl = true,
        "description"
        | "start_on_load"
        | "encrypt_lease_set"
        | "leaseset_password"
        | "leaseset_client_auth"
        | "proxy_list"
        | "use_outproxy_plugin"
        | "outproxy_auth"
        | "outproxy_username"
        | "outproxy_password"
        | "outproxy_type"
        | "ssl_proxies"
        | "leaseset_client_credential" => {}
        other => panic!("no stored-state assertion for {other}"),
    }
    inputs
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            key: "sig_type",
            kind: GenericClient,
            valid: "7",
            invalid: &[("1", "SigType supports only EdDSA_SHA512_ED25519 (type 7)")],
            denied: None,
        },
        Case {
            key: "enc_type",
            kind: GenericClient,
            valid: "4",
            invalid: &[("0", "EncType supports only LeaseSet2 X25519 (type 4)")],
            denied: None,
        },
        Case {
            key: "shared",
            kind: GenericClient,
            valid: "true",
            invalid: BOOL_BAD,
            denied: deny(
                StreamrClient,
                "Shared applies to client tunnels with a local Destination",
            ),
        },
        Case {
            key: "persistent_client_key",
            kind: StreamrClient,
            valid: "true",
            invalid: BOOL_BAD,
            denied: deny(
                GenericServer,
                "PersistentClientKey applies to client tunnels only",
            ),
        },
        Case {
            key: "priv_key_file",
            kind: GenericClient,
            valid: "client-key",
            invalid: &[(
                "Bad",
                "PrivKeyFile must be a logical lowercase key reference, not a path",
            )],
            denied: None,
        },
        Case {
            key: "new_dest",
            kind: StreamrClient,
            valid: "0",
            invalid: &[
                ("3", "NewDest must be 0, 1, or 2"),
                ("x", "NewDest must be 0, 1, or 2"),
                ("256", "NewDest must be 0, 1, or 2"),
            ],
            denied: deny(GenericServer, "NewDest applies to client tunnels only"),
        },
        Case {
            key: "connect_delay",
            kind: GenericClient,
            valid: "true",
            invalid: BOOL_BAD,
            denied: deny(
                HttpClient,
                "ConnectDelay applies to generic client tunnels only",
            ),
        },
        Case {
            key: "delay_open",
            kind: GenericClient,
            valid: "true",
            invalid: BOOL_BAD,
            denied: deny(StreamrClient, "DelayOpen applies to client tunnels only"),
        },
        Case {
            key: "description",
            kind: GenericClient,
            valid: "note",
            invalid: &[],
            denied: None,
        },
        Case {
            key: "allow_user_agent",
            kind: HttpBidirServer,
            valid: "false",
            invalid: HTTP_BOOL_BAD,
            denied: deny(
                HttpServer,
                "HTTP request filters apply to HTTP client families only",
            ),
        },
        Case {
            key: "allow_referer",
            kind: HttpBidirServer,
            valid: "false",
            invalid: HTTP_BOOL_BAD,
            denied: deny(
                HttpServer,
                "HTTP request filters apply to HTTP client families only",
            ),
        },
        Case {
            key: "allow_accept",
            kind: HttpBidirServer,
            valid: "false",
            invalid: HTTP_BOOL_BAD,
            denied: deny(
                HttpServer,
                "HTTP request filters apply to HTTP client families only",
            ),
        },
        Case {
            key: "allow_internal_ssl",
            kind: HttpBidirServer,
            valid: "false",
            invalid: HTTP_BOOL_BAD,
            denied: deny(
                HttpServer,
                "HTTP request filters apply to HTTP client families only",
            ),
        },
        Case {
            key: "block_user_agents",
            kind: HttpBidirServer,
            valid: "true",
            invalid: BOOL_BAD,
            denied: deny(
                HttpClient,
                "BlockUserAgents applies to HTTP server kinds only",
            ),
        },
        Case {
            key: "block_access_in_proxies",
            kind: HttpBidirServer,
            valid: "true",
            invalid: BOOL_BAD,
            denied: deny(
                HttpClient,
                "BlockAccessInProxies applies to HTTP server kinds only",
            ),
        },
        Case {
            key: "user_agents",
            kind: HttpBidirServer,
            valid: "Mozilla",
            invalid: &[(
                "bad\nrule",
                "UserAgents exceeds the bounded substring rule format",
            )],
            denied: deny(HttpClient, "UserAgents applies to HTTP server kinds only"),
        },
        Case {
            key: "post_limit",
            kind: HttpBidirServer,
            valid: "2",
            invalid: RATE_BAD,
            denied: deny(HttpClient, "POST limits apply to HTTP server tunnels only"),
        },
        Case {
            key: "post_limit_time",
            kind: HttpBidirServer,
            valid: "2",
            invalid: RATE_BAD,
            denied: deny(HttpClient, "POST limits apply to HTTP server tunnels only"),
        },
        Case {
            key: "per_client_period",
            kind: HttpBidirServer,
            valid: "2",
            invalid: RATE_BAD,
            denied: deny(HttpClient, "POST limits apply to HTTP server tunnels only"),
        },
        Case {
            key: "total_period",
            kind: HttpBidirServer,
            valid: "2",
            invalid: RATE_BAD,
            denied: deny(HttpClient, "POST limits apply to HTTP server tunnels only"),
        },
        Case {
            key: "total_ban_time",
            kind: HttpBidirServer,
            valid: "2",
            invalid: RATE_BAD,
            denied: deny(HttpClient, "POST limits apply to HTTP server tunnels only"),
        },
        Case {
            key: "address_helper",
            kind: HttpBidirServer,
            valid: "false",
            invalid: BOOL_BAD,
            denied: deny(
                HttpClient,
                "address_helper applies to HTTP server kinds only",
            ),
        },
        Case {
            key: "jump_list",
            kind: HttpBidirServer,
            valid: "false",
            invalid: BOOL_BAD,
            denied: deny(HttpClient, "jump_list applies to HTTP server kinds only"),
        },
        Case {
            key: "spoofed_host",
            kind: HttpBidirServer,
            valid: "site.example",
            invalid: &[
                (" ", "must be a bounded ASCII DNS hostname"),
                ("..", "must be a bounded ASCII DNS hostname"),
            ],
            denied: deny(HttpClient, "spoofed_host applies to HTTP server kinds only"),
        },
        Case {
            key: "block_referers",
            kind: HttpBidirServer,
            valid: "false",
            invalid: BOOL_BAD,
            denied: deny(
                HttpClient,
                "block_referers applies to HTTP server kinds only",
            ),
        },
        Case {
            key: "target_destination",
            kind: StreamrClient,
            valid: "example.i2p",
            invalid: &[
                ("", "destination reference malformed"),
                ("127.0.0.1", "destination reference malformed"),
            ],
            denied: deny(
                GenericServer,
                "target_destination applies to client kinds only",
            ),
        },
        Case {
            key: "target_host",
            kind: IrcServer,
            valid: "127.0.0.1",
            invalid: &[
                ("unix:/tmp/sock", "unix targets are not yet supported"),
                ("not-an-ip", "target_host must be an IP literal"),
                ("8.8.8.8", "target_host must be loopback"),
            ],
            denied: deny(GenericClient, "target_host applies to server kinds only"),
        },
        Case {
            key: "target_port",
            kind: IrcServer,
            valid: "80",
            invalid: &[
                ("x", "target_port must be 0..=65535"),
                ("65536", "target_port must be 0..=65535"),
            ],
            denied: deny(GenericClient, "target_port applies to server kinds only"),
        },
        Case {
            key: "listen_host",
            kind: HttpBidirServer,
            valid: "127.0.0.1",
            invalid: &[
                ("unix:/tmp/sock", "listen_host must be an IP literal"),
                ("not-an-ip", "listen_host must be an IP literal"),
                ("8.8.8.8", "listen_host must be loopback"),
            ],
            denied: deny(HttpServer, "listen_host applies to client kinds only"),
        },
        Case {
            key: "listen_port",
            kind: HttpBidirServer,
            valid: "9",
            invalid: &[
                ("x", "listen_port must be 0..=65535"),
                ("65536", "listen_port must be 0..=65535"),
            ],
            denied: deny(HttpServer, "listen_port applies to client kinds only"),
        },
        Case {
            key: "start_on_load",
            kind: GenericClient,
            valid: "true",
            invalid: BOOL_BAD,
            denied: None,
        },
        Case {
            key: "max_streams",
            kind: GenericClient,
            valid: "8",
            invalid: &[
                ("x", "max_streams must be a positive integer"),
                ("0", "max_streams must be within 1..=128"),
                ("129", "max_streams must be within 1..=128"),
            ],
            denied: None,
        },
        Case {
            key: "client_per_minute",
            kind: StreamrServer,
            valid: "2",
            invalid: RATE_BAD,
            denied: deny(
                StreamrClient,
                "connection-rate controls require a server or Streamr publisher",
            ),
        },
        Case {
            key: "client_per_hour",
            kind: StreamrServer,
            valid: "2",
            invalid: RATE_BAD,
            denied: deny(
                StreamrClient,
                "connection-rate controls require a server or Streamr publisher",
            ),
        },
        Case {
            key: "client_per_day",
            kind: StreamrServer,
            valid: "2",
            invalid: RATE_BAD,
            denied: deny(
                StreamrClient,
                "connection-rate controls require a server or Streamr publisher",
            ),
        },
        Case {
            key: "total_in_per_minute",
            kind: StreamrServer,
            valid: "2",
            invalid: RATE_BAD,
            denied: deny(
                StreamrClient,
                "connection-rate controls require a server or Streamr publisher",
            ),
        },
        Case {
            key: "total_in_per_hour",
            kind: StreamrServer,
            valid: "2",
            invalid: RATE_BAD,
            denied: deny(
                StreamrClient,
                "connection-rate controls require a server or Streamr publisher",
            ),
        },
        Case {
            key: "total_in_per_day",
            kind: StreamrServer,
            valid: "2",
            invalid: RATE_BAD,
            denied: deny(
                StreamrClient,
                "connection-rate controls require a server or Streamr publisher",
            ),
        },
        Case {
            key: "profile",
            kind: GenericClient,
            valid: "interactive",
            invalid: &[("fast", "profile must be \"bulk\" or \"interactive\"")],
            denied: deny(StreamrServer, "profile applies to streaming kinds only"),
        },
        Case {
            key: "interactive",
            kind: GenericClient,
            valid: "true",
            invalid: BOOL_BAD,
            denied: deny(StreamrServer, "interactive applies to streaming kinds only"),
        },
        Case {
            key: "idle_timeout",
            kind: GenericClient,
            valid: "1000",
            invalid: &[
                ("x", "idle_timeout must be an integer in milliseconds"),
                (
                    "999",
                    "idle_timeout must be within 1000..=86400000 milliseconds",
                ),
                (
                    "86400001",
                    "idle_timeout must be within 1000..=86400000 milliseconds",
                ),
            ],
            denied: None,
        },
        Case {
            key: "close_on_idle",
            kind: GenericClient,
            valid: "true",
            invalid: BOOL_BAD,
            denied: None,
        },
        Case {
            key: "new_dest_on_idle",
            kind: GenericClient,
            valid: "true",
            invalid: BOOL_BAD,
            denied: None,
        },
        Case {
            key: "reduce_on_idle",
            kind: GenericClient,
            valid: "true",
            invalid: BOOL_BAD,
            denied: None,
        },
        Case {
            key: "close_time",
            kind: GenericClient,
            valid: "1",
            invalid: &[
                ("x", "CloseTime must be an integer number of minutes"),
                ("10000", "CloseTime must be within 0..=9999 minutes"),
                (
                    "18446744073709551615",
                    "CloseTime exceeds the bounded idle deadline",
                ),
            ],
            denied: None,
        },
        Case {
            key: "reduce_time",
            kind: GenericClient,
            valid: "1",
            invalid: &[
                ("x", "ReduceTime must be an integer number of minutes"),
                ("10000", "ReduceTime must be within 0..=9999 minutes"),
                (
                    "18446744073709551615",
                    "ReduceTime exceeds the bounded idle deadline",
                ),
            ],
            denied: None,
        },
        Case {
            key: "reduce_count",
            kind: GenericClient,
            valid: "0",
            invalid: &[
                ("10", "ReduceCount must be within 0..=9"),
                ("x", "ReduceCount must be within 0..=9"),
                ("256", "ReduceCount must be within 0..=9"),
            ],
            denied: None,
        },
        Case {
            key: "proxy_username",
            kind: SocksIrc,
            valid: "user",
            invalid: &[],
            denied: deny(
                IrcClient,
                "proxy_username applies to proxy client kinds only",
            ),
        },
        Case {
            key: "proxy_password",
            kind: SocksIrc,
            valid: "secret",
            invalid: &[],
            denied: deny(
                IrcClient,
                "proxy_password applies to proxy client kinds only",
            ),
        },
        Case {
            key: "proxy_auth",
            kind: SocksIrc,
            valid: "false",
            invalid: BOOL_BAD,
            denied: deny(IrcClient, "proxy_auth applies to proxy client kinds only"),
        },
        Case {
            key: "access_option",
            kind: GenericServer,
            valid: "deny",
            invalid: &[("both", "AccessOption must be allow or deny")],
            denied: deny(IrcServer, "AccessOption applies to server tunnels only"),
        },
        Case {
            key: "filter_file_path",
            kind: IrcServer,
            valid: "peers.txt",
            invalid: &[("", "FilterFilePath must be a bounded relative path")],
            denied: deny(
                GenericClient,
                "FilterFilePath applies to server tunnels only",
            ),
        },
        Case {
            key: "access_list",
            kind: GenericServer,
            valid: "abc",
            invalid: &[],
            denied: deny(IrcServer, "access lists apply to server kinds only"),
        },
        Case {
            key: "white_list",
            kind: GenericServer,
            valid: "abc",
            invalid: &[],
            denied: deny(IrcServer, "access lists apply to server kinds only"),
        },
        Case {
            key: "black_list",
            kind: GenericServer,
            valid: "abc",
            invalid: &[],
            denied: deny(IrcServer, "access lists apply to server kinds only"),
        },
        Case {
            key: "local_udp_host",
            kind: StreamrClient,
            valid: "127.0.0.1",
            invalid: &[
                ("not-an-ip", "local_udp_host must be an IP literal"),
                ("8.8.8.8", "local_udp_host must be loopback"),
            ],
            denied: deny(
                GenericClient,
                "local_udp_host applies to Streamr kinds only",
            ),
        },
        Case {
            key: "local_udp_port",
            kind: StreamrClient,
            valid: "9",
            invalid: &[
                ("x", "local_udp_port must be 0..=65535"),
                ("65536", "local_udp_port must be 0..=65535"),
            ],
            denied: deny(
                GenericClient,
                "local_udp_port applies to Streamr kinds only",
            ),
        },
        Case {
            key: "remote_udp_host",
            kind: StreamrClient,
            valid: "127.0.0.1",
            invalid: &[
                ("not-an-ip", "remote_udp_host must be an IP literal"),
                ("8.8.8.8", "remote_udp_host must be loopback"),
            ],
            denied: deny(
                StreamrServer,
                "remote_udp_host applies to streamr-client only",
            ),
        },
        Case {
            key: "target_i2p_port",
            kind: StreamrClient,
            valid: "9",
            invalid: &[
                ("x", "target_i2p_port must be 0..=65535"),
                ("65536", "target_i2p_port must be 0..=65535"),
            ],
            denied: deny(
                StreamrServer,
                "target_i2p_port applies to streamr-client only",
            ),
        },
        Case {
            key: "streamr_subscribe_interval",
            kind: StreamrClient,
            valid: "4",
            invalid: &[("x", "streamr_subscribe_interval must be an integer")],
            denied: deny(
                StreamrServer,
                "streamr_subscribe_interval applies to streamr-client only",
            ),
        },
        Case {
            key: "streamr_expiry",
            kind: StreamrServer,
            valid: "4",
            invalid: &[("x", "streamr_expiry must be an integer")],
            denied: deny(
                StreamrClient,
                "streamr_expiry applies to streamr-server only",
            ),
        },
        Case {
            key: "streamr_max_subscribers",
            kind: StreamrServer,
            valid: "4",
            invalid: &[("x", "streamr_max_subscribers must be an integer")],
            denied: deny(
                StreamrClient,
                "streamr_max_subscribers applies to streamr-server only",
            ),
        },
        Case {
            key: "streamr_payload_limit",
            kind: StreamrClient,
            valid: "4",
            invalid: &[("x", "streamr_payload_limit must be an integer")],
            denied: deny(
                GenericClient,
                "streamr_payload_limit applies to Streamr kinds only",
            ),
        },
        Case {
            key: "unique_local_address",
            kind: GenericServer,
            valid: "true",
            invalid: BOOL_BAD,
            denied: deny(
                IrcServer,
                "unique_local_address applies to server kinds only",
            ),
        },
        Case {
            key: "multihoming",
            kind: GenericServer,
            valid: "true",
            invalid: BOOL_BAD,
            denied: deny(IrcServer, "multihoming applies to server kinds only"),
        },
        Case {
            key: "reply_bundling",
            kind: GenericClient,
            valid: "true",
            invalid: BOOL_BAD,
            denied: None,
        },
        Case {
            key: "use_ssl",
            kind: GenericServer,
            valid: "true",
            invalid: BOOL_BAD,
            denied: deny(IrcServer, "use_ssl applies to server kinds only"),
        },
        Case {
            key: "encrypt_lease_set",
            kind: GenericServer,
            valid: "1",
            invalid: &[],
            denied: deny_unsupported(GenericClient),
        },
        Case {
            key: "leaseset_password",
            kind: GenericClient,
            valid: "1",
            invalid: &[],
            denied: deny_unsupported(StreamrClient),
        },
        Case {
            key: "leaseset_client_auth",
            kind: HttpServer,
            valid: "1",
            invalid: &[],
            denied: deny_unsupported(HttpClient),
        },
        Case {
            key: "proxy_list",
            kind: GenericClient,
            valid: "1",
            invalid: &[],
            denied: None,
        },
        Case {
            key: "use_outproxy_plugin",
            kind: GenericClient,
            valid: "1",
            invalid: &[],
            denied: None,
        },
        Case {
            key: "outproxy_auth",
            kind: GenericClient,
            valid: "1",
            invalid: &[],
            denied: None,
        },
        Case {
            key: "outproxy_username",
            kind: GenericClient,
            valid: "1",
            invalid: &[],
            denied: None,
        },
        Case {
            key: "outproxy_password",
            kind: GenericClient,
            valid: "1",
            invalid: &[],
            denied: None,
        },
        Case {
            key: "outproxy_type",
            kind: GenericClient,
            valid: "1",
            invalid: &[],
            denied: None,
        },
        Case {
            key: "ssl_proxies",
            kind: GenericClient,
            valid: "1",
            invalid: &[],
            denied: None,
        },
        Case {
            key: "leaseset_client_credential",
            kind: GenericClient,
            valid: "1",
            invalid: &[],
            denied: None,
        },
    ]
}

fn tunnel_type_for(kind: ServiceTunnelKind) -> TunnelType {
    match kind {
        GenericClient => TunnelType::Client,
        GenericServer => TunnelType::Server,
        HttpClient => TunnelType::HttpClient,
        ServiceTunnelKind::Socks5Client => TunnelType::Socks,
        IrcClient => TunnelType::IrcClient,
        IrcServer => TunnelType::IrcServer,
        ServiceTunnelKind::ConnectClient => TunnelType::ConnectClient,
        SocksIrc => TunnelType::SocksIrc,
        HttpServer => TunnelType::HttpServer,
        HttpBidirServer => TunnelType::HttpBidirServer,
        StreamrClient => TunnelType::StreamrClient,
        StreamrServer => TunnelType::StreamrServer,
    }
}

fn parse_pairs(
    kind: ServiceTunnelKind,
    pairs: &[(&str, &str)],
) -> Result<ControlSpecInputs, ControlError> {
    let mut options = BTreeMap::new();
    for (key, value) in pairs {
        options.insert((*key).to_owned(), (*value).to_owned());
    }
    let definition = ControlDefinition {
        name: "probe".to_owned(),
        tunnel_type: tunnel_type_for(kind),
        options,
        start_on_load: true,
    };
    parse_control_options(&definition, kind)
}

fn parse_one(
    kind: ServiceTunnelKind,
    key: &str,
    value: &str,
) -> Result<ControlSpecInputs, ControlError> {
    parse_pairs(kind, &[(key, value)])
}

fn supported_names() -> BTreeSet<&'static str> {
    let groups: [&[&str]; 10] = [
        &SUPPORTED_289_OPTIONS,
        &SUPPORTED_291_OPTIONS,
        &SUPPORTED_292_OPTIONS,
        &SUPPORTED_296_OPTIONS,
        &SUPPORTED_297_OPTIONS,
        &SUPPORTED_323_OPTIONS,
        &SUPPORTED_324_OPTIONS,
        &SUPPORTED_334_OPTIONS,
        &SUPPORTED_342_OPTIONS,
        &SUPPORTED_380_OPTIONS,
    ];
    let mut names = BTreeSet::new();
    for group in groups {
        for key in group {
            assert!(names.insert(*key), "duplicate supported option {key}");
        }
    }
    names
}

#[test]
fn control_option_table_covers_every_accepted_option() {
    let table = control_option_names();
    let table_set: BTreeSet<_> = table.iter().copied().collect();
    assert_eq!(table.len(), table_set.len(), "duplicate descriptor names");
    let pool: BTreeSet<_> = POOL_SHAPING_KEYS.iter().map(|(name, _)| *name).collect();
    assert!(
        table_set.is_disjoint(&pool),
        "pool-shaping keys belong only in POOL_SHAPING_KEYS"
    );
    let mut accepted = table_set.clone();
    accepted.extend(pool);
    assert_eq!(accepted, supported_names());

    let rows = cases();
    let row_set: BTreeSet<_> = rows.iter().map(|row| row.key).collect();
    assert_eq!(row_set.len(), rows.len(), "duplicate coverage rows");
    assert_eq!(row_set, table_set);

    for row in &rows {
        let parsed = parse_one(row.kind, row.key, row.valid).unwrap_or_else(|err| {
            panic!(
                "{} = {:?} on {:?} failed: {err}",
                row.key, row.valid, row.kind
            )
        });
        assert_eq!(parsed, expected_after(row.key), "round-trip {}", row.key);
        for (bad, reason) in row.invalid {
            let err = parse_one(row.kind, row.key, bad).expect_err("invalid value");
            assert_eq!(
                err,
                ControlError::InvalidOption {
                    option: (*row.key).to_owned(),
                    reason,
                },
                "{} rejected {bad:?}",
                row.key
            );
        }
        if let Some(denied) = &row.denied {
            let err = parse_one(denied.kind, row.key, "###").expect_err("denied kind");
            match denied.expect {
                DenyExpect::Contradictory(reason) => assert_eq!(
                    err,
                    ControlError::ContradictoryOptions {
                        name: "probe".to_owned(),
                        reason,
                    },
                    "{} on {:?}",
                    row.key,
                    denied.kind
                ),
                DenyExpect::Unsupported => assert_eq!(
                    err,
                    ControlError::UnsupportedOption((*row.key).to_owned()),
                    "{} on {:?}",
                    row.key,
                    denied.kind
                ),
            }
        }
    }
}

#[test]
fn control_option_table_preserves_parse_side_conditions() {
    let shaped = parse_one(GenericClient, "inbound_length", "1").expect("shaping");
    assert_eq!(shaped.pool_shaping.inbound_length, Some(1));
    assert_eq!(
        shaped.max_connections,
        ControlSpecInputs::default().max_connections
    );

    let unknown = parse_one(GenericClient, "not_a_control_option", "1").expect_err("unknown");
    assert_eq!(
        unknown,
        ControlError::UnsupportedOption(super::super::rejected_option_reason(
            TunnelType::Client,
            "not_a_control_option",
        ))
    );

    let bulk_keeps_interactive = parse_pairs(
        GenericClient,
        &[("interactive", "true"), ("profile", "bulk")],
    )
    .expect("profile or-combines");
    assert!(bulk_keeps_interactive.profile_interactive);
    let interactive_after_false = parse_pairs(
        GenericClient,
        &[("interactive", "false"), ("profile", "interactive")],
    )
    .expect("profile sets interactive");
    assert!(interactive_after_false.profile_interactive);
    let bulk_alone = parse_one(GenericClient, "profile", "bulk").expect("bulk");
    assert!(!bulk_alone.profile_interactive);

    let persistent_false =
        parse_one(GenericClient, "persistent_client_key", "false").expect("declared false");
    assert!(!persistent_false.persistent_client_key);
    assert_eq!(persistent_false.persistent_client_key_declared, Some(false));

    let sig = parse_one(GenericClient, "sig_type", "EDDSA_SHA512_ED25519").expect("sig alias");
    assert!(sig.sig_type_selected);

    let ceiling = "n".repeat(MAX_OPTION_VALUE_LEN);
    parse_one(GenericClient, "description", &ceiling).expect("description at the ceiling");
    let over = parse_one(
        GenericClient,
        "description",
        &"n".repeat(MAX_OPTION_VALUE_LEN + 1),
    )
    .expect_err("description over the ceiling");
    assert_eq!(
        over,
        ControlError::InvalidOption {
            option: "description".to_owned(),
            reason: "description exceeds the Proposal string ceiling",
        }
    );

    let path_ok = "p".repeat(128);
    parse_one(GenericServer, "filter_file_path", &path_ok).expect("filter path at 128");
    let path_over = parse_one(GenericServer, "filter_file_path", &"p".repeat(129))
        .expect_err("filter path over 128");
    assert_eq!(
        path_over,
        ControlError::InvalidOption {
            option: "filter_file_path".to_owned(),
            reason: "FilterFilePath must be a bounded relative path",
        }
    );
}
