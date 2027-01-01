//! Whether a source can carry a file, judged from what the server measured of that source.
//!
//! The server learns how fast one connection to a source delivers (see `fairshare` in the
//! server crate) and how many connections one stream may use. A file needs its bitrate read in
//! real time whatever is done with it afterwards: a remux, a copy and a transcode all read every
//! byte of the file at playing speed (the container interleaves picture and sound), so lowering
//! the quality of a playing file never lowers what the source must deliver. Only a different
//! file, a smaller copy, does.
//!
//! Every limit is derived from the source's own measurements (see [`Tuning`]); the named
//! `FALLBACK_*` values are used only while a source has none. Everything here is pure (the clock is passed in) so the rules are tested without a server.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// What the server measured of one source (all of it learned from real transfers and requests).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceStats {
    /// Speed one connection delivers, kbit/s.
    pub conn_kbps: u64,
    /// Connections one stream may read the source over (the setting, at most what the source allows).
    pub lanes: usize,
    /// Time to first byte of a request, median and 95th percentile (ms), if measured.
    pub p50_ms: Option<u32>,
    pub p95_ms: Option<u32>,
    /// The median time its recent plays took to produce a first segment (ms), if known.
    pub typical_first_ms: Option<u64>,
}

impl SourceStats {
    /// What one stream can read from the source, kbit/s.
    pub fn capacity_kbps(&self) -> u64 {
        self.conn_kbps.saturating_mul(self.lanes.max(1) as u64)
    }

    /// How uneven the source's answers are: the slowest ordinary request over the usual one.
    fn variability(&self) -> Option<f64> {
        match (self.p50_ms, self.p95_ms) {
            (Some(a), Some(b)) if a > 0 && b >= a => Some(b as f64 / a as f64),
            _ => None,
        }
    }
}

// Fallbacks: used only for a source that has no measurement yet. They are the values the rules
// used before they were derived from the source, so such a source behaves as it did.
/// Fallback for how many times a file's bitrate the source must deliver.
pub const FALLBACK_HEADROOM: f64 = 1.3;
/// Fallback for how long a choice is kept.
pub const FALLBACK_REMEMBER: Duration = Duration::from_secs(10 * 60);
/// Fallback margin a source must clear (or fall below) before its verdict changes.
pub const FALLBACK_BAND: f64 = 1.25;
/// Fallback for how long a missing first segment is waited for before it counts as slow.
pub const FALLBACK_SLOW_START: Duration = Duration::from_secs(8);

/// The limits for one source, derived from what was measured of it.
///
/// - `headroom`: the source's own unevenness (p95 over p50 of its request times): a steady source
///   needs little spare speed, an erratic one more. 1.15 to 1.6.
/// - `band`: the same unevenness, as the margin a verdict must clear to change. 1.1 to 1.5.
/// - `remember`: how long a choice is kept; an erratic source is kept longer (it would otherwise
///   flip with every swing), a steady one is looked at again sooner. 5 to 30 minutes.
/// - `slow_start_after`: twice what its plays usually take to the first segment; else six of its
///   slowest ordinary requests. 4 to 30 seconds.
///
/// Without any measurement, the fallbacks above.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tuning {
    pub headroom: f64,
    pub band: f64,
    pub remember: Duration,
    pub slow_start_after: Duration,
}

impl Tuning {
    pub fn of(stats: Option<&SourceStats>) -> Tuning {
        let var = stats.and_then(|s| s.variability());
        let slow_start_after = stats
            .and_then(|s| {
                s.typical_first_ms
                    .filter(|m| *m > 0)
                    .map(|m| m as f64 * 2.0 / 1000.0)
                    .or_else(|| s.p95_ms.filter(|p| *p > 0).map(|p| p as f64 * 6.0 / 1000.0))
            })
            .map_or(FALLBACK_SLOW_START, |secs| {
                Duration::from_secs_f64(secs.clamp(4.0, 30.0))
            });
        match var {
            Some(v) => Tuning {
                headroom: v.clamp(1.15, 1.6),
                band: v.clamp(1.1, 1.5),
                remember: FALLBACK_REMEMBER.mul_f64((v / FALLBACK_HEADROOM).clamp(0.5, 3.0)),
                slow_start_after,
            },
            None => Tuning {
                headroom: FALLBACK_HEADROOM,
                band: FALLBACK_BAND,
                remember: FALLBACK_REMEMBER,
                slow_start_after,
            },
        }
    }
}

