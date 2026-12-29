# `i2pr-runtime` — Deep Dive

Crate: **`i2pr-runtime`** · Path: `crates/i2pr-runtime/` · ~25.9k lines (16 modules + `lib.rs`)

**Purpose:** the sole production owner of Tokio in the workspace — it owns
sockets, timers, bounded channels, tasks, and wakeable cancellation, and
fulfills the actions emitted by the runtime-neutral transport crates.

Path: `crates/i2pr-runtime/`

## Purpose

`i2pr-runtime` is the seam between the runtime-neutral crates and the rest of
the world. It is where:

- Tokio tasks, `tokio::net` sockets, and `tokio::time` timers are allowed and
  owned.
- Supervision trees run (topological ordering, restart policy, graceful/forced
  shutdown) via `supervisor`.
- Wakeable cancellation is implemented with first-reason-wins semantics and a
  parent-chain reason walk via `cancel`.
- Bounded service channels are built (command, event, request, latest-state)
  with resource charging via `channel`.
- A process-shared, bounded byte-rate governor is provided by `bandwidth` and
  injected by the daemon into the SSU2 socket owner. Its inbound limit applies
  before packet processing; outbound bytes are reserved immediately before
  `send_to`. It is disabled unless explicitly configured. The current SSU2
  adapter has bounded per-peer waiters and FIFO pacing per direction, but does
  not yet provide traffic-class priority or qualify an advertised capacity.
- TCP listeners and NTCP2 link children are owned via `ntcp2_runtime`.
- UDP sockets and SSU2 session children are owned via `ssu2_runtime`
  (Plans 158–160).
- NTCP2 handshake actions are fulfilled by `ntcp2_driver`; authenticated
  data-frame links by `ntcp2_link`.
- Privacy-safe aggregate snapshots are produced by `observability`.

What it must **not** own:

- Protocol semantics. `i2pr-transport`, `i2pr-transport-ntcp2`, and
  `i2pr-transport-ssu2` are runtime-neutral: no Tokio, no sockets, no
  filesystem, no `async fn`/`async_trait`, and no dependence on routing
  clients. The runtime executes their actions; it does not define them.
- Composition. `i2pr-daemon` is the composition root and owns the SAM/I2CP/
  service-tunnel listeners. This crate supplies the services those listeners
  are built from.

This boundary is enforced, not merely documented:
`scripts/check-runtime-boundaries.sh` fails the build if `i2pr-transport`,
`i2pr-transport-ntcp2`, or `i2pr-transport-ssu2` match
`tokio::|std::net|std::fs|TcpStream|TcpListener|UdpSocket|UnixStream|OpenOptions|File::`
or if their manifests name `i2pr-runtime` / `i2pr-daemon` / `i2pr-testkit`.
ADR 0002 records that this crate is the production runtime owner.

**The matching Tokio-manifest rule.** `check-runtime-boundaries.sh` reads
`cargo metadata --no-deps` rather than a `crates/*` glob, so `tools/` and a
renamed crate are enumerated too. It detects every spelling — `tokio.workspace
= true`, `tokio = "1"`, `tokio = { ... }`, the `tokio-*` family, and an alias
such as `tokio-app` — and compares the holders for **equality** against an
explicit table with a recorded reason: `i2pr-runtime`, `i2pr-testkit`,
`i2pr-daemon`, `i2pr-appd`, `i2pr-apphost`, `i2pr-app-fixture`, `i2pr-app-sdk`
(optional caller-owned adapter; the SDK owns no runtime) and `i2pr-interop`.
A new holder fails as an unlisted dependency and an entry that no longer holds
one fails as stale, so the table cannot drift from the tree in either
direction.

## Module layout

Line counts are `wc -l` on `crates/i2pr-runtime/src/*.rs` (total 25,740).

| Module | File | Lines | Responsibility | Key public types |
| --- | --- | --- | --- | --- |
| `lib` | `src/lib.rs` | 170 | Crate root: module declarations, all `pub use` re-exports, `run_blocking`/`bounded_timeout` | `#![forbid(unsafe_code)]`, `run_blocking`, `bounded_timeout` |
| `cancel` | `src/cancel.rs` | 169 | Hierarchical wakeable cancellation with first-reason-wins and parent-chain reason walking over `tokio_util::CancellationToken` | `CancellationToken` |
| `channel` | `src/channel.rs` | 1908 | Typed bounded service channels (command/event/request/latest-state) with resource charging, overflow policies, privacy-safe counters | `ChannelSpec`, `ChannelName`, `CommunicationClass`, `OverflowPolicy`, `QueueCharge`, `RequestChannelParts`, `LatestState`, `*Sender`/`*Receiver`, `Received`, `ReceivedRequest`, `ChannelSnapshot`, all error types |
| `bandwidth` | `src/bandwidth.rs` | 945 | Shared cancellable inbound/outbound byte token buckets with bounded FIFO waiter queues, independent direction scheduling and redacted peer keys | `BandwidthGovernor`, `BandwidthGovernorConfig`, `BandwidthDirection`, `BandwidthPeerKey`, `BandwidthGovernorSnapshot` |
| `context` | `src/context.rs` | 710 | Per-service context bundle, readiness, health publication, `ChildScope` with bounded join/forced abort, internal `RuntimeClock` | `ServiceContext`, `Readiness`, `HealthReporter`, `HealthReceiver`, `ChildScope`, `ChildFailurePolicy`, `ChildTaskFailure`, `ChildScopeError`, `ChildShutdownReport` |
| `graph` | `src/graph.rs` | 772 | Service registration, deterministic topological ordering, full-graph validation before startup, restart policy | `ServiceGraph`, `ServiceGraphBuilder`, `ServiceSpec`, `ServiceFuture`, `ServiceResult`, `RestartPolicy`, `RestartExhaustion`, `RestartPolicyError`, `GraphError` |
| `ntcp2_data_oracle` | `src/ntcp2_data_oracle.rs` | 609 | Bounded data-phase receive oracle: one absolute deadline plus cumulative frame/byte/block/non-target-I2NP bounds, strict RouterInfo signature validation, exact DeliveryStatus correlation. Never wired into the production service graph | `OracleConfig`, `OracleCounters`, `OracleAccept`, `MatchedTarget`, `PeerRouterHashBinding`, `DataOracleError` (re-exported also as `DataOracle`) |
| `ntcp2_driver` | `src/ntcp2_driver.rs` | 1293 | Runtime-owned handshake action executor: exact reads/writes, bounded deadlines, cancellation, replay admission, clock, padding, RouterInfo handoff | `HandshakeDriverConfig`, `HandshakeDriverError`, `HandshakeRun`, `HandshakeRunOutcome`, `HandshakeClock`, `HandshakeCounterSnapshot`, `PaddingProfile`, `drive_initiator_handshake`, `drive_responder_handshake`, `*_observed` variants |
| `ntcp2_handshake_observer` | `src/ntcp2_handshake_observer.rs` | 140 | Privacy-safe handshake progress observer trait. Records bounded stage name, octet counts, typed I/O result, elapsed ms — never raw payload, keys, Noise state, transcript, ciphertext, or RouterInfo bytes. Synchronous, infallible, non-blocking | `HandshakeProgressObserver` (trait), `HandshakeStageObservation`, `HandshakeIoResult`, `NoopHandshakeObserver` |
| `ntcp2_link` | `src/ntcp2_link.rs` | 1317 | Authenticated frame reader/writer children and per-frame inbound/outbound queue accounting leases | `AuthenticatedLink`, `AuthenticatedLinkError`, `AuthenticatedLinkStartError`, `AuthenticatedLinkSnapshot`, `ReceivedFrameLease` |
| `ntcp2_runtime` | `src/ntcp2_runtime.rs` | 3421 | Bounded NTCP2 socket/link lifecycle, TCP listener ownership, global/IP/subnet admission, replay cache, dial backoff, link children, exact I/O helpers | `Ntcp2RuntimeService`, `BoundNtcp2Listener`, `ListenerHandle`, `LinkHandle`, `InboundAdmission`, `InboundPermit`, `ActiveLinkAdmission`, `ActiveLinkPermit`, `ReplayCache`, `DialAdmission`, `DialKey`, `IpPrefixPolicy`, `AdmittedInboundStream`, `AuthenticatedInboundStream`, `ExactIoError`, `read_exact`, `write_all_exact` |
| `observability` | `src/observability.rs` | 378 | Privacy-aware tracing events, bounded aggregate snapshots, shared `pub(crate) TaskCounters` | `RuntimeSnapshot`, `SupervisorSnapshot`, `ServiceSnapshot`, `SimulationSnapshot`, `RouterLifecycle`, `SnapshotError`, `event` |
| `ssu2_controlled_peer_test` | `src/ssu2_controlled_peer_test.rs` | 767 | Bounded driver for the wire-real 7-message peer-test exchange; spawns ephemeral helper loop tasks under a caller-owned `ChildScope` and records nothing itself — outcomes return to the caller | `run_controlled_peer_test`, `ControlledPeerTestParams`, `ControlledPeerTestOutcome`, `ControlledPeerTestSigner` |
| `ssu2_peer_relay` | `src/ssu2_peer_relay.rs` | 1323 | Plan 160 bounded peer-test/relay coordination: table ownership, per-source rate limits, bounded signer registry, central expiry scheduler, reachability mirroring, privacy-safe snapshots | `Ssu2PeerRelayService`, `Ssu2PeerRelayConfig`, `Ssu2PeerRelaySnapshot`, `PeerRelayAdmission` |
| `ssu2_qualification_observer` | `src/ssu2_qualification_observer.rs` | 372 | Privacy-safe SSU2 qualification event observer: bounded stage names, counts, and typed outcomes — never raw payloads, keys, addresses, or RouterInfo bytes | `Ssu2QualificationObserver`, `Ssu2QualificationEvent`, `Ssu2QualificationEventKind` |
| `ssu2_runtime` | `src/ssu2_runtime.rs` | 8992 | Plan 158 bounded SSU2 UDP socket/session lifecycle, Plan 159 path validation/migration and conservative reachability observations, Plan 282 publication material, Plan 283 controlled peer test, Plan 499 the live relay-tag request and the outbound relay carriage, optional process-shared byte admission | `Ssu2RuntimeService`, `Ssu2ServiceHandle`, `Ssu2RuntimeConfig`, `Ssu2RuntimeLimits`, `Ssu2RuntimeDeadlines`, `Ssu2SocketConfig`, `Ssu2DialTarget`, `Ssu2LinkHandle`, `Ssu2EstablishedLink`, `Ssu2InboundI2np`, `Ssu2InboundBatch`, `Ssu2InboundRelay`, `Ssu2RelayEvent`, `Ssu2RelayCounters`, `Ssu2RelayQueueError`, `Ssu2Snapshot`, `Ssu2IdentityMaterial`, `Ssu2NetworkCondition`, `Ssu2PublicationMaterial`, `Ssu2PublicationUnavailable`, `Ssu2TestFaults`, `Ssu2BindError`, `ControlledPeerTestError` |
| `supervisor` | `src/supervisor.rs` | 2454 | Service startup sequencing, health tracking, `JoinSet`-managed restart with bounded exponential backoff, graceful/forced shutdown | `Supervisor`, `SupervisorHandle`, `SupervisorError`, `SupervisorConfigError`, `ShutdownReport`, `ShutdownOutcome` |

`ssu2_runtime` is by far the largest module (8,992 lines, ~35% of the crate),
followed by `ntcp2_runtime` (3,421) and `channel` (1,908).

## Public surface

Re-exports from `lib.rs`. Modules are private (`mod x;`), so this list is the
complete external surface; `context::RuntimeClock` and `observability::TaskCounters`
are `pub(crate)` and are **not** part of it.

- `cancel`: `CancellationToken`
- `bandwidth`: `BandwidthAcquireError`, `BandwidthDirection`,
  `BandwidthGovernor`, `BandwidthGovernorConfig`,
  `BandwidthGovernorConfigError`, `BandwidthGovernorSnapshot`,
  `BandwidthPeerKey`, and hard burst/rate/queue ceilings
- `channel`: `ChannelConfigError`, `ChannelName`, `ChannelNameError`,
  `ChannelSnapshot`, `ChannelSpec`, `CommunicationClass`, `EventReceiver`,
  `EventSendError`, `EventSender`, `LatestState`, `LatestStateReceiver`,
  `LatestStateSender`, `MAX_CHANNEL_CAPACITY`, `MAX_CHANNEL_NAME_BYTES`,
  `MAX_QUEUE_ITEM_BYTES`, `OverflowPolicy`, `QueueCharge`, `ReceiveError`,
  `Received`, `ReceivedRequest`, `RequestChannelParts`, `RequestError`,
  `RequestReceiver`, `RequestSender`, `SendError`, `StateUpdateError`,
  `TryReceiveError`, `command_channel`, `event_channel`, `latest_state_channel`,
  `request_channel`
- `context`: `ChildFailurePolicy`, `ChildScope`, `ChildScopeError`,
  `ChildShutdownReport`, `ChildTaskFailure`, `HealthReceiver`, `HealthReporter`,
  `MAX_CHILD_TASKS`, `Readiness`, `ReadinessError`, `ServiceContext`
- `graph`: `GraphError`, `MAX_RESTART_ATTEMPTS`, `MAX_SERVICE_COUNT`,
  `MAX_SERVICE_TIMEOUT`, `RestartExhaustion`, `RestartPolicy`,
  `RestartPolicyError`, `ServiceFuture`, `ServiceGraph`, `ServiceGraphBuilder`,
  `ServiceResult`, `ServiceSpec`
- `ntcp2_data_oracle`: `BOUNDED_STEP_BUDGET`, `DataOracleError`,
  `DataOracleError as DataOracle`, `MatchedTarget`, `ORACLE_MAX_BLOCKS`,
  `ORACLE_MAX_FRAMES`, `ORACLE_MAX_NON_TARGET_I2NP`,
  `ORACLE_MAX_PLAINTEXT_BYTES`, `ORACLE_SCHEMA`, `OracleAccept`,
  `OracleConfig`, `OracleCounters`, `PeerRouterHashBinding`,
  `bounded_deadline_step`, `drop_lease as drop_received_frame_lease`,
  `receive_correlated_delivery_status`
- `ntcp2_driver`: `HandshakeClock`, `HandshakeCounterSnapshot`,
  `HandshakeDriverConfig`, `HandshakeDriverError`, `HandshakeRun`,
  `HandshakeRunOutcome`, `PaddingProfile`, `drive_initiator_handshake`,
  `drive_initiator_handshake_observed`, `drive_responder_handshake`,
  `drive_responder_handshake_observed`
