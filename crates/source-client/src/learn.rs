//! Learning a provider's rate limit from how it answers, so nobody has to know it.
//!
//! Every request to the source is counted. When the provider says "too many requests" (429),
//! the budget drops to 70 % of what was sent in the last minute (never below six a minute).
//! One burst of refusals (several requests answered "busy" together) counts once. After three
//! quiet minutes it creeps back up by a quarter, so it settles just under the real limit
//! without starving playback for long. A provider that publishes its limit (`X-RateLimit-Limit`/`RateLimit-Policy` headers)
//! is taken at its word, with a fifth kept spare. A limit set by hand is a ceiling: learning
//! only ever goes below it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

const FLOOR: u32 = 6;
const QUIET: Duration = Duration::from_secs(180);
/// Refusals this close together are one burst: cut once for them.
const BURST: Duration = Duration::from_secs(15);

#[derive(Debug, Default)]
pub struct Learner {
    sent: VecDeque<Instant>,
    learned: Option<u32>,
    last_busy: Option<Instant>,
    last_raise: Option<Instant>,
}

impl Learner {
    /// One request went out.
    pub fn sent(&mut self, now: Instant) {
        self.sent.push_back(now);
        while self
            .sent
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
        {
            self.sent.pop_front();
        }
    }

    fn last_minute(&self, now: Instant) -> u32 {
        self.sent
            .iter()
            .filter(|t| now.duration_since(**t) <= Duration::from_secs(60))
            .count() as u32
    }

    /// The provider said it is busy. Returns the new learned budget.
    pub fn busy(&mut self, now: Instant) -> u32 {
        if let (Some(l), Some(b)) = (self.learned, self.last_busy) {
            if now.duration_since(b) < BURST {
                return l;
            }
        }
        let seen = self.last_minute(now);
        let cut = ((seen as f64) * 0.7) as u32;
        let next = match self.learned {
            Some(l) => cut.min(((l as f64) * 0.7) as u32).max(FLOOR),
            None => cut.max(FLOOR),
        };
        self.learned = Some(next);
        self.last_busy = Some(now);
        next
    }

    /// The provider published its limit: requests per window of `window_secs`.
    pub fn published(&mut self, limit: u32, window_secs: u32) -> Option<u32> {
        if limit == 0 || window_secs == 0 {
            return None;
        }
        let per_min = ((limit as f64) * 60.0 / window_secs as f64 * 0.8).floor() as u32;
        let next = per_min.max(1);
        if self.learned == Some(next) {
            return None;
        }
        self.learned = Some(next);
        Some(next)
    }

    /// A request went fine: after a quiet spell, allow a little more. Returns a raised budget.
    pub fn quiet(&mut self, now: Instant) -> Option<u32> {
        let l = self.learned?;
        let calm = self
            .last_busy
            .is_none_or(|b| now.duration_since(b) >= QUIET);
        let due = self
            .last_raise
            .is_none_or(|r| now.duration_since(r) >= QUIET);
        if !(calm && due) {
            return None;
        }
        self.last_raise = Some(now);
        let next = l + (l / 4).max(2);
        self.learned = Some(next);
        Some(next)
    }

    /// Whether the provider pushed back within `within`.
    pub fn busy_within(&self, now: Instant, within: Duration) -> bool {
        self.last_busy
            .is_some_and(|b| now.duration_since(b) < within)
    }

    /// Requests sent in the last minute.
    pub fn requests_last_minute(&self, now: Instant) -> u32 {
        self.last_minute(now)
    }

    pub fn learned(&self) -> Option<u32> {
        self.learned
    }
}

/// A published limit from response headers: `(requests, window seconds)`.
pub fn published_limit(h: &reqwest::header::HeaderMap) -> Option<(u32, u32)> {
    let get = |n: &str| {
        h.get(n)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .map(str::to_owned)
    };
    // RateLimit-Policy: 100;w=60
    if let Some(p) = get("ratelimit-policy").or_else(|| get("x-ratelimit-policy")) {
        let mut parts = p.split(';');
        let n = parts
            .next()?
            .trim()
            .split(',')
            .next()?
            .trim()
            .parse()
            .ok()?;
        let w = parts
            .find_map(|x| x.trim().strip_prefix("w=").and_then(|v| v.parse().ok()))
            .unwrap_or(60);
        return Some((n, w));
    }
    let n: u32 = get("x-ratelimit-limit")
        .or_else(|| get("ratelimit-limit"))?
        .split(',')
        .next()?
        .trim()
        .parse()
        .ok()?;
    Some((n, 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backs_off_below_what_was_too_much_then_creeps_back() {
        let mut l = Learner::default();
        let t0 = Instant::now();
        for i in 0..100 {
            l.sent(t0 + Duration::from_millis(i * 500));
        }
        let t = t0 + Duration::from_secs(50);
        assert_eq!(l.busy(t), 70, "70 % of the 100 sent in the last minute");
        assert_eq!(
            l.busy(t + Duration::from_secs(1)),
            70,
            "the same burst counts once"
        );
        let t = t + BURST + Duration::from_secs(1);
        assert_eq!(l.busy(t), 49, "a later refusal: lower still");
        assert_eq!(
            l.quiet(t + Duration::from_secs(60)),
            None,
            "not after a minute"
        );
        assert_eq!(
            l.quiet(t + QUIET),
            Some(61),
            "a quarter more after a quiet spell"
        );
        assert_eq!(
            l.quiet(t + QUIET + Duration::from_secs(5)),
            None,
            "one step per quiet spell"
        );
    }

    #[test]
    fn never_below_the_floor() {
        let mut l = Learner::default();
        assert_eq!(l.busy(Instant::now()), FLOOR);
    }

    #[test]
    fn reads_published_limits() {
        let mut h = reqwest::header::HeaderMap::new();
        h.insert("x-ratelimit-limit", "120".parse().unwrap());
        assert_eq!(published_limit(&h), Some((120, 60)));
        let mut h = reqwest::header::HeaderMap::new();
        h.insert("ratelimit-policy", "10;w=1".parse().unwrap());
        assert_eq!(published_limit(&h), Some((10, 1)));
        let mut l = Learner::default();
        assert_eq!(l.published(10, 1), Some(480));
    }
}
