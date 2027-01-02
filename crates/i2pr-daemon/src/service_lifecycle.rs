//! Bounded normal-daemon Destination-group startup and retirement policy.
//!
//! This module owns only local lifecycle phase/timing information. It carries no
//! peer, Destination, address, or tunnel identifiers.
//!
//! The shared `admit_new_sessions` flag is cleared on both `request_graceful`
//! and `request_hard`. Consumers that admit new work — not only the dialing
//! tasks — read it so a graceful shutdown stops new admission at the signal
//! while established work drains by the existing retirement semantics.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use i2pr_runtime::CancellationToken;
use tokio::sync::watch;

/// Reference-informed startup spacing between the inbound and outbound pools.
pub(crate) const OUTBOUND_POOL_START_DELAY: Duration = Duration::from_secs(1);
/// i2pr's initial service-retirement target: one normal tunnel lifetime.
pub(crate) const SERVICE_RETIREMENT_TARGET: Duration = Duration::from_secs(10 * 60);
/// Absolute cap, including any active connection tail.
pub(crate) const SERVICE_RETIREMENT_HARD_CAP: Duration = Duration::from_secs(11 * 60);

/// Router shutdown intent consumed by the one normal group owner.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum LifecycleCommand {
    #[default]
    Running,
    Graceful,
    Hard,
}

/// Coarse local lifecycle state; values contain no peer or service identity.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum LifecycleStatus {
    #[default]
    Starting,
    NoGroups,
    Active,
    Retiring {
        remaining: RemainingBucket,
    },
    Drained,
    HardStopped,
    Failed,
}

/// Coarse remaining-time bucket for local status.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RemainingBucket {
    UnderOneMinute,
    OneToFiveMinutes,
    OverFiveMinutes,
}

impl RemainingBucket {
    fn from_millis(remaining_ms: u64) -> Self {
        if remaining_ms < 60_000 {
            Self::UnderOneMinute
        } else if remaining_ms < 5 * 60_000 {
            Self::OneToFiveMinutes
        } else {
            Self::OverFiveMinutes
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::UnderOneMinute => "under_one_minute",
            Self::OneToFiveMinutes => "one_to_five_minutes",
            Self::OverFiveMinutes => "over_five_minutes",
        }
    }
}

impl LifecycleStatus {
    const fn coarse_label(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::NoGroups => "no_groups",
            Self::Active => "active",
            Self::Retiring { .. } => "retiring",
            Self::Drained => "drained",
            Self::HardStopped => "hard_stopped",
            Self::Failed => "failed",
        }
    }

    const fn remaining_bucket_label(self) -> &'static str {
        match self {
            Self::Retiring { remaining } => remaining.label(),
            _ => "none",
        }
    }
}

/// Shared command/status handles between daemon shutdown and the SSU2 group
/// owner. The watch channels retain only their latest bounded state.
#[derive(Clone)]
pub(crate) struct ServiceLifecycleController {
    command: watch::Sender<LifecycleCommand>,
    status: watch::Sender<LifecycleStatus>,
    ssu2_sessions: Arc<AtomicUsize>,
    transit_registrations: Arc<AtomicUsize>,
    ntcp2_routes: Arc<OnceLock<crate::router_i2np::Ntcp2RouterDeliveryRegistry>>,
    admit_new_sessions: Arc<AtomicBool>,
}

impl std::fmt::Debug for ServiceLifecycleController {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ServiceLifecycleController(..)")
    }
}

impl ServiceLifecycleController {
    pub(crate) fn new() -> Self {
        let (command, _) = watch::channel(LifecycleCommand::Running);
        let (status, _) = watch::channel(LifecycleStatus::Starting);
        Self {
            command,
            status,
            ssu2_sessions: Arc::new(AtomicUsize::new(0)),
            transit_registrations: Arc::new(AtomicUsize::new(0)),
            ntcp2_routes: Arc::new(OnceLock::new()),
            admit_new_sessions: Arc::new(AtomicBool::new(true)),
        }
    }

    pub(crate) fn status(&self) -> LifecycleStatus {
        *self.status.borrow()
    }

