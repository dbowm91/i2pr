//! Daemon bootstrap state machine.
//!
//! The bootstrap state machine owns the bounded startup/readiness
//! pipeline for the `i2pr` daemon. It composes the
//! surfaces (`RouterInfoStore`, `LocalRouterInfoBuilder`,
//! `ReseedSignerTrustSet`) without owning a runtime, sockets, or
//! tunnels. It exposes:
//!
//! - a bounded set of typed [`BootstrapState`] values;
//! - a [`BootstrapPolicy`] for cache-sufficient/reseed-required
//!   thresholds;
//! - a [`Bootstrap`] owner that runs cache + optional reseed through
//!   the composition owner and produces a sanitized
//!   [`BootstrapReport`];
//! - privacy-safe [`BootstrapSnapshot`] diagnostics for the daemon
//!   service graph;
//!
//! The module is deliberately synchronous and runtime-neutral. The
//! daemon composition root composes it with the supervisor; the
//! runtime-owned service is registered without re-running any of the
//! pipeline stages.

#![forbid(unsafe_code)]

use std::fmt;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use i2pr_netdb::{
    InsertOutcome, LocalRouterInfo, LocalRouterInfoBuilder, ReseedSignatureType, ReseedSignerId,
    ReseedSignerTrustSet, RouterHash, RouterInfoStore, RouterInfoStoreConfig, RouterInfoStoreStats,
    TrustedSigner, UnsolicitedStoreOutcome, UnsolicitedStorePolicy, ValidationContext,
    handle_unsolicited_databasestore, trust_signer_from_certificate,
};
use i2pr_netdb_persist::{
    CacheLoader, CacheLoaderReport, ReseedBundleReport, ReseedIngestLimits, ReseedIngestor,
    ReseedSummary,
};
use i2pr_proto::{Date, Mapping};
use i2pr_storage::cache_seam::ByteCache;
use thiserror::Error;

use crate::config::{Config, ReseedConfig, ReseedSourceConfig};
use crate::integration_snapshot::{self, NetDbIntegrationTracker};

/// Maximum byte count for a single reseed bundle acquisition. The
/// hard ceiling matches the SU3 single-file cap and stops
/// runaway allocations regardless of operator configuration.
pub const MAX_RESEED_BYTES_HARD: usize = 16 * 1024 * 1024;
const MAX_RESEED_SIGNER_CERTIFICATE_BYTES: usize = 64 * 1024;
/// Ceiling for one configured signer identifier, matching the config
/// validator's own bound so the audit and the parser agree.
const MAX_RESEED_SIGNER_ID_BYTES: usize = 256;

/// Maximum validated RouterInfos copied into the daemon's group-provider
/// bootstrap handoff.
pub const MAX_GROUP_PROVIDER_ROUTER_INFOS: usize = 256;

/// Bounded bootstrap state vocabulary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootstrapState {
    /// The NetDB store and cache are empty.
    Empty,
    /// The cached record count meets the policy minimum.
    CacheSufficient,
    /// The cached record count is below the policy minimum.
    ReseedRequired,
    /// The reseed pipeline is currently executing.
    Reseeding,
    /// The bootstrap pipeline finished with a healthy store.
    ReadyForNetworkIntegration,
    /// The bootstrap pipeline finished but the store is degraded.
    DegradedInsufficientPeers,
    /// The bootstrap pipeline failed closed.
    Failed,
}

impl BootstrapState {
    /// Returns `true` when the state machine has reached a terminal
    /// bootstrap state.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::ReadyForNetworkIntegration | Self::DegradedInsufficientPeers | Self::Failed
        )
    }
}

impl fmt::Display for BootstrapState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Empty => "empty",
            Self::CacheSufficient => "cache-sufficient",
            Self::ReseedRequired => "reseed-required",
            Self::Reseeding => "reseeding",
            Self::ReadyForNetworkIntegration => "ready-for-network-integration",
            Self::DegradedInsufficientPeers => "degraded-insufficient-peers",
            Self::Failed => "failed",
        };
        formatter.write_str(label)
    }
}

/// Typed bootstrap pipeline failure.
#[derive(Debug, Error)]
pub enum BootstrapError {
    /// The data directory could not be prepared.
    #[error("bootstrap failed to prepare data directory: {0}")]
    PrepareDataDir(String),
    /// The reseed trust set could not be loaded from the
    /// configured signer certificates.
    #[error("bootstrap failed to load reseed trust set: {0}")]
    ReseedTrustSet(String),
    /// The reseed ingestion pipeline failed.
    #[error("bootstrap reseed ingestion failed: {0}")]
    Reseed(String),
    /// The local RouterInfo could not be constructed or validated.
    #[error("bootstrap local router info construction failed: {0}")]
    LocalRouterInfo(String),
}

/// Policy values used by the bootstrap state machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootstrapPolicy {
    /// Minimum record count required for `CacheSufficient`.
    pub min_router_infos: usize,
    /// Minimum floodfill advertiser count required for
    /// `ReadyForNetworkIntegration`.
    pub min_floodfill_advertisers: usize,
    /// Whether reseed is allowed to run.
    pub reseed_enabled: bool,
}

impl BootstrapPolicy {
    /// Derives the policy from the validated `Config`.
    pub fn from_config(config: &Config) -> Self {
        Self {
            min_router_infos: config.netdb.min_router_infos,
            min_floodfill_advertisers: config.netdb.min_floodfill_advertisers,
            reseed_enabled: config.reseed.enabled,
        }
    }
}

/// Whether an enabled reseed may open one HTTPS fetch.
///
/// The two thresholds are the existing NetDB keys. A store that is already
/// at or above both does not fetch. A disabled reseed never fetches, even
/// when the store is empty. Either unmet threshold is enough to fetch once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReseedSparsity {
    /// Reseed is disabled. The fetch function is not called.
    Disabled,
    /// Both thresholds are already met. The fetch function is not called.
    Sufficient,
    /// At least one threshold is unmet. One fetch may run.
    Sparse {
        /// The validated router count is below `netdb.min_router_infos`.
        routers: bool,
        /// The floodfill-advertiser count is below
        /// `netdb.min_floodfill_advertisers`.
        floodfills: bool,
    },
}

impl ReseedSparsity {
    /// Whether this decision may call the online reseed fetch.
    pub const fn fetches(self) -> bool {
        matches!(self, Self::Sparse { .. })
    }
}

/// The three sparsity counters. A disabled reseed increments none of them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReseedSparsityCounters {
    /// Fetches skipped because both thresholds were already met.
    pub reseed_skipped_sufficient: u64,
    /// Fetches attempted because the router count was below its threshold.
    pub reseed_attempted_sparse_routers: u64,
    /// Fetches attempted because the floodfill count was below its threshold.
    pub reseed_attempted_sparse_floodfills: u64,
}

impl ReseedSparsityCounters {
    /// Records one decision. A decision that is sparse for both reasons
    /// increments both attempt counters and still authorizes one fetch.
    pub fn record(mut self, decision: ReseedSparsity) -> Self {
        match decision {
            ReseedSparsity::Disabled => {}
            ReseedSparsity::Sufficient => {
                self.reseed_skipped_sufficient = self.reseed_skipped_sufficient.saturating_add(1);
            }
            ReseedSparsity::Sparse {
                routers,
                floodfills,
            } => {
                if routers {
                    self.reseed_attempted_sparse_routers =
                        self.reseed_attempted_sparse_routers.saturating_add(1);
                }
                if floodfills {
                    self.reseed_attempted_sparse_floodfills =
                        self.reseed_attempted_sparse_floodfills.saturating_add(1);
                }
            }
        }
        self
    }
}

