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
use tokio::sync::{watch, Semaphore};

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
        Arc::new(Self { start, len, data: RwLock::new(Vec::with_capacity(len as usize)), progress, claimed: AtomicBool::new(false) })
    }

    fn claim(&self) -> bool {
        self.claimed.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok()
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
    pub parallel: usize,
    pub keep: usize,
}

pub struct OpenFile {
    pub source: Arc<Source>,
    pub path: String,
    pub size: u64,
    pub index: Option<Arc<Entry>>,
    cfg: Arc<ReadaheadConfig>,
    segments: Mutex<BTreeMap<u64, Arc<Segment>>>,
    fetch_permits: Arc<Semaphore>,
    pub last_used: Mutex<Instant>,
    pub opened_at: Instant,
}

impl OpenFile {
    pub fn new(source: Arc<Source>, path: String, size: u64, index: Option<Arc<Entry>>, cfg: Arc<ReadaheadConfig>) -> Arc<Self> {
        let parallel = cfg.parallel.max(1);
        Arc::new(Self {
            source,
            path,
            size,
            index,
            cfg,
            segments: Mutex::new(BTreeMap::new()),
            fetch_permits: Arc::new(Semaphore::new(parallel)),
            last_used: Mutex::new(Instant::now()),
            opened_at: Instant::now(),
        })
    }

    pub fn segment_bytes(&self) -> u64 {
        self.cfg.segment_bytes
    }

    pub fn segment_count(&self) -> usize {
        self.segments.lock().unwrap().len()
    }

    /// Bytes not cached in the index at `offset`: where the next cached range starts.
    pub fn uncached_until(&self, offset: u64) -> u64 {
        self.index.as_ref().and_then(|i| i.next_cached_after(offset)).unwrap_or(self.size)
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
            let hi = n + self.cfg.window + 2;
            let stale: Vec<u64> = segs.keys().copied().filter(|k| *k < lo || *k > hi).collect();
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
        if seg.claim() {
            let this = self.clone();
            let fetching = seg.clone();
            tokio::spawn(async move { this.fetch(fetching, None).await });
        }
        seg
    }

    /// Hands segment `n` a request that's already open (the first read of a file).
    pub fn adopt(self: &Arc<Self>, n: u64, body: RangeStream) {
        let (seg, _) = self.entry(n);
        if seg.claim() {
            let this = self.clone();
            tokio::spawn(async move { this.fetch(seg, Some(body)).await });
        }
    }

    /// Segment `n` for later: fetched when one of this stream's prefetch slots is free,
    /// unless a reader claims it first.
    fn prefetch(self: &Arc<Self>, n: u64) {
        let (seg, created) = self.entry(n);
        if !created {
            return;
        }
        let this = self.clone();
        tokio::spawn(async move {
            let _permit = this.fetch_permits.clone().acquire_owned().await.expect("semaphore never closes");
            // Evicted while waiting, or a reader got there first
            if Arc::strong_count(&seg) <= 1 || !seg.claim() {
                return;
            }
            this.fetch(seg, None).await
        });
    }

    fn fully_cached(&self, start: u64, end: u64) -> bool {
        let whole = end - start;
        self.index
            .as_ref()
            .and_then(|e| e.slice_at(start, whole))
            .map(|b| b.len() as u64 == whole)
            .unwrap_or(false)
    }

    /// Fetches segment `n` for a reader and queues the `window` after it.
    pub fn ensure_window(self: &Arc<Self>, n: u64) {
        *self.last_used.lock().unwrap() = Instant::now();
        let last = (self.size.saturating_sub(1)) / self.cfg.segment_bytes;
        for i in n..=(n + self.cfg.window).min(last) {
            let start = i * self.cfg.segment_bytes;
            let end = (start + self.cfg.segment_bytes).min(self.size);
            if self.fully_cached(start, end) {
                continue;
            }
            if i == n {
                self.segment(i);
            } else {
                self.prefetch(i);
            }
        }
    }

    /// Queues the segments at `offset` without anyone reading yet (opening a file).
    pub fn warm_from(self: &Arc<Self>, offset: u64) {
        let n = offset / self.cfg.segment_bytes;
        let last = (self.size.saturating_sub(1)) / self.cfg.segment_bytes;
        for i in n..=(n + 1).min(last) {
            self.prefetch(i);
        }
    }

    async fn fetch(self: Arc<Self>, seg: Arc<Segment>, mut opened: Option<RangeStream>) {
        let mut attempts = 0;
        loop {
            let from = seg.start + seg.filled();
            if from >= seg.start + seg.len {
                seg.finish(Status::Done);
                return;
            }
            // Nobody holds this segment any more (evicted, file closed): stop
            if Arc::strong_count(&seg) <= 1 {
                return;
            }
            let end = seg.start + seg.len - 1;
            let body = match opened.take() {
                Some(b) => Ok(b),
                None => self.source.stream(&self.path, from, Some(end)).await,
            };
            match body {
                Ok(mut body) => {
                    let mut failed = None;
                    while let Some(chunk) = body.next().await {
                        match chunk {
                            Ok(c) => seg.append(&c),
                            Err(e) => {
                                failed = Some(e.to_string());
                                break;
                            }
                        }
                        if seg.filled() >= seg.len {
                            break;
                        }
                    }
                    match failed {
                        None if seg.filled() >= seg.len => {
                            seg.finish(Status::Done);
                            return;
                        }
                        None => {
                            // The source ended the body early: ask for the rest
                            attempts += 1;
                        }
                        Some(e) => {
                            attempts += 1;
                            if attempts >= 3 {
                                seg.finish(Status::Failed(e));
                                return;
                            }
                        }
                    }
                    if attempts >= 3 {
                        seg.finish(Status::Done);
                        return;
                    }
                }
                Err(e) => {
                    attempts += 1;
                    if attempts >= 3 || matches!(e, tachyon_source::SourceError::NotFound(_)) {
                        seg.finish(Status::Failed(e.to_string()));
                        return;
                    }
                }
            }
        }
    }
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
                start_chunk_seconds: None, slow_ms: None, link_cache_secs: None, requests_per_minute: None,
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
        let cfg = Arc::new(ReadaheadConfig { segment_bytes: 100_000, window: 3, parallel: 2, keep: 8 });
        let f = OpenFile::new(local_source(&dir), "f.bin".into(), data.len() as u64, None, cfg);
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
    async fn a_missing_file_fails_the_read_instead_of_hanging() {
        let dir = std::env::temp_dir();
        let cfg = Arc::new(ReadaheadConfig { segment_bytes: 1000, window: 0, parallel: 1, keep: 4 });
        let f = OpenFile::new(local_source(&dir), "definitely-missing.bin".into(), 5000, None, cfg);
        let seg = f.segment(0);
        assert!(seg.read(0, 10).await.is_err());
    }
}
