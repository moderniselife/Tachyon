//! How fast the language model is asked, so a big job (the match assistant's backlog) goes as
//! fast as the provider allows and no faster.
//!
//! Like the background-analysis pacing: no fixed number per minute. Calls run side by side up
//! to a limit that grows by one after a run of good answers and halves when the provider pushes
//! back (HTTP 429, 529 overloaded, a `retry-after`, or `anthropic-ratelimit-*` headers that say
//! the allowance is used up). After a push-back nothing starts until the wait is over. The
//! decision is a pure state machine over an injected clock, so it is tested without waiting.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::sync::Notify;

/// Calls in flight at most, however well things go.
pub const MAX_PARALLEL: usize = 8;
const START_PARALLEL: usize = 2;
/// Good answers in a row before one more call may run side by side.
const GOOD_RUN: u32 = 8;
/// The first wait after a push-back without a `retry-after`; doubles while it keeps happening.
const FIRST_BACKOFF: Duration = Duration::from_secs(5);
const MAX_BACKOFF: Duration = Duration::from_secs(300);

#[derive(Debug)]
struct State {
    limit: usize,
    in_flight: usize,
    good: u32,
    backoff: Duration,
    /// Nothing starts before this.
    wait_until: Option<Instant>,
    pushed_back: u64,
}

pub struct Pacer {
    st: Mutex<State>,
    freed: Notify,
}

/// A call's place. Dropping it without saying how it went counts as neither good nor bad.
pub struct Slot<'a> {
    pacer: &'a Pacer,
    done: bool,
}

/// What the pacing is doing, for the admin panel.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaceState {
    pub parallel: usize,
    pub in_flight: usize,
    pub waiting_secs: u64,
    pub pushed_back: u64,
}

impl Default for Pacer {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    fn can_start(&self, now: Instant) -> Option<Duration> {
        if let Some(t) = self.wait_until {
            if t > now {
                return Some(t - now);
            }
        }
        if self.in_flight >= self.limit {
            return Some(Duration::from_millis(250));
        }
        None
    }

    fn good(&mut self) {
        self.good += 1;
        self.backoff = FIRST_BACKOFF;
        if self.good >= GOOD_RUN && self.limit < MAX_PARALLEL {
            self.limit += 1;
            self.good = 0;
        }
    }

    fn pushed_back(&mut self, now: Instant, asked: Option<Duration>) {
        self.pushed_back += 1;
        self.good = 0;
        self.limit = (self.limit / 2).max(1);
        let wait = asked
            .unwrap_or(self.backoff)
            .clamp(Duration::from_secs(1), MAX_BACKOFF);
        let until = now + wait;
        if self.wait_until.is_none_or(|t| t < until) {
            self.wait_until = Some(until);
        }
        self.backoff = (self.backoff * 2).min(MAX_BACKOFF);
    }
}

impl Pacer {
    pub fn new() -> Self {
        Self {
            st: Mutex::new(State {
                limit: START_PARALLEL,
                in_flight: 0,
                good: 0,
                backoff: FIRST_BACKOFF,
                wait_until: None,
                pushed_back: 0,
            }),
            freed: Notify::new(),
        }
    }

    /// Wait for a place to make a call.
    pub async fn acquire(&self) -> Slot<'_> {
        loop {
            let wait = {
                let mut st = self.st.lock().unwrap();
                match st.can_start(Instant::now()) {
                    None => {
                        st.in_flight += 1;
                        return Slot {
                            pacer: self,
                            done: false,
                        };
                    }
                    Some(w) => w,
                }
            };
            let _ =
                tokio::time::timeout(wait.min(Duration::from_secs(5)), self.freed.notified()).await;
        }
    }

    /// The provider asked us to slow down (or answered with a rate-limit error), possibly
    /// saying for how long. Callable from inside a call that is retrying.
    pub fn push_back(&self, asked: Option<Duration>) {
        self.st.lock().unwrap().pushed_back(Instant::now(), asked);
    }

    /// The provider's headers say the allowance is used up until `wait` from now.
    pub fn hold(&self, wait: Duration) {
        let mut st = self.st.lock().unwrap();
        let until = Instant::now() + wait.min(MAX_BACKOFF);
        if st.wait_until.is_none_or(|t| t < until) {
            st.wait_until = Some(until);
        }
    }

    pub fn state(&self) -> PaceState {
        let st = self.st.lock().unwrap();
        PaceState {
            parallel: st.limit,
            in_flight: st.in_flight,
            waiting_secs: st
                .wait_until
                .map(|t| t.saturating_duration_since(Instant::now()).as_secs())
                .unwrap_or(0),
            pushed_back: st.pushed_back,
        }
    }
}

