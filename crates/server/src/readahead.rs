//! Read-ahead: each open file is cut into segments (8 MB by default), each
//! fetched with one range request and handed to readers as its bytes arrive.
//! Reading segment N starts N+1..N+window in parallel, a few connections per
//! stream, so a source that takes seconds to answer each request pays that
//! wait once per segment, ahead of the player, instead of on every read.

use crate::fairshare::{self, Demand, SourceShare};
use bytes::Bytes;
use futures::StreamExt;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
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
/// A viewer who asked for nothing this long was paused or had enough, not waiting.
const RESTED: std::time::Duration = std::time::Duration::from_secs(3);

/// What each of two connections fetches at a time. Long, because a source that needs one may take
/// five seconds to answer each request.
const STRIDE_BYTES: u64 = 64 << 20;
const MAX_STRIDE: u64 = 8;

/// A viewer who asked for nothing this long has paused (or has a full buffer): its extra connections go back.
const PAUSED: std::time::Duration = std::time::Duration::from_secs(8);
/// How often the read-ahead of a file looks at what it needs and what it may have.
const TICK: std::time::Duration = std::time::Duration::from_millis(500);

static NEXT_FILE_ID: AtomicU64 = AtomicU64::new(1);

/// The connections reading a file ahead (see `OpenFile::boost`): the work they share and the
/// number they may be.
struct Crew {
    /// The next stretch (in segments) nobody has taken.
    next: Mutex<u64>,
    /// Stretches a connection gave up when it was told to come down: taken before new ones.
    redo: Mutex<Vec<(u64, u64)>>,
    /// Connections running, one bit each.
    active: AtomicU64,
    /// How many may run: connection `i` runs only while `i < grant`.
    grant: AtomicUsize,
    /// Everything ends: the source failed, or the share fell to one connection.
    stop: AtomicBool,
}

impl Crew {
    fn over(&self, idx: usize) -> bool {
        self.stop.load(Ordering::Acquire) || idx >= self.grant.load(Ordering::Acquire)
    }

    fn running(&self) -> usize {
        self.active.load(Ordering::Acquire).count_ones() as usize
    }

    fn has_work(&self, last: u64) -> bool {
        !self.redo.lock().unwrap().is_empty() || *self.next.lock().unwrap() <= last
    }

    /// The next stretch (first and last segment) to fetch.
    fn take(&self, stride: u64, last: u64) -> Option<(u64, u64)> {
        if let Some(r) = self.redo.lock().unwrap().pop() {
            return Some(r);
        }
        let mut n = self.next.lock().unwrap();
        let from = *n;
        if from > last {
            return None;
        }
        *n += stride;
        Some((from, (from + stride - 1).min(last)))
    }
}

/// How a run of segments ended.
#[derive(PartialEq)]
enum RunEnd {
    Done,
    /// Told to come down: the rest was handed back.
    Released,
    /// The reader went elsewhere.
    Left,
    /// The source failed.
    Failed,
}

/// Bytes a connection delivered and the time spent waiting for them: its speed, told to the source's share.
#[derive(Default)]
struct Meter {
    bytes: u64,
    secs: f64,
}

impl Meter {
    fn add(&mut self, bytes: usize, waited: std::time::Duration) {
        self.bytes += bytes as u64;
        self.secs += waited.as_secs_f64();
    }

