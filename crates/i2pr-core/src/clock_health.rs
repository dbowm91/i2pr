//! Local wall-clock continuity assessment. Healthy means locally stable, not UTC-synchronized.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// One wall-time reading bracketed by monotonic readings from the same origin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClockSample {
    pub wall_utc: Duration,
    pub monotonic_before: Duration,
    pub monotonic_after: Duration,
}

/// Synchronous OS-managed time reader. The caller owns all scheduling.
pub struct SystemClock {
    origin: Instant,
}

impl Default for SystemClock {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl SystemClock {
    pub fn monotonic_now(&self) -> Result<Duration, ClockFault> {
        Instant::now()
            .checked_duration_since(self.origin)
            .ok_or(ClockFault::MonotonicRegressed)
    }

    pub fn sample(&self) -> Result<ClockSample, ClockFault> {
        let monotonic_before = self.monotonic_now()?;
        let wall_utc = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ClockFault::BeforeEpoch)?;
        let monotonic_after = self.monotonic_now()?;
        Ok(ClockSample {
            wall_utc,
            monotonic_before,
            monotonic_after,
        })
    }
}

/// Reasons explain local observations without exporting absolute timestamps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockFault {
    Unavailable,
    BeforeEpoch,
    MonotonicRegressed,
    SampleTooWide,
    WallRegressed,
    Discontinuity,
    ObservationGap,
    Stale,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockHealth {
    /// Insufficient observations to establish local stability.
    Unknown,
    /// A local fault was observed; recovery has not completed.
    Degraded(ClockFault),
    /// Recent, consecutive samples agree within the local policy.
    Healthy,
}

/// Independent local monitoring policy; none of these bounds changes wire freshness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClockPolicy {
    max_disagreement: Duration,
    max_gap: Duration,
    max_sample_span: Duration,
    recovery_span: Duration,
    recovery_intervals: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidClockPolicy;

impl Default for ClockPolicy {
    fn default() -> Self {
        Self {
            max_disagreement: Duration::from_secs(2),
            max_gap: Duration::from_secs(30),
            max_sample_span: Duration::from_millis(100),
            recovery_span: Duration::from_secs(5),
            recovery_intervals: 3,
        }
    }
}

impl ClockPolicy {
    pub fn new(
        max_disagreement: Duration,
        max_gap: Duration,
        max_sample_span: Duration,
        recovery_span: Duration,
        recovery_intervals: u8,
    ) -> Result<Self, InvalidClockPolicy> {
        if max_sample_span.is_zero()
            || max_disagreement < max_sample_span
            || max_disagreement > Duration::from_secs(10)
            || max_gap > Duration::from_secs(300)
            || max_sample_span > Duration::from_secs(1)
            || max_disagreement >= max_gap
            || recovery_span < max_disagreement
            || recovery_span > max_gap
            || recovery_intervals < 3
        {
            return Err(InvalidClockPolicy);
        }
        Ok(Self {
            max_disagreement,
            max_gap,
            max_sample_span,
            recovery_span,
            recovery_intervals,
        })
    }
}

/// Constant-state local assessment owner. It never corrects a clock or consults peers.
pub struct ClockMonitor {
    policy: ClockPolicy,
    health: ClockHealth,
    previous: Option<ClockSample>,
    recovery_anchor: Option<ClockSample>,
    stable_intervals: u8,
}

impl Default for ClockMonitor {
    fn default() -> Self {
        Self::new(ClockPolicy::default())
    }
}

impl ClockMonitor {
    pub fn new(policy: ClockPolicy) -> Self {
        Self {
            policy,
            health: ClockHealth::Unknown,
            previous: None,
            recovery_anchor: None,
            stable_intervals: 0,
        }
    }

