//! Jellyfin "ticks": 100 nanosecond units (the .NET `TimeSpan` tick).
//! All `RunTimeTicks`, `PositionTicks`, `StartPositionTicks` values use them.

pub const TICKS_PER_MS: i64 = 10_000;
pub const TICKS_PER_SECOND: i64 = 10_000_000;

/// Milliseconds to ticks, saturating on overflow.
pub fn ms_to_ticks(ms: i64) -> i64 {
    ms.saturating_mul(TICKS_PER_MS)
}

/// Ticks to whole milliseconds, truncating toward zero.
pub fn ticks_to_ms(ticks: i64) -> i64 {
    ticks / TICKS_PER_MS
}

pub fn secs_to_ticks(secs: f64) -> i64 {
    (secs * TICKS_PER_SECOND as f64).round() as i64
}

pub fn ticks_to_secs(ticks: i64) -> f64 {
    ticks as f64 / TICKS_PER_SECOND as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions() {
        assert_eq!(ms_to_ticks(1_000), 10_000_000);
        assert_eq!(ticks_to_ms(36_000_000_000), 3_600_000);
        assert_eq!(ticks_to_ms(9_999), 0);
        assert_eq!(ms_to_ticks(i64::MAX), i64::MAX);
        assert_eq!(secs_to_ticks(1.5), 15_000_000);
        assert!((ticks_to_secs(25_000_000) - 2.5).abs() < 1e-12);
    }
}