/// Decides whether the online reseed fetch may run.
///
/// `min_router_infos` and `min_floodfill_advertisers` are the configured
/// NetDB thresholds. This function does not invent a second threshold and
/// does not read the network.
pub fn reseed_sparsity(
    reseed_enabled: bool,
    record_count: usize,
    floodfill_advertisers: usize,
    min_router_infos: usize,
    min_floodfill_advertisers: usize,
) -> ReseedSparsity {
    if !reseed_enabled {
        return ReseedSparsity::Disabled;
    }
    let routers = record_count < min_router_infos;
    let floodfills = floodfill_advertisers < min_floodfill_advertisers;
    if routers || floodfills {
        ReseedSparsity::Sparse {
            routers,
            floodfills,
        }
    } else {
        ReseedSparsity::Sufficient
    }
}

/// Typed reason a configured reseed anchor failed the trust rules.
///
/// The anchor audit and `build_trust_set` share **one**
/// verification rule, so an anchor the pre-flight refuses can never be
/// admitted at start-up and vice versa. Each reason is a stable label the
/// operator can act on; none of them carries a path, a key or a payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AnchorRefusal {
    /// The certificate path did not resolve to a regular, non-symlink file.
    NotRegularFile,
    /// The certificate file was empty or over its byte ceiling.
    Oversize,
    /// The certificate file could not be read.
    Unreadable,
    /// The bytes are not a DER X.509 certificate.
    Unparseable,
    /// The certificate does not carry exactly one subject CN, or the CN
    /// does not equal the configured signer identifier.
    CommonNameMismatch,
    /// Two sources name the same signer.
    DuplicateSignerId,
    /// The signer identifier is empty or over its byte ceiling.
    SignerIdInvalid,
    /// The certificate does not carry a usable RSA-SHA512 key.
    UnusableSigningKey,
}

impl AnchorRefusal {
    /// Stable operator-facing label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::NotRegularFile => "not-a-bounded-regular-file",
            Self::Oversize => "empty-or-oversize",
            Self::Unreadable => "unreadable",
            Self::Unparseable => "unparseable",
            Self::CommonNameMismatch => "common-name-mismatch",
            Self::DuplicateSignerId => "duplicate-signer-id",
            Self::SignerIdInvalid => "signer-id-invalid",
            Self::UnusableSigningKey => "unusable-signing-key",
        }
    }
}

impl fmt::Display for AnchorRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// One stable reason with the number of anchors it refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnchorRefusalCount {
    /// The stable reason label.
    pub reason: &'static str,
    /// How many configured anchors it refused.
    pub count: usize,
}

/// Typed refusal of the router's **participation claim**.
///
/// This is a claim gate, not a listener gate. A router whose
/// validated peer set is empty still starts, still binds its configured
/// loopback listeners, and still answers its operator surfaces; it simply
/// does not represent itself as a participant of a network it cannot see.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParticipationRefused {
    /// No validated RouterInfo is in the NetDB: the router has no peer to
    /// name itself to and no peer to serve.
    NoPeerSet,
}

impl ParticipationRefused {
    /// Stable operator-facing label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::NoPeerSet => "no-peer-set",
        }
    }

    /// The operator facing remedy, printed by `check-config`-style output
    /// and documented in `docs/operations/bootstrap-first-peers.md`.
    pub const fn remedy(self) -> &'static str {
        match self {
            Self::NoPeerSet => {
                "configure at least one pinned reseed anchor and run the router once"
            }
        }
    }
}

impl fmt::Display for ParticipationRefused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// The router's participation posture after the bounded bootstrap pipeline.
///
/// Derived from the snapshot with one pure function, so there is exactly
/// one authority for the question and no field that can go stale.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParticipationPosture {
    /// The validated peer set is non-empty; participation claims are
    /// admitted.
    Claimable {
        /// How many validated peers the NetDB holds.
        validated_peers: usize,
    },
    /// Participation claims are refused with a typed reason.
    Refused(ParticipationRefused),
}

impl ParticipationPosture {
    /// Derives the posture from a settled snapshot.
    pub fn from_snapshot(snapshot: &BootstrapSnapshot) -> Self {
        if snapshot.record_count == 0 {
            Self::Refused(ParticipationRefused::NoPeerSet)
        } else {
            Self::Claimable {
                validated_peers: snapshot.record_count,
            }
        }
    }

    /// Whether the router may represent itself as a participant.
    pub const fn is_claimable(self) -> bool {
        matches!(self, Self::Claimable { .. })
    }

    /// The refusal, when claims are refused.
    pub const fn refusal(self) -> Option<ParticipationRefused> {
        match self {
            Self::Claimable { .. } => None,
            Self::Refused(reason) => Some(reason),
        }
    }

    /// How many validated peers the posture rests on.
    pub const fn validated_peers(self) -> usize {
        match self {
            Self::Claimable { validated_peers } => validated_peers,
            Self::Refused(_) => 0,
        }
    }
}

/// Bounded diagnostic snapshot the daemon service graph emits.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BootstrapSnapshot {
    /// Current bootstrap state.
    pub state: BootstrapState,
    /// Total record count.
    pub record_count: usize,
    /// Total encoded byte count.
    pub encoded_bytes: usize,
    /// Number of records that advertise the `f` capability.
    pub floodfill_advertisers: usize,
    /// Number of reseed attempts that have been made.
    pub reseed_attempts: usize,
    /// Bounded last-reseed summary, when at least one attempt ran.
    pub last_reseed_summary: Option<ReseedSummary>,
    /// Reseed anchors the operator configured, one per `[[reseed.sources]]`.
    ///
    /// The audit is per bootstrap run and is reported with the
    /// snapshot, so an operator sees whether the anchor set is empty, which
    /// anchors verified, and why the rest did not — before and after the
    /// router ever makes a network call.
    pub anchors_configured: usize,
    /// Anchors whose certificate satisfied the trust rules.
    pub anchors_verified: usize,
    /// Anchors that failed the trust rules, by stable reason.
    pub anchor_refusals: Vec<AnchorRefusalCount>,
    /// Reseed bundles the daemon acquired from a configured anchor this run.
    ///
    /// Zero is a fact: it says no bundle was carried into the pipeline, not
    /// that the pipeline failed.
    pub anchor_bundles_acquired: usize,
}

impl BootstrapSnapshot {
    /// The router's participation posture implied by this snapshot.
    ///
    /// The posture is **derived**, never stored, so it cannot go
    /// stale against the counts it rests on.
    pub fn participation(&self) -> ParticipationPosture {
        ParticipationPosture::from_snapshot(self)
    }
}

impl Default for BootstrapSnapshot {
    fn default() -> Self {
        Self {
            state: BootstrapState::Empty,
            record_count: 0,
            encoded_bytes: 0,
            floodfill_advertisers: 0,
            reseed_attempts: 0,
            last_reseed_summary: None,
            anchors_configured: 0,
            anchors_verified: 0,
            anchor_refusals: Vec::new(),
            anchor_bundles_acquired: 0,
        }
    }
}