    fn flush(&mut self, share: &SourceShare, source: &Source) {
        if source.kind() != tachyon_source::SourceKind::Local {
            share.record_speed(self.bytes, self.secs);
        }
        *self = Self::default();
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Status {
    Loading,
    Done,
    Failed(String),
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
    /// Connections one stream may use at once. Reading ahead is one running read per file; with 2
    /// or more here, a viewer who runs dry on it gets a second one (see `OpenFile::boost`).
    pub parallel: usize,
    pub keep: usize,
    /// See [`DRY`]; tests use less.
    pub dry: std::time::Duration,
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
    /// Several connections are reading ahead (see `boost`).
    boosted: AtomicBool,
    id: u64,
    /// This file's source's meeting point for read-ahead (speed of a connection, who shares them).
    share: Arc<SourceShare>,
    /// How many connections read ahead now (at least two while `boosted`): sizes the window.
    lanes: AtomicUsize,
    /// The segment the reader read last.
    last_n: AtomicU64,
    /// Where the viewer's reading has been lately (when, byte position): its speed is the film's bitrate.
    pace: Mutex<VecDeque<(Instant, u64)>>,
}

impl OpenFile {
    pub fn new(
        source: Arc<Source>,
        path: String,
        size: u64,
        index: Option<Arc<Entry>>,
        cfg: Arc<ReadaheadConfig>,
    ) -> Arc<Self> {
        let name = source.name().to_string();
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
            id: NEXT_FILE_ID.fetch_add(1, Ordering::Relaxed),
            share: fairshare::share_for(&name),
            lanes: AtomicUsize::new(2),
            last_n: AtomicU64::new(0),
            pace: Mutex::new(VecDeque::new()),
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

    /// Segments fetched ahead of a reader: more while several connections take turns.
    fn window(&self) -> u64 {
        if self.boosted.load(Ordering::Acquire) {
            self.cfg.window + self.lanes.load(Ordering::Acquire).max(2) as u64 * self.stride()
        } else {
            self.cfg.window
        }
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
            self.last_n.store(n, Ordering::Relaxed);
            self.note_pace(n, now);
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

    /// Notices a viewer who has been reading bytes as they arrive for a while: the one connection gives
    /// less than the film needs.
    fn watch_supply(self: &Arc<Self>, n: u64, now: Instant) {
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
        if now.duration_since(since) < self.cfg.dry
            || self.cfg.parallel < 2
            || self.source.kind() == tachyon_source::SourceKind::Local
            || self.source.recently_busy()
            || self.source.free_connections() < 3
        {
            return;
        }
        *dry = None;
        drop(dry);
        self.boost(n);
    }

    /// The speed the viewer takes bytes at, from where it has read over the last half minute.
    fn note_pace(&self, n: u64, now: Instant) {
        let pos = n * self.cfg.segment_bytes;
        let mut p = self.pace.lock().unwrap();
        match p.back() {
            // a seek backwards: that history says nothing about this place
            Some(&(_, last)) if pos < last => p.clear(),
            Some(&(t, _)) if now.duration_since(t) < std::time::Duration::from_millis(500) => {
                return
            }
            _ => {}
        }
        p.push_back((now, pos));
        while p
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > std::time::Duration::from_secs(30))
        {
            p.pop_front();
        }
    }

    /// Bits a second the viewer reads at (None: not enough history to say).
    fn consume_bps(&self) -> Option<f64> {
        let p = self.pace.lock().unwrap();
        let (t0, p0) = *p.front()?;
        let (t1, p1) = *p.back()?;
        let dt = t1.duration_since(t0).as_secs_f64();
        (dt >= 5.0 && p1 > p0).then(|| (p1 - p0) as f64 * 8.0 / dt)
    }

    /// Bytes already fetched in a row after segment `n`.
    fn ahead_bytes(&self, n: u64) -> u64 {
        let segs = self.segments.lock().unwrap();
        let mut sum = 0;
        let mut k = n + 1;
        while let Some(s) = segs
            .get(&k)
            .filter(|s| s.progress.borrow().1 == Status::Done)
        {
            sum += s.len;
            k += 1;
        }
        sum
    }

    /// What this file's read-ahead looks like now, for `fairshare::lanes_wanted`.
    fn demand(&self, lanes: usize, grow: bool) -> Demand {
        let consume_bps = self.consume_bps();
        let ahead = self.ahead_bytes(self.last_n.load(Ordering::Relaxed));
        let dry = self
            .dry_since
            .lock()
            .unwrap()
            .is_some_and(|(_, asked)| asked.elapsed() < std::time::Duration::from_secs(2));
        let rate_pressure = self
            .source
            .requests_per_minute()
            .is_some_and(|r| u64::from(self.source.requests_last_minute()) * 5 >= u64::from(r) * 4);
        Demand {
            paused: !self.viewed_within(PAUSED),
            ahead_secs: consume_bps.map(|c| ahead as f64 * 8.0 / c),
            consume_bps,
            conn_bps: self.share.conn_bps(),
            lanes,
            dry: dry && grow,
            cap: self.cfg.parallel,
            busy: self.source.recently_busy(),
            rate_pressure,
        }
    }

    /// Several connections that take turns: each fetches a stretch of the file (`stride`) while the
    /// others fetch the ones after it. For sources that limit the speed of each connection, like many
    /// WebDAV servers, to less than a remux needs. How many connections is what the file needs, or
    /// what its share of the source allows when others are watching too (see `fairshare`); it ends when
    /// the viewer pauses, has plenty ahead, or goes elsewhere.
    fn boost(self: &Arc<Self>, n: u64) {
        if self.boosted.swap(true, Ordering::AcqRel) {
            return;
        }
        // The running read carries on up to the first stretch, and stops there.
        let at = self
            .filling
            .lock()
            .unwrap()
            .range(n..=n + self.window())
            .next_back()
            .copied()
            .unwrap_or(n);
        tracing::info!(path = %self.path, "one connection is too slow for this; reading ahead over more");
        let crew = Arc::new(Crew {
            next: Mutex::new(at + (self.stride() / 2).max(1)),
            redo: Mutex::new(Vec::new()),
            active: AtomicU64::new(0),
            grant: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
        });
        self.share.join(self.id, &self.path, true);
        let this = self.clone();
        tokio::spawn(async move {
            this.supervise(crew).await;
            this.share.leave(this.id);
            this.lanes.store(2, Ordering::Release);
            this.boosted.store(false, Ordering::Release);
        });
    }

    /// Every half second: what the file needs, what the source can spare for it, and so how many
    /// connections run. More are started; fewer are told to stop and hand their stretch back.
    async fn supervise(self: &Arc<Self>, crew: Arc<Crew>) {
        let last = (self.size.saturating_sub(1)) / self.cfg.segment_bytes;
        let max = self.source.config().max_connections;
        let began = Instant::now();
        let mut shown = 0;
        let mut grew = Instant::now() - std::time::Duration::from_secs(10);
        let mut hold = fairshare::Hold::default();
        loop {
            let running = crew.running();
            let grow = grew.elapsed() >= std::time::Duration::from_secs(4);
            let d = self.demand(running, grow);
            let want = fairshare::lanes_wanted(&d);
            let g = self
                .share
                .update(self.id, want, running, max, self.source.free_connections());
            // one connection is the ordinary read: fewer than two ends this
            let grant = if want < 2 || g.grant < 2 { 0 } else { g.grant };
            // more at once, fewer only when the lower number has held for a while
            let holds = fairshare::hold_times(
                self.source.health().p50_ms,
                d.conn_bps,
                self.cfg.segment_bytes,
            );
            let grant = hold.apply(Instant::now(), grant, d.dry, holds);
            if want > running {
                grew = Instant::now();
            }
            if grant != shown {
                let mbit = |b: Option<f64>| b.map_or(0.0, |b| (b / 1e5).round() / 10.0);
                tracing::info!(
                    source = %self.source.name(), path = %self.path,
                    connections = grant.max(1), was = shown.max(1), wanted = want, streams = g.streams,
                    pool = g.pool, needs_mbit = mbit(d.consume_bps), per_connection_mbit = mbit(d.conn_bps),
                    "read-ahead connections for this file changed to {}", grant.max(1)
                );
                shown = grant;
            }
            crew.grant.store(grant, Ordering::Release);
            self.lanes.store(grant.max(2), Ordering::Release);
            if grant == 0 || !self.viewed_within(std::time::Duration::from_secs(60)) {
                crew.stop.store(true, Ordering::Release);
            }
            let stopping = crew.stop.load(Ordering::Acquire);
            let mut started = false;
            if !stopping && crew.has_work(last) {
                for i in 0..grant.min(fairshare::MAX_LANES) {
                    let bit = 1u64 << i;
                    if crew.active.fetch_or(bit, Ordering::AcqRel) & bit == 0 {
                        started = true;
                        let (this, c) = (self.clone(), crew.clone());
                        tokio::spawn(async move { this.lane(c, i).await });
                    }
                }
            }
            if crew.running() == 0
                && !started
                && (stopping
                    || !crew.has_work(last)
                    || began.elapsed() > std::time::Duration::from_secs(5))
            {
                break;
            }
            tokio::time::sleep(TICK).await;
        }
    }

    async fn lane(self: Arc<Self>, crew: Arc<Crew>, idx: usize) {
        let c = crew.clone();
        let _gone = scopeguard(move || {
            c.active.fetch_and(!(1u64 << idx), Ordering::AcqRel);
        });
        let last = (self.size.saturating_sub(1)) / self.cfg.segment_bytes;
        loop {
            if crew.over(idx) {
                return;
            }
            let Some((from, to)) = crew.take(self.stride(), last) else {
                return;
            };
            let waited = Instant::now();
            while !self.wanted(from) {
                if crew.over(idx) {
                    crew.redo.lock().unwrap().push((from, to));
                    return;
                }
                if waited.elapsed() > std::time::Duration::from_secs(20) {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            // what nobody has yet, in runs that one request can fetch
            let mut runs: Vec<Vec<Arc<Segment>>> = vec![vec![]];
            for i in from..=to {
                let start = i * self.cfg.segment_bytes;
                let end = (start + self.cfg.segment_bytes).min(self.size);
                let seg = (!self.fully_cached(start, end)).then(|| self.entry(i).0);
                match seg.filter(|s| s.claim()) {
                    Some(s) => runs.last_mut().expect("never empty").push(s),
                    None => runs.push(vec![]),
                }
            }
            let mut end = RunEnd::Done;
            for run in runs.into_iter().filter(|r| !r.is_empty()) {
                if end == RunEnd::Done {
                    end = self.fetch_run(run, Some((&crew, idx))).await;
                } else {
                    run.into_iter().for_each(|s| self.give_back(s));
                }
            }
            match end {
                RunEnd::Done => {}
                RunEnd::Released => {
                    // what is left of the stretch goes to the connections that stay
                    if let Some(m) = self.first_missing(from, to) {
                        crew.redo.lock().unwrap().push((m, to));
                    }
                    return;
                }
                RunEnd::Left => return,
                RunEnd::Failed => {
                    crew.stop.store(true, Ordering::Release);
                    return;
                }
            }
        }
    }

    /// The first segment in `from..=to` that nobody has fetched or is fetching.
    fn first_missing(&self, from: u64, to: u64) -> Option<u64> {
        (from..=to).find(|&i| {
            let start = i * self.cfg.segment_bytes;
            let end = (start + self.cfg.segment_bytes).min(self.size);
            let held = self
                .segments
                .lock()
                .unwrap()
                .get(&i)
                .is_some_and(|s| s.is_claimed());
            !held && !self.fully_cached(start, end)
        })
    }

    /// Fills claimed segments that follow each other, with one request for all of them. Stops early
    /// when the connection is told to come down (`lane`), the reader goes elsewhere, or the source fails.
    async fn fetch_run(
        self: &Arc<Self>,
        run: Vec<Arc<Segment>>,
        lane: Option<(&Crew, usize)>,
    ) -> RunEnd {
        let end = run.last().map_or(0, |s| s.start + s.len - 1);
        let mut body: Option<RangeStream> = None;
        let mut rest = Bytes::new();
        let mut run = run.into_iter();
        let mut meter = Meter::default();
        while let Some(seg) = run.next() {
            let n = seg.start / self.cfg.segment_bytes;
            let released = lane.is_some_and(|(c, i)| c.over(i));
            let mut failed = released || !self.wanted(n);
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
                    Some(b) => {
                        let t = Instant::now();
                        match tokio::time::timeout(STALL, b.next()).await {
                            Ok(Some(Ok(c))) => {
                                meter.add(c.len(), t.elapsed());
                                Some(c)
                            }
                            _ => None, // quiet, broken or ended early: ask again from here
                        }
                    }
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
                    Some(c) => rest = c,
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
                return if released {
                    RunEnd::Released
                } else if attempts >= 3 {
                    RunEnd::Failed
                } else {
                    RunEnd::Left
                };
            }
            seg.finish(Status::Done);
            meter.flush(&self.share, &self.source);
        }
        RunEnd::Done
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
            let mut meter = Meter::default();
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
                let waiting = Instant::now();
                let next =
                    tokio::time::timeout(STALL, body.as_mut().expect("opened above").next()).await;
                if let Ok(Some(Ok(c))) = &next {
                    meter.add(c.len(), waiting.elapsed());
                }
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
            meter.flush(&self.share, &self.source);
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
    static NAMES: AtomicUsize = AtomicUsize::new(0);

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
            // its own name: read-ahead's meeting point is kept per source name
            name: format!("h{}", NAMES.fetch_add(1, Ordering::Relaxed)),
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
        // (it looks every half second)
        let t = Instant::now();
        while f.boosted.load(Ordering::Relaxed) && t.elapsed() < std::time::Duration::from_secs(5) {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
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

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_viewer_who_needs_more_gets_more_than_two_connections() {
        // 60 MB at about 1 MB/s a connection; the player "needs" four
        let data: Arc<Vec<u8>> = Arc::new((0..60_000_000u32).map(|i| (i % 249) as u8).collect());
        let (src, most) = slow_source(data.clone()).await;
        let f = open(src, data.len(), 4);
        f.share.record_speed(8 << 20, 8.0); // one connection: about 8 Mbit/s
                                            // the player takes 24 Mbit/s: three connections and headroom make four
        {
            let t = Instant::now();
            let mut p = f.pace.lock().unwrap();
            p.push_back((t - std::time::Duration::from_secs(10), 0));
            p.push_back((t, 30_000_000));
        }
        *f.last_viewed.lock().unwrap() = Some(Instant::now());
        f.note_reader(0);
        f.boost(0);
        // the player moves on, so there is always work within the window
        let player = f.clone();
        let mover = tokio::spawn(async move {
            for n in 1..200 {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                *player.last_viewed.lock().unwrap() = Some(Instant::now());
                player.note_reader(n);
            }
        });
        // two at once, the third when the higher number has held for a few seconds
        tokio::time::sleep(std::time::Duration::from_millis(6000)).await;
        assert!(
            most.load(Ordering::SeqCst) >= 3,
            "reads ahead over more than two: {}",
            most.load(Ordering::SeqCst)
        );
        assert!(most.load(Ordering::SeqCst) <= 5);
        assert!(f.share.snapshot()[0]["connections"].as_u64().unwrap() >= 3);
        mover.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_paused_viewer_gives_the_connections_back() {
        let data: Arc<Vec<u8>> = Arc::new(vec![9u8; 30_000_000]);
        let (src, _) = slow_source(data.clone()).await;
        let f = open(src, data.len(), 4);
        *f.last_viewed.lock().unwrap() = Some(Instant::now());
        f.boost(0);
        assert!(f.boosted.load(Ordering::Relaxed));
        // nobody asks for anything for longer than a pause
        *f.last_viewed.lock().unwrap() = Some(Instant::now() - std::time::Duration::from_secs(30));
        let t = Instant::now();
        while f.boosted.load(Ordering::Relaxed) && t.elapsed() < std::time::Duration::from_secs(10)
        {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert!(!f.boosted.load(Ordering::Relaxed), "boost ended");
        assert!(f.share.snapshot().is_empty(), "left the share");
    }
}