/// Whether the source can deliver a file of `need_kbps` to one stream. An unmeasured source or an
/// unknown bitrate counts as carrying: nothing is known against it.
pub fn carries(need_kbps: Option<i64>, stats: Option<&SourceStats>) -> bool {
    match (need_kbps, stats) {
        (Some(n), Some(s)) if n > 0 => {
            s.capacity_kbps() as f64 >= n as f64 * Tuning::of(Some(s)).headroom
        }
        _ => true,
    }
}

/// A slow start: the first segment is still missing after the source's own start-up time and the
/// source is measured not to carry the file.
pub fn slow_start(waited: Duration, need_kbps: Option<i64>, stats: Option<&SourceStats>) -> bool {
    waited >= Tuning::of(stats).slow_start_after && !carries(need_kbps, stats)
}

/// The kbit/s a file of `size` bytes and `duration_ms` needs, if both are known.
pub fn need_kbps(size: i64, duration_ms: Option<i64>) -> Option<i64> {
    let d = duration_ms.filter(|d| *d > 0)?;
    (size > 0).then_some((size as f64 * 8.0 / d as f64) as i64)
}

/// What was decided for one copy of a title, and when.
#[derive(Debug, Default)]
pub struct Memo {
    seen: HashMap<(String, i64), (bool, Instant)>,
}

/// The answer of [`Memo::carries`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verdict {
    pub carries: bool,
    /// The verdict is not the one remembered (it is new, or it changed after the memory ran out).
    pub changed: bool,
}