/// Bounded result of one full bootstrap run.
#[derive(Clone, Debug)]
pub struct BootstrapReport {
    /// Final bootstrap state.
    pub final_state: BootstrapState,
    /// Bounded diagnostics.
    pub snapshot: BootstrapSnapshot,
    /// Sanitized per-file cache loader report, when the cache existed.
    pub cache_report: Option<CacheLoaderReport>,
    /// Last reseed bundle report, when a reseed attempt ran.
    pub reseed_report: Option<ReseedBundleReport>,
    /// Sanitized per-attempt reseed outcomes.
    pub reseed_attempts: Vec<ReseedAttemptSummary>,
}

/// Summary of a single reseed attempt. Persisted in the report so
/// callers can audit what each bounded run did without retaining
/// payloads, keys, or full RouterInfo bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReseedAttemptSummary {
    /// Sequence number (1-based).
    pub attempt: usize,
    /// One-line outcome label.
    pub outcome: &'static str,
    /// Total records observed.
    pub total: usize,
    /// Records accepted and inserted.
    pub accepted: usize,
    /// Records rejected at the filename hash.
    pub rejected_filename: usize,
    /// Records rejected at decode.
    pub rejected_decode: usize,
    /// Records rejected at validation.
    pub rejected_validation: usize,
}

/// The daemon bootstrap owner.
///
/// The owner runs once during startup and produces a bounded
/// [`BootstrapReport`]. It owns no Tokio tasks; the daemon service
/// graph consumes the report and registers a long-lived supervisor
/// service that observes the resulting `RouterInfoStore` and
/// `LocalRouterInfo` snapshots.
pub struct Bootstrap {
    store: RouterInfoStore,
    local: Option<LocalRouterInfo>,
    snapshot: BootstrapSnapshot,
    cache_report: Option<CacheLoaderReport>,
    reseed_report: Option<ReseedBundleReport>,
    reseed_attempts: Vec<ReseedAttemptSummary>,
    last_reseed_summary: Option<ReseedSummary>,
    reseed_config: ReseedConfig,
    reseed_offline_path: Option<std::path::PathBuf>,
    reseed_online_bundles: Vec<Vec<u8>>,
    data_dir: Option<PathBuf>,
    integration: NetDbIntegrationTracker,
}

impl Bootstrap {
    /// Constructs a new bootstrap owner with the supplied store
    /// configuration.
    pub fn new(store_config: RouterInfoStoreConfig, reseed_config: ReseedConfig) -> Self {
        Self {
            store: RouterInfoStore::with_config(store_config),
            local: None,
            snapshot: BootstrapSnapshot::default(),
            cache_report: None,
            reseed_report: None,
            reseed_attempts: Vec::new(),
            last_reseed_summary: None,
            reseed_config,
            reseed_offline_path: None,
            reseed_online_bundles: Vec::new(),
            data_dir: None,
            integration: NetDbIntegrationTracker::default(),
        }
    }

    /// Sets the optional offline reseed source path used by the
    /// offline reseed pipeline.
    pub fn with_offline_reseed_path(mut self, path: std::path::PathBuf) -> Self {
        self.reseed_offline_path = Some(path);
        self
    }

    /// Supplies one HTTPS-acquired bundle that was bounded and prevalidated
    /// before the bootstrap owner was constructed. The normal SU3 ingestion
    /// path still verifies it again before any cache write.
    pub fn with_online_reseed_bundle(mut self, bundle: Vec<u8>) -> Self {
        self.reseed_online_bundles = vec![bundle];
        self
    }

    /// Supplies every HTTPS-acquired bundle kept by one fetch pass.
    /// Each bundle is verified again before any cache write.
    pub fn with_online_reseed_bundles(mut self, bundles: Vec<Vec<u8>>) -> Self {
        self.reseed_online_bundles = bundles;
        self
    }

    /// Returns the populated store after the bootstrap run.
    pub fn store(&self) -> &RouterInfoStore {
        &self.store
    }

    /// Borrows the bounded NetDB mutably.
    ///
    /// The live NetDB discovery spine's RouterInfo-kind lookup
    /// inserts the signed record it resolved into this store, so the peer
    /// the exploration named becomes a peer the router can ask. The caller
    /// holds the bootstrap lock, so the store is never mutated concurrently.
    pub fn store_mut(&mut self) -> &mut RouterInfoStore {
        &mut self.store
    }

    /// Prunes the store with the supplied retention window and returns the
    /// number of records removed.
    ///
    /// The bootstrap's store is the router's NetDB. It is fed by
    /// every accepted unsolicited `DatabaseStore` and by the reseed
    /// pipeline, and `RouterInfoStore::insert` **refuses** at the quota and
    /// never evicts -- so a NetDB that filled up would refuse every new
    /// peer, permanently, and would keep a record the router's own
    /// validation policy would refuse to accept today.
    ///
    /// The prune is the tree's own explicit-prune operation:
    /// *explicit prune over silent eviction*), and the reported snapshot is
    /// refreshed so the router's own counts stay true. The window is
    /// supplied by the caller so the daemon has exactly one retention
    /// policy, derived from its own acceptance window. The operation is
    /// deterministic: the caller supplies `now`.
    pub fn prune(&mut self, now_ms: u64, window_ms: u64) -> usize {
        let removed = self.store.prune(Date::from_millis(now_ms), window_ms);
        let stats = self.store.stats();
        self.refresh_snapshot(stats);
        removed
    }

    /// Returns one peer's signing key from its **validated** RouterInfo.
    ///
    /// The SSU2 introducer (Bob) role owner must never trust a key
    /// that arrived on the wire. The key comes from a RouterInfo this NetDB
    /// already validated — `RouterInfoStore` admits only
    /// `ValidatedRouterInfo`, and there is no unchecked insert path.
    ///
    /// The answer is `None` for a peer this NetDB does not hold, so the
    /// role owner refuses the block rather than guessing. The critical
    /// section is one map lookup; the caller must not await while holding
    /// the bootstrap's lock.
    pub fn validated_signing_key(
        &self,
        peer_hash: &RouterHash,
    ) -> Option<i2pr_proto::SigningPublicKey> {
        self.store
            .get(peer_hash)
            .map(|record| record.router_info().router_identity().signing_key().clone())
    }

    /// Validates and applies an authenticated unsolicited RouterInfo store to
    /// the same bounded NetDB used by bootstrap. LeaseSet payloads are refused
    /// by the existing unsolicited-store policy.
    pub fn ingest_authenticated_router_store(
        &mut self,
        message: &i2pr_proto::DatabaseStoreMessage,
        now_ms: u64,
    ) -> Result<UnsolicitedStoreOutcome, i2pr_netdb::UnsolicitedStoreError> {
        let outcome = handle_unsolicited_databasestore(
            &mut self.store,
            message,
            UnsolicitedStorePolicy::Accept,
            ValidationContext::new(Date::from_millis(now_ms)),
        )?;
        let stats = self.store.stats();
        self.refresh_snapshot(stats);
        if matches!(
            outcome,
            UnsolicitedStoreOutcome::Inserted(InsertOutcome::Inserted | InsertOutcome::Replaced)
        ) {
            self.note_discovery_routerinfo_resolved(RouterHash::from_hash(message.key));
        }
        Ok(outcome)
    }