    pub(crate) fn command(&self) -> LifecycleCommand {
        *self.command.borrow()
    }

    pub(crate) fn set_status(&self, status: LifecycleStatus) {
        if *self.status.borrow() == status {
            return;
        }
        self.status.send_replace(status);
        tracing::info!(
            lifecycle = status.coarse_label(),
            remaining = status.remaining_bucket_label(),
            "service group lifecycle changed"
        );
    }

    /// Requests graceful shutdown: clears the shared admission flag first
    /// (new dials and transit builds stop at the signal), then publishes the
    /// graceful command without cancelling already established work.
    pub(crate) fn request_graceful(&self) {
        self.admit_new_sessions.store(false, Ordering::Release);
        if *self.command.borrow() == LifecycleCommand::Running {
            self.command.send_replace(LifecycleCommand::Graceful);
        }
    }

    pub(crate) fn request_hard(&self) {
        self.admit_new_sessions.store(false, Ordering::Release);
        self.command.send_replace(LifecycleCommand::Hard);
        self.set_status(LifecycleStatus::HardStopped);
    }

    /// Enabled SSU2 has no current observation until the pump samples it.
    pub(crate) fn expect_ssu2_sessions(&self) {
        self.ssu2_sessions.store(usize::MAX, Ordering::Release);
    }

    pub(crate) fn attach_ntcp2_routes(
        &self,
        routes: crate::router_i2np::Ntcp2RouterDeliveryRegistry,
    ) -> bool {
        self.ntcp2_routes.set(routes).is_ok()
    }

    /// Records the existing live SSU2 session count; the disabled family is zero.
    pub(crate) fn note_ssu2_sessions(&self, count: Option<usize>) {
        self.ssu2_sessions
            .store(count.unwrap_or(usize::MAX), Ordering::Release);
    }

    /// Current authenticated route generations plus the SSU2 pump's latest
    /// sample. Unavailable is distinct from a confirmed empty population.
    pub(crate) fn transport_sessions(&self) -> Option<usize> {
        let (ntcp2, ssu2) = self.transport_family_sessions();
        ntcp2?.checked_add(ssu2?)
    }

    fn transport_family_sessions(&self) -> (Option<usize>, Option<usize>) {
        let ssu2 = self.ssu2_sessions.load(Ordering::Acquire);
        let ntcp2 = match self.ntcp2_routes.get() {
            Some(routes) => routes.live_route_count(),
            None => Some(0),
        };
        (ntcp2, (ssu2 != usize::MAX).then_some(ssu2))
    }

    /// Optional coarse observations at the existing transport owner's cadence.
    pub(crate) fn log_transport_sessions(&self) {
        let (ntcp2, ssu2) = self.transport_family_sessions();
        tracing::debug!(
            target: "i2pr_daemon::transport_retirement",
            ntcp2_routes = ?ntcp2,
            ssu2_sessions = ?ssu2,
            "transport retirement session sample"
        );
    }

    /// Participating registrations are distinct from authenticated links.
    pub(crate) fn note_transit_registrations(&self, count: Option<usize>) {
        self.transit_registrations
            .store(count.unwrap_or(usize::MAX), Ordering::Release);
    }

    pub(crate) fn transit_registrations(&self) -> Option<usize> {
        let count = self.transit_registrations.load(Ordering::Acquire);
        (count != usize::MAX).then_some(count)
    }

    /// Whether the shared admission cutoff has not been requested.
    pub(crate) fn admission_open(&self) -> bool {
        self.admit_new_sessions.load(Ordering::Acquire)
    }

    /// Shared flag the dialing tasks read. Graceful and hard shutdown clear it
    /// so a new session is not opened while existing ones are closing.
    pub(crate) fn admit_new_sessions_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.admit_new_sessions)
    }

    /// Resolves when the service-group status is already terminal.
    ///
    /// The router shutdown path decides for itself, because a router with no
    /// service groups is already terminal and must still wait on transport
    /// sessions. The method stays for that group-status question.
    #[allow(dead_code)]
    pub(crate) async fn wait_for_terminal_status(&self) -> LifecycleStatus {
        let mut status = self.status.subscribe();
        loop {
            let current = *status.borrow_and_update();
            if matches!(
                current,
                LifecycleStatus::NoGroups
                    | LifecycleStatus::Drained
                    | LifecycleStatus::HardStopped
                    | LifecycleStatus::Failed
            ) {
                return current;
            }
            if status.changed().await.is_err() {
                return LifecycleStatus::Failed;
            }
        }
    }
}

