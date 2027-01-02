//! Strict versioned configuration parsing and side-effect-free normalization.

use std::fs;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use thiserror::Error;

/// Only schema version understood by this bootstrap.
pub const CURRENT_SCHEMA_VERSION: u64 = 1;
/// Default task budget used when `[limits]` is omitted.
pub const DEFAULT_MAX_TASKS: u64 = 4_096;
/// Default buffered-byte budget used when `[limits]` is omitted.
pub const DEFAULT_MAX_BUFFERED_BYTES: u64 = 67_108_864;
const MAX_ALLOWED_TASKS: u64 = 1_000_000;
const MAX_ALLOWED_BUFFERED_BYTES: u64 = 1_u64 << 40;
const MAX_ALLOWED_DURATION_SECS: u64 = 3_600;
const MAX_ALLOWED_PREFIX_IPV4: u8 = 32;
const MAX_ALLOWED_PREFIX_IPV6: u8 = 128;
const MAX_ALLOWED_NETDB_RECORDS: u64 = 65_536;
const MAX_ALLOWED_NETDB_ENCODED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ALLOWED_RESEED_SOURCES: usize = 16;
const MAX_ALLOWED_RESEED_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ALLOWED_BOOTSTRAP_RECORDS: u64 = 65_536;
/// The largest routing table the daemon accepts.
const MAX_ALLOWED_ROUTING_TABLE_ENTRIES: u64 = 16_384;
/// The largest routing-table bucket the daemon accepts.
const MAX_ALLOWED_ROUTING_TABLE_BUCKET_SIZE: u64 = 64;
/// The largest exploration peer budget the daemon accepts.
const MAX_ALLOWED_EXPLORATION_PEERS: u64 = 64;
/// The longest exploration the daemon accepts, in
/// milliseconds.
const MAX_ALLOWED_EXPLORATION_DEADLINE_MS: u64 = 3_600_000;
/// The shortest exploration the daemon accepts, in
/// milliseconds.
const MIN_EXPLORATION_DEADLINE_MS: u64 = 1_000;
/// The longest participation maintenance cadence the daemon
/// accepts, in milliseconds.
///
/// The ceiling is the participation driver's own `MAX_MAINTENANCE_PERIOD`
/// (one hour). A cadence above it is refused by the driver itself, so the
/// configuration refuses it first and names the field.
const MAX_ALLOWED_PARTICIPATION_MAINTENANCE_PERIOD_MS: u64 = 3_600_000;
/// The shortest participation maintenance cadence the daemon
/// accepts, in milliseconds.
///
/// One second keeps the cadence loop from becoming a busy loop. The
/// driver's own store still decides when a maintenance pass is actually
/// due; this bound only refuses a cadence that could spin.
const MIN_PARTICIPATION_MAINTENANCE_PERIOD_MS: u64 = 1_000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    schema_version: u64,
    router: RawRouterConfig,
    #[serde(default)]
    logging: RawLoggingConfig,
    #[serde(default)]
    limits: RawLimitsConfig,
    #[serde(default)]
    network: RawNetworkConfig,
    #[serde(default)]
    transport: RawTransportConfig,
    #[serde(default)]
    netdb: RawNetDbConfig,
    #[serde(default)]
    reseed: RawReseedConfig,
    #[serde(default)]
    console: RawConsoleConfig,
    #[serde(default)]
    app_runtime: RawAppRuntimeConfig,
    #[serde(default)]
    sam: RawSamConfig,
    #[serde(default)]
    ssu2: RawSsu2Config,
    #[serde(default)]
    i2cp: RawI2cpConfig,
    #[serde(default)]
    i2pcontrol: RawI2pControlConfig,
    #[serde(default)]
    service_tunnels: RawServiceTunnelsConfig,
    #[serde(default)]
    addressbook: RawAddressBookConfig,
    #[serde(default)]
    news: RawNewsConfig,
    #[serde(default)]
    floodfill: RawFloodfillConfig,
    #[serde(default)]
    bandwidth: RawBandwidthConfig,
    #[serde(default)]
    transit: RawTransitConfig,
    #[serde(default)]
    exploratory: RawExploratoryConfig,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRouterConfig {
    data_dir: String,
    #[serde(default = "default_profile")]
    profile: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLoggingConfig {
    #[serde(default = "default_filter")]
    filter: String,
    #[serde(default = "default_log_format")]
    format: String,
}

impl Default for RawLoggingConfig {
    fn default() -> Self {
        Self {
            filter: default_filter(),
            format: default_log_format(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLimitsConfig {
    #[serde(default = "default_max_tasks")]
    max_tasks: u64,
    #[serde(default = "default_max_buffered_bytes")]
    max_buffered_bytes: u64,
}

impl Default for RawLimitsConfig {
    fn default() -> Self {
        Self {
            max_tasks: default_max_tasks(),
            max_buffered_bytes: default_max_buffered_bytes(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNetworkConfig {
    #[serde(default = "default_bind_address")]
    bind_address: String,
    #[serde(default = "default_listen_port")]
    listen_port: u16,
    #[serde(default = "default_network_id")]
    network_id: u16,
}

impl Default for RawNetworkConfig {
    fn default() -> Self {
        Self {
            bind_address: default_bind_address(),
            listen_port: default_listen_port(),
            network_id: default_network_id(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTransportConfig {
    #[serde(default)]
    ntcp2: RawNtcp2Config,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNtcp2Config {
    #[serde(default = "default_ntcp2_enabled")]
    enabled: bool,
    #[serde(default = "default_ntcp2_qualification_profile")]
    qualification_profile: String,
    #[serde(default)]
    bind_address: Option<String>,
    #[serde(default)]
    listen_port: Option<u16>,
    /// The operator's public-bind authority.
    ///
    /// Off by default. When set, the controlled-loopback profile may bind
    /// any non-loopback unicast literal, and the key grants **only** the
    /// bind direction: it publishes nothing and advertises nothing.
    #[serde(default = "default_ntcp2_public_bind")]
    public_bind: bool,
    /// The operator's public-dial authority.
    ///
    /// Off by default. When set, the transport's dial admission widens to
    /// globally routable unicast literals. It grants **only** the dial
    /// direction: it binds nothing, publishes nothing and advertises
    /// nothing.
    #[serde(default = "default_ntcp2_public_dial")]
    public_dial: bool,
    /// The operator's publication authority.
    ///
    /// Off by default. It requires `public_bind` — a publication authority
    /// without a bind authority describes an address the router may not
    /// occupy — and it publishes nothing on its own: the runtime still has
    /// to produce an address that matches the socket it actually bound.
    ///
    /// This key is an **assertion**, not evidence. No corroboration
    /// mechanism exists yet, so an address published under it is published
    /// because the operator said the host is reachable, and the record says
    /// so. A wrong assertion costs the router its place in peers' NetDBs.
    ///
    /// On the public path — `public_dial` on either transport, or
    /// `ssu2.external_ipv4` — the bind must be a globally routable unicast
    /// address. A loopback, RFC1918, or other non-routable bind is refused.
    /// The private-LAN profile never reaches that check: its record is not
    /// published.
    #[serde(default = "default_ntcp2_publish_bound_address")]
    publish_bound_address: bool,
    /// Operator opt-in for Proposal 169 NTCP2 hybrid ML-KEM-768 (`pq=4`).
    #[serde(default = "default_ntcp2_pq_hybrid_enabled")]
    pq_hybrid_enabled: bool,
    #[serde(default = "default_ntcp2_connect_timeout_ms")]
    connect_timeout_ms: u64,
    #[serde(default = "default_ntcp2_handshake_timeout_ms")]
    handshake_timeout_ms: u64,
    #[serde(default = "default_ntcp2_read_idle_timeout_ms")]
    read_idle_timeout_ms: u64,
    #[serde(default = "default_ntcp2_write_timeout_ms")]
    write_timeout_ms: u64,
    #[serde(default = "default_ntcp2_queue_wait_timeout_ms")]
    queue_wait_timeout_ms: u64,
    #[serde(default = "default_ntcp2_drain_timeout_ms")]
    drain_timeout_ms: u64,
    #[serde(default = "default_ntcp2_max_active_links")]
    max_active_links: usize,
    #[serde(default = "default_ntcp2_max_replay_entries")]
    max_replay_entries: usize,
    #[serde(default = "default_ntcp2_ipv4_prefix")]
    ipv4_prefix: u8,
    #[serde(default = "default_ntcp2_ipv6_prefix")]
    ipv6_prefix: u8,
}

impl Default for RawNtcp2Config {
    fn default() -> Self {
        Self {
            enabled: default_ntcp2_enabled(),
            qualification_profile: default_ntcp2_qualification_profile(),
            bind_address: None,
            listen_port: None,
            public_bind: default_ntcp2_public_bind(),
            public_dial: default_ntcp2_public_dial(),
            publish_bound_address: default_ntcp2_publish_bound_address(),
            pq_hybrid_enabled: default_ntcp2_pq_hybrid_enabled(),
            connect_timeout_ms: default_ntcp2_connect_timeout_ms(),
            handshake_timeout_ms: default_ntcp2_handshake_timeout_ms(),
            read_idle_timeout_ms: default_ntcp2_read_idle_timeout_ms(),
            write_timeout_ms: default_ntcp2_write_timeout_ms(),
            queue_wait_timeout_ms: default_ntcp2_queue_wait_timeout_ms(),
            drain_timeout_ms: default_ntcp2_drain_timeout_ms(),
            max_active_links: default_ntcp2_max_active_links(),
            max_replay_entries: default_ntcp2_max_replay_entries(),
            ipv4_prefix: default_ntcp2_ipv4_prefix(),
            ipv6_prefix: default_ntcp2_ipv6_prefix(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNetDbConfig {
    #[serde(default = "default_netdb_enabled")]
    enabled: bool,
    #[serde(default = "default_netdb_max_records")]
    max_records: u64,
    #[serde(default = "default_netdb_max_encoded_bytes")]
    max_encoded_bytes: u64,
    #[serde(default = "default_netdb_min_router_infos")]
    min_router_infos: u64,
    #[serde(default = "default_netdb_min_floodfill_advertisers")]
    min_floodfill_advertisers: u64,
    /// Whether the floodfill-indexed routing table is active.
    #[serde(default = "default_netdb_routing_table_enabled")]
    routing_table_enabled: bool,
    /// The maximum number of peers the routing table holds.
    #[serde(default = "default_netdb_routing_table_max_entries")]
    routing_table_max_entries: u64,
    /// The maximum number of peers one routing-table bucket
    /// holds.
    #[serde(default = "default_netdb_routing_table_max_bucket_size")]
    routing_table_max_bucket_size: u64,
    /// Whether the router runs exploratory lookups.
    #[serde(default = "default_netdb_exploration_enabled")]
    exploration_enabled: bool,
    /// The maximum number of peers one exploration may query.
    #[serde(default = "default_netdb_exploration_max_peers")]
    exploration_max_peers: u64,
    /// The maximum lifetime of one exploration, in
    /// milliseconds.
    #[serde(default = "default_netdb_exploration_deadline_ms")]
    exploration_deadline_ms: u64,
    /// The cadence of the NetDB participation maintenance owner,
    /// in milliseconds.
    ///
    /// The cadence is the period at which the daemon wakes the
    /// participation owner. It is bounded on both sides: a zero or
    /// sub-second cadence is refused, and so is one above the driver's
    /// own one-hour ceiling.
    #[serde(default = "default_netdb_participation_maintenance_period_ms")]
    participation_maintenance_period_ms: u64,
    /// Optional service id for one in-process trial destination. Empty disables creation.
    #[serde(default)]
    trial_local_destination: Option<String>,
    /// Optional remote destination for a trial streaming probe. Empty disables the probe.
    #[serde(default)]
    stream_probe_destination: Option<String>,
}

impl Default for RawNetDbConfig {
    fn default() -> Self {
        Self {
            enabled: default_netdb_enabled(),
            max_records: default_netdb_max_records(),
            max_encoded_bytes: default_netdb_max_encoded_bytes(),
            min_router_infos: default_netdb_min_router_infos(),
            min_floodfill_advertisers: default_netdb_min_floodfill_advertisers(),
            routing_table_enabled: default_netdb_routing_table_enabled(),
            routing_table_max_entries: default_netdb_routing_table_max_entries(),
            routing_table_max_bucket_size: default_netdb_routing_table_max_bucket_size(),
            exploration_enabled: default_netdb_exploration_enabled(),
            exploration_max_peers: default_netdb_exploration_max_peers(),
            exploration_deadline_ms: default_netdb_exploration_deadline_ms(),
            participation_maintenance_period_ms: default_netdb_participation_maintenance_period_ms(
            ),
            trial_local_destination: None,
            stream_probe_destination: None,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawReseedConfig {
    #[serde(default = "default_reseed_enabled")]
    enabled: bool,
    #[serde(default = "default_reseed_max_sources")]
    max_sources: usize,
    #[serde(default = "default_reseed_max_su3_bytes")]
    max_su3_bytes: u64,
    #[serde(default)]
    sources: Vec<RawReseedSource>,
}

impl Default for RawReseedConfig {
    fn default() -> Self {
        Self {
            enabled: default_reseed_enabled(),
            max_sources: default_reseed_max_sources(),
            max_su3_bytes: default_reseed_max_su3_bytes(),
            sources: Vec::new(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawReseedSource {
    #[serde(default)]
    url: String,
    #[serde(default)]
    signer_id: String,
    #[serde(default)]
    certificate_path: String,
    #[serde(default)]
    tls_root_path: String,
}

/// Raw I2CP listener configuration.
///
/// M9 (Milestone 9) I2CP listens on the conventional `127.0.0.1:7654`
/// loopback port. The listener is disabled by default; non-loopback
/// addresses are rejected during semantic validation. Independent
/// remote-client exposure, TLS, and credentialed authentication
/// remain deferred.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawI2cpConfig {
    #[serde(default = "default_i2cp_enabled")]
    enabled: bool,
    #[serde(default = "default_i2cp_bind_address")]
    bind_address: String,
    #[serde(default = "default_i2cp_port")]
    port: u16,
    #[serde(default = "default_i2cp_max_clients")]
    max_clients: u16,
    #[serde(default = "default_i2cp_max_sessions_per_connection")]
    max_sessions_per_connection: u16,
    #[serde(default = "default_i2cp_max_sessions_router")]
    max_sessions_router: u16,
    #[serde(default = "default_i2cp_max_buffered_bytes_per_connection")]
    max_buffered_bytes_per_connection: usize,
    #[serde(default = "default_i2cp_max_pending_writes_per_connection")]
    max_pending_writes_per_connection: u32,
    #[serde(default = "default_i2cp_protocol_byte_timeout_ms")]
    protocol_byte_timeout_ms: u64,
    #[serde(default = "default_i2cp_command_timeout_ms")]
    command_timeout_ms: u64,
    #[serde(default = "default_i2cp_shutdown_timeout_ms")]
    shutdown_timeout_ms: u64,
}

impl Default for RawI2cpConfig {
    fn default() -> Self {
        Self {
            enabled: default_i2cp_enabled(),
            bind_address: default_i2cp_bind_address(),
            port: default_i2cp_port(),
            max_clients: default_i2cp_max_clients(),
            max_sessions_per_connection: default_i2cp_max_sessions_per_connection(),
            max_sessions_router: default_i2cp_max_sessions_router(),
            max_buffered_bytes_per_connection: default_i2cp_max_buffered_bytes_per_connection(),
            max_pending_writes_per_connection: default_i2cp_max_pending_writes_per_connection(),
            protocol_byte_timeout_ms: default_i2cp_protocol_byte_timeout_ms(),
            command_timeout_ms: default_i2cp_command_timeout_ms(),
            shutdown_timeout_ms: default_i2cp_shutdown_timeout_ms(),
        }
    }
}

/// Operator password for the I2PControl listener.
///
/// The inner value never appears in `Debug` output, logs, or snapshots:
/// formatting emits a fixed redaction marker. Comparison uses the bounded
/// constant-time helper in `crate::i2pcontrol`.
#[derive(Clone, Default, Deserialize, Eq, PartialEq)]
#[serde(transparent)]
pub struct I2pControlPassword(String);

impl I2pControlPassword {
    /// Borrows the password bytes for bounded constant-time comparison.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Password length in bytes.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no password is configured.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for I2pControlPassword {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("I2pControlPassword([redacted])")
    }
}

/// Raw I2PControl service configuration.
///
/// The listener is disabled by default and loopback-only by default.
/// `password` has no insecure factory default: enabling the service with an
/// empty or missing password fails semantic validation before bind.
/// Explicit TLS material (`certificate` + `private_key`) is optional for
/// loopback binds (managed ephemeral self-signed TLS is used instead) and
/// mandatory for any non-loopback bind. There is no plaintext fallback.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawI2pControlConfig {
    #[serde(default = "default_i2pcontrol_enabled")]
    enabled: bool,
    #[serde(default = "default_i2pcontrol_bind_address")]
    bind_address: String,
    #[serde(default = "default_i2pcontrol_port")]
    port: u16,
    #[serde(default)]
    password: I2pControlPassword,
    #[serde(default)]
    certificate: String,
    #[serde(default)]
    private_key: String,
    #[serde(default = "default_i2pcontrol_max_connections")]
    max_connections: u32,
    #[serde(default = "default_i2pcontrol_max_body_bytes")]
    max_body_bytes: usize,
    #[serde(default = "default_i2pcontrol_request_deadline_ms")]
    request_deadline_ms: u64,
    #[serde(default = "default_i2pcontrol_shutdown_timeout_ms")]
    shutdown_timeout_ms: u64,
}

impl Default for RawI2pControlConfig {
    fn default() -> Self {
        Self {
            enabled: default_i2pcontrol_enabled(),
            bind_address: default_i2pcontrol_bind_address(),
            port: default_i2pcontrol_port(),
            password: I2pControlPassword::default(),
            certificate: String::new(),
            private_key: String::new(),
            max_connections: default_i2pcontrol_max_connections(),
            max_body_bytes: default_i2pcontrol_max_body_bytes(),
            request_deadline_ms: default_i2pcontrol_request_deadline_ms(),
            shutdown_timeout_ms: default_i2pcontrol_shutdown_timeout_ms(),
        }
    }
}

/// Raw router-console block.
///
/// `deny_unknown_fields` keeps a misspelled console key a configuration
/// error instead of a silently ignored setting.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConsoleConfig {
    #[serde(default = "default_console_enabled")]
    enabled: bool,
    #[serde(default = "default_console_bind_address")]
    bind_address: String,
    #[serde(default = "default_console_port")]
    port: u16,
    #[serde(default = "default_console_theme")]
    theme: String,
    #[serde(default = "default_console_max_connections")]
    max_connections: u32,
    #[serde(default = "default_console_auth")]
    auth: bool,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    password_hash: Option<String>,
    #[serde(default = "default_console_session_idle_secs")]
    session_idle_secs: u64,
    #[serde(default = "default_console_session_absolute_secs")]
    session_absolute_secs: u64,
    #[serde(default = "default_console_max_sessions")]
    max_sessions: usize,
    #[serde(default = "default_console_login_max_failures")]
    login_max_failures: u32,
    #[serde(default = "default_console_login_window_secs")]
    login_window_secs: u64,
}

/// A hand-written `Debug` so the credential never reaches a log.
///
/// The derived output would contain the plaintext password, and this struct
/// is nested inside the `Debug` of the whole raw configuration.
impl std::fmt::Debug for RawConsoleConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RawConsoleConfig")
            .field("enabled", &self.enabled)
            .field("bind_address", &self.bind_address)
            .field("port", &self.port)
            .field("theme", &self.theme)
            .field("max_connections", &self.max_connections)
            .field("auth", &self.auth)
            .field("password", &"<redacted>")
            .field("password_hash", &"<redacted>")
            .field("session_idle_secs", &self.session_idle_secs)
            .field("session_absolute_secs", &self.session_absolute_secs)
            .field("max_sessions", &self.max_sessions)
            .field("login_max_failures", &self.login_max_failures)
            .field("login_window_secs", &self.login_window_secs)
            .finish()
    }
}

impl Default for RawConsoleConfig {
    fn default() -> Self {
        Self {
            enabled: default_console_enabled(),
            bind_address: default_console_bind_address(),
            port: default_console_port(),
            theme: default_console_theme(),
            max_connections: default_console_max_connections(),
            auth: default_console_auth(),
            password: None,
            password_hash: None,
            session_idle_secs: default_console_session_idle_secs(),
            session_absolute_secs: default_console_session_absolute_secs(),
            max_sessions: default_console_max_sessions(),
            login_max_failures: default_console_login_max_failures(),
            login_window_secs: default_console_login_window_secs(),
        }
    }
}

/// Raw managed-application runtime block.
///
/// This block carries **only** an activation switch. The manager executable is
/// a distribution-owned sibling of the daemon, so
/// there is deliberately no `command`, `path`, `binary`, or `args` field here:
/// a configurable executable path would let a configuration file choose which
/// process the router hands a trusted capability transport to, which is exactly
/// the authority handoff the inherited transport is supposed to prove.
///
/// `deny_unknown_fields` means a misspelled or out-of-policy key such as
/// `manager_path` is a hard configuration error rather than a silently ignored
/// setting, so an operator who believes they redirected the manager learns
/// that they did not.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppRuntimeConfig {
    #[serde(default = "default_app_runtime_enabled")]
    enabled: bool,
}

impl Default for RawAppRuntimeConfig {
    fn default() -> Self {
        Self {
            enabled: default_app_runtime_enabled(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSamConfig {
    #[serde(default)]
    product_mode: SamProductMode,
    #[serde(default = "default_sam_enabled")]
    enabled: bool,
    #[serde(default = "default_sam_bind_address")]
    bind_address: String,
    #[serde(default = "default_sam_port")]
    port: u16,
    #[serde(default = "default_sam_udp_port")]
    udp_port: u16,
    #[serde(default = "default_sam_max_clients")]
    max_clients: u16,
    #[serde(default = "default_sam_max_sessions")]
    max_sessions: u16,
    #[serde(default = "default_sam_stream_sockets_per_session")]
    max_stream_sockets_per_session: u16,
    #[serde(default = "default_sam_pending_accepts_per_session")]
    max_pending_accepts_per_session: u16,
    #[serde(default = "default_sam_buffered_bytes_per_stream_direction")]
    max_buffered_bytes_per_stream_direction: usize,
    #[serde(default = "default_sam_hello_timeout_ms")]
    hello_timeout_ms: u64,
    #[serde(default = "default_sam_command_timeout_ms")]
    command_timeout_ms: u64,
    #[serde(default = "default_sam_shutdown_timeout_ms")]
    shutdown_timeout_ms: u64,
}

impl Default for RawSamConfig {
    fn default() -> Self {
        Self {
            product_mode: SamProductMode::RouterNetwork,
            enabled: default_sam_enabled(),
            bind_address: default_sam_bind_address(),
            port: default_sam_port(),
            udp_port: default_sam_udp_port(),
            max_clients: default_sam_max_clients(),
            max_sessions: default_sam_max_sessions(),
            max_stream_sockets_per_session: default_sam_stream_sockets_per_session(),
            max_pending_accepts_per_session: default_sam_pending_accepts_per_session(),
            max_buffered_bytes_per_stream_direction:
                default_sam_buffered_bytes_per_stream_direction(),
            hello_timeout_ms: default_sam_hello_timeout_ms(),
            command_timeout_ms: default_sam_command_timeout_ms(),
            shutdown_timeout_ms: default_sam_shutdown_timeout_ms(),
        }
    }
}

/// Raw SSU2 runtime configuration.
///
/// The surface is intentionally narrow: protocol-tuning constants (token
/// quotas, reassembly quotas, resend schedules) stay pinned in
/// `i2pr-transport-ssu2::constants` and are not exposed as knobs.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSsu2Config {
    #[serde(default = "default_ssu2_enabled")]
    enabled: bool,
    #[serde(default = "default_ssu2_bind_ipv4")]
    bind_ipv4: String,
    #[serde(default = "default_ssu2_bind_ipv6")]
    bind_ipv6: String,
    #[serde(default = "default_ssu2_port")]
    port: u16,
    #[serde(default = "default_ssu2_advertise")]
    advertise: bool,
    /// Permit publication of the router's own **bound** SSU2
    /// address. Off by default; see `Ssu2Config::publish_bound_address`.
    #[serde(default = "default_ssu2_publish_bound_address")]
    publish_bound_address: bool,
    #[serde(default = "default_ssu2_introducer_service")]
    introducer_service: bool,
    #[serde(default = "default_ssu2_peer_test")]
    peer_test: bool,
    #[serde(default = "default_ssu2_peer_pool")]
    peer_pool: bool,
    #[serde(default = "default_ssu2_introducer_request")]
    introducer_request: bool,
    #[serde(default = "default_ssu2_relay_requester")]
    relay_requester: bool,
    #[serde(default = "default_ssu2_relay_target")]
    relay_target: bool,
    #[serde(default = "default_ssu2_qualification_profile")]
    qualification_profile: String,
    /// The operator's public-bind authority. Off by default.
    #[serde(default = "default_ssu2_public_bind")]
    public_bind: bool,
    /// The operator's public-dial authority. Off by default.
    #[serde(default = "default_ssu2_public_dial")]
    public_dial: bool,
    /// Optional globally routable IPv4 peers see on a non-routable bind.
    #[serde(default)]
    external_ipv4: Option<String>,
    /// Optional destination for the sanitized local receipt
    /// export. Absent by default: no export, no file, no observer
    /// readout. Honoured only under an explicit qualification profile.
    #[serde(default)]
    qualification_receipt_path: Option<String>,
    #[serde(default = "default_ssu2_max_pending_handshakes")]
    max_pending_handshakes: usize,
    #[serde(default = "default_ssu2_max_active_sessions")]
    max_active_sessions: usize,
    #[serde(default = "default_ssu2_max_pending_per_ip")]
    max_pending_per_ip: usize,
    #[serde(default = "default_ssu2_max_pending_per_subnet")]
    max_pending_per_subnet: usize,
    #[serde(default = "default_ssu2_max_datagram_queue_items")]
    max_datagram_queue_items: usize,
    #[serde(default = "default_ssu2_max_datagram_queue_bytes")]
    max_datagram_queue_bytes: u64,
    #[serde(default = "default_ssu2_max_inbound_i2np_queue")]
    max_inbound_i2np_queue: usize,
    #[serde(default = "default_ssu2_handshake_timeout_ms")]
    handshake_timeout_ms: u64,
    #[serde(default = "default_ssu2_idle_timeout_ms")]
    idle_timeout_ms: u64,
    #[serde(default = "default_ssu2_scheduler_poll_max_ms")]
    scheduler_poll_max_ms: u64,
    #[serde(default = "default_ssu2_pq_hybrid_enabled")]
    pq_hybrid_enabled: bool,
    #[serde(default)]
    qualification_mtu: Option<u16>,
}

impl Default for RawSsu2Config {
    fn default() -> Self {
        Self {
            enabled: default_ssu2_enabled(),
            bind_ipv4: default_ssu2_bind_ipv4(),
            bind_ipv6: default_ssu2_bind_ipv6(),
            port: default_ssu2_port(),
            advertise: default_ssu2_advertise(),
            publish_bound_address: default_ssu2_publish_bound_address(),
            introducer_service: default_ssu2_introducer_service(),
            peer_test: default_ssu2_peer_test(),
            peer_pool: default_ssu2_peer_pool(),
            introducer_request: default_ssu2_introducer_request(),
            relay_requester: default_ssu2_relay_requester(),
            relay_target: default_ssu2_relay_target(),
            qualification_profile: default_ssu2_qualification_profile(),
            public_bind: default_ssu2_public_bind(),
            public_dial: default_ssu2_public_dial(),
            external_ipv4: None,
            qualification_receipt_path: None,
            max_pending_handshakes: default_ssu2_max_pending_handshakes(),
            max_active_sessions: default_ssu2_max_active_sessions(),
            max_pending_per_ip: default_ssu2_max_pending_per_ip(),
            max_pending_per_subnet: default_ssu2_max_pending_per_subnet(),
            max_datagram_queue_items: default_ssu2_max_datagram_queue_items(),
            max_datagram_queue_bytes: default_ssu2_max_datagram_queue_bytes(),
            max_inbound_i2np_queue: default_ssu2_max_inbound_i2np_queue(),
            handshake_timeout_ms: default_ssu2_handshake_timeout_ms(),
            idle_timeout_ms: default_ssu2_idle_timeout_ms(),
            scheduler_poll_max_ms: default_ssu2_scheduler_poll_max_ms(),
            pq_hybrid_enabled: default_ssu2_pq_hybrid_enabled(),
            qualification_mtu: None,
        }
    }
}

/// Raw service-tunnel configuration.
///
/// Disabled by default and loopback-only. Configuration parsing
/// validates enabled specifications; daemon graph construction
/// rejects them until the normal-daemon Destination-group provider
/// owns their listeners and router traffic.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawServiceTunnelsConfig {
    #[serde(default = "default_service_tunnels_enabled")]
    enabled: bool,
    #[serde(default = "default_service_tunnels_max_active_connections")]
    max_active_connections: usize,
    #[serde(default = "default_service_tunnels_max_buffered_bytes_per_direction")]
    max_buffered_bytes_per_direction: usize,
    #[serde(default = "default_service_tunnels_connect_timeout_ms")]
    connect_timeout_ms: u64,
    #[serde(default = "default_service_tunnels_read_timeout_ms")]
    read_timeout_ms: u64,
    #[serde(default = "default_service_tunnels_write_timeout_ms")]
    write_timeout_ms: u64,
    #[serde(default = "default_service_tunnels_shutdown_timeout_ms")]
    shutdown_timeout_ms: u64,
    #[serde(default)]
    tunnel: Vec<RawServiceTunnelEntry>,
    #[serde(default)]
    alias: Vec<RawServiceTunnelAlias>,
    /// Explicit local TLS identity/trust policy for
    /// server `use_ssl` dials. Absent means no TLS policy: `use_ssl`
    /// tunnels fail before connecting.
    #[serde(default)]
    tls: Option<RawServiceTlsConfig>,
}

impl Default for RawServiceTunnelsConfig {
    fn default() -> Self {
        Self {
            enabled: default_service_tunnels_enabled(),
            max_active_connections: default_service_tunnels_max_active_connections(),
            max_buffered_bytes_per_direction:
                default_service_tunnels_max_buffered_bytes_per_direction(),
            connect_timeout_ms: default_service_tunnels_connect_timeout_ms(),
            read_timeout_ms: default_service_tunnels_read_timeout_ms(),
            write_timeout_ms: default_service_tunnels_write_timeout_ms(),
            shutdown_timeout_ms: default_service_tunnels_shutdown_timeout_ms(),
            tunnel: Vec::new(),
            alias: Vec::new(),
            tls: None,
        }
    }
}

/// Raw `[service_tunnels.tls]` explicit TLS identity/trust policy.
/// The identity pair is optional (used as the client
/// certificate only when the loopback target requests client
/// authentication); verification needs pinned end-entity
/// certificates, explicit trust roots, or both — never ambient
/// system roots, and there is no unauthenticated opt-in.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawServiceTlsConfig {
    /// PEM certificate for the endpoint identity (requires
    /// `private_key_path`).
    #[serde(default)]
    certificate_path: Option<std::path::PathBuf>,
    /// PEM private key for the endpoint identity (requires
    /// `certificate_path`).
    #[serde(default)]
    private_key_path: Option<std::path::PathBuf>,
    /// PEM bundle of pinned end-entity certificates, used as
    /// trust anchors.
    #[serde(default)]
    pinned_certificates_path: Option<std::path::PathBuf>,
    /// PEM bundle of explicit trust roots.
    #[serde(default)]
    trust_roots_path: Option<std::path::PathBuf>,
}

/// One raw `[[service_tunnels.tunnel]]` entry.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawServiceTunnelEntry {
    id: String,
    kind: String,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    listener: Option<String>,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    targets: Vec<String>,
    #[serde(default)]
    destination: Option<String>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    inbound_port: Option<u16>,
    #[serde(default)]
    max_connections: Option<usize>,
    #[serde(default)]
    max_buffered_bytes_per_direction: Option<usize>,
    /// Loopback UDP media endpoint for `streamr-server`
    /// (media source) and `streamr-client` (media target)
    /// (`ip:port`, explicit; no silent default for where media
    /// enters or exits).
    #[serde(default)]
    local_udp: Option<String>,
}

/// One raw `[[service_tunnels.alias]]` static alias mapping.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawServiceTunnelAlias {
    name: String,
    target: String,
}

/// Raw `[addressbook]` configuration.
///
/// Disabled by default. While disabled the subsystem never touches the
/// filesystem; `state_dir` only resolves to a path.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAddressBookConfig {
    #[serde(default = "default_addressbook_enabled")]
    enabled: bool,
    #[serde(default)]
    state_dir: Option<String>,
    /// Subscription URLs. Empty leaves the stored set untouched.
    #[serde(default)]
    subscriptions: Vec<String>,
    /// Hosts-file seed applied to the router book for those subscriptions.
    #[serde(default)]
    seed_file: Option<String>,
    /// Loopback HTTP proxy the subscription fetch may use.
    #[serde(default)]
    proxy_host: Option<String>,
    /// Loopback HTTP proxy port. Required when `proxy_host` is set.
    #[serde(default)]
    proxy_port: Option<u16>,
    /// Per-request fetch bound in seconds.
    #[serde(default)]
    lookup_timeout_secs: Option<u64>,
}

impl Default for RawAddressBookConfig {
    fn default() -> Self {
        Self {
            enabled: default_addressbook_enabled(),
            state_dir: None,
            subscriptions: Vec::new(),
            seed_file: None,
            proxy_host: None,
            proxy_port: None,
            lookup_timeout_secs: None,
        }
    }
}

/// Raw signed-router-news source configuration. It is disabled unless the
/// operator supplies a source, a pinned signer certificate, and proxy.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNewsConfig {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    source_url: String,
    #[serde(default)]
    signer_id: String,
    #[serde(default)]
    certificate_path: String,
    #[serde(default = "default_news_proxy_host")]
    proxy_host: String,
    #[serde(default = "default_news_proxy_port")]
    proxy_port: u16,
    #[serde(default = "default_news_max_su3_bytes")]
    max_su3_bytes: u64,
    #[serde(default = "default_news_refresh_interval_secs")]
    refresh_interval_secs: u64,
}

impl Default for RawNewsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            source_url: String::new(),
            signer_id: String::new(),
            certificate_path: String::new(),
            proxy_host: default_news_proxy_host(),
            proxy_port: default_news_proxy_port(),
            max_su3_bytes: default_news_max_su3_bytes(),
            refresh_interval_secs: default_news_refresh_interval_secs(),
        }
    }
}

/// Raw normal floodfill opt-in.
///
/// The surface is a single intent boolean. It never carries advertisement
/// authority: `enabled = true` only asks the daemon to evaluate normal-path
/// eligibility, and `caps=f` is published only when every eligibility signal
/// holds. Default is false; the subsystem stays off unless the operator
/// explicitly opts in.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFloodfillConfig {
    #[serde(default = "default_floodfill_enabled")]
    enabled: bool,
    #[serde(default = "default_floodfill_qualification_profile")]
    qualification_profile: String,
    /// One-shot controlled-loopback DatabaseStore/DeliveryStatus probe.
    #[serde(default)]
    send_reply_token_probe: bool,
    /// One-shot controlled-loopback NTCP2-initiated DatabaseLookup probe.
    #[serde(default)]
    send_initiator_lookup_probe: bool,
    /// The closed set of authorized lab peers this router exchanges
    /// RouterInfo stores with, as lower-case hex router hashes.
    ///
    /// One list, both directions: a listed peer is a publication target this
    /// router may ask even though that peer advertises no floodfill
    /// capability, **and** an ingress peer whose RouterInfo store this router
    /// accepts although its own role is `Disabled`. Two lists could disagree,
    /// and a half-configured exchange is a silent one-way publication.
    #[serde(default)]
    lab_peers: Vec<String>,
}

/// Explicit process-wide transport byte-rate policy.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBandwidthConfig {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    inbound_bytes_per_second: u64,
    #[serde(default)]
    outbound_bytes_per_second: u64,
    #[serde(default)]
    share_percent: u8,
    #[serde(default = "default_bandwidth_control_reserve_percent")]
    control_reserve_percent: u8,
    #[serde(default = "default_bandwidth_burst_bytes")]
    burst_bytes: u64,
    #[serde(default = "default_bandwidth_pending_requests")]
    max_pending_requests: usize,
    #[serde(default = "default_bandwidth_pending_per_peer")]
    max_pending_per_peer: usize,
}

impl Default for RawBandwidthConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            inbound_bytes_per_second: 0,
            outbound_bytes_per_second: 0,
            share_percent: 0,
            control_reserve_percent: default_bandwidth_control_reserve_percent(),
            burst_bytes: default_bandwidth_burst_bytes(),
            max_pending_requests: default_bandwidth_pending_requests(),
            max_pending_per_peer: default_bandwidth_pending_per_peer(),
        }
    }
}

impl Default for RawFloodfillConfig {
    fn default() -> Self {
        Self {
            enabled: default_floodfill_enabled(),
            qualification_profile: default_floodfill_qualification_profile(),
            send_reply_token_probe: false,
            send_initiator_lookup_probe: false,
            lab_peers: Vec::new(),
        }
    }
}

/// The operator-controlled transit participation posture.
///
/// The section is a **posture**, not an advertisement: it never publishes the
/// transit role, never lowers a protocol floor, and never reaches the
/// network on its own. `participation` is the single switch and it is
/// **off by default**; a router that has never set it does not relay another
/// router's tunnel traffic.
///
/// The three limits are bounded by named constants
/// ([`MAX_TRANSIT_SHARE_LIMIT_PERCENT`], [`MAX_TRANSIT_PARTICIPATING_TUNNELS`],
/// [`MAX_TRANSIT_PEER_PARTICIPATION_CAP`]) and validated before any
/// listener or owner is constructed.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTransitConfig {
    #[serde(default)]
    participation: bool,
    #[serde(default = "default_transit_share_limit")]
    share_limit: u8,
    #[serde(default = "default_transit_participating_tunnels")]
    participating_tunnels: usize,
    #[serde(default = "default_transit_peer_participation_cap")]
    peer_participation_cap: usize,
}

impl Default for RawTransitConfig {
    fn default() -> Self {
        Self {
            participation: false,
            share_limit: default_transit_share_limit(),
            participating_tunnels: default_transit_participating_tunnels(),
            peer_participation_cap: default_transit_peer_participation_cap(),
        }
    }
}

/// The operator-controlled exploratory build posture.
///
/// The posture is a **posture**, not an advertisement: it never publishes the
/// exploratory role, never lowers a protocol floor, and never reaches the
/// network on its own. `builds` is the single switch and it is **off by
/// default**; a router that has never set it builds no exploratory tunnel.
///
/// The posture is off by default for a concrete reason, not out of caution.
/// The daemon's transport can only dial a peer it may legally reach — the
/// SSU2 dial target is loopback-only and the private-LAN variant accepts
/// only RFC1918 IPv4 — so a public deployment's peer population is not
/// dialable at all. Enabling the posture is an explicit operator decision
/// that this router should build exploratory tunnels inside the mesh it can
/// actually reach.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExploratoryConfig {
    #[serde(default)]
    builds: bool,
}

fn default_transit_share_limit() -> u8 {
    DEFAULT_TRANSIT_SHARE_LIMIT
}

fn default_transit_participating_tunnels() -> usize {
    DEFAULT_TRANSIT_PARTICIPATING_TUNNELS
}

fn default_transit_peer_participation_cap() -> usize {
    DEFAULT_TRANSIT_PEER_PARTICIPATION_CAP
}

fn default_profile() -> String {
    String::from("balanced")
}

/// Smallest burst that fits one maximum NTCP2 data frame above the default
/// control reserve: `ceil(65_537 * 100 / (100 - 10)) = 72_819`. The 64 KiB
/// default could never construct a bandwidth-enabled
/// NTCP2 owner, so no working configuration changes shape. Raising
/// `control_reserve_percent` can push the required minimum above this
/// default; that path stays fail-closed at NTCP2 construction time.
const fn default_bandwidth_burst_bytes() -> u64 {
    72_819
}

const fn default_bandwidth_control_reserve_percent() -> u8 {
    10
}

const fn default_bandwidth_pending_requests() -> usize {
    1024
}

const fn default_bandwidth_pending_per_peer() -> usize {
    1
}

fn default_filter() -> String {
    String::from("info")
}

fn default_log_format() -> String {
    String::from("text")
}

const fn default_max_tasks() -> u64 {
    DEFAULT_MAX_TASKS
}

const fn default_max_buffered_bytes() -> u64 {
    DEFAULT_MAX_BUFFERED_BYTES
}

fn default_bind_address() -> String {
    String::from("0.0.0.0")
}

const fn default_listen_port() -> u16 {
    9150
}

const fn default_network_id() -> u16 {
    2
}

const fn default_ntcp2_enabled() -> bool {
    false
}

fn default_ntcp2_qualification_profile() -> String {
    String::from("disabled")
}

fn default_ntcp2_bind_address() -> String {
    String::from("127.0.0.1")
}

const fn default_ntcp2_listen_port() -> u16 {
    0
}

/// The public-bind authority is an explicit operator statement
/// that the host may occupy a non-loopback address, so it is off by
/// default.
const fn default_ntcp2_public_bind() -> bool {
    false
}

/// The public-dial authority is an explicit operator statement
/// that the transport may reach a globally routable peer, so it is off by
/// default.
const fn default_ntcp2_public_dial() -> bool {
    false
}

/// The publication authority is a **third** operator statement,
/// separate from the bind and dial authorities. It says the host is
/// reachable at the bound NTCP2 address, so it is off by default and is
/// refused unless the bind authority is already present.
const fn default_ntcp2_pq_hybrid_enabled() -> bool {
    false
}

const fn default_ssu2_pq_hybrid_enabled() -> bool {
    false
}

const fn default_ntcp2_publish_bound_address() -> bool {
    false
}

const fn default_ntcp2_connect_timeout_ms() -> u64 {
    5_000
}

const fn default_ntcp2_handshake_timeout_ms() -> u64 {
    30_000
}

const fn default_ntcp2_read_idle_timeout_ms() -> u64 {
    120_000
}

const fn default_ntcp2_write_timeout_ms() -> u64 {
    30_000
}

const fn default_ntcp2_queue_wait_timeout_ms() -> u64 {
    5_000
}

const fn default_ntcp2_drain_timeout_ms() -> u64 {
    5_000
}

const fn default_ntcp2_max_active_links() -> usize {
    128
}

const fn default_ntcp2_max_replay_entries() -> usize {
    256
}

const fn default_ntcp2_ipv4_prefix() -> u8 {
    24
}

const fn default_ntcp2_ipv6_prefix() -> u8 {
    64
}

const fn default_netdb_enabled() -> bool {
    true
}

const fn default_netdb_max_records() -> u64 {
    4_096
}

const fn default_netdb_max_encoded_bytes() -> u64 {
    4 * 1024 * 1024
}

const fn default_netdb_min_router_infos() -> u64 {
    50
}

const fn default_netdb_min_floodfill_advertisers() -> u64 {
    5
}

const fn default_netdb_routing_table_enabled() -> bool {
    false
}

const fn default_netdb_routing_table_max_entries() -> u64 {
    1_024
}

const fn default_netdb_routing_table_max_bucket_size() -> u64 {
    8
}

const fn default_netdb_exploration_enabled() -> bool {
    false
}

const fn default_netdb_exploration_max_peers() -> u64 {
    8
}

const fn default_netdb_exploration_deadline_ms() -> u64 {
    30_000
}

/// The default cadence of the NetDB participation maintenance
/// owner, in milliseconds.
///
/// One minute matches the peer-profile store's own maintenance interval,
/// so one daemon tick is one due maintenance pass.
const fn default_netdb_participation_maintenance_period_ms() -> u64 {
    60_000
}

const fn default_reseed_enabled() -> bool {
    false
}

const fn default_reseed_max_sources() -> usize {
    4
}

const fn default_reseed_max_su3_bytes() -> u64 {
    8 * 1024 * 1024
}

const fn default_news_proxy_port() -> u16 {
    4444
}

const fn default_news_max_su3_bytes() -> u64 {
    8 * 1024 * 1024
}

const fn default_news_refresh_interval_secs() -> u64 {
    6 * 60 * 60
}

fn default_news_proxy_host() -> String {
    String::from("127.0.0.1")
}

const fn default_console_enabled() -> bool {
    false
}

/// The managed-application runtime is off unless an operator turns it on.
///
/// This is the activation switch. The default is `false` for the same reason
/// SAM, I2CP, I2PControl, service tunnels, and the console are off by
/// default: the feature is experimental, unsandboxed (`Secured` is refused on
/// a host with no qualified backend), and must not be reachable
/// without an explicit operator decision.
const fn default_app_runtime_enabled() -> bool {
    false
}

fn default_console_bind_address() -> String {
    "127.0.0.1".to_string()
}

fn default_console_port() -> u16 {
    7070
}

fn default_console_theme() -> String {
    i2pr_console::theme::DEFAULT_THEME_NAME.to_string()
}

fn default_console_max_connections() -> u32 {
    16
}

fn default_console_auth() -> bool {
    false
}

fn default_console_session_idle_secs() -> u64 {
    900
}

fn default_console_session_absolute_secs() -> u64 {
    28_800
}

fn default_console_max_sessions() -> usize {
    32
}

fn default_console_login_max_failures() -> u32 {
    5
}

fn default_console_login_window_secs() -> u64 {
    300
}

fn default_sam_enabled() -> bool {
    false
}

fn default_sam_bind_address() -> String {
    String::from("127.0.0.1")
}

const fn default_sam_port() -> u16 {
    7656
}

const fn default_sam_udp_port() -> u16 {
    7655
}

const fn default_sam_max_clients() -> u16 {
    16
}

const fn default_sam_max_sessions() -> u16 {
    16
}

const fn default_sam_stream_sockets_per_session() -> u16 {
    16
}

const fn default_sam_pending_accepts_per_session() -> u16 {
    16
}

const fn default_sam_buffered_bytes_per_stream_direction() -> usize {
    64 * 1024
}

const fn default_sam_hello_timeout_ms() -> u64 {
    10_000
}

const fn default_sam_command_timeout_ms() -> u64 {
    60_000
}

const fn default_sam_shutdown_timeout_ms() -> u64 {
    5_000
}

// --- CP defaults: disabled, loopback-only. ---

fn default_i2cp_enabled() -> bool {
    false
}

fn default_i2cp_bind_address() -> String {
    String::from("127.0.0.1")
}

const fn default_i2cp_port() -> u16 {
    7654
}

const fn default_i2cp_max_clients() -> u16 {
    16
}

const fn default_i2cp_max_sessions_per_connection() -> u16 {
    1
}

const fn default_i2cp_max_sessions_router() -> u16 {
    16
}

const fn default_i2cp_max_buffered_bytes_per_connection() -> usize {
    64 * 1024
}

const fn default_i2cp_max_pending_writes_per_connection() -> u32 {
    64
}

const fn default_i2cp_protocol_byte_timeout_ms() -> u64 {
    10_000
}

const fn default_i2cp_command_timeout_ms() -> u64 {
    60_000
}

const fn default_i2cp_shutdown_timeout_ms() -> u64 {
    5_000
}

const MAX_I2CP_CLIENTS: u16 = 256;
const MAX_I2CP_SESSIONS_PER_CONNECTION: u16 = 16;
const MAX_I2CP_SESSIONS_ROUTER: u16 = 256;
const MAX_I2CP_BUFFERED_BYTES_PER_CONNECTION: usize = 1024 * 1024;
const MAX_I2CP_PENDING_WRITES_PER_CONNECTION: u32 = 4096;
const MIN_I2CP_PROTOCOL_BYTE_TIMEOUT_MS: u64 = 1_000;
const MAX_I2CP_PROTOCOL_BYTE_TIMEOUT_MS: u64 = 60_000;
const MIN_I2CP_COMMAND_TIMEOUT_MS: u64 = 5_000;
const MAX_I2CP_COMMAND_TIMEOUT_MS: u64 = 3_600_000;
const MIN_I2CP_SHUTDOWN_TIMEOUT_MS: u64 = 1_000;
const MAX_I2CP_SHUTDOWN_TIMEOUT_MS: u64 = 30_000;

// --- PControl defaults: disabled, loopback-only, no password. ---

fn default_i2pcontrol_enabled() -> bool {
    false
}

fn default_i2pcontrol_bind_address() -> String {
    String::from("127.0.0.1")
}

const fn default_i2pcontrol_port() -> u16 {
    7650
}

const fn default_i2pcontrol_max_connections() -> u32 {
    64
}

const fn default_i2pcontrol_max_body_bytes() -> usize {
    1_048_576
}

const fn default_i2pcontrol_request_deadline_ms() -> u64 {
    5_000
}

const fn default_i2pcontrol_shutdown_timeout_ms() -> u64 {
    2_000
}

/// Hard compile-time maxima bounding every `[i2pcontrol]` resource knob.
const MAX_I2PCONTROL_CONNECTIONS: u32 = 256;
const MAX_I2PCONTROL_BODY_BYTES: usize = 1_048_576;
const MIN_I2PCONTROL_REQUEST_DEADLINE_MS: u64 = 1_000;
const MAX_I2PCONTROL_REQUEST_DEADLINE_MS: u64 = 60_000;
const MIN_I2PCONTROL_SHUTDOWN_TIMEOUT_MS: u64 = 500;
const MAX_I2PCONTROL_SHUTDOWN_TIMEOUT_MS: u64 = 30_000;
const MAX_I2PCONTROL_PASSWORD_BYTES: usize = 1_024;

// --- SSU2 defaults: disabled, loopback-only, non-advertised. ---

fn default_ssu2_enabled() -> bool {
    false
}

fn default_ssu2_bind_ipv4() -> String {
    String::from("127.0.0.1")
}

fn default_ssu2_bind_ipv6() -> String {
    String::new()
}

const fn default_ssu2_port() -> u16 {
    0
}

const fn default_ssu2_advertise() -> bool {
    false
}

/// Publishing the bound address is an explicit operator
/// statement that the host is directly reachable at its bind, so it is
/// off by default.
const fn default_ssu2_publish_bound_address() -> bool {
    false
}

/// The public-bind authority is an explicit operator statement
/// that the host may occupy a non-loopback address, so it is off by
/// default.
const fn default_ssu2_public_bind() -> bool {
    false
}

/// The public-dial authority is an explicit operator statement
/// that the transport may reach a globally routable peer, so it is off by
/// default.
const fn default_ssu2_public_dial() -> bool {
    false
}

const fn default_ssu2_introducer_service() -> bool {
    false
}

/// The router's own peer test is an explicit opt-in and it is
/// **off** by default, so a router that has not asked for reachability
/// evidence never generates probe traffic.
const fn default_ssu2_peer_test() -> bool {
    false
}

/// Reaching a peer through its introducer is an explicit
/// opt-in and it is **off** by default, so a router that has not asked
/// for it never sends a relay request.
const fn default_ssu2_relay_requester() -> bool {
    false
}

/// Answering a relay introduction is an explicit opt-in and it
/// is **off** by default, so a router that has not asked to answer one
/// never answers one.
const fn default_ssu2_relay_target() -> bool {
    false
}

/// The outbound peer-session pool is an explicit opt-in
/// and it is **off** by default, so a router that has not asked to
/// hold peer sessions never generates handshake traffic.
const fn default_ssu2_peer_pool() -> bool {
    false
}

/// Asking a peer for a relay tag is an explicit opt-in and it
/// is **off** by default, so a router that has not asked to learn an
/// introducer never sends a relay-tag request.
const fn default_ssu2_introducer_request() -> bool {
    false
}

fn default_ssu2_qualification_profile() -> String {
    String::from("controlled_loopback")
}

const fn default_ssu2_max_pending_handshakes() -> usize {
    64
}

const fn default_ssu2_max_active_sessions() -> usize {
    64
}

const fn default_ssu2_max_pending_per_ip() -> usize {
    4
}

const fn default_ssu2_max_pending_per_subnet() -> usize {
    16
}

const fn default_ssu2_max_datagram_queue_items() -> usize {
    256
}

const fn default_ssu2_max_datagram_queue_bytes() -> u64 {
    1024 * 1024
}

const fn default_ssu2_max_inbound_i2np_queue() -> usize {
    64
}

const fn default_ssu2_handshake_timeout_ms() -> u64 {
    20_000
}

const fn default_ssu2_idle_timeout_ms() -> u64 {
    300_000
}

const fn default_ssu2_scheduler_poll_max_ms() -> u64 {
    200
}

const MAX_SSU2_PENDING_HANDSHAKES: usize = 1024;
const MAX_SSU2_ACTIVE_SESSIONS: usize = 1024;
const MAX_SSU2_PENDING_PER_IP: usize = 64;
const MAX_SSU2_PENDING_PER_SUBNET: usize = 256;
const MAX_SSU2_DATAGRAM_QUEUE_ITEMS: usize = 4096;
const MAX_SSU2_DATAGRAM_QUEUE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SSU2_INBOUND_I2NP_QUEUE: usize = 1024;
const MIN_SSU2_HANDSHAKE_TIMEOUT_MS: u64 = 5_000;
const MAX_SSU2_HANDSHAKE_TIMEOUT_MS: u64 = 60_000;
const MIN_SSU2_SCHEDULER_POLL_MAX_MS: u64 = 10;
const MAX_SSU2_SCHEDULER_POLL_MAX_MS: u64 = 1_000;
const MIN_SSU2_SERVICE_PORT: u16 = 1024;
/// The NTCP2 private-LAN qualification profile carries the same
/// non-privileged service-port floor as the SSU2 surface, so a configured
/// NTCP2 service port is never a privileged port.
const MIN_NTCP2_SERVICE_PORT: u16 = 1024;

// --- Service-tunnel defaults: disabled, loopback-only, no listener. ---

const fn default_service_tunnels_enabled() -> bool {
    false
}

const fn default_addressbook_enabled() -> bool {
    false
}

/// Normal floodfill opt-in default: off. The operator must
/// explicitly set `enabled = true`, and even then the daemon only
/// evaluates eligibility — it never forces the Active role.
const fn default_floodfill_enabled() -> bool {
    false
}

fn default_floodfill_qualification_profile() -> String {
    String::from("normal")
}

const fn default_service_tunnels_max_active_connections() -> usize {
    128
}

const fn default_service_tunnels_max_buffered_bytes_per_direction() -> usize {
    65_536
}

const fn default_service_tunnels_connect_timeout_ms() -> u64 {
    10_000
}

const fn default_service_tunnels_read_timeout_ms() -> u64 {
    60_000
}

const fn default_service_tunnels_write_timeout_ms() -> u64 {
    60_000
}

const fn default_service_tunnels_shutdown_timeout_ms() -> u64 {
    5_000
}

/// Normalized I2CP listener configuration.
///
/// M9 I2CP listens on the conventional `127.0.0.1:7654` loopback port.
/// `enabled = false` keeps the production daemon silent; integration
/// tests opt in by setting the flag explicitly. Non-loopback bind
/// addresses are rejected during semantic validation, the same as the
/// SAM listener. TLS and credentialed authentication are explicitly
/// deferred.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct I2cpConfig {
    /// Whether the I2CP listener is enabled.
    pub enabled: bool,
    /// Loopback bind IP. Non-loopback is rejected.
    pub bind_address: IpAddr,
    /// Bind port. `0` selects an ephemeral port (integration tests).
    pub port: u16,
    /// Maximum concurrent TCP clients accepted by the loopback listener.
    pub max_clients: u16,
    /// Maximum active sessions owned by a single TCP connection.
    pub max_sessions_per_connection: u16,
    /// Maximum active sessions across every I2CP connection.
    pub max_sessions_router: u16,
    /// Aggregate buffered-byte ceiling per connection read buffer.
    pub max_buffered_bytes_per_connection: usize,
    /// Maximum queued outbound frames per connection.
    pub max_pending_writes_per_connection: u32,
    /// Deadline for the opening protocol byte.
    pub protocol_byte_timeout: Duration,
    /// Per-command/idle deadline.
    pub command_timeout: Duration,
    /// Graceful shutdown deadline.
    pub shutdown_timeout: Duration,
}

impl I2cpConfig {
    /// Returns the loopback bind address.
    pub const fn bind_socket(&self) -> SocketAddr {
        SocketAddr::new(self.bind_address, self.port)
    }

    /// Returns the loopback-only integration-test profile with
    /// `Duration::MAX` deadlines that disable timer races under
    /// `tokio::time::test-util`.
    pub const fn loopback_test_profile(
        max_clients: u16,
        max_sessions_router: u16,
        max_buffered_bytes_per_connection: usize,
        max_pending_writes_per_connection: u32,
    ) -> Self {
        Self {
            enabled: true,
            bind_address: IpAddr::V4(std::net::Ipv4Addr::new(127, 0, 0, 1)),
            port: 0,
            max_clients,
            max_sessions_per_connection: 1,
            max_sessions_router,
            max_buffered_bytes_per_connection,
            max_pending_writes_per_connection,
            protocol_byte_timeout: Duration::MAX,
            command_timeout: Duration::MAX,
            shutdown_timeout: Duration::from_secs(5),
        }
    }
}

/// Normalized I2PControl HTTPS/JSON-RPC listener configuration.
///
/// Disabled by default. The loopback default bind is `127.0.0.1:7650`
/// with `::1` supported explicitly. Enabling with an empty or missing
/// password fails validation before bind. Managed ephemeral self-signed
/// TLS covers loopback identities only; any non-loopback bind requires a
/// complete explicit certificate/private-key pair and fails validation
/// before listener bind or managed-certificate side effects. There is no
/// plaintext fallback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct I2pControlConfig {
    /// Whether the I2PControl listener is enabled.
    pub enabled: bool,
    /// Bind IP. Non-loopback requires explicit TLS material.
    pub bind_address: IpAddr,
    /// Bind port. `0` selects an ephemeral port (integration tests).
    pub port: u16,
    /// Operator password for `Authenticate` (redacted in `Debug`; zeroized in use).
    pub password: I2pControlPassword,
    /// Optional explicit certificate PEM path (requires `private_key`).
    pub certificate: Option<PathBuf>,
    /// Optional explicit private-key PEM path (requires `certificate`).
    pub private_key: Option<PathBuf>,
    /// Maximum concurrent accepted TLS connections.
    pub max_connections: u32,
    /// Maximum HTTP request body in bytes (≤ 1 MiB hard cap).
    pub max_body_bytes: usize,
    /// Per-request deadline.
    pub request_deadline: Duration,
    /// Graceful shutdown deadline.
    pub shutdown_timeout: Duration,
}

impl I2pControlConfig {
    /// Returns the configured bind address.
    pub const fn bind_socket(&self) -> SocketAddr {
        SocketAddr::new(self.bind_address, self.port)
    }

    /// Whether the bind address is a loopback identity eligible for
    /// managed self-signed TLS.
    pub fn is_loopback_bind(&self) -> bool {
        self.bind_address.is_loopback()
    }

    /// Whether explicit operator-owned TLS material is configured.
    pub fn has_explicit_tls(&self) -> bool {
        self.certificate.is_some() && self.private_key.is_some()
    }
}

/// Normalized router policy placeholder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouterProfile {
    /// The only profile with defined bootstrap semantics.
    Balanced,
}

/// Normalized logging format placeholder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogFormat {
    /// Human-readable line-oriented logging.
    Text,
}

/// Normalized router configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RouterConfig {
    /// Data directory path, validated but never created by this milestone.
    pub data_dir: PathBuf,
    /// Selected future router policy profile.
    pub profile: RouterProfile,
}

