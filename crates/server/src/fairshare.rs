//! How many connections each stream may read ahead over, and how a source's connections are shared.
//!
//! One connection to a slow remote source (many WebDAV and debrid servers) gives 20 to 30 Mbit/s,
//! less than a 4K remux needs. Read-ahead (see `readahead.rs`) therefore reads a file over several
//! connections at once. This module decides how many:
//!
//! * [`lanes_wanted`] is what one stream needs: its bitrate against what one connection measured
//!   to give, with headroom. Nothing when the viewer paused or is far enough ahead.
//! * [`allocate`] divides what the source can spare between the streams that want it: everybody
//!   playing gets at least one, the rest is shared in proportion to need (four viewers of 4K get
//!   about four each), and background work only gets what playing leaves.
//! * [`SourceShare`] is the per-source meeting point: it learns the speed of one connection,
//!   counts what is in use, and answers each stream with its share, which changes as viewers
//!   come and go.
//!
//! The functions are pure so the policy is tested without a network.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Spare speed asked for beyond the bitrate: sources speed up and slow down.
pub const HEADROOM: f64 = 1.3;
/// A viewer this far ahead of the player has enough: its extra connections are given up.
pub const HEALTHY_SECS: f64 = 60.0;
/// Connections of a source never handed to read-ahead: someone pressing play, a seek, a probe.
pub const RESERVE_FREE: usize = 2;
/// Most connections one stream ever reads ahead over (memory: each holds a stretch of the file).
pub const MAX_LANES: usize = 8;

/// What one stream asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Want {
    pub id: u64,
    /// Somebody is watching (false: background work, which only gets what viewers leave).
    pub playing: bool,
    /// Connections it would like; 0 when it needs none (paused, far ahead).
    pub want: usize,
}

/// Divides `pool` connections between the streams. The answer is in the order of `wants`.
///
/// * a stream that wants none gets none;
/// * every playing stream that wants some gets at least one, even when the pool is smaller (that
///   one connection is what it would use anyway, and the source queues it);
/// * the rest of the pool goes to playing streams one connection at a time, always to the one
///   furthest from what it wants in proportion (so a stream that needs 8 gets about twice
///   what one that needs 4 does), never above what it wants;
/// * background streams share what is left the same way, and may get nothing.
pub fn allocate(pool: usize, wants: &[Want]) -> Vec<usize> {
    let mut got = vec![0usize; wants.len()];
    let mut left = pool;
    for (i, w) in wants.iter().enumerate() {
        if w.playing && w.want > 0 {
            got[i] = 1;
            left = left.saturating_sub(1);
        }
    }
    for playing in [true, false] {
        while left > 0 {
            // the lowest share of what it wants, ties to the lowest id
            let next = wants
                .iter()
                .enumerate()
                .filter(|(i, w)| w.playing == playing && w.want > got[*i])
                .min_by(|(i, a), (j, b)| {
                    // got[i]/a.want against got[j]/b.want, without dividing
                    (got[*i] * b.want)
                        .cmp(&(got[*j] * a.want))
                        .then(a.id.cmp(&b.id))
                })
                .map(|(i, _)| i);
            match next {
                Some(i) => {
                    got[i] += 1;
                    left -= 1;
                }
                None => break,
            }
        }
    }
    got
}

/// Connections of a source that read-ahead may use: all of them, less what other work holds (the
/// players' own reads, the indexer) and the few kept free.
pub fn pool_for(max: usize, free: usize, ours: usize) -> usize {
    let in_use = max.saturating_sub(free);
    let others = in_use.saturating_sub(ours);
    max.saturating_sub(others).saturating_sub(RESERVE_FREE)
}

/// Connections a stream needs to be fed `need_bps` when one gives `conn_bps` (unknown: two).
pub fn connections_needed(need_bps: f64, conn_bps: Option<f64>, cap: usize) -> usize {
    let n = match conn_bps {
        Some(c) if c > 0.0 && need_bps > 0.0 => (need_bps * HEADROOM / c).ceil() as usize,
        _ => 2,
    };
    n.clamp(1, cap.max(1))
}