    fn persist_stored_router(&self, key: &RouterHash) {
        let Some(data_dir) = self.data_dir.as_deref() else {
            return;
        };
        let Some(validated) = self.store.get(key) else {
            return;
        };
        if let Err(error) = integration_snapshot::persist_validated_router_info(data_dir, validated)
        {
            tracing::warn!(
                reason = %error,
                "failed to persist a stored RouterInfo into the on-disk cache"
            );
        }
    }

    /// Floodfills stored after the post-load snapshot.
    pub fn integration_growth(&self) -> u32 {
        self.integration.new_floodfill_growth_count()
    }

    /// Whether the post-load snapshot has been taken for this process.
    pub fn integration_baseline_captured(&self) -> bool {
        self.integration.baseline_recorded()
    }

    /// Records one RouterInfo the discovery spine resolved, updates growth
    /// counters, persists into the on-disk cache when needed, and logs.
    pub fn note_discovery_routerinfo_resolved(&mut self, peer: RouterHash) {
        let Some(validated) = self.store.get(&peer).cloned() else {
            return;
        };
        let prefix = integration_snapshot::router_prefix_from_router_hash(&validated.key());
        if let Some(new_floodfills) = self
            .integration
            .note_stored_floodfill(&peer, validated.advertises_floodfill())
        {
            tracing::info!(
                floodfill_prefix = %prefix,
                new_floodfills,
                baseline_excluded = 1_u8,
                "new floodfill RouterInfo stored after post-load baseline"
            );
        }
        self.persist_stored_router(&peer);
    }

    /// Returns a bounded snapshot of validated RouterInfos for a daemon
    /// product that needs to build a private, authoritative candidate store.
    /// The snapshot is capped independently of the configured NetDB ceiling;
    /// callers cannot turn a large bootstrap store into an unbounded copy.
    pub fn validated_router_info_snapshot(&self) -> Vec<i2pr_netdb::ValidatedRouterInfo> {
        self.store
            .iter()
            .take(MAX_GROUP_PROVIDER_ROUTER_INFOS)
            .map(|(_, record)| record.clone())
            .collect()
    }

    /// Returns the floodfill advertisers the NetDB holds.
    ///
    /// The group provider's bounded snapshot is a **different**
    /// set -- the first records in router-hash order -- and the router's
    /// floodfill selection needs the **advertisers** themselves. A bound that
    /// is right for one consumer must not silently narrow another's
    /// authority.
    pub fn floodfill_advertiser_snapshot(&self) -> Vec<i2pr_netdb::ValidatedRouterInfo> {
        self.store.floodfill_advertiser_snapshot()
    }

    /// Returns the current local RouterInfo snapshot, if any.
    pub fn local(&self) -> Option<&LocalRouterInfo> {
        self.local.as_ref()
    }

    /// Returns the current snapshot.
    ///
    /// The snapshot is the **result of the last pipeline operation**, not a
    /// live view: the pipeline run, the reseed ingest and the prune
    /// refresh it, and nothing else does. A reader that needs the *live*
    /// peer-set fact asks the participation posture below, which reads the
    /// store directly.
    pub fn snapshot(&self) -> &BootstrapSnapshot {
        &self.snapshot
    }

    /// Returns the router's **live** participation posture.
    ///
    /// Discovery and unsolicited DatabaseStore inserts grow the
    /// validated set after the pipeline has finished, so a posture frozen at
    /// the last refresh would keep a router that has peers from ever
    /// claiming them. This reads the store's own statistics instead: one
    /// authority, always current, and it holds the caller's lock for the
    /// duration of a bounded count rather than a copy.
    pub fn participation(&self) -> ParticipationPosture {
        let validated_peers = self.store.stats().record_count;
        if validated_peers == 0 {
            ParticipationPosture::Refused(ParticipationRefused::NoPeerSet)
        } else {
            ParticipationPosture::Claimable { validated_peers }
        }
    }

    /// Runs the bounded pipeline:
    ///
    /// 1. revalidates the persistent cache through the
    ///    composition owner;
    /// 2. constructs and self-validates the local RouterInfo;
    /// 3. recomputes the bootstrap readiness state;
    /// 4. if the policy demands it, performs at most one bounded
    ///    reseed acquisition from the optional offline source;
    /// 5. persists any new validated remote RouterInfos the cache
    ///    loader did not already cover.
    ///
    /// `now_seconds` is the wall-clock time used for freshness checks
    /// and reseed signature verification. The pipeline does not
    /// read the wall clock itself.
    pub fn run(
        &mut self,
        data_dir: &Path,
        builder: &LocalRouterInfoBuilder<'_>,
        policy: BootstrapPolicy,
        now_seconds: u64,
    ) -> Result<BootstrapReport, BootstrapError> {
        i2pr_storage::IdentityStore::prepare_directory(data_dir)
            .map_err(|error| BootstrapError::PrepareDataDir(error.to_string()))?;
        self.data_dir = Some(data_dir.to_path_buf());
        self.run_cache_loader(data_dir, now_seconds)?;
        self.run_local(builder, now_seconds)?;
        let mut final_state = self.compute_state(policy);
        self.snapshot.state = final_state;
        let online_bundles = std::mem::take(&mut self.reseed_online_bundles);
        if policy.reseed_enabled && !online_bundles.is_empty() {
            // A bundle reaches this owner only after the daemon acquired it
            // over verified HTTPS from a configured anchor. Apply every kept
            // bundle, including one that does not by itself meet the minimum.
            self.snapshot.state = BootstrapState::Reseeding;
            for bundle in &online_bundles {
                self.snapshot.anchor_bundles_acquired =
                    self.snapshot.anchor_bundles_acquired.saturating_add(1);
                final_state = self.run_reseed_bundle(data_dir, policy, now_seconds, bundle)?;
            }
        } else if matches!(
            final_state,
            BootstrapState::Empty | BootstrapState::ReseedRequired
        ) && policy.reseed_enabled
        {
            self.snapshot.state = BootstrapState::Reseeding;
            final_state = self.run_offline_reseed(data_dir, policy, now_seconds)?;
        }
        self.snapshot.state = final_state;
        // Growth is measured from the store after the cache reload and the
        // reseed, before exploration stores anything. A floodfill the reseed
        // already placed is in this baseline and does not count as growth.
        self.integration.record_post_cache_load(&self.store);
        tracing::info!(
            post_load_cache_count = self.integration.post_load_cache_count(),
            "netdb baseline captured after cache reload and reseed"
        );
        // The anchor audit runs once, after the pipeline, on the
        // same configured set the trust rules admit. It makes no network
        // call and writes nothing; it is what makes "no peer set" explainable
        // as "no anchor" rather than as a silent empty NetDB.
        let (verified, configured, refusals) = audit_reseed_anchors(&self.reseed_config.sources);
        self.snapshot.anchors_configured = configured;
        self.snapshot.anchors_verified = verified;
        self.snapshot.anchor_refusals = refusals;
        let snapshot = self.snapshot.clone();
        Ok(BootstrapReport {
            final_state,
            snapshot,
            cache_report: self.cache_report.clone(),
            reseed_report: self.reseed_report.clone(),
            reseed_attempts: self.reseed_attempts.clone(),
        })
    }

