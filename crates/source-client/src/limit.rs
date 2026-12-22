//! A source's request budget: at most `requests_per_minute` requests, shared by everything that
//! reads from it (playback, the indexer, walks), with background work held to half of it so a
//! viewer always has room. Providers ban accounts that go over their limits; staying under is
//! the point, so this waits rather than failing.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

tokio::task_local! {
    static BACKGROUND: bool;
    static IDLE: bool;
}

/// Runs `f` as background work: its requests come out of the background share of each source's
/// budget, so playback is never starved by indexing or library walks.
pub async fn background<F: Future>(f: F) -> F::Output {
    BACKGROUND.scope(true, f).await
}

/// Runs `f` as background work while nobody is watching: it may use the whole rate rather
/// than the background share, but still never the viewer reserve, so someone pressing Play
/// finds half a burst waiting for them.
pub async fn background_while_idle<F: Future>(f: F) -> F::Output {
    BACKGROUND.scope(true, IDLE.scope(true, f)).await
}

/// Whether the current task runs as background work.
pub fn is_background() -> bool {
    BACKGROUND.try_with(|b| *b).unwrap_or(false)
}

fn is_idle_work() -> bool {
    IDLE.try_with(|b| *b).unwrap_or(false)
}

/// The share of the rate that background work may use.
const BACKGROUND_SHARE: f64 = 0.5;
/// Seconds of requests that may be spent at once (the bucket size).
const BURST_SECS: f64 = 10.0;
/// The part of the shared bucket background work never spends: kept for someone pressing play,
/// so a library scan running at the same time can't make a start wait for the budget.
const VIEWER_RESERVE: f64 = 0.5;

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
        Self {
            tokens: capacity,
            capacity,
            per_sec,
            at: Instant::now(),
        }
    }

    fn refill(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + dt * self.per_sec).min(self.capacity);
        self.at = now;
    }

    /// Changes the rate in place, keeping what is left in the bucket (up to the new size).
    fn set_rate(&mut self, per_sec: f64, now: Instant) {
        self.refill(now);
        self.per_sec = per_sec;
        self.capacity = (per_sec * BURST_SECS).max(1.0);
        self.tokens = self.tokens.min(self.capacity);
    }

    /// Time until one token is there.
    fn wait(&self) -> Duration {
        self.wait_above(0.0)
    }

    /// Time until one token is there on top of `keep`.
    fn wait_above(&self, keep: f64) -> Duration {
        let need = 1.0 + keep;
        if self.tokens >= need {
            Duration::ZERO
        } else {
            Duration::from_secs_f64((need - self.tokens) / self.per_sec)
        }
    }
}

#[derive(Debug)]
pub struct Limiter {
    /// No limit set: every request goes straight through.
    unlimited: AtomicBool,
    /// Every request.
    all: Mutex<Bucket>,
    /// Background requests also need a token from here.
    background: Mutex<Bucket>,
}

impl Limiter {
    pub fn new(requests_per_minute: u32) -> Self {
        let per_sec = f64::from(requests_per_minute.max(1)) / 60.0;
        Self {
            unlimited: AtomicBool::new(false),
            all: Mutex::new(Bucket::new(per_sec)),
            background: Mutex::new(Bucket::new(per_sec * BACKGROUND_SHARE)),
        }
    }

    /// A limiter that lets everything through until `set_rate` gives it a rate.
    pub fn unlimited() -> Self {
        let l = Self::new(60);
        l.unlimited.store(true, Ordering::Relaxed);
        l
    }

    /// A limiter for an optional rate (`None` = no limit).
    pub fn with_rate(requests_per_minute: Option<u32>) -> Self {
        requests_per_minute.map_or_else(Self::unlimited, Self::new)
    }

    /// Changes the rate while running (`None` = no limit). Requests already waiting pick it up
    /// on their next check, within five seconds.
    pub fn set_rate(&self, requests_per_minute: Option<u32>) {
        let Some(rpm) = requests_per_minute else {
            self.unlimited.store(true, Ordering::Relaxed);
            return;
        };
        let per_sec = f64::from(rpm.max(1)) / 60.0;
        let now = Instant::now();
        self.all.lock().unwrap().set_rate(per_sec, now);
        self.background
            .lock()
            .unwrap()
            .set_rate(per_sec * BACKGROUND_SHARE, now);
        self.unlimited.store(false, Ordering::Relaxed);
    }