/// What one stream's read-ahead looks like right now.
#[derive(Debug, Clone, Copy)]
pub struct Demand {
    /// The player stopped asking for bytes.
    pub paused: bool,
    /// Seconds of the film already fetched past the player (None: not known yet).
    pub ahead_secs: Option<f64>,
    /// Speed the player takes bytes at (None: not known yet).
    pub consume_bps: Option<f64>,
    /// Speed one connection to the source measured to give.
    pub conn_bps: Option<f64>,
    /// Connections it has now.
    pub lanes: usize,
    /// The player is waiting for bytes right now.
    pub dry: bool,
    /// The most this stream may use (`parallel_per_stream`).
    pub cap: usize,
    /// The provider said "too many requests" lately.
    pub busy: bool,
    /// The source is close to its requests-a-minute limit.
    pub rate_pressure: bool,
}

/// How many connections a stream wants: 0 to give them all up, otherwise at least 2 (one is the
/// ordinary read, not worth this).
pub fn lanes_wanted(d: &Demand) -> usize {
    if d.paused || d.busy || d.cap < 2 {
        return 0;
    }
    if d.ahead_secs.is_some_and(|a| a >= HEALTHY_SECS) {
        return 0;
    }
    let mut n = match d.consume_bps {
        Some(c) => connections_needed(c, d.conn_bps, d.cap),
        None => d.lanes.max(2),
    };
    // Still waiting with what the numbers say is enough: the numbers are low, take one more.
    if d.dry && n <= d.lanes {
        n = d.lanes + 1;
    }
    if d.rate_pressure {
        n = n.min(d.lanes.max(2));
    }
    n.clamp(2, d.cap.min(MAX_LANES))
}

/// A source nobody has measured yet (no request answered, no transfer timed): how long a higher
/// number must hold before one more connection is added, and a lower one before one is given up.
/// These are the values before the hold times followed the source.
pub const UNMEASURED_GROW_HOLD: std::time::Duration = std::time::Duration::from_secs(4);
pub const UNMEASURED_SHRINK_HOLD: std::time::Duration = std::time::Duration::from_secs(10);
/// One "request time" of a source: the typical answer time (p50) plus the time one segment takes
/// on one connection. It is held to this range so a broken measurement can't freeze or churn.
pub const UNIT_MIN: std::time::Duration = std::time::Duration::from_millis(1500);
pub const UNIT_MAX: std::time::Duration = std::time::Duration::from_secs(30);
/// A higher number holds this many request times before one more connection is added: by then
/// one request has finished on the connections already running, so the numbers have seen the
/// effect of the last change. Fewer connections are given up more slowly (2.5 times as long,
/// the ratio of the old fixed 4 and 10 seconds), because letting go costs a new handshake and a
/// new request against the provider's limit to get back.
pub const GROW_UNITS: f64 = 1.0;
pub const SHRINK_UNITS: f64 = 2.5;

/// How long a higher and a lower number must hold, from what the source measured: its typical
/// answer time and the speed of one connection (so how long one segment of `segment_bytes`
/// takes). A slow source holds longer than a fast one; with nothing measured, the constants above.
pub fn hold_times(
    latency_p50_ms: Option<u32>,
    conn_bps: Option<f64>,
    segment_bytes: u64,
) -> (std::time::Duration, std::time::Duration) {
    if latency_p50_ms.is_none() && conn_bps.is_none_or(|c| c <= 0.0) {
        return (UNMEASURED_GROW_HOLD, UNMEASURED_SHRINK_HOLD);
    }
    let answer = latency_p50_ms.map_or(0.0, |m| f64::from(m) / 1000.0);
    let segment = conn_bps
        .filter(|c| *c > 0.0)
        .map_or(0.0, |c| segment_bytes as f64 * 8.0 / c);
    let unit = (answer + segment).clamp(UNIT_MIN.as_secs_f64(), UNIT_MAX.as_secs_f64());
    (
        std::time::Duration::from_secs_f64(unit * GROW_UNITS),
        std::time::Duration::from_secs_f64(unit * SHRINK_UNITS),
    )
}

/// Smooths a stream's grant: shrinking waits until the lower number has held for
/// the source's shrink hold, and growing adds one connection once the higher number has held for the source's grow hold, unless the player is
/// waiting for bytes right now. The wanted number follows the speed the player took bytes at,
/// which is bursty (a player catching up reads far faster than the film's bitrate: the live
/// server saw 136, 98, 81 and 19 Mbit/s "needed" within 16 seconds for a 27 Mbit/s file), so
/// unsmoothed it flipped between 2 and 6 connections every few seconds; each flip opens new
/// connections (a new TCP and TLS handshake and a request against the provider's limit), which
/// on a slow source costs more than the connections gain.
/// Giving everything up (a grant under 2: paused, far ahead, rate limited) is never held.
#[derive(Debug, Default)]
pub struct Hold {
    kept: usize,
    lower_since: Option<std::time::Instant>,
    higher_since: Option<std::time::Instant>,
}