impl Memo {
    /// Whether the source carries copy `file_id`, keeping the earlier verdict for the source's
    /// `remember` time and, after that, moving it only past its `band` (so a speed hovering
    /// around the line does not flip the choice). Without a measurement nothing is remembered and
    /// the copy carries.
    pub fn carries(
        &mut self,
        source: &str,
        file_id: i64,
        need_kbps: Option<i64>,
        stats: Option<&SourceStats>,
        now: Instant,
    ) -> Verdict {
        let (Some(need), Some(st)) = (need_kbps.filter(|n| *n > 0), stats) else {
            return Verdict {
                carries: true,
                changed: false,
            };
        };
        let t = Tuning::of(stats);
        if self.seen.len() > 2000 {
            self.seen
                .retain(|_, (_, at)| now.duration_since(*at) < t.remember * 3);
        }
        let key = (source.to_string(), file_id);
        let line = need as f64 * t.headroom;
        let cap = st.capacity_kbps() as f64;
        let prev = self.seen.get(&key).copied();
        let carries = match prev {
            Some((v, at)) if now.duration_since(at) < t.remember => {
                return Verdict {
                    carries: v,
                    changed: false,
                }
            }
            Some((true, _)) => cap >= line / t.band,
            Some((false, _)) => cap >= line * t.band,
            None => cap >= line,
        };
        self.seen.insert(key, (carries, now));
        Verdict {
            carries,
            changed: prev.is_none_or(|(v, _)| v != carries),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fast, steady source: 80 Mbit/s a connection, answers in 120 ms (p95 140 ms), first
    /// segments in 1.5 s.
    fn fast() -> SourceStats {
        SourceStats {
            conn_kbps: 80_000,
            lanes: 4,
            p50_ms: Some(120),
            p95_ms: Some(140),
            typical_first_ms: Some(1_500),
        }
    }

    /// The slow WebDAV: 22 Mbit/s a connection, 1.2 s requests (p95 4 s), first segments in 9 s.
    fn slow() -> SourceStats {
        SourceStats {
            conn_kbps: 22_000,
            lanes: 1,
            p50_ms: Some(1_200),
            p95_ms: Some(4_000),
            typical_first_ms: Some(9_000),
        }
    }

    const S: u64 = 1;

    #[test]
    fn the_limits_follow_the_source() {
        let (f, s) = (Tuning::of(Some(&fast())), Tuning::of(Some(&slow())));
        assert!(f.headroom < s.headroom, "{f:?} {s:?}");
        assert!(f.band < s.band);
        assert!(f.remember < s.remember, "an erratic source is kept longer");
        assert!(f.slow_start_after < s.slow_start_after);
        // the steady one is waited on for twice its usual start, the slow one for twice its own
        assert_eq!(f.slow_start_after, Duration::from_secs(4), "floor");
        assert_eq!(s.slow_start_after, Duration::from_secs(18));
        // bounds hold for odd numbers
        let odd = SourceStats {
            p50_ms: Some(1),
            p95_ms: Some(9_000),
            typical_first_ms: Some(400_000),
            ..slow()
        };
        let o = Tuning::of(Some(&odd));
        assert_eq!((o.headroom, o.band), (1.6, 1.5));
        assert_eq!(o.slow_start_after, Duration::from_secs(30));
        assert_eq!(o.remember, FALLBACK_REMEMBER * 3);
    }

    #[test]
    fn no_measurement_uses_the_named_fallbacks() {
        let t = Tuning::of(None);
        assert_eq!(
            (t.headroom, t.band, t.remember, t.slow_start_after),
            (
                FALLBACK_HEADROOM,
                FALLBACK_BAND,
                FALLBACK_REMEMBER,
                FALLBACK_SLOW_START
            )
        );
        // a speed but no latency yet: speed is judged with the fallback headroom
        let partial = SourceStats {
            p50_ms: None,
            p95_ms: None,
            typical_first_ms: None,
            ..slow()
        };
        assert_eq!(Tuning::of(Some(&partial)).headroom, FALLBACK_HEADROOM);
        assert_eq!(
            Tuning::of(Some(&partial)).slow_start_after,
            FALLBACK_SLOW_START
        );
    }

    #[test]
    fn the_same_file_is_judged_by_each_source_on_its_own_numbers() {
        // 25 Mbit/s remux: the slow source (22 Mbit/s, one lane) cannot, the fast one can
        assert!(!carries(Some(25_000), Some(&slow())));
        assert!(carries(Some(25_000), Some(&fast())));
        // 8 Mbit/s: the slow source carries it only with its own, larger headroom
        let line = 8_000.0 * Tuning::of(Some(&slow())).headroom;
        assert!(slow().capacity_kbps() as f64 >= line);
        assert!(carries(Some(8_000), Some(&slow())));
        assert!(!carries(Some(17_000), Some(&slow())));
    }

    #[test]
    fn nothing_measured_means_the_old_behaviour() {
        assert!(carries(Some(25_000), None));
        assert!(carries(None, Some(&slow())));
        assert!(carries(Some(0), Some(&slow())));
        let mut m = Memo::default();
        let now = Instant::now();
        assert_eq!(
            m.carries("s", 1, Some(25_000), None, now),
            Verdict {
                carries: true,
                changed: false
            }
        );
        assert!(m.seen.is_empty());
    }

    #[test]
    fn the_choice_is_kept_for_the_sources_own_time_whatever_the_speed_does() {
        let mut m = Memo::default();
        let t0 = Instant::now();
        let sl = slow();
        let keep = Tuning::of(Some(&sl)).remember;
        let v = m.carries("s", 1, Some(25_000), Some(&sl), t0);
        assert_eq!(
            v,
            Verdict {
                carries: false,
                changed: true
            }
        );
        // the speed recovers a minute later: still the same answer
        let better = SourceStats {
            conn_kbps: 90_000,
            ..sl
        };
        let v = m.carries(
            "s",
            1,
            Some(25_000),
            Some(&better),
            t0 + Duration::from_secs(60 * S),
        );
        assert_eq!(
            v,
            Verdict {
                carries: false,
                changed: false
            }
        );
        // the same speed after the steady source's memory would have run out: still kept here
        let fast_keep = Tuning::of(Some(&fast())).remember;
        assert!(fast_keep < keep);
        let v = m.carries(
            "s",
            1,
            Some(25_000),
            Some(&better),
            t0 + fast_keep + Duration::from_secs(1),
        );
        assert!(!v.carries && !v.changed);
        // once the memory ran out it is trusted again only past its band
        let t1 = t0 + keep + Duration::from_secs(1);
        let t = Tuning::of(Some(&better));
        let just = SourceStats {
            conn_kbps: (25_000.0 * t.headroom * 1.01) as u64,
            ..better
        };
        assert!(
            !m.carries("s", 1, Some(25_000), Some(&just), t1).carries,
            "just above the line"
        );
        let t2 = t1 + keep + Duration::from_secs(1);
        let v = m.carries("s", 1, Some(25_000), Some(&better), t2);
        assert_eq!(
            v,
            Verdict {
                carries: true,
                changed: true
            }
        );
    }

    #[test]
    fn a_trusted_source_is_not_dropped_for_a_small_dip() {
        let mut m = Memo::default();
        let t0 = Instant::now();
        let base = slow();
        let t = Tuning::of(Some(&base));
        let at = |f: f64| SourceStats {
            conn_kbps: (25_000.0 * t.headroom * f) as u64,
            ..base
        };
        assert!(m.carries("s", 1, Some(25_000), Some(&at(1.05)), t0).carries);
        let t1 = t0 + t.remember + Duration::from_secs(1);
        assert!(
            m.carries("s", 1, Some(25_000), Some(&at(0.95)), t1).carries,
            "inside the band"
        );
        let t2 = t1 + t.remember + Duration::from_secs(1);
        let v = m.carries("s", 1, Some(25_000), Some(&at(0.5)), t2);
        assert_eq!(
            v,
            Verdict {
                carries: false,
                changed: true
            }
        );
    }

    #[test]
    fn copies_are_judged_one_by_one() {
        let mut m = Memo::default();
        let now = Instant::now();
        assert!(!m.carries("s", 1, Some(25_000), Some(&slow()), now).carries);
        assert!(m.carries("s", 2, Some(4_000), Some(&slow()), now).carries);
    }

    #[test]
    fn a_slow_start_waits_as_long_as_that_source_usually_takes() {
        // 25 Mbit/s: neither is carried by the slow source; the fast one carries it
        let need = Some(25_000);
        let (f, s) = (fast(), slow());
        // ten seconds in: past the fast source's limit, not yet the slow source's own 18 s
        let ten = Duration::from_secs(10);
        assert!(!slow_start(ten, need, Some(&s)));
        assert!(slow_start(Duration::from_secs(19), need, Some(&s)));
        // a fast source that cannot carry a huge file is called after its short limit
        assert!(slow_start(ten, Some(500_000), Some(&f)));
        // a source that carries it: the wait is something else
        assert!(!slow_start(Duration::from_secs(60), need, Some(&f)));
        // unknown speed: no early verdict
        assert!(!slow_start(Duration::from_secs(60), need, None));
        // early is not a verdict
        assert!(!slow_start(Duration::from_secs(2), Some(500_000), Some(&f)));
    }

    #[test]
    fn need_comes_from_size_and_duration() {
        assert_eq!(need_kbps(27_000_000_000, Some(7_200_000)), Some(30_000));
        assert_eq!(need_kbps(1, None), None);
        assert_eq!(need_kbps(0, Some(1000)), None);
    }
}