    /// The rate in force, requests per minute (`None` = no limit).
    pub fn requests_per_minute(&self) -> Option<u32> {
        if self.unlimited.load(Ordering::Relaxed) {
            return None;
        }
        Some((self.all.lock().unwrap().per_sec * 60.0).round() as u32)
    }

    /// Waits for room for one request.
    pub async fn acquire(&self) {
        let bg = is_background();
        let idle = bg && is_idle_work();
        loop {
            if self.unlimited.load(Ordering::Relaxed) {
                return;
            }
            let wait = if idle {
                self.try_take_idle(Instant::now())
            } else {
                self.try_take(bg, Instant::now())
            };
            if wait.is_zero() {
                return;
            }
            tokio::time::sleep(wait.min(Duration::from_secs(5))).await;
        }
    }

    /// Background work while nobody watches: the whole rate, less the viewer reserve.
    fn try_take_idle(&self, now: Instant) -> Duration {
        if self.unlimited.load(Ordering::Relaxed) {
            return Duration::ZERO;
        }
        let mut all = self.all.lock().unwrap();
        all.refill(now);
        let keep = (all.capacity * VIEWER_RESERVE).floor();
        let w = all.wait_above(keep);
        if w.is_zero() {
            all.tokens -= 1.0;
        }
        w
    }

    /// Takes a token (both buckets for background work) and returns zero, or how long to wait.
    fn try_take(&self, bg: bool, now: Instant) -> Duration {
        if self.unlimited.load(Ordering::Relaxed) {
            return Duration::ZERO;
        }
        let mut all = self.all.lock().unwrap();
        all.refill(now);
        if bg {
            let mut b = self.background.lock().unwrap();
            b.refill(now);
            let keep = (all.capacity * VIEWER_RESERVE).floor();
            let w = all.wait_above(keep).max(b.wait());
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

    #[test]
    fn a_scan_running_flat_out_leaves_viewers_their_burst() {
        // A scan has been taking everything it can for a minute.
        let l = Limiter::new(60);
        let t0 = Instant::now();
        for s in 0..60 {
            let t = t0 + Duration::from_secs(s);
            while l.try_take(true, t).is_zero() {}
        }
        // Someone presses play: half the burst is still there for them.
        let t = t0 + Duration::from_secs(60);
        assert!((0..20).filter(|_| l.try_take(false, t).is_zero()).count() >= 5);
    }

    #[test]
    fn idle_background_work_gets_the_whole_rate_but_not_the_reserve() {
        let l = Limiter::new(60);
        let t0 = Instant::now();
        // A minute flat out: about 60 requests, against 30 for ordinary background work.
        let mut n = 0;
        for ms in (0..60_000).step_by(100) {
            let t = t0 + Duration::from_millis(ms);
            while l.try_take_idle(t).is_zero() {
                n += 1;
            }
        }
        assert!((55..=66).contains(&n), "{n} requests in a minute");
        // Someone presses play: the reserve is still there.
        let t = t0 + Duration::from_secs(60);
        assert!((0..20).filter(|_| l.try_take(false, t).is_zero()).count() >= 5);
    }

    #[test]
    fn the_rate_can_change_while_running() {
        let l = Limiter::new(60);
        let t0 = Instant::now();
        assert_eq!(
            (0..30).filter(|_| l.try_take(false, t0).is_zero()).count(),
            10
        );
        // Slower: the bucket shrinks, and a second now buys half a request.
        l.set_rate(Some(30));
        assert!(!l.try_take(false, Instant::now()).is_zero());
        // No limit: everything passes. Back to a limit: it applies again.
        l.set_rate(None);
        assert!((0..100).all(|_| l.try_take(true, t0).is_zero()));
        l.set_rate(Some(6));
        assert!(
            (0..10)
                .filter(|_| l.try_take(false, Instant::now()).is_zero())
                .count()
                <= 2,
            "capacity is one request at 6 a minute"
        );
        assert!(Limiter::with_rate(None).try_take(false, t0).is_zero());
    }

    #[tokio::test]
    async fn the_task_says_whether_it_is_background() {
        assert!(!is_background());
        assert!(background(async { is_background() }).await);
    }
}
