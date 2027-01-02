//! Health of one source: time to first byte, errors, a circuit breaker and provider back-off.
//!
//! - Every request's time to first byte goes into a window of the last 200, for p50/p95.
//! - A busy answer (429, or 503 with `Retry-After`) makes every request to that source wait
//!   until the provider's back-off ends, instead of hammering it from several streams.
//! - After `TRIP` failures in a row (network errors and 5xx; a 404 is the file, not the
//!   source) the circuit opens: requests fail at once for `OPEN_FOR`, then one is let through
//!   to test it. Callers use the fast failure to pick another copy.
//! - Bytes read today are counted, for provider daily caps.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

const WINDOW: usize = 200;
const TRIP: u32 = 5;
const OPEN_FOR: Duration = Duration::from_secs(30);
/// A test request that has said nothing for this long (cancelled, dropped, still hanging) no
/// longer holds the circuit shut: the next request tests the source instead.
const PROBE_FOR: Duration = Duration::from_secs(60);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Healthy,
    Degraded,
    Down,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Down => "down",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub state: State,
    pub p50_ms: Option<u32>,
    pub p95_ms: Option<u32>,
    /// Failed share of the last `WINDOW` outcomes.
    pub error_rate: f64,
    pub requests: u64,
    pub failures: u64,
    pub consecutive_failures: u32,
    pub circuit_open: bool,
    pub backing_off_ms: u64,
    pub bytes_today: u64,
}

#[derive(Debug)]
struct Inner {
    ttfb: VecDeque<u32>,
    outcomes: VecDeque<bool>,
    requests: u64,
    failures: u64,
    consecutive: u32,
    open_until: Option<Instant>,
    /// A half-open test request is out, since then.
    probing: Option<Instant>,
    backoff_until: Option<Instant>,
    bytes_today: u64,
    day: u64,
}

#[derive(Debug)]
pub struct Health {
    inner: Mutex<Inner>,
    /// p95 above this (ms) counts as degraded.
    slow_ms: std::sync::atomic::AtomicU32,
}

fn today() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0)
}

/// What a caller may do right now.
#[derive(Debug, PartialEq, Eq)]
pub enum Gate {
    Go,
    /// The provider asked us to wait this long.
    Wait(Duration),
    /// The circuit is open: fail fast.
    Open,
}

impl Health {
    pub fn new(slow_ms: u32) -> Self {
        Self {
            inner: Mutex::new(Inner {
                ttfb: VecDeque::with_capacity(WINDOW),
                outcomes: VecDeque::with_capacity(WINDOW),
                requests: 0,
                failures: 0,
                consecutive: 0,
                open_until: None,
                probing: None,
                backoff_until: None,
                bytes_today: 0,
                day: today(),
            }),
            slow_ms: std::sync::atomic::AtomicU32::new(slow_ms),
        }
    }

    /// Changes the slow threshold (ms) while running.
    pub fn set_slow_ms(&self, slow_ms: u32) {
        self.slow_ms
            .store(slow_ms, std::sync::atomic::Ordering::Relaxed);
    }

    /// What `gate` would say, without claiming the half-open test request.
    pub fn peek(&self) -> Gate {
        let g = self.inner.lock().unwrap();
        let now = Instant::now();
        if g.open_until.is_some_and(|u| now < u) {
            return Gate::Open;
        }
        match g.backoff_until {
            Some(until) if now < until => Gate::Wait(until - now),
            _ => Gate::Go,
        }
    }

    pub fn gate(&self) -> Gate {
        self.gate_at(Instant::now())
    }

    fn gate_at(&self, now: Instant) -> Gate {
        let mut g = self.inner.lock().unwrap();
        if let Some(until) = g.open_until {
            if now < until {
                return Gate::Open;
            }
            // half open: one request tests the source. A test that never reported back (its
            // reader gave up) must not keep the source shut for ever.
            if g.probing
                .is_some_and(|since| now.duration_since(since) < PROBE_FOR)
            {
                return Gate::Open;
            }
            g.probing = Some(now);
        }
        match g.backoff_until {
            Some(until) if now < until => Gate::Wait(until - now),
            _ => Gate::Go,
        }
    }

    fn push(g: &mut Inner, ok: bool) {
        if g.outcomes.len() == WINDOW {
            g.outcomes.pop_front();
        }
        g.outcomes.push_back(ok);
        g.requests += 1;
    }

    pub fn success(&self, ttfb: Duration) {
        let mut g = self.inner.lock().unwrap();
        if g.ttfb.len() == WINDOW {
            g.ttfb.pop_front();
        }
        g.ttfb
            .push_back(ttfb.as_millis().min(u32::MAX as u128) as u32);
        Self::push(&mut g, true);
        g.consecutive = 0;
        g.open_until = None;
        g.probing = None;
    }

    /// A network error or 5xx. True when this one opened the circuit.
    pub fn failure(&self) -> bool {
        self.failure_at(Instant::now())
    }

    fn failure_at(&self, now: Instant) -> bool {
        let mut g = self.inner.lock().unwrap();
        Self::push(&mut g, false);
        g.failures += 1;
        g.consecutive += 1;
        if g.probing.is_some() || g.consecutive >= TRIP {
            let opened = g.open_until.is_none_or(|u| u <= now);
            g.open_until = Some(now + OPEN_FOR);
            g.probing = None;
            return opened;
        }
        false
    }

