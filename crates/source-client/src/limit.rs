//! A source's request budget: at most `requests_per_minute` requests, shared by everything that
//! reads from it (playback, the indexer, walks), with background work held to half of it so a
//! viewer always has room. Providers ban accounts that go over their limits; staying under is
//! the point, so this waits rather than failing.

use std::future::Future;
use std::sync::Mutex;
use std::time::{Duration, Instant};

tokio::task_local! {
    static BACKGROUND: bool;
}

/// Runs `f` as background work: its requests come out of the background share of each source's
/// budget, so playback is never starved by indexing or library walks.
pub async fn background<F: Future>(f: F) -> F::Output {
    BACKGROUND.scope(true, f).await
}

/// Whether the current task runs as background work.
pub fn is_background() -> bool {
    BACKGROUND.try_with(|b| *b).unwrap_or(false)
}

/// The share of the rate that background work may use.
const BACKGROUND_SHARE: f64 = 0.5;
/// Seconds of requests that may be spent at once (the bucket size).
const BURST_SECS: f64 = 10.0;

#[derive(Debug)]
struct Bucket {
    tokens: f64,
    capacity: f64,
    per_sec: f64,
    at: Instant,
}

impl Bucket {
    fn new(per_sec: f64) -> Self {
        let capacity = (per_sec * BURST_SECS).max(1.0);
        Self { tokens: capacity, capacity, per_sec, at: Instant::now() }
    }

    fn refill(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + dt * self.per_sec).min(self.capacity);
        self.at = now;
    }

    /// Time until one token is there.
    fn wait(&self) -> Duration {
        if self.tokens >= 1.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64((1.0 - self.tokens) / self.per_sec)
        }
    }
}

#[derive(Debug)]
pub struct Limiter {
    /// Every request.
    all: Mutex<Bucket>,
    /// Background requests also need a token from here.
    background: Mutex<Bucket>,
}

impl Limiter {
    pub fn new(requests_per_minute: u32) -> Self {
        let per_sec = f64::from(requests_per_minute.max(1)) / 60.0;
        Self { all: Mutex::new(Bucket::new(per_sec)), background: Mutex::new(Bucket::new(per_sec * BACKGROUND_SHARE)) }
    }

    /// Waits for room for one request.
    pub async fn acquire(&self) {
        let bg = is_background();
        loop {
            let wait = self.try_take(bg, Instant::now());
            if wait.is_zero() {
                return;
            }
            tokio::time::sleep(wait.min(Duration::from_secs(5))).await;
        }
    }

    /// Takes a token (both buckets for background work) and returns zero, or how long to wait.
    fn try_take(&self, bg: bool, now: Instant) -> Duration {
        let mut all = self.all.lock().unwrap();
        all.refill(now);
        if bg {
            let mut b = self.background.lock().unwrap();
            b.refill(now);
            let w = all.wait().max(b.wait());
            if w.is_zero() {
                all.tokens -= 1.0;
                b.tokens -= 1.0;
            }
            w
        } else {
            let w = all.wait();
            if w.is_zero() {
                all.tokens -= 1.0;
            }
            w
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_gets_half_and_never_the_last_of_the_budget() {
        // 60 a minute: one a second, ten in a burst; background five in a burst, half a second.
        let l = Limiter::new(60);
        let t0 = Instant::now();
        let bg: usize = (0..20).filter(|_| l.try_take(true, t0).is_zero()).count();
        assert_eq!(bg, 5, "background stops at its own share");
        let fg: usize = (0..20).filter(|_| l.try_take(false, t0).is_zero()).count();
        assert_eq!(fg, 5, "playback still has the rest of the burst");
        // After two seconds, two more requests' worth has come back.
        let t2 = t0 + Duration::from_secs(2);
        assert!(l.try_take(false, t2).is_zero());
        assert!(l.try_take(false, t2).is_zero());
        assert!(!l.try_take(false, t2).is_zero());
    }

    #[tokio::test]
    async fn the_task_says_whether_it_is_background() {
        assert!(!is_background());
        assert!(background(async { is_background() }).await);
    }
}
