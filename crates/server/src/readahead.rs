//! Read-ahead: each open file is cut into segments (8 MB by default), each
//! fetched with one range request and handed to readers as its bytes arrive.
//! Reading segment N starts N+1..N+window in parallel, a few connections per
//! stream, so a source that takes seconds to answer each request pays that
//! wait once per segment, ahead of the player, instead of on every read.

use bytes::Bytes;
use futures::StreamExt;
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, RwLock,
    },
    time::Instant,
};
use tachyon_index_cache::Entry;
use tachyon_source::{RangeStream, Source};
use tokio::sync::watch;

tokio::task_local! {
    static UNWATCHED: bool;
}

/// Runs `f` (when `on`) as reads that are not somebody watching: the health canary's test plays.
/// They are real reads (foreground, at full speed) but must not hold the background jobs back.
pub async fn unwatched<F: std::future::Future>(on: bool, f: F) -> F::Output {
    if on {
        UNWATCHED.scope(true, f).await
    } else {
        f.await
    }
}

fn is_unwatched() -> bool {
    UNWATCHED.try_with(|b| *b).unwrap_or(false)
}

/// How long a response may go without sending a byte before it is asked for again.
const STALL: std::time::Duration = std::time::Duration::from_secs(12);

/// How long a viewer reads at the very edge of what has arrived before a second connection helps.
pub const DRY: std::time::Duration = std::time::Duration::from_secs(10);
/// How long a viewer stays short with the connections it has before it gets one more.
pub const STEP: std::time::Duration = std::time::Duration::from_secs(30);
/// A viewer who asked for nothing this long was paused or had enough, not waiting.
const RESTED: std::time::Duration = std::time::Duration::from_secs(3);

/// What each of two connections fetches at a time. Long, because a source that needs one may take
/// five seconds to answer each request.
const STRIDE_BYTES: u64 = 64 << 20;
const MAX_STRIDE: u64 = 8;

/// Never more connections than this for one stream, whatever `parallel_per_stream` says.
pub const MAX_LANES: usize = 4;
/// Headroom over a film's average bitrate (scenes vary; a connection's speed too).
const HEADROOM: f64 = 1.4;
/// What one connection to a source gives before anything was measured: about what the WebDAV
/// source gives (2.5 to 3.3 MB/s per connection).
const DEFAULT_CONN_BPS: f64 = 2_500_000.0;

/// What one connection to each source has been giving, learned from long reads (bytes a second).
static CONN_SPEED: std::sync::LazyLock<Mutex<std::collections::HashMap<String, f64>>> =
    std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

/// What one connection to `source` gives, as far as we know.
pub fn conn_speed(source: &str) -> f64 {
    CONN_SPEED
        .lock()
        .unwrap()
        .get(source)
        .copied()
        .unwrap_or(DEFAULT_CONN_BPS)
}

/// A long read from `source` gave `bytes` in `secs` over one connection.
fn learn_speed(source: &str, bytes: u64, secs: f64) {
    if bytes < (8 << 20) || secs <= 0.0 {
        return;
    }
    let got = bytes as f64 / secs;
    let mut m = CONN_SPEED.lock().unwrap();
    let e = m.entry(source.to_owned()).or_insert(got);
    *e = *e * 0.7 + got * 0.3;
}

/// How many connections a film of `bitrate` (bytes a second) needs when each gives `per_conn`:
/// one more than the film's bitrate over a connection's speed would leave nothing to spare.
pub fn lanes_needed(bitrate: f64, per_conn: f64, max: usize) -> usize {
    if per_conn <= 0.0 || bitrate <= 0.0 {
        return 1;
    }
    ((bitrate * HEADROOM / per_conn).ceil() as usize).clamp(1, max.max(1))
}

#[derive(Debug, Clone, PartialEq)]
enum Status {
    Loading,
    Done,
    Failed(String),
}

/// Where the readers are, for a connection waiting its turn (see `OpenFile::lane`).
enum Near {
    /// Nobody has read lately: paused, or gone.
    Idle,
    /// Every reader is already past this stretch (it sought forward).
    Passed,
    /// A reader is behind this stretch and will get to it.
    Behind,
}

pub struct Segment {
    pub start: u64,
    pub len: u64,
    data: RwLock<Vec<u8>>,
    progress: watch::Sender<(u64, Status)>,
    /// Set by whichever task fetches it: a reader's demand or a prefetch, never both.
    claimed: AtomicBool,
}

impl Segment {
    fn new(start: u64, len: u64) -> Arc<Self> {
        let (progress, _) = watch::channel((0, Status::Loading));
        Arc::new(Self {
            start,
            len,
            data: RwLock::new(Vec::with_capacity(len as usize)),
            progress,
            claimed: AtomicBool::new(false),
        })
    }

    fn is_claimed(&self) -> bool {
        self.claimed.load(Ordering::Acquire)
    }