impl Hold {
    pub fn apply(
        &mut self,
        now: std::time::Instant,
        grant: usize,
        urgent: bool,
        (grow, shrink): (std::time::Duration, std::time::Duration),
    ) -> usize {
        if grant < 2 {
            self.kept = grant;
            self.lower_since = None;
            return grant;
        }
        if grant > self.kept {
            self.lower_since = None;
            let since = *self.higher_since.get_or_insert(now);
            if urgent || self.kept < 2 {
                self.kept = if urgent { grant } else { 2 };
                self.higher_since = None;
            } else if now.duration_since(since) >= grow {
                self.kept += 1;
                self.higher_since = Some(now);
            }
            return self.kept;
        }
        self.higher_since = None;
        if grant == self.kept {
            self.lower_since = None;
            return self.kept;
        }
        let since = *self.lower_since.get_or_insert(now);
        if now.duration_since(since) >= shrink {
            self.kept = grant;
            self.lower_since = None;
        }
        self.kept
    }
}

#[derive(Debug, Clone)]
struct Entry {
    path: String,
    playing: bool,
    want: usize,
    lanes: usize,
    grant: usize,
}

#[derive(Debug, Default)]
struct Inner {
    /// What one connection to this source gave lately, bits a second.
    conn_bps: Option<f64>,
    entries: BTreeMap<u64, Entry>,
}

/// One source's read-ahead: who is reading ahead, and how fast one connection is.
#[derive(Debug, Default)]
pub struct SourceShare {
    inner: Mutex<Inner>,
}

/// A stream's share, as of now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grant {
    pub grant: usize,
    pub pool: usize,
    pub streams: usize,
}

impl SourceShare {
    /// Counts bytes one connection delivered while we waited for them (`secs` of waiting).
    pub fn record_speed(&self, bytes: u64, secs: f64) {
        if bytes < (1 << 20) || secs < 0.2 {
            return;
        }
        let bps = bytes as f64 * 8.0 / secs;
        let mut i = self.inner.lock().unwrap();
        i.conn_bps = Some(match i.conn_bps {
            Some(old) => old * 0.7 + bps * 0.3,
            None => bps,
        });
    }

    pub fn conn_bps(&self) -> Option<f64> {
        self.inner.lock().unwrap().conn_bps
    }

    pub fn join(&self, id: u64, path: &str, playing: bool) {
        self.inner.lock().unwrap().entries.insert(
            id,
            Entry {
                path: path.to_string(),
                playing,
                want: 0,
                lanes: 0,
                grant: 0,
            },
        );
    }

    pub fn leave(&self, id: u64) {
        self.inner.lock().unwrap().entries.remove(&id);
    }

    /// Tells the share what stream `id` wants and has, and returns what it may have, given what
    /// the source has free (`max` connections, `free` of them idle).
    pub fn update(&self, id: u64, want: usize, lanes: usize, max: usize, free: usize) -> Grant {
        let mut i = self.inner.lock().unwrap();
        if let Some(e) = i.entries.get_mut(&id) {
            e.want = want;
            e.lanes = lanes;
        }
        let ours: usize = i.entries.values().map(|e| e.lanes).sum();
        let pool = pool_for(max, free, ours);
        let ids: Vec<u64> = i.entries.keys().copied().collect();
        let wants: Vec<Want> = ids
            .iter()
            .map(|k| {
                let e = &i.entries[k];
                Want {
                    id: *k,
                    playing: e.playing,
                    want: e.want,
                }
            })
            .collect();
        let got = allocate(pool, &wants);
        for (k, g) in ids.iter().zip(&got) {
            if let Some(e) = i.entries.get_mut(k) {
                e.grant = *g;
            }
        }
        let grant = ids.iter().position(|k| *k == id).map_or(0, |p| got[p]);
        Grant {
            grant,
            pool,
            streams: wants.iter().filter(|w| w.want > 0).count(),
        }
    }

    /// For the admin panel: each stream reading ahead and the connections it has.
    pub fn snapshot(&self) -> Vec<serde_json::Value> {
        let i = self.inner.lock().unwrap();
        i.entries
            .values()
            .map(|e| {
                serde_json::json!({
                    "path": e.path,
                    "connections": e.lanes,
                    "granted": e.grant,
                    "wanted": e.want,
                    "playing": e.playing,
                })
            })
            .collect()
    }
}