    fn run_cache_loader(
        &mut self,
        data_dir: &Path,
        now_seconds: u64,
    ) -> Result<(), BootstrapError> {
        let cache = ByteCache::in_data_dir(data_dir);
        let loader = CacheLoader::new(cache);
        let now = Date::from_millis(now_seconds.saturating_mul(1000));
        let context = ValidationContext::new(now);
        let report = loader
            .load_into(&mut self.store, context)
            .map_err(|error| BootstrapError::PrepareDataDir(error.to_string()))?;
        let stats = self.store.stats();
        self.refresh_snapshot(stats);
        tracing::info!(
            cache_loaded_count = stats.record_count,
            "netdb cache loaded from disk"
        );
        self.cache_report =
            if report.entries_inspected == 0 && report.invalid == 0 && report.unreadable == 0 {
                None
            } else {
                Some(report)
            };
        Ok(())
    }

    fn run_local(
        &mut self,
        builder: &LocalRouterInfoBuilder<'_>,
        now_seconds: u64,
    ) -> Result<(), BootstrapError> {
        let published = Date::from_millis(now_seconds.saturating_mul(1000));
        let local = builder
            .build(published, Mapping::empty())
            .map_err(|error| BootstrapError::LocalRouterInfo(error.to_string()))?;
        self.local = Some(local);
        Ok(())
    }

    fn compute_state(&mut self, policy: BootstrapPolicy) -> BootstrapState {
        // The statistics are computed **once**. The snapshot
        // carries the same numbers, so the decision below and the snapshot
        // can never disagree.
        let stats = self.store.stats();
        self.refresh_snapshot(stats);
        if stats.record_count == 0 {
            return BootstrapState::Empty;
        }
        if stats.record_count < policy.min_router_infos {
            return BootstrapState::ReseedRequired;
        }
        if stats.floodfill_advertiser_count >= policy.min_floodfill_advertisers {
            BootstrapState::ReadyForNetworkIntegration
        } else {
            BootstrapState::CacheSufficient
        }
    }

    fn run_offline_reseed(
        &mut self,
        data_dir: &Path,
        policy: BootstrapPolicy,
        now_seconds: u64,
    ) -> Result<BootstrapState, BootstrapError> {
        let path = match self.reseed_offline_path.clone() {
            Some(path) => path,
            None => return Ok(self.compute_state(policy)),
        };
        let bundle = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => return Ok(self.compute_state(policy)),
        };
        self.run_reseed_bundle(data_dir, policy, now_seconds, &bundle)
    }

    fn run_reseed_bundle(
        &mut self,
        data_dir: &Path,
        policy: BootstrapPolicy,
        now_seconds: u64,
        bundle: &[u8],
    ) -> Result<BootstrapState, BootstrapError> {
        let trust = match build_trust_set(&self.reseed_config.sources) {
            Ok(trust) => trust,
            Err(error) => {
                self.reseed_attempts.push(ReseedAttemptSummary {
                    attempt: self.reseed_attempts.len() + 1,
                    outcome: "trust-set-load-failed",
                    total: 0,
                    accepted: 0,
                    rejected_filename: 0,
                    rejected_decode: 0,
                    rejected_validation: 0,
                });
                self.snapshot.reseed_attempts = self.reseed_attempts.len();
                return Err(error);
            }
        };
        let limits = ReseedIngestLimits {
            max_su3_bytes: self.reseed_config.max_su3_bytes.min(MAX_RESEED_BYTES_HARD),
            ..ReseedIngestLimits::default()
        };
        let now_ms = now_seconds.saturating_mul(1000);
        let context = ValidationContext::new(Date::from_millis(now_ms));
        let cache = ByteCache::in_data_dir(data_dir);
        let loader = CacheLoader::new(cache);
        let ingestor = ReseedIngestor::with_limits(&trust, limits);
        match ingestor.ingest_su3_into(bundle, now_seconds, context, &mut self.store, Some(&loader))
        {
            Ok(report) => {
                let summary = ReseedSummary::from(&report);
                self.reseed_report = Some(report);
                self.last_reseed_summary = Some(summary.clone());
                self.reseed_attempts.push(ReseedAttemptSummary {
                    attempt: self.reseed_attempts.len() + 1,
                    outcome: "completed",
                    total: summary.total,
                    accepted: summary.accepted,
                    rejected_filename: summary.rejected_filename,
                    rejected_decode: summary.rejected_decode,
                    rejected_validation: summary.rejected_validation,
                });
                self.snapshot.reseed_attempts = self.reseed_attempts.len();
                let stats = self.store.stats();
                self.refresh_snapshot(stats);
                Ok(self.compute_state(policy))
            }
            Err(error) => {
                let outcome = match &error {
                    i2pr_netdb_persist::reseed_ingest::ReseedIngestError::UnknownSigner => {
                        "unknown-signer"
                    }
                    i2pr_netdb_persist::reseed_ingest::ReseedIngestError::CertificateExpired => {
                        "certificate-expired"
                    }
                    i2pr_netdb_persist::reseed_ingest::ReseedIngestError::EmptyResult => {
                        "empty-result"
                    }
                    i2pr_netdb_persist::reseed_ingest::ReseedIngestError::Verification(_) => {
                        "verification-failed"
                    }
                };
                self.reseed_attempts.push(ReseedAttemptSummary {
                    attempt: self.reseed_attempts.len() + 1,
                    outcome,
                    total: 0,
                    accepted: 0,
                    rejected_filename: 0,
                    rejected_decode: 0,
                    rejected_validation: 0,
                });
                self.snapshot.reseed_attempts = self.reseed_attempts.len();
                Ok(self.compute_state(policy))
            }
        }
    }

    /// Refreshes the snapshot from the statistics the caller computed.
    ///
    /// The caller computes the statistics **once** and passes them
    /// in, so the snapshot's counts and the caller's counts are the same
    /// numbers by construction and no operation computes them twice.
    fn refresh_snapshot(&mut self, stats: RouterInfoStoreStats) {
        self.snapshot.record_count = stats.record_count;
        self.snapshot.encoded_bytes = stats.total_encoded_bytes;
        self.snapshot.floodfill_advertisers = stats.floodfill_advertiser_count;
        self.snapshot.last_reseed_summary = self.last_reseed_summary.clone();
    }

    /// Returns a typed snapshot suitable for the daemon service
    /// graph diagnostics.
    pub fn diagnostics(&self) -> BootstrapSnapshot {
        self.snapshot.clone()
    }

    /// Returns the number of remote RouterInfos currently in the store.
    pub fn remote_record_count(&self) -> usize {
        self.store.stats().record_count
    }

    /// Replaces the local RouterInfo snapshot. Used by the daemon
    /// composition root when it rebuilds the local record on schedule.
    pub fn replace_local(&mut self, local: LocalRouterInfo) {
        self.local = Some(local);
    }

    /// Returns the current local RouterHash, if any.
    pub fn local_hash(&self) -> Option<RouterHash> {
        self.local.as_ref().map(|local| local.router_hash())
    }

    /// Convenience accessor used by integration tests for the number
    /// of inserted remote RouterInfos that the cache loader
    /// counted during the last run.
    pub fn cache_inserted(&self) -> usize {
        self.cache_report
            .as_ref()
            .map(|report| report.inserted)
            .unwrap_or_default()
    }
}

/// An operator's reseed certificate that satisfied the trust rules.
struct VerifiedAnchor {
    /// The signer identifier the certificate's CN declares.
    signer_id: String,
    /// The bounded DER certificate bytes.
    certificate_der: Vec<u8>,
    /// Key validity bounds parsed from the certificate, in Unix seconds.
    not_before: u64,
    not_after: u64,
}

