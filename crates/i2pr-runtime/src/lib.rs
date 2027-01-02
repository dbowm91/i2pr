//! Concrete Tokio-backed supervision for the non-networked router runtime.
//!
//! `i2pr-runtime` is the only production crate in this milestone that owns
//! Tokio tasks, timers, channels, or wakeable cancellation. Protocol, crypto,
//! storage, and runtime-neutral core crates remain free of runtime coupling.
//! It also exposes privacy-aware aggregate snapshots and fixed-name tracing
//! conventions; it never installs a global subscriber.

#![forbid(unsafe_code)]

use std::future::Future;
use std::time::Duration;

mod bandwidth;
mod cancel;
mod channel;
mod context;
mod graph;
mod ntcp2_data_oracle;
mod ntcp2_driver;
mod ntcp2_handshake_observer;
mod ntcp2_link;
mod ntcp2_runtime;
mod observability;
mod ssu2_controlled_peer_test;
mod ssu2_peer_relay;
mod ssu2_qualification_observer;
mod ssu2_runtime;
mod supervisor;
mod wire_time;

pub use bandwidth::{
    BandwidthAcquireError, BandwidthDirection, BandwidthEnforcementPermit, BandwidthGovernor,
    BandwidthGovernorConfig, BandwidthGovernorConfigError, BandwidthGovernorSnapshot,
    BandwidthPeerKey, BandwidthTrafficClass, MAX_BANDWIDTH_BURST_BYTES,
    MAX_BANDWIDTH_BYTES_PER_SECOND, MAX_BANDWIDTH_PENDING_REQUESTS,
};
pub use cancel::CancellationToken;
pub use channel::{
    ChannelConfigError, ChannelName, ChannelNameError, ChannelSnapshot, ChannelSpec,
    CommunicationClass, EventReceiver, EventSendError, EventSender, LatestState,
    LatestStateReceiver, LatestStateSender, MAX_CHANNEL_CAPACITY, MAX_CHANNEL_NAME_BYTES,
    MAX_QUEUE_ITEM_BYTES, OverflowPolicy, QueueCharge, ReceiveError, Received, ReceivedRequest,
    RequestChannelParts, RequestError, RequestReceiver, RequestSender, SendError, StateUpdateError,
    TryReceiveError, command_channel, event_channel, latest_state_channel, request_channel,
};
pub use context::{
    ChildFailurePolicy, ChildScope, ChildScopeError, ChildShutdownReport, ChildTaskFailure,
    HealthReceiver, HealthReporter, MAX_CHILD_TASKS, Readiness, ReadinessError, ServiceContext,
};
pub use graph::{
    GraphError, MAX_RESTART_ATTEMPTS, MAX_SERVICE_COUNT, MAX_SERVICE_TIMEOUT, RestartExhaustion,
    RestartPolicy, RestartPolicyError, ServiceFuture, ServiceGraph, ServiceGraphBuilder,
    ServiceResult, ServiceSpec,
};
pub use i2pr_transport_ntcp2::Ntcp2RouterAddress;
pub use ntcp2_data_oracle::{
    BOUNDED_STEP_BUDGET, DataOracleError, DataOracleError as DataOracle, MatchedTarget,
    ORACLE_MAX_BLOCKS, ORACLE_MAX_FRAMES, ORACLE_MAX_NON_TARGET_I2NP, ORACLE_MAX_PLAINTEXT_BYTES,
    ORACLE_SCHEMA, OracleAccept, OracleConfig, OracleCounters, PeerRouterHashBinding,
    bounded_deadline_step, drop_lease as drop_received_frame_lease,
    receive_correlated_delivery_status,
};
pub use ntcp2_driver::{
    HandshakeClock, HandshakeCounterSnapshot, HandshakeDriverConfig, HandshakeDriverError,
    HandshakeRun, HandshakeRunOutcome, PaddingProfile, ResponderHandshakeIoOperation,
    drive_initiator_handshake, drive_initiator_handshake_observed, drive_responder_handshake,
    drive_responder_handshake_observed,
};
pub use ntcp2_handshake_observer::{
    HandshakeIoResult, HandshakeProgressObserver, HandshakeStageObservation, NoopHandshakeObserver,
};
pub use ntcp2_link::{
    AuthenticatedLink, AuthenticatedLinkError, AuthenticatedLinkSnapshot,
    AuthenticatedLinkStartError, ReceivedFrameLease,
};
pub use ntcp2_runtime::{
    ActiveLinkAdmission, ActiveLinkAdmissionError, ActiveLinkPermit, ActiveLinkSnapshot,
    AddressFamily, AdmissionDenied, AdmissionRejection, AdmissionSnapshot, AdmittedInboundStream,
    AuthenticatedInboundStream, BoundNtcp2Listener, DialAdmission, DialAttempt, DialBackoffConfig,
    DialBackoffDecision, DialBackoffSnapshot, DialKey, DialKeyError, DialOutcome, ExactIoError,
    InboundAdmission, InboundChunk, InboundPermit, IoErrorKind, IpPrefixPolicy, LinkHandle, LinkId,
    LinkSendError, LinkSnapshot, LinkStartError, LinkTermination, ListenerHandle, ListenerSnapshot,
    Ntcp2Deadline, Ntcp2DeadlineError, Ntcp2DialScope, Ntcp2Event, Ntcp2EventKind,
    Ntcp2ResponderIdentity, Ntcp2RuntimeConfig, Ntcp2RuntimeConfigError, Ntcp2RuntimeDeadlines,
    Ntcp2RuntimeLimits, Ntcp2RuntimeService, ReplayCache, ReplayCacheDecision, ReplayCacheSnapshot,
    RuntimeLimitKind, WriteOutcome, is_globally_routable_unicast, read_exact, write_all_exact,
};
pub use observability::{
    MAX_SNAPSHOT_CHANNELS, MAX_SNAPSHOT_RESOURCES, RouterLifecycle, RuntimeSnapshot,
    ServiceSnapshot, SimulationSnapshot, SnapshotError, SupervisorSnapshot, event,
};
pub use ssu2_controlled_peer_test::{
    ControlledPeerTestOutcome, ControlledPeerTestParams, ControlledPeerTestSigner,
    run_controlled_peer_test,
};
pub use ssu2_peer_relay::{
    INTRODUCER_EXPIRY_MARGIN_SECS, PEER_RELAY_DATAGRAMS_PER_SECOND, PEER_RELAY_MAX_SIGNERS,
    PEER_RELAY_RATE_SOURCES, PEER_RELAY_RESPONSE_BUDGET_NUMERATOR, PeerRelayAdmission,
    Ssu2PeerRelayConfig, Ssu2PeerRelayService, Ssu2PeerRelaySnapshot,
};
pub use ssu2_qualification_observer::{
    Ssu2QualificationEvent, Ssu2QualificationEventKind, Ssu2QualificationObserver,
};
pub use ssu2_runtime::{
    ControlledPeerTestError, KEEPALIVE_INTERVAL_MS, KEEPALIVE_TIMEOUT_INTERVALS,
    MAX_OUTSTANDING_TAG_REQUESTS, MAX_SSU2_ACTIVE_CEILING, MAX_SSU2_INBOUND_QUEUE_CEILING,
    MAX_SSU2_PENDING_CEILING, MAX_SSU2_RUNTIME_DURATION, MAX_SSU2_STAGED_BYTES_CEILING,
    MAX_SSU2_STAGED_DATAGRAMS_CEILING, PATH_REVALIDATION_INTERVAL_MS, PeerTestIngressKind,
    ProductionPeerTestError, RELAY_TAG_INTRODUCER_TTL_SECS, SSU2_BACKOFF_ENTRIES,
    SSU2_CACHED_TOKEN_GRACE, SSU2_CONFIRMED_MTU_PAYLOAD, SSU2_DEFAULT_MTU, SSU2_LINKS_PER_PEER,
    SSU2_MANAGER_BYTES_PER_LINK, SSU2_MANAGER_MESSAGES_PER_LINK, SSU2_MAX_DRAIN_PER_SESSION,
    SSU2_MAX_PATH_CANDIDATES_GLOBAL, SSU2_SEND_QUEUE_BYTES, SSU2_SEND_QUEUE_MESSAGES,
    SSU2_TOKEN_CACHE_PEERS, SSU2_TOKEN_CACHE_PER_PEER, SSU2_TOKEN_REQUEST_SOURCES,
    SSU2_TOKEN_REQUESTS_PER_SECOND, Ssu2BindError, Ssu2CommittedRouterInfo, Ssu2DialOutcome,
    Ssu2DialTarget, Ssu2DialTargetError, Ssu2EstablishedLink, Ssu2IdentityMaterial,
    Ssu2InboundBatch, Ssu2InboundHolePunch, Ssu2InboundI2np, Ssu2InboundPeerTest, Ssu2InboundRelay,
    Ssu2InboundRequesterEvent, Ssu2InboundTarget, Ssu2LimitKind, Ssu2LinkHandle,
    Ssu2LiveCapabilities, Ssu2NetworkCondition, Ssu2PeerTestEvidenceError, Ssu2PeerTestMessages,
    Ssu2PeerTestReachability, Ssu2PeerTestVerdict, Ssu2PublicationForm, Ssu2PublicationMaterial,
    Ssu2PublicationUnavailable, Ssu2RelayCounters, Ssu2RelayEvent, Ssu2RelayQueueError,
    Ssu2RelayRequestState, Ssu2RelayTargetError, Ssu2RuntimeConfig, Ssu2RuntimeConfigError,
    Ssu2RuntimeDeadlines, Ssu2RuntimeLimits, Ssu2RuntimeReachability, Ssu2RuntimeService,
    Ssu2SendOutcome, Ssu2ServiceHandle, Ssu2Snapshot, Ssu2SocketConfig, Ssu2TagRequestError,
    Ssu2TestFaults, explicit_bind_refresh_due, may_publish_bound_address,
};
// Daemon-owned SSU2 relay re-exports: the daemon owns the
// introducer (Bob) role and must reach the relay blocks without a
// direct `i2pr-transport-ssu2` dependency. The transport stays the
// codec owner; the runtime re-exports the bounded vocabulary the
// daemon's role owner needs.
pub use i2pr_transport_ssu2::{
    HolePunchMessage, IntroducerResponseOutcome, PEER_TEST_RESULT_TABLE, PeerTestResult,
    PeerTestResultRow, RelayError, RelayIntroBlock, RelayRequestBlock, RelayResponseBlock,
    RelayResponseCode, Ssu2Endpoint, build_hole_punch, hole_punch_conn_ids, peer_test_result,
    relay_request_preimage, relay_response_preimage,
};
// Daemon-owned SSU2 re-exports: the daemon composes the
// controlled SSU2 identity/address surface through the runtime so it
// never depends on `i2pr-transport-ssu2` directly. The surface extends
// the surface with the typed `pq` KEM-scheme metadata so the daemon
// can inspect/evidenced-log the parsed schemes without pulling in the
// transport crate directly.
pub use i2pr_transport_ssu2::{
    IntroKey, MAX_PEER_TESTS_GLOBAL, PEER_TEST_TIMEOUT_MS, PeerTestBlock, PeerTestOutcome,
    PeerTestRole, PeerTestState, PqCapabilities, Ssu2PqKem, Ssu2PublicKey, Ssu2RouterAddress,
    constants, peer_test_preimage, pq_wire_for_mtu,
};
pub use supervisor::{
    MAX_SHUTDOWN_DEADLINE, ShutdownOutcome, ShutdownReport, Supervisor, SupervisorConfigError,
    SupervisorError, SupervisorHandle,
};

/// Runs one runtime-owned future on a disposable current-thread Tokio runtime.
///
/// This helper is for non-production composition roots such as the isolated
/// interoperability launcher. Production daemon startup remains responsible
/// for selecting and owning its process runtime.
pub fn run_blocking<F>(future: F) -> F::Output
where
    F: std::future::Future,
{
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime construction is a local invariant")
        .block_on(future)
}

/// Runs one future with a bounded runtime-owned timeout.
pub async fn bounded_timeout<F>(duration: Duration, future: F) -> Result<F::Output, ()>
where
    F: Future,
{
    tokio::time::timeout(duration, future).await.map_err(|_| ())
}

pub use i2pr_core::{
    CancellationReason, DegradationCode, FailureCategory, HealthDetail, HealthSnapshot,
    HealthState, InvalidLifecycleTransition, LifecycleState, ServiceClassification,
    ServiceCompletion, ServiceFailure, ServiceFailureCategory, ServiceName, ServiceNameError,
    ShutdownReason, StartupRequirement,
};