/// The share of the source called `name` (one for the whole process, like the source's own pool).
pub fn share_for(name: &str) -> Arc<SourceShare> {
    static ALL: OnceLock<Mutex<BTreeMap<String, Arc<SourceShare>>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
        .lock()
        .unwrap()
        .entry(name.to_string())
        .or_default()
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MBIT: f64 = 1_000_000.0;

    fn w(id: u64, playing: bool, want: usize) -> Want {
        Want { id, playing, want }
    }

    fn demand() -> Demand {
        Demand {
            paused: false,
            ahead_secs: Some(5.0),
            consume_bps: Some(100.0 * MBIT),
            conn_bps: Some(25.0 * MBIT),
            lanes: 2,
            dry: false,
            cap: 8,
            busy: false,
            rate_pressure: false,
        }
    }

    #[test]
    fn a_single_viewer_scales_to_what_the_file_needs() {
        // 100 Mbit/s over 25 Mbit/s connections, with headroom: 6
        assert_eq!(lanes_wanted(&demand()), 6);
        // a lighter film needs fewer
        let d = Demand {
            consume_bps: Some(40.0 * MBIT),
            ..demand()
        };
        assert_eq!(lanes_wanted(&d), 3);
        // never past the cap
        let d = Demand { cap: 4, ..demand() };
        assert_eq!(lanes_wanted(&d), 4);
        let d = Demand {
            consume_bps: Some(900.0 * MBIT),
            cap: 64,
            ..demand()
        };
        assert_eq!(lanes_wanted(&d), MAX_LANES);
        // alone on the source, it gets all it wants
        let got = allocate(14, &[w(1, true, 6)]);
        assert_eq!(got, vec![6]);
    }

    #[test]
    fn a_fast_connection_needs_no_more_than_the_basic_two() {
        let d = Demand {
            conn_bps: Some(400.0 * MBIT),
            ..demand()
        };
        // only asked for once a viewer ran dry; the least it ever is is two
        assert_eq!(lanes_wanted(&d), 2);
        // and never boosted when the cap is one
        assert_eq!(lanes_wanted(&Demand { cap: 1, ..demand() }), 0);
    }

    #[test]
    fn unknown_speeds_keep_the_old_two() {
        let d = Demand {
            consume_bps: None,
            conn_bps: None,
            lanes: 0,
            ..demand()
        };
        assert_eq!(lanes_wanted(&d), 2);
        let d = Demand {
            consume_bps: Some(100.0 * MBIT),
            conn_bps: None,
            ..demand()
        };
        assert_eq!(lanes_wanted(&d), 2);
    }

    #[test]
    fn still_waiting_means_one_more() {
        let d = Demand {
            consume_bps: Some(50.0 * MBIT),
            lanes: 3,
            dry: true,
            ..demand()
        };
        // the numbers say 3 are enough, and the player is still waiting
        assert_eq!(lanes_wanted(&d), 4);
    }

    #[test]
    fn four_viewers_of_4k_split_the_source_fairly() {
        // 16 connections, 2 kept free: 14 for four streams that each want 6
        let wants: Vec<Want> = (1..=4).map(|i| w(i, true, 6)).collect();
        let got = allocate(14, &wants);
        assert_eq!(got.iter().sum::<usize>(), 14);
        assert!(got.iter().all(|g| (3..=4).contains(g)), "{got:?}");
        // fewer wanting than the pool holds: everyone gets all they want
        let got = allocate(24, &wants);
        assert_eq!(got, vec![6, 6, 6, 6]);
    }

    #[test]
    fn need_weights_the_split() {
        let got = allocate(9, &[w(1, true, 8), w(2, true, 2)]);
        assert_eq!(got.iter().sum::<usize>(), 9);
        assert!(got[0] > got[1] && got[1] >= 1, "{got:?}");
        // the small one is capped at what it wants, the big one gets the rest
        let got = allocate(12, &[w(1, true, 8), w(2, true, 2)]);
        assert_eq!(got, vec![8, 2]);
    }

    #[test]
    fn a_new_viewer_takes_a_share_from_the_ones_already_reading() {
        let alone = allocate(14, &[w(1, true, 8)]);
        assert_eq!(alone, vec![8]);
        let a = allocate(10, &[w(1, true, 8), w(2, true, 8)]);
        assert_eq!(a, vec![5, 5]);
        let b = allocate(10, &[w(1, true, 8), w(2, true, 8), w(3, true, 8)]);
        assert_eq!(b.iter().sum::<usize>(), 10);
        assert!(b.iter().all(|g| (3..=4).contains(g)), "{b:?}");
    }

    #[test]
    fn background_work_yields_to_playing() {
        let got = allocate(8, &[w(1, false, 4), w(2, true, 8)]);
        assert_eq!(got, vec![0, 8]);
        // what playing leaves over goes to background
        let got = allocate(8, &[w(1, false, 4), w(2, true, 5)]);
        assert_eq!(got, vec![3, 5]);
    }

    #[test]
    fn nobody_playing_goes_below_one_and_the_pool_is_never_passed() {
        // a pool smaller than the viewers: each still keeps its one connection, nothing more
        let wants: Vec<Want> = (1..=5).map(|i| w(i, true, 6)).collect();
        assert_eq!(allocate(3, &wants), vec![1; 5]);
        assert_eq!(allocate(0, &wants), vec![1; 5]);
        // background gets none of a pool that is used up
        assert_eq!(
            allocate(2, &[w(1, true, 4), w(2, false, 4), w(3, true, 4)]),
            vec![1, 0, 1]
        );
        // a stream that wants nothing gets nothing
        assert_eq!(allocate(10, &[w(1, true, 0), w(2, true, 4)]), vec![0, 4]);
        // over many shapes: never above the pool (when it holds every viewer's one) or the want
        for pool in 0..20 {
            for n in 1..6usize {
                let wants: Vec<Want> = (0..n).map(|i| w(i as u64, i % 2 == 0, 1 + i * 2)).collect();
                let got = allocate(pool, &wants);
                for (g, w) in got.iter().zip(&wants) {
                    assert!(*g <= w.want);
                }
                let floors = wants.iter().filter(|w| w.playing && w.want > 0).count();
                assert!(got.iter().sum::<usize>() <= pool.max(floors));
            }
        }
    }

    #[test]
    fn the_pool_leaves_room_for_everyone_else() {
        // 16 connections, all idle: 14 usable
        assert_eq!(pool_for(16, 16, 0), 14);
        // 4 busy with something else (players' own reads), 6 of ours: 16 - 4 - 2
        assert_eq!(pool_for(16, 6, 6), 10);
        // a small source has nothing to spare
        assert_eq!(pool_for(4, 4, 0), 2);
        assert_eq!(pool_for(2, 2, 0), 0);
    }

    #[test]
    fn paused_or_far_ahead_gives_everything_back() {
        assert_eq!(
            lanes_wanted(&Demand {
                paused: true,
                ..demand()
            }),
            0
        );
        assert_eq!(
            lanes_wanted(&Demand {
                ahead_secs: Some(HEALTHY_SECS + 1.0),
                ..demand()
            }),
            0
        );
    }

    #[test]
    fn it_backs_off_when_the_provider_pushes_back() {
        assert_eq!(
            lanes_wanted(&Demand {
                busy: true,
                ..demand()
            }),
            0
        );
        // close to the requests-a-minute limit: no growth past what it has
        let d = Demand {
            rate_pressure: true,
            lanes: 3,
            dry: true,
            ..demand()
        };
        assert_eq!(lanes_wanted(&d), 3);
    }

    #[test]
    fn the_share_follows_viewers_coming_and_going() {
        let s = SourceShare::default();
        s.join(1, "a.mkv", true);
        let g = s.update(1, 6, 2, 16, 14);
        assert_eq!(g.grant, 6);
        // a second viewer arrives and wants as much: the first is told to come down
        s.join(2, "b.mkv", true);
        s.update(2, 12, 0, 16, 8);
        let g1 = s.update(1, 12, 6, 16, 8);
        let g2 = s.update(2, 12, 0, 16, 8);
        assert_eq!(g1.grant + g2.grant, 12);
        assert_eq!((g1.grant, g2.grant), (6, 6));
        assert_eq!(g1.streams, 2);
        // it leaves: the first has it all again
        s.leave(2);
        assert_eq!(s.update(1, 12, 6, 16, 8).grant, 12);
        assert_eq!(s.snapshot().len(), 1);
    }

    #[test]
    fn the_speed_of_a_connection_is_learned_from_real_transfers() {
        let s = SourceShare::default();
        assert_eq!(s.conn_bps(), None);
        // too little to say anything
        s.record_speed(1000, 1.0);
        assert_eq!(s.conn_bps(), None);
        // 8 MB in 2.56 s: 25 Mbit/s
        s.record_speed(8 << 20, 2.68);
        let c = s.conn_bps().unwrap();
        assert!((c / MBIT - 25.0).abs() < 1.0, "{c}");
    }

    const FAST: (u32, f64) = (487, 25e6); // p50 0.5 s
    const SLOW: (u32, f64) = (4145, 25e6); // p50 4.1 s
    const SEG: u64 = 8 << 20;

    fn holds(src: (u32, f64)) -> (std::time::Duration, std::time::Duration) {
        hold_times(Some(src.0), Some(src.1), SEG)
    }

    #[test]
    fn hold_times_follow_the_source() {
        let (fg, fs) = holds(FAST);
        let (sg, ss) = holds(SLOW);
        assert!(sg > fg && ss > fs, "slow {sg:?}/{ss:?} fast {fg:?}/{fs:?}");
        // the answer time adds to the segment time one connection needs (2.7 s for 8 MB at 25 Mbit/s)
        assert!((sg.as_secs_f64() - (4.145 + 2.68)).abs() < 0.1);
        assert!((ss.as_secs_f64() - 2.5 * sg.as_secs_f64()).abs() < 1e-6);
        assert!(fg < fs);
        assert_eq!(
            hold_times(None, None, SEG),
            (UNMEASURED_GROW_HOLD, UNMEASURED_SHRINK_HOLD)
        );
        // absurd measurements stay in range
        let (g, _) = hold_times(Some(1), Some(1e12), SEG);
        assert_eq!(g, UNIT_MIN);
        let (_, s) = hold_times(Some(900_000), Some(1.0), SEG);
        assert_eq!(s.as_secs_f64(), UNIT_MAX.as_secs_f64() * SHRINK_UNITS);
    }

    /// Runs the live 2, 6, 2, 6 pattern (a number every 3 s) and counts the changes.
    fn changes_for(src: (u32, f64)) -> (usize, usize) {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let mut h = Hold::default();
        let raw = [2, 6, 2, 2, 6, 2, 6, 2, 2, 6, 2, 2, 2, 2, 2, 6, 2, 6, 2, 2];
        let (mut changes, mut last, mut top) = (0, 0, 0);
        for (i, r) in raw.iter().enumerate() {
            let g = h.apply(
                t0 + Duration::from_secs(i as u64 * 3),
                *r,
                false,
                holds(src),
            );
            if g != last {
                changes += 1;
                last = g;
            }
            top = top.max(g);
        }
        (changes, top)
    }

    #[test]
    fn a_grant_that_flips_between_two_and_six_settles_for_fast_and_slow_sources() {
        let raw_changes = 12; // what the unsmoothed numbers do with this pattern
        let (fast, fast_top) = changes_for(FAST);
        let (slow, slow_top) = changes_for(SLOW);
        assert!(
            fast < raw_changes / 2 && slow < raw_changes / 2,
            "{fast} {slow}"
        );
        assert!(
            slow <= fast,
            "a slow source changes no more often: {slow} vs {fast}"
        );
        assert!(
            slow_top <= fast_top,
            "and climbs no higher: {slow_top} vs {fast_top}"
        );
    }

    #[test]
    fn growth_is_one_at_a_time_unless_the_player_waits_and_none_is_never_held() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let s = |n| t0 + Duration::from_secs(n);
        let hold = (Duration::from_secs(4), Duration::from_secs(10));
        let mut h = Hold::default();
        assert_eq!(h.apply(s(0), 6, false, hold), 2, "start with two");
        assert_eq!(
            h.apply(s(1), 6, false, hold),
            2,
            "then one every four seconds"
        );
        assert_eq!(h.apply(s(5), 6, false, hold), 3);
        assert_eq!(h.apply(s(9), 6, false, hold), 4);
        assert_eq!(
            h.apply(s(9), 6, true, hold),
            6,
            "a waiting player gets it all"
        );
        assert_eq!(h.apply(s(10), 3, false, hold), 6, "shrinking waits");
        assert_eq!(h.apply(s(15), 3, false, hold), 6);
        assert_eq!(h.apply(s(21), 3, false, hold), 3, "after ten seconds");
        assert_eq!(h.apply(s(22), 0, false, hold), 0, "paused: at once");
        assert_eq!(h.apply(s(23), 6, false, hold), 2);
    }
}
