//! SSU2 central pump timer intervals (`MissedTickBehavior::Skip` on each).

use std::time::Duration;
use tokio::time::{Interval, MissedTickBehavior};

/// Bounded normal-path floodfill evaluation period.
pub(crate) const NORMAL_FLOODFILL_EVALUATION_PERIOD: Duration = Duration::from_secs(30);

const GROUP_TICK_MS: u64 = 250;
const RELAY_TICK_MS: u64 = 100;
const RECEIPT_EXPORT_TICK_MS: u64 = 500;

fn skip_interval(period: Duration) -> Interval {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    interval
}

/// Intervals started when the SSU2 pump arms (before auxiliary task spawn).
pub(crate) struct Ssu2PumpTimers {
    /// Normal floodfill eligibility evaluation.
    pub evaluation: Interval,
    /// Destination-group product tick.
    pub group_tick: Interval,
    /// Relay handoff drain tick.
    pub relay_tick: Interval,
}

impl Ssu2PumpTimers {
    pub(crate) fn new() -> Self {
        Self {
            evaluation: skip_interval(NORMAL_FLOODFILL_EVALUATION_PERIOD),
            group_tick: skip_interval(Duration::from_millis(GROUP_TICK_MS)),
            relay_tick: skip_interval(Duration::from_millis(RELAY_TICK_MS)),
        }
    }

    /// Created immediately before the main loop so export cadence is not skewed by setup.
    pub(crate) fn receipt_export_tick() -> Interval {
        skip_interval(Duration::from_millis(RECEIPT_EXPORT_TICK_MS))
    }
}