/// Normalized logging configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoggingConfig {
    /// Tracing filter expression retained for future runtime initialization.
    pub filter: String,
    /// Selected output format.
    pub format: LogFormat,
}

/// Normalized initial resource limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LimitsConfig {
    /// Maximum supervised tasks.
    pub max_tasks: u64,
    /// Maximum buffered bytes.
    pub max_buffered_bytes: u64,
}

/// Normalized network configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NetworkConfig {
    /// IP address to bind listeners to.
    pub bind_address: IpAddr,
    /// TCP port for NTCP2 listeners.
    pub listen_port: u16,
    /// I2P network identifier.
    pub network_id: u16,
}

impl NetworkConfig {
    /// Returns the socket address for binding.
    pub fn listen_socket(&self) -> SocketAddr {
        SocketAddr::new(self.bind_address, self.listen_port)
    }
}

/// Explicit socket profile for the daemon-owned NTCP2 transport.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ntcp2QualificationProfile {
    /// NTCP2 is disabled and opens no socket.
    Disabled,
    /// Loopback-only source qualification. This never grants advertisement.
    ControlledLoopback,
    /// Explicit RFC1918 IPv4 bind for a private qualification
    /// lab.
    ///
    /// This is source-side qualification only. It never grants NetDB
    /// publication, a reachability permit, a `caps=f` advertisement, or
    /// any public transport activation, and it requires the SSU2 surface
    /// to be in the matching private-LAN profile.
    PrivateLanQualification,
    /// Outbound-only runtime sharing SSU2's actual canonical record. No
    /// TCP listener or advertised NTCP2 endpoint; public dialing remains opt-in.
    InitiatorOnly,
}

/// Normalized NTCP2 transport configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ntcp2Config {
    /// Whether NTCP2 transport is enabled.
    pub enabled: bool,
    /// Explicit profile: controlled bound, RFC1918 qualification, or initiator-only.
    pub qualification_profile: Ntcp2QualificationProfile,
    /// Local bind address for bound profiles. Initiator-only has no listener;
    /// the compatibility default is never used as an endpoint.
    pub bind_address: IpAddr,
    /// Non-privileged listen port for bound profiles; zero for no listener.
    pub listen_port: u16,
    /// Whether the operator authorized a non-loopback unicast
    /// **bind** under the controlled-loopback profile.
    ///
    /// This is one of four separate authorities. It does not publish the
    /// bound address and it does not advertise any capability.
    pub public_bind: bool,
    /// Whether the operator authorized **dialling** globally
    /// routable unicast literals.
    ///
    /// This is one of four separate authorities. It does not admit a
    /// non-loopback bind and it does not publish or advertise anything.
    pub public_dial: bool,
    /// Whether the operator authorized **publishing** the bound
    /// NTCP2 address in the router's own record.
    ///
    /// This is the fourth authority and it is the only one that puts an
    /// NTCP2 address where another router can read it. It requires
    /// [`Self::public_bind`], because a record must not name an address the
    /// router may not occupy, and it is refused on the private-LAN profile,
    /// which is never published. On the public path — `public_dial` on
    /// either transport, or `ssu2.external_ipv4` — it is also refused when
    /// the bind is not a globally routable unicast address.
    pub publish_bound_address: bool,
    /// Operator opt-in for NTCP2 hybrid ML-KEM-768 handshakes and `pq=4` publication.
    pub pq_hybrid_enabled: bool,
    /// TCP connect timeout.
    pub connect_timeout: Duration,
    /// Total handshake timeout.
    pub handshake_timeout: Duration,
    /// Read-idle timeout.
    pub read_idle_timeout: Duration,
    /// Write timeout.
    pub write_timeout: Duration,
    /// Queue admission timeout.
    pub queue_wait_timeout: Duration,
    /// Graceful duplicate/link drain timeout.
    pub drain_timeout: Duration,
    /// Maximum active links.
    pub max_active_links: usize,
    /// Maximum replay entries.
    pub max_replay_entries: usize,
    /// IPv4 prefix width for subnet accounting.
    pub ipv4_prefix: u8,
    /// IPv6 prefix width for subnet accounting.
    pub ipv6_prefix: u8,
}

impl Ntcp2Config {
    /// Whether this profile actually opens a local TCP listener.
    pub fn listener_endpoint(&self) -> Option<SocketAddr> {
        (self.enabled && self.qualification_profile != Ntcp2QualificationProfile::InitiatorOnly)
            .then(|| SocketAddr::new(self.bind_address, self.listen_port))
    }
}

/// Normalized transport configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransportConfig {
    /// NTCP2 transport settings.
    pub ntcp2: Ntcp2Config,
}

/// Normalized NetDB configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NetDbConfig {
    /// Whether the local NetDB and cache loader are active.
    pub enabled: bool,
    /// Maximum records retained by the in-memory store.
    pub max_records: usize,
    /// Maximum aggregate encoded bytes retained by the in-memory store.
    pub max_encoded_bytes: usize,
    /// Minimum record count required for the cache-sufficient state.
    pub min_router_infos: usize,
    /// Minimum floodfill advertiser count required for the
    /// `ready-for-network-integration` state.
    pub min_floodfill_advertisers: usize,
    /// Whether the floodfill-indexed routing table is active.
    ///
    /// The table is **off by default**. The table and the policy that
    /// draws from it exist, but nothing wires them into the router's
    /// participation paths yet.
    pub routing_table_enabled: bool,
    /// The maximum number of peers the routing table holds.
    pub routing_table_max_entries: usize,
    /// The maximum number of peers one routing-table bucket
    /// holds.
    pub routing_table_max_bucket_size: usize,
    /// Whether the router runs exploratory lookups.
    ///
    /// Exploration is **off by default**, and it cannot be enabled
    /// while the routing table is off: an exploration with nowhere to
    /// put the peers it discovers is refused at parse time.
    pub exploration_enabled: bool,
    /// The maximum number of peers one exploration may query.
    pub exploration_max_peers: usize,
    /// The maximum lifetime of one exploration, in
    /// milliseconds.
    pub exploration_deadline_ms: u64,
    /// The cadence of the NetDB participation maintenance owner,
    /// in milliseconds.
    ///
    /// The cadence is the period at which the daemon wakes the
    /// participation owner. It is bounded on both sides: a zero or
    /// sub-second cadence is refused, and so is one above the driver's
    /// own one-hour ceiling. The key is **additive** — it changes no other
    /// key's meaning.
    pub participation_maintenance_period_ms: u64,
    /// Optional service id for one in-process trial destination. Empty disables creation.
    pub trial_local_destination: Option<String>,
    /// Parsed trial streaming probe target, if configured.
    pub stream_probe_target: Option<crate::stream_probe::StreamProbeTarget>,
}

/// Normalized reseed configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReseedConfig {
    /// Whether reseed may run during bootstrap.
    pub enabled: bool,
    /// Maximum number of configured reseed sources.
    pub max_sources: usize,
    /// Maximum SU3 bundle bytes any single acquisition may consume.
    pub max_su3_bytes: usize,
    /// Configured trust-source list (operator-supplied).
    pub sources: Vec<ReseedSourceConfig>,
}

/// One trust-store entry for a SU3 reseed signer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReseedSourceConfig {
    /// Explicit HTTPS endpoint for the signed reseed bundle.
    pub url: Option<String>,
    /// Human-readable signer identifier carried in the SU3 header.
    pub signer_id: String,
    /// Filesystem path to the matching DER X.509 certificate.
    pub certificate_path: PathBuf,
    /// Optional DER/PEM TLS trust root for a self-signed reseed endpoint.
    pub tls_root_path: Option<PathBuf>,
}

/// Validated, opt-in signed NEWS feed configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NewsConfig {
    pub enabled: bool,
    pub source_url: Option<String>,
    pub signer_id: Option<String>,
    pub certificate_path: Option<PathBuf>,
    pub proxy_host: IpAddr,
    pub proxy_port: u16,
    pub max_su3_bytes: usize,
    pub refresh_interval: Duration,
}

/// Normalized managed-application runtime settings.
///
/// Experimental and disabled by default. Enabling this starts one supervised,
/// restartable `i2pr-appd` child over an anonymous inherited transport. It does
/// **not** enable a listener, does not grant any application capability, and
/// does not make managed-app v1 a supported protocol.
///
/// Enabling it also does not launch anything, and that is structural rather
/// than pending: the shipped manager owns `EmptyCatalog`, so it yields no
/// launch authority, and the protocol has no manager-receivable launch
/// request for the daemon to send. The switch currently buys a supervised,
/// bounded process and its health signal, nothing more. Evidence lanes reach
/// applications only through the fixture manager, which is evidence
/// tooling and unreachable from production.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppRuntimeConfig {
    /// Whether the supervised manager process is started at all.
    pub enabled: bool,
}

/// Normalizes the managed-application runtime block.
///
/// The block has no runtime ceilings to check, because it owns no listener, no
/// port, and no per-connection budget: its only bounded resources are the
/// supervisor's restart policy and the manager's own frame limits. Validation
/// therefore reduces to the activation switch itself.
fn normalize_app_runtime(raw: &RawAppRuntimeConfig) -> AppRuntimeConfig {
    AppRuntimeConfig {
        enabled: raw.enabled,
    }
}

/// Normalized router-console service configuration.
///
/// The console is experimental, loopback-only, and disabled by default.
/// There is no authentication field in this struct by design: the browser
/// security policy is compiled in, and it must not be reachable through
/// configuration alone.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConsoleConfig {
    /// Whether the console listener is started at all.
    pub enabled: bool,
    /// Bind address; always loopback after normalization.
    pub bind_address: IpAddr,
    /// TCP port. `0` requests an OS-assigned ephemeral port, which the
    /// loopback tests rely on.
    pub port: u16,
    /// Bundled theme identifier, validated at configuration time.
    pub theme: String,
    /// Maximum concurrent browser connections.
    pub max_connections: u32,
    /// Whether a console password is required.
    pub auth: bool,
    /// Argon2id verifier for the console password.
    ///
    /// Redacted in `Debug`: a stored hash is an offline attack verifier.
    pub password_hash: Option<ConsolePasswordHash>,
    /// Maximum concurrent console sessions.
    pub max_sessions: usize,
    /// Session idle expiry in seconds.
    pub session_idle_secs: u64,
    /// Session absolute lifetime in seconds.
    pub session_absolute_secs: u64,
    /// Failed logins permitted inside the window.
    pub login_max_failures: u32,
    /// Login throttle window in seconds.
    pub login_window_secs: u64,
}

/// An Argon2id console password verifier.
///
/// Wrapped so it cannot be printed: a stored hash is an offline attack
/// verifier, and a configuration dump is a normal thing to paste into a
/// bug report.
#[derive(Clone, Eq, PartialEq)]
pub struct ConsolePasswordHash(String);

impl ConsolePasswordHash {
    /// Wraps a PHC hash string.
    pub fn new(hash: String) -> Self {
        Self(hash)
    }

    /// Returns the hash text for the verifier owner.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ConsolePasswordHash {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ConsolePasswordHash(<redacted>)")
    }
}

impl ConsoleConfig {
    /// Returns the socket address the listener should bind.
    pub fn bind_socket(&self) -> SocketAddr {
        SocketAddr::new(self.bind_address, self.port)
    }
}

/// Normalized SAM loopback service configuration (Plans 137/368).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SamConfig {
    /// Whether the loopback SAM listener is enabled.
    pub enabled: bool,
    /// Loopback bind IP. Non-loopback values are rejected.
    pub bind_address: IpAddr,
    /// Bind port. `0` selects an ephemeral port (used by integration tests).
    pub port: u16,
    /// SAM datagram bridge UDP port. `0` selects an ephemeral port in tests.
    pub udp_port: u16,
    /// Validated service limits.
    pub limits: SamLimits,
}

impl SamConfig {
    /// Returns the loopback bind address.
    pub const fn bind_socket(&self) -> SocketAddr {
        SocketAddr::new(self.bind_address, self.port)
    }
}