    /// Incorporate a sample, or explicitly record a failed clock read.
    pub fn observe(&mut self, sample: Result<ClockSample, ClockFault>) -> ClockHealth {
        let sample = match sample {
            Ok(sample) => sample,
            Err(fault) => return self.degrade(fault, None),
        };
        let Some(width) = sample.monotonic_after.checked_sub(sample.monotonic_before) else {
            return self.degrade(ClockFault::MonotonicRegressed, None);
        };
        if width > self.policy.max_sample_span {
            return self.degrade(ClockFault::SampleTooWide, None);
        }
        let Some(previous) = self.previous else {
            self.previous = Some(sample);
            self.recovery_anchor = Some(sample);
            return self.health;
        };
        if let Err(fault) = self.check_interval(previous, sample, true) {
            return self.degrade(fault, Some(sample));
        }
        self.previous = Some(sample);
        let anchor = self.recovery_anchor.unwrap_or(previous);
        if let Err(fault) = self.check_interval(anchor, sample, false) {
            return self.degrade(fault, Some(sample));
        }
        self.stable_intervals = self.stable_intervals.saturating_add(1);
        let elapsed = sample
            .monotonic_before
            .saturating_sub(anchor.monotonic_after);
        if self.stable_intervals >= self.policy.recovery_intervals
            && elapsed >= self.policy.recovery_span
        {
            self.health = ClockHealth::Healthy;
            self.recovery_anchor = Some(sample);
            self.stable_intervals = 0;
        }
        self.health
    }

    /// Query from the same monotonic origin. An expired or failed observation
    /// invalidates recovery; a later sample must establish stability again.
    pub fn status_at(&mut self, now: Result<Duration, ClockFault>) -> ClockHealth {
        let now = match now {
            Ok(now) => now,
            Err(fault) => return self.degrade(fault, None),
        };
        if let Some(previous) = self.previous {
            let Some(age) = now.checked_sub(previous.monotonic_after) else {
                return self.degrade(ClockFault::MonotonicRegressed, None);
            };
            if age > self.policy.max_gap {
                return self.degrade(ClockFault::Stale, None);
            }
        }
        self.health
    }

    fn degrade(&mut self, fault: ClockFault, baseline: Option<ClockSample>) -> ClockHealth {
        self.health = ClockHealth::Degraded(fault);
        self.previous = baseline;
        self.recovery_anchor = baseline;
        self.stable_intervals = 0;
        self.health
    }

