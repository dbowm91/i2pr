//! Descriptor tables for control-spec option parsing.
//!
//! Each accepted option outside the pool-shaping table is one row: name,
//! kind gate, parse, and the field it writes. Reason strings are the ones
//! the inline arms returned. Cross-field rules stay in the spec builder.

use std::net::IpAddr;

use i2pr_i2pcontrol::MAX_OPTION_VALUE_LEN;
use i2pr_service_tunnels::{
    DestinationRef, MAX_IDLE_TIMEOUT_MS, MIN_IDLE_TIMEOUT_MS, ServiceKeyReference,
    ServiceTunnelKind,
};

use super::{ControlDefinition, ControlError, PoolShapingInputs};

/// Values collected from one definition's option map.
///
/// Kind gates and per-value checks run here. Identity conflicts, access-list
/// folding, idle pairing, and shaping agreement run afterwards.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ControlSpecInputs {
    pub(super) destination: Option<DestinationRef>,
    pub(super) target_host: Option<IpAddr>,
    pub(super) target_port: Option<u16>,
    pub(super) listen_host: Option<IpAddr>,
    pub(super) listen_port: u16,
    pub(super) max_connections: usize,
    pub(super) pool_shaping: PoolShapingInputs,
    pub(super) profile_interactive: bool,
    pub(super) idle_timeout_ms: Option<u64>,
    pub(super) idle_close: bool,
    pub(super) idle_new_dest: bool,
    pub(super) idle_reduce: bool,
    pub(super) idle_close_timeout_ms: Option<u64>,
    pub(super) idle_reduce_timeout_ms: Option<u64>,
    pub(super) idle_reduce_count: Option<u8>,
    pub(super) proxy_username: Option<String>,
    pub(super) proxy_password: Option<String>,
    pub(super) proxy_auth_declared: Option<bool>,
    pub(super) shared_client: bool,
    pub(super) persistent_client_key: bool,
    pub(super) persistent_client_key_declared: Option<bool>,
    pub(super) priv_key_file: Option<ServiceKeyReference>,
    pub(super) proposal_new_dest: Option<u8>,
    pub(super) connect_delay: bool,
    pub(super) delay_open: bool,
    pub(super) sig_type_selected: bool,
    pub(super) enc_type_selected: bool,
    pub(super) allow_user_agent: Option<bool>,
    pub(super) allow_referer: Option<bool>,
    pub(super) allow_accept: Option<bool>,
    pub(super) allow_internal_ssl: Option<bool>,
    pub(super) access_allow_sources: Vec<(String, String)>,
    pub(super) access_deny_sources: Vec<(String, String)>,
    pub(super) proposal_access_list: Option<String>,
    pub(super) proposal_access_option: Option<String>,
    pub(super) filter_file_path: Option<String>,
    pub(super) connection_rates: i2pr_service_tunnels::ServerConnectionRateLimits,
    pub(super) unique_local_address: bool,
    pub(super) multihoming: bool,
    pub(super) reply_bundling: bool,
    pub(super) use_ssl: bool,
    pub(super) http_policy: i2pr_service_tunnels::HttpServerPolicy,
    pub(super) local_udp_host: Option<IpAddr>,
    pub(super) local_udp_port: Option<u16>,
    pub(super) remote_udp_host: Option<IpAddr>,
    pub(super) target_i2p_port: u16,
    pub(super) subscribe_interval_ms: Option<u64>,
    pub(super) subscription_expiry_ms: Option<u64>,
    pub(super) max_subscribers: Option<usize>,
    pub(super) payload_limit_bytes: Option<usize>,
}

impl Default for ControlSpecInputs {
    fn default() -> Self {
        Self {
            destination: None,
            target_host: None,
            target_port: None,
            listen_host: None,
            listen_port: 0,
            max_connections: super::DEFAULT_CONTROL_MAX_CONNECTIONS,
            pool_shaping: PoolShapingInputs::default(),
            profile_interactive: false,
            idle_timeout_ms: None,
            idle_close: false,
            idle_new_dest: false,
            idle_reduce: false,
            idle_close_timeout_ms: None,
            idle_reduce_timeout_ms: None,
            idle_reduce_count: None,
            proxy_username: None,
            proxy_password: None,
            proxy_auth_declared: None,
            shared_client: false,
            persistent_client_key: false,
            persistent_client_key_declared: None,
            priv_key_file: None,
            proposal_new_dest: None,
            connect_delay: false,
            delay_open: false,
            sig_type_selected: false,
            enc_type_selected: false,
            allow_user_agent: None,
            allow_referer: None,
            allow_accept: None,
            allow_internal_ssl: None,
            access_allow_sources: Vec::new(),
            access_deny_sources: Vec::new(),
            proposal_access_list: None,
            proposal_access_option: None,
            filter_file_path: None,
            connection_rates: i2pr_service_tunnels::ServerConnectionRateLimits::default(),
            unique_local_address: false,
            multihoming: false,
            reply_bundling: false,
            use_ssl: false,
            http_policy: i2pr_service_tunnels::HttpServerPolicy::default(),
            local_udp_host: None,
            local_udp_port: None,
            remote_udp_host: None,
            target_i2p_port: 0,
            subscribe_interval_ms: None,
            subscription_expiry_ms: None,
            max_subscribers: None,
            payload_limit_bytes: None,
        }
    }
}

/// Client kinds that own a local Destination, excluding Streamr.
const CLIENT_LOCAL: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::GenericClient,
    ServiceTunnelKind::HttpClient,
    ServiceTunnelKind::Socks5Client,
    ServiceTunnelKind::IrcClient,
    ServiceTunnelKind::ConnectClient,
    ServiceTunnelKind::SocksIrc,
];

/// Client kinds, including the Streamr subscriber.
const CLIENT_KINDS: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::GenericClient,
    ServiceTunnelKind::HttpClient,
    ServiceTunnelKind::Socks5Client,
    ServiceTunnelKind::IrcClient,
    ServiceTunnelKind::ConnectClient,
    ServiceTunnelKind::SocksIrc,
    ServiceTunnelKind::StreamrClient,
];

const GENERIC_CLIENT: &[ServiceTunnelKind] = &[ServiceTunnelKind::GenericClient];