/// Re-export of the service-limits type.
pub use i2pr_api::sam::limits::SamLimits;

/// Explicit bind profile for the daemon-owned SSU2 socket.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ssu2QualificationProfile {
    /// Existing default-off, loopback-only controlled profile.
    ControlledLoopback,
    /// Explicit RFC1918 IPv4 bind for a private qualification lab.
    PrivateLan,
}

/// Normalized SSU2 runtime configuration. The private-LAN profile is
/// source-side qualification only and cannot authorize publication.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ssu2Config {
    /// Whether the SSU2 UDP runtime is enabled under the selected profile.
    pub enabled: bool,
    /// IPv4 bind literal, or `None` when the IPv4 socket is disabled.
    pub bind_ipv4: Option<IpAddr>,
    /// IPv6 bind literal, or `None` when the IPv6 socket is disabled.
    pub bind_ipv6: Option<IpAddr>,
    /// Bind port. `0` selects an ephemeral port (integration tests);
    /// a configured service port must be in the normal range.
    pub port: u16,
    /// Whether this router publishes **its own** SSU2 address.
    ///
    /// The switch is an explicit opt-in and it is **off** by
    /// default. When it is on, the router publishes the direct SSU2 form
    /// only while its own reachability evidence admits it, and it
    /// withdraws the address when the evidence lapses. It is refused
    /// outside the controlled loopback profile.
    pub advertise: bool,
    /// Whether this router may publish its own **bound** SSU2 address
    /// (default false).
    ///
    /// `Advertise` says *whether* the router publishes; this
    /// says *which address* it may publish. Off by default, the router
    /// can publish only a loopback bind, so publication stays inside a
    /// loopback lab. On, the bound socket's own address may be
    /// published.
    ///
    /// **Set this only when the host is directly reachable at its bind**
    /// -- a lab LAN, or a public host with no NAT in front of it. The
    /// reachability the record then carries means "the socket is bound
    /// to this address", not "peers can reach this address". Behind NAT
    /// the two differ, and a router that publishes an unreachable
    /// address is blocked by the peers it wastes; a widely blocked
    /// address makes live-network testing harder rather than easier.
    /// Live testing from behind NAT needs a peer test's verdict, which
    /// the tree does not yet carry into reachability.
    pub publish_bound_address: bool,
    /// Whether this router holds a **bounded pool of outbound peer
    /// sessions** (default false).
    ///
    /// The switch is an explicit opt-in and it is **off** by
    /// default. When it is on, the router keeps a bounded set of
    /// outbound sessions to the peers it already knows, and the
    /// transport's outbound sessions send a keepalive so a held
    /// session does not lapse. It never advertises anything.
    pub peer_pool: bool,
    /// Whether this router runs **its own** peer test (default false).
    ///
    /// The switch is an explicit opt-in and it is **off** by
    /// default. When it is on, the router probes a peer it already holds a
    /// session with and records a **confirmed** exchange as its own
    /// reachability evidence. It generates no traffic when it is off, and it
    /// never runs outside the SSU2 service.
    pub peer_test: bool,
    /// Whether this router asks a peer for a relay tag (default false).
    ///
    /// The switch is an explicit opt-in and it is **off** by
    /// default. When it is on, a **firewalled** router asks one peer that
    /// advertises the introducer capability for a relay tag, over a
    /// session it already holds, and records the answer as an
    /// authenticated introducer. It generates no traffic when it is off,
    /// and it never runs outside the SSU2 service.
    pub introducer_request: bool,
    /// Whether introducer service is offered (default false).
    ///
    /// Makes the role available behind this explicit opt-in.
    /// It never grants advertisement and it never runs by default.
    pub introducer_service: bool,
    /// Whether this router reaches a peer through its introducer
    /// (default false).
    ///
    /// The switch is an explicit opt-in and it is **off** by
    /// default. When it is on, a router that knows a peer publishing an
    /// introducer set asks that peer's introducer to relay toward it,
    /// over a session the router already holds. It generates no traffic
    /// when it is off, and it never runs outside the SSU2 service.
    pub relay_requester: bool,
    /// Whether this router answers a relay introduction when it is the
    /// target (default false).
    ///
    /// The switch is an explicit opt-in and it is **off** by
    /// default. When it is on, a router that is introduced to a requester
    /// verifies the introduction and answers it: the accept goes to the
    /// introducer on the session the introduction arrived on, and the hole
    /// punch goes to the requester out of session. It generates no
    /// traffic when it is off, and it never runs outside the SSU2 service.
    pub relay_target: bool,
    /// Explicit socket profile. `PrivateLan` does not authorize publication.
    pub qualification_profile: Ssu2QualificationProfile,
    /// Whether the operator authorized a non-loopback unicast
    /// **bind** under the controlled-loopback profile.
    ///
    /// One of four separate authorities. It publishes nothing and
    /// advertises nothing. Set it only when the host is directly
    /// reachable at the address: the blacklisting consequence is
    /// documented on `publish_bound_address`.
    pub public_bind: bool,
    /// Whether the operator authorized **dialling** globally
    /// routable unicast literals.
    ///
    /// One of four separate authorities. It admits no bind, publishes
    /// nothing and advertises nothing.
    pub public_dial: bool,
    /// Operator-declared external IPv4 for SessionConfirmed on a
    /// non-routable bind. Absent by default.
    pub external_ipv4: Option<std::net::Ipv4Addr>,
    /// Optional destination for the sanitized local receipt
    /// export. `None` means no export at all.
    pub qualification_receipt_path: Option<PathBuf>,
    /// Maximum pending (unauthenticated) handshakes.
    pub max_pending_handshakes: usize,
    /// Maximum active (authenticated) sessions.
    pub max_active_sessions: usize,
    /// Maximum pending handshakes for one exact IP.
    pub max_pending_per_ip: usize,
    /// Maximum pending handshakes for one subnet prefix.
    pub max_pending_per_subnet: usize,
    /// Maximum staged outbound datagrams awaiting socket write.
    pub max_datagram_queue_items: usize,
    /// Maximum staged outbound datagram bytes awaiting socket write.
    pub max_datagram_queue_bytes: usize,
    /// Maximum inbound authenticated I2NP messages awaiting dispatch.
    pub max_inbound_i2np_queue: usize,
    /// Total handshake timeout.
    pub handshake_timeout: Duration,
    /// Data-phase idle timeout.
    pub idle_timeout: Duration,
    /// Upper bound for one central-scheduler sleep.
    pub scheduler_poll_max: Duration,
    /// Opt-in SSU2 hybrid ML-KEM handshakes (default off).
    pub pq_hybrid_enabled: bool,
    /// Explicit single-family loopback handshake ceiling, never public MTU policy.
    pub qualification_mtu: Option<u16>,
}

impl Ssu2Config {
    pub(crate) fn valid_qualification_mtu(&self) -> bool {
        self.qualification_mtu.is_none_or(|mtu| {
            (1280..=1500).contains(&mtu)
                && self.enabled
                && self.pq_hybrid_enabled
                && self.qualification_profile == Ssu2QualificationProfile::ControlledLoopback
                && self.bind_ipv4.is_some() != self.bind_ipv6.is_some()
                && self
                    .bind_ipv4
                    .is_none_or(|ip| ip.is_ipv4() && ip.is_loopback())
                && self
                    .bind_ipv6
                    .is_none_or(|ip| ip.is_ipv6() && ip.is_loopback())
                && !self.public_bind
                && !self.public_dial
                && !self.advertise
                && !self.publish_bound_address
                && self.external_ipv4.is_none()
                && !self.peer_test
                && !self.introducer_service
                && !self.introducer_request
                && !self.relay_requester
                && !self.relay_target
        })
    }

    /// Returns the truthful status of the introducer (Bob) role.
    ///
    /// The role is *available* but opt-in, so the disabled
    /// path says "available but not enabled" rather than the older
    /// "unavailable in this milestone", which would be false. The
    /// message names no secret and no peer.
    pub const fn introducer_service_status(&self) -> &'static str {
        if self.introducer_service {
            SSU2_INTRODUCER_ENABLED_REASON
        } else {
            SSU2_INTRODUCER_DISABLED_REASON
        }
    }
}

/// The truthful message for a router whose introducer role is switched
/// off. The role exists; it is simply not enabled.
pub const SSU2_INTRODUCER_DISABLED_REASON: &str =
    "the SSU2 introducer service is available but not enabled (ssu2.introducer_service = false)";

/// The truthful message for a router whose introducer role is switched
/// on. The role is opt-in and non-advertised.
pub const SSU2_INTRODUCER_ENABLED_REASON: &str =
    "the SSU2 introducer service is enabled (opt-in, non-advertised)";

/// Immutable normalized configuration snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    /// Filesystem path this snapshot was loaded from, when known.
    /// [`Config::parse`] leaves it `None` (pure text in, no I/O);
    /// [`Config::load`] records the path so long-lived services can
    /// re-read operator intent without re-resolving it. The path is
    /// provenance only: it never affects equality of intent.
    pub source_path: Option<std::path::PathBuf>,
    /// Schema version accepted by the parser.
    pub schema_version: u64,
    /// Router-specific settings.
    pub router: RouterConfig,
    /// Logging settings.
    pub logging: LoggingConfig,
    /// Initial resource limits.
    pub limits: LimitsConfig,
    /// Network settings.
    pub network: NetworkConfig,
    /// Transport settings.
    pub transport: TransportConfig,
    /// NetDB settings.
    pub netdb: NetDbConfig,
    /// Reseed settings.
    pub reseed: ReseedConfig,
    /// Signed NEWS source settings (disabled by default).
    pub news: NewsConfig,
    /// SAM v3.1 service settings.
    pub sam: SamConfig,
    /// Session product selected for normal-daemon SAM CREATE. The default
    /// uses the router-owned network product; synthetic local tunnels require
    /// an explicit local-only qualification setting.
    pub sam_product_mode: SamProductMode,
    /// SSU2 UDP runtime settings.
    pub ssu2: Ssu2Config,
    /// I2CP listener settings.
    pub console: ConsoleConfig,
    /// Managed-application runtime settings (disabled by default,
    /// no listener, distribution-owned manager binary).
    pub app_runtime: AppRuntimeConfig,
    pub i2cp: I2cpConfig,
    /// I2PControl listener settings.
    pub i2pcontrol: I2pControlConfig,
    /// Service-tunnel settings (disabled, loopback-only,
    /// no listener yet).
    pub service_tunnels: ServiceTunnelsConfig,
    /// Address-book settings (disabled by default; no
    /// filesystem effect while disabled).
    pub addressbook: crate::addressbook::AddressBookSubsystemConfig,
    /// Normal floodfill opt-in.
    pub floodfill: FloodfillConfig,
    /// Explicit global transport capacity and bandwidth-class policy.
    pub bandwidth: BandwidthConfig,
    /// Operator-controlled transit participation posture (default
    /// off, never advertised).
    pub transit: TransitConfig,
    /// Operator-controlled exploratory build posture (default off,
    /// never advertised).
    pub exploratory: ExploratoryConfig,
}

/// Product backend used for normal-daemon SAM-created destinations.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum SamProductMode {
    /// Use the shared SSU2/NetDB/destination product; creation fails closed
    /// until that owner has published an attachment.
    #[default]
    RouterNetwork,
    /// Use synthetic same-process delivery for explicit local qualification.
    LocalOnly,
}

/// Normalized normal-path floodfill opt-in.
///
/// This is intent, not authority: `enabled = true` asks the daemon to
/// evaluate normal-path eligibility on every bounded tick. The
/// `i2pr_netdb::FloodfillEligibilitySnapshot` AND-gate still decides, `caps=f`
/// is built only through the permit-gated builder after the role
/// reaches Active, and any eligibility loss withdraws the
/// advertisement. The struct carries no key material, no permit, and
/// no reference to the advertisement builders (see
/// `scripts/check-m12-floodfill-boundaries.sh`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FloodfillConfig {
    /// Whether the operator requests floodfill eligibility evaluation.
    pub enabled: bool,
    /// Scope for evaluating the operator's explicit floodfill intent.
    pub qualification_profile: FloodfillQualificationProfile,
    /// Send one signed local RouterInfo DatabaseStore with a nonzero reply
    /// token to a peer after accepting its first RouterInfo store. This is
    /// available only in the controlled-loopback qualification profile.
    pub send_reply_token_probe: bool,
    /// On a daemon-initiated authenticated NTCP2 link, submit one bounded
    /// DatabaseLookup and correlate its direct stock response. Qualification
    /// only; accepted only by the controlled-loopback floodfill profile.
    pub send_initiator_lookup_probe: bool,
    /// The authorized lab peers, decoded from their hex hashes.
    ///
    /// Bounded by [`MAX_FLOODFILL_LAB_PEERS`], refused outside the
    /// `private_lan_qualification` SSU2 profile, and refused when the
    /// floodfill service is disabled -- a set that names receivers must be
    /// able to be a receiver, or the exchange is one-way by construction.
    pub lab_peers: Vec<[u8; 32]>,
}

/// The most lab peers a single configuration may name.
///
/// The set exists for an authorized private LAN, which the operator inventory
/// bounds at three nodes; four leaves one slot of slack and keeps every
/// per-peer loop bounded by a named constant.
pub const MAX_FLOODFILL_LAB_PEERS: usize = 4;

/// Explicit qualification scope for floodfill activation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FloodfillQualificationProfile {
    /// Ordinary floodfill eligibility, including public-address gates.
    Normal,
    /// Local controlled stock-interop profile; never grants `R` or bandwidth.
    ControlledLoopback,
}

/// Immutable global bandwidth policy. Disabled remains the default for
/// compatibility; no class can be derived while it is disabled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BandwidthConfig {
    /// Whether byte enforcement and class derivation are explicitly enabled.
    pub enabled: bool,
    /// Inbound accepted-processing ceiling in bytes per second.
    pub inbound_bytes_per_second: u64,
    /// Outbound socket-write ceiling in bytes per second.
    pub outbound_bytes_per_second: u64,
    /// Configured shared-capacity fraction in integer percent.
    pub share_percent: u8,
    /// Guaranteed burst fraction reserved for control and recovery traffic.
    pub control_reserve_percent: u8,
    /// Maximum instantaneous byte burst in either direction.
    pub burst_bytes: usize,
    /// Maximum global queued byte reservations.
    pub max_pending_requests: usize,
    /// Maximum queued byte reservations for one peer.
    pub max_pending_per_peer: usize,
}

/// The default percentage of the enforced share the transit posture may use.
pub const DEFAULT_TRANSIT_SHARE_LIMIT: u8 = 25;
/// The default number of tunnels this router participates in.
pub const DEFAULT_TRANSIT_PARTICIPATING_TUNNELS: usize = 4;
/// The default number of tunnels one peer may participate in.
pub const DEFAULT_TRANSIT_PEER_PARTICIPATION_CAP: usize = 2;
/// The largest percentage of the enforced share the transit posture may use.
pub const MAX_TRANSIT_SHARE_LIMIT_PERCENT: u8 = 100;
/// The largest number of tunnels this router may participate in.
pub const MAX_TRANSIT_PARTICIPATING_TUNNELS: usize = 32;
/// The largest number of tunnels one peer may participate in.
pub const MAX_TRANSIT_PEER_PARTICIPATION_CAP: usize = 8;

/// The operator-controlled transit participation posture.
///
/// The posture is **off by default**. Enabling it is an explicit operator
/// decision that says how much of the router's enforced bandwidth share may
/// be spent relaying other routers' tunnel traffic, how many tunnels this
/// router participates in, and how many of those tunnels one peer may hold.
///
/// The posture never advertises the transit role: the published capability
/// string is unchanged by this surface, and the role stays non-advertised
/// until the evidence that justifies an advertisement exists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransitConfig {
    /// Whether the operator opted this router into transit participation.
    pub participation: bool,
    /// The percentage of the enforced bandwidth share the transit posture
    /// may consume. `1..=`[`MAX_TRANSIT_SHARE_LIMIT_PERCENT`].
    pub share_limit: u8,
    /// The maximum number of tunnels this router participates in.
    /// `1..=`[`MAX_TRANSIT_PARTICIPATING_TUNNELS`].
    pub participating_tunnels: usize,
    /// The maximum number of participating tunnels one peer may hold.
    /// `1..=`[`MAX_TRANSIT_PEER_PARTICIPATION_CAP`].
    pub peer_participation_cap: usize,
}

/// The operator-controlled exploratory build posture.
///
/// The posture is **off by default**. Enabling it is an explicit operator
/// decision that says this router should name a peer, build a one-hop
/// exploratory tunnel toward it, and watch the pair for liveness.
///
/// The posture never advertises the exploratory role: the published
/// capability string is unchanged by this surface, and the role stays
/// non-advertised until the evidence that justifies an advertisement exists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExploratoryConfig {
    /// Whether the operator opted this router into exploratory tunnel builds.
    pub builds: bool,
}

/// Normalized service-tunnel configuration.
///
/// The surface is strict, disabled by default, and loopback-only
/// for local listeners. Enabled specifications pass configuration
/// validation but daemon graph construction rejects activation until
/// a normal-daemon Destination-group provider owns them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceTunnelsConfig {
    /// Whether the service-tunnel subsystem is enabled.
    pub enabled: bool,
    /// Central resource ceilings.
    pub limits: i2pr_service_tunnels::ServiceResourceLimits,
    /// Central deadline ceilings.
    pub timeouts: i2pr_service_tunnels::ServiceTimeouts,
    /// Validated service specifications.
    pub tunnels: i2pr_service_tunnels::ServiceTunnelSet,
    /// Validated static alias table.
    pub aliases: i2pr_service_tunnels::StaticAliasTable,
    /// Explicit local TLS identity/trust policy for server
    /// `use_ssl` dials (`None` means no policy and
    /// `use_ssl` tunnels fail before connecting).
    pub tls_policy: Option<crate::service_tunnels_tls::TlsPolicyHandle>,
}

impl Config {
    /// Loads, validates, and normalizes a TOML configuration without mutation.
    pub fn load(path: &Path) -> Result<Self, super::error::DaemonError> {
        let contents = fs::read_to_string(path).map_err(|source| {
            super::error::DaemonError::ConfigUnavailable {
                path: path.to_path_buf(),
                source,
            }
        })?;
        let mut config = Self::parse(&contents).map_err(super::error::DaemonError::from)?;
        // A config carrying a plaintext password must not be
        // readable by anyone but its owner. Checked *after* parsing so a
        // secret-free config is never rejected -- the gate is conditional on
        // there actually being a secret to protect.
        if !config.i2pcontrol.password.is_empty() {
            check_secret_file_permissions(path)?;
        }
        config.source_path = Some(path.to_path_buf());
        Ok(config)
    }

    /// Minimal text-only config used by tests that exercise
    /// semantic-validation paths without needing a real data
    /// directory on disk. The supplied `data_dir` is recorded as-is
    /// (the parser never creates it).
    #[cfg(test)]
    pub fn default_for_test_with_data_dir(data_dir: &str) -> String {
        format!("schema_version = 1\n[router]\ndata_dir = {data_dir:?}\n")
    }

    /// Minimal text-only config used by tests that do not need a
    /// specific data directory.
    #[cfg(test)]
    pub fn default_for_test() -> String {
        Self::default_for_test_with_data_dir("./state")
    }

    /// Parses, validates, and normalizes TOML configuration text.
    pub fn parse(contents: &str) -> Result<Self, ConfigError> {
        let raw: RawConfig = toml::from_str(contents)
            .map_err(|error| ConfigError::Parse(RedactedTomlError::new(error, contents)))?;
        if raw.schema_version != CURRENT_SCHEMA_VERSION {
            return Err(ConfigError::UnsupportedSchemaVersion {
                actual: raw.schema_version,
            });
        }

        let data_dir = normalize_data_dir(&raw.router.data_dir)?;
        let profile = match raw.router.profile.as_str() {
            "balanced" => RouterProfile::Balanced,
            _ => {
                return Err(ConfigError::Semantic {
                    field: "router.profile",
                    reason: "must be \"balanced\" in this milestone",
                });
            }
        };
        if raw.logging.filter.trim().is_empty() {
            return Err(ConfigError::Semantic {
                field: "logging.filter",
                reason: "must not be empty",
            });
        }
        if raw.logging.filter.len() > 128 {
            return Err(ConfigError::Semantic {
                field: "logging.filter",
                reason: "must not exceed 128 bytes",
            });
        }
        let format = match raw.logging.format.as_str() {
            "text" => LogFormat::Text,
            _ => {
                return Err(ConfigError::Semantic {
                    field: "logging.format",
                    reason: "must be \"text\" in this milestone",
                });
            }
        };
        validate_limit("limits.max_tasks", raw.limits.max_tasks, MAX_ALLOWED_TASKS)?;
        validate_limit(
            "limits.max_buffered_bytes",
            raw.limits.max_buffered_bytes,
            MAX_ALLOWED_BUFFERED_BYTES,
        )?;

        let bind_address = raw
            .network
            .bind_address
            .parse()
            .map_err(|_| ConfigError::Semantic {
                field: "network.bind_address",
                reason: "must be a valid IP address",
            })?;
        if raw.network.listen_port == 0 {
            return Err(ConfigError::Semantic {
                field: "network.listen_port",
                reason: "must be greater than zero",
            });
        }
        if raw.network.network_id == 0 {
            return Err(ConfigError::Semantic {
                field: "network.network_id",
                reason: "must be greater than zero",
            });
        }

        let ntcp2 = normalize_ntcp2(&raw.transport.ntcp2, &raw.ssu2, raw.network.network_id)?;
        let netdb = normalize_netdb(&raw.netdb)?;
        let reseed = normalize_reseed(&raw.reseed, &netdb)?;
        let news = normalize_news(&raw.news)?;
        let console = normalize_console(&raw.console, &raw.limits)?;
        let app_runtime = normalize_app_runtime(&raw.app_runtime);
        let sam = normalize_sam(&raw.sam, &raw.limits)?;
        let ssu2 = normalize_ssu2(&raw.ssu2)?;
        let i2cp = normalize_i2cp(&raw.i2cp, &raw.limits)?;
        let i2pcontrol = normalize_i2pcontrol(&raw.i2pcontrol, &raw.limits)?;
        let service_tunnels = normalize_service_tunnels(&raw.service_tunnels, &raw.limits)?;
        let addressbook = normalize_addressbook(&raw.addressbook, &data_dir)?;
        let floodfill = normalize_floodfill(&raw.floodfill, &ssu2, &ntcp2, &netdb)?;
        if ssu2.qualification_mtu.is_some() && (ntcp2.enabled || floodfill.enabled) {
            return Err(ConfigError::Semantic {
                field: "ssu2.qualification_mtu",
                reason: "the isolated SSU2 qualification profile cannot compose NTCP2 or floodfill",
            });
        }
        let bandwidth = normalize_bandwidth(&raw.bandwidth, &ssu2)?;
        let transit = normalize_transit(&raw.transit, &bandwidth)?;
        let exploratory = normalize_exploratory(&raw.exploratory);

        Ok(Self {
            source_path: None,
            schema_version: raw.schema_version,
            router: RouterConfig { data_dir, profile },
            logging: LoggingConfig {
                filter: raw.logging.filter,
                format,
            },
            limits: LimitsConfig {
                max_tasks: raw.limits.max_tasks,
                max_buffered_bytes: raw.limits.max_buffered_bytes,
            },
            network: NetworkConfig {
                bind_address,
                listen_port: raw.network.listen_port,
                network_id: raw.network.network_id,
            },
            transport: TransportConfig { ntcp2 },
            netdb,
            reseed,
            console,
            app_runtime,
            news,
            sam,
            sam_product_mode: raw.sam.product_mode,
            ssu2,
            i2cp,
            i2pcontrol,
            service_tunnels,
            addressbook,
            floodfill,
            bandwidth,
            transit,
            exploratory,
        })
    }
}

/// Normalizes the `[i2pcontrol]` block.
///
/// Fail-closed order: bind shape, TLS-material pairing, non-loopback TLS
/// requirement, password presence when enabled, then resource ceilings.
/// Every rejection happens before any listener bind or managed-certificate
/// side effect.
fn normalize_i2pcontrol(
    raw: &RawI2pControlConfig,
    global: &RawLimitsConfig,
) -> Result<I2pControlConfig, ConfigError> {
    let bind_address: IpAddr = raw
        .bind_address
        .parse()
        .map_err(|_| ConfigError::Semantic {
            field: "i2pcontrol.bind_address",
            reason: "must be a valid IP address",
        })?;
    let certificate = if raw.certificate.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(raw.certificate.trim()))
    };
    let private_key = if raw.private_key.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(raw.private_key.trim()))
    };
    // Half-configured TLS always fails, enabled or not: there is no
    // fallback from bad explicit material to managed TLS.
    if certificate.is_some() != private_key.is_some() {
        return Err(ConfigError::Semantic {
            field: "i2pcontrol.certificate",
            reason: "certificate and private_key must both be set or both be empty",
        });
    }
    // Non-loopback (including wildcard) binds require a complete explicit
    // certificate/private-key pair before anything else happens.
    if !bind_address.is_loopback() && certificate.is_none() {
        return Err(ConfigError::Semantic {
            field: "i2pcontrol.bind_address",
            reason: "non-loopback bind requires explicit certificate and private_key",
        });
    }
    if raw.enabled {
        if raw.password.is_empty() {
            return Err(ConfigError::Semantic {
                field: "i2pcontrol.password",
                reason: "must be non-empty when the I2PControl listener is enabled",
            });
        }
        if raw.password.len() > MAX_I2PCONTROL_PASSWORD_BYTES {
            return Err(ConfigError::Semantic {
                field: "i2pcontrol.password",
                reason: "must not exceed 1024 bytes",
            });
        }
    }
    if raw.max_connections == 0 || raw.max_connections > MAX_I2PCONTROL_CONNECTIONS {
        return Err(ConfigError::Semantic {
            field: "i2pcontrol.max_connections",
            reason: "must be within 1..=256",
        });
    }
    if raw.max_body_bytes == 0 || raw.max_body_bytes > MAX_I2PCONTROL_BODY_BYTES {
        return Err(ConfigError::Semantic {
            field: "i2pcontrol.max_body_bytes",
            reason: "must be within 1..=1048576",
        });
    }
    if raw.request_deadline_ms < MIN_I2PCONTROL_REQUEST_DEADLINE_MS
        || raw.request_deadline_ms > MAX_I2PCONTROL_REQUEST_DEADLINE_MS
    {
        return Err(ConfigError::Semantic {
            field: "i2pcontrol.request_deadline_ms",
            reason: "must be within 1000..=60000",
        });
    }
    if raw.shutdown_timeout_ms < MIN_I2PCONTROL_SHUTDOWN_TIMEOUT_MS
        || raw.shutdown_timeout_ms > MAX_I2PCONTROL_SHUTDOWN_TIMEOUT_MS
    {
        return Err(ConfigError::Semantic {
            field: "i2pcontrol.shutdown_timeout_ms",
            reason: "must be within 500..=30000",
        });
    }
    // The I2PControl connection/body budget must fit the router-wide
    // ceilings so an optional disabled-by-default listener can never
    // overcommit global resources.
    let aggregate_budget = u64::from(raw.max_connections).saturating_mul(raw.max_body_bytes as u64);
    if u64::from(raw.max_connections) > global.max_tasks
        || aggregate_budget > global.max_buffered_bytes
    {
        return Err(ConfigError::Semantic {
            field: "i2pcontrol.aggregate",
            reason: "I2PControl connection and body ceilings exceed router-wide budgets",
        });
    }
    Ok(I2pControlConfig {
        enabled: raw.enabled,
        bind_address,
        port: raw.port,
        password: raw.password.clone(),
        certificate,
        private_key,
        max_connections: raw.max_connections,
        max_body_bytes: raw.max_body_bytes,
        request_deadline: Duration::from_millis(raw.request_deadline_ms),
        shutdown_timeout: Duration::from_millis(raw.shutdown_timeout_ms),
    })
}

fn normalize_i2cp(
    raw: &RawI2cpConfig,
    global: &RawLimitsConfig,
) -> Result<I2cpConfig, ConfigError> {
    let bind_address: IpAddr = raw
        .bind_address
        .parse()
        .map_err(|_| ConfigError::Semantic {
            field: "i2cp.bind_address",
            reason: "must be a valid IP address",
        })?;
    if !bind_address.is_loopback() {
        return Err(ConfigError::Semantic {
            field: "i2cp.bind_address",
            reason: "must be a loopback address while remote I2CP exposure is unsupported",
        });
    }
    if raw.max_clients == 0 {
        return Err(ConfigError::Semantic {
            field: "i2cp.max_clients",
            reason: "must be greater than zero",
        });
    }
    if raw.max_clients > MAX_I2CP_CLIENTS {
        return Err(ConfigError::Semantic {
            field: "i2cp.max_clients",
            reason: "exceeds the bootstrap safety limit",
        });
    }
    if raw.max_sessions_per_connection == 0 {
        return Err(ConfigError::Semantic {
            field: "i2cp.max_sessions_per_connection",
            reason: "must be greater than zero",
        });
    }
    if raw.max_sessions_per_connection > MAX_I2CP_SESSIONS_PER_CONNECTION {
        return Err(ConfigError::Semantic {
            field: "i2cp.max_sessions_per_connection",
            reason: "exceeds the bootstrap safety limit",
        });
    }
    if raw.max_sessions_router == 0 {
        return Err(ConfigError::Semantic {
            field: "i2cp.max_sessions_router",
            reason: "must be greater than zero",
        });
    }
    if raw.max_sessions_router > MAX_I2CP_SESSIONS_ROUTER {
        return Err(ConfigError::Semantic {
            field: "i2cp.max_sessions_router",
            reason: "exceeds the bootstrap safety limit",
        });
    }
    if raw.max_buffered_bytes_per_connection == 0 {
        return Err(ConfigError::Semantic {
            field: "i2cp.max_buffered_bytes_per_connection",
            reason: "must be greater than zero",
        });
    }
    if raw.max_buffered_bytes_per_connection > MAX_I2CP_BUFFERED_BYTES_PER_CONNECTION {
        return Err(ConfigError::Semantic {
            field: "i2cp.max_buffered_bytes_per_connection",
            reason: "exceeds the bootstrap safety limit",
        });
    }
    if raw.max_pending_writes_per_connection == 0 {
        return Err(ConfigError::Semantic {
            field: "i2cp.max_pending_writes_per_connection",
            reason: "must be greater than zero",
        });
    }
    if raw.max_pending_writes_per_connection > MAX_I2CP_PENDING_WRITES_PER_CONNECTION {
        return Err(ConfigError::Semantic {
            field: "i2cp.max_pending_writes_per_connection",
            reason: "exceeds the bootstrap safety limit",
        });
    }
    let protocol_byte_timeout = Duration::from_millis(raw.protocol_byte_timeout_ms);
    let command_timeout = Duration::from_millis(raw.command_timeout_ms);
    let shutdown_timeout = Duration::from_millis(raw.shutdown_timeout_ms);

    if protocol_byte_timeout.is_zero()
        || raw.protocol_byte_timeout_ms < MIN_I2CP_PROTOCOL_BYTE_TIMEOUT_MS
        || raw.protocol_byte_timeout_ms > MAX_I2CP_PROTOCOL_BYTE_TIMEOUT_MS
    {
        return Err(ConfigError::Semantic {
            field: "i2cp.protocol_byte_timeout_ms",
            reason: "must be within 1000..=60000",
        });
    }
    if command_timeout.is_zero()
        || raw.command_timeout_ms < MIN_I2CP_COMMAND_TIMEOUT_MS
        || raw.command_timeout_ms > MAX_I2CP_COMMAND_TIMEOUT_MS
    {
        return Err(ConfigError::Semantic {
            field: "i2cp.command_timeout_ms",
            reason: "must be within 5000..=3600000",
        });
    }
    if shutdown_timeout.is_zero()
        || raw.shutdown_timeout_ms < MIN_I2CP_SHUTDOWN_TIMEOUT_MS
        || raw.shutdown_timeout_ms > MAX_I2CP_SHUTDOWN_TIMEOUT_MS
    {
        return Err(ConfigError::Semantic {
            field: "i2cp.shutdown_timeout_ms",
            reason: "must be within 1000..=30000",
        });
    }

    // The I2CP listener must not silently exceed the
    // router-wide task or buffered-byte ceilings. Tests exercise a
    // 64 KiB per-connection read ceiling while keeping the router-wide
    // budget far below the SAM defaults.
    let per_connection_budget = u64::from(raw.max_clients)
        .saturating_mul(u64::from(raw.max_sessions_per_connection))
        .saturating_mul(raw.max_buffered_bytes_per_connection as u64);
    let aggregate_budget =
        u64::from(raw.max_clients).saturating_mul(raw.max_buffered_bytes_per_connection as u64);
    if u64::from(raw.max_clients) > global.max_tasks
        || aggregate_budget > global.max_buffered_bytes
        || per_connection_budget > global.max_buffered_bytes
    {
        return Err(ConfigError::Semantic {
            field: "i2cp.aggregate",
            reason: "I2CP client and buffered-byte ceilings exceed router-wide budgets",
        });
    }

    Ok(I2cpConfig {
        enabled: raw.enabled,
        bind_address,
        port: raw.port,
        max_clients: raw.max_clients,
        max_sessions_per_connection: raw.max_sessions_per_connection,
        max_sessions_router: raw.max_sessions_router,
        max_buffered_bytes_per_connection: raw.max_buffered_bytes_per_connection,
        max_pending_writes_per_connection: raw.max_pending_writes_per_connection,
        protocol_byte_timeout,
        command_timeout,
        shutdown_timeout,
    })
}