/// Verifies one configured anchor certificate against the trust rules.
///
/// This is the **one** rule. `build_trust_set` admits anchors
/// with it at start-up, and `audit_reseed_anchors` reports them with it, so
/// the pre-flight an operator runs and the admission the router performs
/// can never disagree. Bounded, symlink-refusing, DER-only and pinned to the
/// certificate's own CN -- none of that is re-implemented anywhere else.
fn verify_anchor_certificate(source: &ReseedSourceConfig) -> Result<VerifiedAnchor, AnchorRefusal> {
    if source.signer_id.is_empty() || source.signer_id.len() > MAX_RESEED_SIGNER_ID_BYTES {
        return Err(AnchorRefusal::SignerIdInvalid);
    }
    let metadata = std::fs::symlink_metadata(&source.certificate_path)
        .map_err(|_| AnchorRefusal::Unreadable)?;
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.len() > MAX_RESEED_SIGNER_CERTIFICATE_BYTES as u64
    {
        return Err(AnchorRefusal::NotRegularFile);
    }
    let file =
        std::fs::File::open(&source.certificate_path).map_err(|_| AnchorRefusal::Unreadable)?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    std::io::Read::take(file, (MAX_RESEED_SIGNER_CERTIFICATE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| AnchorRefusal::Unreadable)?;
    if bytes.is_empty() || bytes.len() > MAX_RESEED_SIGNER_CERTIFICATE_BYTES {
        return Err(AnchorRefusal::Oversize);
    }
    use x509_parser::prelude::{FromDer, X509Certificate};
    let (_, certificate) =
        X509Certificate::from_der(&bytes).map_err(|_| AnchorRefusal::Unparseable)?;
    let common_names = certificate.subject().iter_common_name().collect::<Vec<_>>();
    if common_names.len() != 1
        || common_names[0]
            .as_str()
            .map(|cn| cn != source.signer_id)
            .unwrap_or(true)
    {
        return Err(AnchorRefusal::CommonNameMismatch);
    }
    let rsa = i2pr_su3::rsa_signer_from_certificate(&source.signer_id, &bytes)
        .map_err(|_| AnchorRefusal::UnusableSigningKey)?;
    Ok(VerifiedAnchor {
        signer_id: source.signer_id.clone(),
        certificate_der: bytes,
        // `rsa_signer_from_certificate` already yields `u64` validity
        // bounds; converting again was a no-op clippy rightly rejects.
        not_before: rsa.not_before,
        not_after: rsa.not_after,
    })
}

/// Audits the configured reseed anchors without touching the network.
///
/// The operator's counters are *anchors configured*,
/// *validated* and *refused by reason*, and they are reported by the
/// snapshot the router already publishes. The audit makes no network call,
/// writes nothing, and holds no lock — it is a bounded read of the
/// configured certificate files that stops at `max_sources`.
pub fn audit_reseed_anchors(
    sources: &[ReseedSourceConfig],
) -> (usize, usize, Vec<AnchorRefusalCount>) {
    let mut verified = 0_usize;
    let mut seen: Vec<String> = Vec::new();
    let mut reasons: Vec<(&'static str, usize)> = Vec::new();
    let refuse = |reason: AnchorRefusal, reasons: &mut Vec<(&'static str, usize)>| match reasons
        .iter_mut()
        .find(|(label, _)| *label == reason.label())
    {
        Some((_, count)) => *count += 1,
        None => reasons.push((reason.label(), 1)),
    };
    for source in sources {
        match verify_anchor_certificate(source) {
            Ok(anchor) => {
                if seen.contains(&anchor.signer_id) {
                    refuse(AnchorRefusal::DuplicateSignerId, &mut reasons);
                    continue;
                }
                seen.push(anchor.signer_id);
                verified += 1;
            }
            Err(reason) => refuse(reason, &mut reasons),
        }
    }
    reasons.sort_by_key(|(label, _)| *label);
    let counts = reasons
        .into_iter()
        .map(|(reason, count)| AnchorRefusalCount { reason, count })
        .collect();
    (verified, sources.len(), counts)
}

/// Loads the signer trust set from the configured
/// certificate paths.
///
/// Every anchor is admitted through `verify_anchor_certificate`,
/// the same rule the operator's `reseed-anchors verify` pre-flight reports
/// with. A refusal keeps its typed reason and is mapped to the historical
/// `ReseedTrustSet` error so existing callers observe the same contract.
pub fn build_trust_set(
    sources: &[ReseedSourceConfig],
) -> Result<ReseedSignerTrustSet, BootstrapError> {
    let mut trust = ReseedSignerTrustSet::new();
    for source in sources {
        let anchor = verify_anchor_certificate(source).map_err(|reason| {
            BootstrapError::ReseedTrustSet(match reason {
                AnchorRefusal::NotRegularFile => {
                    "signer certificate is not a bounded regular file".to_owned()
                }
                AnchorRefusal::Oversize => {
                    "signer certificate is empty or exceeds its byte limit".to_owned()
                }
                AnchorRefusal::CommonNameMismatch => {
                    "configured signer identifier does not match the certificate CN".to_owned()
                }
                other => format!("signer certificate refused: {}", other.label()),
            })
        })?;
        let signer_id = ReseedSignerId::new(&anchor.signer_id)
            .map_err(|error| BootstrapError::ReseedTrustSet(error.to_string()))?;
        let signer: TrustedSigner = trust_signer_from_certificate(
            signer_id,
            anchor.certificate_der,
            ReseedSignatureType::RsaSha512_4096,
            anchor.not_before,
            anchor.not_after,
        )
        .map_err(|error| BootstrapError::ReseedTrustSet(error.to_string()))?;
        trust.add(signer);
    }
    Ok(trust)
}

/// Helper that runs the bootstrap pipeline using the supplied
/// offline SU3 bundle and produces a sanitized [`BootstrapReport`].
///
/// The helper exposes a single side-effectful boundary so callers
/// (and integration tests) cannot accidentally compose the cache
/// loader, the local builder, and the reseed ingestor in arbitrary
/// orders.
pub fn bootstrap_with_offline_reseed(
    config: &Config,
    builder: &LocalRouterInfoBuilder<'_>,
    now_seconds: u64,
    offline_reseed_path: Option<std::path::PathBuf>,
) -> Result<BootstrapReport, BootstrapError> {
    let store_config =
        RouterInfoStoreConfig::new(config.netdb.max_records, config.netdb.max_encoded_bytes);
    let mut bootstrap = Bootstrap::new(store_config, config.reseed.clone());
    if let Some(path) = offline_reseed_path {
        bootstrap = bootstrap.with_offline_reseed_path(path);
    }
    let policy = BootstrapPolicy::from_config(config);
    bootstrap.run(&config.router.data_dir, builder, policy, now_seconds)
}

/// Validates and ingests an explicitly supplied online bundle using the
/// same bounded owner as offline reseed.
pub fn bootstrap_with_online_reseed(
    config: &Config,
    builder: &LocalRouterInfoBuilder<'_>,
    now_seconds: u64,
    bundle: Vec<u8>,
) -> Result<BootstrapReport, BootstrapError> {
    let store_config =
        RouterInfoStoreConfig::new(config.netdb.max_records, config.netdb.max_encoded_bytes);
    let mut bootstrap =
        Bootstrap::new(store_config, config.reseed.clone()).with_online_reseed_bundle(bundle);
    let policy = BootstrapPolicy::from_config(config);
    bootstrap.run(&config.router.data_dir, builder, policy, now_seconds)
}

/// Convenience wrapper that constructs a `BootstrapSnapshot` from
/// the in-memory store so callers can quickly inspect state.
pub fn store_summary(store: &RouterInfoStore) -> BootstrapSnapshot {
    let stats = store.stats();
    BootstrapSnapshot {
        state: BootstrapState::Empty,
        record_count: stats.record_count,
        encoded_bytes: stats.total_encoded_bytes,
        floodfill_advertisers: stats.floodfill_advertiser_count,
        reseed_attempts: 0,
        last_reseed_summary: None,
        anchors_configured: 0,
        anchors_verified: 0,
        anchor_refusals: Vec::new(),
        anchor_bundles_acquired: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use i2pr_crypto::RouterIdentityBundle;
    use i2pr_proto::{DatabaseStoreData, DatabaseStoreMessage, DeferredPayload, Hash, Mapping};
    use rand_chacha::ChaCha8Rng;
    use rand_core::SeedableRng;

    fn router_store(seed: u64) -> DatabaseStoreMessage {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let bundle = RouterIdentityBundle::generate(&mut rng).expect("identity");
        let info = bundle
            .sign_router_info(
                Date::from_millis(1),
                Vec::new(),
                Vec::new(),
                Mapping::empty(),
            )
            .expect("signed RouterInfo");
        let validated = i2pr_netdb::ValidatedRouterInfo::from_router_info(
            info,
            None,
            ValidationContext::new(Date::from_millis(1)),
        )
        .expect("validated RouterInfo");
        let encoded = validated
            .encoded(i2pr_proto::MAX_COMMON_STRUCTURE_SIZE)
            .expect("encoded RouterInfo");
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        use std::io::Write as _;
        encoder.write_all(&encoded).expect("compress RouterInfo");
        let compressed = encoder.finish().expect("finish compression");
        let length = compressed.len();
        DatabaseStoreMessage {
            key: Hash::from_bytes(*validated.key().as_bytes()),
            reply_token: 0,
            reply_tunnel_id: None,
            reply_gateway: None,
            data: DatabaseStoreData::RouterInfoCompressed(
                DeferredPayload::new(compressed, length).expect("bounded payload"),
            ),
        }
    }

    #[test]
    fn empty_store_reports_empty_state() {
        let config = ReseedConfig {
            enabled: false,
            max_sources: 4,
            max_su3_bytes: 1024,
            sources: Vec::new(),
        };
        let bootstrap = Bootstrap::new(RouterInfoStoreConfig::default(), config);
        assert_eq!(bootstrap.snapshot().state, BootstrapState::Empty);
        assert_eq!(bootstrap.snapshot().record_count, 0);
    }

    /// The introducer role owner's resolver answers **only**
    /// from the NetDB's validated store.
    #[test]
    fn a_validated_peer_yields_its_signing_key_and_an_unknown_peer_yields_none() {
        let config = ReseedConfig {
            enabled: false,
            max_sources: 4,
            max_su3_bytes: 1024,
            sources: Vec::new(),
        };
        let mut rng = ChaCha8Rng::seed_from_u64(0x4981);
        let bundle = RouterIdentityBundle::generate(&mut rng).expect("identity");
        let info = bundle
            .sign_router_info(
                Date::from_millis(1),
                Vec::new(),
                Vec::new(),
                Mapping::empty(),
            )
            .expect("signed RouterInfo");
        let validated = i2pr_netdb::ValidatedRouterInfo::from_router_info(
            info,
            None,
            ValidationContext::new(Date::from_millis(1)),
        )
        .expect("validated RouterInfo");
        let key = validated.key();
        let expected = validated
            .router_info()
            .router_identity()
            .signing_key()
            .clone();

        let mut bootstrap = Bootstrap::new(RouterInfoStoreConfig::default(), config);
        bootstrap.store.insert(validated);

        assert_eq!(
            bootstrap.validated_signing_key(&key),
            Some(expected),
            "a validated peer must yield its own signing key"
        );
        assert_eq!(
            bootstrap.validated_signing_key(&RouterHash::from_bytes([0x77; 32])),
            None,
            "an unknown peer must yield no key, so the role owner refuses it"
        );
    }

    #[test]
    fn authenticated_router_store_updates_the_bootstrap_netdb_snapshot() {
        let config = ReseedConfig {
            enabled: false,
            max_sources: 4,
            max_su3_bytes: 1024,
            sources: Vec::new(),
        };
        let mut bootstrap = Bootstrap::new(RouterInfoStoreConfig::default(), config);
        let message = router_store(0x459);
        let outcome = bootstrap
            .ingest_authenticated_router_store(&message, 1)
            .expect("valid authenticated store");
        assert!(matches!(outcome, UnsolicitedStoreOutcome::Inserted(_)));
        assert_eq!(bootstrap.snapshot().record_count, 1);
        assert_eq!(bootstrap.validated_router_info_snapshot().len(), 1);
    }

    #[test]
    fn build_trust_set_rejects_missing_certificate() {
        let sources = vec![ReseedSourceConfig {
            url: None,
            signer_id: "missing".to_owned(),
            certificate_path: std::path::PathBuf::from("/nope/cert.pem"),
            tls_root_path: None,
        }];
        let error = build_trust_set(&sources).unwrap_err();
        assert!(matches!(error, BootstrapError::ReseedTrustSet(_)));
    }

    #[test]
    fn snapshot_state_labels_are_bounded() {
        for state in [
            BootstrapState::Empty,
            BootstrapState::CacheSufficient,
            BootstrapState::ReseedRequired,
            BootstrapState::Reseeding,
            BootstrapState::ReadyForNetworkIntegration,
            BootstrapState::DegradedInsufficientPeers,
            BootstrapState::Failed,
        ] {
            let label = state.to_string();
            assert!(!label.is_empty());
            assert!(label.len() <= 64);
        }
        assert!(BootstrapState::Failed.is_terminal());
        assert!(BootstrapState::ReadyForNetworkIntegration.is_terminal());
        assert!(!BootstrapState::Empty.is_terminal());
    }

    #[test]
    fn store_summary_handles_empty_store() {
        let store = RouterInfoStore::default();
        let snapshot = store_summary(&store);
        assert_eq!(snapshot.record_count, 0);
        assert_eq!(snapshot.state, BootstrapState::Empty);
    }

    #[test]
    fn group_provider_snapshot_is_bounded_and_contains_only_validated_records() {
        let config = ReseedConfig {
            enabled: false,
            max_sources: 4,
            max_su3_bytes: 1024,
            sources: Vec::new(),
        };
        let mut bootstrap = Bootstrap::new(RouterInfoStoreConfig::default(), config);
        for seed in 0..=(MAX_GROUP_PROVIDER_ROUTER_INFOS as u64) {
            let record = crate::destination_peers::test_validated_record(
                seed,
                Some("group-provider-test"),
                Some(("127.0.0.1", 10_000 + seed as u16)),
            );
            assert!(matches!(
                bootstrap.store.insert(record),
                i2pr_netdb::InsertOutcome::Inserted
            ));
        }
        let snapshot = bootstrap.validated_router_info_snapshot();
        assert_eq!(snapshot.len(), MAX_GROUP_PROVIDER_ROUTER_INFOS);
    }

    /// Negative row: an empty anchor set is a typed refusal
    /// that is counted, and it is **not** a listener gate.
    #[test]
    fn an_empty_anchor_set_refuses_participation_without_failing_start() {
        let snapshot = store_summary(&RouterInfoStore::default());
        assert_eq!(snapshot.anchors_configured, 0);
        assert_eq!(snapshot.anchors_verified, 0);
        assert!(snapshot.anchor_refusals.is_empty());
        assert_eq!(snapshot.anchor_bundles_acquired, 0);

        let posture = snapshot.participation();
        assert_eq!(
            posture.refusal(),
            Some(ParticipationRefused::NoPeerSet),
            "an empty peer set must not be claimable"
        );
        assert!(!posture.is_claimable());
        assert_eq!(posture.validated_peers(), 0);
        assert_eq!(ParticipationRefused::NoPeerSet.label(), "no-peer-set");
        assert!(!ParticipationRefused::NoPeerSet.remedy().is_empty());
    }

    /// The posture is derived from the count, so a non-empty validated set
    /// is claimable and the refusal disappears with it.
    #[test]
    fn a_non_empty_peer_set_is_claimable() {
        let mut bootstrap = Bootstrap::new(
            RouterInfoStoreConfig::default(),
            ReseedConfig {
                enabled: false,
                max_sources: 4,
                max_su3_bytes: 1024,
                sources: Vec::new(),
            },
        );
        let record = crate::destination_peers::test_validated_record(1, Some("posture-test"), None);
        assert!(matches!(
            bootstrap.store.insert(record),
            i2pr_netdb::InsertOutcome::Inserted
        ));
        // The live posture reads the store, so an insert no pipeline
        // operation has summarised yet is still seen. This is the property
        // the daemon's floodfill and transit claim gates depend on.
        assert_eq!(bootstrap.diagnostics().record_count, 0);
        let posture = bootstrap.participation();
        assert!(posture.is_claimable());
        assert_eq!(posture.refusal(), None);
        assert_eq!(posture.validated_peers(), 1);
    }

    /// One rule. The audit and the trust set must agree on
    /// every anchor, and the audit must name the reason admission refuses.
    #[test]
    fn the_audit_uses_the_same_rule_the_trust_set_uses() {
        let directory = tempfile::tempdir().expect("temp directory");
        let (_, certificate) =
            crate::tests::reseed_fixture::signed_reseed_fixture(1_800_000_000, "audited", 7);
        let good_path = directory.path().join("audited.der");
        std::fs::write(&good_path, &certificate).expect("write anchor");
        let wrong_cn_path = directory.path().join("wrong-cn.der");
        std::fs::write(&wrong_cn_path, &certificate).expect("write anchor");

        let sources = vec![
            ReseedSourceConfig {
                url: None,
                signer_id: "audited".to_owned(),
                certificate_path: good_path,
                tls_root_path: None,
            },
            ReseedSourceConfig {
                url: None,
                signer_id: "mismatched".to_owned(),
                certificate_path: wrong_cn_path,
                tls_root_path: None,
            },
            ReseedSourceConfig {
                url: None,
                signer_id: "missing".to_owned(),
                certificate_path: directory.path().join("absent.der"),
                tls_root_path: None,
            },
        ];

        let (verified, configured, refusals) = audit_reseed_anchors(&sources);
        assert_eq!(configured, 3);
        assert_eq!(verified, 1, "only the matching CN verifies");
        assert_eq!(refusals.len(), 2);
        assert_eq!(refusals[0].reason, "common-name-mismatch");
        assert_eq!(refusals[0].count, 1);
        assert_eq!(refusals[1].reason, "unreadable");
        assert_eq!(refusals[1].count, 1);

        // The trust set refuses the same set, and the refusal is not silent.
        assert!(build_trust_set(&sources).is_err());

        // A duplicate signer over two readable certificates is its own
        // stable reason rather than a silent second admission.
        let duplicate = vec![
            ReseedSourceConfig {
                url: None,
                signer_id: "audited".to_owned(),
                certificate_path: directory.path().join("audited.der"),
                tls_root_path: None,
            },
            ReseedSourceConfig {
                url: None,
                signer_id: "audited".to_owned(),
                certificate_path: directory.path().join("audited.der"),
                tls_root_path: None,
            },
        ];
        let (verified, configured, refusals) = audit_reseed_anchors(&duplicate);
        assert_eq!(configured, 2);
        assert_eq!(verified, 1);
        assert_eq!(refusals.len(), 1);
        assert_eq!(refusals[0].reason, "duplicate-signer-id");
    }

    /// Every refusal reason has a distinct, stable, bounded label: the
    /// operator surface is what a runbook can key on.
    #[test]
    fn anchor_refusal_labels_are_distinct_and_bounded() {
        let reasons = [
            AnchorRefusal::NotRegularFile,
            AnchorRefusal::Oversize,
            AnchorRefusal::Unreadable,
            AnchorRefusal::Unparseable,
            AnchorRefusal::CommonNameMismatch,
            AnchorRefusal::DuplicateSignerId,
            AnchorRefusal::SignerIdInvalid,
            AnchorRefusal::UnusableSigningKey,
        ];
        let mut labels = Vec::new();
        for reason in reasons {
            let label = reason.label();
            assert!(!label.is_empty());
            assert!(label.len() <= 64);
            assert!(!labels.contains(&label), "duplicate label {label}");
            labels.push(label);
            assert_eq!(reason.to_string(), label);
        }
    }

    #[test]
    fn reseed_sparsity_fetches_below_either_threshold_and_never_when_disabled() {
        let sparse_routers = reseed_sparsity(true, 49, 5, 50, 5);
        assert_eq!(
            sparse_routers,
            ReseedSparsity::Sparse {
                routers: true,
                floodfills: false
            }
        );
        assert!(sparse_routers.fetches());
        let sparse_floodfills = reseed_sparsity(true, 50, 4, 50, 5);
        assert_eq!(
            sparse_floodfills,
            ReseedSparsity::Sparse {
                routers: false,
                floodfills: true
            }
        );
        assert!(sparse_floodfills.fetches());
        let both = reseed_sparsity(true, 0, 0, 50, 5);
        assert_eq!(
            both,
            ReseedSparsity::Sparse {
                routers: true,
                floodfills: true
            }
        );
        let counters = ReseedSparsityCounters::default().record(both);
        assert_eq!(counters.reseed_attempted_sparse_routers, 1);
        assert_eq!(counters.reseed_attempted_sparse_floodfills, 1);
        assert_eq!(counters.reseed_skipped_sufficient, 0);

        let sufficient = reseed_sparsity(true, 50, 5, 50, 5);
        assert_eq!(sufficient, ReseedSparsity::Sufficient);
        assert!(!sufficient.fetches());
        let skipped = ReseedSparsityCounters::default().record(sufficient);
        assert_eq!(skipped.reseed_skipped_sufficient, 1);
        assert_eq!(skipped.reseed_attempted_sparse_routers, 0);

        let disabled = reseed_sparsity(false, 0, 0, 50, 5);
        assert_eq!(disabled, ReseedSparsity::Disabled);
        assert!(!disabled.fetches());
        let untouched = ReseedSparsityCounters::default().record(disabled);
        assert_eq!(untouched, ReseedSparsityCounters::default());
    }
}