impl Slot<'_> {
    pub fn good(mut self) {
        self.pacer.st.lock().unwrap().good();
        self.done = true;
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.pacer.st.lock().unwrap().in_flight -= 1;
        self.pacer.freed.notify_waiters();
    }
}

/// Seconds to wait, from a provider's `anthropic-ratelimit-*` headers: when a request or token
/// allowance is nearly gone, until its reset. `None` while there is room.
pub fn wait_from_headers(
    requests_remaining: Option<u64>,
    requests_reset_in: Option<Duration>,
    tokens_remaining: Option<u64>,
    tokens_reset_in: Option<Duration>,
) -> Option<Duration> {
    let mut wait: Option<Duration> = None;
    if requests_remaining == Some(0) {
        wait = requests_reset_in;
    }
    if tokens_remaining.is_some_and(|t| t < 2_000) {
        wait = match (wait, tokens_reset_in) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
    }
    wait
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> State {
        State {
            limit: START_PARALLEL,
            in_flight: 0,
            good: 0,
            backoff: FIRST_BACKOFF,
            wait_until: None,
            pushed_back: 0,
        }
    }

    #[test]
    fn speeds_up_slowly_and_backs_off_fast() {
        let t0 = Instant::now();
        let mut s = st();
        for _ in 0..GOOD_RUN * 3 {
            s.good();
        }
        assert_eq!(s.limit, START_PARALLEL + 3);
        for _ in 0..GOOD_RUN * 20 {
            s.good();
        }
        assert_eq!(s.limit, MAX_PARALLEL, "never more than the maximum");
        s.pushed_back(t0, None);
        assert_eq!(s.limit, MAX_PARALLEL / 2, "halves on a push-back");
        s.pushed_back(t0, None);
        s.pushed_back(t0, None);
        s.pushed_back(t0, None);
        assert_eq!(s.limit, 1, "but never stops entirely");
    }

    #[test]
    fn waits_for_what_the_provider_asked_and_doubles_without_it() {
        let t0 = Instant::now();
        let mut s = st();
        s.pushed_back(t0, Some(Duration::from_secs(30)));
        assert_eq!(s.can_start(t0), Some(Duration::from_secs(30)));
        assert_eq!(s.can_start(t0 + Duration::from_secs(31)), None);
        // no retry-after: 5 s, then 10 s, 20 s ...
        let mut s = st();
        s.pushed_back(t0, None);
        assert_eq!(s.can_start(t0), Some(Duration::from_secs(5)));
        s.pushed_back(t0 + Duration::from_secs(6), None);
        assert_eq!(
            s.can_start(t0 + Duration::from_secs(6)),
            Some(Duration::from_secs(10))
        );
        // a good answer resets the doubling
        s.good();
        assert_eq!(s.backoff, FIRST_BACKOFF);
        // a long ask is capped
        s.pushed_back(t0, Some(Duration::from_secs(10_000)));
        assert!(s.can_start(t0).unwrap() <= MAX_BACKOFF);
    }

    #[test]
    fn at_most_the_limit_run_at_once() {
        let t0 = Instant::now();
        let mut s = st();
        s.in_flight = START_PARALLEL;
        assert!(s.can_start(t0).is_some());
        s.in_flight -= 1;
        assert!(s.can_start(t0).is_none());
    }

    #[test]
    fn headers_say_when_the_allowance_is_gone() {
        let r = Some(Duration::from_secs(12));
        assert_eq!(wait_from_headers(Some(0), r, Some(50_000), None), r);
        assert_eq!(wait_from_headers(Some(10), r, Some(50_000), r), None);
        assert_eq!(
            wait_from_headers(Some(10), None, Some(500), Some(Duration::from_secs(40))),
            Some(Duration::from_secs(40))
        );
        assert_eq!(wait_from_headers(None, None, None, None), None);
    }

    #[tokio::test]
    async fn slots_are_handed_out_and_given_back() {
        let p = Pacer::new();
        let a = p.acquire().await;
        let b = p.acquire().await;
        assert_eq!(p.state().in_flight, 2);
        // a third waits until one is given back
        let third = tokio::time::timeout(Duration::from_millis(100), p.acquire()).await;
        assert!(third.is_err());
        a.good();
        let _c = tokio::time::timeout(Duration::from_secs(2), p.acquire())
            .await
            .expect("a place freed up");
        drop(b);
    }
}