fn normalize_service_tunnels(
    raw: &RawServiceTunnelsConfig,
    global: &RawLimitsConfig,
) -> Result<ServiceTunnelsConfig, ConfigError> {
    use i2pr_service_tunnels::{
        DestinationGroupId, DestinationPolicy, LocalListenerSpec, ServerTarget,
        ServiceResourceLimits, ServiceTimeouts, ServiceTunnelId, ServiceTunnelKind,
        ServiceTunnelSet, ServiceTunnelSpec, StaticAliasTable,
    };

    // Central ceilings validate first; the crate owns the hard maxima.
    let limits = ServiceResourceLimits {
        max_active_connections_per_service:
            i2pr_service_tunnels::MAX_ACTIVE_CONNECTIONS_PER_SERVICE
                .min(raw.max_active_connections.max(1)),
        max_active_connections_aggregate: raw.max_active_connections,
        max_buffered_bytes_per_direction: raw.max_buffered_bytes_per_direction,
        max_configured_targets: i2pr_service_tunnels::MAX_CONFIGURED_TARGETS,
    };
    // Validate aggregate and per-direction ceilings explicitly so
    // daemon field names appear in diagnostics.
    if raw.max_active_connections == 0
        || raw.max_active_connections > i2pr_service_tunnels::MAX_ACTIVE_CONNECTIONS_AGGREGATE
    {
        return Err(ConfigError::Semantic {
            field: "service_tunnels.max_active_connections",
            reason: "must be within 1..=1024",
        });
    }
    if raw.max_buffered_bytes_per_direction < i2pr_service_tunnels::MIN_BUFFERED_BYTES_PER_DIRECTION
        || raw.max_buffered_bytes_per_direction
            > i2pr_service_tunnels::MAX_BUFFERED_BYTES_PER_DIRECTION
    {
        return Err(ConfigError::Semantic {
            field: "service_tunnels.max_buffered_bytes_per_direction",
            reason: "must be within 1024..=1048576",
        });
    }
    let timeouts = ServiceTimeouts {
        connect_timeout_ms: raw.connect_timeout_ms,
        read_timeout_ms: raw.read_timeout_ms,
        write_timeout_ms: raw.write_timeout_ms,
        shutdown_timeout_ms: raw.shutdown_timeout_ms,
        streaming_connect_delay_ms: None,
        delay_open: false,
    };
    timeouts.validate().map_err(|_| ConfigError::Semantic {
        field: "service_tunnels.timeouts",
        reason: "service tunnel deadline out of range",
    })?;
    limits.validate().map_err(|_| ConfigError::Semantic {
        field: "service_tunnels.limits",
        reason: "service tunnel resource ceiling out of range",
    })?;

    // Router-wide budget guard: service tunnels must not silently
    // exceed the global task or buffered-byte ceilings.
    if (raw.max_active_connections as u64) > global.max_tasks {
        return Err(ConfigError::Semantic {
            field: "service_tunnels.aggregate",
            reason: "service tunnel connection ceiling exceeds router-wide tasks",
        });
    }
    let aggregate_bytes = (raw.max_active_connections as u64)
        .saturating_mul(raw.max_buffered_bytes_per_direction as u64)
        .saturating_mul(2);
    if aggregate_bytes > global.max_buffered_bytes {
        return Err(ConfigError::Semantic {
            field: "service_tunnels.aggregate",
            reason: "service tunnel buffered-byte ceiling exceeds router-wide budget",
        });
    }

    // Static alias table.
    let mut aliases = StaticAliasTable::new();
    for entry in &raw.alias {
        let target = i2pr_service_tunnels::DestinationRef::parse(&entry.target).map_err(|_| {
            ConfigError::Semantic {
                field: "service_tunnels.alias.target",
                reason: "alias target is malformed",
            }
        })?;
        aliases
            .insert(&entry.name, target)
            .map_err(|_| ConfigError::Semantic {
                field: "service_tunnels.alias",
                reason: "alias is malformed, duplicate, or exceeds the ceiling",
            })?;
    }

    // Service specifications.
    let mut specs = Vec::with_capacity(raw.tunnel.len());
    for entry in &raw.tunnel {
        let id = ServiceTunnelId::parse(&entry.id).map_err(|_| ConfigError::Semantic {
            field: "service_tunnels.tunnel.id",
            reason: "service tunnel id is malformed",
        })?;
        let kind = ServiceTunnelKind::parse(&entry.kind).map_err(|_| ConfigError::Semantic {
            field: "service_tunnels.tunnel.kind",
            reason: "service tunnel kind is unsupported",
        })?;
        let listener = entry
            .listener
            .as_deref()
            .map(LocalListenerSpec::parse_socket)
            .transpose()
            .map_err(|_| ConfigError::Semantic {
                field: "service_tunnels.tunnel.listener",
                reason: "local listener must be a loopback ip:port",
            })?;
        let target = entry
            .target
            .as_deref()
            .map(ServerTarget::parse)
            .transpose()
            .map_err(|_| ConfigError::Semantic {
                field: "service_tunnels.tunnel.target",
                reason: "server target must be loopback ip:port or unix:/path",
            })?;
        let mut targets = Vec::with_capacity(entry.targets.len());
        for raw_target in &entry.targets {
            let parsed = ServerTarget::parse(raw_target).map_err(|_| ConfigError::Semantic {
                field: "service_tunnels.tunnel.targets",
                reason: "server target must be loopback ip:port or unix:/path",
            })?;
            targets.push(parsed);
        }
        let destination = entry
            .destination
            .as_deref()
            .map(i2pr_service_tunnels::DestinationRef::parse)
            .transpose()
            .map_err(|_| ConfigError::Semantic {
                field: "service_tunnels.tunnel.destination",
                reason: "destination reference is malformed",
            })?;
        let policy = match entry.group.as_deref() {
            None => DestinationPolicy::Dedicated,
            Some(group) => {
                let parsed =
                    DestinationGroupId::parse(group).map_err(|_| ConfigError::Semantic {
                        field: "service_tunnels.tunnel.group",
                        reason: "destination group id is malformed",
                    })?;
                DestinationPolicy::SharedGroup(parsed)
            }
        };
        let max_connections = entry.max_connections.unwrap_or(16);
        let max_buffered = entry
            .max_buffered_bytes_per_direction
            .unwrap_or(raw.max_buffered_bytes_per_direction);
        let http_options = if matches!(
            kind,
            ServiceTunnelKind::HttpClient | ServiceTunnelKind::HttpBidirServer
        ) {
            Some(i2pr_service_tunnels::HttpClientOptions::defaults())
        } else {
            None
        };
        let socks5_options = if matches!(
            kind,
            ServiceTunnelKind::Socks5Client | ServiceTunnelKind::SocksIrc
        ) {
            Some(i2pr_service_tunnels::Socks5ClientOptions::defaults())
        } else {
            None
        };
        let irc_options = if matches!(
            kind,
            ServiceTunnelKind::IrcClient | ServiceTunnelKind::SocksIrc
        ) {
            Some(i2pr_service_tunnels::IrcClientOptions::defaults())
        } else {
            None
        };
        // The strict CONNECT profile carries its own
        // CONNECT-only port policy; the HTTP server profile carries
        // no options (fixed secure filter over `HttpLimits`).
        let connect_options = if matches!(kind, ServiceTunnelKind::ConnectClient) {
            Some(i2pr_service_tunnels::ConnectClientOptions::defaults())
        } else {
            None
        };
        // The Streamr halves carry validated UDP
        // endpoints plus freeze-default cadence/ceiling policy.
        // Endpoints are explicit per half (no silent default for
        // where media enters or exits); loopback shape is enforced
        // by `StreamrOptions::validate`.
        let streamr_options = if matches!(
            kind,
            ServiceTunnelKind::StreamrClient | ServiceTunnelKind::StreamrServer
        ) {
            let local_udp = entry
                .local_udp
                .as_deref()
                .map(|text| {
                    text.parse::<std::net::SocketAddr>()
                        .map_err(|_| ConfigError::Semantic {
                            field: "service_tunnels.tunnel.udp",
                            reason: "local UDP endpoint must be a loopback ip:port",
                        })
                })
                .transpose()?;
            let options = i2pr_service_tunnels::StreamrOptions {
                local_udp,
                ..i2pr_service_tunnels::StreamrOptions::default()
            };
            Some(options)
        } else {
            None
        };
        let spec = ServiceTunnelSpec {
            id,
            kind,
            enabled: entry.enabled,
            listener,
            target,
            targets,
            destination,
            policy,
            inbound_port: entry.inbound_port,
            max_connections,
            max_buffered_bytes_per_direction: max_buffered,
            timeouts,
            shaping: i2pr_service_tunnels::TunnelShaping::balanced(),
            streaming_interactive: false,
            idle: i2pr_service_tunnels::IdlePolicy::disabled(),
            access: i2pr_service_tunnels::ServerAccessPolicy::default(),
            unique_local_address: false,
            multihoming: false,
            reply_bundling: false,
            use_ssl: false,
            http_policy: i2pr_service_tunnels::HttpServerPolicy::default(),
            http_options,
            socks5_options,
            irc_options,
            connect_options,
            streamr_options,
        };
        spec.validate().map_err(|err| match err {
            i2pr_service_tunnels::ServiceTunnelError::DuplicateId { .. }
            | i2pr_service_tunnels::ServiceTunnelError::DuplicateListener { .. } => {
                ConfigError::Semantic {
                    field: "service_tunnels.tunnel",
                    reason: "duplicate service id or listener",
                }
            }
            i2pr_service_tunnels::ServiceTunnelError::InvalidListener { .. } => {
                ConfigError::Semantic {
                    field: "service_tunnels.tunnel.listener",
                    reason: "local listener must be a loopback ip:port",
                }
            }
            i2pr_service_tunnels::ServiceTunnelError::InvalidTarget { .. } => {
                ConfigError::Semantic {
                    field: "service_tunnels.tunnel.target",
                    reason: "server target must be loopback ip:port or unix:/path",
                }
            }
            i2pr_service_tunnels::ServiceTunnelError::InvalidDestinationRef { .. }
            | i2pr_service_tunnels::ServiceTunnelError::InvalidAlias { .. } => {
                ConfigError::Semantic {
                    field: "service_tunnels.tunnel.destination",
                    reason: "destination reference is malformed",
                }
            }
            i2pr_service_tunnels::ServiceTunnelError::ContradictoryOptions { .. } => {
                ConfigError::Semantic {
                    field: "service_tunnels.tunnel",
                    reason: "service tunnel options are contradictory",
                }
            }
            _ => ConfigError::Semantic {
                field: "service_tunnels.tunnel",
                reason: "service tunnel specification exceeds a ceiling",
            },
        })?;
        specs.push(spec);
    }
    let set = ServiceTunnelSet { tunnels: specs };
    set.validate().map_err(|_| ConfigError::Semantic {
        field: "service_tunnels.tunnel",
        reason: "duplicate service id, duplicate listener, or ceiling exceeded",
    })?;

    // Every `ServiceTunnelKind` may activate here: `generic-client`,
    // `generic-server`, `http-client`, `socks5-client`, `irc-client`,
    // `irc-server`, `connect-client`, `socks-irc`, `http-server`,
    // `http-bidir-server`, `streamr-client`, and `streamr-server`.
    // The `ServiceTunnelKind` enum is closed; the match is
    // exhaustive, so every known kind is accepted and the loop
    // exists as a documented invariant.
    for spec in set.tunnels.iter().filter(|spec| spec.enabled) {
        match spec.kind {
            i2pr_service_tunnels::ServiceTunnelKind::GenericClient
            | i2pr_service_tunnels::ServiceTunnelKind::GenericServer
            | i2pr_service_tunnels::ServiceTunnelKind::HttpClient
            | i2pr_service_tunnels::ServiceTunnelKind::Socks5Client
            | i2pr_service_tunnels::ServiceTunnelKind::IrcClient
            | i2pr_service_tunnels::ServiceTunnelKind::IrcServer
            | i2pr_service_tunnels::ServiceTunnelKind::ConnectClient
            | i2pr_service_tunnels::ServiceTunnelKind::SocksIrc
            | i2pr_service_tunnels::ServiceTunnelKind::HttpServer
            | i2pr_service_tunnels::ServiceTunnelKind::HttpBidirServer
            | i2pr_service_tunnels::ServiceTunnelKind::StreamrClient
            | i2pr_service_tunnels::ServiceTunnelKind::StreamrServer => {}
        }
    }

    Ok(ServiceTunnelsConfig {
        enabled: raw.enabled,
        limits,
        timeouts,
        tunnels: set,
        aliases,
        tls_policy: raw
            .tls
            .as_ref()
            .map(normalize_service_tls)
            .transpose()?
            .map(crate::service_tunnels_tls::TlsPolicyHandle::new),
    })
}

/// Normalizes the `[service_tunnels.tls]` block.
///
/// File I/O happens here at configuration load (fail fast, before
/// any bind), never per connection. Error reasons are static;
/// paths and key material never enter diagnostics.
fn normalize_service_tls(
    raw: &RawServiceTlsConfig,
) -> Result<crate::service_tunnels_tls::ServiceTlsPolicy, ConfigError> {
    use crate::service_tunnels_tls::read_tls_file;
    if raw.certificate_path.is_some() != raw.private_key_path.is_some() {
        return Err(ConfigError::Semantic {
            field: "service_tunnels.tls",
            reason: "certificate_path and private_key_path are both required",
        });
    }
    let identity = match (&raw.certificate_path, &raw.private_key_path) {
        (Some(cert_path), Some(key_path)) => Some((
            read_tls_file("certificate", cert_path).map_err(tls_config_error)?,
            read_tls_file("private key", key_path).map_err(tls_config_error)?,
        )),
        (None, None) => None,
        // The completeness check above excludes the mixed cases.
        (Some(_), None) | (None, Some(_)) => {
            return Err(ConfigError::Semantic {
                field: "service_tunnels.tls",
                reason: "certificate_path and private_key_path are both required",
            });
        }
    };
    let roots_pem = raw
        .trust_roots_path
        .as_ref()
        .map(|path| read_tls_file("trust roots", path).map_err(tls_config_error))
        .transpose()?;
    let pins_pem = raw
        .pinned_certificates_path
        .as_ref()
        .map(|path| read_tls_file("pinned certificates", path).map_err(tls_config_error))
        .transpose()?;
    crate::service_tunnels_tls::ServiceTlsPolicy::from_parts(identity, pins_pem, roots_pem)
        .map_err(tls_config_error)
}

/// Maps a TLS policy failure to a static config reason (never echoes
/// paths, pins, or key material).
fn tls_config_error(error: crate::service_tunnels_tls::ServiceTlsError) -> ConfigError {
    use crate::service_tunnels_tls::ServiceTlsError as Tls;
    let reason = match error {
        Tls::IncompleteIdentity => "certificate_path and private_key_path are both required",
        Tls::CannotRead { .. } => "a configured TLS file cannot be read",
        Tls::CannotParse { .. } => "a configured TLS file does not parse",
        Tls::EmptyChain => "the certificate file holds no certificate",
        Tls::EmptyRoots => "a trust bundle file holds no certificate",
        Tls::BadCertificate => "a certificate does not parse as X.509",
        Tls::IdentityMismatch => "the certificate and key do not combine",
        Tls::VerifiesNothing => "the policy verifies nothing",
        Tls::NoPolicy => "no TLS policy is installed",
        Tls::Handshake(_) => "the TLS handshake failed",
    };
    ConfigError::Semantic {
        field: "service_tunnels.tls",
        reason,
    }
}

/// Normalizes the `[addressbook]` block.
///
/// Shape-only validation: `enabled` defaults false; `state_dir` must
/// be non-empty without NUL bytes and resolves against the router
/// data directory when relative. Existence/permission checks happen
/// at activation (failure deactivates with a sticky error), never
/// here: parsing must not touch the filesystem.
fn normalize_addressbook(
    raw: &RawAddressBookConfig,
    data_dir: &Path,
) -> Result<crate::addressbook::AddressBookSubsystemConfig, ConfigError> {
    let state_dir = match raw.state_dir.as_deref() {
        None => data_dir.join(i2pr_storage::ADDRESSBOOK_STATE_SUBDIR),
        Some(value) => {
            if value.trim().is_empty() || value.contains('\0') {
                return Err(ConfigError::Semantic {
                    field: "addressbook.state_dir",
                    reason: "must be a non-empty path without NUL bytes",
                });
            }
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                data_dir.join(path)
            }
        }
    };
    if (!raw.subscriptions.is_empty()
        || raw.seed_file.is_some()
        || raw.proxy_host.is_some()
        || raw.proxy_port.is_some()
        || raw.lookup_timeout_secs.is_some())
        && !raw.enabled
    {
        return Err(ConfigError::Semantic {
            field: "addressbook.enabled",
            reason: "subscriptions, a seed file, or a proxy require the address book to be enabled",
        });
    }
    if raw.subscriptions.len() > i2pr_addressbook::MAX_SUBSCRIPTION_URLS {
        return Err(ConfigError::Semantic {
            field: "addressbook.subscriptions",
            reason: "too many subscription URLs",
        });
    }
    for url in &raw.subscriptions {
        i2pr_addressbook::validate_subscription_url(url).map_err(|_| ConfigError::Semantic {
            field: "addressbook.subscriptions",
            reason: "subscription URL must be an http(s) .i2p host",
        })?;
    }
    let seed_file = match raw.seed_file.as_deref() {
        None => None,
        Some(value) => {
            if value.trim().is_empty() || value.contains('\0') {
                return Err(ConfigError::Semantic {
                    field: "addressbook.seed_file",
                    reason: "must be a non-empty path without NUL bytes",
                });
            }
            let path = PathBuf::from(value);
            Some(if path.is_absolute() {
                path
            } else {
                data_dir.join(path)
            })
        }
    };
    let proxy_host = match raw.proxy_host.as_deref() {
        None => None,
        Some(value) => {
            let host: IpAddr = value.parse().map_err(|_| ConfigError::Semantic {
                field: "addressbook.proxy_host",
                reason: "proxy host must be a loopback address",
            })?;
            if !host.is_loopback() {
                return Err(ConfigError::Semantic {
                    field: "addressbook.proxy_host",
                    reason: "proxy host must be a loopback address",
                });
            }
            Some(host.to_string())
        }
    };
    if proxy_host.is_some() != raw.proxy_port.is_some() {
        return Err(ConfigError::Semantic {
            field: "addressbook.proxy_port",
            reason: "proxy host and port are set together",
        });
    }
    if raw.proxy_port == Some(0) {
        return Err(ConfigError::Semantic {
            field: "addressbook.proxy_port",
            reason: "proxy port must be non-zero",
        });
    }
    if let Some(timeout) = raw.lookup_timeout_secs
        && !(i2pr_addressbook::MIN_LOOKUP_TIMEOUT_SECS..=i2pr_addressbook::MAX_LOOKUP_TIMEOUT_SECS)
            .contains(&timeout)
    {
        return Err(ConfigError::Semantic {
            field: "addressbook.lookup_timeout_secs",
            reason: "lookup timeout is outside 1..=300 seconds",
        });
    }
    Ok(crate::addressbook::AddressBookSubsystemConfig {
        enabled: raw.enabled,
        state_dir,
        subscriptions: raw.subscriptions.clone(),
        seed_file,
        proxy_host,
        proxy_port: raw.proxy_port,
        lookup_timeout_secs: raw.lookup_timeout_secs,
    })
}

fn normalize_data_dir(value: &str) -> Result<PathBuf, ConfigError> {
    if value.trim().is_empty() {
        return Err(ConfigError::Semantic {
            field: "router.data_dir",
            reason: "must not be empty",
        });
    }
    let path = PathBuf::from(value);
    match fs::metadata(&path) {
        Ok(metadata) if !metadata.is_dir() => Err(ConfigError::Semantic {
            field: "router.data_dir",
            reason: "existing path is not a directory",
        }),
        Ok(_) => Ok(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path),
        Err(_) => Err(ConfigError::Semantic {
            field: "router.data_dir",
            reason: "existing path cannot be inspected",
        }),
    }
}

/// Normalizes the console block.
///
/// Three rules are enforced here rather than at the listener:
///
/// - the bind address must be loopback (like every other
///   non-public listener in this router);
/// - the theme must be a compiled-in identifier, so `i2pr check-config`
///   rejects a typo instead of silently serving the default palette;
/// - the connection ceiling must sit inside an explicit range and inside
///   the router-wide task budget.
fn normalize_console(
    raw: &RawConsoleConfig,
    global: &RawLimitsConfig,
) -> Result<ConsoleConfig, ConfigError> {
    let bind_address: IpAddr = raw
        .bind_address
        .parse()
        .map_err(|_| ConfigError::Semantic {
            field: "console.bind_address",
            reason: "must be a valid IP address",
        })?;
    if !bind_address.is_loopback() {
        return Err(ConfigError::Semantic {
            field: "console.bind_address",
            reason: "must be a loopback address; the console has no remote-exposure design",
        });
    }
    // Runtime ceilings only bind a console that is actually started. A
    // disabled console must not consume budget or fail validation, or it
    // would shadow the error attribution of the subsystem that *does* own
    // the budget.
    if raw.enabled {
        if !(1..=64).contains(&raw.max_connections) {
            return Err(ConfigError::Semantic {
                field: "console.max_connections",
                reason: "must be between 1 and 64",
            });
        }
        if u64::from(raw.max_connections) > global.max_tasks {
            return Err(ConfigError::Semantic {
                field: "console.max_connections",
                reason: "exceeds the router-wide task budget",
            });
        }
    }
    let theme =
        i2pr_console::theme::ThemeName::resolve(&raw.theme).map_err(|_| ConfigError::Semantic {
            field: "console.theme",
            reason: "must be a bundled console theme identifier",
        })?;

    // Authenticated mode requires real credential material. An empty
    // password is refused rather than accepted, so `auth = true` can never
    // mean "anyone may sign in".
    let mut password_hash: Option<ConsolePasswordHash> = None;
    if raw.auth {
        if let Some(hash) = raw.password_hash.as_deref() {
            // Validated here so a malformed supplied hash fails
            // `check-config` instead of the listener.
            i2pr_console::security::auth::verifier_from_hash(hash).map_err(|error| {
                ConfigError::Semantic {
                    field: "console.password_hash",
                    reason: match error {
                        i2pr_console::security::auth::PasswordError::UnsupportedAlgorithm => {
                            "must be an Argon2id PHC hash"
                        }
                        i2pr_console::security::auth::PasswordError::UnsafeHashParameters => {
                            "must use parameters inside the console's accepted range"
                        }
                        _ => "must be a valid Argon2id PHC hash",
                    },
                }
            })?;
            password_hash = Some(ConsolePasswordHash::new(hash.to_string()));
        } else if let Some(password) = raw.password.as_deref() {
            let secret = i2pr_console::ConsoleSecret::new(password);
            let mut derived =
                i2pr_console::security::auth::derive_from_password(secret).map_err(|error| {
                    ConfigError::Semantic {
                        field: "console.password",
                        reason: match error {
                            i2pr_console::security::auth::PasswordError::EmptyPassword => {
                                "must not be empty when auth is enabled"
                            }
                            _ => "could not be converted to a password verifier",
                        },
                    }
                })?;
            let verifier = derived.verifier();
            password_hash = Some(ConsolePasswordHash::new(
                verifier.hash_for_audit().to_string(),
            ));
            // Drop the plaintext verifier material before returning.
            derived.forget_temporary();
        } else {
            return Err(ConfigError::Semantic {
                field: "console.password",
                reason: "auth = true requires either a password or a password_hash",
            });
        }
    } else if raw.password.is_some() || raw.password_hash.is_some() {
        return Err(ConfigError::Semantic {
            field: "console.password",
            reason: "credential material is only accepted when auth = true",
        });
    }

    // Session bounds are validated by the console owner, so the same
    // ceilings apply whether they arrive from configuration or a test. Like
    // the connection ceiling, they only bind an enabled console.
    if raw.enabled
        && i2pr_console::SessionLimits::validate(
            raw.max_sessions,
            std::time::Duration::from_secs(raw.session_idle_secs),
            std::time::Duration::from_secs(raw.session_absolute_secs),
        )
        .is_none()
    {
        return Err(ConfigError::Semantic {
            field: "console.sessions",
            reason: "session ceilings or lifetimes are outside the accepted range",
        });
    }
    if raw.enabled && (raw.login_max_failures == 0 || raw.login_window_secs == 0) {
        return Err(ConfigError::Semantic {
            field: "console.login_throttle",
            reason: "must request at least one failure inside a non-empty window",
        });
    }

    Ok(ConsoleConfig {
        enabled: raw.enabled,
        bind_address,
        port: raw.port,
        theme: theme.as_str().to_string(),
        max_connections: raw.max_connections,
        auth: raw.auth,
        password_hash,
        max_sessions: raw.max_sessions,
        session_idle_secs: raw.session_idle_secs,
        session_absolute_secs: raw.session_absolute_secs,
        login_max_failures: raw.login_max_failures,
        login_window_secs: raw.login_window_secs,
    })
}

fn normalize_sam(raw: &RawSamConfig, global: &RawLimitsConfig) -> Result<SamConfig, ConfigError> {
    let bind_address: IpAddr = raw
        .bind_address
        .parse()
        .map_err(|_| ConfigError::Semantic {
            field: "sam.bind_address",
            reason: "must be a valid IP address",
        })?;
    // A non-loopback bind address must be rejected
    // outright. Remote exposure requires a future authenticated
    // security design.
    if !bind_address.is_loopback() {
        return Err(ConfigError::Semantic {
            field: "sam.bind_address",
            reason: "must be a loopback address while remote SAM exposure is unsupported",
        });
    }
    let limits = i2pr_api::sam::limits::SamLimits::validate(i2pr_api::sam::limits::SamLimits {
        enabled: raw.enabled,
        max_clients: raw.max_clients,
        max_sessions: raw.max_sessions,
        max_stream_sockets_per_session: raw.max_stream_sockets_per_session,
        max_pending_accepts_per_session: raw.max_pending_accepts_per_session,
        max_buffered_bytes_per_stream_direction: raw.max_buffered_bytes_per_stream_direction,
        hello_timeout: Duration::from_millis(raw.hello_timeout_ms),
        command_timeout: Duration::from_millis(raw.command_timeout_ms),
        shutdown_timeout: Duration::from_millis(raw.shutdown_timeout_ms),
    })
    .map_err(|_| ConfigError::Semantic {
        field: "sam.limits",
        reason: "configuration failed SAM limits validation",
    })?;
    let stream_budget = u64::from(limits.max_sessions)
        .saturating_mul(u64::from(limits.max_stream_sockets_per_session))
        .saturating_mul(limits.max_buffered_bytes_per_stream_direction as u64)
        .saturating_mul(2);
    if u64::from(limits.max_clients) > global.max_tasks || stream_budget > global.max_buffered_bytes
    {
        return Err(ConfigError::Semantic {
            field: "sam.aggregate",
            reason: "SAM client and stream-buffer ceilings exceed router-wide budgets",
        });
    }
    Ok(SamConfig {
        enabled: raw.enabled,
        bind_address,
        port: raw.port,
        udp_port: raw.udp_port,
        limits,
    })
}

/// Parses one SSU2 bind literal: empty means the family socket stays
/// disabled, otherwise the literal must parse as the expected family
/// and must be loopback while non-loopback exposure is unsupported.
fn parse_ssu2_bind(
    field: &'static str,
    value: &str,
    ipv6: bool,
    private_lan: bool,
    public_bind: bool,
) -> Result<Option<IpAddr>, ConfigError> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    let address: IpAddr = value.parse().map_err(|_| ConfigError::Semantic {
        field,
        reason: "must be a valid IP address or empty to disable",
    })?;
    let family_ok = match address {
        IpAddr::V4(_) => !ipv6,
        IpAddr::V6(_) => ipv6,
    };
    if !family_ok {
        return Err(ConfigError::Semantic {
            field,
            reason: "address family does not match its bind field",
        });
    }
    if address.is_loopback() {
        return Ok(Some(address));
    }
    // The operator public-bind authority admits any non-loopback
    // unicast literal in the field's own family. The predicate is shared
    // with the NTCP2 surface, so the two cannot disagree about which
    // literals are endpoints.
    if public_bind {
        if crate::ntcp2_activation::operator_bind_address_permitted(address) {
            return Ok(Some(address));
        }
        return Err(ConfigError::Semantic {
            field,
            reason: "public_bind requires a non-loopback unicast bind address literal",
        });
    }
    let is_private_ipv4 = match address {
        IpAddr::V4(ip) => ip.is_private(),
        IpAddr::V6(_) => false,
    };
    if !private_lan || !is_private_ipv4 {
        return Err(ConfigError::Semantic {
            field,
            reason: "must be loopback, or RFC1918 IPv4 under private_lan_qualification",
        });
    }
    Ok(Some(address))
}

fn normalize_ssu2(raw: &RawSsu2Config) -> Result<Ssu2Config, ConfigError> {
    let private_lan = match raw.qualification_profile.as_str() {
        "controlled_loopback" => false,
        "private_lan_qualification" => true,
        _ => {
            return Err(ConfigError::Semantic {
                field: "ssu2.qualification_profile",
                reason: "must be controlled_loopback or private_lan_qualification",
            });
        }
    };
    // The router may publish **its own** SSU2 address behind an
    // explicit opt-in. The switch stays off by default, it requires the
    // SSU2 service itself to run, and it is refused outside the controlled
    // loopback profile: the runtime's publication material is refused for
    // any non-loopback bind, so a private-LAN bind could never earn the
    // address, and the switch is refused there instead of silently
    // publishing nothing.
    if raw.advertise {
        if !raw.enabled {
            return Err(ConfigError::Semantic {
                field: "ssu2.advertise",
                reason: "the SSU2 address publication requires ssu2.enabled = true",
            });
        }
        if private_lan {
            return Err(ConfigError::Semantic {
                field: "ssu2.advertise",
                reason: "the private-LAN SSU2 profile cannot publish an SSU2 address",
            });
        }
    }
    // The router's own peer test runs behind an explicit
    // opt-in. It needs the SSU2 service itself, because a peer test is an
    // exchange with a peer the router already holds a session with, and it
    // is refused rather than silently inert when the service is off.
    if raw.peer_test && !raw.enabled {
        return Err(ConfigError::Semantic {
            field: "ssu2.peer_test",
            reason: "the router's own peer test requires ssu2.enabled = true",
        });
    }
    // The outbound peer-session pool runs behind an explicit
    // opt-in. It needs the SSU2 service itself, because a pooled
    // session is an outbound SSU2 session, and it is refused rather
    // than silently inert when the service is off.
    if raw.peer_pool && !raw.enabled {
        return Err(ConfigError::Semantic {
            field: "ssu2.peer_pool",
            reason: "the outbound peer-session pool requires ssu2.enabled = true",
        });
    }
    if raw.pq_hybrid_enabled && !raw.enabled {
        return Err(ConfigError::Semantic {
            field: "ssu2.pq_hybrid_enabled",
            reason: "the SSU2 hybrid handshake opt-in requires ssu2.enabled = true",
        });
    }
    // The keepalive's own unanswered deadline must fall
    // strictly before the session's idle timeout, or the two would
    // disagree about when a session dies. The interval is the
    // transport's own constant, so there is no second value to
    // disagree with.
    if raw.peer_pool
        && raw.idle_timeout_ms
            <= i2pr_runtime::KEEPALIVE_INTERVAL_MS
                * u64::from(i2pr_runtime::KEEPALIVE_TIMEOUT_INTERVALS)
    {
        return Err(ConfigError::Semantic {
            field: "ssu2.idle_timeout_ms",
            reason: "the outbound peer-session pool needs an idle timeout longer than the keepalive's unanswered deadline",
        });
    }
    // Asking a peer for a relay tag runs behind an explicit
    // opt-in. It needs the SSU2 service itself, because the request
    // travels over a session the router already holds, and it is refused
    // rather than silently inert when the service is off.
    if raw.introducer_request && !raw.enabled {
        return Err(ConfigError::Semantic {
            field: "ssu2.introducer_request",
            reason: "the relay-tag request requires ssu2.enabled = true",
        });
    }
    // Reaching a peer through its introducer runs behind an
    // explicit opt-in. It needs the SSU2 service itself, because the
    // request travels over a session the router already holds, and it
    // is refused rather than silently inert when the service is off.
    if raw.relay_requester && !raw.enabled {
        return Err(ConfigError::Semantic {
            field: "ssu2.relay_requester",
            reason: "the relay requester requires ssu2.enabled = true",
        });
    }
    // Answering a relay introduction runs behind an explicit
    // opt-in. It needs the SSU2 service itself, because the answer rides
    // a session the router already holds, and it is refused rather than
    // silently inert when the service is off.
    if raw.relay_target && !raw.enabled {
        return Err(ConfigError::Semantic {
            field: "ssu2.relay_target",
            reason: "the relay target requires ssu2.enabled = true",
        });
    }
    // The introducer role is available behind an explicit
    // opt-in. It still requires the SSU2 service itself to run, and it
    // never grants advertisement.
    if raw.introducer_service && !raw.enabled {
        return Err(ConfigError::Semantic {
            field: "ssu2.introducer_service",
            reason: "the SSU2 introducer service requires ssu2.enabled = true",
        });
    }
    // The two operator keys widen the controlled profile only.
    // The private-LAN profile is not widened by a second key.
    if raw.public_bind || raw.public_dial {
        if !raw.enabled {
            return Err(ConfigError::Semantic {
                field: if raw.public_bind {
                    "ssu2.public_bind"
                } else {
                    "ssu2.public_dial"
                },
                reason: "the operator address-scope keys require ssu2.enabled = true",
            });
        }
        if private_lan {
            return Err(ConfigError::Semantic {
                field: if raw.public_bind {
                    "ssu2.public_bind"
                } else {
                    "ssu2.public_dial"
                },
                reason: "the operator address-scope keys require the controlled_loopback profile; the private_lan_qualification profile is not widened",
            });
        }
        if raw.public_bind && raw.port < MIN_SSU2_SERVICE_PORT {
            return Err(ConfigError::Semantic {
                field: "ssu2.port",
                reason: "public_bind requires an explicit non-privileged port",
            });
        }
    }
    let bind_ipv4 = parse_ssu2_bind(
        "ssu2.bind_ipv4",
        &raw.bind_ipv4,
        false,
        private_lan,
        raw.public_bind,
    )?;
    let bind_ipv6 = parse_ssu2_bind(
        "ssu2.bind_ipv6",
        &raw.bind_ipv6,
        true,
        false,
        raw.public_bind,
    )?;
    if raw.enabled && bind_ipv4.is_none() && bind_ipv6.is_none() {
        return Err(ConfigError::Semantic {
            field: "ssu2.enabled",
            reason: "SSU2 activation requires a bind address permitted by its qualification profile",
        });
    }
    let private_lan_ipv4 =
        bind_ipv4.is_some_and(|ip| matches!(ip, IpAddr::V4(address) if address.is_private()));
    if private_lan && (!raw.enabled || !private_lan_ipv4 || bind_ipv6.is_some() || raw.port == 0) {
        return Err(ConfigError::Semantic {
            field: "ssu2.qualification_profile",
            reason: "private_lan_qualification requires enabled=true, one RFC1918 IPv4 bind, no IPv6 bind, and an explicit nonzero port",
        });
    }
    // Port 0 selects an ephemeral port for integration tests; a
    // configured service port must be in the normal (non-privileged) range.
    if raw.port != 0 && raw.port < MIN_SSU2_SERVICE_PORT {
        return Err(ConfigError::Semantic {
            field: "ssu2.port",
            reason: "must be 0 for an ephemeral port or at least 1024",
        });
    }
    let external_ipv4 = match raw.external_ipv4.as_deref() {
        None => None,
        Some(value) if value.trim().is_empty() => None,
        Some(value) => {
            let address: std::net::IpAddr = value.parse().map_err(|_| ConfigError::Semantic {
                field: "ssu2.external_ipv4",
                reason: "must be an IPv4 literal",
            })?;
            let std::net::IpAddr::V4(ipv4) = address else {
                return Err(ConfigError::Semantic {
                    field: "ssu2.external_ipv4",
                    reason: "must be an IPv4 literal",
                });
            };
            if !i2pr_runtime::is_globally_routable_unicast(address) {
                return Err(ConfigError::Semantic {
                    field: "ssu2.external_ipv4",
                    reason: "must be a globally routable unicast IPv4 address",
                });
            }
            Some(ipv4)
        }
    };
    if external_ipv4.is_some() {
        if raw.publish_bound_address {
            return Err(ConfigError::Semantic {
                field: "ssu2.external_ipv4",
                reason: "cannot be set together with publish_bound_address; those keys name different addresses on a NAT host",
            });
        }
        if private_lan {
            return Err(ConfigError::Semantic {
                field: "ssu2.external_ipv4",
                reason: "cannot be set under the private_lan_qualification profile",
            });
        }
        if bind_ipv4.is_some_and(i2pr_runtime::is_globally_routable_unicast) {
            return Err(ConfigError::Semantic {
                field: "ssu2.external_ipv4",
                reason: "cannot be set when the SSU2 bind is already a globally routable address",
            });
        }
    }
    validate_limit(
        "ssu2.max_pending_handshakes",
        raw.max_pending_handshakes as u64,
        MAX_SSU2_PENDING_HANDSHAKES as u64,
    )?;
    validate_limit(
        "ssu2.max_active_sessions",
        raw.max_active_sessions as u64,
        MAX_SSU2_ACTIVE_SESSIONS as u64,
    )?;
    validate_limit(
        "ssu2.max_pending_per_ip",
        raw.max_pending_per_ip as u64,
        MAX_SSU2_PENDING_PER_IP as u64,
    )?;
    validate_limit(
        "ssu2.max_pending_per_subnet",
        raw.max_pending_per_subnet as u64,
        MAX_SSU2_PENDING_PER_SUBNET as u64,
    )?;
    validate_limit(
        "ssu2.max_datagram_queue_items",
        raw.max_datagram_queue_items as u64,
        MAX_SSU2_DATAGRAM_QUEUE_ITEMS as u64,
    )?;
    validate_limit(
        "ssu2.max_datagram_queue_bytes",
        raw.max_datagram_queue_bytes,
        MAX_SSU2_DATAGRAM_QUEUE_BYTES,
    )?;
    validate_limit(
        "ssu2.max_inbound_i2np_queue",
        raw.max_inbound_i2np_queue as u64,
        MAX_SSU2_INBOUND_I2NP_QUEUE as u64,
    )?;
    if raw.max_pending_per_ip > raw.max_pending_handshakes
        || raw.max_pending_per_subnet > raw.max_pending_handshakes
    {
        return Err(ConfigError::Semantic {
            field: "ssu2.pending_scopes",
            reason: "per-IP and per-subnet ceilings must not exceed max_pending_handshakes",
        });
    }
    if raw.handshake_timeout_ms < MIN_SSU2_HANDSHAKE_TIMEOUT_MS
        || raw.handshake_timeout_ms > MAX_SSU2_HANDSHAKE_TIMEOUT_MS
    {
        return Err(ConfigError::Semantic {
            field: "ssu2.handshake_timeout_ms",
            reason: "must be within 5000..=60000",
        });
    }
    validate_duration(
        "ssu2.idle_timeout_ms",
        Duration::from_millis(raw.idle_timeout_ms),
    )?;
    if raw.scheduler_poll_max_ms < MIN_SSU2_SCHEDULER_POLL_MAX_MS
        || raw.scheduler_poll_max_ms > MAX_SSU2_SCHEDULER_POLL_MAX_MS
    {
        return Err(ConfigError::Semantic {
            field: "ssu2.scheduler_poll_max_ms",
            reason: "must be within 10..=1000",
        });
    }
    // The sanitized local receipt export is opt-in and is
    // only meaningful under an explicit qualification profile. It is
    // a private local readout for the guarded per-host executor; it is
    // never a listener and never a publication permit.
    let qualification_receipt_path = match raw.qualification_receipt_path.as_deref() {
        None => None,
        Some(value) if value.trim().is_empty() => None,
        Some(value) => {
            if !raw.enabled {
                return Err(ConfigError::Semantic {
                    field: "ssu2.qualification_receipt_path",
                    reason: "the local receipt export requires ssu2.enabled = true",
                });
            }
            let path = PathBuf::from(value);
            if !path.is_absolute() {
                return Err(ConfigError::Semantic {
                    field: "ssu2.qualification_receipt_path",
                    reason: "must be an absolute path",
                });
            }
            Some(path)
        }
    };
    let config = Ssu2Config {
        enabled: raw.enabled,
        bind_ipv4,
        bind_ipv6,
        port: raw.port,
        advertise: raw.advertise,
        peer_test: raw.peer_test,
        publish_bound_address: raw.publish_bound_address,
        public_bind: raw.public_bind,
        public_dial: raw.public_dial,
        external_ipv4,
        peer_pool: raw.peer_pool,
        introducer_request: raw.introducer_request,
        introducer_service: raw.introducer_service,
        relay_requester: raw.relay_requester,
        relay_target: raw.relay_target,
        qualification_profile: if private_lan {
            Ssu2QualificationProfile::PrivateLan
        } else {
            Ssu2QualificationProfile::ControlledLoopback
        },
        qualification_receipt_path,
        max_pending_handshakes: raw.max_pending_handshakes,
        max_active_sessions: raw.max_active_sessions,
        max_pending_per_ip: raw.max_pending_per_ip,
        max_pending_per_subnet: raw.max_pending_per_subnet,
        max_datagram_queue_items: raw.max_datagram_queue_items,
        max_datagram_queue_bytes: raw.max_datagram_queue_bytes as usize,
        max_inbound_i2np_queue: raw.max_inbound_i2np_queue,
        handshake_timeout: Duration::from_millis(raw.handshake_timeout_ms),
        idle_timeout: Duration::from_millis(raw.idle_timeout_ms),
        scheduler_poll_max: Duration::from_millis(raw.scheduler_poll_max_ms),
        pq_hybrid_enabled: raw.pq_hybrid_enabled,
        qualification_mtu: raw.qualification_mtu,
    };
    if !config.valid_qualification_mtu() {
        return Err(ConfigError::Semantic {
            field: "ssu2.qualification_mtu",
            reason: "requires 1280..=1500, hybrid-enabled single-family loopback SSU2, without public, publication or relay authority",
        });
    }
    Ok(config)
}