const HTTP_CLIENT_FAMILIES: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::HttpClient,
    ServiceTunnelKind::HttpBidirServer,
];

const HTTP_SERVERS: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::HttpServer,
    ServiceTunnelKind::HttpBidirServer,
];

const SERVER_TARGETS: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::GenericServer,
    ServiceTunnelKind::IrcServer,
    ServiceTunnelKind::HttpServer,
    ServiceTunnelKind::HttpBidirServer,
];

/// Kinds that reject `listen_host` and `listen_port`.
///
/// The bidirectional HTTP server is absent on purpose: its client half listens.
const LISTEN_EXCLUDED: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::GenericServer,
    ServiceTunnelKind::IrcServer,
    ServiceTunnelKind::HttpServer,
    ServiceTunnelKind::StreamrClient,
    ServiceTunnelKind::StreamrServer,
];

const RATE_KINDS: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::GenericServer,
    ServiceTunnelKind::HttpServer,
    ServiceTunnelKind::HttpBidirServer,
    ServiceTunnelKind::IrcServer,
    ServiceTunnelKind::StreamrServer,
];

const STREAMING_EXCLUDED: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::StreamrClient,
    ServiceTunnelKind::StreamrServer,
];

const PROXY_KINDS: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::HttpClient,
    ServiceTunnelKind::Socks5Client,
    ServiceTunnelKind::ConnectClient,
    ServiceTunnelKind::SocksIrc,
];

/// Server kinds for access lists and the singular server-dial flags.
///
/// IRC servers take a target and a filter file, and they do not take these.
const DIAL_AND_ACCESS: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::GenericServer,
    ServiceTunnelKind::HttpServer,
    ServiceTunnelKind::HttpBidirServer,
];

const FILTER_SERVERS: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::GenericServer,
    ServiceTunnelKind::IrcServer,
    ServiceTunnelKind::HttpServer,
    ServiceTunnelKind::HttpBidirServer,
];

const STREAMR_KINDS: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::StreamrClient,
    ServiceTunnelKind::StreamrServer,
];

const STREAMR_CLIENT: &[ServiceTunnelKind] = &[ServiceTunnelKind::StreamrClient];

const STREAMR_SERVER: &[ServiceTunnelKind] = &[ServiceTunnelKind::StreamrServer];

/// Kinds that publish a LeaseSet.
const PUBLISHER_KINDS: &[ServiceTunnelKind] = &[
    ServiceTunnelKind::GenericServer,
    ServiceTunnelKind::IrcServer,
    ServiceTunnelKind::HttpServer,
    ServiceTunnelKind::HttpBidirServer,
    ServiceTunnelKind::StreamrServer,
];

