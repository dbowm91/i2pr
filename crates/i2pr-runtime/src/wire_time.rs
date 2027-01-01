use std::time::{Duration, SystemTime, UNIX_EPOCH};

// Only wire clock samples use nearest seconds; accounting and expiry keep
// their existing floor/monotonic clocks.
pub(crate) fn nearest_second(elapsed: Duration) -> u64 {
    elapsed
        .as_secs()
        .saturating_add(u64::from(elapsed.subsec_nanos() >= 500_000_000))
}

pub(crate) fn now_nearest_second() -> u64 {
    nearest_second(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default(),
    )
}

pub(crate) fn now_wire_timestamp() -> u32 {
    now_nearest_second().min(u64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_second_boundaries_and_saturation() {
        assert_eq!(nearest_second(Duration::new(42, 0)), 42);
        assert_eq!(nearest_second(Duration::new(42, 499_999_999)), 42);
        assert_eq!(nearest_second(Duration::new(42, 500_000_000)), 43);
        assert_eq!(nearest_second(Duration::new(42, 999_999_999)), 43);
        assert_eq!(nearest_second(Duration::new(0, 500_000_000)), 1);
        assert_eq!(
            nearest_second(Duration::new(u64::MAX, 999_999_999)),
            u64::MAX
        );
    }

    #[test]
    fn runtime_keeps_wire_and_expiry_clock_domains_separate() {
        let ntcp2 = include_str!("ntcp2_driver.rs");
        assert!(ntcp2.contains("HandshakeInput::Timestamp(config.clock.wire_now())"));
        assert!(ntcp2.contains("replay_decision(replay, token, config.clock.now(), retention)"));

        let ssu2 = include_str!("ssu2_runtime.rs")
            .split("#[cfg(test)]\nmod tests")
            .next()
            .expect("production runtime");
        assert_eq!(
            ssu2.matches("crate::wire_time::now_wire_timestamp()")
                .count(),
            8
        );
        let send = ssu2
            .split("pub fn send_peer_test_out_of_session(")
            .nth(1)
            .expect("production peer test send");
        let (sample, staging) = send
            .split_once("fn send_peer_test_out_of_session_with_timestamp(")
            .expect("explicit carrier timestamp seam");
        assert!(sample.contains("crate::wire_time::now_wire_timestamp()"));
        assert!(staging.contains("build_out_of_session_peer_test_to_with_timestamp("));
        assert!(staging.contains("outer_timestamp,\n            block,"));

        assert!(ssu2.contains("state.token_store.expire(now_secs)"));
        assert!(ssu2.contains("machine.on_retry(datagram.clone(), answer, now_ms, now_secs)"));
    }
}