/// Pure retirement state used by the production group product and
/// manual-time lifecycle tests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RetirementState {
    Retiring {
        natural_deadline_ms: u64,
        hard_deadline_ms: u64,
    },
    Drained,
    HardCapReached,
    HardStopped,
}

impl RetirementState {
    pub(crate) fn begin(
        now_ms: u64,
        published_lease_expiry_ms: Option<u64>,
        active_connections: usize,
    ) -> Self {
        let hard_deadline_ms = now_ms.saturating_add(
            SERVICE_RETIREMENT_HARD_CAP
                .as_millis()
                .min(u128::from(u64::MAX)) as u64,
        );
        let target_deadline_ms = now_ms.saturating_add(
            SERVICE_RETIREMENT_TARGET
                .as_millis()
                .min(u128::from(u64::MAX)) as u64,
        );
        let natural_deadline_ms = published_lease_expiry_ms
            .unwrap_or(now_ms)
            .max(now_ms)
            .min(target_deadline_ms);
        if active_connections == 0 && natural_deadline_ms == now_ms {
            Self::Drained
        } else {
            Self::Retiring {
                natural_deadline_ms,
                hard_deadline_ms,
            }
        }
    }

    pub(crate) fn advance(self, now_ms: u64, active_connections: usize) -> Self {
        match self {
            Self::Retiring {
                natural_deadline_ms: _,
                hard_deadline_ms,
            } if now_ms >= hard_deadline_ms => Self::HardCapReached,
            Self::Retiring {
                natural_deadline_ms,
                ..
            } if now_ms >= natural_deadline_ms && active_connections == 0 => Self::Drained,
            other => other,
        }
    }

    pub(crate) fn hard_stop(self) -> Self {
        match self {
            Self::Drained | Self::HardCapReached | Self::HardStopped => self,
            Self::Retiring { .. } => Self::HardStopped,
        }
    }

    pub(crate) fn status(self, now_ms: u64) -> LifecycleStatus {
        match self {
            Self::Retiring {
                natural_deadline_ms,
                hard_deadline_ms,
            } => {
                let deadline = natural_deadline_ms.min(hard_deadline_ms);
                LifecycleStatus::Retiring {
                    remaining: RemainingBucket::from_millis(deadline.saturating_sub(now_ms)),
                }
            }
            Self::Drained | Self::HardCapReached => LifecycleStatus::Drained,
            Self::HardStopped => LifecycleStatus::HardStopped,
        }
    }
}

/// A service-group status that no longer has work of its own to retire.
pub(crate) const fn groups_settled(status: LifecycleStatus) -> bool {
    matches!(
        status,
        LifecycleStatus::NoGroups
            | LifecycleStatus::Drained
            | LifecycleStatus::HardStopped
            | LifecycleStatus::Failed
    )
}

/// Whether graceful shutdown may hand the process to the supervisor.
///
/// Settled groups with no transport sessions stop at once. Open sessions are
/// given one tunnel lifetime, ten minutes, to close. A group that is still
/// retiring keeps the router up until it drains or the eleven-minute cap.
pub(crate) fn graceful_shutdown_complete(
    status: LifecycleStatus,
    transport_sessions: Option<usize>,
    transit_registrations: Option<usize>,
    elapsed: Duration,
) -> bool {
    if elapsed >= SERVICE_RETIREMENT_HARD_CAP {
        return true;
    }
    if !groups_settled(status) {
        return false;
    }
    (transport_sessions == Some(0) && transit_registrations == Some(0))
        || elapsed >= SERVICE_RETIREMENT_TARGET
}

