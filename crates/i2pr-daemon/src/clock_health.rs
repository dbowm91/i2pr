//! Clock-health observations owned by the existing SSU2 group maintenance tick.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use i2pr_core::clock_health::{ClockFault, ClockHealth, ClockMonitor, ClockSample, SystemClock};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);

trait ClockSource: Send + Sync {
    fn monotonic_now(&self) -> Result<Duration, ClockFault>;
    fn sample(&self) -> Result<ClockSample, ClockFault>;
}

impl ClockSource for SystemClock {
    fn monotonic_now(&self) -> Result<Duration, ClockFault> {
        SystemClock::monotonic_now(self)
    }

    fn sample(&self) -> Result<ClockSample, ClockFault> {
        SystemClock::sample(self)
    }
}

struct ClockState {
    source: Box<dyn ClockSource>,
    monitor: Mutex<ClockMonitor>,
}

impl ClockState {
    fn observe(&self, sample: Result<ClockSample, ClockFault>) {
        if let Ok(mut monitor) = self.monitor.lock() {
            monitor.observe(sample);
        }
    }
}

#[derive(Clone)]
pub(crate) struct ClockHealthReader {
    state: Arc<ClockState>,
}

impl ClockHealthReader {
    pub(crate) fn status(&self) -> ClockHealth {
        let Ok(mut monitor) = self.state.monitor.lock() else {
            return ClockHealth::Degraded(ClockFault::Unavailable);
        };
        monitor.status_at(self.state.source.monotonic_now())
    }
}

pub(crate) struct ClockHealthOwner {
    state: Arc<ClockState>,
    last_attempt: Option<Duration>,
}

impl ClockHealthOwner {
    pub(crate) fn new() -> Self {
        Self::with_source(SystemClock::default())
    }

    fn with_source(source: impl ClockSource + 'static) -> Self {
        Self {
            state: Arc::new(ClockState {
                source: Box::new(source),
                monitor: Mutex::new(ClockMonitor::default()),
            }),
            last_attempt: None,
        }
    }

    pub(crate) fn reader(&self) -> ClockHealthReader {
        ClockHealthReader {
            state: Arc::clone(&self.state),
        }
    }

    pub(crate) fn on_group_tick(&mut self) {
        let now = match self.state.source.monotonic_now() {
            Ok(now) => now,
            Err(fault) => {
                self.last_attempt = None;
                self.state.observe(Err(fault));
                return;
            }
        };
        if let Some(last) = self.last_attempt {
            let Some(elapsed) = now.checked_sub(last) else {
                self.last_attempt = None;
                self.state.observe(Err(ClockFault::MonotonicRegressed));
                return;
            };
            if elapsed < SAMPLE_INTERVAL {
                return;
            }
        }
        self.last_attempt = Some(now);
        self.state.observe(self.state.source.sample());
    }
}