fn validate_limit(field: &'static str, value: u64, maximum: u64) -> Result<(), ConfigError> {
    if value == 0 {
        return Err(ConfigError::Semantic {
            field,
            reason: "must be greater than zero",
        });
    }
    if value > maximum {
        return Err(ConfigError::Semantic {
            field,
            reason: "exceeds the bootstrap safety limit",
        });
    }
    Ok(())
}

/// The public path is an operator dial toward peers on the public network.
///
/// It is `transport.ntcp2.public_dial`, `ssu2.public_dial`, or a declared
/// `ssu2.external_ipv4`. The private-LAN profile does not set those keys.
/// `public_bind` alone is the permission to occupy a non-loopback address,
/// including an RFC1918 bind, and is not this path.
fn ntcp2_on_public_path(raw: &RawNtcp2Config, ssu2: &RawSsu2Config) -> bool {
    let external_host = ssu2
        .external_ipv4
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    raw.public_dial || ssu2.public_dial || external_host
}

fn normalize_ntcp2(
    raw: &RawNtcp2Config,
    ssu2: &RawSsu2Config,
    network_id: u16,
) -> Result<Ntcp2Config, ConfigError> {
    let qualification_profile = match (raw.enabled, raw.qualification_profile.as_str()) {
        (false, "disabled") => Ntcp2QualificationProfile::Disabled,
        (true, "controlled_loopback") => Ntcp2QualificationProfile::ControlledLoopback,
        (true, "private_lan_qualification") => Ntcp2QualificationProfile::PrivateLanQualification,
        (true, "initiator_only") => Ntcp2QualificationProfile::InitiatorOnly,
        (false, "initiator_only") => {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.qualification_profile",
                reason: "initiator_only requires enabled = true",
            });
        }
        (false, "controlled_loopback") => {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.qualification_profile",
                reason: "controlled_loopback requires enabled = true",
            });
        }
        (false, "private_lan_qualification") => {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.qualification_profile",
                reason: "private_lan_qualification requires enabled = true",
            });
        }
        (true, _) => {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.qualification_profile",
                reason: "enabled NTCP2 requires the explicit controlled_loopback, private_lan_qualification, or initiator_only profile",
            });
        }
        (false, _) => {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.qualification_profile",
                reason: "disabled NTCP2 requires the disabled profile",
            });
        }
    };
    if qualification_profile == Ntcp2QualificationProfile::InitiatorOnly {
        for (present, field) in [
            (raw.bind_address.is_some(), "transport.ntcp2.bind_address"),
            (raw.listen_port.is_some(), "transport.ntcp2.listen_port"),
            (raw.public_bind, "transport.ntcp2.public_bind"),
            (
                raw.publish_bound_address,
                "transport.ntcp2.publish_bound_address",
            ),
        ] {
            if present {
                return Err(ConfigError::Semantic {
                    field,
                    reason: "initiator_only does not own a listener or an advertised NTCP2 endpoint",
                });
            }
        }
        if !ssu2.enabled || ssu2.advertise || ssu2.external_ipv4.is_some() {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.qualification_profile",
                reason: "initiator_only requires enabled SSU2 with no separate advertisement or declared external host",
            });
        }
        if network_id > u16::from(u8::MAX) {
            return Err(ConfigError::Semantic {
                field: "network.network_id",
                reason: "NTCP2 requires a network ID representable by the handshake",
            });
        }
    }
    let default_bind_address = default_ntcp2_bind_address();
    let bind_literal = raw.bind_address.as_deref().unwrap_or(&default_bind_address);
    let listen_port = raw.listen_port.unwrap_or(default_ntcp2_listen_port());
    // An unset bind address is not a private-LAN endpoint, so
    // it is refused with its own reason rather than with the generic
    // literal-decode failure. The controlled profile keeps its existing
    // behavior.
    if qualification_profile == Ntcp2QualificationProfile::PrivateLanQualification
        && bind_literal.trim().is_empty()
    {
        return Err(ConfigError::Semantic {
            field: "transport.ntcp2.bind_address",
            reason: "private_lan_qualification requires an explicit RFC1918 IPv4 address literal; an empty bind address is not a private-LAN endpoint",
        });
    }
    let bind_address: IpAddr = match bind_literal.parse() {
        Ok(address) => address,
        Err(_) => {
            if qualification_profile == Ntcp2QualificationProfile::PrivateLanQualification {
                return Err(ConfigError::Semantic {
                    field: "transport.ntcp2.bind_address",
                    reason: "private_lan_qualification requires an explicit RFC1918 IPv4 address literal",
                });
            }
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.bind_address",
                reason: "must be an IP address literal",
            });
        }
    };
    // The two operator keys widen the **controlled** profile only.
    // The private-LAN profile is the operator's RFC1918 statement and is not
    // widened by a second key; a configuration that asks for both is
    // incoherent and is refused with the key that made the request.
    if (raw.public_bind || raw.public_dial)
        && !matches!(
            qualification_profile,
            Ntcp2QualificationProfile::ControlledLoopback
                | Ntcp2QualificationProfile::InitiatorOnly
        )
    {
        return Err(ConfigError::Semantic {
            field: if raw.public_bind {
                "transport.ntcp2.public_bind"
            } else {
                "transport.ntcp2.public_dial"
            },
            reason: "the operator address-scope keys require the controlled_loopback profile; the private_lan_qualification profile is not widened",
        });
    }
    if raw.public_bind && !crate::ntcp2_activation::operator_bind_address_permitted(bind_address) {
        return Err(ConfigError::Semantic {
            field: "transport.ntcp2.bind_address",
            reason: "public_bind requires a non-loopback unicast bind address literal",
        });
    }
    // Publication is the fourth authority, and it is the only one
    // that puts an NTCP2 address where another router can read it. It is
    // never inferred: not from a non-loopback bind, not from the dial
    // authority, and not from the profile. Three refusals, each naming the
    // key the configuration is missing.
    if raw.publish_bound_address {
        if qualification_profile == Ntcp2QualificationProfile::Disabled {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.publish_bound_address",
                reason: "publishing the bound address requires enabled = true",
            });
        }
        if qualification_profile != Ntcp2QualificationProfile::ControlledLoopback {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.publish_bound_address",
                reason: "publishing the bound address requires the controlled_loopback profile; the private_lan_qualification record is never published",
            });
        }
        if !raw.public_bind {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.publish_bound_address",
                reason: "publishing the bound address requires public_bind = true; a record must not name an address the router may not occupy",
            });
        }
        // ADR 0048: the public path may publish a bind only when that bind
        // is globally routable. The private-LAN profile is already refused
        // above, so its RFC1918 bind stays a valid endpoint.
        if ntcp2_on_public_path(raw, ssu2)
            && !i2pr_runtime::is_globally_routable_unicast(bind_address)
        {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.publish_bound_address",
                reason: "publishing the bound address on the public path requires a globally routable bind",
            });
        }
    }
    if qualification_profile == Ntcp2QualificationProfile::ControlledLoopback {
        if !raw.public_bind && !bind_address.is_loopback() {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.bind_address",
                reason: "controlled_loopback requires a loopback address",
            });
        }
        if listen_port < 1024 {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.listen_port",
                reason: "controlled_loopback requires an explicit non-privileged port",
            });
        }
        if network_id > u16::from(u8::MAX) {
            return Err(ConfigError::Semantic {
                field: "network.network_id",
                reason: "controlled NTCP2 requires a network ID representable by the handshake",
            });
        }
    }
    if qualification_profile == Ntcp2QualificationProfile::PrivateLanQualification {
        // The operator profile is RFC1918 IPv4 only. Loopback
        // is not a private LAN, the unspecified address is not an endpoint,
        // public addresses are not private, and IPv6 is out of scope. Each
        // shape is refused with its own reason.
        match bind_address {
            IpAddr::V4(address) => {
                if address.is_loopback() {
                    return Err(ConfigError::Semantic {
                        field: "transport.ntcp2.bind_address",
                        reason: "private_lan_qualification requires an RFC1918 IPv4 address; loopback is not a private-LAN address",
                    });
                }
                if address.is_unspecified() {
                    return Err(ConfigError::Semantic {
                        field: "transport.ntcp2.bind_address",
                        reason: "private_lan_qualification requires an RFC1918 IPv4 address; the unspecified address is not a private-LAN address",
                    });
                }
                if !address.is_private() {
                    return Err(ConfigError::Semantic {
                        field: "transport.ntcp2.bind_address",
                        reason: "private_lan_qualification requires an RFC1918 IPv4 address (10.0.0.0/8, 172.16.0.0/12, or 192.168.0.0/16)",
                    });
                }
            }
            IpAddr::V6(_) => {
                return Err(ConfigError::Semantic {
                    field: "transport.ntcp2.bind_address",
                    reason: "private_lan_qualification requires an RFC1918 IPv4 address; IPv6 literals are not supported",
                });
            }
        }
        if listen_port == 0 {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.listen_port",
                reason: "private_lan_qualification requires an explicit nonzero port",
            });
        }
        if listen_port < MIN_NTCP2_SERVICE_PORT {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.listen_port",
                reason: "private_lan_qualification requires a port of at least 1024",
            });
        }
        if network_id > u16::from(u8::MAX) {
            return Err(ConfigError::Semantic {
                field: "network.network_id",
                reason: "private_lan_qualification requires a network ID representable by the handshake",
            });
        }
        // Family coherence with the SSU2 surface: the private-LAN profile
        // composes one RouterInfo that carries both transports, so the two
        // must agree on the private LAN and on the address family. This
        // mirrors the controlled-loopback cross-transport rule that
        // `normalize_floodfill` asserts for the floodfill profile.
        if ssu2.qualification_profile != "private_lan_qualification" {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.qualification_profile",
                reason: "private_lan_qualification requires the ssu2 surface to use the private_lan_qualification profile",
            });
        }
        if !matches!(
            ssu2.bind_ipv4.trim().parse::<IpAddr>(),
            Ok(IpAddr::V4(address)) if address.is_private()
        ) {
            return Err(ConfigError::Semantic {
                field: "transport.ntcp2.qualification_profile",
                reason: "private_lan_qualification requires the ssu2 surface to bind an RFC1918 IPv4 address",
            });
        }
    }

    let connect_timeout = Duration::from_millis(raw.connect_timeout_ms);
    let handshake_timeout = Duration::from_millis(raw.handshake_timeout_ms);
    let read_idle_timeout = Duration::from_millis(raw.read_idle_timeout_ms);
    let write_timeout = Duration::from_millis(raw.write_timeout_ms);
    let queue_wait_timeout = Duration::from_millis(raw.queue_wait_timeout_ms);
    let drain_timeout = Duration::from_millis(raw.drain_timeout_ms);

    validate_duration("transport.ntcp2.connect_timeout_ms", connect_timeout)?;
    validate_duration("transport.ntcp2.handshake_timeout_ms", handshake_timeout)?;
    validate_duration("transport.ntcp2.read_idle_timeout_ms", read_idle_timeout)?;
    validate_duration("transport.ntcp2.write_timeout_ms", write_timeout)?;
    validate_duration("transport.ntcp2.queue_wait_timeout_ms", queue_wait_timeout)?;
    validate_duration("transport.ntcp2.drain_timeout_ms", drain_timeout)?;

    if raw.max_active_links == 0 {
        return Err(ConfigError::Semantic {
            field: "transport.ntcp2.max_active_links",
            reason: "must be greater than zero",
        });
    }
    if raw.max_replay_entries == 0 {
        return Err(ConfigError::Semantic {
            field: "transport.ntcp2.max_replay_entries",
            reason: "must be greater than zero",
        });
    }
    if raw.ipv4_prefix > MAX_ALLOWED_PREFIX_IPV4 {
        return Err(ConfigError::Semantic {
            field: "transport.ntcp2.ipv4_prefix",
            reason: "exceeds maximum prefix width",
        });
    }
    if raw.ipv6_prefix > MAX_ALLOWED_PREFIX_IPV6 {
        return Err(ConfigError::Semantic {
            field: "transport.ntcp2.ipv6_prefix",
            reason: "exceeds maximum prefix width",
        });
    }
    if raw.pq_hybrid_enabled && qualification_profile == Ntcp2QualificationProfile::Disabled {
        return Err(ConfigError::Semantic {
            field: "transport.ntcp2.pq_hybrid_enabled",
            reason: "hybrid PQ requires enabled = true",
        });
    }

    Ok(Ntcp2Config {
        enabled: raw.enabled,
        qualification_profile,
        bind_address,
        listen_port,
        public_bind: raw.public_bind,
        public_dial: raw.public_dial,
        publish_bound_address: raw.publish_bound_address,
        pq_hybrid_enabled: raw.pq_hybrid_enabled,
        connect_timeout,
        handshake_timeout,
        read_idle_timeout,
        write_timeout,
        queue_wait_timeout,
        drain_timeout,
        max_active_links: raw.max_active_links,
        max_replay_entries: raw.max_replay_entries,
        ipv4_prefix: raw.ipv4_prefix,
        ipv6_prefix: raw.ipv6_prefix,
    })
}

fn validate_duration(field: &'static str, value: Duration) -> Result<(), ConfigError> {
    if value.is_zero() {
        return Err(ConfigError::Semantic {
            field,
            reason: "must be greater than zero",
        });
    }
    if value > Duration::from_secs(MAX_ALLOWED_DURATION_SECS) {
        return Err(ConfigError::Semantic {
            field,
            reason: "exceeds the bootstrap safety limit",
        });
    }
    Ok(())
}

fn normalize_netdb(raw: &RawNetDbConfig) -> Result<NetDbConfig, ConfigError> {
    if raw.max_records == 0 {
        return Err(ConfigError::Semantic {
            field: "netdb.max_records",
            reason: "must be greater than zero",
        });
    }
    if raw.max_records > MAX_ALLOWED_NETDB_RECORDS {
        return Err(ConfigError::Semantic {
            field: "netdb.max_records",
            reason: "exceeds the bootstrap safety limit",
        });
    }
    if raw.max_encoded_bytes == 0 {
        return Err(ConfigError::Semantic {
            field: "netdb.max_encoded_bytes",
            reason: "must be greater than zero",
        });
    }
    if raw.max_encoded_bytes > MAX_ALLOWED_NETDB_ENCODED_BYTES {
        return Err(ConfigError::Semantic {
            field: "netdb.max_encoded_bytes",
            reason: "exceeds the bootstrap safety limit",
        });
    }
    if raw.min_router_infos > MAX_ALLOWED_BOOTSTRAP_RECORDS {
        return Err(ConfigError::Semantic {
            field: "netdb.min_router_infos",
            reason: "exceeds the bootstrap safety limit",
        });
    }
    if raw.min_floodfill_advertisers > raw.min_router_infos {
        return Err(ConfigError::Semantic {
            field: "netdb.min_floodfill_advertisers",
            reason: "must not exceed netdb.min_router_infos",
        });
    }
    if raw.routing_table_max_entries == 0 {
        return Err(ConfigError::Semantic {
            field: "netdb.routing_table_max_entries",
            reason: "must be greater than zero",
        });
    }
    if raw.routing_table_max_entries > MAX_ALLOWED_ROUTING_TABLE_ENTRIES {
        return Err(ConfigError::Semantic {
            field: "netdb.routing_table_max_entries",
            reason: "exceeds the routing table safety limit",
        });
    }
    if raw.routing_table_max_bucket_size == 0 {
        return Err(ConfigError::Semantic {
            field: "netdb.routing_table_max_bucket_size",
            reason: "must be greater than zero",
        });
    }
    if raw.routing_table_max_bucket_size > MAX_ALLOWED_ROUTING_TABLE_BUCKET_SIZE {
        return Err(ConfigError::Semantic {
            field: "netdb.routing_table_max_bucket_size",
            reason: "exceeds the routing table safety limit",
        });
    }
    if raw.exploration_max_peers == 0 {
        return Err(ConfigError::Semantic {
            field: "netdb.exploration_max_peers",
            reason: "must be greater than zero",
        });
    }
    if raw.exploration_max_peers > MAX_ALLOWED_EXPLORATION_PEERS {
        return Err(ConfigError::Semantic {
            field: "netdb.exploration_max_peers",
            reason: "exceeds the exploration safety limit",
        });
    }
    if raw.exploration_deadline_ms < MIN_EXPLORATION_DEADLINE_MS {
        return Err(ConfigError::Semantic {
            field: "netdb.exploration_deadline_ms",
            reason: "must be at least one second",
        });
    }
    if raw.exploration_deadline_ms > MAX_ALLOWED_EXPLORATION_DEADLINE_MS {
        return Err(ConfigError::Semantic {
            field: "netdb.exploration_deadline_ms",
            reason: "exceeds the exploration safety limit",
        });
    }
    if raw.exploration_enabled && !raw.routing_table_enabled {
        return Err(ConfigError::Semantic {
            field: "netdb.exploration_enabled",
            reason: "cannot be enabled while netdb.routing_table_enabled is false",
        });
    }
    if raw.participation_maintenance_period_ms < MIN_PARTICIPATION_MAINTENANCE_PERIOD_MS {
        return Err(ConfigError::Semantic {
            field: "netdb.participation_maintenance_period_ms",
            reason: "must be at least one second",
        });
    }
    if raw.participation_maintenance_period_ms > MAX_ALLOWED_PARTICIPATION_MAINTENANCE_PERIOD_MS {
        return Err(ConfigError::Semantic {
            field: "netdb.participation_maintenance_period_ms",
            reason: "exceeds the participation maintenance safety limit",
        });
    }
    let trial_local_destination = raw
        .trial_local_destination
        .as_ref()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let stream_probe_target =
        crate::stream_probe::parse_stream_probe_destination(&raw.stream_probe_destination)
            .map_err(|_| ConfigError::Semantic {
                field: "netdb.stream_probe_destination",
                reason: "must be a base32 or 52-character .b32.i2p host",
            })?;
    Ok(NetDbConfig {
        enabled: raw.enabled,
        max_records: raw.max_records as usize,
        max_encoded_bytes: raw.max_encoded_bytes as usize,
        min_router_infos: raw.min_router_infos as usize,
        min_floodfill_advertisers: raw.min_floodfill_advertisers as usize,
        routing_table_enabled: raw.routing_table_enabled,
        routing_table_max_entries: raw.routing_table_max_entries as usize,
        routing_table_max_bucket_size: raw.routing_table_max_bucket_size as usize,
        exploration_enabled: raw.exploration_enabled,
        exploration_max_peers: raw.exploration_max_peers as usize,
        exploration_deadline_ms: raw.exploration_deadline_ms,
        participation_maintenance_period_ms: raw.participation_maintenance_period_ms,
        trial_local_destination,
        stream_probe_target,
    })
}

fn normalize_floodfill(
    raw: &RawFloodfillConfig,
    ssu2: &Ssu2Config,
    ntcp2: &Ntcp2Config,
    netdb: &NetDbConfig,
) -> Result<FloodfillConfig, ConfigError> {
    let qualification_profile = match raw.qualification_profile.as_str() {
        "normal" => FloodfillQualificationProfile::Normal,
        "controlled_loopback" => FloodfillQualificationProfile::ControlledLoopback,
        _ => {
            return Err(ConfigError::Semantic {
                field: "floodfill.qualification_profile",
                reason: "must be normal or controlled_loopback",
            });
        }
    };
    if raw.enabled && ntcp2.qualification_profile == Ntcp2QualificationProfile::InitiatorOnly {
        return Err(ConfigError::Semantic {
            field: "floodfill.enabled",
            reason: "initiator_only does not grant a floodfill role",
        });
    }
    if qualification_profile == FloodfillQualificationProfile::ControlledLoopback {
        let ssu_endpoint = ssu2.bind_ipv4.or(ssu2.bind_ipv6);
        if !raw.enabled
            || !ssu2.enabled
            || ssu2.qualification_profile != Ssu2QualificationProfile::ControlledLoopback
            || ssu2.bind_ipv4.is_some() == ssu2.bind_ipv6.is_some()
            || ssu_endpoint.is_none_or(|ip| !ip.is_loopback())
            || ssu2.port < MIN_SSU2_SERVICE_PORT
            || !ntcp2.enabled
            || ntcp2.qualification_profile != Ntcp2QualificationProfile::ControlledLoopback
            || !ntcp2.bind_address.is_loopback()
            || ntcp2.listen_port < 1024
            || ssu_endpoint.is_some_and(|ip| ip.is_ipv4() != ntcp2.bind_address.is_ipv4())
        {
            return Err(ConfigError::Semantic {
                field: "floodfill.qualification_profile",
                reason: "controlled_loopback requires enabled floodfill, one fixed loopback SSU2 endpoint, and a fixed same-family controlled-loopback NTCP2 endpoint",
            });
        }
    }
    if raw.send_reply_token_probe
        && (!raw.enabled
            || qualification_profile != FloodfillQualificationProfile::ControlledLoopback)
    {
        return Err(ConfigError::Semantic {
            field: "floodfill.send_reply_token_probe",
            reason: "reply-token probe requires enabled controlled_loopback floodfill",
        });
    }
    if raw.send_initiator_lookup_probe
        && (!raw.enabled
            || qualification_profile != FloodfillQualificationProfile::ControlledLoopback)
    {
        return Err(ConfigError::Semantic {
            field: "floodfill.send_initiator_lookup_probe",
            reason: "initiator lookup probe requires enabled controlled_loopback floodfill",
        });
    }
    // Intent without the serving substrate is a configuration error,
    // not a silent no-op: the operator must enable the SSU2 socket the
    // floodfill role serves on and the NetDB it serves. Eligibility
    // itself is still evaluated at runtime and may keep the role
    // Disabled (for example on a loopback-only bind, which can never
    // present a publicly reachable address).
    if raw.enabled && !ssu2.enabled {
        return Err(ConfigError::Semantic {
            field: "floodfill.enabled",
            reason: "floodfill cannot be enabled while ssu2.enabled is false",
        });
    }
    if raw.enabled && !netdb.enabled {
        return Err(ConfigError::Semantic {
            field: "floodfill.enabled",
            reason: "floodfill cannot be enabled while netdb.enabled is false",
        });
    }
    // The lab store exchange. The set is bounded, exact, and refused
    // outside the lab profile. It also requires the service that *receives*,
    // because a set that names receivers must be able to be one -- otherwise
    // the exchange is one-way by construction and every publication it enables
    // is unanswerable.
    if raw.lab_peers.len() > MAX_FLOODFILL_LAB_PEERS {
        return Err(ConfigError::Semantic {
            field: "floodfill.lab_peers",
            reason: "names more peers than the four-peer ceiling",
        });
    }
    if !raw.lab_peers.is_empty() {
        if ssu2.qualification_profile != Ssu2QualificationProfile::PrivateLan {
            return Err(ConfigError::Semantic {
                field: "floodfill.lab_peers",
                reason: "the lab store exchange requires the private_lan_qualification SSU2 profile",
            });
        }
        if !raw.enabled {
            return Err(ConfigError::Semantic {
                field: "floodfill.lab_peers",
                reason: "the lab store exchange requires floodfill.enabled, so that a listed peer can be answered",
            });
        }
    }
    let mut lab_peers: Vec<[u8; 32]> = Vec::with_capacity(raw.lab_peers.len());
    for entry in &raw.lab_peers {
        let Some(hash) = decode_lower_hex_router_hash(entry) else {
            return Err(ConfigError::Semantic {
                field: "floodfill.lab_peers",
                reason: "each entry must be a 64-character lower-case hex router hash",
            });
        };
        if lab_peers.contains(&hash) {
            return Err(ConfigError::Semantic {
                field: "floodfill.lab_peers",
                reason: "lists the same router hash twice",
            });
        }
        lab_peers.push(hash);
    }
    Ok(FloodfillConfig {
        enabled: raw.enabled,
        qualification_profile,
        send_reply_token_probe: raw.send_reply_token_probe,
        send_initiator_lookup_probe: raw.send_initiator_lookup_probe,
        lab_peers,
    })
}

/// Decodes one lower-case hex router hash.
///
/// Upper-case hex is refused rather than accepted leniently: every other
/// identity string this configuration accepts is lower-case, and accepting
/// both spellings would make two configurations that differ only in case look
/// distinct while naming one peer.
fn decode_lower_hex_router_hash(entry: &str) -> Option<[u8; 32]> {
    let bytes = entry.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut hash = [0u8; 32];
    for (index, pair) in bytes.chunks_exact(2).enumerate() {
        let high = lower_hex_value(pair[0])?;
        let low = lower_hex_value(pair[1])?;
        hash[index] = (high << 4) | low;
    }
    Some(hash)
}

/// Returns the value of one lower-case hex digit.
const fn lower_hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

fn normalize_bandwidth(
    raw: &RawBandwidthConfig,
    ssu2: &Ssu2Config,
) -> Result<BandwidthConfig, ConfigError> {
    let burst_bytes = usize::try_from(raw.burst_bytes).map_err(|_| ConfigError::Semantic {
        field: "bandwidth.burst_bytes",
        reason: "does not fit this host",
    })?;
    if burst_bytes == 0 || burst_bytes > i2pr_runtime::MAX_BANDWIDTH_BURST_BYTES {
        return Err(ConfigError::Semantic {
            field: "bandwidth.burst_bytes",
            reason: "must be between 1 byte and the 4 MiB ceiling",
        });
    }
    if raw.max_pending_requests == 0
        || raw.max_pending_requests > i2pr_runtime::MAX_BANDWIDTH_PENDING_REQUESTS
        || raw.max_pending_per_peer == 0
        || raw.max_pending_per_peer > raw.max_pending_requests
    {
        return Err(ConfigError::Semantic {
            field: "bandwidth.max_pending_requests",
            reason: "queue limits must be positive, bounded, and per-peer <= global",
        });
    }
    if !raw.enabled {
        if raw.inbound_bytes_per_second != 0
            || raw.outbound_bytes_per_second != 0
            || raw.share_percent != 0
        {
            return Err(ConfigError::Semantic {
                field: "bandwidth.enabled",
                reason: "must be true when byte rates or share are configured",
            });
        }
        return Ok(BandwidthConfig {
            enabled: false,
            inbound_bytes_per_second: 0,
            outbound_bytes_per_second: 0,
            share_percent: 0,
            control_reserve_percent: 0,
            burst_bytes,
            max_pending_requests: raw.max_pending_requests,
            max_pending_per_peer: raw.max_pending_per_peer,
        });
    }
    if !ssu2.enabled {
        return Err(ConfigError::Semantic {
            field: "bandwidth.enabled",
            reason: "requires an active runtime transport owner (SSU2 is currently the only normal-daemon owner)",
        });
    }
    if raw.inbound_bytes_per_second == 0 || raw.outbound_bytes_per_second == 0 {
        return Err(ConfigError::Semantic {
            field: "bandwidth",
            reason: "enabled policy requires positive inbound and outbound byte rates",
        });
    }
    if raw.inbound_bytes_per_second > i2pr_runtime::MAX_BANDWIDTH_BYTES_PER_SECOND
        || raw.outbound_bytes_per_second > i2pr_runtime::MAX_BANDWIDTH_BYTES_PER_SECOND
    {
        return Err(ConfigError::Semantic {
            field: "bandwidth",
            reason: "inbound and outbound rates must be at most 10 GiB/s",
        });
    }
    if raw.share_percent > 100 {
        return Err(ConfigError::Semantic {
            field: "bandwidth.share_percent",
            reason: "must be between 0 and 100",
        });
    }
    if !(1..=50).contains(&raw.control_reserve_percent) {
        return Err(ConfigError::Semantic {
            field: "bandwidth.control_reserve_percent",
            reason: "must reserve between 1 and 50 percent of the burst for control traffic",
        });
    }
    let governor = i2pr_runtime::BandwidthGovernorConfig {
        inbound_bytes_per_second: raw.inbound_bytes_per_second,
        outbound_bytes_per_second: raw.outbound_bytes_per_second,
        burst_bytes,
        control_reserve_percent: raw.control_reserve_percent,
        max_pending_requests: raw.max_pending_requests,
        max_pending_per_peer: raw.max_pending_per_peer,
    };
    governor.validate().map_err(|_| ConfigError::Semantic {
        field: "bandwidth",
        reason: "rate governor limits are outside the supported bounds",
    })?;
    Ok(BandwidthConfig {
        enabled: true,
        inbound_bytes_per_second: raw.inbound_bytes_per_second,
        outbound_bytes_per_second: raw.outbound_bytes_per_second,
        share_percent: raw.share_percent,
        control_reserve_percent: raw.control_reserve_percent,
        burst_bytes,
        max_pending_requests: raw.max_pending_requests,
        max_pending_per_peer: raw.max_pending_per_peer,
    })
}

/// Normalizes the transit participation posture.
///
/// The posture is validated **before** any owner or listener is constructed,
/// and every bound is a named constant:
///
/// - `share_limit` is a percentage of the enforced bandwidth share, so it is
///   `1..=`[`MAX_TRANSIT_SHARE_LIMIT_PERCENT`];
/// - `participating_tunnels` is `1..=`[`MAX_TRANSIT_PARTICIPATING_TUNNELS`];
/// - `peer_participation_cap` is `1..=`[`MAX_TRANSIT_PEER_PARTICIPATION_CAP`]
///   and may not exceed `participating_tunnels`, because a per-peer cap
///   larger than the router-wide cap is a contradiction rather than a
///   looser policy;
/// - `participation = true` requires an **enabled** bandwidth policy. The
///   share limit is enforced against the governor's permitted share; without
///   a governor the limit could not be enforced and would be advisory, which
///   the plan forbids. That is a configuration error, not a silent no-op.
fn normalize_transit(
    raw: &RawTransitConfig,
    bandwidth: &BandwidthConfig,
) -> Result<TransitConfig, ConfigError> {
    if raw.share_limit == 0 || raw.share_limit > MAX_TRANSIT_SHARE_LIMIT_PERCENT {
        return Err(ConfigError::Semantic {
            field: "transit.share_limit",
            reason: "must be between 1 and 100 percent of the enforced share",
        });
    }
    if raw.participating_tunnels == 0
        || raw.participating_tunnels > MAX_TRANSIT_PARTICIPATING_TUNNELS
    {
        return Err(ConfigError::Semantic {
            field: "transit.participating_tunnels",
            reason: "must be between 1 and the bounded participating-tunnel ceiling",
        });
    }
    if raw.peer_participation_cap == 0
        || raw.peer_participation_cap > MAX_TRANSIT_PEER_PARTICIPATION_CAP
        || raw.peer_participation_cap > raw.participating_tunnels
    {
        return Err(ConfigError::Semantic {
            field: "transit.peer_participation_cap",
            reason: "must be between 1, the bounded per-peer ceiling, and the participating-tunnel count",
        });
    }
    if raw.participation && !bandwidth.enabled {
        return Err(ConfigError::Semantic {
            field: "transit.participation",
            reason: "requires an enabled bandwidth policy: the share limit is enforced against the governor's permitted share and would otherwise be advisory",
        });
    }
    Ok(TransitConfig {
        participation: raw.participation,
        share_limit: raw.share_limit,
        participating_tunnels: raw.participating_tunnels,
        peer_participation_cap: raw.peer_participation_cap,
    })
}

/// Normalizes the exploratory build posture.
///
/// The posture has exactly one switch and one bound-free value: whether the
/// operator opted this router into building exploratory tunnels. There is
/// deliberately **no** count knob — the number of exploratory pairs the
/// router maintains is bounded by the coordinator's own pool and by Plan
/// 504's `MAX_LIVENESS_PAIRS`, so a configuration key that could disagree
/// with those ceilings would be a second source of truth rather than a
/// limit.
fn normalize_exploratory(raw: &RawExploratoryConfig) -> ExploratoryConfig {
    ExploratoryConfig { builds: raw.builds }
}