    /// 429 (or 503 with Retry-After): back off the whole source.
    pub fn throttled(&self, retry_after: Option<Duration>) {
        let mut g = self.inner.lock().unwrap();
        Self::push(&mut g, false);
        let wait = retry_after
            .unwrap_or(Duration::from_secs(2))
            .min(MAX_BACKOFF);
        let until = Instant::now() + wait;
        if g.backoff_until.is_none_or(|u| u < until) {
            g.backoff_until = Some(until);
        }
        g.probing = None;
    }

    /// A request that ended without saying anything about the source (404, cancelled).
    pub fn neutral(&self) {
        self.inner.lock().unwrap().probing = None;
    }

    pub fn add_bytes(&self, n: u64) {
        let mut g = self.inner.lock().unwrap();
        let d = today();
        if g.day != d {
            g.day = d;
            g.bytes_today = 0;
        }
        g.bytes_today += n;
    }

    pub fn snapshot(&self) -> Snapshot {
        let g = self.inner.lock().unwrap();
        let mut sorted: Vec<u32> = g.ttfb.iter().copied().collect();
        sorted.sort_unstable();
        let pct = |p: f64| {
            (!sorted.is_empty()).then(|| sorted[((sorted.len() - 1) as f64 * p).round() as usize])
        };
        let errors = g.outcomes.iter().filter(|ok| !**ok).count();
        let error_rate = if g.outcomes.is_empty() {
            0.0
        } else {
            errors as f64 / g.outcomes.len() as f64
        };
        let now = Instant::now();
        let circuit_open = g.open_until.is_some_and(|u| now < u);
        let p95 = pct(0.95);
        let state = if circuit_open {
            State::Down
        } else if error_rate > 0.2
            || p95.is_some_and(|p| p > self.slow_ms.load(std::sync::atomic::Ordering::Relaxed))
            || g.backoff_until.is_some_and(|u| now < u)
        {
            State::Degraded
        } else {
            State::Healthy
        };
        Snapshot {
            state,
            p50_ms: pct(0.5),
            p95_ms: p95,
            error_rate,
            requests: g.requests,
            failures: g.failures,
            consecutive_failures: g.consecutive,
            circuit_open,
            backing_off_ms: g
                .backoff_until
                .map(|u| u.saturating_duration_since(now).as_millis() as u64)
                .unwrap_or(0),
            bytes_today: g.bytes_today,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_and_state() {
        let h = Health::new(5000);
        for ms in 1..=100 {
            h.success(Duration::from_millis(ms * 10));
        }
        let s = h.snapshot();
        assert_eq!((s.p50_ms, s.p95_ms), (Some(510), Some(950)));
        assert_eq!(s.state, State::Healthy);
        let slow = Health::new(500);
        slow.success(Duration::from_millis(900));
        assert_eq!(slow.snapshot().state, State::Degraded, "slow p95");
    }

    #[test]
    fn circuit_opens_after_failures_and_half_opens() {
        let h = Health::new(5000);
        let t0 = Instant::now();
        for _ in 0..TRIP - 1 {
            h.failure_at(t0);
        }
        assert_eq!(h.gate_at(t0), Gate::Go, "not yet");
        h.failure_at(t0);
        assert_eq!(h.gate_at(t0), Gate::Open);
        assert_eq!(h.snapshot().state, State::Down);
        let later = t0 + OPEN_FOR + Duration::from_millis(1);
        assert_eq!(h.gate_at(later), Gate::Go, "one test request");
        assert_eq!(h.gate_at(later), Gate::Open, "only one at a time");
        h.failure_at(later);
        assert_eq!(
            h.gate_at(later + Duration::from_secs(1)),
            Gate::Open,
            "test failed: open again"
        );
        let much_later = later + OPEN_FOR * 2;
        assert_eq!(h.gate_at(much_later), Gate::Go);
        h.success(Duration::from_millis(100));
        assert_eq!(h.gate_at(much_later), Gate::Go);
        assert_eq!(h.gate_at(much_later), Gate::Go, "closed again");
    }

    #[test]
    fn a_test_request_that_never_reports_back_does_not_keep_the_source_shut() {
        let h = Health::new(5000);
        let t0 = Instant::now();
        for _ in 0..TRIP {
            h.failure_at(t0);
        }
        let later = t0 + OPEN_FOR + Duration::from_millis(1);
        assert_eq!(h.gate_at(later), Gate::Go, "the test request");
        // its reader gave up: no success, failure or neutral ever comes
        assert_eq!(h.gate_at(later + Duration::from_secs(5)), Gate::Open);
        assert_eq!(
            h.gate_at(later + PROBE_FOR + Duration::from_millis(1)),
            Gate::Go,
            "another request tests the source"
        );
    }

    #[test]
    fn throttle_backs_off_the_source() {
        let h = Health::new(5000);
        h.throttled(Some(Duration::from_secs(5)));
        assert!(matches!(h.gate(), Gate::Wait(d) if d > Duration::from_secs(4)));
        assert_eq!(h.snapshot().state, State::Degraded);
        h.throttled(Some(Duration::from_secs(600)));
        assert!(
            matches!(h.gate(), Gate::Wait(d) if d <= MAX_BACKOFF),
            "capped"
        );
    }

    #[test]
    fn counts_bytes() {
        let h = Health::new(5000);
        h.add_bytes(10);
        h.add_bytes(5);
        assert_eq!(h.snapshot().bytes_today, 15);
    }
}