- `ntcp2_handshake_observer`: `HandshakeIoResult`, `HandshakeProgressObserver`,
  `HandshakeStageObservation`, `NoopHandshakeObserver`
- `ntcp2_link`: `AuthenticatedLink`, `AuthenticatedLinkError`,
  `AuthenticatedLinkSnapshot`, `AuthenticatedLinkStartError`,
  `ReceivedFrameLease`
- `ntcp2_runtime`: `ActiveLinkAdmission`, `ActiveLinkAdmissionError`,
  `ActiveLinkPermit`, `ActiveLinkSnapshot`, `AddressFamily`, `AdmissionDenied`,
  `AdmissionRejection`, `AdmissionSnapshot`, `AdmittedInboundStream`,
  `AuthenticatedInboundStream`, `BoundNtcp2Listener`, `DialAdmission`,
  `DialAttempt`, `DialBackoffConfig`, `DialBackoffDecision`,
  `DialBackoffSnapshot`, `DialKey`, `DialKeyError`, `DialOutcome`,
  `ExactIoError`, `InboundAdmission`, `InboundChunk`, `InboundPermit`,
  `IoErrorKind`, `IpPrefixPolicy`, `LinkHandle`, `LinkId`, `LinkSendError`,
  `LinkSnapshot`, `LinkStartError`, `LinkTermination`, `ListenerHandle`,
  `ListenerSnapshot`, `Ntcp2Deadline`, `Ntcp2DeadlineError`, `Ntcp2DialScope`,
  `Ntcp2Event`,
  `Ntcp2EventKind`, `Ntcp2RuntimeConfig`, `Ntcp2RuntimeConfigError`,
  `Ntcp2RuntimeDeadlines`, `Ntcp2RuntimeLimits`, `Ntcp2RuntimeService`,
  `ReplayCache`, `ReplayCacheDecision`, `ReplayCacheSnapshot`,
  `RuntimeLimitKind`, `WriteOutcome`, `read_exact`, `write_all_exact`
- `observability`: `MAX_SNAPSHOT_CHANNELS`, `MAX_SNAPSHOT_RESOURCES`,
  `RouterLifecycle`, `RuntimeSnapshot`, `ServiceSnapshot`, `SimulationSnapshot`,
  `SnapshotError`, `SupervisorSnapshot`, `event`
- `ssu2_controlled_peer_test`: `ControlledPeerTestOutcome`,
  `ControlledPeerTestParams`, `ControlledPeerTestSigner`,
  `run_controlled_peer_test`
- `ssu2_peer_relay`: `PEER_RELAY_DATAGRAMS_PER_SECOND`, `PEER_RELAY_MAX_SIGNERS`,
  `PEER_RELAY_RATE_SOURCES`, `PEER_RELAY_RESPONSE_BUDGET_NUMERATOR`,
  `PeerRelayAdmission`, `Ssu2PeerRelayConfig`, `Ssu2PeerRelayService`,
  `Ssu2PeerRelaySnapshot`
- `ssu2_runtime`: `MAX_SSU2_ACTIVE_CEILING`, `MAX_SSU2_INBOUND_QUEUE_CEILING`,
  `MAX_SSU2_PENDING_CEILING`, `MAX_SSU2_RUNTIME_DURATION`,
  `MAX_SSU2_STAGED_BYTES_CEILING`, `MAX_SSU2_STAGED_DATAGRAMS_CEILING`,
  `SSU2_BACKOFF_ENTRIES`, `SSU2_CACHED_TOKEN_GRACE`, `SSU2_CONFIRMED_MTU_PAYLOAD`,
  `SSU2_DEFAULT_MTU`, `SSU2_LINKS_PER_PEER`, `SSU2_MANAGER_BYTES_PER_LINK`,
  `SSU2_MANAGER_MESSAGES_PER_LINK`, `SSU2_MAX_DRAIN_PER_SESSION`,
  `SSU2_MAX_PATH_CANDIDATES_GLOBAL`, `SSU2_SEND_QUEUE_BYTES`,
  `SSU2_SEND_QUEUE_MESSAGES`, `SSU2_TOKEN_CACHE_PEERS`,
  `SSU2_TOKEN_CACHE_PER_PEER`, `SSU2_TOKEN_REQUEST_SOURCES`,
  `SSU2_TOKEN_REQUESTS_PER_SECOND`, `ControlledPeerTestError`, `Ssu2BindError`,
  `Ssu2DialOutcome`, `Ssu2DialTarget`, `Ssu2DialTargetError`,
  `Ssu2EstablishedLink`, `Ssu2IdentityMaterial`, `Ssu2InboundI2np`,
  `Ssu2LimitKind`, `Ssu2LinkHandle`, `Ssu2NetworkCondition`,
  `Ssu2PublicationMaterial`, `Ssu2PublicationUnavailable`, `Ssu2RuntimeConfig`,
  `Ssu2RuntimeConfigError`, `Ssu2RuntimeDeadlines`, `Ssu2RuntimeLimits`,
  `Ssu2RuntimeService`, `Ssu2SendOutcome`, `Ssu2ServiceHandle`, `Ssu2Snapshot`,
  `Ssu2SocketConfig`, `Ssu2TestFaults`, `Ssu2InboundBatch`, `Ssu2InboundRelay`,
  `Ssu2RelayCounters`, `Ssu2RelayEvent`, `Ssu2RelayQueueError`
- `supervisor`: `MAX_SHUTDOWN_DEADLINE`, `ShutdownOutcome`, `ShutdownReport`,
  `Supervisor`, `SupervisorConfigError`, `SupervisorError`, `SupervisorHandle`
- Crate-root free functions: `run_blocking` (builds a disposable
  current-thread runtime for non-production launchers such as
  `tools/i2pr-interop`), `bounded_timeout`
- Re-exported from `i2pr-transport-ssu2` so `i2pr-daemon` composes controlled
  identity/address material without depending on the transport crate directly
  (Plan 184; `pq` KEM-scheme metadata added in Plan 197): `IntroKey`,
  `PqCapabilities`, `Ssu2PqKem`, `Ssu2PublicKey`, `Ssu2RouterAddress`,
  `constants`. Plan 490 adds the bounded relay vocabulary the daemon's
  introducer (Bob) role owner needs, without the daemon depending on the
  transport crate directly: `IntroducerResponseOutcome`, `RelayError`,
  `RelayIntroBlock`, `RelayRequestBlock`, `RelayResponseBlock`,
  `RelayResponseCode`, `Ssu2Endpoint`, `relay_request_preimage`,
  `relay_response_preimage`
- Re-exported from `i2pr-core`: `CancellationReason`, `DegradationCode`,
  `FailureCategory`, `HealthDetail`, `HealthSnapshot`, `HealthState`,
  `InvalidLifecycleTransition`, `LifecycleState`, `ServiceClassification`,
  `ServiceCompletion`, `ServiceFailure`, `ServiceFailureCategory`, `ServiceName`,
  `ServiceNameError`, `ShutdownReason`

## Key contracts

### `ServiceGraph` — topological validation (`graph.rs`)

`ServiceGraphBuilder::new(maximum)` rejects a zero or excessive maximum
(`GraphError::InvalidMaximum`). `register()` accumulates `ServiceSpec`s;
`build()` validates the **whole** graph before any service starts, so an
invalid graph is never partially started. `startup_order()` returns a
deterministic (lexically ordered) topological sequence.

`GraphError` variants, all verified against `graph.rs`:

- `InvalidMaximum { maximum }` — router-wide service maximum invalid.
- `DuplicateService { name }` — identifier registered twice.
- `TooManyServices { maximum }` — exceeded the explicit count maximum.
- `MissingEssentialService` — an essential service was required but none registered.
- `MissingDependency { service, dependency }` — a declared dependency was never
  registered. **The graph fails to build.**
- `SelfDependency { service }` — a service depends on itself. Fails to build.
- `DependencyCycle { services }` — cycle. Fails to build; the cycle members are
  named in the error.
- `InvalidTimeout { service, field }` — a timeout was zero or above the maximum.
- `InvalidRestartPolicy { service, classification }` — a restartable service has
  no valid policy.
- `ContradictoryStartupRequirement { service, classification }` — a service was
  declared `StartupRequirement::Optional` while classified `Essential`. The two
  statements contradict each other, so the graph refuses to resolve it silently.
- `DescriptionTooLong { service }` — static diagnostic text exceeded the bound.

A cycle or a missing dependency is therefore a **construction-time**
(`build()`) failure, not a startup-time surprise. `MAX_SERVICE_COUNT = 128`,
`MAX_SERVICE_TIMEOUT = 3_600 s`, `MAX_RESTART_ATTEMPTS = 32`. Internal
(non-exported) defaults: `DEFAULT_STARTUP_TIMEOUT = 30 s`,
`DEFAULT_READINESS_TIMEOUT = 30 s`, `DEFAULT_SHUTDOWN_GRACE = 5 s`.

`RestartPolicy::new` validates through `RestartPolicyError`:
`InvalidAttemptCount { maximum }`, `ZeroDelay` (would permit a hot loop),
`MaximumBeforeInitial`, `DelayTooLong { maximum }`.
`RestartExhaustion` is `Degrade` (keep running, publish degraded) or `Shutdown`
(cancel the graph and fail the router).

### Startup requirement (Plan 371)

`ServiceClassification` describes how a service behaves **once the router is
running**. `StartupRequirement` is a separate, orthogonal policy describing
whether the router **needs it to become ready before startup completes**:

- `StartupRequirement::Required` — the default. A service that never signals
  readiness fails router startup exactly as before.
- `StartupRequirement::Optional` — opt-in. A service that never signals
  readiness is recorded as `Degraded`/`LocalPolicy`, startup continues, and the
  service is excluded from `SupervisorSnapshot::ready`.

Two independent policies can therefore make a startup failure non-fatal, and
both are decided at registration time rather than inferred from the failure:

1. `StartupRequirement::Optional`, for a service that may be unusable from the
   start (a manager whose handshake never completes, an unresolvable executable);
2. `RestartExhaustion::Degrade` on a `Restartable` service, which is honoured
   **during startup as well as after**. Before Plan 371 the budget was only
   consulted in the steady-state handler, so a restartable service that broke in
   its first seconds took down a router that would have survived the identical
   failure a minute later.

Degrading a service and releasing the router's readiness are separate decisions:
a `Restartable` service that degraded still gates `ready` unless it *also* opts
into `StartupRequirement::Optional`. Plan 369's `app-runtime` service carries
both, because those are exactly the two distinct failures it must survive.

Two further semantics are load-bearing and pinned by tests:

- **A dependency edge constrains start order, not availability.** Once a
  dependency has degraded at startup, its dependents are still given their own
  attempt rather than being failed on its behalf with
  `DependencyUnavailable`. Without this, `Optional` would only work for leaf
  services and any real optional subsystem — which always has dependants —
  would still take the router down.
- **`SupervisorSnapshot::ready` reports operator-usable truth.** It is computed
  over services whose `startup_requirement` gates readiness *and* whose
  classification is `Essential` or `Restartable`. `RouterLifecycle::Ready` and
  `ready` are therefore consistent: an optional feature that never started does
  not leave a usable router permanently reported as unready.

### Supervisor (`supervisor.rs`)

`Supervisor::new(graph, shutdown_deadline)` → `.run() -> Result<ShutdownReport, SupervisorError>`;
`SupervisorHandle` is returned to callers via `.handle()` and offers
`shutdown(reason)`, `is_shutdown_requested()`, `snapshot()`, `runtime_snapshot(..)`,
`health(service)`, plus `forced_services()`, `completion(..)`, `completions()`.

One manager task per service, spawned onto a single
`JoinSet<ManagerOutput>` (`tasks.spawn(..)`, `supervisor.rs:575`). The manager
body is wrapped in `AssertUnwindSafe(..).catch_unwind()`, so a **panic** is
classified as `ServiceCompletion::Panic` and never propagates a payload.

Per-attempt outcome handling in `run_manager`:

- **Cancellation / requested shutdown** → returns immediately with
  `ServiceCompletion::RequestedShutdown`; no restart is attempted.
- **Non-restartable, or a non-failure completion** → returns the completion.
- **Restartable and failed, budget remaining** → `restart_count += 1`, sleep
  `policy.delay_for(restart_count)` (bounded exponential) in a `select!` against
  `token.cancelled()` so a shutdown during backoff returns immediately rather
  than waiting out the delay. If the attempt had been continuously ready and
  `reset_after_ready` is set, the counter resets to zero.
- **Budget exhausted** → `ServiceCompletion::RestartBudgetExhausted`; health
  becomes `Degraded`/`LocalPolicy` under `RestartExhaustion::Degrade`, or
  `Failed` under `RestartExhaustion::Shutdown`.

`SupervisorError`: `StartupFailed { service, completion, report }`,
`EssentialServiceFailed { .. }`, `RestartBudgetExhausted { service, report }`.
`SupervisorConfigError::InvalidShutdownDeadline` for a zero/excessive deadline.
`MAX_SHUTDOWN_DEADLINE == MAX_SERVICE_TIMEOUT` (3,600 s).

Graceful shutdown races a `tokio::time::sleep(graceful_period)` deadline
against `tasks.join_next()`. On expiry it records every still-active service as
`ServiceCompletion::ForcedAbort`, calls `tasks.abort_all()`, and drains the
`JoinSet`. Outcome is `ShutdownOutcome::Graceful` (nothing forced),
`PartiallyForced`, or `FailedCleanup`.

### `ServiceContext` and `ChildScope` (`context.rs`)

`ServiceContext` narrows the API a service receives to exactly five fields:
`name: ServiceName`, `cancellation: CancellationToken`, `readiness: Readiness`,
`health: HealthReporter`, `children: ChildScope`. A service never gets a handle
to the supervisor. Accessors: `name()`, `cancellation()`, `readiness()`,
`signal_ready()`, `health()`, `children()`.

`ChildScope::spawn(factory)` registers a child in the scope's internal
`AsyncMutex<Option<JoinSet<ChildTaskOutput>>>`; the `JoinSet` is the explicit
owner — there is no raw `JoinHandle` anywhere in the crate (the boundary script
bans the identifier outright). Each child receives its own child
`CancellationToken`, so cancelling the service cascades hierarchically
(ADR 0008). Panics are caught with `AssertUnwindSafe + catch_unwind`
(`context.rs:470`) and recorded as `ChildTaskFailure::Panic` under the scope's
`ChildFailurePolicy`.