    fn check_interval(
        &self,
        previous: ClockSample,
        current: ClockSample,
        check_gap: bool,
    ) -> Result<(), ClockFault> {
        let minimum = current
            .monotonic_before
            .checked_sub(previous.monotonic_after)
            .ok_or(ClockFault::MonotonicRegressed)?;
        let maximum = current
            .monotonic_after
            .checked_sub(previous.monotonic_before)
            .ok_or(ClockFault::MonotonicRegressed)?;
        if maximum.is_zero() {
            return Err(ClockFault::MonotonicRegressed);
        }
        let wall = current
            .wall_utc
            .checked_sub(previous.wall_utc)
            .ok_or(ClockFault::WallRegressed)?;
        if check_gap && maximum > self.policy.max_gap {
            return Err(ClockFault::ObservationGap);
        }
        if wall < minimum.saturating_sub(self.policy.max_disagreement)
            || wall > maximum.saturating_add(self.policy.max_disagreement)
        {
            return Err(ClockFault::Discontinuity);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(value: u64) -> Duration {
        Duration::from_secs(value)
    }

    fn sample(wall: u64, mono: u64) -> Result<ClockSample, ClockFault> {
        Ok(ClockSample {
            wall_utc: secs(wall),
            monotonic_before: secs(mono),
            monotonic_after: secs(mono),
        })
    }

    fn stabilize(monitor: &mut ClockMonitor, wall: u64, mono: u64) {
        monitor.observe(sample(wall, mono));
        monitor.observe(sample(wall + 2, mono + 2));
        monitor.observe(sample(wall + 4, mono + 4));
        assert_eq!(
            monitor.observe(sample(wall + 6, mono + 6)),
            ClockHealth::Healthy
        );
    }

    #[test]
    fn startup_and_recovery_need_count_and_elapsed_time() {
        let mut monitor = ClockMonitor::default();
        assert_eq!(monitor.status_at(Ok(secs(0))), ClockHealth::Unknown);
        for tick in 0..=4 {
            assert_eq!(
                monitor.observe(sample(100 + tick, tick)),
                ClockHealth::Unknown
            );
        }
        assert_eq!(monitor.observe(sample(105, 5)), ClockHealth::Healthy);
        assert_eq!(
            monitor.observe(sample(200, 6)),
            ClockHealth::Degraded(ClockFault::Discontinuity)
        );
        assert_eq!(
            monitor.observe(sample(201, 7)),
            ClockHealth::Degraded(ClockFault::Discontinuity)
        );
        stabilize(&mut monitor, 202, 8);
    }

    #[test]
    fn backward_wall_and_monotonic_steps_degrade() {
        let mut monitor = ClockMonitor::default();
        stabilize(&mut monitor, 100, 0);
        assert_eq!(
            monitor.observe(sample(105, 7)),
            ClockHealth::Degraded(ClockFault::WallRegressed)
        );
        assert_eq!(
            monitor.observe(sample(106, 6)),
            ClockHealth::Degraded(ClockFault::MonotonicRegressed)
        );
    }

    #[test]
    fn gap_suspend_and_stale_queries_require_new_recovery() {
        let mut monitor = ClockMonitor::default();
        stabilize(&mut monitor, 100, 0);
        assert_eq!(
            monitor.observe(sample(146, 46)),
            ClockHealth::Degraded(ClockFault::ObservationGap)
        );
        stabilize(&mut monitor, 148, 48);
        assert_eq!(
            monitor.observe(sample(200, 55)),
            ClockHealth::Degraded(ClockFault::Discontinuity)
        );
        stabilize(&mut monitor, 202, 57);
        assert_eq!(monitor.status_at(Ok(secs(93))), ClockHealth::Healthy);
        assert_eq!(
            monitor.status_at(Ok(secs(94))),
            ClockHealth::Degraded(ClockFault::Stale)
        );
        assert_eq!(
            monitor.observe(sample(250, 95)),
            ClockHealth::Degraded(ClockFault::Stale)
        );
        stabilize(&mut monitor, 252, 97);
    }

    #[test]
    fn unavailable_sample_and_invalid_brackets_clear_evidence() {
        let mut monitor = ClockMonitor::default();
        stabilize(&mut monitor, 100, 0);
        assert_eq!(
            monitor.observe(Err(ClockFault::Unavailable)),
            ClockHealth::Degraded(ClockFault::Unavailable)
        );
        assert_eq!(
            monitor.observe(Ok(ClockSample {
                wall_utc: secs(110),
                monotonic_before: secs(11),
                monotonic_after: secs(10),
            })),
            ClockHealth::Degraded(ClockFault::MonotonicRegressed)
        );
        assert_eq!(
            monitor.observe(Ok(ClockSample {
                wall_utc: secs(110),
                monotonic_before: secs(10),
                monotonic_after: secs(11),
            })),
            ClockHealth::Degraded(ClockFault::SampleTooWide)
        );
        stabilize(&mut monitor, 112, 12);
        assert_eq!(
            monitor.status_at(Err(ClockFault::Unavailable)),
            ClockHealth::Degraded(ClockFault::Unavailable)
        );
    }

    #[test]
    fn individually_small_disagreements_cannot_accumulate_during_recovery() {
        let mut monitor = ClockMonitor::default();
        monitor.observe(sample(100, 0));
        monitor.observe(sample(104, 2));
        assert_eq!(
            monitor.observe(sample(108, 4)),
            ClockHealth::Degraded(ClockFault::Discontinuity)
        );
        stabilize(&mut monitor, 110, 6);
        assert_eq!(monitor.observe(sample(116, 13)), ClockHealth::Healthy);
        assert_eq!(monitor.observe(sample(116, 14)), ClockHealth::Healthy);
        assert_eq!(
            monitor.observe(sample(116, 15)),
            ClockHealth::Degraded(ClockFault::Discontinuity)
        );
    }

    #[test]
    fn invalid_policy_and_boundary_samples() {
        assert!(ClockPolicy::new(secs(1), secs(1), secs(1), secs(1), 3).is_err());
        assert!(ClockPolicy::new(secs(1), secs(4), secs(0), secs(2), 3).is_err());
        assert!(ClockPolicy::new(secs(1), secs(4), secs(1), secs(5), 3).is_err());
        assert!(ClockPolicy::new(secs(1), secs(4), secs(1), secs(2), 2).is_err());
        let mut monitor = ClockMonitor::default();
        monitor.observe(sample(100, 0));
        assert_eq!(
            monitor.observe(sample(100, 0)),
            ClockHealth::Degraded(ClockFault::MonotonicRegressed)
        );
        let mut monitor = ClockMonitor::default();
        monitor.observe(sample(100, 0));
        assert_eq!(monitor.observe(sample(132, 30)), ClockHealth::Unknown);
    }
}