fn normalize_reseed(
    raw: &RawReseedConfig,
    netdb: &NetDbConfig,
) -> Result<ReseedConfig, ConfigError> {
    if raw.max_sources == 0 {
        return Err(ConfigError::Semantic {
            field: "reseed.max_sources",
            reason: "must be greater than zero",
        });
    }
    if raw.max_sources > MAX_ALLOWED_RESEED_SOURCES {
        return Err(ConfigError::Semantic {
            field: "reseed.max_sources",
            reason: "exceeds the bootstrap safety limit",
        });
    }
    if raw.max_su3_bytes == 0 {
        return Err(ConfigError::Semantic {
            field: "reseed.max_su3_bytes",
            reason: "must be greater than zero",
        });
    }
    if raw.max_su3_bytes > MAX_ALLOWED_RESEED_BYTES {
        return Err(ConfigError::Semantic {
            field: "reseed.max_su3_bytes",
            reason: "exceeds the bootstrap safety limit",
        });
    }
    if raw.enabled && !netdb.enabled {
        return Err(ConfigError::Semantic {
            field: "reseed.enabled",
            reason: "reseed cannot be enabled while netdb.enabled is false",
        });
    }
    if raw.sources.len() > raw.max_sources {
        return Err(ConfigError::Semantic {
            field: "reseed.sources",
            reason: "exceeds reseed.max_sources",
        });
    }
    let mut sources = Vec::with_capacity(raw.sources.len());
    let mut online_authorities = std::collections::BTreeSet::new();
    let mut signer_ids = std::collections::BTreeSet::new();
    for raw_source in &raw.sources {
        if raw_source.signer_id.is_empty() {
            return Err(ConfigError::Semantic {
                field: "reseed.sources",
                reason: "signer identifier must not be empty",
            });
        }
        if raw_source.signer_id.len() > 256 {
            return Err(ConfigError::Semantic {
                field: "reseed.sources",
                reason: "signer identifier exceeds 256 bytes",
            });
        }
        if !signer_ids.insert(raw_source.signer_id.to_ascii_lowercase()) {
            return Err(ConfigError::Semantic {
                field: "reseed.sources.signer_id",
                reason: "signer identifiers must be unique",
            });
        }
        if raw_source.certificate_path.is_empty() {
            return Err(ConfigError::Semantic {
                field: "reseed.sources",
                reason: "certificate path must not be empty",
            });
        }
        let url = if raw_source.url.is_empty() {
            None
        } else {
            let authority = validate_reseed_url(&raw_source.url).map_err(|_| {
                ConfigError::Semantic {
                    field: "reseed.sources.url",
                    reason: "must be an HTTPS i2pseeds.su3 URL with netid=2 and no credentials or fragment",
                }
            })?;
            let host = if authority.starts_with('[') {
                authority
                    .split_once(']')
                    .map(|(host, _)| host)
                    .ok_or(ConfigError::Semantic {
                        field: "reseed.sources.url",
                        reason: "HTTPS authority is invalid",
                    })?
            } else if let Some((host, port)) = authority.rsplit_once(':')
                && port.bytes().all(|byte| byte.is_ascii_digit())
            {
                host
            } else {
                authority
            };
            online_authorities.insert(host.to_ascii_lowercase());
            Some(raw_source.url.clone())
        };
        let path = PathBuf::from(&raw_source.certificate_path);
        let tls_root_path = (!raw_source.tls_root_path.is_empty())
            .then(|| PathBuf::from(&raw_source.tls_root_path));
        sources.push(ReseedSourceConfig {
            url,
            signer_id: raw_source.signer_id.clone(),
            certificate_path: path,
            tls_root_path,
        });
    }
    if !online_authorities.is_empty() && online_authorities.len() < 2 {
        return Err(ConfigError::Semantic {
            field: "reseed.sources",
            reason: "online reseed requires at least two independent HTTPS authorities",
        });
    }
    Ok(ReseedConfig {
        enabled: raw.enabled,
        max_sources: raw.max_sources,
        max_su3_bytes: raw.max_su3_bytes as usize,
        sources,
    })
}

fn validate_reseed_url(url: &str) -> Result<&str, ()> {
    let rest = url.strip_prefix("https://").ok_or(())?;
    if rest.is_empty() || rest.contains('#') || rest.contains('@') || !rest.is_ascii() {
        return Err(());
    }
    let (authority, target) = rest.split_once('/').map_or((rest, "/"), |(a, p)| (a, p));
    let Some((path, query)) = target.split_once('?') else {
        return Err(());
    };
    if authority.is_empty()
        || authority
            .bytes()
            .any(|byte| matches!(byte, b'?' | b'#' | b'@'))
        || authority.bytes().any(|byte| byte <= 0x20 || byte == 0x7f)
        || target.contains('@')
        || path.rsplit('/').next() != Some("i2pseeds.su3")
        || query != "netid=2"
    {
        return Err(());
    }
    Ok(authority)
}

fn normalize_news(raw: &RawNewsConfig) -> Result<NewsConfig, ConfigError> {
    if raw.max_su3_bytes == 0 || raw.max_su3_bytes > default_news_max_su3_bytes() {
        return Err(ConfigError::Semantic {
            field: "news.max_su3_bytes",
            reason: "must be between 1 byte and the 8 MiB NEWS ceiling",
        });
    }
    if !(60..=7 * 24 * 60 * 60).contains(&raw.refresh_interval_secs) {
        return Err(ConfigError::Semantic {
            field: "news.refresh_interval_secs",
            reason: "must be between 60 seconds and 7 days",
        });
    }
    let proxy_host = raw
        .proxy_host
        .parse::<IpAddr>()
        .map_err(|_| ConfigError::Semantic {
            field: "news.proxy_host",
            reason: "must be a loopback IP address",
        })?;
    if !proxy_host.is_loopback() || raw.proxy_port == 0 {
        return Err(ConfigError::Semantic {
            field: "news.proxy_host",
            reason: "the configured proxy must have a loopback address and nonzero port",
        });
    }
    let source_url = if raw.source_url.is_empty() {
        None
    } else {
        i2pr_addressbook::validate_subscription_url(&raw.source_url).map_err(|_| {
            ConfigError::Semantic {
                field: "news.source_url",
                reason: "must be a bounded HTTP(S) URL on an .i2p host",
            }
        })?;
        Some(raw.source_url.clone())
    };
    let signer_id = if raw.signer_id.is_empty() {
        None
    } else if raw.signer_id.len() > i2pr_su3::MAX_SIGNER_ID_BYTES
        || raw
            .signer_id
            .bytes()
            .any(|byte| byte == 0 || byte.is_ascii_control())
    {
        return Err(ConfigError::Semantic {
            field: "news.signer_id",
            reason: "must be a bounded printable signer identifier",
        });
    } else {
        Some(raw.signer_id.clone())
    };
    let certificate_path = if raw.certificate_path.is_empty() {
        None
    } else {
        Some(PathBuf::from(&raw.certificate_path))
    };
    if raw.enabled && (source_url.is_none() || signer_id.is_none() || certificate_path.is_none()) {
        return Err(ConfigError::Semantic {
            field: "news",
            reason: "enabled NEWS requires source_url, signer_id, and certificate_path",
        });
    }
    Ok(NewsConfig {
        enabled: raw.enabled,
        source_url,
        signer_id,
        certificate_path,
        proxy_host,
        proxy_port: raw.proxy_port,
        max_su3_bytes: raw.max_su3_bytes as usize,
        refresh_interval: Duration::from_secs(raw.refresh_interval_secs),
    })
}

/// A TOML decode failure whose rendered form never carries source content.
///
/// # Why this type exists
///
/// `toml::de::Error`'s own `Display` renders the **offending source line**:
/// `toml-1.1.6/src/de/error.rs` writes `line_num | ` followed by the whole
/// `content` of that line. Its `message()` is not a safe substitute either — a
/// `deny_unknown_fields` rejection embeds the rejected key *and* its value
/// (a `deny_unknown_fields` rejection renders the rejected key *and* its value).
///
/// So redaction cannot be a filter over the upstream message. This type keeps
/// only the diagnostic position, computed from the byte span, and drops the
/// content. An operator still learns **which line failed**; they do not learn
/// what was on it.
///
/// The underlying error is retained and returned by `Error::source`, so a caller
/// that legitimately needs the full text can still reach it. That is a
/// deliberate trade: the only current render path is `eprintln!("error: {e}")`
/// in `main.rs`, which formats the top-level `Display` and does **not** walk the
/// source chain. `scripts/check-config-secret-hygiene.sh` asserts that no
/// chain-walking printer (`{:#}`, `anyhow`, `+`) is added to this path.
pub struct RedactedTomlError {
    /// Line number, 1-based, when the span could be resolved.
    line: Option<usize>,
    /// Column number, 1-based, when the span could be resolved.
    column: Option<usize>,
    /// Retained only for `Error::source`; never rendered by this type.
    source: toml::de::Error,
}

impl RedactedTomlError {
    /// Wraps `error`, resolving its byte span to a line/column pair.
    ///
    /// `contents` is the exact source that was decoded; it is used only to
    /// count newlines and is never retained.
    pub fn new(error: toml::de::Error, contents: &str) -> Self {
        let (line, column) = match error.span() {
            Some(span) => position_of(contents, span.start),
            None => (None, None),
        };
        Self {
            line,
            column,
            source: error,
        }
    }

    /// Line the failure was anchored at, when known.
    pub const fn line(&self) -> Option<usize> {
        self.line
    }

    /// Column the failure was anchored at, when known.
    pub const fn column(&self) -> Option<usize> {
        self.column
    }
}

/// Resolves a byte offset to a 1-based `(line, column)` pair.
fn position_of(contents: &str, offset: usize) -> (Option<usize>, Option<usize>) {
    if offset > contents.len() {
        return (None, None);
    }
    let before = &contents.as_bytes()[..offset];
    let line = before.iter().filter(|b| **b == b'\n').count() + 1;
    let column = match before.iter().rposition(|b| *b == b'\n') {
        Some(index) => offset - index,
        None => offset + 1,
    };
    (Some(line), Some(column))
}

impl std::fmt::Display for RedactedTomlError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.line, self.column) {
            (Some(line), Some(column)) => write!(
                formatter,
                "TOML parse error at line {line}, column {column}"
            )?,
            _ => formatter.write_str("TOML parse error")?,
        }
        formatter.write_str(" [source content redacted]")
    }
}

impl std::fmt::Debug for RedactedTomlError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, formatter)
    }
}

impl std::error::Error for RedactedTomlError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// The secret-file permission decision, deliberately independent of platform.
///
/// # Why this is not inline in the `cfg` branches
///
/// Reading a mode is platform-specific, but the *decision* is not. Keeping the
/// decision here means both outcomes — including the "no mode available" refusal
/// — are testable on any host, instead of the non-POSIX branch being dead code
/// that a Linux CI run can never execute. A `cfg`-gated row that cannot run on
/// the host is a row that has never failed, which is a comment, not a test.
///
/// `mode` is `None` exactly when the platform exposes no POSIX mode to check.
pub fn secret_file_permission_verdict(path: &Path, mode: Option<u32>) -> Result<(), ConfigError> {
    match mode {
        None => Err(ConfigError::InsecureConfigPermissionsUnsupported {
            path: path.to_path_buf(),
        }),
        Some(mode) if mode & 0o077 != 0 => Err(ConfigError::InsecureConfigPermissions {
            path: path.to_path_buf(),
            mode,
        }),
        Some(_) => Ok(()),
    }
}

/// Rejects a configuration file that holds a password but is readable by
/// group or other.
///
/// Uses the same `& 0o077` idiom already enforced for every other secret file
/// in the tree (`i2pr-storage/src/lib.rs:1083`,
/// `i2pr-daemon/src/i2pcontrol_tunnels.rs:1022`). The config was the one
/// secret-bearing file with no gate.
#[cfg(unix)]
fn check_secret_file_permissions(path: &Path) -> Result<(), super::error::DaemonError> {
    use std::os::unix::fs::PermissionsExt;

    let metadata =
        fs::metadata(path).map_err(|source| super::error::DaemonError::ConfigUnavailable {
            path: path.to_path_buf(),
            source,
        })?;
    let mode = metadata.permissions().mode() & 0o7777;
    secret_file_permission_verdict(path, Some(mode)).map_err(super::error::DaemonError::from)
}

/// Non-POSIX platforms have no mode to check, and *silently passing* is
/// forbidden. So a password-bearing config is refused outright there, naming the
/// file, rather than accepted on the assumption that an unexamined platform is
/// safe.
///
/// This is a real behaviour change on Windows: enabling `[i2pcontrol]` with a
/// password now requires the secret to move out of the config (see
/// `outbound_secret.rs` for the sealing mechanism) or the platform gate to be
/// designed. It is recorded as such in the closure record.
#[cfg(not(unix))]
fn check_secret_file_permissions(path: &Path) -> Result<(), super::error::DaemonError> {
    secret_file_permission_verdict(path, None).map_err(super::error::DaemonError::from)
}

/// Configuration parse and semantic-validation failures.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// TOML syntax or schema decoding failed.
    ///
    /// The rendered form is position-only; see [`RedactedTomlError`].
    #[error("configuration parse failed: {0}")]
    Parse(#[source] RedactedTomlError),
    /// The file used a schema version not understood by this binary.
    #[error("unsupported schema_version {actual}; expected {CURRENT_SCHEMA_VERSION}")]
    UnsupportedSchemaVersion { actual: u64 },
    /// A decoded field violated a semantic invariant.
    #[error("invalid {field}: {reason}")]
    Semantic {
        /// Dot-separated configuration field.
        field: &'static str,
        /// Bounded reason suitable for human diagnostics.
        reason: &'static str,
    },
    /// The file holds a password but is readable by group or other.
    ///
    /// Carries the **path** (not a secret) and the observed mode, so the
    /// operator is told what to fix without any file content being echoed.
    #[error(
        "configuration file {path} holds a password and is group- or world-readable \
         (mode {mode:o}); expected 0600"
    )]
    InsecureConfigPermissions {
        /// The offending configuration file.
        path: PathBuf,
        /// Observed POSIX permission bits.
        mode: u32,
    },
    /// The file holds a password on a platform with no POSIX mode to check.
    ///
    /// Recorded rather than silently passing: refusing is the only direction
    /// that cannot be mistaken for a check that succeeded.
    #[error(
        "configuration file {path} holds a password but this platform exposes no POSIX \
         file mode to check; refusing to accept a secret-bearing configuration without a \
         permission gate"
    )]
    InsecureConfigPermissionsUnsupported {
        /// The offending configuration file.
        path: PathBuf,
    },
}