/// Waits one bounded inbound-first startup interval and remains promptly
/// cancellable by the owning service runtime.
pub(crate) async fn wait_for_outbound_pool_start(cancellation: &CancellationToken) -> bool {
    tokio::select! {
        biased;
        _ = cancellation.cancelled() => false,
        _ = tokio::time::sleep(OUTBOUND_POOL_START_DELAY) => true,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use i2pr_runtime::CancellationToken;

    use super::{
        LifecycleCommand, LifecycleStatus, RetirementState, SERVICE_RETIREMENT_HARD_CAP,
        SERVICE_RETIREMENT_TARGET, ServiceLifecycleController,
    };

    #[tokio::test(start_paused = true)]
    async fn outbound_start_waits_full_second_and_observes_cancellation() {
        let cancellation = CancellationToken::new();
        let wait = tokio::spawn({
            let cancellation = cancellation.clone();
            async move { super::wait_for_outbound_pool_start(&cancellation).await }
        });
        tokio::time::advance(Duration::from_millis(999)).await;
        assert!(!wait.is_finished());
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(wait.await.expect("delay task completed"));

        let cancelled = CancellationToken::new();
        cancelled.cancel(i2pr_core::CancellationReason::OperatorRequest);
        assert!(!super::wait_for_outbound_pool_start(&cancelled).await);
    }

    #[test]
    fn graceful_shutdown_lets_open_sessions_close_for_ten_minutes() {
        assert!(super::graceful_shutdown_complete(
            LifecycleStatus::NoGroups,
            Some(0),
            Some(0),
            Duration::ZERO
        ));
        assert!(!super::graceful_shutdown_complete(
            LifecycleStatus::NoGroups,
            Some(2),
            Some(0),
            Duration::from_secs(599)
        ));
        assert!(super::graceful_shutdown_complete(
            LifecycleStatus::NoGroups,
            Some(2),
            Some(0),
            SERVICE_RETIREMENT_TARGET
        ));
        assert!(!super::graceful_shutdown_complete(
            LifecycleStatus::Active,
            Some(0),
            Some(0),
            Duration::ZERO
        ));
        assert!(!super::graceful_shutdown_complete(
            LifecycleStatus::Retiring {
                remaining: super::RemainingBucket::OverFiveMinutes,
            },
            Some(0),
            Some(0),
            SERVICE_RETIREMENT_TARGET
        ));
        assert!(super::graceful_shutdown_complete(
            LifecycleStatus::Active,
            Some(3),
            Some(0),
            SERVICE_RETIREMENT_HARD_CAP
        ));
        assert!(super::graceful_shutdown_complete(
            LifecycleStatus::Drained,
            Some(0),
            Some(0),
            Duration::ZERO
        ));

        assert!(!super::graceful_shutdown_complete(
            LifecycleStatus::NoGroups,
            None,
            Some(0),
            Duration::ZERO,
        ));
        assert!(super::graceful_shutdown_complete(
            LifecycleStatus::NoGroups,
            None,
            Some(0),
            SERVICE_RETIREMENT_TARGET,
        ));

        assert!(!super::graceful_shutdown_complete(
            LifecycleStatus::NoGroups,
            Some(0),
            Some(1),
            Duration::from_secs(599),
        ));
        assert!(!super::graceful_shutdown_complete(
            LifecycleStatus::NoGroups,
            Some(0),
            None,
            Duration::ZERO,
        ));
        assert!(super::graceful_shutdown_complete(
            LifecycleStatus::NoGroups,
            Some(0),
            None,
            SERVICE_RETIREMENT_TARGET,
        ));
    }

    #[tokio::test]
    async fn settled_status_is_already_terminal() {
        let lifecycle = ServiceLifecycleController::new();
        lifecycle.set_status(LifecycleStatus::NoGroups);
        assert_eq!(
            lifecycle.wait_for_terminal_status().await,
            LifecycleStatus::NoGroups
        );
    }

    #[test]
    fn graceful_shutdown_stops_admitting_new_sessions() {
        let lifecycle = ServiceLifecycleController::new();
        assert!(
            lifecycle
                .admit_new_sessions_flag()
                .load(std::sync::atomic::Ordering::Acquire)
        );
        assert_eq!(lifecycle.transport_sessions(), Some(0));
        assert_eq!(lifecycle.transport_family_sessions(), (Some(0), Some(0)));
        lifecycle.expect_ssu2_sessions();
        assert_eq!(lifecycle.transport_sessions(), None);
        assert_eq!(lifecycle.transport_family_sessions(), (Some(0), None));
        lifecycle.note_ssu2_sessions(Some(4));
        assert_eq!(lifecycle.transport_sessions(), Some(4));
        lifecycle.note_ssu2_sessions(None);
        assert_eq!(lifecycle.transport_sessions(), None);
        lifecycle.request_graceful();
        assert!(
            !lifecycle
                .admit_new_sessions_flag()
                .load(std::sync::atomic::Ordering::Acquire)
        );
    }

    #[test]
    fn zero_group_state_drains_without_waiting() {
        assert_eq!(
            RetirementState::begin(12_000, None, 0),
            RetirementState::Drained
        );
    }

    #[test]
    fn published_leases_and_connections_retire_with_target_and_hard_cap() {
        let state = RetirementState::begin(10_000, Some(310_000), 1);
        assert_eq!(
            state,
            RetirementState::Retiring {
                natural_deadline_ms: 310_000,
                hard_deadline_ms: 670_000,
            }
        );
        assert_eq!(
            state.advance(310_000, 1),
            RetirementState::Retiring {
                natural_deadline_ms: 310_000,
                hard_deadline_ms: 670_000,
            },
            "open streams can outlive published leases"
        );
        assert_eq!(state.advance(310_001, 0), RetirementState::Drained);
        assert_eq!(state.advance(670_000, 1), RetirementState::HardCapReached);
        assert_eq!(
            SERVICE_RETIREMENT_TARGET.as_secs(),
            600,
            "normal target is one tunnel lifetime"
        );
        assert_eq!(SERVICE_RETIREMENT_HARD_CAP.as_secs(), 660);
    }

    #[test]
    fn hard_shutdown_bypasses_graceful_deadline() {
        let state = RetirementState::begin(0, Some(600_000), 1);
        assert_eq!(state.hard_stop(), RetirementState::HardStopped);
        assert_eq!(state.hard_stop().status(0), LifecycleStatus::HardStopped);
    }

    #[test]
    fn hard_shutdown_upgrades_graceful_and_status_is_coarse() {
        let lifecycle = ServiceLifecycleController::new();
        lifecycle.set_status(LifecycleStatus::Active);
        lifecycle.request_graceful();
        assert_eq!(lifecycle.command(), LifecycleCommand::Graceful);
        lifecycle.request_graceful();
        assert_eq!(lifecycle.command(), LifecycleCommand::Graceful);
        lifecycle.request_hard();
        assert_eq!(lifecycle.command(), LifecycleCommand::Hard);
        assert_eq!(lifecycle.status(), LifecycleStatus::HardStopped);
        assert_eq!(LifecycleStatus::HardStopped.coarse_label(), "hard_stopped");
        assert_eq!(
            LifecycleStatus::Retiring {
                remaining: super::RemainingBucket::OneToFiveMinutes,
            }
            .remaining_bucket_label(),
            "one_to_five_minutes"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn retirement_trace_waits_for_lease_and_connections_but_respects_hard_cap() {
        let mut state = RetirementState::begin(0, Some(180_000), 1);
        assert_eq!(
            state.status(0),
            LifecycleStatus::Retiring {
                remaining: super::RemainingBucket::OneToFiveMinutes,
            }
        );
        tokio::time::advance(Duration::from_secs(180)).await;
        state = state.advance(180_000, 1);
        assert!(matches!(state, RetirementState::Retiring { .. }));
        state = state.advance(180_001, 0);
        assert_eq!(state, RetirementState::Drained);

        let mut capped = RetirementState::begin(0, Some(600_000), 1);
        tokio::time::advance(SERVICE_RETIREMENT_HARD_CAP).await;
        capped = capped.advance(SERVICE_RETIREMENT_HARD_CAP.as_millis() as u64, 1);
        assert_eq!(capped, RetirementState::HardCapReached);
    }
}