impl Drop for ClockHealthOwner {
    fn drop(&mut self) {
        self.state.observe(Err(ClockFault::Unavailable));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct FakeClock {
        state: Arc<Mutex<FakeState>>,
    }

    struct FakeState {
        now: Result<Duration, ClockFault>,
        sample: Result<ClockSample, ClockFault>,
        reads: usize,
    }

    impl FakeClock {
        fn new() -> Self {
            Self {
                state: Arc::new(Mutex::new(FakeState {
                    now: Ok(Duration::ZERO),
                    sample: Ok(sample(100, 0)),
                    reads: 0,
                })),
            }
        }

        fn set(&self, wall: u64, mono: u64) {
            let mut state = self.state.lock().unwrap();
            state.now = Ok(Duration::from_secs(mono));
            state.sample = Ok(sample(wall, mono));
        }

        fn reads(&self) -> usize {
            self.state.lock().unwrap().reads
        }
    }

    impl ClockSource for FakeClock {
        fn monotonic_now(&self) -> Result<Duration, ClockFault> {
            self.state.lock().unwrap().now
        }

        fn sample(&self) -> Result<ClockSample, ClockFault> {
            let mut state = self.state.lock().unwrap();
            state.reads += 1;
            state.sample
        }
    }

    fn sample(wall: u64, mono: u64) -> ClockSample {
        ClockSample {
            wall_utc: Duration::from_secs(wall),
            monotonic_before: Duration::from_secs(mono),
            monotonic_after: Duration::from_secs(mono),
        }
    }

    fn stabilize(owner: &mut ClockHealthOwner, clock: &FakeClock, wall: u64, mono: u64) {
        for offset in [0, 2, 4, 6] {
            clock.set(wall + offset, mono + offset);
            owner.on_group_tick();
        }
        assert_eq!(owner.reader().status(), ClockHealth::Healthy);
    }

    #[test]
    fn group_tick_samples_at_most_once_per_interval_and_requires_recovery() {
        let clock = FakeClock::new();
        let mut owner = ClockHealthOwner::with_source(clock.clone());
        let reader = owner.reader();
        assert_eq!(reader.status(), ClockHealth::Unknown);
        owner.on_group_tick();
        for _ in 0..20 {
            owner.on_group_tick();
        }
        clock.set(101, 1);
        owner.on_group_tick();
        assert_eq!(clock.reads(), 1);
        for offset in [2, 4] {
            clock.set(100 + offset, offset);
            owner.on_group_tick();
            assert_eq!(reader.status(), ClockHealth::Unknown);
        }
        clock.set(106, 6);
        owner.on_group_tick();
        assert_eq!(clock.reads(), 4);
        assert_eq!(reader.status(), ClockHealth::Healthy);
        clock.set(200, 8);
        owner.on_group_tick();
        assert_eq!(
            reader.status(),
            ClockHealth::Degraded(ClockFault::Discontinuity)
        );
        stabilize(&mut owner, &clock, 202, 10);
    }

    #[test]
    fn stale_read_gap_and_owner_drop_invalidate_existing_evidence() {
        let clock = FakeClock::new();
        let mut owner = ClockHealthOwner::with_source(clock.clone());
        let reader = owner.reader();
        stabilize(&mut owner, &clock, 100, 0);
        clock.set(137, 37);
        assert_eq!(reader.status(), ClockHealth::Degraded(ClockFault::Stale));
        assert_eq!(clock.reads(), 4);
        owner.on_group_tick();
        assert_eq!(reader.status(), ClockHealth::Degraded(ClockFault::Stale));
        stabilize(&mut owner, &clock, 139, 39);
        clock.set(185, 85);
        owner.on_group_tick();
        assert_eq!(
            reader.status(),
            ClockHealth::Degraded(ClockFault::ObservationGap)
        );
        stabilize(&mut owner, &clock, 187, 87);
        drop(owner);
        assert_eq!(
            reader.status(),
            ClockHealth::Degraded(ClockFault::Unavailable)
        );
    }

    #[test]
    fn invalid_monotonic_and_failed_wall_read_are_not_healthy() {
        let clock = FakeClock::new();
        let mut owner = ClockHealthOwner::with_source(clock.clone());
        let reader = owner.reader();
        stabilize(&mut owner, &clock, 100, 0);
        clock.set(106, 5);
        owner.on_group_tick();
        assert_eq!(
            reader.status(),
            ClockHealth::Degraded(ClockFault::MonotonicRegressed)
        );
        stabilize(&mut owner, &clock, 110, 10);
        {
            let mut state = clock.state.lock().unwrap();
            state.now = Ok(Duration::from_secs(18));
            state.sample = Err(ClockFault::BeforeEpoch);
        }
        owner.on_group_tick();
        assert_eq!(
            reader.status(),
            ClockHealth::Degraded(ClockFault::BeforeEpoch)
        );
        stabilize(&mut owner, &clock, 120, 20);
        clock.state.lock().unwrap().now = Err(ClockFault::Unavailable);
        owner.on_group_tick();
        assert_eq!(
            reader.status(),
            ClockHealth::Degraded(ClockFault::Unavailable)
        );
    }

    #[tokio::test]
    async fn actual_loopback_ssu2_group_tick_observes_and_invalidates_clock_health() {
        let directory = tempfile::tempdir().unwrap();
        let data_dir = directory.path().join("router");
        i2pr_storage::IdentityStore::prepare_directory(&data_dir).unwrap();
        let bundle = i2pr_crypto::RouterIdentityBundle::generate(&mut i2pr_crypto::OsRng).unwrap();
        i2pr_storage::IdentityStore::in_data_dir(&data_dir)
            .save_new(&bundle)
            .unwrap();
        let config = crate::config::Config::parse(&format!(
            "schema_version = 1\n[router]\ndata_dir = {:?}\n[reseed]\nenabled = false\n[netdb]\nenabled = false\n[floodfill]\nenabled = false\n[ssu2]\nenabled = true\nbind_ipv4 = \"127.0.0.1\"\nport = 0\npublic_bind = false\npublic_dial = false\nadvertise = false\npublish_bound_address = false\n",
            data_dir.to_string_lossy()
        )).unwrap();
        assert!(!config.ssu2.public_bind && !config.ssu2.public_dial && !config.reseed.enabled);
        let (graph, inspection) = crate::build_daemon_graph_with_inspection(&config).unwrap();
        assert_eq!(inspection.local_clock_health(), ClockHealth::Unknown);
        let supervisor = i2pr_runtime::Supervisor::new(graph, Duration::from_secs(30)).unwrap();
        let handle = supervisor.handle();
        let runner = tokio::spawn(async move { supervisor.run().await });
        let observation = tokio::time::timeout(Duration::from_secs(25), async {
            loop {
                if inspection.local_clock_health() == ClockHealth::Healthy {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await;
        handle.shutdown(i2pr_runtime::ShutdownReason::Test);
        let outcome = tokio::time::timeout(Duration::from_secs(20), runner).await;
        assert!(matches!(outcome, Ok(Ok(Ok(_)))), "shutdown: {outcome:?}");
        assert!(
            observation.is_ok(),
            "the actual SSU2 owner must produce a stable local sample"
        );
        assert_eq!(
            inspection.local_clock_health(),
            ClockHealth::Degraded(ClockFault::Unavailable)
        );
    }
}