impl ConfigError {
    /// Maps the failure to the stable daemon exit-code category.
    pub const fn exit_code(&self) -> super::error::ExitCode {
        match self {
            Self::Parse(_) | Self::UnsupportedSchemaVersion { .. } => {
                super::error::ExitCode::ConfigParse
            }
            Self::Semantic { .. } | Self::InsecureConfigPermissions { .. } => {
                super::error::ExitCode::ConfigSemantic
            }
            Self::InsecureConfigPermissionsUnsupported { .. } => {
                super::error::ExitCode::ConfigSemantic
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    const VALID: &str = r#"
schema_version = 1

[router]
data_dir = "./state"
profile = "balanced"

[logging]
filter = "info"
format = "text"

[limits]
max_tasks = 16
max_buffered_bytes = 67108864

[network]
bind_address = "127.0.0.1"
listen_port = 9150
network_id = 2

[transport.ntcp2]
enabled = false
connect_timeout_ms = 5000
handshake_timeout_ms = 30000
read_idle_timeout_ms = 120000
write_timeout_ms = 30000
queue_wait_timeout_ms = 5000
drain_timeout_ms = 5000
max_active_links = 128
max_replay_entries = 256
ipv4_prefix = 24
ipv6_prefix = 64
"#;

    const MINIMAL: &str = r#"
schema_version = 1

[router]
data_dir = "./state"
"#;

    #[test]
    fn valid_config_normalizes_without_creating_data_dir() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("valid defaults");
        assert_eq!(config.limits.max_tasks, DEFAULT_MAX_TASKS);
        assert_eq!(config.logging.format, LogFormat::Text);
        assert_eq!(config.sam_product_mode, SamProductMode::RouterNetwork);
        assert!(!path.exists());
    }

    #[test]
    fn sam_local_only_product_requires_explicit_profile() {
        let config = Config::parse(&format!(
            "{MINIMAL}\n[sam]\nproduct_mode = \"local-only\"\n"
        ))
        .expect("explicit local-only qualification profile");
        assert_eq!(config.sam_product_mode, SamProductMode::LocalOnly);
    }

    #[test]
    fn bandwidth_is_disabled_by_default_and_requires_explicit_bounded_policy() {
        let default = Config::parse(MINIMAL).expect("default config");
        assert!(!default.bandwidth.enabled);
        assert_eq!(default.bandwidth.share_percent, 0);
        assert_eq!(default.bandwidth.control_reserve_percent, 0);

        let configured = format!(
            "{MINIMAL}\n[ssu2]\nenabled = true\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = 131072\noutbound_bytes_per_second = 262144\nshare_percent = 50\n"
        );
        let parsed = Config::parse(&configured).expect("valid explicit limits");
        assert!(parsed.bandwidth.enabled);
        assert_eq!(parsed.bandwidth.inbound_bytes_per_second, 131_072);
        assert_eq!(parsed.bandwidth.share_percent, 50);
        assert_eq!(parsed.bandwidth.control_reserve_percent, 10);
    }

    #[test]
    fn bandwidth_default_burst_fits_ntcp2_frame_above_default_reserve() {
        let configured = format!(
            "{MINIMAL}\n[ssu2]\nenabled = true\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = 131072\noutbound_bytes_per_second = 262144\nshare_percent = 50\n"
        );
        let parsed = Config::parse(&configured).expect("valid explicit limits");
        assert_eq!(parsed.bandwidth.control_reserve_percent, 10);
        // Branch (a): ceil(65_537 * 100 / (100 - 10)) = 72_819.
        assert_eq!(parsed.bandwidth.burst_bytes, 72_819);
        let governor =
            i2pr_runtime::BandwidthGovernor::new(i2pr_runtime::BandwidthGovernorConfig {
                inbound_bytes_per_second: 131_072,
                outbound_bytes_per_second: 262_144,
                burst_bytes: parsed.bandwidth.burst_bytes,
                control_reserve_percent: parsed.bandwidth.control_reserve_percent,
                max_pending_requests: 8,
                max_pending_per_peer: 2,
            })
            .expect("default policy is a valid governor");
        assert!(
            i2pr_runtime::Ntcp2RuntimeService::new_with_bandwidth(
                i2pr_runtime::Ntcp2RuntimeConfig::default(),
                Some(governor),
            )
            .is_ok(),
            "default burst must construct the NTCP2 owner"
        );
        let just_below =
            i2pr_runtime::BandwidthGovernor::new(i2pr_runtime::BandwidthGovernorConfig {
                inbound_bytes_per_second: 131_072,
                outbound_bytes_per_second: 262_144,
                burst_bytes: 72_819 - 1,
                control_reserve_percent: 10,
                max_pending_requests: 8,
                max_pending_per_peer: 2,
            })
            .expect("one byte below default is still a valid governor");
        assert!(matches!(
            i2pr_runtime::Ntcp2RuntimeService::new_with_bandwidth(
                i2pr_runtime::Ntcp2RuntimeConfig::default(),
                Some(just_below),
            ),
            Err(i2pr_runtime::Ntcp2RuntimeConfigError::BandwidthBurstTooSmall { minimum: 72_819 })
        ));
    }

    #[test]
    fn bandwidth_explicit_small_burst_keeps_fail_closed_semantics() {
        let configured = format!(
            "{MINIMAL}\n[ssu2]\nenabled = true\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = 131072\noutbound_bytes_per_second = 262144\nshare_percent = 50\nburst_bytes = 65536\n"
        );
        let parsed = Config::parse(&configured).expect("explicit burst parses");
        // Exact configured semantics preserved: no silent clamp to the minimum.
        assert_eq!(parsed.bandwidth.burst_bytes, 65_536);
        let governor =
            i2pr_runtime::BandwidthGovernor::new(i2pr_runtime::BandwidthGovernorConfig {
                inbound_bytes_per_second: 131_072,
                outbound_bytes_per_second: 262_144,
                burst_bytes: parsed.bandwidth.burst_bytes,
                control_reserve_percent: parsed.bandwidth.control_reserve_percent,
                max_pending_requests: 8,
                max_pending_per_peer: 2,
            })
            .expect("explicit small burst is still a valid governor");
        assert!(matches!(
            i2pr_runtime::Ntcp2RuntimeService::new_with_bandwidth(
                i2pr_runtime::Ntcp2RuntimeConfig::default(),
                Some(governor),
            ),
            Err(i2pr_runtime::Ntcp2RuntimeConfigError::BandwidthBurstTooSmall { minimum: 72_819 })
        ));
    }

    #[test]
    fn bandwidth_rejects_incomplete_rates_share_and_unbounded_queues() {
        let missing_rate = format!(
            "{MINIMAL}\n[ssu2]\nenabled = true\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = 1024\nshare_percent = 10\n"
        );
        assert!(matches!(
            Config::parse(&missing_rate),
            Err(ConfigError::Semantic {
                field: "bandwidth",
                ..
            })
        ));

        let excessive_share = format!(
            "{MINIMAL}\n[ssu2]\nenabled = true\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = 1024\noutbound_bytes_per_second = 1024\nshare_percent = 101\n"
        );
        assert!(matches!(
            Config::parse(&excessive_share),
            Err(ConfigError::Semantic {
                field: "bandwidth.share_percent",
                ..
            })
        ));

        let excessive_queue = format!("{MINIMAL}\n[bandwidth]\nmax_pending_requests = 20000\n");
        assert!(matches!(
            Config::parse(&excessive_queue),
            Err(ConfigError::Semantic {
                field: "bandwidth.max_pending_requests",
                ..
            })
        ));

        let unowned = format!(
            "{MINIMAL}\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = 1024\noutbound_bytes_per_second = 1024\nshare_percent = 10\n"
        );
        assert!(matches!(
            Config::parse(&unowned),
            Err(ConfigError::Semantic {
                field: "bandwidth.enabled",
                ..
            })
        ));

        let excessive_rate = format!(
            "{MINIMAL}\n[ssu2]\nenabled = true\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = 1099511627777\noutbound_bytes_per_second = 1024\nshare_percent = 10\n"
        );
        assert!(matches!(
            Config::parse(&excessive_rate),
            Err(ConfigError::Semantic {
                field: "bandwidth",
                ..
            })
        ));

        let missing_control_reserve = format!(
            "{MINIMAL}\n[ssu2]\nenabled = true\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = 1024\noutbound_bytes_per_second = 1024\nshare_percent = 10\ncontrol_reserve_percent = 0\n"
        );
        assert!(matches!(
            Config::parse(&missing_control_reserve),
            Err(ConfigError::Semantic {
                field: "bandwidth.control_reserve_percent",
                ..
            })
        ));
    }

    /// The default posture does not participate, and the
    /// defaults are the documented bounded ones.
    #[test]
    fn transit_participation_is_disabled_by_default_with_bounded_defaults() {
        let default = Config::parse(MINIMAL).expect("default config");
        assert!(!default.transit.participation);
        assert_eq!(default.transit.share_limit, DEFAULT_TRANSIT_SHARE_LIMIT);
        assert_eq!(
            default.transit.participating_tunnels,
            DEFAULT_TRANSIT_PARTICIPATING_TUNNELS
        );
        assert_eq!(
            default.transit.peer_participation_cap,
            DEFAULT_TRANSIT_PEER_PARTICIPATION_CAP
        );
    }

    /// An explicit opt-in is accepted and normalized.
    #[test]
    fn transit_participation_accepts_an_explicit_bounded_opt_in() {
        let configured = format!(
            "{MINIMAL}\n[ssu2]\nenabled = true\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = 131072\noutbound_bytes_per_second = 262144\nshare_percent = 50\n[transit]\nparticipation = true\nshare_limit = 25\nparticipating_tunnels = 4\npeer_participation_cap = 2\n"
        );
        let parsed = Config::parse(&configured).expect("valid transit posture");
        assert!(parsed.transit.participation);
        assert_eq!(parsed.transit.share_limit, 25);
        assert_eq!(parsed.transit.participating_tunnels, 4);
        assert_eq!(parsed.transit.peer_participation_cap, 2);
    }

    /// An opt-in without an enforced bandwidth policy is a
    /// configuration error, because the share limit could not be enforced.
    #[test]
    fn transit_participation_requires_an_enabled_bandwidth_policy() {
        let without_governor = format!("{MINIMAL}\n[transit]\nparticipation = true\n");
        assert!(matches!(
            Config::parse(&without_governor),
            Err(ConfigError::Semantic {
                field: "transit.participation",
                ..
            })
        ));

        let disabled_governor =
            format!("{MINIMAL}\n[bandwidth]\nenabled = false\n[transit]\nparticipation = true\n");
        assert!(matches!(
            Config::parse(&disabled_governor),
            Err(ConfigError::Semantic {
                field: "transit.participation",
                ..
            })
        ));
    }

    /// Every limit is bounded, and the per-peer cap may not
    /// exceed the router-wide cap.
    #[test]
    fn transit_participation_rejects_unbounded_or_contradictory_limits() {
        let base = format!(
            "{MINIMAL}\n[ssu2]\nenabled = true\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = 1024\noutbound_bytes_per_second = 1024\nshare_percent = 10\n"
        );
        let zero_share = format!("{base}[transit]\nshare_limit = 0\n");
        assert!(matches!(
            Config::parse(&zero_share),
            Err(ConfigError::Semantic {
                field: "transit.share_limit",
                ..
            })
        ));

        let excessive_share = format!("{base}[transit]\nshare_limit = 101\n");
        assert!(matches!(
            Config::parse(&excessive_share),
            Err(ConfigError::Semantic {
                field: "transit.share_limit",
                ..
            })
        ));

        let zero_tunnels = format!("{base}[transit]\nparticipating_tunnels = 0\n");
        assert!(matches!(
            Config::parse(&zero_tunnels),
            Err(ConfigError::Semantic {
                field: "transit.participating_tunnels",
                ..
            })
        ));

        let excessive_tunnels = format!("{base}[transit]\nparticipating_tunnels = 33\n");
        assert!(matches!(
            Config::parse(&excessive_tunnels),
            Err(ConfigError::Semantic {
                field: "transit.participating_tunnels",
                ..
            })
        ));

        let excessive_peer_cap = format!("{base}[transit]\npeer_participation_cap = 9\n");
        assert!(matches!(
            Config::parse(&excessive_peer_cap),
            Err(ConfigError::Semantic {
                field: "transit.peer_participation_cap",
                ..
            })
        ));

        let contradictory_peer_cap =
            format!("{base}[transit]\nparticipating_tunnels = 2\npeer_participation_cap = 3\n");
        assert!(matches!(
            Config::parse(&contradictory_peer_cap),
            Err(ConfigError::Semantic {
                field: "transit.peer_participation_cap",
                ..
            })
        ));
    }

    /// The section is strict like every other section.
    #[test]
    fn transit_section_rejects_unknown_keys() {
        let unknown = format!("{MINIMAL}\n[transit]\nadvertise = true\n");
        assert!(matches!(
            Config::parse(&unknown),
            Err(ConfigError::Parse(_))
        ));
    }

    /// The exploratory build posture is **off by default**, so a
    /// router that has never set it builds no exploratory tunnel.
    #[test]
    fn exploratory_builds_are_disabled_by_default() {
        let default = Config::parse(MINIMAL).expect("default config");
        assert!(!default.exploratory.builds);
    }

    /// An explicit opt-in is accepted and normalized.
    #[test]
    fn exploratory_builds_accept_an_explicit_opt_in() {
        let configured = format!("{MINIMAL}\n[exploratory]\nbuilds = true\n");
        let parsed = Config::parse(&configured).expect("valid exploratory posture");
        assert!(parsed.exploratory.builds);
    }

    /// The section is strict, so a key that looks like an
    /// advertisement is refused rather than ignored.
    #[test]
    fn exploratory_section_rejects_unknown_keys() {
        let unknown = format!("{MINIMAL}\n[exploratory]\nadvertise = true\n");
        assert!(matches!(
            Config::parse(&unknown),
            Err(ConfigError::Parse(_))
        ));
    }

    /// The posture carries **no** count knob. The number of
    /// exploratory pairs the router maintains is bounded by the coordinator's
    /// pool and the `MAX_LIVENESS_PAIRS`; a configuration key that
    /// could disagree with those ceilings would be a second source of truth.
    #[test]
    fn exploratory_section_rejects_a_pair_count_knob() {
        let rejected = format!("{MINIMAL}\n[exploratory]\nmax_pairs = 2\n");
        assert!(matches!(
            Config::parse(&rejected),
            Err(ConfigError::Parse(_))
        ));
    }

    #[test]
    fn signed_news_is_disabled_by_default_and_requires_complete_explicit_trust() {
        let default = Config::parse(MINIMAL).expect("default config");
        assert!(!default.news.enabled);
        assert_eq!(default.news.source_url, None);
        assert_eq!(default.news.signer_id, None);
        let incomplete = format!(
            "{MINIMAL}\n[news]\nenabled = true\nsource_url = \"http://news.i2p/feed.su3\"\n"
        );
        assert!(matches!(
            Config::parse(&incomplete),
            Err(ConfigError::Semantic { field: "news", .. })
        ));
        let complete = format!(
            "{MINIMAL}\n[news]\nenabled = true\nsource_url = \"https://news.i2p/feed.su3\"\nsigner_id = \"router-news\"\ncertificate_path = \"./news-signers/router.der\"\n"
        );
        let configured = Config::parse(&complete).expect("explicit NEWS config");
        assert!(configured.news.enabled);
        assert_eq!(
            configured.news.source_url.as_deref(),
            Some("https://news.i2p/feed.su3")
        );
    }

    #[test]
    fn signed_news_rejects_clearnet_sources_and_non_loopback_proxies() {
        let clearnet = format!(
            "{MINIMAL}\n[news]\nenabled = true\nsource_url = \"https://news.example/feed.su3\"\nsigner_id = \"router-news\"\ncertificate_path = \"./router.der\"\n"
        );
        assert!(matches!(
            Config::parse(&clearnet),
            Err(ConfigError::Semantic {
                field: "news.source_url",
                ..
            })
        ));
        let public_proxy = format!("{MINIMAL}\n[news]\nproxy_host = \"0.0.0.0\"\n");
        assert!(matches!(
            Config::parse(&public_proxy),
            Err(ConfigError::Semantic {
                field: "news.proxy_host",
                ..
            })
        ));
    }

    #[test]
    fn unknown_fields_are_rejected_at_each_level() {
        let root = format!("{VALID}\nunknown = true\n");
        assert!(matches!(Config::parse(&root), Err(ConfigError::Parse(_))));
        let nested = format!("{VALID}\n[limits]\nunknown = true\n");
        assert!(matches!(Config::parse(&nested), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn semantic_validation_identifies_bad_values() {
        let invalid = VALID.replace("max_tasks = 16", "max_tasks = 0");
        assert!(matches!(
            Config::parse(&invalid),
            Err(ConfigError::Semantic {
                field: "limits.max_tasks",
                ..
            })
        ));
        let unsupported = VALID.replace("schema_version = 1", "schema_version = 2");
        assert!(matches!(
            Config::parse(&unsupported),
            Err(ConfigError::UnsupportedSchemaVersion { actual: 2 })
        ));
    }

    #[test]
    fn sam_aggregate_limits_cannot_exceed_router_budgets() {
        let too_few_tasks = VALID.replace("max_tasks = 16", "max_tasks = 15");
        assert!(matches!(
            Config::parse(&too_few_tasks),
            Err(ConfigError::Semantic {
                field: "sam.aggregate",
                ..
            })
        ));

        let too_few_bytes =
            VALID.replace("max_buffered_bytes = 67108864", "max_buffered_bytes = 1024");
        assert!(matches!(
            Config::parse(&too_few_bytes),
            Err(ConfigError::Semantic {
                field: "sam.aggregate",
                ..
            })
        ));
    }

    /// `[I2pcontrol]` defaults: disabled, loopback, no password.
    const I2PCONTROL_BASE: &str = "schema_version = 1\n[router]\ndata_dir = \"state\"\n";

    #[test]
    fn i2pcontrol_defaults_are_disabled_loopback_and_passwordless() {
        let config = Config::parse(I2PCONTROL_BASE).expect("defaults parse");
        assert!(!config.i2pcontrol.enabled);
        assert_eq!(config.i2pcontrol.bind_socket().port(), 7650);
        assert!(config.i2pcontrol.is_loopback_bind());
        assert!(!config.i2pcontrol.has_explicit_tls());
        assert!(config.i2pcontrol.password.is_empty());
        // The redacted password never leaks through Debug.
        assert!(format!("{:?}", config.i2pcontrol).contains("[redacted]"));
    }

    #[test]
    fn i2pcontrol_enabled_requires_a_password() {
        let text = format!("{I2PCONTROL_BASE}[i2pcontrol]\nenabled = true\n");
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "i2pcontrol.password",
                ..
            })
        ));
        let text =
            format!("{I2PCONTROL_BASE}[i2pcontrol]\nenabled = true\npassword = \"operator\"\n");
        let config = Config::parse(&text).expect("password enables");
        assert_eq!(config.i2pcontrol.password.as_str(), "operator");
    }

    #[test]
    fn i2pcontrol_non_loopback_requires_explicit_tls() {
        let text = format!(
            "{I2PCONTROL_BASE}[i2pcontrol]\nenabled = true\nbind_address = \"0.0.0.0\"\npassword = \"operator\"\n"
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "i2pcontrol.bind_address",
                ..
            })
        ));
        let half = format!(
            "{I2PCONTROL_BASE}[i2pcontrol]\nenabled = true\npassword = \"operator\"\ncertificate = \"/tmp/c.pem\"\n"
        );
        assert!(matches!(
            Config::parse(&half),
            Err(ConfigError::Semantic {
                field: "i2pcontrol.certificate",
                ..
            })
        ));
        // Complete explicit material parses (loading happens at service
        // construction, before bind).
        let full = format!(
            "{I2PCONTROL_BASE}[i2pcontrol]\nenabled = true\nbind_address = \"0.0.0.0\"\npassword = \"operator\"\ncertificate = \"/tmp/c.pem\"\nprivate_key = \"/tmp/k.pem\"\n"
        );
        let config = Config::parse(&full).expect("explicit TLS parses");
        assert!(config.i2pcontrol.has_explicit_tls());
        assert!(!config.i2pcontrol.is_loopback_bind());
    }

    #[test]
    fn i2pcontrol_resource_knobs_respect_hard_maxima() {
        let text = format!(
            "{I2PCONTROL_BASE}[i2pcontrol]\nenabled = true\npassword = \"operator\"\nmax_connections = 257\n"
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "i2pcontrol.max_connections",
                ..
            })
        ));
        let text = format!(
            "{I2PCONTROL_BASE}[i2pcontrol]\nenabled = true\npassword = \"operator\"\nmax_body_bytes = 1048577\n"
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "i2pcontrol.max_body_bytes",
                ..
            })
        ));
        let text = format!(
            "{I2PCONTROL_BASE}[i2pcontrol]\nenabled = true\npassword = \"operator\"\nrequest_deadline_ms = 61\n"
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "i2pcontrol.request_deadline_ms",
                ..
            })
        ));
    }

    #[test]
    fn existing_data_file_is_rejected_without_mutation() {
        let directory = tempdir().expect("temp directory");
        let file = directory.path().join("file");
        fs::write(&file, b"fixture").expect("write fixture");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n",
            file.to_string_lossy()
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "router.data_dir",
                ..
            })
        ));
        assert_eq!(fs::read(&file).expect("fixture remains"), b"fixture");
    }

    #[test]
    fn valid_config_with_defaults_for_network_and_transport() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("valid defaults");
        assert_eq!(
            config.network.bind_address,
            "0.0.0.0".parse::<IpAddr>().unwrap()
        );
        assert_eq!(config.network.listen_port, 9150);
        assert_eq!(config.network.network_id, 2);
        assert!(!config.transport.ntcp2.enabled);
        assert_eq!(
            config.transport.ntcp2.connect_timeout,
            Duration::from_millis(5000)
        );
        assert_eq!(config.transport.ntcp2.max_active_links, 128);
        assert_eq!(config.transport.ntcp2.ipv4_prefix, 24);
    }

    #[test]
    fn network_config_validates_bind_address() {
        let text = format!("{}\n[network]\nbind_address = \"not-an-ip\"\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "network.bind_address",
                ..
            })
        ));
    }

    #[test]
    fn network_config_rejects_zero_port() {
        let text = format!("{}\n[network]\nlisten_port = 0\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "network.listen_port",
                ..
            })
        ));
    }

    #[test]
    fn network_config_rejects_zero_network_id() {
        let text = format!("{}\n[network]\nnetwork_id = 0\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "network.network_id",
                ..
            })
        ));
    }

    #[test]
    fn ntcp2_config_rejects_zero_connect_timeout() {
        let text = format!("{}\n[transport.ntcp2]\nconnect_timeout_ms = 0\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "transport.ntcp2.connect_timeout_ms",
                ..
            })
        ));
    }

    #[test]
    fn ntcp2_config_rejects_zero_max_active_links() {
        let text = format!("{}\n[transport.ntcp2]\nmax_active_links = 0\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "transport.ntcp2.max_active_links",
                ..
            })
        ));
    }

    #[test]
    fn ntcp2_config_rejects_invalid_ipv4_prefix() {
        let text = format!("{}\n[transport.ntcp2]\nipv4_prefix = 33\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "transport.ntcp2.ipv4_prefix",
                ..
            })
        ));
    }

    #[test]
    fn ntcp2_config_rejects_invalid_ipv6_prefix() {
        let text = format!("{}\n[transport.ntcp2]\nipv6_prefix = 129\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "transport.ntcp2.ipv6_prefix",
                ..
            })
        ));
    }

    #[test]
    fn unknown_network_fields_are_rejected() {
        let text = format!("{}\n[network]\nunknown = true\n", MINIMAL);
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn unknown_transport_fields_are_rejected() {
        let text = format!("{}\n[transport]\nunknown = true\n", MINIMAL);
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn unknown_ntcp2_fields_are_rejected() {
        let text = format!("{}\n[transport.ntcp2]\nunknown = true\n", MINIMAL);
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn network_listen_socket_is_computed_correctly() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[network]\nbind_address = \"127.0.0.1\"\nlisten_port = 9150\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("valid config");
        assert_eq!(
            config.network.listen_socket(),
            "127.0.0.1:9150".parse().unwrap()
        );
    }

    #[test]
    fn omitted_ntcp2_section_means_disabled() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("valid config");
        assert!(!config.transport.ntcp2.enabled);
    }

    #[test]
    fn explicit_ntcp2_enabled_false_is_accepted() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[transport.ntcp2]\nenabled = false\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("explicit false should be accepted");
        assert!(!config.transport.ntcp2.enabled);
    }

    #[test]
    fn explicit_ntcp2_enabled_true_is_rejected() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[transport.ntcp2]\nenabled = true\n",
            path.to_string_lossy()
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "transport.ntcp2.qualification_profile",
                ..
            })
        ));
    }

    #[test]
    fn ntcp2_controlled_loopback_requires_explicit_loopback_and_port() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let valid = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[transport.ntcp2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_address = \"127.0.0.1\"\nlisten_port = 44321\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&valid).expect("explicit loopback profile");
        assert!(config.transport.ntcp2.enabled);
        assert_eq!(
            config.transport.ntcp2.qualification_profile,
            Ntcp2QualificationProfile::ControlledLoopback
        );
        assert_eq!(
            config.transport.ntcp2.bind_address,
            "127.0.0.1".parse::<IpAddr>().unwrap()
        );
        assert_eq!(config.transport.ntcp2.listen_port, 44321);
        assert!(
            !path.exists(),
            "config parsing must not create the data directory"
        );

        for invalid in [
            valid.replace("127.0.0.1", "0.0.0.0"),
            valid.replace("listen_port = 44321", "listen_port = 0"),
            valid.replace("listen_port = 44321", "listen_port = 443"),
            valid.replace("[router]", "[network]\nnetwork_id = 300\n[router]"),
        ] {
            assert!(matches!(
                Config::parse(&invalid),
                Err(ConfigError::Semantic { .. })
            ));
        }
    }

    #[test]
    fn ntcp2_profile_cannot_activate_without_enabled_flag() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[transport.ntcp2]\nqualification_profile = \"controlled_loopback\"\nlisten_port = 44321\n",
            path.to_string_lossy()
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "transport.ntcp2.qualification_profile",
                ..
            })
        ));
        assert!(!path.exists());
    }

    /// The two operator address-scope keys are off by default,
    /// each grants exactly its own direction, and neither is accepted on a
    /// profile it does not widen.
    #[test]
    fn ntcp2_operator_address_scope_keys_are_separate_and_default_off() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let directory_literal = path.to_string_lossy();
        let block = |profile: &str, bind: &str, port: u16, keys: &str| {
            format!(
                "schema_version = 1\n[router]\ndata_dir = {directory_literal:?}\n[transport.ntcp2]\nenabled = true\nqualification_profile = \"{profile}\"\nbind_address = \"{bind}\"\nlisten_port = {port}\n{keys}"
            )
        };

        let plain = Config::parse(&block("controlled_loopback", "127.0.0.1", 44321, ""))
            .expect("default keys");
        assert!(!plain.transport.ntcp2.public_bind);
        assert!(!plain.transport.ntcp2.public_dial);

        let dial = Config::parse(&block(
            "controlled_loopback",
            "127.0.0.1",
            44321,
            "public_dial = true\n",
        ))
        .expect("dial only");
        assert!(dial.transport.ntcp2.public_dial);
        assert!(!dial.transport.ntcp2.public_bind);

        let bound = Config::parse(&block(
            "controlled_loopback",
            "198.51.100.9",
            44321,
            "public_bind = true\n",
        ))
        .expect("bind only");
        assert!(bound.transport.ntcp2.public_bind);
        assert!(!bound.transport.ntcp2.public_dial);

        let both = Config::parse(&block(
            "controlled_loopback",
            "198.51.100.9",
            44321,
            "public_bind = true\npublic_dial = true\n",
        ))
        .expect("both keys");
        assert!(both.transport.ntcp2.public_bind);
        assert!(both.transport.ntcp2.public_dial);

        // The authority widens an address, not the port floor, and it admits
        // no non-unicast literal.
        for (bind, keys) in [
            ("198.51.100.9", "public_bind = true\n"),
            ("127.0.0.1", "public_bind = true\n"),
            ("0.0.0.0", "public_bind = true\n"),
            ("224.0.0.1", "public_bind = true\n"),
        ] {
            let port = if bind == "198.51.100.9" { 443 } else { 44321 };
            assert!(matches!(
                Config::parse(&block("controlled_loopback", bind, port, keys)),
                Err(ConfigError::Semantic { .. })
            ));
        }

        // The private-LAN profile is not widened by a second key.
        for keys in ["public_bind = true\n", "public_dial = true\n"] {
            assert!(matches!(
                Config::parse(&block(
                    "private_lan_qualification",
                    "192.168.10.25",
                    44321,
                    keys
                )),
                Err(ConfigError::Semantic {
                    field: "transport.ntcp2.public_bind" | "transport.ntcp2.public_dial",
                    ..
                })
            ));
        }
        assert!(!path.exists());
    }

    /// The authorized shape of the NTCP2 private-LAN
    /// qualification profile. Both transports sit in the same private-LAN
    /// profile on an RFC1918 IPv4 endpoint.
    const PRIVATE_LAN_NTCP2_BLOCK: &str = "enabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_address = \"192.168.10.25\"\nlisten_port = 44321\n";
    const PRIVATE_LAN_SSU2_BLOCK: &str = "enabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"192.168.10.25\"\nbind_ipv6 = \"\"\nport = 44123\n";

    /// Builds a configuration carrying the two transport blocks under test.
    fn private_lan_config(ntcp2_block: &str, ssu2_block: &str, network_block: &str) -> String {
        format!(
            "{}\n{}\n[transport.ntcp2]\n{}\n[ssu2]\n{}\n",
            MINIMAL, network_block, ntcp2_block, ssu2_block
        )
    }

    /// Every unauthorized shape of the private-LAN profile,
    /// each paired with the repaired configuration that must still parse.
    ///
    /// The pair is the inverted probe: the refusal must fire on the
    /// rejected shape and must not fire on its repair.
    type PrivateLanCase = (&'static str, String, String, &'static str, &'static str);

    fn private_lan_cases() -> Vec<PrivateLanCase> {
        let ntcp2 = PRIVATE_LAN_NTCP2_BLOCK;
        let ssu2 = PRIVATE_LAN_SSU2_BLOCK;
        let repaired = private_lan_config(ntcp2, ssu2, "");
        vec![
            (
                "the profile is not enabled",
                private_lan_config(
                    &ntcp2.replace("enabled = true", "enabled = false"),
                    ssu2,
                    "",
                ),
                repaired.clone(),
                "transport.ntcp2.qualification_profile",
                "private_lan_qualification requires enabled = true",
            ),
            (
                "the bind address is unset",
                private_lan_config(
                    &ntcp2.replace("bind_address = \"192.168.10.25\"", "bind_address = \"\""),
                    ssu2,
                    "",
                ),
                repaired.clone(),
                "transport.ntcp2.bind_address",
                "private_lan_qualification requires an explicit RFC1918 IPv4 address literal; an empty bind address is not a private-LAN endpoint",
            ),
            (
                "the bind address is not an address literal",
                private_lan_config(&ntcp2.replace("192.168.10.25", "not-an-ip"), ssu2, ""),
                repaired.clone(),
                "transport.ntcp2.bind_address",
                "private_lan_qualification requires an explicit RFC1918 IPv4 address literal",
            ),
            (
                "the bind address is loopback",
                private_lan_config(&ntcp2.replace("192.168.10.25", "127.0.0.1"), ssu2, ""),
                repaired.clone(),
                "transport.ntcp2.bind_address",
                "private_lan_qualification requires an RFC1918 IPv4 address; loopback is not a private-LAN address",
            ),
            (
                "the bind address is unspecified",
                private_lan_config(&ntcp2.replace("192.168.10.25", "0.0.0.0"), ssu2, ""),
                repaired.clone(),
                "transport.ntcp2.bind_address",
                "private_lan_qualification requires an RFC1918 IPv4 address; the unspecified address is not a private-LAN address",
            ),
            (
                "the bind address is public",
                private_lan_config(&ntcp2.replace("192.168.10.25", "8.8.8.8"), ssu2, ""),
                repaired.clone(),
                "transport.ntcp2.bind_address",
                "private_lan_qualification requires an RFC1918 IPv4 address (10.0.0.0/8, 172.16.0.0/12, or 192.168.0.0/16)",
            ),
            (
                "the bind address is a TEST-NET address",
                private_lan_config(&ntcp2.replace("192.168.10.25", "192.0.2.1"), ssu2, ""),
                repaired.clone(),
                "transport.ntcp2.bind_address",
                "private_lan_qualification requires an RFC1918 IPv4 address (10.0.0.0/8, 172.16.0.0/12, or 192.168.0.0/16)",
            ),
            (
                "the bind address is an IPv6 unique-local address",
                private_lan_config(&ntcp2.replace("192.168.10.25", "fd00::1"), ssu2, ""),
                repaired.clone(),
                "transport.ntcp2.bind_address",
                "private_lan_qualification requires an RFC1918 IPv4 address; IPv6 literals are not supported",
            ),
            (
                "the bind address is an IPv6 loopback address",
                private_lan_config(&ntcp2.replace("192.168.10.25", "::1"), ssu2, ""),
                repaired.clone(),
                "transport.ntcp2.bind_address",
                "private_lan_qualification requires an RFC1918 IPv4 address; IPv6 literals are not supported",
            ),
            (
                "the listen port is zero",
                private_lan_config(
                    &ntcp2.replace("listen_port = 44321", "listen_port = 0"),
                    ssu2,
                    "",
                ),
                repaired.clone(),
                "transport.ntcp2.listen_port",
                "private_lan_qualification requires an explicit nonzero port",
            ),
            (
                "the listen port is privileged",
                private_lan_config(
                    &ntcp2.replace("listen_port = 44321", "listen_port = 1023"),
                    ssu2,
                    "",
                ),
                repaired.clone(),
                "transport.ntcp2.listen_port",
                "private_lan_qualification requires a port of at least 1024",
            ),
            (
                "the network id does not fit the handshake width",
                private_lan_config(ntcp2, ssu2, "[network]\nnetwork_id = 300\n"),
                repaired.clone(),
                "network.network_id",
                "private_lan_qualification requires a network ID representable by the handshake",
            ),
            (
                "the ssu2 surface is not in the private-LAN profile",
                private_lan_config(
                    ntcp2,
                    &ssu2.replace(
                        "qualification_profile = \"private_lan_qualification\"",
                        "qualification_profile = \"controlled_loopback\"",
                    ),
                    "",
                ),
                repaired.clone(),
                "transport.ntcp2.qualification_profile",
                "private_lan_qualification requires the ssu2 surface to use the private_lan_qualification profile",
            ),
            (
                "the ssu2 surface does not bind an RFC1918 IPv4 address",
                private_lan_config(ntcp2, &ssu2.replace("192.168.10.25", "127.0.0.1"), ""),
                repaired.clone(),
                "transport.ntcp2.qualification_profile",
                "private_lan_qualification requires the ssu2 surface to bind an RFC1918 IPv4 address",
            ),
        ]
    }

    #[test]
    fn ntcp2_private_lan_profile_refuses_every_unauthorized_shape() {
        for (name, rejected, _repaired, field, reason) in private_lan_cases() {
            match Config::parse(&rejected) {
                Err(ConfigError::Semantic {
                    field: got_field,
                    reason: got_reason,
                }) => {
                    assert_eq!(
                        got_field, field,
                        "case `{name}` must name the offending field"
                    );
                    assert_eq!(
                        got_reason, reason,
                        "case `{name}` must state the requirement"
                    );
                }
                Err(other) => {
                    panic!("case `{name}` must be refused with a semantic error: {other:?}")
                }
                Ok(config) => panic!("case `{name}` must be refused, parsed {config:?}"),
            }
        }
    }

    #[test]
    fn ntcp2_private_lan_profile_refusals_are_not_vacuous() {
        // The inverted probe: repairing only the offending value of every
        // refusal must make the same configuration parse. A refusal that
        // also refused its own repair would prove nothing.
        for (name, _rejected, repaired, _field, _reason) in private_lan_cases() {
            let config = Config::parse(&repaired)
                .unwrap_or_else(|error| panic!("case `{name}` repair must parse: {error:?}"));
            assert_eq!(
                config.transport.ntcp2.qualification_profile,
                Ntcp2QualificationProfile::PrivateLanQualification,
                "case `{name}` repair must select the private-LAN profile"
            );
            assert_eq!(config.transport.ntcp2.listen_port, 44321);
        }
    }

    #[test]
    fn ntcp2_private_lan_profile_accepts_rfc1918_endpoint_with_matching_ssu2() {
        let text = private_lan_config(PRIVATE_LAN_NTCP2_BLOCK, PRIVATE_LAN_SSU2_BLOCK, "");
        let config = Config::parse(&text).expect("valid private-LAN profile");
        assert!(config.transport.ntcp2.enabled);
        assert_eq!(
            config.transport.ntcp2.qualification_profile,
            Ntcp2QualificationProfile::PrivateLanQualification
        );
        assert_eq!(
            config.transport.ntcp2.bind_address,
            "192.168.10.25".parse::<IpAddr>().expect("RFC1918 literal")
        );
        assert_eq!(config.transport.ntcp2.listen_port, 44321);
        assert_eq!(
            config.ssu2.qualification_profile,
            Ssu2QualificationProfile::PrivateLan
        );
        assert_eq!(
            config.ssu2.bind_ipv4,
            Some("192.168.10.25".parse::<IpAddr>().expect("RFC1918 literal"))
        );
        assert_eq!(config.ssu2.port, 44123);
    }

    #[test]
    fn ntcp2_private_lan_profile_never_falls_back_to_the_controlled_profile() {
        // The controlled profile keeps its own bind, port, and profile
        // rules, and a private-LAN bind under it stays refused.
        let text = format!(
            "{}\n[transport.ntcp2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_address = \"127.0.0.1\"\nlisten_port = 44321\n",
            MINIMAL
        );
        let config = Config::parse(&text).expect("controlled-loopback profile still parses");
        assert_eq!(
            config.transport.ntcp2.qualification_profile,
            Ntcp2QualificationProfile::ControlledLoopback
        );
        assert!(config.transport.ntcp2.bind_address.is_loopback());
        assert_eq!(config.transport.ntcp2.listen_port, 44321);

        let non_loopback = text.replace("127.0.0.1", "192.168.10.25");
        assert!(matches!(
            Config::parse(&non_loopback),
            Err(ConfigError::Semantic {
                field: "transport.ntcp2.bind_address",
                ..
            })
        ));
    }

    /// The public-trial SSU2 keys plus the explicit NTCP2 opt-in.
    ///
    /// The published host is a globally routable literal. `203.0.113.10` is
    /// documentation space and the existing external-host gate refuses it,
    /// so the fixture uses `8.8.8.8` and does not name an operator address.
    /// The bind is an RFC1918 literal and is not that host.
    fn ntcp2_beside_ssu2_public_keys(
        ntcp2_bind: &str,
        publish_bound_address: bool,
        external_ipv4: &str,
    ) -> String {
        format!(
            "{MINIMAL}\n\
             [ssu2]\n\
             enabled = true\n\
             qualification_profile = \"controlled_loopback\"\n\
             bind_ipv4 = \"192.168.10.25\"\n\
             port = 17654\n\
             public_bind = true\n\
             public_dial = true\n\
             external_ipv4 = \"{external_ipv4}\"\n\
             publish_bound_address = false\n\
             [transport.ntcp2]\n\
             enabled = true\n\
             qualification_profile = \"controlled_loopback\"\n\
             bind_address = \"{ntcp2_bind}\"\n\
             listen_port = 17654\n\
             public_bind = true\n\
             public_dial = true\n\
             publish_bound_address = {publish_bound_address}\n"
        )
    }

    #[test]
    fn ntcp2_opt_in_parses_beside_ssu2_public_trial_keys() {
        assert!(!default_ntcp2_enabled());
        assert_eq!(default_ntcp2_listen_port(), 0);

        let omitted = Config::parse(MINIMAL).expect("defaults");
        assert!(!omitted.transport.ntcp2.enabled);
        assert_eq!(omitted.transport.ntcp2.listen_port, 0);
        assert!(!omitted.transport.ntcp2.public_dial);
        assert!(!omitted.transport.ntcp2.publish_bound_address);

        let accepted = ntcp2_beside_ssu2_public_keys("192.168.10.25", false, "8.8.8.8");
        assert!(
            !accepted.contains("96.236.59.180"),
            "the fixture must not require an operator address"
        );
        let config = Config::parse(&accepted).expect("NTCP2 opt-in beside SSU2 public keys");
        assert!(config.transport.ntcp2.enabled);
        assert!(config.transport.ntcp2.public_dial);
        assert!(config.transport.ntcp2.listen_port >= 1024);
        assert!(!config.transport.ntcp2.publish_bound_address);
        assert_eq!(
            config.transport.ntcp2.qualification_profile,
            Ntcp2QualificationProfile::ControlledLoopback
        );
        assert!(config.ssu2.public_bind);
        assert!(config.ssu2.public_dial);
        let published = config.ssu2.external_ipv4.expect("published host");
        assert_eq!(published, std::net::Ipv4Addr::new(8, 8, 8, 8));
        assert!(i2pr_runtime::is_globally_routable_unicast(IpAddr::from(
            published
        )));
        assert_ne!(config.transport.ntcp2.bind_address, IpAddr::from(published));
        assert_ne!(config.ssu2.bind_ipv4, Some(IpAddr::from(published)));

        let lan_publish = ntcp2_beside_ssu2_public_keys("192.168.10.25", true, "8.8.8.8");
        assert!(matches!(
            Config::parse(&lan_publish),
            Err(ConfigError::Semantic {
                field: "transport.ntcp2.publish_bound_address",
                reason: "publishing the bound address on the public path requires a globally routable bind",
            })
        ));
        let documentation_publish = ntcp2_beside_ssu2_public_keys("203.0.113.10", true, "8.8.8.8");
        assert!(matches!(
            Config::parse(&documentation_publish),
            Err(ConfigError::Semantic {
                field: "transport.ntcp2.publish_bound_address",
                reason: "publishing the bound address on the public path requires a globally routable bind",
            })
        ));

        for host in ["127.0.0.1", "192.168.1.20"] {
            let refused = ntcp2_beside_ssu2_public_keys("192.168.10.25", false, host);
            assert!(
                matches!(
                    Config::parse(&refused),
                    Err(ConfigError::Semantic {
                        field: "ssu2.external_ipv4",
                        ..
                    })
                ),
                "a published host of {host} is a refusal"
            );
        }

        let routable_publish = ntcp2_beside_ssu2_public_keys("8.8.8.8", true, "1.1.1.1");
        let published_bind =
            Config::parse(&routable_publish).expect("a globally routable bind may be published");
        assert!(published_bind.transport.ntcp2.publish_bound_address);
        assert_ne!(
            published_bind.transport.ntcp2.bind_address,
            IpAddr::from(published_bind.ssu2.external_ipv4.expect("published host"))
        );

        let private_lan = private_lan_config(PRIVATE_LAN_NTCP2_BLOCK, PRIVATE_LAN_SSU2_BLOCK, "");
        let lan = Config::parse(&private_lan).expect("private-LAN RFC1918 bind stays valid");
        assert_eq!(
            lan.transport.ntcp2.qualification_profile,
            Ntcp2QualificationProfile::PrivateLanQualification
        );
        assert!(matches!(
            lan.transport.ntcp2.bind_address,
            IpAddr::V4(address) if address.is_private()
        ));
        assert!(!lan.transport.ntcp2.publish_bound_address);
    }

    #[test]
    fn ntcp2_defaults_stay_disabled_and_loopback_only() {
        // Invariant: with no `[transport.ntcp2]` section at all, NTCP2
        // is disabled, disabled-profile, and loopback-only.
        let config = Config::parse(MINIMAL).expect("valid defaults");
        assert!(!config.transport.ntcp2.enabled);
        assert_eq!(
            config.transport.ntcp2.qualification_profile,
            Ntcp2QualificationProfile::Disabled
        );
        assert!(config.transport.ntcp2.bind_address.is_loopback());
    }

    #[test]
    fn ntcp2_tuning_fields_do_not_activate_when_disabled() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[transport.ntcp2]\nconnect_timeout_ms = 1000\nhandshake_timeout_ms = 5000\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("tuning without enabled should be accepted");
        assert!(!config.transport.ntcp2.enabled);
    }

    #[test]
    fn netdb_defaults_apply_when_section_is_omitted() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("valid defaults");
        assert!(config.netdb.enabled);
        assert_eq!(config.netdb.max_records, 4_096);
        assert_eq!(config.netdb.max_encoded_bytes, 4 * 1024 * 1024);
        assert_eq!(config.netdb.min_router_infos, 50);
        assert_eq!(config.netdb.min_floodfill_advertisers, 5);
        // The routing table and the exploration are off by
        // default: the table and its policy exist, but nothing wires
        // them into participation yet.
        assert!(!config.netdb.routing_table_enabled);
        assert_eq!(config.netdb.routing_table_max_entries, 1_024);
        assert_eq!(config.netdb.routing_table_max_bucket_size, 8);
        assert!(!config.netdb.exploration_enabled);
        assert_eq!(config.netdb.exploration_max_peers, 8);
        assert_eq!(config.netdb.exploration_deadline_ms, 30_000);
        // The participation maintenance cadence is additive and
        // defaults to one minute.
        assert_eq!(
            config.netdb.participation_maintenance_period_ms,
            default_netdb_participation_maintenance_period_ms()
        );
        assert!(config.netdb.trial_local_destination.is_none());
        assert!(config.netdb.stream_probe_target.is_none());
    }

    #[test]
    fn trial_local_destination_defaults_off_and_accepts_a_service_id() {
        let defaults = Config::parse(MINIMAL).expect("valid configuration");
        assert!(defaults.netdb.trial_local_destination.is_none());
        let text = format!(
            "{}\n[netdb]\ntrial_local_destination = \"trial-lease\"\n",
            MINIMAL
        );
        let config = Config::parse(&text).expect("valid configuration");
        assert_eq!(
            config.netdb.trial_local_destination.as_deref(),
            Some("trial-lease")
        );
    }

    #[test]
    fn the_routing_table_and_the_exploration_can_be_enabled() {
        let text = format!(
            "{}\n[netdb]\nrouting_table_enabled = true\nexploration_enabled = true\n",
            MINIMAL
        );
        let config = Config::parse(&text).expect("valid configuration");
        assert!(config.netdb.routing_table_enabled);
        assert!(config.netdb.exploration_enabled);
    }

    #[test]
    fn the_exploration_needs_the_routing_table() {
        let text = format!("{}\n[netdb]\nexploration_enabled = true\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "netdb.exploration_enabled",
                ..
            })
        ));
    }

    #[test]
    fn the_routing_table_bounds_are_enforced() {
        let zero = format!("{}\n[netdb]\nrouting_table_max_entries = 0\n", MINIMAL);
        assert!(matches!(
            Config::parse(&zero),
            Err(ConfigError::Semantic {
                field: "netdb.routing_table_max_entries",
                ..
            })
        ));
        let huge = format!(
            "{}\n[netdb]\nrouting_table_max_entries = {}\n",
            MINIMAL,
            MAX_ALLOWED_ROUTING_TABLE_ENTRIES + 1
        );
        assert!(matches!(
            Config::parse(&huge),
            Err(ConfigError::Semantic {
                field: "netdb.routing_table_max_entries",
                ..
            })
        ));
        let bucket = format!("{}\n[netdb]\nrouting_table_max_bucket_size = 0\n", MINIMAL);
        assert!(matches!(
            Config::parse(&bucket),
            Err(ConfigError::Semantic {
                field: "netdb.routing_table_max_bucket_size",
                ..
            })
        ));
    }

    #[test]
    fn the_exploration_bounds_are_enforced() {
        let peers = format!("{}\n[netdb]\nexploration_max_peers = 0\n", MINIMAL);
        assert!(matches!(
            Config::parse(&peers),
            Err(ConfigError::Semantic {
                field: "netdb.exploration_max_peers",
                ..
            })
        ));
        let deadline = format!(
            "{}\n[netdb]\nexploration_deadline_ms = {}\n",
            MINIMAL,
            MIN_EXPLORATION_DEADLINE_MS - 1
        );
        assert!(matches!(
            Config::parse(&deadline),
            Err(ConfigError::Semantic {
                field: "netdb.exploration_deadline_ms",
                ..
            })
        ));
    }

    #[test]
    fn the_netdb_participation_maintenance_cadence_defaults_to_one_minute() {
        let config = Config::parse(MINIMAL).expect("valid defaults");
        assert_eq!(
            config.netdb.participation_maintenance_period_ms,
            default_netdb_participation_maintenance_period_ms()
        );
        assert_eq!(config.netdb.participation_maintenance_period_ms, 60_000);
    }

    #[test]
    fn the_netdb_participation_maintenance_cadence_is_accepted_at_its_default() {
        let text = format!(
            "{}\n[netdb]\nparticipation_maintenance_period_ms = {}\n",
            MINIMAL,
            default_netdb_participation_maintenance_period_ms()
        );
        let config = Config::parse(&text).expect("valid configuration");
        assert_eq!(
            config.netdb.participation_maintenance_period_ms,
            default_netdb_participation_maintenance_period_ms()
        );
    }

    #[test]
    fn the_netdb_participation_maintenance_cadence_refuses_zero() {
        let text = format!(
            "{}\n[netdb]\nparticipation_maintenance_period_ms = 0\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "netdb.participation_maintenance_period_ms",
                ..
            })
        ));
    }

    #[test]
    fn the_netdb_participation_maintenance_cadence_refuses_a_value_above_the_ceiling() {
        let text = format!(
            "{}\n[netdb]\nparticipation_maintenance_period_ms = {}\n",
            MINIMAL,
            MAX_ALLOWED_PARTICIPATION_MAINTENANCE_PERIOD_MS + 1
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "netdb.participation_maintenance_period_ms",
                ..
            })
        ));
    }

    #[test]
    fn the_netdb_participation_maintenance_cadence_accepts_the_ceiling_itself() {
        let text = format!(
            "{}\n[netdb]\nparticipation_maintenance_period_ms = {}\n",
            MINIMAL, MAX_ALLOWED_PARTICIPATION_MAINTENANCE_PERIOD_MS
        );
        let config = Config::parse(&text).expect("valid configuration");
        assert_eq!(
            config.netdb.participation_maintenance_period_ms,
            MAX_ALLOWED_PARTICIPATION_MAINTENANCE_PERIOD_MS
        );
    }

    #[test]
    fn the_netdb_participation_maintenance_cadence_is_additive() {
        // The new key changes no existing key's meaning: the neighbouring
        // keys keep their defaults and their own bounds.
        let config = Config::parse(MINIMAL).expect("valid defaults");
        assert!(!config.netdb.routing_table_enabled);
        assert_eq!(config.netdb.routing_table_max_entries, 1_024);
        assert_eq!(config.netdb.routing_table_max_bucket_size, 8);
        assert!(!config.netdb.exploration_enabled);
        assert_eq!(config.netdb.exploration_max_peers, 8);
        assert_eq!(config.netdb.exploration_deadline_ms, 30_000);
    }

    #[test]
    fn netdb_rejects_zero_max_records() {
        let text = format!("{}\n[netdb]\nmax_records = 0\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "netdb.max_records",
                ..
            })
        ));
    }

    #[test]
    fn netdb_rejects_excessive_max_records() {
        let text = format!("{}\n[netdb]\nmax_records = 100000\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "netdb.max_records",
                ..
            })
        ));
    }

    #[test]
    fn netdb_rejects_zero_max_encoded_bytes() {
        let text = format!("{}\n[netdb]\nmax_encoded_bytes = 0\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "netdb.max_encoded_bytes",
                ..
            })
        ));
    }

    #[test]
    fn netdb_rejects_floodfill_min_exceeding_record_min() {
        let text = format!(
            "{}\n[netdb]\nmin_router_infos = 10\nmin_floodfill_advertisers = 20\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "netdb.min_floodfill_advertisers",
                ..
            })
        ));
    }

    #[test]
    fn reseed_defaults_apply_when_section_is_omitted() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n",
            path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("valid defaults");
        assert!(!config.reseed.enabled);
        assert_eq!(config.reseed.max_sources, 4);
        assert_eq!(config.reseed.max_su3_bytes, 8 * 1024 * 1024);
        assert!(config.reseed.sources.is_empty());
    }

    #[test]
    fn reseed_rejects_zero_max_sources() {
        let text = format!("{}\n[reseed]\nmax_sources = 0\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "reseed.max_sources",
                ..
            })
        ));
    }

    #[test]
    fn reseed_rejects_excessive_max_su3_bytes() {
        let text = format!("{}\n[reseed]\nmax_su3_bytes = 33554432\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "reseed.max_su3_bytes",
                ..
            })
        ));
    }

    #[test]
    fn reseed_rejects_enable_when_netdb_disabled() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[netdb]\nenabled = false\n[reseed]\nenabled = true\n",
            path.to_string_lossy()
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "reseed.enabled",
                ..
            })
        ));
    }

    #[test]
    fn reseed_rejects_too_many_configured_sources() {
        let text = format!(
            "{}\n[reseed]\nmax_sources = 2\n[[reseed.sources]]\nsigner_id = \"a\"\ncertificate_path = \"x.pem\"\n[[reseed.sources]]\nsigner_id = \"b\"\ncertificate_path = \"y.pem\"\n[[reseed.sources]]\nsigner_id = \"c\"\ncertificate_path = \"z.pem\"\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "reseed.sources",
                ..
            })
        ));
    }

    #[test]
    fn reseed_rejects_empty_signer_id() {
        let text = format!(
            "{}\n[reseed]\nenabled = true\n[[reseed.sources]]\nsigner_id = \"\"\ncertificate_path = \"x.pem\"\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "reseed.sources",
                ..
            })
        ));
    }

    #[test]
    fn reseed_accepts_valid_source_entry() {
        let directory = tempdir().expect("temp directory");
        let path = directory.path().join("not-created");
        let cert = directory.path().join("signer.pem");
        let text = format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[reseed]\nenabled = true\n[[reseed.sources]]\nsigner_id = \"trusted\"\ncertificate_path = {:?}\n",
            path.to_string_lossy(),
            cert.to_string_lossy()
        );
        let config = Config::parse(&text).expect("valid reseed source");
        assert!(config.reseed.enabled);
        assert_eq!(config.reseed.sources.len(), 1);
        assert_eq!(config.reseed.sources[0].signer_id, "trusted");
        assert_eq!(config.reseed.sources[0].certificate_path, cert);
    }

    #[test]
    fn online_reseed_requires_multiple_https_authorities_and_netid_two() {
        let text = format!(
            "{}\n[reseed]\nenabled = true\n[[reseed.sources]]\nurl = \"https://one.example/i2pseeds.su3?netid=2\"\nsigner_id = \"one\"\ncertificate_path = \"one.der\"\n[[reseed.sources]]\nurl = \"https://two.example/i2pseeds.su3?netid=2\"\nsigner_id = \"two\"\ncertificate_path = \"two.der\"\n",
            MINIMAL
        );
        let config = Config::parse(&text).expect("two explicit HTTPS authorities");
        assert_eq!(config.reseed.sources.len(), 2);
        assert_eq!(
            config.reseed.sources[0].url.as_deref(),
            Some("https://one.example/i2pseeds.su3?netid=2")
        );

        let single = text.replace(
            "https://two.example/i2pseeds.su3?netid=2",
            "https://one.example/second/i2pseeds.su3?netid=2",
        );
        assert!(matches!(
            Config::parse(&single),
            Err(ConfigError::Semantic {
                field: "reseed.sources",
                ..
            })
        ));
    }

    #[test]
    fn online_reseed_rejects_http_and_wrong_network_id() {
        for url in [
            "http://one.example/i2pseeds.su3?netid=2",
            "https://one.example/i2pseeds.su3?netid=1",
        ] {
            let text = format!(
                "{}\n[reseed]\nenabled = true\n[[reseed.sources]]\nurl = {:?}\nsigner_id = \"one\"\ncertificate_path = \"one.der\"\n",
                MINIMAL, url
            );
            assert!(matches!(
                Config::parse(&text),
                Err(ConfigError::Semantic {
                    field: "reseed.sources.url",
                    ..
                })
            ));
        }
    }

    #[test]
    fn unknown_netdb_fields_are_rejected() {
        let text = format!("{}\n[netdb]\nunknown = true\n", MINIMAL);
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn unknown_reseed_fields_are_rejected() {
        let text = format!("{}\n[reseed]\nunknown = true\n", MINIMAL);
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn ssu2_defaults_are_disabled_loopback_and_non_advertised() {
        let config = Config::parse(MINIMAL).expect("valid defaults");
        assert!(!config.ssu2.enabled);
        assert_eq!(
            config.ssu2.bind_ipv4,
            Some("127.0.0.1".parse::<IpAddr>().expect("loopback"))
        );
        assert_eq!(config.ssu2.bind_ipv6, None);
        assert_eq!(config.ssu2.port, 0);
        assert!(!config.ssu2.advertise);
        assert!(!config.ssu2.introducer_service);
        assert_eq!(
            config.ssu2.qualification_profile,
            Ssu2QualificationProfile::ControlledLoopback
        );
        assert_eq!(config.ssu2.max_pending_handshakes, 64);
        assert_eq!(config.ssu2.max_active_sessions, 64);
        assert_eq!(config.ssu2.max_pending_per_ip, 4);
        assert_eq!(config.ssu2.max_pending_per_subnet, 16);
        assert_eq!(config.ssu2.handshake_timeout, Duration::from_millis(20_000));
        assert_eq!(config.ssu2.idle_timeout, Duration::from_millis(300_000));
    }

    #[test]
    fn ssu2_enabled_true_accepts_strict_loopback_profile() {
        // `Enabled = true` is accepted only with loopback
        // bind, non-advertised, no introducer service.
        let text = format!("{}\n[ssu2]\nenabled = true\n", MINIMAL);
        let config = Config::parse(&text).expect("strict controlled profile");
        assert!(config.ssu2.enabled);
        assert!(!config.ssu2.advertise);
        assert!(!config.ssu2.introducer_service);
        assert!(config.ssu2.bind_ipv4.is_some_and(|ip| ip.is_loopback()));
    }

    #[test]
    fn ssu2_enabled_true_requires_loopback_bind() {
        // Both families disabled while enabled must fail closed.
        let text = format!(
            "{}\n[ssu2]\nenabled = true\nbind_ipv4 = \"\"\nbind_ipv6 = \"\"\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "ssu2.enabled",
                ..
            })
        ));
    }

    #[test]
    fn ssu2_enabled_true_rejects_broad_exposure() {
        // No wildcard/non-loopback bind is reachable because
        // `parse_ssu2_bind` rejects it fail-closed. The introducer role
        // and the router's own address publication are each available
        // only behind an explicit opt-in, so neither is in this list.
        for extra in ["bind_ipv4 = \"0.0.0.0\"", "bind_ipv4 = \"192.0.2.1\""] {
            let text = format!("{}\n[ssu2]\nenabled = true\n{}\n", MINIMAL, extra);
            assert!(
                Config::parse(&text).is_err(),
                "broad exposure `{extra}` must be rejected"
            );
        }
    }

    #[test]
    fn ssu2_private_lan_profile_requires_explicit_private_ipv4_endpoint() {
        let text = format!(
            "{}\n[ssu2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"192.168.10.25\"\nbind_ipv6 = \"\"\nport = 44123\n",
            MINIMAL
        );
        let config = Config::parse(&text).expect("valid private-LAN profile");
        assert_eq!(
            config.ssu2.qualification_profile,
            Ssu2QualificationProfile::PrivateLan
        );
        assert_eq!(
            config.ssu2.bind_ipv4,
            Some("192.168.10.25".parse().unwrap())
        );
        assert_eq!(config.ssu2.port, 44123);
        assert!(!config.ssu2.advertise);
        assert!(!config.ssu2.introducer_service);

        for invalid in [
            "bind_ipv4 = \"100.64.1.2\"\nport = 44123",
            "bind_ipv4 = \"192.168.10.25\"\nport = 0",
            "bind_ipv4 = \"192.168.10.25\"\nbind_ipv6 = \"::1\"\nport = 44123",
            "bind_ipv4 = \"0.0.0.0\"\nport = 44123",
            "bind_ipv4 = \"198.51.100.2\"\nport = 44123",
        ] {
            let invalid = format!(
                "{}\n[ssu2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\n{}\n",
                MINIMAL, invalid
            );
            assert!(Config::parse(&invalid).is_err(), "accepted {invalid:?}");
        }
        let disabled = format!(
            "{}\n[ssu2]\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"192.168.10.25\"\nport = 44123\n",
            MINIMAL
        );
        assert!(Config::parse(&disabled).is_err());
    }

    #[test]
    fn floodfill_defaults_to_disabled_opt_in() {
        // Normal floodfill is default-off. A minimal
        // config carries no intent, so the role can never activate.
        let config = Config::parse(MINIMAL).expect("valid defaults");
        assert!(!config.floodfill.enabled);
    }

    #[test]
    fn floodfill_enabled_true_is_intent_not_authority() {
        // Explicit opt-in parses on the strict
        // loopback profile. It requests eligibility evaluation; the
        // runtime still decides (a loopback bind can never present a
        // publicly reachable address, so the role stays Disabled).
        let text = format!(
            "{}\n[ssu2]\nenabled = true\n[floodfill]\nenabled = true\n",
            MINIMAL
        );
        let config = Config::parse(&text).expect("explicit opt-in parses");
        assert!(config.floodfill.enabled);
    }

    #[test]
    fn floodfill_enabled_true_requires_serving_substrate() {
        // Intent without the SSU2 socket or the NetDB it would serve
        // is a configuration error, not a silent no-op.
        let no_ssu2 = format!("{}\n[floodfill]\nenabled = true\n", MINIMAL);
        assert!(matches!(
            Config::parse(&no_ssu2),
            Err(ConfigError::Semantic {
                field: "floodfill.enabled",
                ..
            })
        ));
        let no_netdb = format!(
            "{}\n[ssu2]\nenabled = true\n[netdb]\nenabled = false\n[floodfill]\nenabled = true\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&no_netdb),
            Err(ConfigError::Semantic {
                field: "floodfill.enabled",
                ..
            })
        ));
    }

    #[test]
    fn controlled_loopback_floodfill_requires_both_fixed_transport_endpoints() {
        let valid = format!(
            "{}\n[transport.ntcp2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_address = \"127.0.0.1\"\nlisten_port = 40124\n[ssu2]\nenabled = true\nbind_ipv4 = \"127.0.0.1\"\nport = 40123\n[floodfill]\nenabled = true\nqualification_profile = \"controlled_loopback\"\n",
            MINIMAL
        );
        let config = Config::parse(&valid).expect("explicit dual loopback profile");
        assert_eq!(
            config.floodfill.qualification_profile,
            FloodfillQualificationProfile::ControlledLoopback
        );

        let ephemeral_ssu2 = valid.replace("port = 40123", "port = 0");
        assert!(matches!(
            Config::parse(&ephemeral_ssu2),
            Err(ConfigError::Semantic {
                field: "floodfill.qualification_profile",
                ..
            })
        ));
        let no_ntcp2 = valid.replace(
            "enabled = true\nqualification_profile = \"controlled_loopback\"\nbind_address",
            "enabled = false\nqualification_profile = \"disabled\"\nbind_address",
        );
        assert!(matches!(
            Config::parse(&no_ntcp2),
            Err(ConfigError::Semantic {
                field: "floodfill.qualification_profile",
                ..
            })
        ));
    }

    #[test]
    fn floodfill_reply_token_probe_is_explicit_and_controlled_only() {
        let valid = format!(
            "{}\n[transport.ntcp2]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nbind_address = \"127.0.0.1\"\nlisten_port = 40124\n[ssu2]\nenabled = true\nbind_ipv4 = \"127.0.0.1\"\nport = 40123\n[floodfill]\nenabled = true\nqualification_profile = \"controlled_loopback\"\nsend_reply_token_probe = true\nsend_initiator_lookup_probe = true\n",
            MINIMAL
        );
        let config = Config::parse(&valid).expect("explicit controlled reply-token probe");
        assert!(config.floodfill.send_reply_token_probe);
        assert!(config.floodfill.send_initiator_lookup_probe);

        let normal = format!(
            "{}\n[ssu2]\nenabled = true\n[floodfill]\nenabled = true\nsend_reply_token_probe = true\nsend_initiator_lookup_probe = true\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&normal),
            Err(ConfigError::Semantic {
                field: "floodfill.send_reply_token_probe",
                ..
            })
        ));
    }

    #[test]
    fn floodfill_rejects_unknown_fields() {
        // A typo'd reload/start config fails before any
        // listener or state mutates (parse is pure and total).
        let text = format!("{}\n[floodfill]\nenabled = true\nauto = true\n", MINIMAL);
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn ssu2_advertise_is_an_explicit_opt_in_behind_the_controlled_profile() {
        // The router may publish **its own** SSU2 address behind
        // an explicit opt-in. The switch is off by default, it requires
        // the SSU2 service itself to run, and it is refused outside the
        // controlled loopback profile.
        let text = format!("{}\n[ssu2]\nenabled = true\nadvertise = true\n", MINIMAL);
        let config = Config::parse(&text).expect("the controlled profile may opt in");
        assert!(config.ssu2.enabled);
        assert!(config.ssu2.advertise);
        // The private-LAN profile may not: the runtime's publication
        // material is refused for any non-loopback bind, so the address
        // could never be earned there.
        let text = format!(
            "{}\n[ssu2]\nenabled = true\nadvertise = true\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"192.168.10.25\"\nbind_ipv6 = \"\"\nport = 44123\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "ssu2.advertise",
                ..
            })
        ));
    }

    #[test]
    fn ssu2_advertise_and_introducer_are_rejected() {
        // The publication is an explicit opt-in, but it needs
        // the SSU2 service itself to run, so the switch alone is refused.
        let text = format!("{}\n[ssu2]\nadvertise = true\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "ssu2.advertise",
                ..
            })
        ));
        // The introducer role is available behind an explicit
        // opt-in, but it needs the SSU2 service itself to run.
        let text = format!("{}\n[ssu2]\nintroducer_service = true\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "ssu2.introducer_service",
                ..
            })
        ));
    }

    #[test]
    fn ssu2_introducer_service_is_available_and_default_off() {
        // The key is accepted, default off, and the disabled message is
        // truthful: the role exists, it is simply not enabled.
        let config = Config::parse(MINIMAL).expect("minimal config");
        assert!(!config.ssu2.introducer_service);
        assert_eq!(
            config.ssu2.introducer_service_status(),
            crate::config::SSU2_INTRODUCER_DISABLED_REASON
        );
        assert!(
            crate::config::SSU2_INTRODUCER_DISABLED_REASON.contains("available but not enabled"),
            "the disabled message must not claim the role is unavailable"
        );
        // The opt-in parses when the SSU2 service itself runs.
        let text = format!(
            "{}\n[ssu2]\nenabled = true\nintroducer_service = true\n",
            MINIMAL
        );
        let config = Config::parse(&text).expect("introducer opt-in");
        assert!(config.ssu2.introducer_service);
        assert_eq!(
            config.ssu2.introducer_service_status(),
            crate::config::SSU2_INTRODUCER_ENABLED_REASON
        );
    }

    #[test]
    fn ssu2_bind_fields_reject_non_loopback_and_wrong_family() {
        for (field, value) in [
            ("bind_ipv4", "\"192.0.2.1\""),
            ("bind_ipv4", "\"::1\""),
            ("bind_ipv6", "\"2001:db8::1\""),
            ("bind_ipv6", "\"127.0.0.1\""),
            ("bind_ipv4", "\"not-an-ip\""),
        ] {
            let text = format!("{}\n[ssu2]\n{} = {}\n", MINIMAL, field, value);
            assert!(
                matches!(Config::parse(&text), Err(ConfigError::Semantic { .. })),
                "field {field} value {value} must be rejected"
            );
        }
        // Empty disables the family; loopback ::1 enables IPv6 tests.
        let text = format!(
            "{}\n[ssu2]\nbind_ipv4 = \"\"\nbind_ipv6 = \"::1\"\n",
            MINIMAL
        );
        let config = Config::parse(&text).expect("family disable/enable");
        assert_eq!(config.ssu2.bind_ipv4, None);
        assert_eq!(
            config.ssu2.bind_ipv6,
            Some("::1".parse::<IpAddr>().expect("loopback"))
        );
    }

    #[test]
    fn ssu2_port_zero_is_ephemeral_and_low_ports_rejected() {
        let text = format!("{}\n[ssu2]\nport = 0\n", MINIMAL);
        assert_eq!(Config::parse(&text).expect("ephemeral").ssu2.port, 0);
        let text = format!("{}\n[ssu2]\nport = 9150\n", MINIMAL);
        assert_eq!(Config::parse(&text).expect("service").ssu2.port, 9150);
        let text = format!("{}\n[ssu2]\nport = 80\n", MINIMAL);
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "ssu2.port",
                ..
            })
        ));
    }

    #[test]
    fn ssu2_limits_and_timeouts_enforce_ceilings() {
        for (field, value) in [
            ("max_pending_handshakes", "0"),
            ("max_pending_handshakes", "1025"),
            ("max_active_sessions", "0"),
            ("max_pending_per_ip", "65"),
            ("max_pending_per_subnet", "257"),
            ("max_datagram_queue_items", "4097"),
            ("max_datagram_queue_bytes", "134217729"),
            ("max_inbound_i2np_queue", "0"),
            ("handshake_timeout_ms", "4999"),
            ("handshake_timeout_ms", "60001"),
            ("idle_timeout_ms", "0"),
            ("scheduler_poll_max_ms", "9"),
            ("scheduler_poll_max_ms", "1001"),
        ] {
            let text = format!("{}\n[ssu2]\n{} = {}\n", MINIMAL, field, value);
            assert!(
                Config::parse(&text).is_err(),
                "field {field} value {value} must be rejected"
            );
        }
        // Per-scope ceilings must not exceed the global pending ceiling.
        let text = format!(
            "{}\n[ssu2]\nmax_pending_handshakes = 4\nmax_pending_per_ip = 5\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic {
                field: "ssu2.pending_scopes",
                ..
            })
        ));
    }

    #[test]
    fn unknown_ssu2_fields_are_rejected() {
        let text = format!("{}\n[ssu2]\nunknown = true\n", MINIMAL);
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn ssu2_external_ipv4_refusals_and_acceptance() {
        let base = format!(
            "{}\n[ssu2]\nenabled = true\nbind_ipv4 = \"192.168.182.143\"\nport = 17654\npublic_bind = true\n",
            MINIMAL
        );
        for bad in [
            "external_ipv4 = \"192.168.182.143\"",
            "external_ipv4 = \"127.0.0.1\"",
            "external_ipv4 = \"0.0.0.0\"",
            "external_ipv4 = \"203.0.113.1\"",
        ] {
            let text = format!("{base}{bad}\n");
            assert!(
                Config::parse(&text).is_err(),
                "must refuse external_ipv4 in {bad}"
            );
        }
        let publish = format!("{base}external_ipv4 = \"8.8.8.8\"\npublish_bound_address = true\n");
        assert!(Config::parse(&publish).is_err());
        let private_lan = format!(
            "{}\n[ssu2]\nenabled = true\nqualification_profile = \"private_lan_qualification\"\nbind_ipv4 = \"192.168.10.25\"\nbind_ipv6 = \"\"\nport = 44123\nexternal_ipv4 = \"8.8.8.8\"\n",
            MINIMAL
        );
        assert!(Config::parse(&private_lan).is_err());
        let ok = format!("{base}external_ipv4 = \"8.8.8.8\"\n");
        let config = Config::parse(&ok).expect("valid external");
        assert_eq!(
            config.ssu2.external_ipv4,
            Some(std::net::Ipv4Addr::new(8, 8, 8, 8))
        );
    }

    // --- Local receipt export ---

    #[test]
    fn ssu2_local_receipt_export_is_absent_by_default() {
        let config = Config::parse(MINIMAL).expect("valid defaults");
        assert!(config.ssu2.qualification_receipt_path.is_none());
    }

    #[test]
    fn ssu2_local_receipt_export_requires_an_absolute_path() {
        let text = format!(
            "{}\n[ssu2]\nenabled = true\nbind_ipv4 = \"127.0.0.1\"\nport = 0\nqualification_receipt_path = \"relative/receipt.json\"\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { field, .. }) if field == "ssu2.qualification_receipt_path"
        ));
    }

    #[test]
    fn ssu2_local_receipt_export_requires_the_transport_to_be_enabled() {
        let text = format!(
            "{}\n[ssu2]\nenabled = false\nqualification_receipt_path = \"/tmp/i2pr-receipt.json\"\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { field, .. }) if field == "ssu2.qualification_receipt_path"
        ));
    }

    #[test]
    fn ssu2_local_receipt_export_accepts_an_absolute_path() {
        let text = format!(
            "{}\n[ssu2]\nenabled = true\nbind_ipv4 = \"127.0.0.1\"\nport = 0\nqualification_receipt_path = \"/tmp/i2pr-receipt.json\"\n",
            MINIMAL
        );
        let config = Config::parse(&text).expect("valid export configuration");
        assert_eq!(
            config.ssu2.qualification_receipt_path,
            Some(PathBuf::from("/tmp/i2pr-receipt.json"))
        );
    }

    // --- Service-tunnel foundation ---

    fn service_b32() -> String {
        format!("{}.b32.i2p", "a".repeat(52))
    }

    #[test]
    fn service_tunnels_disabled_by_default() {
        let config = Config::parse(MINIMAL).expect("valid defaults");
        assert!(!config.service_tunnels.enabled);
        assert!(config.service_tunnels.tunnels.is_empty());
        assert!(config.service_tunnels.aliases.is_empty());
    }

    #[test]
    fn unknown_service_tunnels_fields_are_rejected() {
        let text = format!("{}\n[service_tunnels]\nunknown = true\n", MINIMAL);
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"a\"\nkind = \"generic-client\"\nunknown = true\n",
            MINIMAL
        );
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn non_loopback_local_listener_rejected() {
        for listener in ["0.0.0.0:8080", "192.168.1.10:8080", "8.8.8.8:53"] {
            let text = format!(
                "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"generic-client\"\nlistener = \"{}\"\ndestination = \"{}\"\n",
                MINIMAL,
                listener,
                service_b32()
            );
            assert!(
                matches!(
                    Config::parse(&text),
                    Err(ConfigError::Semantic {
                        field: "service_tunnels.tunnel.listener",
                        ..
                    })
                ),
                "listener {listener} must be rejected"
            );
        }
        // Loopback listeners validate structurally (disabled tunnels
        // are accepted; enabled tunnels are rejected as
        // not-yet-available in a separate test).
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"generic-client\"\nlistener = \"127.0.0.1:8080\"\ndestination = \"{}\"\n",
            MINIMAL,
            service_b32()
        );
        Config::parse(&text).expect("loopback listener validates");
    }

    #[test]
    fn non_loopback_server_tcp_target_rejected() {
        for target in ["192.168.1.10:9090", "0.0.0.0:9090"] {
            let text = format!(
                "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"srv\"\nkind = \"generic-server\"\ntarget = \"{}\"\n",
                MINIMAL, target
            );
            assert!(
                matches!(
                    Config::parse(&text),
                    Err(ConfigError::Semantic {
                        field: "service_tunnels.tunnel.target",
                        ..
                    })
                ),
                "target {target} must be rejected"
            );
        }
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"srv\"\nkind = \"generic-server\"\ntarget = \"127.0.0.1:9090\"\n",
            MINIMAL
        );
        Config::parse(&text).expect("loopback target validates");
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"srv\"\nkind = \"generic-server\"\ntarget = \"unix:/run/i2pr/service.sock\"\n",
            MINIMAL
        );
        Config::parse(&text).expect("unix target validates as a path value");
    }

    #[test]
    fn service_group_config_applies_to_server_destinations() {
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"web\"\nkind = \"generic-server\"\ntarget = \"127.0.0.1:9090\"\ngroup = \"public-services\"\ninbound_port = 80\n",
            MINIMAL
        );
        let config = Config::parse(&text).expect("explicit server group is valid");
        assert!(matches!(
            &config.service_tunnels.tunnels.tunnels[0].policy,
            i2pr_service_tunnels::DestinationPolicy::SharedGroup(group)
                if group.as_str() == "public-services"
        ));
    }

    #[test]
    fn enabled_service_tunnel_accepted_for_generic_client() {
        // Enables generic-client and generic-server; only
        // HTTP/SOCKS/IRC remain not-yet-available.
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"generic-client\"\nenabled = true\nlistener = \"127.0.0.1:8080\"\ndestination = \"{}\"\n",
            MINIMAL,
            service_b32()
        );
        let config = Config::parse(&text).expect("generic-client must accept");
        assert_eq!(config.service_tunnels.tunnels.len(), 1);
        assert!(config.service_tunnels.tunnels.tunnels[0].enabled);
    }

    #[test]
    fn enabled_non_generic_service_tunnel_rejected_as_not_yet_available() {
        // Irc-server is now accepted. There is no
        // further kind kept behind the not-yet-available gate;
        // a hypothetical kind remains rejected so the gate test
        // stays meaningful.
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"web-server\"\nenabled = true\ntarget = \"127.0.0.1:9090\"\n",
            MINIMAL
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));
    }

    #[test]
    fn enabled_http_client_service_tunnel_is_accepted() {
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"http-client\"\nenabled = true\nlistener = \"127.0.0.1:8080\"\ndestination = \"{}\"\n",
            MINIMAL,
            service_b32()
        );
        let config = Config::parse(&text).expect("http-client must accept");
        assert!(config.service_tunnels.tunnels.tunnels[0].enabled);
    }

    #[test]
    fn enabled_socks5_client_service_tunnel_is_accepted() {
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"socks5-client\"\nenabled = true\nlistener = \"127.0.0.1:8080\"\ndestination = \"{}\"\n",
            MINIMAL,
            service_b32()
        );
        let config = Config::parse(&text).expect("socks5-client must accept");
        assert!(config.service_tunnels.tunnels.tunnels[0].enabled);
    }

    #[test]
    fn enabled_irc_client_service_tunnel_is_accepted() {
        // Enables irc-client as a real listener kind.
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"irc-client\"\nenabled = true\nlistener = \"127.0.0.1:8080\"\ndestination = \"{}\"\n",
            MINIMAL,
            service_b32()
        );
        let config = Config::parse(&text).expect("irc-client must accept");
        assert!(config.service_tunnels.tunnels.tunnels[0].enabled);
    }

    #[test]
    fn enabled_irc_server_service_tunnel_is_accepted() {
        // Enables irc-server as a real server kind.
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"irc-server\"\nenabled = true\ntarget = \"127.0.0.1:9090\"\n",
            MINIMAL
        );
        let config = Config::parse(&text).expect("irc-server must accept");
        assert!(config.service_tunnels.tunnels.tunnels[0].enabled);
    }

    #[test]
    fn duplicate_service_ids_and_listeners_rejected() {
        let b32 = service_b32();
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"generic-client\"\nlistener = \"127.0.0.1:8080\"\ndestination = \"{b32}\"\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"generic-client\"\nlistener = \"127.0.0.1:8081\"\ndestination = \"{b32}\"\n",
            MINIMAL
        );
        assert!(Config::parse(&text).is_err());
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"generic-client\"\nlistener = \"127.0.0.1:8080\"\ndestination = \"{b32}\"\n[[service_tunnels.tunnel]]\nid = \"beta\"\nkind = \"generic-client\"\nlistener = \"127.0.0.1:8080\"\ndestination = \"{b32}\"\n",
            MINIMAL
        );
        assert!(Config::parse(&text).is_err());
    }

    #[test]
    fn service_tunnel_bounds_enforced() {
        // Aggregate ceiling.
        let text = format!(
            "{}\n[service_tunnels]\nmax_active_connections = 0\n",
            MINIMAL
        );
        assert!(Config::parse(&text).is_err());
        let text = format!(
            "{}\n[service_tunnels]\nmax_active_connections = 1025\n",
            MINIMAL
        );
        assert!(Config::parse(&text).is_err());
        // Per-direction buffered bytes.
        let text = format!(
            "{}\n[service_tunnels]\nmax_buffered_bytes_per_direction = 0\n",
            MINIMAL
        );
        assert!(Config::parse(&text).is_err());
        // Unknown kind.
        let text = format!(
            "{}\n[service_tunnels]\n[[service_tunnels.tunnel]]\nid = \"alpha\"\nkind = \"http-server\"\n",
            MINIMAL
        );
        assert!(Config::parse(&text).is_err());
    }

    #[test]
    fn addressbook_section_defaults_to_disabled() {
        let config = Config::parse(MINIMAL).expect("minimal parses");
        assert!(!config.addressbook.enabled);
        assert_eq!(
            config.addressbook.state_dir,
            config.router.data_dir.join("addressbook")
        );
    }

    #[test]
    fn addressbook_section_resolves_state_dir() {
        // Explicit relative directories resolve under the data dir.
        let text = format!("{MINIMAL}\n[addressbook]\nenabled = true\nstate_dir = \"books\"\n");
        let config = Config::parse(&text).expect("relative dir");
        assert!(config.addressbook.enabled);
        assert_eq!(
            config.addressbook.state_dir,
            config.router.data_dir.join("books")
        );
        // Absolute directories pass through.
        let text =
            format!("{MINIMAL}\n[addressbook]\nenabled = true\nstate_dir = \"/tmp/abs-books\"\n");
        let config = Config::parse(&text).expect("absolute dir");
        assert_eq!(
            config.addressbook.state_dir,
            PathBuf::from("/tmp/abs-books")
        );
        // Empty and NUL-bearing directories fail shape validation.
        let text = format!("{MINIMAL}\n[addressbook]\nstate_dir = \"   \"\n");
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));
        // Unknown keys fail closed.
        let text = format!("{MINIMAL}\n[addressbook]\nfetch_command = \"curl\"\n");
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn addressbook_subscriptions_require_an_i2p_host_and_an_enabled_book() {
        let text = format!(
            "{MINIMAL}\n[addressbook]\nenabled = true\nsubscriptions = [\"http://notbob.i2p/hosts.txt\", \"http://i2p-projekt.i2p/hosts.txt\"]\n"
        );
        let config = Config::parse(&text).expect("shipped subscriptions");
        assert_eq!(config.addressbook.subscriptions.len(), 2);
        let text = format!(
            "{MINIMAL}\n[addressbook]\nenabled = true\nsubscriptions = [\"http://example.com/hosts.txt\"]\n"
        );
        assert!(Config::parse(&text).is_err());
        let text = format!(
            "{MINIMAL}\n[addressbook]\nenabled = false\nsubscriptions = [\"http://notbob.i2p/hosts.txt\"]\n"
        );
        assert!(Config::parse(&text).is_err());
    }

    /// Writes a fresh self-signed PEM identity pair into the
    /// directory for TLS policy tests, returning the paths plus a
    /// pinned-certificates bundle holding the same certificate.
    fn write_tls_identity(dir: &std::path::Path) -> (PathBuf, PathBuf, PathBuf) {
        let certified =
            rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()]).expect("fixture cert");
        let cert_path = dir.join("tls-cert.pem");
        let key_path = dir.join("tls-key.pem");
        let pins_path = dir.join("tls-pins.pem");
        std::fs::write(&cert_path, certified.cert.pem().as_bytes()).expect("write cert");
        std::fs::write(&key_path, certified.key_pair.serialize_pem().as_bytes())
            .expect("write key");
        std::fs::write(&pins_path, certified.cert.pem().as_bytes()).expect("write pins");
        (cert_path, key_path, pins_path)
    }

    #[test]
    fn service_tls_policy_parses_pins_identity_and_rejections() {
        let directory = tempdir().expect("temp directory");
        let (cert_path, key_path, pins_path) = write_tls_identity(directory.path());
        // Pinned certificates alone build a verifying policy.
        let text = format!(
            "{MINIMAL}\n[service_tunnels.tls]\npinned_certificates_path = {:?}\n",
            pins_path.to_string_lossy()
        );
        let config = Config::parse(&text).expect("pin policy parses");
        let policy = config.service_tunnels.tls_policy.expect("policy present");
        assert_eq!(policy.policy().verify_mode(), "pin");
        assert!(policy.policy().identity_expires_unix().is_none());
        // A provisioned identity loads with a real expiry.
        let text = format!(
            "{MINIMAL}\n[service_tunnels.tls]\ncertificate_path = {:?}\nprivate_key_path = {:?}\npinned_certificates_path = {:?}\n",
            cert_path.to_string_lossy(),
            key_path.to_string_lossy(),
            pins_path.to_string_lossy(),
        );
        let config = Config::parse(&text).expect("identity policy parses");
        let policy = config.service_tunnels.tls_policy.expect("policy present");
        let expires = policy
            .policy()
            .identity_expires_unix()
            .expect("expiry surfaces");
        assert!(expires > 1_700_000_000, "expiry is a real Unix time");
        // Absent policy stays absent.
        let config = Config::parse(MINIMAL).expect("minimal parses");
        assert!(config.service_tunnels.tls_policy.is_none());
        // Lone identity halves and empty policies fail.
        let text = format!(
            "{MINIMAL}\n[service_tunnels.tls]\ncertificate_path = {:?}\n",
            cert_path.to_string_lossy()
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));
        let text = format!("{MINIMAL}\n[service_tunnels.tls]\n");
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));
        // Unknown keys fail closed.
        let text = format!("{MINIMAL}\n[service_tunnels.tls]\ntrust_anchor = true\n");
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn console_defaults_to_disabled_on_loopback() {
        let config = Config::parse(MINIMAL).expect("minimal config parses");
        assert!(!config.console.enabled, "console must be off by default");
        assert!(config.console.bind_address.is_loopback());
        assert_eq!(
            config.console.theme,
            i2pr_console::theme::DEFAULT_THEME_NAME.to_string()
        );
        assert!(config.console.max_connections > 0);
        assert!(config.console.bind_socket().ip().is_loopback());
    }

    #[test]
    fn console_block_is_read_when_present() {
        let text = format!(
            "{MINIMAL}\n[console]\nenabled = true\nbind_address = \"127.0.0.1\"\nport = 7071\ntheme = \"i2pr-midnight\"\nmax_connections = 4\n"
        );
        let config = Config::parse(&text).expect("console block parses");
        assert!(config.console.enabled);
        assert_eq!(config.console.port, 7071);
        assert_eq!(config.console.theme, "i2pr-midnight");
        assert_eq!(config.console.max_connections, 4);
    }

    #[test]
    fn console_rejects_non_loopback_bind_address() {
        for address in ["0.0.0.0", "10.0.0.1", "192.168.1.10"] {
            let text =
                format!("{MINIMAL}\n[console]\nenabled = true\nbind_address = \"{address}\"\n");
            assert!(
                matches!(Config::parse(&text), Err(ConfigError::Semantic { .. })),
                "{address} must be rejected"
            );
        }
        // A non-IP literal is also rejected.
        let text = format!("{MINIMAL}\n[console]\nenabled = true\nbind_address = \"localhost\"\n");
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));
    }

    #[test]
    fn console_rejects_unknown_theme_identifiers() {
        let text = format!("{MINIMAL}\n[console]\nenabled = true\ntheme = \"no-such-palette\"\n");
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));
    }

    #[test]
    fn console_rejects_out_of_range_connection_ceilings() {
        for value in ["0", "65"] {
            let text = format!("{MINIMAL}\n[console]\nenabled = true\nmax_connections = {value}\n");
            assert!(
                matches!(Config::parse(&text), Err(ConfigError::Semantic { .. })),
                "{value} must be rejected"
            );
        }
        // A value that does not fit the field type fails closed at decode
        // time rather than being truncated into the accepted range.
        let text = format!("{MINIMAL}\n[console]\nenabled = true\nmax_connections = 4294967296\n");
        assert!(Config::parse(&text).is_err());
    }

    #[test]
    fn console_rejects_unknown_keys() {
        let text = format!("{MINIMAL}\n[console]\nenabled = true\npublic_expose = true\n");
        assert!(matches!(Config::parse(&text), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn console_connection_ceiling_respects_the_router_task_budget() {
        // A budget smaller than the console ceiling must refuse the
        // configuration even though 64 is inside the console's own range.
        let text = format!(
            "{MINIMAL}\n[limits]\nmax_tasks = 8\nmax_buffered_bytes = 1048576\n\
             \n[console]\nenabled = true\nmax_connections = 16\n"
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));
        // The same ceiling fits a default-sized budget.
        let text = format!("{MINIMAL}\n[console]\nenabled = true\nmax_connections = 16\n");
        assert!(Config::parse(&text).is_ok());
    }

    #[test]
    fn console_auth_requires_real_credential_material() {
        // `auth = true` with nothing configured must fail rather than
        // silently accepting an empty password.
        let text = format!("{MINIMAL}\n[console]\nenabled = true\nauth = true\n");
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));

        // An explicitly empty password is refused for the same reason.
        let text = format!("{MINIMAL}\n[console]\nenabled = true\nauth = true\npassword = \"\"\n");
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));

        // A real password is converted to a verifier at parse time and the
        // plaintext does not survive into the normalized configuration.
        let text =
            format!("{MINIMAL}\n[console]\nenabled = true\nauth = true\npassword = \"hunter2\"\n");
        let config = Config::parse(&text).expect("console auth parses");
        assert!(config.console.auth);
        let hash = config
            .console
            .password_hash
            .as_ref()
            .expect("verifier present")
            .as_str()
            .to_string();
        assert!(
            hash.starts_with("$argon2id$"),
            "unexpected verifier form: {hash}"
        );
        // The plaintext must not be recoverable from the snapshot.
        assert!(!format!("{config:?}").contains("hunter2"));
        assert!(!hash.contains("hunter2"));
    }

    #[test]
    fn console_prehashed_verifier_is_validated_at_parse_time() {
        let text = format!(
            "{MINIMAL}\n[console]\nenabled = true\nauth = true\npassword_hash = \"not-a-phc-string\"\n"
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));

        // A non-Argon2id algorithm is refused.
        let text = format!(
            "{MINIMAL}\n[console]\nenabled = true\nauth = true\npassword_hash = \"$argon2i$v=19$m=65536,t=2,p=1$c29tZXNhbHQ$CTFhFdXPJO1aFaMaO6Mm5c8y7cJHAph8ArZWb2GRPPc\"\n"
        );
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));
    }

    #[test]
    fn console_credential_without_auth_is_a_configuration_error() {
        // Credentials present while auth is off would be a dormant
        // backdoor waiting for a flag flip.
        let text = format!("{MINIMAL}\n[console]\nenabled = true\npassword = \"hunter2\"\n");
        assert!(matches!(
            Config::parse(&text),
            Err(ConfigError::Semantic { .. })
        ));
    }

    #[test]
    fn console_session_and_throttle_bounds_are_validated() {
        // Zero sessions, an absolute window shorter than the idle window,
        // and a zero-failure throttle are all refused.
        let cases = [
            "max_sessions = 0\n",
            "session_idle_secs = 40000\n",
            "session_absolute_secs = 60\n",
            "login_max_failures = 0\n",
            "login_window_secs = 0\n",
        ];
        for case in cases {
            let text = format!("{MINIMAL}\n[console]\nenabled = true\n{case}");
            assert!(
                matches!(Config::parse(&text), Err(ConfigError::Semantic { .. })),
                "{case} must be refused"
            );
        }
    }

    #[test]
    fn sam_listener_defaults_stay_loopback_disabled_on_the_conventional_port() {
        // The conventional default SAM endpoint is pinned here, host-free, so
        // the black-box lifecycle row can assert the daemon binds nothing
        // without probing a specific host-global port.
        assert!(!default_sam_enabled());
        assert_eq!(default_sam_port(), 7656);
        assert_eq!(default_sam_udp_port(), 7655);
        assert_eq!(default_sam_bind_address(), "127.0.0.1");
        let config = Config::parse(MINIMAL).expect("minimal config parses");
        assert!(!config.sam.enabled);
        assert_eq!(config.sam.port, 7656);
        assert_eq!(config.sam.udp_port, 7655);
        assert_eq!(
            config.sam.bind_address,
            std::net::IpAddr::from([127, 0, 0, 1])
        );
    }
}