    fn claim(&self) -> bool {
        self.claimed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    fn append(&self, chunk: &[u8]) {
        let filled = {
            let mut d = self.data.write().unwrap();
            let room = (self.len as usize).saturating_sub(d.len());
            d.extend_from_slice(&chunk[..chunk.len().min(room)]);
            d.len() as u64
        };
        self.progress.send_modify(|p| p.0 = filled);
    }

    fn finish(&self, status: Status) {
        self.progress.send_modify(|p| p.1 = status);
    }

    pub fn filled(&self) -> u64 {
        self.progress.borrow().0
    }

    /// Up to `max` bytes from `rel` (relative to the segment start), waiting
    /// for them to arrive. Empty when the file ended early.
    pub async fn read(&self, rel: u64, max: u64) -> Result<Bytes, String> {
        let mut rx = self.progress.subscribe();
        loop {
            let (filled, status) = rx.borrow_and_update().clone();
            if filled > rel {
                let end = filled.min(rel + max);
                let d = self.data.read().unwrap();
                return Ok(Bytes::copy_from_slice(&d[rel as usize..end as usize]));
            }
            match status {
                Status::Done => return Ok(Bytes::new()),
                Status::Failed(e) => return Err(e),
                Status::Loading => {}
            }
            if rx.changed().await.is_err() {
                return Err("segment dropped".into());
            }
        }
    }
}

pub struct ReadaheadConfig {
    pub segment_bytes: u64,
    pub window: u64,
    /// Connections one stream may use at once (at most [`MAX_LANES`]). Reading ahead is one running
    /// read per file; with 2 or more here, a film that needs more gets them (see `OpenFile::watch_supply`).
    /// 2 = never more than two.
    pub parallel: usize,
    pub keep: usize,
    /// See [`DRY`]; tests use less.
    pub dry: std::time::Duration,
    /// How long a viewer stays short of bytes, with the connections it has, before it gets one more;
    /// and half the least time between two changes. 30 s; tests use less.
    pub step: std::time::Duration,
}

pub struct OpenFile {
    pub source: Arc<Source>,
    pub path: String,
    pub size: u64,
    pub index: Option<Arc<Entry>>,
    cfg: Arc<ReadaheadConfig>,
    segments: Mutex<BTreeMap<u64, Arc<Segment>>>,
    pub last_used: Mutex<Instant>,
    /// When someone last read this file for themselves (not background analysis): what counts
    /// as "a viewer" for the background jobs, which must not mistake their own reads for one.
    last_viewed: Mutex<Option<Instant>>,
    pub opened_at: Instant,
    /// The segment the reader asked for last: a running read stays within `window` of it.
    /// Where readers have been reading lately (segment, when): a player reads the start and
    /// often the end of a file (an index) as well as where it is playing, and each of those
    /// places keeps its own window.
    readers: Mutex<Vec<(u64, Instant)>>,
    /// Segments a running fetch is filling right now.
    filling: Mutex<std::collections::BTreeSet<u64>>,
    /// The end of the file (an mp4's moov, a mkv's cues), fetched with the first read in
    /// parallel, so a player seeking to the end and back never costs another request.
    tail: RwLock<Option<(u64, Bytes)>>,
    /// Since when a viewer has been waiting for bytes as they arrive (None: there are some to spare).
    /// With when they last asked.
    dry_since: Mutex<Option<(Instant, Instant)>>,
    /// More than one connection is reading ahead (see `boost`).
    boosted: AtomicBool,
    /// How many connections are reading ahead right now, where the next one starts, and when the
    /// count last changed.
    lanes: std::sync::atomic::AtomicUsize,
    lane_next: Mutex<Option<Arc<Mutex<u64>>>>,
    lanes_changed: Mutex<Option<Instant>>,
    /// The film's average bitrate (bytes a second) from the index, when known.
    bitrate: Option<f64>,
    /// A viewer started reading (the count for a known bitrate is decided once, then).
    sized: AtomicBool,
}

impl OpenFile {
    pub fn new(
        source: Arc<Source>,
        path: String,
        size: u64,
        index: Option<Arc<Entry>>,
        cfg: Arc<ReadaheadConfig>,
    ) -> Arc<Self> {
        let bitrate = index.as_ref().and_then(|e| {
            let ms = e.meta.duration_ms.filter(|&d| d >= 60_000)?;
            Some(size as f64 / (ms as f64 / 1000.0))
        });
        Self::with_bitrate(source, path, size, index, cfg, bitrate)
    }

    fn with_bitrate(
        source: Arc<Source>,
        path: String,
        size: u64,
        index: Option<Arc<Entry>>,
        cfg: Arc<ReadaheadConfig>,
        bitrate: Option<f64>,
    ) -> Arc<Self> {
        Arc::new(Self {
            source,
            path,
            size,
            index,
            cfg,
            segments: Mutex::new(BTreeMap::new()),
            last_used: Mutex::new(Instant::now()),
            last_viewed: Mutex::new(None),
            opened_at: Instant::now(),
            readers: Mutex::new(Vec::new()),
            filling: Mutex::new(std::collections::BTreeSet::new()),
            tail: RwLock::new(None),
            dry_since: Mutex::new(None),
            boosted: AtomicBool::new(false),
            lanes: std::sync::atomic::AtomicUsize::new(0),
            lane_next: Mutex::new(None),
            lanes_changed: Mutex::new(None),
            bitrate,
            sized: AtomicBool::new(false),
        })
    }

    /// Whether anyone but the background analysis read this file within `d`.
    pub fn viewed_within(&self, d: std::time::Duration) -> bool {
        self.last_viewed
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed() < d)
    }

    /// Keeps `data` (the file's last bytes, starting at `offset`) for reads of the end.
    pub fn set_tail(&self, offset: u64, data: Bytes) {
        if !data.is_empty() {
            *self.tail.write().unwrap() = Some((offset, data));
        }
    }

    /// Up to `max` bytes at `pos` when they are inside the kept tail.
    pub fn tail_slice(&self, pos: u64, max: u64) -> Option<Bytes> {
        let t = self.tail.read().unwrap();
        let (at, data) = t.as_ref()?;
        if pos < *at || pos >= at + data.len() as u64 {
            return None;
        }
        let rel = (pos - at) as usize;
        Some(data.slice(rel..(rel + max as usize).min(data.len())))
    }

    fn stride(&self) -> u64 {
        (STRIDE_BYTES / self.cfg.segment_bytes).clamp(1, MAX_STRIDE)
    }

    /// Segments fetched ahead of a reader: a stretch more for each connection taking turns.
    fn window(&self) -> u64 {
        if self.boosted.load(Ordering::Acquire) {
            let lanes = self.lanes.load(Ordering::Acquire).max(2) as u64;
            self.cfg.window + lanes * self.stride()
        } else {
            self.cfg.window
        }
    }

    /// The most connections this stream may use.
    fn max_lanes(&self) -> usize {
        self.cfg.parallel.clamp(1, MAX_LANES)
    }

    /// Connections this film needs: from its bitrate and what a connection to its source gives,
    /// at least two (it is only asked once one is not enough).
    fn lanes_wanted(&self) -> usize {
        let need = self
            .bitrate
            .map(|b| lanes_needed(b, conn_speed(self.source.name()), self.max_lanes()))
            .unwrap_or(2);
        need.clamp(2.min(self.max_lanes()), self.max_lanes())
    }

    /// Whether the source has room for another connection for this stream.
    fn room_for_more(&self) -> bool {
        self.cfg.parallel >= 2
            && self.source.kind() != tachyon_source::SourceKind::Local
            && !self.source.recently_busy()
            && self.source.free_connections() >= 3
    }

    /// Where the kept tail starts (the file's size when there is none).
    pub fn tail_start(&self) -> u64 {
        self.tail
            .read()
            .unwrap()
            .as_ref()
            .map(|(o, _)| *o)
            .unwrap_or(self.size)
    }

    pub fn segment_bytes(&self) -> u64 {
        self.cfg.segment_bytes
    }

    pub fn segment_count(&self) -> usize {
        self.segments.lock().unwrap().len()
    }

    /// Bytes not cached in the index at `offset`: where the next cached range starts.
    pub fn uncached_until(&self, offset: u64) -> u64 {
        self.index
            .as_ref()
            .and_then(|i| i.next_cached_after(offset))
            .unwrap_or(self.size)
    }