#[derive(Clone, Copy)]
enum KindGate {
    Any,
    Allow(&'static [ServiceTunnelKind]),
    Deny(&'static [ServiceTunnelKind]),
    /// Publisher kinds, plus `leaseset_password` on a consumer client.
    ///
    /// The other two LeaseSet keys stay publisher-only. Pairing with
    /// `target_destination` is enforced after this loop because that key
    /// sorts later.
    LeaseSet,
}

#[derive(Clone, Copy)]
enum Rejection {
    None,
    Contradictory(&'static str),
    Unsupported,
}

#[derive(Clone, Copy)]
enum Parse {
    Bool,
    BoolDiscard,
    HttpBool(&'static str),
    OneOf(&'static [&'static str], &'static str),
    U8AtMost(u8, &'static str),
    U16(&'static str),
    U64(&'static str),
    Usize(&'static str),
    MaxStreams(&'static str, &'static str),
    IdleTimeout(&'static str, &'static str),
    /// Parse reason, overflow reason, then the minute-range reason.
    /// Overflow is checked before the range, matching the previous arms.
    Minutes(&'static str, &'static str, &'static str),
    MaxLen(usize, &'static str),
    Loopback(&'static str, &'static str),
    /// Unix prefix, then the IP-literal reason, then the loopback reason.
    LoopbackRejectUnix(&'static str, &'static str, &'static str),
    Destination(&'static str),
    KeyReference(&'static str),
    Profile(&'static str),
    UserAgents(&'static str),
    SpoofedHost(&'static str),
    AccessMode(&'static str),
    FilterPath(usize, &'static str),
    Rate,
    Text,
    Acknowledge,
}

#[derive(Clone, Copy)]
enum Slot {
    SigTypeSelected,
    EncTypeSelected,
    SharedClient,
    PersistentClientKey,
    PrivKeyFile,
    NewDest,
    ConnectDelay,
    DelayOpen,
    Ignored,
    AllowUserAgent,
    AllowReferer,
    AllowAccept,
    AllowInternalSsl,
    BlockUserAgents,
    BlockAccessInProxies,
    UserAgents,
    PostWindow,
    PostClientBan,
    PostClientMax,
    PostTotalMax,
    PostTotalBan,
    TargetDestination,
    TargetHost,
    TargetPort,
    ListenHost,
    ListenPort,
    MaxStreams,
    ClientPerMinute,
    ClientPerHour,
    ClientPerDay,
    TotalPerMinute,
    TotalPerHour,
    TotalPerDay,
    ProfileInteractive,
    IdleTimeout,
    IdleClose,
    IdleNewDest,
    IdleReduce,
    CloseTime,
    ReduceTime,
    ReduceCount,
    ProxyUsername,
    ProxyPassword,
    ProxyAuth,
    AccessOption,
    FilterPath,
    AccessList,
    WhiteList,
    BlackList,
    LocalUdpHost,
    LocalUdpPort,
    RemoteUdpHost,
    TargetI2pPort,
    SubscribeInterval,
    SubscriptionExpiry,
    MaxSubscribers,
    PayloadLimit,
    UniqueLocal,
    Multihoming,
    ReplyBundling,
    UseSsl,
    AddressHelper,
    JumpList,
    SpoofedHost,
    BlockReferers,
}

#[derive(Clone, Copy)]
struct OptionDesc {
    name: &'static str,
    gate: KindGate,
    rejection: Rejection,
    parse: Parse,
    slot: Slot,
}

macro_rules! desc {
    ($name:literal, $gate:expr, $rejection:expr, $parse:expr, $slot:expr $(,)?) => {
        OptionDesc {
            name: $name,
            gate: $gate,
            rejection: $rejection,
            parse: $parse,
            slot: $slot,
        }
    };
}

const IDENTITY_OPTIONS: &[OptionDesc] = &[
    desc!(
        "sig_type",
        KindGate::Any,
        Rejection::None,
        Parse::OneOf(
            &["7", "EDDSA_SHA512_ED25519"],
            "SigType supports only EdDSA_SHA512_ED25519 (type 7)",
        ),
        Slot::SigTypeSelected,
    ),
    desc!(
        "enc_type",
        KindGate::Any,
        Rejection::None,
        Parse::OneOf(&["4"], "EncType supports only LeaseSet2 X25519 (type 4)"),
        Slot::EncTypeSelected,
    ),
    desc!(
        "shared",
        KindGate::Allow(CLIENT_LOCAL),
        Rejection::Contradictory("Shared applies to client tunnels with a local Destination"),
        Parse::Bool,
        Slot::SharedClient,
    ),
    desc!(
        "persistent_client_key",
        KindGate::Allow(CLIENT_KINDS),
        Rejection::Contradictory("PersistentClientKey applies to client tunnels only"),
        Parse::Bool,
        Slot::PersistentClientKey,
    ),
    desc!(
        "priv_key_file",
        KindGate::Any,
        Rejection::None,
        Parse::KeyReference("PrivKeyFile must be a logical lowercase key reference, not a path"),
        Slot::PrivKeyFile,
    ),
    desc!(
        "new_dest",
        KindGate::Allow(CLIENT_KINDS),
        Rejection::Contradictory("NewDest applies to client tunnels only"),
        Parse::U8AtMost(2, "NewDest must be 0, 1, or 2"),
        Slot::NewDest,
    ),
    desc!(
        "connect_delay",
        KindGate::Allow(GENERIC_CLIENT),
        Rejection::Contradictory("ConnectDelay applies to generic client tunnels only"),
        Parse::Bool,
        Slot::ConnectDelay,
    ),
    desc!(
        "delay_open",
        KindGate::Allow(CLIENT_LOCAL),
        Rejection::Contradictory("DelayOpen applies to client tunnels only"),
        Parse::Bool,
        Slot::DelayOpen,
    ),
    desc!(
        "description",
        KindGate::Any,
        Rejection::None,
        Parse::MaxLen(
            MAX_OPTION_VALUE_LEN,
            "description exceeds the Proposal string ceiling",
        ),
        Slot::Ignored,
    ),
];

const HTTP_FILTER_OPTIONS: &[OptionDesc] = &[
    desc!(
        "allow_user_agent",
        KindGate::Allow(HTTP_CLIENT_FAMILIES),
        Rejection::Contradictory("HTTP request filters apply to HTTP client families only"),
        Parse::HttpBool("HTTP filter must be a boolean"),
        Slot::AllowUserAgent,
    ),
    desc!(
        "allow_referer",
        KindGate::Allow(HTTP_CLIENT_FAMILIES),
        Rejection::Contradictory("HTTP request filters apply to HTTP client families only"),
        Parse::HttpBool("HTTP filter must be a boolean"),
        Slot::AllowReferer,
    ),
    desc!(
        "allow_accept",
        KindGate::Allow(HTTP_CLIENT_FAMILIES),
        Rejection::Contradictory("HTTP request filters apply to HTTP client families only"),
        Parse::HttpBool("HTTP filter must be a boolean"),
        Slot::AllowAccept,
    ),
    desc!(
        "allow_internal_ssl",
        KindGate::Allow(HTTP_CLIENT_FAMILIES),
        Rejection::Contradictory("HTTP request filters apply to HTTP client families only"),
        Parse::HttpBool("HTTP filter must be a boolean"),
        Slot::AllowInternalSsl,
    ),
];

const HTTP_SERVER_OPTIONS: &[OptionDesc] = &[
    desc!(
        "block_user_agents",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("BlockUserAgents applies to HTTP server kinds only"),
        Parse::Bool,
        Slot::BlockUserAgents,
    ),
    desc!(
        "block_access_in_proxies",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("BlockAccessInProxies applies to HTTP server kinds only"),
        Parse::Bool,
        Slot::BlockAccessInProxies,
    ),
    desc!(
        "user_agents",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("UserAgents applies to HTTP server kinds only"),
        Parse::UserAgents("UserAgents exceeds the bounded substring rule format"),
        Slot::UserAgents,
    ),
    desc!(
        "post_limit",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("POST limits apply to HTTP server tunnels only"),
        Parse::Rate,
        Slot::PostWindow,
    ),
    desc!(
        "post_limit_time",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("POST limits apply to HTTP server tunnels only"),
        Parse::Rate,
        Slot::PostClientBan,
    ),
    desc!(
        "per_client_period",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("POST limits apply to HTTP server tunnels only"),
        Parse::Rate,
        Slot::PostClientMax,
    ),
    desc!(
        "total_period",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("POST limits apply to HTTP server tunnels only"),
        Parse::Rate,
        Slot::PostTotalMax,
    ),
    desc!(
        "total_ban_time",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("POST limits apply to HTTP server tunnels only"),
        Parse::Rate,
        Slot::PostTotalBan,
    ),
    desc!(
        "address_helper",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("address_helper applies to HTTP server kinds only"),
        Parse::Bool,
        Slot::AddressHelper,
    ),
    desc!(
        "jump_list",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("jump_list applies to HTTP server kinds only"),
        Parse::Bool,
        Slot::JumpList,
    ),
    desc!(
        "spoofed_host",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("spoofed_host applies to HTTP server kinds only"),
        Parse::SpoofedHost("must be a bounded ASCII DNS hostname"),
        Slot::SpoofedHost,
    ),
    desc!(
        "block_referers",
        KindGate::Allow(HTTP_SERVERS),
        Rejection::Contradictory("block_referers applies to HTTP server kinds only"),
        Parse::Bool,
        Slot::BlockReferers,
    ),
];

const ENDPOINT_OPTIONS: &[OptionDesc] = &[
    desc!(
        "target_destination",
        KindGate::Allow(CLIENT_KINDS),
        Rejection::Contradictory("target_destination applies to client kinds only"),
        Parse::Destination("destination reference malformed"),
        Slot::TargetDestination,
    ),
    desc!(
        "target_host",
        KindGate::Allow(SERVER_TARGETS),
        Rejection::Contradictory("target_host applies to server kinds only"),
        Parse::LoopbackRejectUnix(
            "unix targets are not yet supported",
            "target_host must be an IP literal",
            "target_host must be loopback",
        ),
        Slot::TargetHost,
    ),
    desc!(
        "target_port",
        KindGate::Allow(SERVER_TARGETS),
        Rejection::Contradictory("target_port applies to server kinds only"),
        Parse::U16("target_port must be 0..=65535"),
        Slot::TargetPort,
    ),
    desc!(
        "listen_host",
        KindGate::Deny(LISTEN_EXCLUDED),
        Rejection::Contradictory("listen_host applies to client kinds only"),
        Parse::Loopback(
            "listen_host must be an IP literal",
            "listen_host must be loopback",
        ),
        Slot::ListenHost,
    ),
    desc!(
        "listen_port",
        KindGate::Deny(LISTEN_EXCLUDED),
        Rejection::Contradictory("listen_port applies to client kinds only"),
        Parse::U16("listen_port must be 0..=65535"),
        Slot::ListenPort,
    ),
    desc!(
        "start_on_load",
        KindGate::Any,
        Rejection::None,
        Parse::BoolDiscard,
        Slot::Ignored,
    ),
    desc!(
        "max_streams",
        KindGate::Any,
        Rejection::None,
        Parse::MaxStreams(
            "max_streams must be a positive integer",
            "max_streams must be within 1..=128",
        ),
        Slot::MaxStreams,
    ),
];

const CONNECTION_RATE_OPTIONS: &[OptionDesc] = &[
    desc!(
        "client_per_minute",
        KindGate::Allow(RATE_KINDS),
        Rejection::Contradictory("connection-rate controls require a server or Streamr publisher",),
        Parse::Rate,
        Slot::ClientPerMinute,
    ),
    desc!(
        "client_per_hour",
        KindGate::Allow(RATE_KINDS),
        Rejection::Contradictory("connection-rate controls require a server or Streamr publisher",),
        Parse::Rate,
        Slot::ClientPerHour,
    ),
    desc!(
        "client_per_day",
        KindGate::Allow(RATE_KINDS),
        Rejection::Contradictory("connection-rate controls require a server or Streamr publisher",),
        Parse::Rate,
        Slot::ClientPerDay,
    ),
    desc!(
        "total_in_per_minute",
        KindGate::Allow(RATE_KINDS),
        Rejection::Contradictory("connection-rate controls require a server or Streamr publisher",),
        Parse::Rate,
        Slot::TotalPerMinute,
    ),
    desc!(
        "total_in_per_hour",
        KindGate::Allow(RATE_KINDS),
        Rejection::Contradictory("connection-rate controls require a server or Streamr publisher",),
        Parse::Rate,
        Slot::TotalPerHour,
    ),
    desc!(
        "total_in_per_day",
        KindGate::Allow(RATE_KINDS),
        Rejection::Contradictory("connection-rate controls require a server or Streamr publisher",),
        Parse::Rate,
        Slot::TotalPerDay,
    ),
];

const PROFILE_AND_IDLE_OPTIONS: &[OptionDesc] = &[
    desc!(
        "profile",
        KindGate::Deny(STREAMING_EXCLUDED),
        Rejection::Contradictory("profile applies to streaming kinds only"),
        Parse::Profile("profile must be \"bulk\" or \"interactive\""),
        Slot::ProfileInteractive,
    ),
    desc!(
        "interactive",
        KindGate::Deny(STREAMING_EXCLUDED),
        Rejection::Contradictory("interactive applies to streaming kinds only"),
        Parse::Bool,
        Slot::ProfileInteractive,
    ),
    desc!(
        "idle_timeout",
        KindGate::Any,
        Rejection::None,
        Parse::IdleTimeout(
            "idle_timeout must be an integer in milliseconds",
            "idle_timeout must be within 1000..=86400000 milliseconds",
        ),
        Slot::IdleTimeout,
    ),
    desc!(
        "close_on_idle",
        KindGate::Any,
        Rejection::None,
        Parse::Bool,
        Slot::IdleClose,
    ),
    desc!(
        "new_dest_on_idle",
        KindGate::Any,
        Rejection::None,
        Parse::Bool,
        Slot::IdleNewDest,
    ),
    desc!(
        "reduce_on_idle",
        KindGate::Any,
        Rejection::None,
        Parse::Bool,
        Slot::IdleReduce,
    ),
    desc!(
        "close_time",
        KindGate::Any,
        Rejection::None,
        Parse::Minutes(
            "CloseTime must be an integer number of minutes",
            "CloseTime exceeds the bounded idle deadline",
            "CloseTime must be within 0..=9999 minutes",
        ),
        Slot::CloseTime,
    ),
    desc!(
        "reduce_time",
        KindGate::Any,
        Rejection::None,
        Parse::Minutes(
            "ReduceTime must be an integer number of minutes",
            "ReduceTime exceeds the bounded idle deadline",
            "ReduceTime must be within 0..=9999 minutes",
        ),
        Slot::ReduceTime,
    ),
    desc!(
        "reduce_count",
        KindGate::Any,
        Rejection::None,
        Parse::U8AtMost(9, "ReduceCount must be within 0..=9"),
        Slot::ReduceCount,
    ),
];

const PROXY_AND_ACCESS_OPTIONS: &[OptionDesc] = &[
    desc!(
        "proxy_username",
        KindGate::Allow(PROXY_KINDS),
        Rejection::Contradictory("proxy_username applies to proxy client kinds only"),
        Parse::Text,
        Slot::ProxyUsername,
    ),
    desc!(
        "proxy_password",
        KindGate::Allow(PROXY_KINDS),
        Rejection::Contradictory("proxy_password applies to proxy client kinds only"),
        Parse::Text,
        Slot::ProxyPassword,
    ),
    desc!(
        "proxy_auth",
        KindGate::Allow(PROXY_KINDS),
        Rejection::Contradictory("proxy_auth applies to proxy client kinds only"),
        Parse::Bool,
        Slot::ProxyAuth,
    ),
    desc!(
        "access_option",
        KindGate::Allow(DIAL_AND_ACCESS),
        Rejection::Contradictory("AccessOption applies to server tunnels only"),
        Parse::AccessMode("AccessOption must be allow or deny"),
        Slot::AccessOption,
    ),
    desc!(
        "filter_file_path",
        KindGate::Allow(FILTER_SERVERS),
        Rejection::Contradictory("FilterFilePath applies to server tunnels only"),
        Parse::FilterPath(128, "FilterFilePath must be a bounded relative path"),
        Slot::FilterPath,
    ),
    desc!(
        "access_list",
        KindGate::Allow(DIAL_AND_ACCESS),
        Rejection::Contradictory("access lists apply to server kinds only"),
        Parse::Text,
        Slot::AccessList,
    ),
    desc!(
        "white_list",
        KindGate::Allow(DIAL_AND_ACCESS),
        Rejection::Contradictory("access lists apply to server kinds only"),
        Parse::Text,
        Slot::WhiteList,
    ),
    desc!(
        "black_list",
        KindGate::Allow(DIAL_AND_ACCESS),
        Rejection::Contradictory("access lists apply to server kinds only"),
        Parse::Text,
        Slot::BlackList,
    ),
];

const STREAMR_OPTIONS: &[OptionDesc] = &[
    desc!(
        "local_udp_host",
        KindGate::Allow(STREAMR_KINDS),
        Rejection::Contradictory("local_udp_host applies to Streamr kinds only"),
        Parse::Loopback(
            "local_udp_host must be an IP literal",
            "local_udp_host must be loopback",
        ),
        Slot::LocalUdpHost,
    ),
    desc!(
        "local_udp_port",
        KindGate::Allow(STREAMR_KINDS),
        Rejection::Contradictory("local_udp_port applies to Streamr kinds only"),
        Parse::U16("local_udp_port must be 0..=65535"),
        Slot::LocalUdpPort,
    ),
    desc!(
        "remote_udp_host",
        KindGate::Allow(STREAMR_CLIENT),
        Rejection::Contradictory("remote_udp_host applies to streamr-client only"),
        Parse::Loopback(
            "remote_udp_host must be an IP literal",
            "remote_udp_host must be loopback",
        ),
        Slot::RemoteUdpHost,
    ),
    desc!(
        "target_i2p_port",
        KindGate::Allow(STREAMR_CLIENT),
        Rejection::Contradictory("target_i2p_port applies to streamr-client only"),
        Parse::U16("target_i2p_port must be 0..=65535"),
        Slot::TargetI2pPort,
    ),
    desc!(
        "streamr_subscribe_interval",
        KindGate::Allow(STREAMR_CLIENT),
        Rejection::Contradictory("streamr_subscribe_interval applies to streamr-client only"),
        Parse::U64("streamr_subscribe_interval must be an integer"),
        Slot::SubscribeInterval,
    ),
    desc!(
        "streamr_expiry",
        KindGate::Allow(STREAMR_SERVER),
        Rejection::Contradictory("streamr_expiry applies to streamr-server only"),
        Parse::U64("streamr_expiry must be an integer"),
        Slot::SubscriptionExpiry,
    ),
    desc!(
        "streamr_max_subscribers",
        KindGate::Allow(STREAMR_SERVER),
        Rejection::Contradictory("streamr_max_subscribers applies to streamr-server only"),
        Parse::Usize("streamr_max_subscribers must be an integer"),
        Slot::MaxSubscribers,
    ),
    desc!(
        "streamr_payload_limit",
        KindGate::Allow(STREAMR_KINDS),
        Rejection::Contradictory("streamr_payload_limit applies to Streamr kinds only"),
        Parse::Usize("streamr_payload_limit must be an integer"),
        Slot::PayloadLimit,
    ),
];

const SERVER_DIAL_OPTIONS: &[OptionDesc] = &[
    desc!(
        "unique_local_address",
        KindGate::Allow(DIAL_AND_ACCESS),
        Rejection::Contradictory("unique_local_address applies to server kinds only"),
        Parse::Bool,
        Slot::UniqueLocal,
    ),
    desc!(
        "multihoming",
        KindGate::Allow(DIAL_AND_ACCESS),
        Rejection::Contradictory("multihoming applies to server kinds only"),
        Parse::Bool,
        Slot::Multihoming,
    ),
    desc!(
        "reply_bundling",
        KindGate::Any,
        Rejection::None,
        Parse::Bool,
        Slot::ReplyBundling,
    ),
    desc!(
        "use_ssl",
        KindGate::Allow(DIAL_AND_ACCESS),
        Rejection::Contradictory("use_ssl applies to server kinds only"),
        Parse::Bool,
        Slot::UseSsl,
    ),
];

/// Keys that bind no traffic-spec field.
///
/// LeaseSet security, the outproxy block, and the encrypted-target credential
/// are validated as wholes after the option loop. A row here admits the key
/// so it is not rejected as ownerless.
const ACKNOWLEDGED_OPTIONS: &[OptionDesc] = &[
    desc!(
        "encrypt_lease_set",
        KindGate::LeaseSet,
        Rejection::Unsupported,
        Parse::Acknowledge,
        Slot::Ignored,
    ),
    desc!(
        "leaseset_password",
        KindGate::LeaseSet,
        Rejection::Unsupported,
        Parse::Acknowledge,
        Slot::Ignored,
    ),
    desc!(
        "leaseset_client_auth",
        KindGate::LeaseSet,
        Rejection::Unsupported,
        Parse::Acknowledge,
        Slot::Ignored,
    ),
    desc!(
        "proxy_list",
        KindGate::Any,
        Rejection::None,
        Parse::Acknowledge,
        Slot::Ignored,
    ),
    desc!(
        "use_outproxy_plugin",
        KindGate::Any,
        Rejection::None,
        Parse::Acknowledge,
        Slot::Ignored,
    ),
    desc!(
        "outproxy_auth",
        KindGate::Any,
        Rejection::None,
        Parse::Acknowledge,
        Slot::Ignored,
    ),
    desc!(
        "outproxy_username",
        KindGate::Any,
        Rejection::None,
        Parse::Acknowledge,
        Slot::Ignored,
    ),
    desc!(
        "outproxy_password",
        KindGate::Any,
        Rejection::None,
        Parse::Acknowledge,
        Slot::Ignored,
    ),
    desc!(
        "outproxy_type",
        KindGate::Any,
        Rejection::None,
        Parse::Acknowledge,
        Slot::Ignored,
    ),
    desc!(
        "ssl_proxies",
        KindGate::Any,
        Rejection::None,
        Parse::Acknowledge,
        Slot::Ignored,
    ),
    desc!(
        "leaseset_client_credential",
        KindGate::Any,
        Rejection::None,
        Parse::Acknowledge,
        Slot::Ignored,
    ),
];

fn each_option() -> impl Iterator<Item = &'static OptionDesc> {
    [
        IDENTITY_OPTIONS,
        HTTP_FILTER_OPTIONS,
        HTTP_SERVER_OPTIONS,
        ENDPOINT_OPTIONS,
        CONNECTION_RATE_OPTIONS,
        PROFILE_AND_IDLE_OPTIONS,
        PROXY_AND_ACCESS_OPTIONS,
        STREAMR_OPTIONS,
        SERVER_DIAL_OPTIONS,
        ACKNOWLEDGED_OPTIONS,
    ]
    .into_iter()
    .flatten()
}

#[cfg(test)]
fn control_option_names() -> Vec<&'static str> {
    each_option().map(|desc| desc.name).collect()
}

fn find_option(key: &str) -> Option<&'static OptionDesc> {
    each_option().find(|desc| desc.name == key)
}

enum Parsed {
    Unit,
    Bool(bool),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    Usize(usize),
    Text(String),
    Addr(IpAddr),
    Dest(DestinationRef),
    Key(ServiceKeyReference),
    Rules(Vec<String>),
}

fn mismatched() -> ! {
    unreachable!("control option descriptor paired a slot with a different parse")
}

fn invalid(option: &str, reason: &'static str) -> ControlError {
    ControlError::InvalidOption {
        option: option.to_owned(),
        reason,
    }
}

fn kind_allowed(gate: KindGate, kind: ServiceTunnelKind, key: &str) -> bool {
    match gate {
        KindGate::Any => true,
        KindGate::Allow(kinds) => kinds.contains(&kind),
        KindGate::Deny(kinds) => !kinds.contains(&kind),
        KindGate::LeaseSet => {
            PUBLISHER_KINDS.contains(&kind)
                || (key == "leaseset_password" && CLIENT_LOCAL.contains(&kind))
        }
    }
}

fn gate_error(desc: &OptionDesc, key: &str, name: &str) -> ControlError {
    match desc.rejection {
        Rejection::Contradictory(reason) => ControlError::ContradictoryOptions {
            name: name.to_owned(),
            reason,
        },
        Rejection::Unsupported => ControlError::UnsupportedOption(key.to_owned()),
        Rejection::None => mismatched(),
    }
}

fn parse_loopback(
    key: &str,
    value: &str,
    literal_reason: &'static str,
    loopback_reason: &'static str,
) -> Result<IpAddr, ControlError> {
    let address = value
        .parse::<IpAddr>()
        .map_err(|_| invalid(key, literal_reason))?;
    if !address.is_loopback() {
        return Err(invalid(key, loopback_reason));
    }
    Ok(address)
}

fn parse_option(parse: Parse, key: &str, value: &str) -> Result<Parsed, ControlError> {
    match parse {
        Parse::Bool => Ok(Parsed::Bool(super::parse_bool_option(key, value)?)),
        Parse::BoolDiscard => {
            super::parse_bool_option(key, value)?;
            Ok(Parsed::Unit)
        }
        Parse::HttpBool(reason) => Ok(Parsed::Bool(
            value.parse::<bool>().map_err(|_| invalid(key, reason))?,
        )),
        Parse::OneOf(allowed, reason) => {
            if allowed.contains(&value) {
                Ok(Parsed::Unit)
            } else {
                Err(invalid(key, reason))
            }
        }
        Parse::U8AtMost(max, reason) => {
            let parsed = value.parse::<u8>().map_err(|_| invalid(key, reason))?;
            if parsed > max {
                return Err(invalid(key, reason));
            }
            Ok(Parsed::U8(parsed))
        }
        Parse::U16(reason) => value
            .parse::<u16>()
            .map(Parsed::U16)
            .map_err(|_| invalid(key, reason)),
        Parse::U64(reason) => value
            .parse::<u64>()
            .map(Parsed::U64)
            .map_err(|_| invalid(key, reason)),
        Parse::Usize(reason) => value
            .parse::<usize>()
            .map(Parsed::Usize)
            .map_err(|_| invalid(key, reason)),
        Parse::MaxStreams(parse_reason, range_reason) => {
            let parsed = value
                .parse::<usize>()
                .map_err(|_| invalid(key, parse_reason))?;
            if parsed == 0 || parsed > 128 {
                return Err(invalid(key, range_reason));
            }
            Ok(Parsed::Usize(parsed))
        }
        Parse::IdleTimeout(parse_reason, range_reason) => {
            let timeout = value
                .parse::<u64>()
                .map_err(|_| invalid(key, parse_reason))?;
            if !(MIN_IDLE_TIMEOUT_MS..=MAX_IDLE_TIMEOUT_MS).contains(&timeout) {
                return Err(invalid(key, range_reason));
            }
            Ok(Parsed::U64(timeout))
        }
        Parse::Minutes(parse_reason, overflow_reason, range_reason) => {
            let minutes = value
                .parse::<u64>()
                .map_err(|_| invalid(key, parse_reason))?;
            let timeout = minutes
                .checked_mul(60_000)
                .ok_or_else(|| invalid(key, overflow_reason))?;
            if minutes > 9_999 {
                return Err(invalid(key, range_reason));
            }
            Ok(Parsed::U64(timeout))
        }
        Parse::MaxLen(max, reason) => {
            if value.len() > max {
                Err(invalid(key, reason))
            } else {
                Ok(Parsed::Unit)
            }
        }
        Parse::Loopback(literal_reason, loopback_reason) => {
            parse_loopback(key, value, literal_reason, loopback_reason).map(Parsed::Addr)
        }
        Parse::LoopbackRejectUnix(unix_reason, literal_reason, loopback_reason) => {
            if value.starts_with("unix:") {
                return Err(invalid(key, unix_reason));
            }
            parse_loopback(key, value, literal_reason, loopback_reason).map(Parsed::Addr)
        }
        Parse::Destination(reason) => DestinationRef::parse(value)
            .map(Parsed::Dest)
            .map_err(|_| invalid(key, reason)),
        Parse::KeyReference(reason) => ServiceKeyReference::parse(value)
            .map(Parsed::Key)
            .map_err(|_| invalid(key, reason)),
        Parse::Profile(reason) => match value {
            "interactive" => Ok(Parsed::Bool(true)),
            "bulk" => Ok(Parsed::Unit),
            _ => Err(invalid(key, reason)),
        },
        Parse::UserAgents(reason) => {
            let rules: Vec<String> = value
                .split(',')
                .map(str::trim)
                .filter(|rule| !rule.is_empty())
                .map(str::to_owned)
                .collect();
            if i2pr_service_tunnels::http::valid_user_agent_rules(&rules) {
                Ok(Parsed::Rules(rules))
            } else {
                Err(invalid(key, reason))
            }
        }
        Parse::SpoofedHost(reason) => {
            if i2pr_service_tunnels::http::valid_spoofed_host(value) {
                Ok(Parsed::Text(value.to_owned()))
            } else {
                Err(invalid(key, reason))
            }
        }
        Parse::AccessMode(reason) => {
            if value == "allow" || value == "deny" {
                Ok(Parsed::Text(value.to_owned()))
            } else {
                Err(invalid(key, reason))
            }
        }
        Parse::FilterPath(max, reason) => {
            if value.is_empty() || value.len() > max {
                Err(invalid(key, reason))
            } else {
                Ok(Parsed::Text(value.to_owned()))
            }
        }
        Parse::Rate => Ok(Parsed::U32(super::parse_rate_option(key, value)?)),
        Parse::Text => Ok(Parsed::Text(value.to_owned())),
        Parse::Acknowledge => Ok(Parsed::Unit),
    }
}

fn take_bool(parsed: Parsed) -> bool {
    match parsed {
        Parsed::Bool(value) => value,
        _ => mismatched(),
    }
}

fn take_u8(parsed: Parsed) -> u8 {
    match parsed {
        Parsed::U8(value) => value,
        _ => mismatched(),
    }
}

fn take_u16(parsed: Parsed) -> u16 {
    match parsed {
        Parsed::U16(value) => value,
        _ => mismatched(),
    }
}

fn take_u32(parsed: Parsed) -> u32 {
    match parsed {
        Parsed::U32(value) => value,
        _ => mismatched(),
    }
}

fn take_u64(parsed: Parsed) -> u64 {
    match parsed {
        Parsed::U64(value) => value,
        _ => mismatched(),
    }
}

fn take_usize(parsed: Parsed) -> usize {
    match parsed {
        Parsed::Usize(value) => value,
        _ => mismatched(),
    }
}

fn take_text(parsed: Parsed) -> String {
    match parsed {
        Parsed::Text(value) => value,
        _ => mismatched(),
    }
}

fn take_addr(parsed: Parsed) -> IpAddr {
    match parsed {
        Parsed::Addr(value) => value,
        _ => mismatched(),
    }
}

fn take_dest(parsed: Parsed) -> DestinationRef {
    match parsed {
        Parsed::Dest(value) => value,
        _ => mismatched(),
    }
}

fn take_key(parsed: Parsed) -> ServiceKeyReference {
    match parsed {
        Parsed::Key(value) => value,
        _ => mismatched(),
    }
}

fn take_rules(parsed: Parsed) -> Vec<String> {
    match parsed {
        Parsed::Rules(value) => value,
        _ => mismatched(),
    }
}

fn set_if_true(parsed: Parsed, flag: &mut bool) {
    if take_bool(parsed) {
        *flag = true;
    }
}

fn write_slot(inputs: &mut ControlSpecInputs, slot: Slot, key: &str, parsed: Parsed) {
    match slot {
        Slot::SigTypeSelected => {
            let Parsed::Unit = parsed else { mismatched() };
            inputs.sig_type_selected = true;
        }
        Slot::EncTypeSelected => {
            let Parsed::Unit = parsed else { mismatched() };
            inputs.enc_type_selected = true;
        }
        Slot::SharedClient => inputs.shared_client = take_bool(parsed),
        Slot::PersistentClientKey => {
            let enabled = take_bool(parsed);
            inputs.persistent_client_key = enabled;
            inputs.persistent_client_key_declared = Some(enabled);
        }
        Slot::PrivKeyFile => inputs.priv_key_file = Some(take_key(parsed)),
        Slot::NewDest => inputs.proposal_new_dest = Some(take_u8(parsed)),
        Slot::ConnectDelay => inputs.connect_delay = take_bool(parsed),
        Slot::DelayOpen => inputs.delay_open = take_bool(parsed),
        Slot::Ignored => {
            let Parsed::Unit = parsed else { mismatched() };
        }
        Slot::AllowUserAgent => inputs.allow_user_agent = Some(take_bool(parsed)),
        Slot::AllowReferer => inputs.allow_referer = Some(take_bool(parsed)),
        Slot::AllowAccept => inputs.allow_accept = Some(take_bool(parsed)),
        Slot::AllowInternalSsl => inputs.allow_internal_ssl = Some(take_bool(parsed)),
        Slot::BlockUserAgents => inputs.http_policy.block_user_agents = take_bool(parsed),
        Slot::BlockAccessInProxies => {
            inputs.http_policy.block_access_in_proxies = take_bool(parsed);
        }
        Slot::UserAgents => inputs.http_policy.user_agents = take_rules(parsed),
        Slot::PostWindow => inputs.http_policy.post_limits.window_seconds = take_u32(parsed),
        Slot::PostClientBan => inputs.http_policy.post_limits.client_ban_seconds = take_u32(parsed),
        Slot::PostClientMax => inputs.http_policy.post_limits.client_max = take_u32(parsed),
        Slot::PostTotalMax => inputs.http_policy.post_limits.total_max = take_u32(parsed),
        Slot::PostTotalBan => inputs.http_policy.post_limits.total_ban_seconds = take_u32(parsed),
        Slot::TargetDestination => inputs.destination = Some(take_dest(parsed)),
        Slot::TargetHost => inputs.target_host = Some(take_addr(parsed)),
        Slot::TargetPort => inputs.target_port = Some(take_u16(parsed)),
        Slot::ListenHost => inputs.listen_host = Some(take_addr(parsed)),
        Slot::ListenPort => inputs.listen_port = take_u16(parsed),
        Slot::MaxStreams => inputs.max_connections = take_usize(parsed),
        Slot::ClientPerMinute => inputs.connection_rates.client_per_minute = take_u32(parsed),
        Slot::ClientPerHour => inputs.connection_rates.client_per_hour = take_u32(parsed),
        Slot::ClientPerDay => inputs.connection_rates.client_per_day = take_u32(parsed),
        Slot::TotalPerMinute => inputs.connection_rates.total_per_minute = take_u32(parsed),
        Slot::TotalPerHour => inputs.connection_rates.total_per_hour = take_u32(parsed),
        Slot::TotalPerDay => inputs.connection_rates.total_per_day = take_u32(parsed),
        Slot::ProfileInteractive => match parsed {
            Parsed::Bool(true) => inputs.profile_interactive = true,
            Parsed::Unit | Parsed::Bool(false) => {}
            _ => mismatched(),
        },
        Slot::IdleTimeout => inputs.idle_timeout_ms = Some(take_u64(parsed)),
        Slot::IdleClose => set_if_true(parsed, &mut inputs.idle_close),
        Slot::IdleNewDest => set_if_true(parsed, &mut inputs.idle_new_dest),
        Slot::IdleReduce => set_if_true(parsed, &mut inputs.idle_reduce),
        Slot::CloseTime => inputs.idle_close_timeout_ms = Some(take_u64(parsed)),
        Slot::ReduceTime => inputs.idle_reduce_timeout_ms = Some(take_u64(parsed)),
        Slot::ReduceCount => inputs.idle_reduce_count = Some(take_u8(parsed)),
        Slot::ProxyUsername => inputs.proxy_username = Some(take_text(parsed)),
        Slot::ProxyPassword => inputs.proxy_password = Some(take_text(parsed)),
        Slot::ProxyAuth => inputs.proxy_auth_declared = Some(take_bool(parsed)),
        Slot::AccessOption => inputs.proposal_access_option = Some(take_text(parsed)),
        Slot::FilterPath => inputs.filter_file_path = Some(take_text(parsed)),
        Slot::AccessList => inputs.proposal_access_list = Some(take_text(parsed)),
        Slot::WhiteList => {
            inputs
                .access_allow_sources
                .push((key.to_owned(), take_text(parsed)));
        }
        Slot::BlackList => {
            inputs
                .access_deny_sources
                .push((key.to_owned(), take_text(parsed)));
        }
        Slot::LocalUdpHost => inputs.local_udp_host = Some(take_addr(parsed)),
        Slot::LocalUdpPort => inputs.local_udp_port = Some(take_u16(parsed)),
        Slot::RemoteUdpHost => inputs.remote_udp_host = Some(take_addr(parsed)),
        Slot::TargetI2pPort => inputs.target_i2p_port = take_u16(parsed),
        Slot::SubscribeInterval => inputs.subscribe_interval_ms = Some(take_u64(parsed)),
        Slot::SubscriptionExpiry => inputs.subscription_expiry_ms = Some(take_u64(parsed)),
        Slot::MaxSubscribers => inputs.max_subscribers = Some(take_usize(parsed)),
        Slot::PayloadLimit => inputs.payload_limit_bytes = Some(take_usize(parsed)),
        Slot::UniqueLocal => inputs.unique_local_address = take_bool(parsed),
        Slot::Multihoming => inputs.multihoming = take_bool(parsed),
        Slot::ReplyBundling => inputs.reply_bundling = take_bool(parsed),
        Slot::UseSsl => inputs.use_ssl = take_bool(parsed),
        Slot::AddressHelper => inputs.http_policy.address_helper = take_bool(parsed),
        Slot::JumpList => inputs.http_policy.jump_list = take_bool(parsed),
        Slot::SpoofedHost => inputs.http_policy.spoofed_host = Some(take_text(parsed)),
        Slot::BlockReferers => inputs.http_policy.block_referers = take_bool(parsed),
    }
}

fn apply_listed_option(
    key: &str,
    value: &str,
    kind: ServiceTunnelKind,
    name: &str,
    inputs: &mut ControlSpecInputs,
) -> Result<bool, ControlError> {
    let Some(desc) = find_option(key) else {
        return Ok(false);
    };
    if !kind_allowed(desc.gate, kind, key) {
        return Err(gate_error(desc, key, name));
    }
    let parsed = parse_option(desc.parse, key, value)?;
    write_slot(inputs, desc.slot, key, parsed);
    Ok(true)
}

/// Parses every option on `definition` into [`ControlSpecInputs`].
///
/// Pool-shaping keys are applied first. A key in neither table is rejected
/// with the same ownerless reason as before.
pub(super) fn parse_control_options(
    definition: &ControlDefinition,
    kind: ServiceTunnelKind,
) -> Result<ControlSpecInputs, ControlError> {
    let mut inputs = ControlSpecInputs::default();
    for (key, value) in &definition.options {
        if super::apply_pool_shaping_option(key, value, &mut inputs.pool_shaping)? {
            continue;
        }
        if apply_listed_option(key, value, kind, &definition.name, &mut inputs)? {
            continue;
        }
        return Err(ControlError::UnsupportedOption(
            super::rejected_option_reason(definition.tunnel_type, key),
        ));
    }
    Ok(inputs)
}

#[cfg(test)]
#[path = "i2pcontrol_tunnel_option_table_test.rs"]
mod option_table_tests;