`ChildScope::shutdown()` is the public graceful path returning a
`ChildShutdownReport`; `force_shutdown()` is `pub(crate)` — the supervisor's
internal abort path, which aborts all children and drains with a bounded poll
budget of `0..=MAX_CHILD_TASKS` iterations interleaved with `yield_now()`
(`context.rs:522`) so a non-cooperative child cannot extend shutdown
indefinitely. Finished children are reaped so that `MAX_CHILD_TASKS = 64` bounds
*live* tasks, not lifetime.

`ChildScopeError`: `Closed` (scope begun shutdown, accepts no new work),
`TooManyTasks { maximum }`. `ReadinessError`: `Duplicate`, `Closed`.
`ChildTaskFailure`: `Explicit`, `Panic`.

Health publication is backed by `tokio::sync::watch<HealthSnapshot>` — latest
state only, no unbounded history — with a monotonic `transition_sequence`.
`HealthReporter::report/ready/degraded`, `HealthReceiver::snapshot/changed`.

### Bounded channels (`channel.rs`)

Four paradigms, all bounded, all backed by `tokio::sync::mpsc` / `oneshot` /
`watch`:

| Constructor | Shape | Capacity source |
| --- | --- | --- |
| `command_channel(spec)` | multi-producer, ordered, resource-charged | `ChannelSpec.capacity`, `<= MAX_CHANNEL_CAPACITY` |
| `event_channel(spec)` | single consumer, drop-newest | `ChannelSpec.capacity` |
| `request_channel(spec)` | request/response with per-request deadline | `ChannelSpec.capacity` + oneshot reply |
| `latest_state_channel(spec)` | `watch`, latest value only | `ChannelSpec.capacity` |

`MAX_CHANNEL_CAPACITY = 4_096`, `MAX_CHANNEL_NAME_BYTES = 64`,
`MAX_QUEUE_ITEM_BYTES = 1 << 20`.

Every send is `try_send` or `send_until`. The ordering matters:
`send_until` (`channel.rs:769`) selects on
`{ cancellation.cancelled(), tokio::time::sleep_until(deadline), sender.reserve_owned() }`
with `biased;` cancellation first, and only **after** winning a queue permit
does it call `state.admit(estimate)` to take the resource lease. A blocked
sender therefore never holds a resource lease while waiting for a queue slot.
Both a `receiver_closed` re-check and a permit-drop-on-failure path exist, so a
send that loses the race releases cleanly.

Backpressure/close semantics: `try_send` returns
`SendError::Full` (bounded queue full, nothing consumed) or
`SendError::Closed`; `send_until` adds `DeadlineElapsed` and `Cancelled`. Every
terminal path increments a privacy-safe counter and emits
`event::CHANNEL_REJECTED` / `event::RESOURCE_DENIED`. `SendError<T>` variants:
`Full`, `DeadlineElapsed`, `Cancelled`, `Closed`, `ResourceDenied`,
`PayloadEstimateRequired`, `PayloadEstimateTooLarge`, `PayloadEstimateOutOfRange`
(each carrying the value where a return is possible). `ReceiveError`:
`Cancelled`, `DeadlineElapsed`, `Closed`. `TryReceiveError`: `Empty`, `Closed`.
`RequestError` adds `ResponseClosed`, `ResponseCancelled`,
`ResponseDeadlineElapsed`. `ChannelConfigError`: `InvalidName(ChannelNameError)`,
`ZeroCapacity`, `CapacityTooLarge`, `InvalidOverflowPolicy`,
`LatestStateCapacity`, `ZeroCharge`, `ItemEstimateTooLarge`, `MissingBudget`,
`WrongCommunicationClass`. `ChannelNameError`: `Empty`,
`TooLong { maximum }`, `InvalidCharacter`.

Resource charging: `QueueCharge::PerItem` or `PerBytes`, validated against a
budget before admission. `Received<T>` / `ReceivedRequest` own their lease — the
charge lives as long as the queue entry, and dropping the owner releases it.

### Cancellation (`cancel.rs`)

`CancellationToken::new()`, `.child_token()`, `.cancel(reason) -> bool`,
`.is_cancelled()`, `.reason()`, `.cancelled().await`,
`.cancelled_reason().await`. Wraps `tokio_util::CancellationToken`.

First-reason-wins: `cancel()` returns `true` only for the caller that recorded
the reason, and returns `false` if a reason is already recorded **or** an
inherited parent reason exists — a child cannot replace the reason it inherited.
`reason()` returns the local reason, else walks `parent_reason()` recursively up
the chain to the root (`cancel.rs:85-98`).

### Timers and the manual clock

The crate takes an `Arc<RuntimeClock>` (`context.rs:24`, `pub(crate)`) rather
than calling `tokio::time::Instant::now()` inline, so the supervisor, the
orchestrator, and the snapshot layer read one clock. Deadlines are always
explicit and bounded: `Ntcp2Deadline::after(dur)` returns
`Ntcp2DeadlineError::Zero` / `TooLong` rather than accepting a bad bound.

`#[tokio::test(start_paused = true)]` works because time is only ever reached
through Tokio's time source (`tokio::time::sleep`, `sleep_until`, `timeout`) —
there are no `std::time` sleeps, and `check-runtime-boundaries.sh` bans
`std::thread::sleep`, `thread::sleep`, `std::mem::forget`, and `mem::forget`
across `i2pr-runtime` and `i2pr-testkit`. Real-socket suites that need actual
elapsed time use explicit bounded `tokio::time::sleep` waits and never paused
time.

### NTCP2 admission, replay, and dial backoff (`ntcp2_runtime.rs`)

- `InboundAdmission::admit(address)` applies global, per-IP, and per-subnet
  limits; `InboundPermit` is the RAII guard released on drop.
  `AdmissionRejection`: `GlobalLimit`, `IpLimit`, `SubnetLimit`, `StatePoisoned`.
- `DialAdmission::check(key)` / `.record_failure(key)` apply bounded
  exponential backoff keyed by `DialKey`, which redacts its `[u8; 32]` in
  `Debug`. `DialKeyError::Zero`.
- `ReplayCache::new(maximum)` / `.check_and_record(token, now, retention)` is a
  bounded map with time-based expiry that **fails closed** when full;
  `ReplayCacheDecision` reports accept/reject/expired.
- `IpPrefixPolicy` carries configurable IPv4/IPv6 prefix widths.
- `BoundNtcp2Listener::bind()` → `.start(scope)` → `ListenerHandle::next()` is
  the socket-opening constructor; the accept loop is
  `scope.spawn(move |child| ..)` under the caller's `ChildScope`. Each link
  spawns reader and writer as **separate** supervised children with their own
  child token. `LinkStartError`: `ActiveLink(..)`, `ChildScope(..)`.
- `AdmittedInboundStream` carries the non-`Clone` pending permit through
  handshake work; `AuthenticatedInboundStream` retains it until active-link
  admission succeeds. Promotion releases the permit and clears dial backoff only
  at that same authenticated gate, so a failed handshake never leaks admission.
- `ExactIoError` carries a fixed `IoErrorKind` category
  (`Closed`, `Deadline`, `Cancelled`, `Failed`); `read_exact` and
  `write_all_exact` are the only raw-socket helpers.

#### The address scope (`Ntcp2DialScope`)

`Ntcp2DialScope` is the runtime's dial admission boundary. It has two
variants and one predicate:

| Variant | Admits | Refuses |
| --- | --- | --- |
| `Loopback` | loopback addresses only — **exactly** the historical clamp | every non-loopback address |
| `PrivateLan` | RFC1918 IPv4 literals only (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`) | loopback, the unspecified address, public IPv4, and every IPv6 form including ULA and IPv4-mapped literals |

`admits(&self, ip: IpAddr) -> bool` is the whole rule; `name()` returns the
stable scope name used in tracing stages and receipts (`loopback`,
`private_lan`).

`dial_authenticated_peer_in_scope(scope, ...)` is the scope-parameterized
dial. Every other check is unchanged: the peer signature, the network id, the
expected router hash, the address expiry, the admission and backoff rules,
the deadline, the cancellation, and the link promotion. The address filter is
`if !scope.admits(endpoint.ip())`.

`dial_authenticated_loopback_peer(..)` remains and now delegates to
`dial_authenticated_peer_in_scope` with `Ntcp2DialScope::Loopback`, so its
behaviour is **unchanged**. The scope is always the caller's: the runtime
never widens it, and it is never derived from configuration inside the
runtime.

`DialOutcome` gained one variant, `AddressOutOfScope`: no advertised address
fell inside the caller's permitted scope. It is distinct from `Failed`,
because "every advertised address was out of scope" is a policy outcome and
not a transport failure — a refusal that the caller should see rather than
retry.

#### Installing the dual-transport RouterInfo (`ssu2_runtime.rs`)

`Ssu2RuntimeService::install_scoped_dual_router_info(encoded, wall_now_ms,
ntcp2_endpoint, scope)` installs the dual-transport RouterInfo form after
verifying that its NTCP2 address names the separately bound endpoint **and**
falls inside `scope`, with an unprivileged port. An endpoint outside the scope
is refused exactly as the controlled profile refuses a non-loopback one, and
the scope is never widened here.

`install_controlled_dual_router_info(..)` remains and delegates with
`Ntcp2DialScope::Loopback`, so the controlled profile keeps its historical
loopback-only admission.

### `AuthenticatedLink` reader/writer supervision (`ntcp2_link.rs`)

`reader_task` (and its `writer_task` counterpart) loop: read a 2-byte length
prefix under `Ntcp2Deadline::after(deadlines.read_idle)`, decode the length,
read exactly that ciphertext, then **reserve the inbound queue accounting for
the full wire length (`2 + ciphertext_length`)**. On the frame that would
**exceed** the accounting lease, `state.reserve_inbound(wire_bytes, limits)`
returns `false` and the reader `break`s — the link closes rather than admitting
an unaccounted frame, and no partial lease is taken. Any read error, cancelled
token, or failed handoff send takes the same `break` path; the epilogue always
sets `closed` and cancels the shared link token, so the writer child is torn
down with the reader.

Every terminal path releases: `ReceivedFrameLease::Drop` releases inbound,
queued-frame drop releases outbound, and `AuthenticatedLinkSnapshot` exposes
`queue_release_underflows` so a double-release would be observable. Valid paths
leave that counter at zero (`queue_release_returns_to_baseline`).
`AuthenticatedLinkError`: `QueueFull`, `Cancelled`, `Closed`, `Frame(FrameError)`,
`Io(IoErrorKind)`, `ChildScope`. `AuthenticatedLinkStartError`: `Admission(..)`,
`QueueLimitTooLarge`, `ChildScope`. Public surface: `send_blocks`, `recv`,
`correlated_receive_oracle`, `close`, `snapshot`.

### `Ssu2RuntimeService` (`ssu2_runtime.rs`, Plans 158/159/282/499)

`Ssu2RuntimeService::new(config, identity)` validates without opening a socket;
`.start(&ChildScope, Ssu2SocketConfig) -> Result<Ssu2ServiceHandle, Ssu2BindError>`
binds the requested families and spawns **one loop task per family** under the
caller-owned `ChildScope`. `Ssu2BindError`: `NoSocket`, `Bind`, `State`,
`Scope`. Requested families are recorded before binding so a partial bind still
reports what the composition asked for.

Each loop task is receive classifier plus central scheduler: cheap length checks
→ side-effect-free `matches_inbound` trial → pending handshake routing →
intro-key prevalidation → admission, then **one** `tokio::time::sleep` recomputed
to the earliest handshake/ACK/RTO/idle deadline. No task per dial, no timer per
packet. Handshake resend batches always *replace* the pending deadline;
min-merging against a stale past value would burn the retry budget to
`RetriesExhausted`.

**Loopback bind strategy in tests:** `Ssu2SocketConfig { ipv4, ipv6 }` takes
explicit bind literals; the `ipv4` field is documented as "loopback tests use
`127.0.0.1:0`" and every integration suite passes exactly
`Some("127.0.0.1:0")` with `ipv6: None` so the OS assigns an ephemeral port
(`tests/ssu2_local.rs:180`, `tests/ssu2_peer_relay.rs:401`,
`tests/ssu2_controlled_peer_test.rs:150`). Raw probe/spoofer/forwarder sockets
also bind `127.0.0.1:0` (`tests/ssu2_local.rs:626,642`,
`tests/ssu2_peer_relay.rs:223`). `start_controlled_peer_test` additionally
*enforces* loopback and a non-zero port, returning
`ControlledPeerTestError::BindingMismatch` otherwise — the guard is in
production code, not only in tests.

Plan 159 path validation: every active session owns a `PathValidator` starting at
the promotion address. `handle_active_datagram` classifies the source only after
the session authenticated the datagram; unknown sources open at most one bounded
candidate (per-session quota plus the service-wide
`SSU2_MAX_PATH_CANDIDATES_GLOBAL = 256`), answered with one minimum-MTU
`PathChallenge` carrying OS-CSPRNG bytes. **Nothing migrates on source change
alone.** A `PathResponse` promotes only on an exact tracked-challenge match:
migration moves the endpoint plus per-IP/subnet accounting, resets stale
congestion state via `note_path_migrated` (unacked fragments retransmit fresh on
the new path), records a `ValidatedPath` reachability signal, and counts
`path_migrations`. Wrong/stale values count as `path_rejections` without
migration. The central scheduler expires candidates (`path_expirations`,
retaining the old path). `AddressObserved` records
`AuthenticatedPeerObservedExternalAddress` signals; `ReachabilityTracker` stays
`Unknown` until corroborated — a single observation can never publish
reachability.

Plan 282 adds `publication_material(wall_now_ms)`, building a strict direct SSU2
`RouterAddress` from the actual bound socket, runtime-owned static/intro keys,
and the live unexpired reachability snapshot. Unknown, non-direct, expired,
unbound, and closed states fail closed through
`Ssu2PublicationUnavailable` (`Closed`, `NoBoundSocket`, `StateUnavailable`,
`ReachabilityUnqualified`, `InvalidPublication`). The return value
(`Ssu2PublicationMaterial`) carries public address data and
categorical/expiry evidence only. `install_local_router_info` accepts future
handshake RouterInfo bytes only after signature and local identity checks,
preserved network id, strict endpoint/key binding to the actual socket, and a
size-bounded decode; replacement is atomic and already-established sessions are
not rewritten. **Plan 520** relaxes one thing: the record may carry **no** SSU2
address. Every address it *does* carry is still bound to the router's own
bound endpoint with the router's own static and intro keys, and two conflicting
SSU2 addresses are still refused, but the transport's **endpoint-less** form is
now installable -- which is what makes the withdrawal of a lapsed address
possible, and what lets the transport's own publication policy (rather than an
unconditional ad-hoc address) decide whether an endpoint may be published at
all. Plan 283 adds the Plan 103 freshness windows mirrored locally
(dependency direction forbids importing them from `i2pr-netdb`) and the
opt-in explicit-bind corroboration flag. The bind-plus-observation pair yields
exactly `CandidateReachable`; `publication_material` still requires above-floor
`Reachable`, so static loopback-homogeneous traffic stops at the evidence
boundary by design (Plan 282 stopped; Plan 283 owns the third-class strategy and
activation).

**Plan 490 — the relay handoff.** The runtime decodes and authenticates the
relay blocks; it never interprets the role. `handle_datagram` and
`drive_timeouts_locked` now return an `Ssu2InboundBatch { i2np, relay }`: the
I2NP handoff is unchanged, and the relay blocks (a Relay Request, a Relay
Intro, a Relay Response) travel on a **second bounded channel**
(`max_inbound_relay_queue`, default 16, ceiling
`MAX_SSU2_INBOUND_QUEUE_CEILING`). `Ssu2ServiceHandle::next_relay_event()`
hands them to the daemon; the channel is bounded, and a full queue counts an
`inbound_queue_drops` rather than growing. The runtime also exposes the
daemon-facing role API — `introducer_service_enabled`, `issue_relay_tag`,
`relay_tag_owner`, `on_relay_request`, `on_introducer_relay_response` — and
`introducer_publication_material(now_secs)`, which builds the specification's
introducer-only address form from the validated introducer set
(`Ssu2PublicationUnavailable::NoIntroducers` when the set is empty).

**Plan 498 — one non-blocking accessor on the relay handoff.** The runtime's
relay channel was fed by the authenticated transport path but never drained by
the daemon, so a Relay Request a peer really sent was decoded, authenticated,
and then dropped. Plan 498 adds exactly one accessor to the runtime:
`Ssu2ServiceHandle::try_next_relay_event()`, which pulls from the **existing**
bounded relay channel (`mpsc::channel(max_inbound_relay_queue)` — default 16,
ceiling `MAX_SSU2_INBOUND_QUEUE_CEILING` = 1024). It adds **no** channel and
**no** capacity, and it changes nothing about the runtime's authentication
path; `next_relay_event()` keeps its awaiting contract beside it.

The accessor is non-blocking because the drain must run on its own bounded
tick: `tokio::select!` over the two handle receivers is impossible, since
`next_inbound()` and `next_relay_event()` both take `&mut self` on the same
handle. `try_next_relay_event()` returns `None` when the channel is empty
**or** disconnected, so a closed handoff is indistinguishable from an idle one
and neither can stall the drain.

**Plan 499 — the live relay-tag request and the outbound relay carriage.**
Two gaps closed here: the runtime could never *ask* for a relay tag, and it
could never *put* a produced relay block on a session.

*The tag request.* The transport's block vocabulary already contained
`RelayTagRequest` (block 15) and `RelayTag` (block 16); only the session's
outbound control queue lacked them, and Plan 499 added exactly that
(`crates/i2pr-transport-ssu2/src/session.rs:1051` and `:1067`). The runtime's
session-event loop previously swallowed the pair in a `_ => {}` catch-all
(`ssu2_runtime.rs:6148`); it now handles both
(`ssu2_runtime.rs:6130-6147`). On `SessionEvent::RelayTagRequest` the runtime
calls `answer_relay_tag_request` (`ssu2_runtime.rs:3039`), which:

1. checks the **introducer gate** first — `introducer_enabled()`, so a router
   with the role off answers nothing and counts
   `tag_refused_disabled`;
2. mints a **nonzero tag from the OS CSPRNG** —
   `random_u32_nonzero` (`ssu2_runtime.rs:1371`), which retries up to eight
   times and fails closed rather than returning zero;
3. binds the tag to **the handshake-authenticated session peer's router
   hash** — `*peer.hash().as_bytes()` (`ssu2_runtime.rs:3067`) — never to a
   caller-supplied identity, and does so through the transport introducer, so
   the transport's quota is the bound: `MAX_RELAY_TAGS_GLOBAL` 16,
   `MAX_RELAY_TAGS_PER_PEER` 4, `RELAY_TAG_LIFETIME_SECS` 120;
4. queues the `RelayTag` answer **on that same session** and wakes the
   scheduler;
5. counts **every** outcome — observed, issued, and each of the five refusal
   reasons (`tag_refused_disabled`, `tag_refused_random`,
   `tag_refused_quota`, `tag_refused_terminated`,
   `tag_refused_control_queue_full`).

On `SessionEvent::RelayTag(u32)` the runtime counts the observed tag and
pushes it onto the **existing** bounded relay handoff as the new
`Ssu2RelayEvent::Tag(u32)` variant (`ssu2_runtime.rs:822-835`). The observed
tag creates no state of its own; it travels back because the peer that asked
for a tag is the peer that has to learn it.

*The carriage.* Four peer-facing methods on `Ssu2RuntimeService` —
`queue_relay_request` (`:2107`), `queue_relay_tag_request` (`:2121`),
`queue_relay_intro` (`:2128`) and `queue_relay_response` (`:2139`) — each
resolves the destination peer to **exactly one** live session and queues the
block on that session's bounded control queue. The resolution is a single
helper, `queue_relay_block` (`:2159`), which walks the same chain
`queue_controlled_peer_test` already uses (`state.peer_links` →
`state.active` → `record.session.…`), holds the state mutex for the lookup
and the queueing only (nothing awaits), and wakes the scheduler afterwards.
Ambiguity is **refused, not guessed**: `resolve_single_peer_link`
(`:3989`) returns `AmbiguousSession` when a peer holds more than one link.

The refusal vocabulary is `Ssu2RelayQueueError` (`:839-848`) with four
variants and stable reason labels from `reason()` (`:855-862`):
`no_session`, `ambiguous_session`, `session_terminated`,
`control_queue_full`. `relay_queue_reason` (`:4009`) maps the transport's
`SessionError::Terminated` → `SessionTerminated` and
`SessionError::LocalPolicyDenied` → `ControlQueueFull`, and treats every
other session error as a terminated session, so the runtime fails closed
rather than retrying a block it cannot carry.

*What the counters are.* `Ssu2RelayCounters` (`:959-986`) is a counts-only
accessor with a per-reason breakdown, and `Ssu2Snapshot` gains five
aggregate counters (`relay_tag_requests`, `relay_tags_issued`,
`relay_tags_observed`, `relay_blocks_queued`, `relay_blocks_refused`,
`:925-936`). No field carries a peer hash, a key, a tag value, an endpoint
or a payload.

*Two refusals are guards, not live paths.* `SessionTerminated` is **not
reachable end to end**: `remove_active_locked` (`ssu2_runtime.rs:4361-4378`)
removes the session from `state.active` and calls `remove_peer_link_locked`
(`:4019-4025`) in the same locked operation, so the *observable* refusal
after a termination is `NoSession`. `AmbiguousSession` is **not reachable end
to end either**: the transport manager's duplicate policy
(`crates/i2pr-transport/src/manager.rs:55-73`) resolves a **same-peer**
duplicate as `RejectNew`, `ReplaceExisting` or `RetainExistingDrainNew`
(`crates/i2pr-transport/src/manager.rs:25-33`) — `AcceptNew` is reserved for a
*different* peer, which
is not a duplicate — so `peer_links[peer]` never holds two links. Both
branches are asserted by focused in-crate unit rows —
`relay_peer_resolution_refuses_ambiguous_and_empty_link_sets`
(`ssu2_runtime.rs:7379`) and `relay_session_errors_map_onto_carriage_refusals`
(`:7403`) — not by an end-to-end path.

*What is still exposed.* The runtime still has the **Plan 490** public
`issue_relay_tag(tag, target_hash, now_secs)` (`:2237-2246`), which binds a
tag to a **caller-supplied** hash. Plan 499's live path does not use it and
adds no such API — the live path binds the authenticated session peer — but
the surface remains, and it is a legitimate way for a caller to mint a tag
for a peer it names.

### The outbound session keepalive (Plan 522)

- `Ssu2RuntimeDeadlines::keepalive` — `None` by default, so a router without
  the outbound peer-session pool sends **no** keepalive at all. When it is
  `Some`, it is the transport's own interval: the daemon derives it from
  `ssu2.peer_pool` and the transport's own constant, so there is no second
  value to disagree with.
- The runtime's configuration refuses a zero interval and refuses one whose
  three-times deadline is not **strictly** below the session's idle timeout,
  so the keepalive's unanswered deadline and the idle timeout can never
  disagree about when a session dies.
- `construct_session` takes the session's **direction** and passes the
  keepalive interval to an **outbound** session and to nothing else. An
  inbound session's lifetime is exactly what it was before this plan.
- The deadline belongs to the keepalive, not to the session's idle timer:
  the keepalive refreshes the session's *send* timestamp and the idle timeout
  reads the **maximum** of the send and receive timestamps, so the idle
  timeout could never detect a dead peer on its own.
- The runtime re-exports `KEEPALIVE_INTERVAL_MS` and
  `KEEPALIVE_TIMEOUT_INTERVALS`, so the daemon names the transport's own
  constants and never a second copy of them.

### `Ssu2PeerRelayService` (`ssu2_peer_relay.rs`, Plan 160)

`Ssu2PeerRelayService::new(config)` owns the five Plan 160 tables
(`PeerTestTable`, `RelayRequester`, `RelayIntroducer`, `RelayTarget`,
`IntroducerTable`) plus the router-level `ReachabilityTracker`, a per-source
sliding rate limiter, and a bounded signer registry. The service holds **no
private signing keys** — outgoing blocks are signed by caller-supplied keys.

**The introducer service is disabled by default.**
`Ssu2PeerRelayConfig { pub introducer_enabled: bool }` defaults to `false`;
`issue_relay_tag` and `on_relay_request` refuse unless it is explicitly enabled
(controlled tests opt in; `introducer_stays_disabled_by_default` pins it). The
3× response budget is enforced before crypto.

**Plan 490 — the introducer role is reachable in production.**
`Ssu2RuntimeConfig { pub introducer_service: bool }` (default `false`) is the
single gate; the daemon's `ssu2.introducer_service` key (default off) is the
only production switch. The runtime owns the socket and the bounded tables;
the daemon's role owner owns the policy and the receipts.

Two request shapes reach the same transport state machine:

- `Ssu2PeerRelayService::on_relay_request` — the **requester**-shaped
  entry point: the relay tag belongs to the requesting peer, and the
  transport's tag binding and the requester's signature preimage name
  different peers.
- `Ssu2PeerRelayService::on_relay_request_for_target` — the
  **specification's** shape (Plan 490): the relay tag identifies the
  introduction *target*, so the tag binding and the requester's signature
  preimage both name that target, and the requester's own signing key is
  supplied by the caller (the daemon resolves it from a validated
  RouterInfo). `on_introducer_relay_response` is the matching Bob-side
  response path: it correlates by nonce, requires the sender to be the
  target, verifies the target's signature, and consumes the tracked
  request so a replay is refused.

Per-source rate limits: `PEER_RELAY_RATE_SOURCES = 1024` tracked sources,
`PEER_RELAY_DATAGRAMS_PER_SECOND = 8`, cheap-drop **before** parsing.
`PEER_RELAY_MAX_SIGNERS = 128`; `PEER_RELAY_RESPONSE_BUDGET_NUMERATOR = 3`.
Inbound flow per datagram: `check_admission(source)` → protocol-table ingest
with trial-commit multi-key verification (a wrong key never mutates a peer's
test) → typed outcome mirrored into reachability as family-only signals
(`Confirmed` supports; `Mismatch`/`Firewalled` contradict; `Inconclusive`/
`Rejected` neutral; relay success → `RelayFirewalledSignal`, never direct).
`poll_expired`/`next_deadline_ms` form the single central scheduler input, and
`shutdown` returns every table, tag, record, and rate window to baseline.
`Ssu2PeerRelaySnapshot` carries counts plus the conservative reachability state
— no hashes, nonces, tags, endpoints, or signatures — and `Debug` for the
service and all tables is redacted. Sealed-session carriage of in-session blocks
is proven in `i2pr-transport-ssu2/tests/peer_relay.rs`.

### NTCP2 executor, driver, observer, and the activation guard

`ntcp2_runtime` owns bounded NTCP2 socket/link lifecycle;
`ntcp2_driver` fulfills handshake actions with exact reads/writes, bounded
deadlines, cancellation, replay admission, clock, padding, and RouterInfo
handoff; `ntcp2_link` owns authenticated frame reader/writer children and queue
leases.

**NTCP2 is not activated by default.** Three independent guards agree:

1. `crates/i2pr-daemon/src/config.rs:1018` — `default_ntcp2_enabled()` returns
   `false`, so the normal daemon does not enable NTCP2.
2. An enabled NTCP2 surface must name an explicit qualification profile.
   Only `controlled_loopback` and `private_lan_qualification` are accepted,
   and the daemon's own activation gate refuses every other shape with a
   named reason. The daemon registers its own `ntcp2-router` service; the
   transport crate's `ntcp2-transport` service is still never registered.
3. `specs/support.toml` marks the NTCP2 surfaces `status = "experimental"`,
   `advertised = false`.

The daemon does reach `Ntcp2RuntimeService` — `crates/i2pr-daemon/src/lib.rs`
constructs one inside `register_ntcp2_service`, which runs only when
`config.transport.ntcp2.enabled` is true and the activation gate admits the
configuration. The guard is the **profile**, not the absence of a reference.

The activation gate itself is not in this crate: it is
`crates/i2pr-daemon/src/ntcp2_activation.rs`, and it is a pure function over
an already-normalized configuration. Its result is the `Ntcp2DialScope` this
crate's runtime admits, and the scope is never widened inside the runtime.
The operator-facing procedure is
[`docs/operations/ntcp2-private-lan-qualification.md`](../operations/ntcp2-private-lan-qualification.md).

Plan 101
(`plans/implementation/ntcp2-transport/101-daemon-ntcp2-activation-safety-and-router-handoff-correction.md`)
is the plan of record for the daemon activation-safety
corrective; the retained development result is `protocol-defect-localized` at
`noise_authenticated` (Plan 099/100, `plans/closure/ntcp2-transport/099-status.md`).
Nothing in this crate may be read as a **public** NTCP2 activation.

`ntcp2_data_oracle` and `ntcp2_handshake_observer` are **not compiled behind a
Cargo feature** — both `mod` declarations are unconditional in `lib.rs`. What
keeps them out of production is structural: neither is referenced from
`crates/i2pr-daemon/src/`, and the oracle's own module doc states it "never
weakens security validation" (a frame failing the runtime's AEAD check is
rejected before the oracle sees it).

### `observability.rs` — snapshots and redaction (ADR 0009)

The module is "an observation boundary, not an event store". `RuntimeSnapshot`
(`::try_new()`), `SupervisorSnapshot` (via `SupervisorHandle::snapshot()` /
`Supervisor::snapshot()`), `ServiceSnapshot`, `SimulationSnapshot`, and
`RouterLifecycle`. `MAX_SNAPSHOT_CHANNELS = 256`,
`MAX_SNAPSHOT_RESOURCES = 32`; `SnapshotError` is
`TooManyChannels { maximum }` / `TooManyResources { maximum }`.

The redaction policy is explicit in the module doc: snapshots contain aggregate
counters and typed categories only, and **service health detail is omitted from
the redacted projection** so a parser-controlled string cannot become a default
diagnostic field. `RuntimeSnapshot::try_new` sorts channels by name and
resources by class for deterministic diagnostics. `TaskCounters` tracks owned
service tasks, child tasks, shutdown state, and forced aborts with atomics —
this is what proves ownership and final cleanup. `event` supplies 18 stable
event-name constants (`SERVICE_REGISTERED`, `SERVICE_READY`, `SERVICE_RESTARTING`,
`SHUTDOWN_REQUESTED`, `SHUTDOWN_FORCED`, `CHANNEL_REJECTED`, `RESOURCE_DENIED`,
the five `runtime.ntcp2.*` names, and the two `simulation.*` names). This crate
emits events through `tracing`; it never installs a global subscriber.

### Bound constants (all verified in source)

| Constant | Value | Source |
| --- | --- | --- |
| `MAX_CHANNEL_CAPACITY` | 4 096 | `channel.rs:23` |
| `MAX_CHANNEL_NAME_BYTES` | 64 | `channel.rs:25` |
| `MAX_QUEUE_ITEM_BYTES` | 1 << 20 | `channel.rs:27` |
| `MAX_CHILD_TASKS` | 64 | `context.rs:20` |
| `MAX_SERVICE_COUNT` | 128 | `graph.rs:16` |
| `MAX_SERVICE_TIMEOUT` | 3 600 s | `graph.rs:18` |
| `MAX_RESTART_ATTEMPTS` | 32 | `graph.rs:26` |
| `MAX_SHUTDOWN_DEADLINE` | = `MAX_SERVICE_TIMEOUT` (3 600 s) | `supervisor.rs:31` |
| `MAX_SNAPSHOT_CHANNELS` | 256 | `observability.rs:64` |
| `MAX_SNAPSHOT_RESOURCES` | 32 | `observability.rs:66` |
| `PEER_RELAY_RATE_SOURCES` | 1 024 | `ssu2_peer_relay.rs:61` |
| `PEER_RELAY_DATAGRAMS_PER_SECOND` | 8 | `ssu2_peer_relay.rs:63` |
| `PEER_RELAY_MAX_SIGNERS` | 128 | `ssu2_peer_relay.rs:65` |
| `PEER_RELAY_RESPONSE_BUDGET_NUMERATOR` | 3 | `ssu2_peer_relay.rs:67` |
| `MAX_SSU2_RUNTIME_DURATION` | 3 600 s | `ssu2_runtime.rs:111` |
| `MAX_SSU2_PENDING_CEILING` | 1 024 | `ssu2_runtime.rs:113` |
| `MAX_SSU2_ACTIVE_CEILING` | 1 024 | `ssu2_runtime.rs:115` |
| `MAX_SSU2_STAGED_DATAGRAMS_CEILING` | 4 096 | `ssu2_runtime.rs:117` |
| `MAX_SSU2_STAGED_BYTES_CEILING` | 64 MiB | `ssu2_runtime.rs:119` |
| `MAX_SSU2_INBOUND_QUEUE_CEILING` | 1 024 | `ssu2_runtime.rs:121` |
| `SSU2_DEFAULT_MTU` | 1 280 | `ssu2_runtime.rs:123` |
| `SSU2_CONFIRMED_MTU_PAYLOAD` | 1 000 | `ssu2_runtime.rs:125` |
| `SSU2_CACHED_TOKEN_GRACE` | 1 500 ms | `ssu2_runtime.rs:142` |
| `SSU2_TOKEN_CACHE_PER_PEER` | 2 | `ssu2_runtime.rs:144` |
| `SSU2_TOKEN_CACHE_PEERS` | 128 | `ssu2_runtime.rs:146` |
| `SSU2_TOKEN_REQUEST_SOURCES` | 1 024 | `ssu2_runtime.rs:148` |
| `SSU2_TOKEN_REQUESTS_PER_SECOND` | 8 | `ssu2_runtime.rs:150` |
| `SSU2_LINKS_PER_PEER` | 8 | `ssu2_runtime.rs:152` |
| `SSU2_MANAGER_MESSAGES_PER_LINK` | 64 | `ssu2_runtime.rs:154` |
| `SSU2_MANAGER_BYTES_PER_LINK` | 256 KiB | `ssu2_runtime.rs:156` |
| `SSU2_BACKOFF_ENTRIES` | 256 | `ssu2_runtime.rs:158` |
| `SSU2_MAX_DRAIN_PER_SESSION` | 4 | `ssu2_runtime.rs:160` |
| `SSU2_MAX_PATH_CANDIDATES_GLOBAL` | 256 | `ssu2_runtime.rs:166` |
| `SSU2_SEND_QUEUE_MESSAGES` | 64 | `ssu2_runtime.rs:3951` |
| `SSU2_SEND_QUEUE_BYTES` | 256 KiB | `ssu2_runtime.rs:3953` |
| `ORACLE_MAX_FRAMES` | 16 | `ntcp2_data_oracle.rs:45` |
| `ORACLE_MAX_PLAINTEXT_BYTES` | 256 KiB | `ntcp2_data_oracle.rs:49` |
| `ORACLE_MAX_BLOCKS` | 64 | `ntcp2_data_oracle.rs:53` |
| `ORACLE_MAX_NON_TARGET_I2NP` | 16 | `ntcp2_data_oracle.rs:57` |
| `BOUNDED_STEP_BUDGET` | 5 ms | `ntcp2_data_oracle.rs:509` |
| `ORACLE_SCHEMA` | `"i2pr-ntcp2-data-oracle-v1"` | `ntcp2_data_oracle.rs:41` |

Non-exported (`pub const` in a private module, so not part of the public
surface): `DEFAULT_STARTUP_TIMEOUT` 30 s, `DEFAULT_READINESS_TIMEOUT` 30 s,
`DEFAULT_SHUTDOWN_GRACE` 5 s (`graph.rs:18-22`); `LOCAL_ROUTER_INFO_MAX_AGE_SECS`
86 400, `LOCAL_ROUTER_INFO_MAX_FUTURE_SKEW_SECS` 3 600,
`LOCAL_ROUTER_INFO_MAX_ENCODED_LEN` 16 KiB (`ssu2_runtime.rs:132-139`).

### The governor's permit as an enforced share (Plan 492)

`bandwidth.rs` is unchanged by Plan 492; the plan *consumed* the governor's
existing permit semantics rather than adding a second accounting.

`BandwidthGovernor::capacity_permit(share_percent)` issues a
`BandwidthEnforcementPermit` that carries the configured rates and a weak
reference to the governor instance that issued it. The permit answers three
questions, and the transit participation posture asks them **at the point of
use**:

| Question | Method | Meaning when false |
| --- | --- | --- |
| Is the permit still the live one? | `is_current_for(&governor)` | the live governor is a different instance (the configuration was replaced): the share is *withdrawn* |
| Is the issuing governor still alive? | `is_healthy()` | the governor's accounting state is gone or poisoned: the share is *unhealthy* |
| What may this router spend? | `configured_limits()` | `(inbound, outbound, share_percent)`; the posture's budget is `outbound × share% × posture share limit %` |

`i2pr-daemon::transit_participation::TransitParticipationOwner` holds the
permit and revalidates it before it admits transit work and before it charges
a relay. A permit that cannot be revalidated **revokes** the participation
rather than letting the share grow, and a router with no permit at all
refuses every request (`NoEnforcedPermit`) — the share limit is never
advisory.

The governor remains the socket-level enforcement; the posture is the
router-level accounting of what the *transit role* may spend inside that
enforced share. No new channel, no new queue, and no new task was added here.

## The relay-tag request and the introducer recording (Plan 524)

A router behind a firewall needs an **introducer**. Plan 524 gives the
router the **acquisition** half of that composition, and the runtime owns
the two halves of it that are below the daemon.

**The outstanding-request set is bounded and refuses.** The runtime keeps
the set of peers this router asked for a relay tag, so that a tag arriving
for a peer nobody asked about is refused rather than recorded. The set is a
**ceiling**: at `MAX_OUTSTANDING_TAG_REQUESTS` a further request is refused
and counted, never queued and never evicting an older request. (This is a
different bound from the introducer table's own ceiling, which **evicts**
the oldest record — `crates/i2pr-transport-ssu2/src/introducer.rs`.)

**The recording is gated on the router's own request.** A `SessionEvent::RelayTag`
is recorded as an authenticated introducer only for a peer in the outstanding
set; for any other peer it is refused and counted under its own reason. The
session that carried the tag *is* the authentication, and the provenance is
`AuthenticatedDirect`. The record's `peer_hash` and `relay_tag` are the
facts the SSU2 introducer tuple publishes; the record's `endpoint` and
`intro_key` are **this router's own**, because the SSU 1 shape published the
*target's* contact material and the SSU2 form carries neither.

**The sweep runs against the real clock.** The insertion path takes the
**wall clock**, and the margin belongs to the *record*: a tag whose own
expiry is within `INTRODUCER_EXPIRY_MARGIN_SECS` is not a usable
introducer, so the record's effective expiry is pulled back by the margin
while the table's sweep still runs against the real clock. (The earlier
shape derived the sweep clock from the record's own expiry, which made the
sweep run in the future and expire live records early; the path had no
production caller until Plan 524.)

**The event still reaches the handoff.** The relay handoff is the runtime's
public authenticated-event channel, and Plan 499's live-mesh evidence reads
the minted tag through it. The **daemon's drain** is what skips the event,
so the answer to the router's own request is no longer counted as one of the
introducer role owner's refusals.

## The published form and its evidence (Plan 525)

The router publishes **one** SSU2 address, and its shape depends on the
router's own posture. The runtime owns that decision.

**The composition is one answer with two shapes.** `self_publication_material`
asks for the **direct** form first and falls back to the **introducer-only**
form only when the router's reachability evidence refuses the direct one.
A refusal that is not about reachability — a closed runtime, an unbound
runtime, a poisoned state, an invalid endpoint — is propagated unchanged:
such a router is **broken**, not firewalled, and publishing an
introducer-only address would hide the fault behind a plausible record. The
answer is a typed value (`Ssu2PublicationForm`), so a caller matches on the
form and never infers one from a refusal.

**The introducer-only form's evidence is the introducer set.** The
snapshot's evidence expiry is the **earliest** expiry among the introducers
the form publishes, so the form is withdrawn the moment its first listed
introducer dies and the next publication cycle re-selects. (The builder
passed the *build time* as the evidence expiry, and the transport's own
tested gate therefore withdrew every snapshot, so the builder could never
succeed; the path had no production caller until Plan 525.)

**The family capability is derived, not assumed.** The form publishes the
family letter of the router's **bound** socket — IPv4 when the IPv4 socket
is bound, otherwise IPv6 — and may add truthful `B` from the runtime seam
(Plan 614); the introducer-only form never carries `C`. The router never
claims a family it has no socket for.

**The install gate binds the router's own address by its form.** A direct
address must name the router's own bound endpoint with the router's own
static and intro keys. An **introducer-only** address has no endpoint: it
is reached through the introducers it publishes, so the gate requires the
router's own keys and at least one introducer. (The gate previously
required every SSU2 address to carry an endpoint, so the introducer-only
form could never be installed at all.)

## The advertised introducer role (Plan 526)

The runtime owns the **wire**, so it owns the capability the router publishes.

**The capability is composed in one place.** `capabilities_for` takes the
capability state from `live_capabilities(family)` and composes the string
through `Ssu2LiveCapabilities::capability_string`: the **family** letter comes
from the router's **bound** socket, `B` is added **only** while the
stock-compatible peer-test path is live and eligible for that family, and
`C` — the specification's Relay letter — is added **only** while the
introducer role is live (Plan 526). The direct form builds its capability
through it, and the material carries a typed field saying whether the role is
advertised, so a caller never infers the role from the address's text.
`advertised_capabilities` returns the same value the published address
carries.

**The introducer-only form never carries the role letter.** The form publishes
no endpoint, so no peer could act on a role letter it carried: the reference's
own peer-side check demands an endpoint for an introducer
(`libi2pd/RouterInfo.cpp:1059`), and the netdb's introducer rule refuses any
role letter on that form. It uses its own `introducer_capability_string`
(family plus optional truthful `B`, never `C`).

**The install gate refuses stale capability letters.** A record whose SSU2
address advertises `C` while the role is not live is refused with
`StaleIntroducerRole`, and a record advertising `B` without a live peer-test
capability for its family is refused with `StalePeerTestCapability`; both are
typed, counted refusals. The stale-role check keeps priority over the
stale-peer-test check, the installed record is left untouched, and the gate
still permits an address with neither letter. The direct and unpublished forms
are checked for their local stock capability shape, and a hostless form's `B`
requires every advertised family to be live.

## Truthful SSU2 capabilities (Plan 614)

The runtime is the only authority for the `B` and `C` bits the router
publishes.

**The live seam.** `Ssu2LiveCapabilities` has two booleans: `peer_test` and
`introducer_role`. `Ssu2RuntimeService::live_capabilities(family)` returns
`NONE` when the runtime has shut down or its socket state is unreadable; it
sets `peer_test` only while the runtime is running, the existing `peer_test`
opt-in is enabled, and a usable socket for that family is bound
(non-unspecified address, non-zero port, matching family, valid endpoint); it
sets `introducer_role` from `introducer_service_enabled()`. Configuration
opt-in alone is never eligibility.

**Composition.** `capability_string(family)` maps the live state to i2pr's own
order — family digit, then `B`, then `C` (`4`, `4B`, `4C`, `4BC`, `6`, `6B`,
`6C`, `6BC`; unknown family returns `None`) — and
`introducer_capability_string(family)` maps to family plus optional `B`
(`4`, `4B`, `6`, `6B`) and can never carry `C`. i2pr's order is one valid
stock alphabet order, not a grammar imposed on peers. The observed
peer-test-confirmed direct form (`build_observed_publication_material`) emits
`B`/`C`/`BC` from the same seam and omits the `caps` option entirely when
neither letter is live; the bound-endpoint direct form carries its family
digit.

**Local stock strictness at the gate.** The install gate keeps
`Ssu2Capabilities::parse`'s remote tolerance separate from local publication:
it refuses an explicit empty, duplicate, unknown, `f`, `R` or class-letter
`caps`, a family digit that does not cover the endpoint host, `C` on a
hostless form, and an unpublished family without a matching bound family and
port. Direct absent `caps` and any unique stock order with a live claim are
accepted. `install_refused_stale_peer_test` and
`install_refused_stale_introducer_role` count the two stale refusals in
`Ssu2Snapshot`; the daemon's self-publication counters receive the same typed
reasons. No new task, timer, socket, configuration key or dependency is added.

## The one tracker and the comparison (Plan 527)

The runtime **owns** the router's reachability. It is the only tracker, and
the product reads it.

Before Plan 527 the peer-relay service kept a second one. Every
contradicting signal was written into that second tracker and nothing read
it, so the tracker the product read could only ever say `Reachable` — and
the daemon's firewalled gate read `false` for ever. The service now keeps no
tracker: it returns the typed facts it computes, and the runtime records
them.

**The comparison.** `note_observed_external_address` takes an observed
endpoint and compares it with the router's **own bound socket**
(`bound_endpoint`, which looks the socket up by the observation's family and
yields `None` when the family has none):

- an **agreement** corroborates — the peer sees this router at the address
  the router is bound to;
- a **disagreement** **contradicts** — the peer sees this router somewhere
  else, so the router is behind a NAT and must not claim to be reachable;
- a family with **no bound socket** refuses the comparison, so the router
  neither claims a reachability it cannot compare nor invents a contradiction
  it cannot support.

A contradiction is recorded as `PeerTestResult{AddressMismatch}` and never
also as a corroborating class: one observation is one fact.

**Every typed outcome is recorded**, not only the confirming one.
`record_peer_test_outcome_locked` maps the whole typed outcome, so a
contradicting outcome reaches the product instead of being dropped.

**The relay-success recorder is the runtime's.** `note_relay_firewalled` is
the only place the relay-firewalled indication is recorded. The **requester**
side of the SSU2 relay protocol produces it in the field, and that side is
not wired yet — the recorder is here so its producer has exactly one place to
write to.

**The evidence is readable.** `reachability_evidence` returns the state, the
number of **distinct** corroborating classes behind it, the family's expiry
and the family itself, so a reader can see how much a claim rests on and not
only what the claim is.

## The observation path (Plan 529)

The runtime's promotion seam is the one place where an authenticated peer
becomes a session, so it is the one place where an authenticated peer's
**observation** of this router's address can be recorded:

```rust
let observed_address = auth.observed_address();
let mut session = i2pr_transport_ssu2::Ssu2Session::new(config, auth.into_keys()).ok()?;
if let Some(observed) = observed_address {
    self.note_observed_external_address_locked(state, observed);
}
```

The value is captured before the authenticated session is consumed, and
recorded **only once a session was really established**: a corroboration
class is never counted for a session that does not exist. The comparison
itself is Plan 527's, unchanged — it compares the observation with the
router's **own bound socket**, refuses a family with no bound socket, and
records a disagreement as Plan 528's firewalled verdict.

**What this unlocks.** The class-1 corroboration —
`AuthenticatedPeerObservedExternalAddress` — had **no field producer** outside
the controlled profile before this plan, and the corroboration floor needs
three distinct supporting classes before `Reachable`. A real handshake now
produces one, on both sides: the initiator learns the address at which the
responder sees it, and the responder learns the address at which the
initiator sees it.

**What the runtime does not do.** It adds no task, no timer and no listener,
and no configuration key. The responder's configuration no longer carries a
bound address: the value the responder publishes comes from the request's
source, and the value it **compares** against is its own bound socket, so
the two are never confused.

## The verdict path (Plan 528)

The runtime owns the router's reachability, so the runtime is where a
peer-test **verdict** becomes a reachability fact.

**`note_peer_test_verdict`** consults the specification's own table, which
the transport carries as data, and answers with a typed
`Ssu2PeerTestVerdict`:

- the FIREWALLED row is this router's own **firewalled fact** and is
  recorded as such;
- an OK row is `Reachable` — but it corroborates **nothing** by itself. The
  corroboration is the **address agreement**, and that arrives through the
  comparison;
- an unknown or ambiguous row is `Undetermined` and records nothing at all.

**`note_peer_test_outcome`** records one typed outcome under its own kind.
It is the single place a peer-test outcome becomes a reachability fact.

**The comparison.** `note_observed_external_address` compares the observed
endpoint with the router's **own bound socket**. An **agreement**
corroborates. A **disagreement** is recorded as the **firewalled verdict**,
not as a bare mismatch: a peer seeing the router at an address it does not
own **is** the router behind a NAT, and it is the same fact the
specification's FIREWALLED row reports — so both routes reach the same
state. This **corrects** Plan 527's deep-dive, which described the
disagreement as `PeerTestResult{AddressMismatch}`; Plan 527's closure record
is not rewritten.

**The controlled driver's verdict is a fact.** `ControlledPeerTestOutcome`
grew the verdicts the tree used to throw away, and the driver's error arm
keeps only the genuinely **failed** cases. A caller can therefore tell "the
test failed" from "the test succeeded and the router is behind NAT". The
daemon's controlled activation still refuses anything that is not a
confirmation.

## The explicit-bind recorder (Plan 530)

The runtime's own tracker is the only place the router's reachability lives
(Plan 527), and the transport's model says `Reachable` needs **three
distinct supporting classes**. Two of them arrive from the network — an
authenticated peer's observation of this router's address (Plan 529) and a
confirmed peer test (Plan 521). The third is the router's **own** bound
socket, and before this plan it had exactly one recorder, which only the
controlled floodfill activation called:

```rust
fn note_bound_endpoints_as_explicit_bind(&self) {
    if !self.shared.config.explicit_bind_corroboration {
        return;
    }
    let mut families = Vec::new();
    for family in [AddressFamily::Ipv4, AddressFamily::Ipv6] {
        if self.bound_endpoint(family).is_some() {
            families.push(family);
        }
    }
    // ... and the class is recorded, under the state lock.
}
```

**The recorder is private, and it is here.** The runtime owns both the
tracker and the sockets, so the runtime is the one place that knows a bind
succeeded. A daemon-side recorder would have put a reachability signal in the
daemon, which Plan 520's guard rule 10 forbids.

**The record is made at bind time**, because that is when the fact becomes
true. `start()` calls the recorder after the sockets are installed and the
loop tasks are running, next to the existing `SocketsBound` qualification
event.

**A family is recorded only when the runtime can name its own bound endpoint
for it.** The predicate is `bound_endpoint`'s, the one the publication path
already uses, so a wildcard or a port-zero bind names no address and records
nothing. The router never claims an address it cannot name.

**The gate is the existing opt-in.** `explicit_bind_corroboration` is the
runtime's own configuration flag, and it is the same flag the runtime turns
into the transport's `configured_direct_allowed`. A runtime that has not
asked for explicit-bind corroboration records nothing, and the transport
never sees a configured origin it did not earn.

**The narrow controlled recorder stays.** `note_explicit_bind_for_controlled_qualification`
is unchanged and is still called only by the controlled activation. It is
*narrower* — it refuses a non-loopback bind — and it owns a fail-closed
refusal the controlled path depends on. After this plan it is redundant for
the class, and that is the price of leaving Plan 283's foundation and the
controlled path's refusal untouched.

**What this unlocks.** The bind, the peer's observed external address and a
confirmed peer test are now three distinct classes that a router can earn in
ordinary operation, so the corroboration floor is above them and the direct
form becomes publishable.

**What the runtime does not do.** It adds no task, no timer, no listener and
no socket; the record is made synchronously inside `start()`. It adds no
configuration key and moves no default. The transport's reachability model is
untouched.

## The requester's mechanics (Plan 531)

The relay protocol's **requester** half is a router that cannot reach a peer
directly and asks the peer's introducer to reach it. The policy lives in the
daemon; the mechanics live here, because the runtime owns the sockets, the
session, the bounded tables and the transport's verification.

**The request seam.** The runtime already had
`Ssu2RuntimeService::start_relay_request`, and it had no caller. It has one
now. The transport's own requester table is driven through the peer-relay
service — the daemon does not keep a second copy of it, and it must not.

**A hole punch is out of session.** It is sealed under the *receiver's*
introduction key and it names neither a session nor a peer hash, so it cannot
ride the session-shaped relay handoff. It gets a route of its own:

```rust
if self.shared.config.relay_requester {
    if !self.shared.peer_relay.check_admission(source.ip(), now_ms) {
        self.shared.counters.cheap_drops.fetch_add(1, Ordering::Relaxed);
        return batch;
    }
    let mut punch_probe = bytes.to_vec();
    if let Ok(message) = parse_hole_punch(&mut punch_probe, &self.shared.local_intro) {
        batch.requester.push(Ssu2InboundRequesterEvent::HolePunch(
            Ssu2InboundHolePunch { source, message },
        ));
        return batch;
    }
}
```

The route sits between the session-request probe and the controlled peer-test
route, it exists only while the operator's requester opt-in is on, and a
datagram that does not parse falls through to the cheap-drop below.

**A response is routed by correlation.** A Relay Response that correlates with
one of *this router's own* live request nonces belongs to the requester role,
not to the introducer role:

```rust
SessionEvent::RelayResponse(block) => {
    if self.shared.peer_relay.is_requester_nonce(block.nonce(), now_ms) {
        requester.push(Ssu2InboundRequesterEvent::Response(
            Ssu2InboundRelay { link_id, peer, event: Ssu2RelayEvent::Response(block) },
        ));
    } else {
        relay.push(Ssu2InboundRelay {
            link_id,
            peer,
            event: Ssu2RelayEvent::Response(block),
        });
    }
}
```

The correlation table is a **routing** table — a nonce and a deadline, nothing
else — and it is written exactly where the transport's own table is written, so
the two expire on the same deadline. The signature is verified later, when the
requester owner hands the response to the transport.

**The handoff is bounded.** The requester's own handoff is a separate channel
with the same ceiling as the relay handoff
(`max_inbound_relay_queue`, default 16). A separate channel is required
because a hole punch names no link and no peer hash, and a correlated Relay
Response belongs to the requester role rather than to the introducer's.

**The signal is recorded here, not in the daemon.** The runtime owns the
tracker, so the runtime records the relay-firewalled contradiction. The daemon
calls this runtime's own `note_relay_firewalled`, and the transport's class-4
signal stays class 4 and contradicting: a router that is reachable only
through a relay is reachable *through the relay*, not directly.

**What the runtime does not do.** It adds no task, no timer, no listener and no
socket. It adds one configuration flag — `relay_requester`, default off — and
the transport's relay state machines and reachability model are untouched.

## The target's mechanics (Plan 532)

The relay protocol's **target** half is the peer that is reached: it receives
an introduction, verifies it, and answers it. The policy lives in the daemon;
the mechanics live here, because the runtime owns the sockets, the session,
the bounded tables and the transport's verification.

**The target seam.** The runtime already had
`Ssu2RuntimeService::on_target_relay_intro`, and it had no caller. It has one
now. The transport's own target table is driven through the peer-relay service
— the daemon does not keep a second copy of it, and it must not. The
introduction is verified against the specification's preimage with the
**expected introducer** and the **expected target**, so a forwarded request is
only admitted for the peer it was actually forwarded to.

**The introduction has its own bounded handoff.** A Relay Intro is addressed
to *this* router — the introducer forwarded it to the peer its tag named — so
it belongs to the target role and not to the introducer's:

```rust
SessionEvent::RelayIntro(block) => {
    if self.shared.config.relay_target {
        target.push(Ssu2InboundTarget { link_id, peer, block });
    } else {
        relay.push(Ssu2InboundRelay {
            link_id,
            peer,
            event: Ssu2RelayEvent::Intro(block),
        });
    }
}
```

The route exists only while the operator's target opt-in is on; with the opt-in
off the introduction keeps travelling the introducer's handoff exactly as
before, and the introducer owner refuses it as not its role. The target's
handoff is a **fourth** channel with the same ceiling as the relay handoff
(`max_inbound_relay_queue`, default 16), because an introduction belongs to the
target role rather than to the introducer's.

**The hole punch is staged, never sessioned.** It is sealed under the
*requester's* introduction key and it travels out of session, so it cannot ride
a session's outbound queue. The outbound seam builds it with the transport's
own codec and stages it through the runtime's existing bounded queue:

```rust
pub fn stage_relay_hole_punch(
    &self,
    requester_intro: &IntroKey,
    nonce: u32,
    charlie_endpoint: Ssu2Endpoint,
    requester_endpoint: Ssu2Endpoint,
    response: i2pr_transport_ssu2::RelayResponseBlock,
    now_secs: u64,
) -> Result<(), Ssu2RelayTargetError> {
```

The destination is checked against the router's own dial profile **before** the
datagram is built. The profile is the **union** of the two dial constructors
the runtime offers — a loopback address of either family, or an RFC1918 IPv4
literal for the private-LAN variant — so the target role can never widen the
router's reach beyond what the router already dials. A destination outside it
is refused with `DestinationRefused`, and the refusal is a count-only reason.

**The transport's table is the authority.** The runtime's peer-relay service
holds the transport's `RelayTarget` table, and the daemon keeps **no** second
copy of it. After the answer is emitted, the runtime **consumes** the pending
introduction, so a replayed introduction cannot produce a second accept and a
second hole punch.

**What the runtime does not do.** It adds no task, no timer, no listener and no
socket. It adds one configuration flag — `relay_target`, default off — and the
transport's relay state machines and reachability model are untouched. It
records no reachability signal for the target role either: a router that
answers an introduction is reachable **through the relay**, not directly.

## Dependencies

`Cargo.toml:10-22` — production, all verified present, and exactly the set the
checker allowlist permits:

| Dependency | Purpose |
| --- | --- |
| `futures-util` | `FutureExt::catch_unwind` for panic classification |
| `i2pr-core` | Runtime-neutral contracts: health snapshots, lifecycle states, budgets, names |
| `i2pr-crypto` | Transport static secrets, OS randomness |
| `i2pr-proto` | Router hashes, bounded RouterInfo decode |
| `i2pr-transport` | Transport link/session contracts |
| `i2pr-transport-ntcp2` | NTCP2 handshake/frame state machines and actions |
| `i2pr-transport-ssu2` | SSU2 handshake/session/peer-test machines, introducer table, address types |
| `rand_core` (`os_rng`) | `OsRng` fulfillment for nonces and padding |
| `tokio` | **The runtime.** Sockets, timers, tasks, sync primitives |
| `tokio-util` | `CancellationToken` primitive |
| `tracing` | Structured event emission (never a global subscriber) |
| `zeroize` | Static-secret hygiene |

`[dev-dependencies]`: `flate2`, plus `i2pr-crypto`, `i2pr-proto`,
`i2pr-transport`, `i2pr-transport-ssu2` for test fixtures. No dev-dependency on
any non-test crate that the production set does not already allow.

`scripts/check-dependency-direction.sh` allowlist for this crate
(`scripts/check-dependency-direction.sh:51-54`):

```python
"i2pr-runtime": {
    "i2pr-core", "i2pr-crypto", "i2pr-proto", "i2pr-transport", "i2pr-transport-ntcp2",
    "i2pr-transport-ssu2",
},
```

Six in-workspace edges; `rand_core`, `tokio`, `tokio-util`, `tracing`, and
`zeroize` are external and checked by `cargo deny` instead. The direction is
strictly inward: this crate depends on the runtime-neutral crates and nothing
depends back on it except `i2pr-daemon` (composition root) and `i2pr-testkit`.

Workspace-level Tokio feature set (root `Cargo.toml:65`, `default-features =
false`): `io-util`, `macros`, `net`, `rt`, `signal`, `sync`, `time`,
`test-util`. `net` is the socket surface, `time` + `test-util` are what make
`#[tokio::test(start_paused = true)]` possible, and `sync` backs the bounded
channels. `tokio-util` is `default-features = false, features = ["rt"]` — only
the cancellation primitive is used.

`#![forbid(unsafe_code)]` **is** present at `lib.rs:9`, and the workspace lint
table additionally sets `unsafe_code = "deny"`. This crate owns sockets and
timers but still holds the blanket rule, so the blanket claim in `AGENTS.md`
applies to it without exception.

## Tests

132 in-crate `#[test]` / `#[tokio::test]` functions across 14 modules, plus 30
integration tests across the 4 files in `tests/` — 162 total.

### In-crate unit tests

| Module | Tests | Notable |
| --- | --- | --- |
| `cancel.rs` | 4 async | first-reason-wins, parent reason visible to child, all waiters wake |
| `channel.rs` | 11 (8 `start_paused`) | ordering + resource charge until processing finishes, `send_until` deadline/cancel, synthetic overload graph drains with no usage or task leak, request/latest-state paths |
| `context.rs` | 3 | child scope join, bounded task limit, shutdown report |
| `graph.rs` | 6 sync | lexical topological determinism, invalid graphs rejected before startup, restartable services require a policy, optional-startup and essential classification is a contradiction, startup requirement defaults to `Required` |
| `ntcp2_data_oracle.rs` | 7 | bounded step budget, every negative bound, exact target correlation |
| `ntcp2_driver.rs` | 7 (4 `start_paused`) | initiator/responder action fulfillment, padding bounds |
| `ntcp2_handshake_observer.rs` | 2 | observer records metadata only, never payload |
| `ntcp2_link.rs` | 6 (1 `start_paused`) | `queue_release_returns_to_baseline` (RAII accounting) |
| `ntcp2_runtime.rs` | 16 (2 `start_paused`) | `admission_is_global_ip_and_subnet_bounded_and_releases`, `replay_cache_fails_closed_and_expires_deterministically`, `loopback_listener_and_exact_io_use_supervised_scope`, `link_reader_and_writer_are_joined_after_close`, `queue_entry_drop_releases_exactly_once`, `active_link_admission_is_exact_and_raii`, `queue_and_active_link_teardown_repeat_without_underflow`, `dial_scope_admits_only_its_profile_addresses`, `dial_scope_admission_set_is_exactly_the_profile_set`, `loopback_scope_refuses_a_private_lan_address`, `private_lan_scope_refuses_a_public_address` |
| `ssu2_peer_relay.rs` | 7 sync | `introducer_stays_disabled_by_default`, rate-limiter cheap-drop before crypto, quotas + shutdown to baseline, relay-request replay does not re-amplify, snapshot/Debug expose no secrets, earliest-deadline tracking, unknown signer fails closed |
| `ssu2_runtime.rs` | 26 | 5 sync validation (`limits_validate_rejects_zero_ceiling_and_scope_violations`, `deadlines_validate_ordering_and_bounds`, `dial_targets_validate_before_socket_activity`, `identity_rejects_malformed_router_info`, freshness/permit checks) + 3 real-UDP path-validation tests (`legitimate_path_migration_over_real_udp`, `spoof_burst_from_new_sources_never_migrates`, `challenge_response_control_round_trip_over_real_udp`) + 11 publication / controlled-test / network-condition tests + 3 Plan 498 non-blocking relay-pull tests (`try_next_relay_event_on_an_empty_channel_yields_none_and_consumes_nothing`, `try_next_relay_event_returns_a_queued_event_and_then_the_channel_is_empty`, `try_next_relay_event_yields_none_after_the_channel_disconnects`) + 2 Plan 499 carriage unit rows (`relay_peer_resolution_refuses_ambiguous_and_empty_link_sets`, `relay_session_errors_map_onto_carriage_refusals`) |
| `supervisor.rs` | 22 (20 `start_paused`) | `services_start_ready_and_shutdown_gracefully`, `panic_is_classified_without_payload`, `restartable_services_use_bounded_backoff`, `degradable_and_optional_failures_do_not_stop_essential_work`, `forced_shutdown_aborts_and_joins_the_owned_child_scope`, **`forced_child_cleanup_is_repeatably_joined`**, `service_child_scope_is_joined_before_manager_completion` |

`observability.rs` and `ssu2_controlled_peer_test.rs` carry no in-crate
`#[cfg(test)]` module; their behavior is covered by the integration suites.

### Integration tests (`crates/i2pr-runtime/tests/`)

| File | Tests | Pattern | Coverage |
| --- | --- | --- | --- |
| `ssu2_local.rs` | 19 | **real sockets, real time, `127.0.0.1:0`** | `tokenless_establishment_over_real_udp`, `active_peer_hashes_names_live_session_peers`, `cached_token_establishment_with_stale_recovery`, `bidirectional_i2np_exchange_with_fragmentation`, `data_loss_recovers_with_exact_once_delivery`, `ack_loss_reorder_and_duplicate_recover_exactly_once`, `malformed_and_random_traffic_creates_no_state`, `active_session_cap_denies_with_baseline_return`, `graceful_close_abrupt_peer_and_cancel_return_to_baseline`, plus 7 Plan 499 rows: `live_relay_tag_request_answers_with_a_tag_bound_to_the_requester`, `relay_tag_request_is_refused_when_the_introducer_is_disabled`, `queued_relay_intro_reaches_the_peer_intact`, `relay_carriage_without_a_live_session_is_refused`, `relay_carriage_after_the_session_terminates_is_refused`, `relay_carriage_is_refused_once_the_control_queue_is_full`, `relay_queue_error_reason_keys_are_stable` |
| `ssu2_peer_relay.rs` | 7 async | **real sockets, `127.0.0.1:0`** | direct peer test with NAT rewrite, mismatch/inconclusive, 40-datagram flood cheap-drop, relay product path ending in a live `Ssu2RuntimeService` dial with bidirectional I2NP, introducer expiry/disabled/shutdown, concurrent isolation with crossing schedules, publication/privacy integration |
| `ssu2_controlled_peer_test.rs` | 3 async | real sockets, `127.0.0.1:0` | `controlled_exchange_promotes_loopback_to_reachable_with_direct_material`, `controlled_exchange_is_refused_without_the_permit`, `controlled_apis_fail_closed` |
| `ssu2_independent.rs` | 1, `#[ignore]` | env-gated | `ssu2_independent_ipv4_interop` — `#[ignore = "Plan 161: requires exact-pinned external i2pd environment"]`. Compiled with the workspace, skipped by ordinary libtest, selected only by `tests/integration/ssu2/run-independent.sh` with `--ignored --exact`; missing env still reaches a hard failure, never a skip |

### Posture

- **Paused time is the default for state-machine and overload tests.**
  `#[tokio::test(start_paused = true)]` appears in `bandwidth.rs` (6),
  `channel.rs` (8), `ntcp2_driver.rs` (4), `ntcp2_link.rs` (1),
  `ntcp2_runtime.rs` (2), and `supervisor.rs` (20). No wall-clock sleeps
  participate in overload or state-machine assertions.
- **Real-socket suites are loopback-only and use OS-assigned ports.**
  Every bind literal in `tests/` is `127.0.0.1:0`; `ssu2_independent.rs` is the
  only file with fixed port numbers, and only because it dials an
  env-supplied exact-pinned i2pd endpoint.
- **Real-socket suites use real elapsed time** via explicit bounded
  `tokio::time::sleep` waits (`POLL_INTERVAL`, 300–400 ms settle windows) rather
  than paused time, because paused time cannot advance a real handshake.
  `check-runtime-boundaries.sh` bans `thread::sleep`, not `tokio::time::sleep`.
- **Bounded negative paths** are first-class: zero/oversized ceilings,
  zero deadlines, invalid prefixes, malformed RouterInfo, admission-limit
  denial with baseline return, replay-cache full (fails closed), unknown signer,
  introducer disabled, controlled-test permit absent, and every
  `*_fail_closed` / `*_refused` name.
- **Lease release on every drop path** is covered from both sides: the channel
  side by `queue_entry_drop_releases_exactly_once` and the synthetic-overload
  graph test, and the NTCP2 link side by
  `queue_release_returns_to_baseline` and
  `queue_and_active_link_teardown_repeat_without_underflow`. The
  `queue_release_underflows` counter makes a double-release observable rather
  than silent.
- **`--test-threads=1` is required** for `i2pr-runtime` and `i2pr-daemon`
  suites. These are real loopback socket tests; running them in parallel under
  Cargo causes flakes (notably `forced_child_cleanup_is_repeatably_joined`, a
  repeatability test that the routine floor runs serially). macOS CI builds each
  test executable once and then runs it with `--test-threads=1` for the same
  reason. The multi-socket suites are additionally written to be individually
  serial-safe by binding distinct ephemeral ports.

## Distinctive design choices

1. **Sole Tokio owner, enforced positively** — the checker allows `tokio`/
   `tokio-util` manifests in exactly `i2pr-runtime` and `i2pr-testkit`, so
   "who may hold the runtime" is a machine-checked fact rather than a convention.
2. **Capability-narrowed service context** — `ServiceContext` exposes exactly
   name, cancellation, readiness, health, and child scope; a service structurally
   cannot reach the supervisor.
3. **Resource charge lives with the queue entry, not the send** — dropping a
   `Received<T>` releases the charge, so a stalled consumer holds its budget
   honestly.
4. **`send_until` reserves the queue permit before taking the resource lease** —
   a blocked sender never pins budget while waiting for a queue slot, and the
   `biased` select puts cancellation ahead of the deadline.
5. **First-reason-wins cancellation that a child cannot overwrite** — an
   inherited parent reason is sticky, so a fast child cannot mask why the tree
   went down.
6. **`JoinSet` is the only task owner** — `supervisor.rs` and `context.rs` hold
   `JoinSet<..>`; the crate contains no `JoinHandle` identifier at all, which
   the boundary script bans outright.
7. **Bounded forced shutdown with a poll budget** — `0..=MAX_CHILD_TASKS`
   `yield_now()`-interleaved iterations stop a non-cooperative child from
   extending shutdown indefinitely, and `MAX_CHILD_TASKS` bounds *live* tasks
   because finished children are reaped.
8. **Accounting-lease admission, not post-hoc accounting** — a frame that would
   exceed the inbound lease breaks the reader *before* the lease is taken, so
   the link closes rather than running unaccounted, and
   `queue_release_underflows` makes double-release observable.
9. **Exact-once promotion at one authenticated gate** — the inbound permit and
   the dial-backoff clear are both released only after active-link admission
   succeeds, so a failed handshake leaks neither.
10. **SSU2 routes before it parses** — the side-effect-free `matches_inbound`
    trial means unknown traffic never creates persistent state, and the central
    scheduler recomputes exactly one sleep per loop instead of a timer per
    packet.
11. **Conservative reachability** — a single address observation can never
    publish reachability; the tracker stays `Unknown` until corroborated, and a
    relay success is recorded as `RelayFirewalledSignal`, never as direct
    reachability.
12. **Redacted-by-default observability** — snapshots carry aggregate counters
    and typed categories, and health *detail* is deliberately dropped from the
    redacted projection so a parser-controlled string cannot become a default
    diagnostic field.
13. **The crate is a bounded seam, not a protocol driver** — it executes
    transport actions and enforces runtime ownership, but claims no handshake,
    frame, manager-registration, or mixed-router completion.
14. **The dial scope is the caller's, and the runtime never widens it** —
    `Ntcp2DialScope` is passed in by the caller and applied as a filter, so a
    scope cannot be widened from inside the runtime by a later configuration
    change. `AddressOutOfScope` is a distinct outcome from `Failed`: "every
    advertised address was out of scope" is a policy refusal the caller should
    see, not a transport failure to retry.

## Cross-references

- [Overview](overview.md) · [Dependency graph](dependency-graph.md) ·
  [Tooling](tooling.md)
- [i2pr-core](i2pr-core.md) — the runtime-neutral contracts this crate
  specializes and re-exports.
- [i2pr-transport](i2pr-transport.md) — the link/session contract surface driven
  from supervised services.
- [i2pr-transport-ntcp2](i2pr-transport-ntcp2.md) — produces the
  `HandshakeAction` / `FrameAction` values fulfilled by `ntcp2_driver` and
  `ntcp2_link` (experimental, non-advertised).
- [i2pr-transport-ssu2](i2pr-transport-ssu2.md) — produces the SSU2
  `HandshakeAction` / `SessionAction` / `SessionEvent` values fulfilled by
  `ssu2_runtime` (Plans 158–160).
- [i2pr-daemon](i2pr-daemon.md) — the composition root that owns the listeners
  and the process runtime.
- ADRs: `docs/adr/0002-tokio-runtime-boundary.md` (Tokio at runtime-facing
  boundaries), `0003-bounded-supervised-services.md` (bounded supervised
  services and explicit cancellation), `0008-runtime-supervision-and-cancellation.md`
  (concrete runtime ownership and wakeable supervision),
  `0009-runtime-observability-and-validation.md` (privacy-aware runtime
  observability and deterministic validation).
- Plans of record: `plans/implementation/workspace-foundation/021-m2-supervision-cancellation.md`,
  `022-m2-bounded-channels-resource-governor.md`;
  `plans/implementation/ntcp2-transport/035-m3-runtime-link-manager-and-addresses.md`,
  `101-daemon-ntcp2-activation-safety-and-router-handoff-correction.md`;
  `plans/implementation/ssu2/158-m8-ssu2-udp-runtime-and-local-session-product.md`,
  `159-m8-ssu2-path-validation-publication-and-transport-selection.md`,
  `160-m8-ssu2-peer-test-and-relay-reachability.md`;
  `plans/implementation/floodfill/282-m12-runtime-publication-and-reply-delivery-contract-corrective.md`,
  `283-m12-third-class-evidence-and-controlled-activation.md`;
  `plans/implementation/network-participation/499-ssu2-introducer-live-tag-request-and-relay-block-carriage.md`.
- Closures: `plans/closure/workspace-foundation/021-closure.md`,
  `022-closure.md`; `plans/closure/ntcp2-transport/035-closure.md`,
  `037-m3-corrective-integration-closure.md`;
  `plans/closure/ssu2/158-status.md`, `159-status.md`, `160-status.md`,
  `161-status.md`, `162-status.md`; `plans/closure/floodfill/282-status.md`,
  `283-status.md`; `plans/closure/network-participation/499-status.md`.

## The establishment's mechanics (Plan 533)

The runtime owns the establishment's mechanics: the responder's token table,
the initiator's token presentation, and the one dial path both share.

**The responder's table issues the token.**
`Ssu2RuntimeService::issue_relay_establishment_token` draws eight random
bytes from the runtime's own entropy and issues them from the service state's
`TokenStore`, bound to the requester's exact source address and with no bound
responder connection id — the responder mints a fresh one at SessionCreated,
exactly as it does for a data-phase `NewToken`. The table is the **only**
authority on a presented token: `TokenStore::consume` refuses an unknown
value, an expired one, a reused one, and one presented from any other address.
A token the daemon drew for itself would be in no table, and the responder
would refuse it as unknown — which is the defect Plan 533 closes.

**The initiator presents it.** `Ssu2RuntimeService::dial_ssu2_with_token` is
the one dial path with an explicit token, and `dial_ssu2` delegates to it with
none. When an explicit token is presented the **cached-token path is
skipped**: the cache is a FIFO over the tokens peers announced, so an older
cached entry would be presented instead and the responder would refuse it as
unknown — a failure that has nothing to do with the peer's health. The cached
entry is left untouched for the dial it was issued for.

**The mechanics stay the runtime's.** The establishment is the ordinary SSU2
handshake: the same `Initiator`, the same responder, the same transcript and
the same authentication. No relay-specific session is created and the
responder's verification is never bypassed.

## The re-assertion of the standing fact (Plan 535)

The runtime's tracker holds the router's reachability (Plan 527), and the
transport's model needs **three distinct supporting classes** before it will
say `Reachable`. Two arrive from the network — an authenticated peer's
observation of this router's address (Plan 529) and a confirmed peer test
(Plan 521). The third is the router's **own** bound socket, and Plan 530 gave
it a recorder.

The recorder was the whole of Plan 530's fix, and it left a defect the plan
itself recorded: the class **lapsed** with the observation TTL. The
transport's model holds every signal as a timed observation, and the explicit
bind is a standing fact — the socket is bound and stays bound. Two of
the three classes are refreshed by their peers; this one was refreshed by
nobody. A router that had earned the class at start-up lost it by sitting
still.

**The rule is public and pure.**

```rust
pub fn explicit_bind_refresh_due(
    recorded_at: Option<Duration>,
    now: Duration,
    observation_ttl: Duration,
) -> bool {
    let Some(recorded_at) = recorded_at else {
        return true;
    };
    let half = observation_ttl / 2;
    now.saturating_sub(recorded_at) >= half
}
```

Half the lifetime, not the whole of it. The re-assertion must happen while
the previous record is still live, because the expiry poll runs on the
**read** paths: a rule of "re-assert once expired" would let a read between
the expiry and the next maintenance pass find the class already gone. The
rule fails closed — a fact that was never asserted is due, and a zero
lifetime is due on every pass, because a class that is re-asserted too often
is harmless and a class that lapses is not.

**The lifetime has one owner.** The runtime does not keep its own number for
the observation lifetime. It reads the tracker's own policy back:

```rust
let ttl = state.reachability.policy().observation_ttl();
```

so the expiry rule has exactly one owner and the runtime cannot drift from
the model that enforces it. `Ssu2RuntimeReachability` exists so the *policy*
can be configured — and so the behaviour is *provable*: the lane
configures a short lifetime and waits past it. Its production default is the
transport's own `DEFAULT_OBSERVATION_TTL`, and the daemon's mapping names
that default rather than restating it.

**The re-assertion rides the existing maintenance.** It is one step of
`drive_timeouts_locked`, the pass the socket loop already runs on every wake.
No timer, no task, no listener and no socket is added.

**The standing fact is captured at the bind.** The recorder stores the
families the router's own sockets can be named for, and the time the fact was
last asserted, in the shared state. The runtime binds once and does not
rebind, so the families never change and the re-assertion needs neither the
sockets lock nor a second clock — the runtime's lock order (sockets
— state) is never inverted.

**The re-assertion touches only this router.** It records the router's own
`LocalConfiguredBind` class and nothing else: no peer profile is written, no
peer is credited with a corroborating class, and no reachability signal is
recorded about anything but this router's own socket.

**The count is a count.** Every re-assertion increments
`explicit_bind_refreshes`, published in the snapshot as a plain `u64`. The
counter carries counts only.

**What the runtime does not do.** It changes no transport file: the signal
vocabulary, the corroboration classes, both floors, the observation lifetime
and the tracker's public surface are untouched, and the tracker gains no
method — the re-assertion *records* through the method the transport
already offers. It adds no configuration key: the daemon's configuration
surface is unchanged and its mapping names the runtime's own default policy.

## Publication of the bound address (Plan 546)

`may_publish_bound_address` is the runtime's single authority for "may this
socket's address appear in a RouterInfo". An unbound (`port == 0`) or
unspecified (`0.0.0.0`) endpoint is never publishable. Loopback always is: a
loopback address is the one address a record can name without claiming
anything about the outside world. Any other bound address is publishable only
when `Ssu2RuntimeConfig::publish_bound_address` is set, which is the operator's
statement that the host is directly reachable at that address.

Both publication entry points consult it -- `publication_material` and
`note_explicit_bind_for_controlled_qualification` -- so neither restates the
loopback condition. That second one matters more than it looks: it is the only
production source of a `LocalConfiguredBind` corroboration, which is the only
production route to `ReachableState::Reachable`, which is what
`publication_material` requires before it will produce anything at all.

**What the predicate does not do.** It does not test reachability or its
expiry; both callers still do, and Plan 546 relaxed neither. A configured bind
corroborates that the socket is bound to the address, which is exactly the
claim that is false behind NAT -- so the field's documentation says a NAT'd
host must leave it off, and that is a precondition rather than a caveat.

Before this plan the runtime published only loopback addresses, which made
`ssu2.advertise` inert and the floodfill role unreachable in every posture. The
interlock was a blacklist policy: a router that advertises a reachability it
does not have gets blocked by the peers it wastes. Plan 546 keeps the policy and
moves the judgement to an operator key that is off by default.

## The path in use is re-proved while the session lives (Plan 549)

`Reachable` needs three corroboration classes inside
`DEFAULT_OBSERVATION_TTL`. Two of them keep firing on a **stable** session:
`note_bound_endpoints_as_explicit_bind` is re-asserted from the maintenance
pass (`drive_timeouts_locked`, Plan 535), and the router's peer test completes
on its own cadence. `ValidatedPath` did not: `PathValidator::note_authenticated_packet`
returns early for the endpoint already in use, and the challenge budget is
per-session, so class 2 appeared only while a *candidate* path was being
migrated to. A healthy session therefore produced no path evidence and its
state sat at exactly the corroboration floor, which `publication_material`
refuses.

`PathValidator` now holds a `Revalidation` beside its candidates — a different
type with a different outcome (`PathEvent::Revalidated`, not
`PathEvent::Validated`) — and `request_revalidation` names the validated
endpoint, refuses a weak challenge, refuses a second request in flight, and is
bounded by `MAX_PATH_REVALIDATIONS_PER_SESSION`. `on_path_response` resolves a
re-validation **first**, and only for an exact match from the validated
endpoint, so a genuine candidate response still reaches the migration machine.

`drive_path_revalidations_locked` probes at most one session per maintenance
pass and `record_revalidated_path_locked` records `ValidatedPath` and nothing
else. The cadence is also a **scheduler deadline** (`scheduler_sleep_for`
includes `next_revalidation_ms`): without that an idle session would never wake
to prove itself, which is precisely the dependency the change removes.

The reference answers every PathChallenge unconditionally and acts on a
PathResponse only when it issued the challenge, so a re-validation costs one
small datagram and changes no peer state. The reachability model — the classes,
the floor of two, the contradiction floor of one, the lifetime — is untouched.

`Ssu2Snapshot::path_revalidations` counts the completed probes. At Plan 549,
class 1's steady-state producer was still missing; Plan 550 below adds the
in-band three-party peer test as a production producer behind the existing
opt-in.

## The class set behind the count (Plan 552)

`ReachabilitySnapshot::corroboration` was a count, and
`ReachabilityClassMask` is now the set it was counting. Bit `n` names class
`n` — configured bind, authenticated peer observation, validated path, peer
test, relay/firewalled signal — and the count is derived from the mask, so the
two fields can never disagree. The mask is built by the same
`supporting_class_mask` pass that already decided which signals corroborate, so
there is one source of truth and no second producer.

The publication refusal (`transition="publication_material_refused"`), the
reachability transition report and the daemon's floodfill-withdrawal line all
carry `supporting_class_set` and `missing_classes` beside the existing count.
`missing_classes` names absence, not a defect: class 0 counts only under the
operator's explicit-bind opt-in, class 1 needs a peer to report our address, and
class 4 never supports a claim at all.

The transition report's dedupe key is now the **state and the class set**, not
the state and the count: a class that lapses while another arrives changes the
cause without changing the count, and a count-keyed report would have said
nothing. The model itself — five signal kinds, five classes, the corroboration
floor of two, the contradiction floor of one, the 30-minute lifetime — is
unchanged; the guard in `reachability.rs` pins it.

## Production SSU2 three-party peer-test handoff (Plan 550)

`Ssu2RuntimeConfig::peer_test` mirrors the daemon's existing
`ssu2.peer_test` switch and defaults to `false`; it adds no operator key. The
surface remains experimental, opt-in and unadvertised; `router.version` stays
`0.9.62`, the inventory's advertised-surface count stays zero, and
`Cargo.toml` / `Cargo.lock` are unchanged.
When enabled, `Ssu2RuntimeService` exposes the production peer-test operations
(`start_peer_test`, signer registration, block ingest/queue, out-of-session
send, state/deadline queries and inbound draining). The
`Ssu2PeerRelayService` remains constructed exactly once by the runtime service;
the driver does not create another table owner.

The runtime authenticates in-session carriers and applies admission before
parsing out-of-session peer-test datagrams. It places typed ingress, source and
block data in a bounded inbox; at its existing global test ceiling, a full
inbox drops the oldest item and increments a count rather than growing. The
runtime does not interpret the Alice/Bob/Charlie roles: the daemon drains the
inbox, and the driver decides what each authenticated block means.

The runtime holds no signing key. Each production ingest receives the signer
key from its caller; the daemon resolves that key from a validated RouterInfo,
never from the carrying message. On a completed `DirectReachabilityConfirmed`
outcome, the runtime records two distinct facts through existing recorders: the
round trip as class 3 (`PeerTestResult`) and the helper's observed endpoint as
class 1 (`AuthenticatedPeerObservedExternalAddress`), with the existing
bound-versus-observed comparison. Address mismatch or firewalled outcomes
record only the class-3 contradiction; inconclusive and rejected outcomes
record nothing. No signal kind, class, corroboration floor or observation TTL
changes. One completed exchange therefore reaches only the two-class
`CandidateReachable` floor, not `Reachable` or publication eligibility.

**Plan 612** makes the out-of-session send family-matched and observable.
`send_peer_test_out_of_session` refuses with the existing typed
invalid-target error when `bound_peer_test_endpoint(family)` is absent for the
target's family, before taking the state lock or staging. A staged peer-test
datagram carries its message number through the staging trace, so the pump
counts `peer_test_send_failures` and logs `udp_peer_test_send_failed` with
`reason=send_failed` when `send_to` fails, even though the datagram has no
I2NP message ids; a non-peer-test datagram's failed send is unchanged. The
driver checks the returned result, so only a runtime-accepted send logs
resolved and counts completion. No new timer, task, socket, dependency,
configuration key or wire change is added.

**Plan 613** accepts the stock out-of-session body and order. The runtime
builds Alice's Msg 6 with `build_out_of_session_peer_test_to` so the outer
Address block names Charlie's destination endpoint, and Msgs 5/7 with
`build_out_of_session_peer_test` from the block's own endpoint. An accepted
Msg 6 send records `note_msg6_sent` on the peer relay table, so a later
Msg 5 is discarded and a Msg 7 without Msg 5 reaches the conservative
`Inconclusive` row. The inbound path parses with
`parse_out_of_session_peer_test_datagram`, keeps the outer observed
endpoint only for Msg 7, and passes it through `on_peer_test_observed` so
the observed endpoint is authoritative against the claimed one. Msgs 5–7
accept fresh unsigned or copied signed bodies inside the correlated
exchange; Msg 1–4 signatures and signed Msg 5 data remain verified, and
no reachability is claimed from an unsigned datagram alone. A
stock-confirmed outcome still records only the existing class-3/class-1
facts and never `R`; no new timer, task, socket, dependency,
configuration key or wire change is added.