    /// The segment entry for `n`, created if needed (not fetched yet).
    fn entry(&self, n: u64) -> (Arc<Segment>, bool) {
        let mut segs = self.segments.lock().unwrap();
        if let Some(s) = segs.get(&n) {
            return (s.clone(), false);
        }
        let start = n * self.cfg.segment_bytes;
        let len = self.cfg.segment_bytes.min(self.size.saturating_sub(start));
        let seg = Segment::new(start, len);
        segs.insert(n, seg.clone());
        // Forget segments far behind or far ahead of where reading is now
        if segs.len() > self.cfg.keep {
            let lo = n.saturating_sub(2);
            let hi = n + self.window() + 2;
            // Stale: not near this segment, nor in any recent reader's window.
            let stale: Vec<u64> = segs
                .keys()
                .copied()
                .filter(|k| (*k < lo || *k > hi) && !self.wanted(*k))
                .collect();
            let excess = segs.len() - self.cfg.keep;
            for k in stale.into_iter().take(excess) {
                segs.remove(&k);
            }
        }
        (seg, true)
    }

    /// Segment `n` for a reader: fetched now, ahead of any queued prefetch.
    pub fn segment(self: &Arc<Self>, n: u64) -> Arc<Segment> {
        let (seg, _) = self.entry(n);
        // A running read is about to arrive here (it is filling the segment before): a new
        // request now would restart what the run is already doing, a slow source's whole
        // time to first byte again. Wait for the run to claim it; fetch it ourselves only if
        // the run ends without doing so.
        if n > 0 && !seg.is_claimed() && self.filling.lock().unwrap().contains(&(n - 1)) {
            let (this, waiting) = (self.clone(), seg.clone());
            tokio::spawn(async move {
                while !waiting.is_claimed() && this.filling.lock().unwrap().contains(&(n - 1)) {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                if waiting.claim() {
                    this.fetch(waiting, None).await;
                }
            });
            return seg;
        }
        if seg.claim() {
            let this = self.clone();
            let fetching = seg.clone();
            tokio::spawn(async move { this.fetch(fetching, None).await });
        }
        seg
    }

    /// Hands segment `n` a request that's already open (the first read of a file).
    /// For a request that runs to the end of the file: the same response carries
    /// on into the segments after the first (one request for the whole play, not one per 8 MB).
    pub fn adopt_open(self: &Arc<Self>, n: u64, body: RangeStream) {
        self.adopt_with(n, body, false)
    }

    #[allow(dead_code)]
    fn adopt_with(self: &Arc<Self>, n: u64, body: RangeStream, bounded: bool) {
        let (seg, _) = self.entry(n);
        if seg.claim() {
            let this = self.clone();
            tokio::spawn(async move { this.fetch(seg, Some((body, bounded))).await });
        }
    }

    /// A reader read segment `n`: move the reader that was reading near it, or add one.
    fn note_reader(&self, n: u64) {
        let now = Instant::now();
        let mut r = self.readers.lock().unwrap();
        r.retain(|(_, t)| now.duration_since(*t) < std::time::Duration::from_secs(60));
        let near = self.cfg.window + 2;
        match r
            .iter_mut()
            .find(|(at, _)| n + near >= *at && n <= *at + near)
        {
            Some(e) => *e = (n, now),
            None => {
                if r.len() >= 8 {
                    r.remove(0);
                }
                r.push((n, now));
            }
        }
    }

    /// Where the readers are, for a connection waiting to fetch up to segment `to`.
    fn reader_near(&self, to: u64) -> Near {
        let now = Instant::now();
        let recent: Vec<u64> = self
            .readers
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, t)| now.duration_since(*t) < std::time::Duration::from_secs(20))
            .map(|(at, _)| *at)
            .collect();
        if recent.is_empty() {
            Near::Idle
        } else if recent.iter().all(|&at| at > to + 2) {
            Near::Passed
        } else {
            Near::Behind
        }
    }

    /// Whether segment `n` is within the window ahead of (or just behind) any recent reader.
    fn wanted(&self, n: u64) -> bool {
        let now = Instant::now();
        self.readers.lock().unwrap().iter().any(|(at, t)| {
            now.duration_since(*t) < std::time::Duration::from_secs(60)
                && n + 2 >= *at
                && n <= at + self.window()
        })
    }

    fn fully_cached(&self, start: u64, end: u64) -> bool {
        let whole = end - start;
        self.index
            .as_ref()
            .and_then(|e| e.slice_at(start, whole))
            .map(|b| b.len() as u64 == whole)
            .unwrap_or(false)
    }

    /// Fetches segment `n` for a reader, and makes sure something is reading ahead of it.
    ///
    /// Reading ahead is one running fetch that carries on from segment to segment (see
    /// `fetch`), not a request per segment: when nothing is fetching, one starts at the first
    /// segment within the window that nobody has yet.
    pub fn ensure_window(self: &Arc<Self>, n: u64) {
        let now = Instant::now();
        *self.last_used.lock().unwrap() = now;
        if !tachyon_source::is_background() && !is_unwatched() {
            *self.last_viewed.lock().unwrap() = Some(now);
            self.watch_supply(n, now);
        }
        self.note_reader(n);
        let last = (self.size.saturating_sub(1)) / self.cfg.segment_bytes;
        if self.boosted.load(Ordering::Acquire) {
            // the two connections read ahead; only what the reader needs right now is asked for
            let start = n * self.cfg.segment_bytes;
            if n <= last
                && !self.fully_cached(start, (start + self.cfg.segment_bytes).min(self.size))
            {
                self.segment(n);
            }
            return;
        }
        let mut started = self
            .filling
            .lock()
            .unwrap()
            .range(n + 1..=n + self.cfg.window)
            .next()
            .is_some();
        for i in n..=(n + self.cfg.window).min(last) {
            let start = i * self.cfg.segment_bytes;
            let end = (start + self.cfg.segment_bytes).min(self.size);
            if self.fully_cached(start, end) {
                continue;
            }
            if i == n {
                let seg = self.segment(i);
                // The reader's own segment was already being fetched (or done): fine.
                let _ = seg;
                started = true;
                continue;
            }
            if started {
                break;
            }
            let (seg, _) = self.entry(i);
            if seg.claim() {
                let this = self.clone();
                tokio::spawn(async move { this.fetch(seg, None).await });
                break;
            }
        }
    }

    /// Decides how many connections read ahead for a viewer.
    ///
    /// A film whose bitrate is known and needs more than one connection gets what it needs as soon as a
    /// viewer starts reading. Otherwise a viewer who has been reading bytes as they arrive for `dry`
    /// gets two. After that the count only goes up, one at a time, when the viewer has still been short
    /// for `step` and the last change was at least twice that ago; it never drops while the viewer is
    /// reading (all of them end together when the viewer pauses or goes elsewhere). Changing it every
    /// few seconds made every stream slower than one connection.
    fn watch_supply(self: &Arc<Self>, n: u64, now: Instant) {
        // (once per start, and not again within twice the step of the last change: a player that
        // stops reading while its buffer is full must not open and close connections over and over)
        let settled = |now: Instant| {
            self.lanes_changed
                .lock()
                .unwrap()
                .is_none_or(|c| now.saturating_duration_since(c) >= self.cfg.step * 2)
        };
        // Only once the viewer's first bytes have come: opening them all together with the viewer's
        // own first request made that request wait (20 s for a second 4K stream).
        let got_some = || {
            self.segments
                .lock()
                .unwrap()
                .values()
                .any(|s| s.progress.borrow().1 == Status::Done)
        };
        if !self.sized.load(Ordering::Acquire)
            && got_some()
            && !self.sized.swap(true, Ordering::AcqRel)
            && settled(now)
            && self
                .bitrate
                .is_some_and(|b| lanes_needed(b, conn_speed(self.source.name()), MAX_LANES) >= 2)
            && self.room_for_more()
        {
            self.boost(n, self.lanes_wanted());
        }
        let arrived = self
            .segments
            .lock()
            .unwrap()
            .get(&n)
            .is_some_and(|s| s.progress.borrow().1 == Status::Done);
        let mut dry = self.dry_since.lock().unwrap();
        if arrived {
            *dry = None;
            return;
        }
        let since = match *dry {
            Some((since, asked)) if now.duration_since(asked) < RESTED => since,
            _ => now,
        };
        *dry = Some((since, now));
        let short = now.duration_since(since);
        if self.boosted.load(Ordering::Acquire) {
            if short < self.cfg.step
                || !settled(now)
                || self.lanes.load(Ordering::Acquire) >= self.max_lanes()
                || !self.room_for_more()
            {
                return;
            }
            *dry = None;
            drop(dry);
            self.add_lane();
            return;
        }
        if short < self.cfg.dry || !self.room_for_more() {
            return;
        }
        *dry = None;
        drop(dry);
        self.boost(n, self.lanes_wanted());
    }

    /// Connections that take turns: each fetches a stretch of the file (`stride`) while the others
    /// fetch the ones after it. For sources that limit the speed of each connection, like many WebDAV
    /// servers, to less than a Blu-ray remux needs. They end when the reader pauses or goes elsewhere.
    fn boost(self: &Arc<Self>, n: u64, count: usize) {
        if count < 2 || self.boosted.swap(true, Ordering::AcqRel) {
            return;
        }
        // The running read carries on up to the first stretch, and stops there.
        let at = self
            .filling
            .lock()
            .unwrap()
            .range(n..=n + self.cfg.window)
            .next_back()
            .copied()
            .unwrap_or(n);
        tracing::info!(
            path = %self.path,
            connections = count,
            bitrate_mbps = self.bitrate.map(|b| (b * 8.0 / 1e6).round() as u64),
            "one connection is too slow for this; reading ahead over more"
        );
        let next = Arc::new(Mutex::new(at + (self.stride() / 2).max(1)));
        *self.lane_next.lock().unwrap() = Some(next.clone());
        *self.lanes_changed.lock().unwrap() = Some(Instant::now());
        // one after another, a second apart: a source answers a burst of new requests slowly
        for i in 0..count {
            self.spawn_lane(next.clone(), std::time::Duration::from_secs(i as u64));
        }
    }

    /// One more connection for a stream that is still short with the ones it has.
    fn add_lane(self: &Arc<Self>) {
        let Some(next) = self.lane_next.lock().unwrap().clone() else {
            return;
        };
        if !self.boosted.load(Ordering::Acquire) {
            return;
        }
        *self.lanes_changed.lock().unwrap() = Some(Instant::now());
        let count = self.lanes.load(Ordering::Acquire) + 1;
        tracing::info!(path = %self.path, connections = count, "still short of bytes; one more connection");
        self.spawn_lane(next, std::time::Duration::ZERO);
    }

    fn spawn_lane(self: &Arc<Self>, next: Arc<Mutex<u64>>, after: std::time::Duration) {
        self.lanes.fetch_add(1, Ordering::AcqRel);
        let this = self.clone();
        tokio::spawn(async move {
            if !after.is_zero() {
                tokio::time::sleep(after).await;
            }
            this.clone().lane(next).await;
            if this.lanes.fetch_sub(1, Ordering::AcqRel) == 1 {
                *this.lane_next.lock().unwrap() = None;
                this.boosted.store(false, Ordering::Release);
                // after a pause or a seek, the next read decides again from the start
                this.sized.store(false, Ordering::Release);
            }
        });
    }

    async fn lane(self: Arc<Self>, next: Arc<Mutex<u64>>) {
        let last = (self.size.saturating_sub(1)) / self.cfg.segment_bytes;
        loop {
            let from = {
                let mut n = next.lock().unwrap();
                let from = *n;
                *n += self.stride();
                from
            };
            if from > last {
                return;
            }
            // Wait until the whole stretch is within the window ahead of the reader. A connection
            // that got ahead waits its turn instead of ending: ending and opening again is exactly
            // the churn that made every stream slower. It ends when the reader stops reading
            // (paused, or gone) or has gone somewhere else for a while.
            let to = (from + self.stride() - 1).min(last);
            let waited = Instant::now();
            let mut passed = false;
            while !self.wanted(to) {
                match self.reader_near(to) {
                    Near::Idle => return,
                    Near::Passed => {
                        passed = true;
                        break;
                    }
                    Near::Behind => {}
                }
                if waited.elapsed() > std::time::Duration::from_secs(120) {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            if passed {
                continue;
            }
            // what nobody has yet, in runs that one request can fetch
            let mut runs: Vec<Vec<Arc<Segment>>> = vec![vec![]];
            for i in from..=(from + self.stride() - 1).min(last) {
                let start = i * self.cfg.segment_bytes;
                let end = (start + self.cfg.segment_bytes).min(self.size);
                let seg = (!self.fully_cached(start, end)).then(|| self.entry(i).0);
                match seg.filter(|s| s.claim()) {
                    Some(s) => runs.last_mut().expect("never empty").push(s),
                    None => runs.push(vec![]),
                }
            }
            let mut ok = true;
            for run in runs.into_iter().filter(|r| !r.is_empty()) {
                if ok {
                    ok = self.fetch_run(run).await;
                } else {
                    run.into_iter().for_each(|s| self.give_back(s));
                }
            }
            if !ok {
                return;
            }
        }
    }

    /// Fills claimed segments that follow each other, with one request for all of them. False when
    /// it stopped early (the reader went elsewhere, or the source failed).
    async fn fetch_run(self: &Arc<Self>, run: Vec<Arc<Segment>>) -> bool {
        let end = run.last().map_or(0, |s| s.start + s.len - 1);
        let mut body: Option<RangeStream> = None;
        // what this connection gave once it was sending: bytes, and since when
        let mut sent: (u64, Option<Instant>) = (0, None);
        let mut rest = Bytes::new();
        let mut run = run.into_iter();
        while let Some(seg) = run.next() {
            let n = seg.start / self.cfg.segment_bytes;
            let mut failed = !self.wanted(n);
            let me = self.clone();
            self.filling.lock().unwrap().insert(n);
            let _filling = scopeguard(move || {
                me.filling.lock().unwrap().remove(&n);
            });
            let mut attempts = 0;
            while !failed && seg.filled() < seg.len {
                if !rest.is_empty() {
                    let take = rest.split_to(rest.len().min((seg.len - seg.filled()) as usize));
                    seg.append(&take);
                    continue;
                }
                let got = match body.as_mut() {
                    Some(b) => match tokio::time::timeout(STALL, b.next()).await {
                        Ok(Some(Ok(c))) => Some(c),
                        _ => None, // quiet, broken or ended early: ask again from here
                    },
                    None => {
                        let from = seg.start + seg.filled();
                        body = self.source.stream(&self.path, from, Some(end)).await.ok();
                        if body.is_some() {
                            continue;
                        }
                        None
                    }
                };
                match got {
                    Some(c) => {
                        sent.1.get_or_insert_with(Instant::now);
                        sent.0 += c.len() as u64;
                        rest = c
                    }
                    None => {
                        body = None;
                        attempts += 1;
                        failed = attempts >= 3;
                    }
                }
            }
            if failed {
                self.give_back(seg);
                run.for_each(|s| self.give_back(s));
                return false;
            }
            seg.finish(Status::Done);
        }
        if let Some(t) = sent.1 {
            learn_speed(self.source.name(), sent.0, t.elapsed().as_secs_f64());
        }
        true
    }

    /// A claimed segment that will not be filled after all: forgotten, so the next reader asks for it
    /// anew, or fetched the ordinary way when somebody is already waiting for it.
    fn give_back(self: &Arc<Self>, seg: Arc<Segment>) {
        let mut segs = self.segments.lock().unwrap();
        let n = seg.start / self.cfg.segment_bytes;
        let ours = segs.get(&n).is_some_and(|s| Arc::ptr_eq(s, &seg));
        // the map's and this one: nobody else holds it (they get it from the map, under this lock)
        if Arc::strong_count(&seg) <= 1 + usize::from(ours) {
            if ours {
                segs.remove(&n);
            }
            return;
        }
        drop(segs);
        let this = self.clone();
        tokio::spawn(async move { this.fetch(seg, None).await });
    }

    /// Starts reading at `offset` before anyone asks (opening a file whose start is cached).
    pub fn warm_from(self: &Arc<Self>, offset: u64) {
        let n = offset / self.cfg.segment_bytes;
        if n <= (self.size.saturating_sub(1)) / self.cfg.segment_bytes {
            self.segment(n);
        }
    }

    /// Fills `seg` from the source, then keeps reading the same response into the segments that
    /// follow while they are within the window ahead of the reader.
    ///
    /// One long read instead of one request per segment: many sources (debrid WebDAV bridges
    /// especially) take ten seconds or more to answer each new request but then send quickly,
    /// so asking again for every few megabytes made playback crawl. Players and Plex read this
    /// way too. A segment someone else is already fetching ends the run.
    async fn fetch(self: Arc<Self>, seg: Arc<Segment>, opened: Option<(RangeStream, bool)>) {
        let me = self.clone();
        let current = Arc::new(std::sync::atomic::AtomicU64::new(
            seg.start / self.cfg.segment_bytes,
        ));
        let cur = current.clone();
        self.filling
            .lock()
            .unwrap()
            .insert(current.load(std::sync::atomic::Ordering::Relaxed));
        let _filling = scopeguard(move || {
            me.filling
                .lock()
                .unwrap()
                .remove(&cur.load(std::sync::atomic::Ordering::Relaxed));
        });
        let last = (self.size.saturating_sub(1)) / self.cfg.segment_bytes;
        let mut seg = seg;
        // An adopted first request only covers the first segment.
        let mut bounded = opened.as_ref().is_some_and(|(_, b)| *b);
        let mut body: Option<RangeStream> = opened.map(|(b, _)| b);
        let mut leftover = Bytes::new();
        loop {
            let mut attempts = 0;
            let mut stalls = 0;
            while seg.filled() < seg.len {
                // Nobody holds this segment any more (evicted, file closed): stop
                if Arc::strong_count(&seg) <= 1 {
                    return;
                }
                if !leftover.is_empty() {
                    let take =
                        leftover.split_to(leftover.len().min((seg.len - seg.filled()) as usize));
                    seg.append(&take);
                    continue;
                }
                if body.is_none() {
                    let from = seg.start + seg.filled();
                    match self.source.stream(&self.path, from, None).await {
                        Ok(b) => {
                            body = Some(b);
                            bounded = false;
                        }
                        Err(e) => {
                            attempts += 1;
                            if attempts >= 3
                                || matches!(e, tachyon_source::SourceError::NotFound(_))
                            {
                                seg.finish(Status::Failed(e.to_string()));
                                return;
                            }
                            continue;
                        }
                    }
                }
                let next =
                    tokio::time::timeout(STALL, body.as_mut().expect("opened above").next()).await;
                let Ok(next) = next else {
                    // The source stopped sending mid-response without closing it (a friend's
                    // WebDAV sat silent for a minute while the player ran dry): ask again from
                    // here instead of waiting for it to give up.
                    stalls += 1;
                    tracing::warn!(path = %self.path, at = seg.start + seg.filled(), stalls, "source went quiet mid-read; asking again");
                    body = None;
                    if stalls > 6 {
                        seg.finish(Status::Failed("the source stopped sending".into()));
                        return;
                    }
                    continue;
                };
                match next {
                    Some(Ok(mut c)) => {
                        let room = (seg.len - seg.filled()) as usize;
                        if c.len() > room {
                            leftover = c.split_off(room);
                        }
                        seg.append(&c);
                    }
                    Some(Err(e)) => {
                        body = None;
                        attempts += 1;
                        if attempts >= 3 {
                            seg.finish(Status::Failed(e.to_string()));
                            return;
                        }
                    }
                    None => {
                        // The response ended (a bounded first read, or the source closed it early):
                        // ask for the rest.
                        body = None;
                        if !bounded {
                            attempts += 1;
                            if attempts >= 3 {
                                seg.finish(Status::Done);
                                return;
                            }
                        }
                    }
                }
            }
            seg.finish(Status::Done);
            // Carry on into the next segment, while it is within the window ahead of the reader.
            let next = seg.start / self.cfg.segment_bytes + 1;
            if next > last {
                return;
            }
            // Only while some reader will want it (a seek elsewhere leaves this run without one).
            let waited = Instant::now();
            while !self.wanted(next) {
                if waited.elapsed() > std::time::Duration::from_secs(20)
                    || Arc::strong_count(&seg) <= 1
                {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            let nstart = next * self.cfg.segment_bytes;
            let nend = (nstart + self.cfg.segment_bytes).min(self.size);
            if self.fully_cached(nstart, nend) {
                return;
            }
            let (nseg, _) = self.entry(next);
            if !nseg.claim() {
                return;
            }
            if bounded {
                body = None;
            }
            {
                let mut f = self.filling.lock().unwrap();
                f.remove(&current.load(std::sync::atomic::Ordering::Relaxed));
                f.insert(next);
            }
            current.store(next, std::sync::atomic::Ordering::Relaxed);
            seg = nseg;
        }
    }
}

/// Runs `f` when dropped (a fetch ending in any way, including being cancelled).
fn scopeguard<F: FnOnce()>(f: F) -> impl Drop {
    struct Guard<F: FnOnce()>(Option<F>);
    impl<F: FnOnce()> Drop for Guard<F> {
        fn drop(&mut self) {
            if let Some(f) = self.0.take() {
                f();
            }
        }
    }
    Guard(Some(f))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tachyon_source::{SourceConfig, SourceKind};

    fn local_source(dir: &std::path::Path) -> Arc<Source> {
        Arc::new(
            Source::new(SourceConfig {
                name: "l".into(),
                kind: SourceKind::Local,
                base_url: String::new(),
                root: Some(dir.into()),
                user: None,
                password: None,
                max_connections: 4,
                start_chunk_seconds: None,
                slow_ms: None,
                link_cache_secs: None,
                requests_per_minute: None,
            })
            .unwrap(),
        )
    }

    #[tokio::test]
    async fn reads_across_segments_and_prefetches_ahead() {
        let dir = std::env::temp_dir().join(format!("tachyon-ra-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let data: Vec<u8> = (0..1_000_000u32).map(|i| (i % 253) as u8).collect();
        std::fs::write(dir.join("f.bin"), &data).unwrap();
        let cfg = Arc::new(ReadaheadConfig {
            segment_bytes: 100_000,
            window: 3,
            parallel: 2,
            keep: 8,
            dry: DRY,
            step: STEP,
        });
        let f = OpenFile::new(
            local_source(&dir),
            "f.bin".into(),
            data.len() as u64,
            None,
            cfg,
        );
        let mut got = Vec::new();
        let mut pos = 250_000u64;
        while pos < 650_000 {
            let n = pos / 100_000;
            f.ensure_window(n);
            let seg = f.segment(n);
            let b = seg.read(pos - seg.start, 650_000 - pos).await.unwrap();
            assert!(!b.is_empty());
            pos += b.len() as u64;
            got.extend_from_slice(&b);
        }
        assert_eq!(&got[..], &data[250_000..650_000]);
        // Segments past the read are already loading
        assert!(f.segment_count() >= 7, "segments = {}", f.segment_count());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn background_reads_do_not_make_a_viewer() {
        let dir = std::env::temp_dir().join(format!("tachyon-ra-bg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f.bin"), vec![7u8; 50_000]).unwrap();
        let cfg = Arc::new(ReadaheadConfig {
            segment_bytes: 10_000,
            window: 1,
            parallel: 1,
            keep: 4,
            dry: DRY,
            step: STEP,
        });
        let f = OpenFile::new(local_source(&dir), "f.bin".into(), 50_000, None, cfg);
        let d = std::time::Duration::from_secs(120);
        assert!(!f.viewed_within(d));
        // the analysis reading it (as /stream?bg=1 does) is not someone watching
        tachyon_source::background(async { f.ensure_window(0) }).await;
        assert!(!f.viewed_within(d));
        assert!(
            f.last_used.lock().unwrap().elapsed() < d,
            "still counts as used"
        );
        // the health canary's test play is not a person either
        unwatched(true, async { f.ensure_window(0) }).await;
        assert!(!f.viewed_within(d));
        // a person reading it is
        unwatched(false, async { f.ensure_window(1) }).await;
        assert!(f.viewed_within(d));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn a_missing_file_fails_the_read_instead_of_hanging() {
        let dir = std::env::temp_dir();
        let cfg = Arc::new(ReadaheadConfig {
            segment_bytes: 1000,
            window: 0,
            parallel: 1,
            keep: 4,
            dry: DRY,
            step: STEP,
        });
        let f = OpenFile::new(
            local_source(&dir),
            "definitely-missing.bin".into(),
            5000,
            None,
            cfg,
        );
        let seg = f.segment(0);
        assert!(seg.read(0, 10).await.is_err());
    }

    /// A source that answers every new request slowly but sends fast, like a debrid WebDAV
    /// bridge: reading straight through must not ask again for every segment.
    #[tokio::test]
    async fn a_straight_read_is_one_request_not_one_per_segment() {
        use axum::{extract::State, http::HeaderMap, routing::get, Router};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let data: Arc<Vec<u8>> = Arc::new((0..2_000_000u32).map(|i| (i % 251) as u8).collect());
        let hits = Arc::new(AtomicUsize::new(0));
        async fn serve(
            State((data, hits)): State<(Arc<Vec<u8>>, Arc<AtomicUsize>)>,
            h: HeaderMap,
        ) -> axum::response::Response {
            hits.fetch_add(1, Ordering::SeqCst);
            let r = h
                .get("range")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("bytes=0-")
                .trim_start_matches("bytes=")
                .to_string();
            let (a, b) = r.split_once('-').unwrap();
            let a: usize = a.parse().unwrap();
            let b: usize = if b.is_empty() {
                data.len() - 1
            } else {
                b.parse::<usize>().unwrap().min(data.len() - 1)
            };
            axum::response::Response::builder()
                .status(206)
                .header("content-range", format!("bytes {a}-{b}/{}", data.len()))
                .body(axum::body::Body::from(data[a..=b].to_vec()))
                .unwrap()
        }
        let app = Router::new()
            .route("/f.bin", get(serve))
            .with_state((data.clone(), hits.clone()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let src = Arc::new(
            Source::new(SourceConfig {
                name: "h".into(),
                kind: SourceKind::Http,
                base_url: format!("http://127.0.0.1:{port}"),
                root: None,
                user: None,
                password: None,
                max_connections: 4,
                start_chunk_seconds: None,
                slow_ms: None,
                link_cache_secs: None,
                requests_per_minute: None,
            })
            .unwrap(),
        );
        let cfg = Arc::new(ReadaheadConfig {
            segment_bytes: 100_000,
            window: 4,
            parallel: 1,
            keep: 12,
            dry: DRY,
            step: STEP,
        });
        let f = OpenFile::new(src, "f.bin".into(), data.len() as u64, None, cfg);
        let mut got = Vec::new();
        let mut pos = 0u64;
        while pos < 1_000_000 {
            let n = pos / 100_000;
            f.ensure_window(n);
            let seg = f.segment(n);
            let b = seg.read(pos - seg.start, 1_000_000 - pos).await.unwrap();
            pos += b.len() as u64;
            got.extend_from_slice(&b);
        }
        assert_eq!(&got[..], &data[..1_000_000]);
        let n = hits.load(Ordering::SeqCst);
        assert!(n <= 3, "ten segments read in a row took {n} requests");
    }

    /// Serves each connection slowly, after a pause, and counts how many run at once.
    async fn slow_source(data: Arc<Vec<u8>>) -> (Arc<Source>, Arc<std::sync::atomic::AtomicUsize>) {
        use axum::{extract::State, http::HeaderMap, routing::get, Router};
        use std::sync::atomic::AtomicUsize;
        type S = (Arc<Vec<u8>>, Arc<AtomicUsize>, Arc<AtomicUsize>);
        async fn serve(
            State((data, now, most)): State<S>,
            h: HeaderMap,
        ) -> axum::response::Response {
            let r = h.get("range").unwrap().to_str().unwrap().to_owned();
            let (a, b) = r.trim_start_matches("bytes=").split_once('-').unwrap();
            let a: usize = a.parse().unwrap();
            let b = b.parse::<usize>().unwrap_or(usize::MAX).min(data.len() - 1);
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            struct Open(Arc<AtomicUsize>);
            impl Drop for Open {
                fn drop(&mut self) {
                    self.0.fetch_sub(1, Ordering::SeqCst);
                }
            }
            most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            let open = Open(now);
            let (total, whole) = (data.len(), data.clone());
            let body = futures::stream::unfold((a, open), move |(at, open)| {
                let data = whole.clone();
                async move {
                    if at > b {
                        return None;
                    }
                    // 10 KB every 10 ms: about 1 MB/s for each connection
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    let to = (at + 10_000).min(b + 1);
                    let c = Bytes::copy_from_slice(&data[at..to]);
                    Some((Ok::<_, std::io::Error>(c), (to, open)))
                }
            });
            axum::response::Response::builder()
                .status(206)
                .header("content-range", format!("bytes {a}-{b}/{total}"))
                .body(axum::body::Body::from_stream(body))
                .unwrap()
        }
        let most = Arc::new(AtomicUsize::new(0));
        let app = Router::new().route("/f.bin", get(serve)).with_state((
            data,
            Arc::new(AtomicUsize::new(0)),
            most.clone(),
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let src = Source::new(SourceConfig {
            name: "h".into(),
            kind: SourceKind::Http,
            base_url: format!("http://127.0.0.1:{port}"),
            root: None,
            user: None,
            password: None,
            max_connections: 8,
            start_chunk_seconds: None,
            slow_ms: None,
            link_cache_secs: None,
            requests_per_minute: None,
        });
        (Arc::new(src.unwrap()), most)
    }

    async fn read_through(f: &Arc<OpenFile>, mut pos: u64, end: u64) -> Vec<u8> {
        let mut got = Vec::new();
        while pos < end {
            let n = pos / f.segment_bytes();
            f.ensure_window(n);
            let seg = f.segment(n);
            let b = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                seg.read(pos - seg.start, end - pos),
            )
            .await
            .expect("a read never hangs")
            .unwrap();
            assert!(!b.is_empty());
            pos += b.len() as u64;
            got.extend_from_slice(&b);
        }
        got
    }

    fn open(src: Arc<Source>, size: usize, parallel: usize) -> Arc<OpenFile> {
        let cfg = Arc::new(ReadaheadConfig {
            segment_bytes: 100_000,
            window: 4,
            parallel,
            keep: 8,
            dry: std::time::Duration::from_millis(300),
            step: std::time::Duration::from_millis(600),
        });
        OpenFile::new(src, "f.bin".into(), size as u64, None, cfg)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_viewer_who_runs_dry_gets_a_second_connection_and_the_same_bytes() {
        let data: Arc<Vec<u8>> = Arc::new((0..5_000_000u32).map(|i| (i % 251) as u8).collect());
        let (src, most) = slow_source(data.clone()).await;
        let f = open(src.clone(), data.len(), 1);
        let t = Instant::now();
        assert!(read_through(&f, 0, 5_000_000).await == data[..]);
        let one = t.elapsed();
        assert_eq!(
            most.load(Ordering::SeqCst),
            1,
            "parallel_per_stream = 1 stays at one"
        );

        let f = open(src, data.len(), 2);
        let t = Instant::now();
        assert!(read_through(&f, 0, 5_000_000).await == data[..]);
        let two = t.elapsed();
        // the read that was running finishes its stretch while the two start
        assert!((2..=3).contains(&most.load(Ordering::SeqCst)));
        assert!(
            two.as_secs_f64() < one.as_secs_f64() * 0.75,
            "{one:?} with one, {two:?} with two"
        );
        // it ends by itself at the end of the file
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert!(!f.boosted.load(Ordering::Relaxed));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn seeking_away_and_back_while_two_connections_read_never_hangs() {
        let data: Arc<Vec<u8>> = Arc::new((0..9_000_000u32).map(|i| (i % 241) as u8).collect());
        let (src, _) = slow_source(data.clone()).await;
        let f = open(src, data.len(), 2);
        assert!(read_through(&f, 0, 1_500_000).await == data[..1_500_000]);
        assert!(f.boosted.load(Ordering::Relaxed));
        for at in [7_000_000u64, 2_300_000, 8_800_000, 3_100_000, 1_400_000] {
            let end = at + 200_000;
            assert!(read_through(&f, at, end).await == data[at as usize..end as usize]);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn background_reads_never_get_a_second_connection() {
        let data: Arc<Vec<u8>> = Arc::new(vec![3u8; 2_000_000]);
        let (src, most) = slow_source(data.clone()).await;
        let f = open(src, data.len(), 2);
        tachyon_source::background(read_through(&f, 0, 2_000_000)).await;
        assert_eq!(most.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_pause_is_not_running_dry() {
        let data: Arc<Vec<u8>> = Arc::new(vec![5u8; 5_000_000]);
        let (src, _) = slow_source(data.clone()).await;
        let f = open(src, data.len(), 2);
        let t = Instant::now();
        let at = |ms: u64| t + std::time::Duration::from_millis(ms);
        f.watch_supply(0, at(0));
        // paused for a minute, then a read: that is not a minute of waiting
        f.watch_supply(0, at(60_000));
        assert!(!f.boosted.load(Ordering::Relaxed));
        // waiting all along is
        f.watch_supply(0, at(60_400));
        assert!(f.boosted.load(Ordering::Relaxed));
    }

    #[test]
    fn connections_follow_the_films_bitrate() {
        let mb = 1_000_000.0;
        // a 1080p Blu-ray remux (30 Mbit/s) over a 2.9 MB/s connection: two
        assert_eq!(lanes_needed(30.0 * mb / 8.0, 2.9 * mb, 4), 2);
        // a 4K remux (80 Mbit/s): as many as allowed, never more
        assert_eq!(lanes_needed(80.0 * mb / 8.0, 2.9 * mb, 4), 4);
        assert_eq!(lanes_needed(80.0 * mb / 8.0, 2.9 * mb, 2), 2);
        // an ordinary file (8 Mbit/s): one
        assert_eq!(lanes_needed(8.0 * mb / 8.0, 2.9 * mb, 4), 1);
        assert_eq!(lanes_needed(0.0, 2.9 * mb, 4), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_viewer_still_short_gets_one_more_at_a_time_up_to_the_limit() {
        let data: Arc<Vec<u8>> = Arc::new((0..16_000_000u32).map(|i| (i % 239) as u8).collect());
        let (src, most) = slow_source(data.clone()).await;
        let f = open(src.clone(), data.len(), 2);
        let t = Instant::now();
        assert!(read_through(&f, 0, 16_000_000).await == data[..]);
        let two = t.elapsed();
        assert!(
            most.load(Ordering::SeqCst) <= 3,
            "parallel_per_stream = 2 stays at two"
        );

        let (src, most) = slow_source(data.clone()).await;
        let f = open(src, data.len(), 4);
        let t = Instant::now();
        let mut seen = 0;
        let mut pos = 0u64;
        let end = 16_000_000u64;
        while pos < end {
            let n = pos / f.segment_bytes();
            f.ensure_window(n);
            let seg = f.segment(n);
            let b = seg.read(pos - seg.start, end - pos).await.unwrap();
            pos += b.len() as u64;
            seen = seen.max(f.lanes.load(Ordering::SeqCst));
            assert!(f.lanes.load(Ordering::SeqCst) <= MAX_LANES);
        }
        let four = t.elapsed();
        assert!(seen >= 3, "it asked for more than two ({seen})");
        // the running read plus at most four that take turns
        assert!(most.load(Ordering::SeqCst) <= MAX_LANES + 1);
        assert!(four < two, "{four:?} with up to four, {two:?} with two");
    }

    #[tokio::test]
    async fn the_count_never_changes_faster_than_twice_the_step() {
        let data: Arc<Vec<u8>> = Arc::new(vec![5u8; 5_000_000]);
        let (src, _) = slow_source(data.clone()).await;
        let f = open(src, data.len(), 4);
        let t = Instant::now();
        let at = |ms: u64| t + std::time::Duration::from_millis(ms);
        f.watch_supply(0, at(0));
        f.watch_supply(0, at(400));
        assert!(f.boosted.load(Ordering::Relaxed));
        let lanes = f.lanes.load(Ordering::Relaxed);
        let changed = f.lanes_changed.lock().unwrap().unwrap();
        // short all along, but less than twice the step since the last change: no change
        f.watch_supply(0, changed + std::time::Duration::from_millis(700));
        assert_eq!(f.lanes.load(Ordering::Relaxed), lanes);
        assert_eq!(f.lanes_changed.lock().unwrap().unwrap(), changed);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_big_film_read_from_the_middle_gets_its_connections_at_once_and_its_bytes() {
        let data: Arc<Vec<u8>> = Arc::new((0..12_000_000u32).map(|i| (i % 233) as u8).collect());
        let (src, most) = slow_source(data.clone()).await;
        let cfg = Arc::new(ReadaheadConfig {
            segment_bytes: 100_000,
            window: 4,
            parallel: 4,
            keep: 8,
            dry: std::time::Duration::from_millis(300),
            step: std::time::Duration::from_millis(600),
        });
        // needs about 3 MB/s; each connection gives about 1
        let f = OpenFile::with_bitrate(
            src,
            "f.bin".into(),
            data.len() as u64,
            None,
            cfg,
            Some(2_000_000.0),
        );
        let got = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            read_through(&f, 6_000_000, 12_000_000),
        )
        .await
        .expect("the read finishes");
        assert!(got == data[6_000_000..]);
        assert!(most.load(Ordering::SeqCst) >= 3);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn connections_that_get_ahead_of_the_viewer_wait_instead_of_ending() {
        let data: Arc<Vec<u8>> = Arc::new((0..9_000_000u32).map(|i| (i % 229) as u8).collect());
        let (src, _) = slow_source(data.clone()).await;
        let cfg = Arc::new(ReadaheadConfig {
            segment_bytes: 100_000,
            window: 4,
            parallel: 4,
            keep: 8,
            dry: std::time::Duration::from_millis(300),
            step: std::time::Duration::from_secs(60),
        });
        let f = OpenFile::with_bitrate(
            src,
            "f.bin".into(),
            data.len() as u64,
            None,
            cfg,
            Some(2_000_000.0),
        );
        // a viewer slower than the connections: about 1.5 MB/s against about 2
        let (mut pos, end) = (0u64, 8_000_000u64);
        let mut fewest = usize::MAX;
        while pos < end {
            let n = pos / f.segment_bytes();
            f.ensure_window(n);
            let seg = f.segment(n);
            let b = seg.read(pos - seg.start, 100_000).await.unwrap();
            assert!(b[..] == data[pos as usize..pos as usize + b.len()]);
            pos += b.len() as u64;
            // (near the end they finish the file and end, as they should)
            if (1_000_000..6_000_000).contains(&pos) {
                fewest = fewest.min(f.lanes.load(Ordering::SeqCst));
            }
            tokio::time::sleep(std::time::Duration::from_millis(66)).await;
        }
        assert!(
            fewest >= 2,
            "a connection ended while the viewer was reading ({fewest} left)"
        );
    }
}
