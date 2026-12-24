//! Priority indexer: builds open indexes in the order people are likely to press Play.
//!
//! 1. Next up: the next episodes of every show someone is watching, and what follows a play.
//! 2. New arrivals: files ingested in the last two weeks.
//! 3. Everything else, most likely first (shows people watch or listed, then films and first
//!    episodes), only while nobody is streaming; with the whole request budget once nobody has
//!    for ten minutes.
//!
//! Every built index is recorded in `index_entries`, so "what is left" is one query.

use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tachyon_catalog::{Catalog, FileId, IndexKind};
use tachyon_index_cache::IndexCache;
use tokio::sync::{Notify, Semaphore};

use crate::App;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum Priority {
    Background = 0,
    New = 1,
    NextUp = 2,
    Now = 3,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    prio: Priority,
    seq: std::cmp::Reverse<u64>,
    file: i64,
    source: String,
    path: String,
}

impl Ord for Job {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (self.prio, self.seq).cmp(&(o.prio, o.seq))
    }
}
impl PartialOrd for Job {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

#[derive(Default)]
struct Queue {
    heap: BinaryHeap<Job>,
    queued: HashMap<i64, Priority>,
    running: HashSet<i64>,
    /// Files with a `run_now` build going. Kept apart from `running`: a background job holds its
    /// file there while it only waits for the source to be free, and a play or title page must
    /// not wait behind that (the build itself is shared through `begin_build` anyway).
    now_running: HashSet<i64>,
    /// Files that failed recently: not retried for a day.
    failed: HashMap<i64, Instant>,
    /// Sources that are down (503s, the circuit open): their jobs wait here, not failed, until
    /// the time given, then go back in the queue.
    resting: HashMap<String, Instant>,
    parked: Vec<Job>,
}

impl Queue {
    /// Takes `file` for a `run_now` build: false when one is already going or the file failed
    /// in the last day. A background job holding the file (often only waiting for the source to
    /// be free) doesn't stop it.
    fn claim_now(&mut self, file: i64) -> bool {
        if self.now_running.contains(&file)
            || self
                .failed
                .get(&file)
                .is_some_and(|t| t.elapsed() < Duration::from_secs(86_400))
        {
            return false;
        }
        // a queued copy at a lower priority is now stale (`pop` skips it)
        self.queued.remove(&file);
        self.now_running.insert(file)
    }
}

pub struct Indexer {
    app: Arc<App>,
    catalog: Catalog,
    workers: usize,
    q: Mutex<Queue>,
    notify: Notify,
    seq: AtomicU64,
    built: AtomicU64,
    failures: AtomicU64,
    /// Builds put back because the source answered 429.
    throttled: AtomicU64,
    started: Instant,
    /// (local source, path prefix) pairs that are really a remote mount (a `path_map` sends the
    /// folder to an HTTP source). Background builds there would read the remote through the
    /// mount (an rclone FUSE cache, say) with no rate limit, so only playback builds run.
    remote_mounts: Mutex<Vec<(String, String)>>,
    /// Builds for someone about to press Play, run at once beside the workers (see `run_now`).
    now_slots: Arc<Semaphore>,
}

/// Builds for someone about to press Play that may run at the same time.
const NOW_AT_ONCE: usize = 4;

#[derive(serde::Serialize)]
pub struct IndexerStats {
    pub queued: usize,
    pub queued_by_priority: HashMap<String, usize>,
    pub running: usize,
    pub built: u64,
    pub failed: u64,
    pub per_minute: f64,
    /// Jobs waiting for a source that is down, and those sources.
    pub waiting: usize,
    pub sources_down: Vec<String>,
}

impl Indexer {
    pub fn new(app: Arc<App>, catalog: Catalog, workers: usize) -> Arc<Self> {
        Arc::new(Self {
            app,
            catalog,
            workers: workers.max(1),
            q: Mutex::new(Queue::default()),
            notify: Notify::new(),
            seq: AtomicU64::new(0),
            built: AtomicU64::new(0),
            failures: AtomicU64::new(0),
            throttled: AtomicU64::new(0),
            started: Instant::now(),
            remote_mounts: Mutex::new(Vec::new()),
            now_slots: Arc::new(Semaphore::new(NOW_AT_ONCE)),
        })
    }

    /// Local folders that are remote mounts: background builds skip them (see `remote_mounts`).
    pub fn set_remote_mounts(&self, mounts: Vec<(String, String)>) {
        *self.remote_mounts.lock().unwrap() = mounts;
    }

    fn on_remote_mount(&self, source: &str, path: &str) -> bool {
        self.remote_mounts
            .lock()
            .unwrap()
            .iter()
            .any(|(s, p)| s == source && (path == p || path.starts_with(&format!("{p}/"))))
    }

    /// Queue a file. A higher priority replaces a queued lower one.
    pub fn push(&self, prio: Priority, file: i64, source: &str, path: &str) {
        if prio < Priority::NextUp && self.on_remote_mount(source, path) {
            return;
        }
        let mut q = self.q.lock().unwrap();
        if q.running.contains(&file)
            || q.failed
                .get(&file)
                .is_some_and(|t| t.elapsed() < Duration::from_secs(86_400))
        {
            return;
        }
        if q.queued.get(&file).is_some_and(|p| *p >= prio) {
            return;
        }
        q.queued.insert(file, prio);
        let seq = std::cmp::Reverse(self.seq.fetch_add(1, Relaxed));
        q.heap.push(Job {
            prio,
            seq,
            file,
            source: source.into(),
            path: path.into(),
        });
        drop(q);
        self.notify.notify_one();
    }

    pub fn workers(&self) -> usize {
        self.workers
    }

    pub fn stats(&self) -> IndexerStats {
        let q = self.q.lock().unwrap();
        let mut by = HashMap::new();
        for p in q.queued.values() {
            *by.entry(format!("{p:?}")).or_insert(0) += 1;
        }
        let mins = self.started.elapsed().as_secs_f64() / 60.0;
        IndexerStats {
            queued: q.queued.len(),
            queued_by_priority: by,
            running: q.running.len(),
            built: self.built.load(Relaxed),
            failed: self.failures.load(Relaxed),
            per_minute: self.built.load(Relaxed) as f64 / mins.max(1.0 / 60.0),
            waiting: q.parked.len(),
            sources_down: q.resting.keys().cloned().collect(),
        }
    }

    /// Whether anyone read from `source` for playback in the last minute.
    /// Tachyon's own scanning is not a viewer: it held new indexes up all night, and they it.
    fn watching_from(&self, source: &str) -> bool {
        self.app
            .open
            .lock()
            .unwrap()
            .iter()
            .any(|((s, _), f)| s == source && f.viewed_within(Duration::from_secs(60)))
    }

    /// Nobody has streamed anything for ten minutes: background work may use the source's
    /// whole request budget (less the viewer reserve) instead of half of it.
    fn idle(&self) -> bool {
        !self
            .app
            .open
            .lock()
            .unwrap()
            .values()
            .any(|f| f.viewed_within(Duration::from_secs(600)))
    }

    /// Whether anyone streamed in the last two minutes.
    fn busy(&self) -> bool {
        self.app
            .open
            .lock()
            .unwrap()
            .values()
            .any(|f| f.viewed_within(Duration::from_secs(120)))
    }

    fn pop(&self) -> Option<Job> {
        let mut q = self.q.lock().unwrap();
        // A source back from its rest gets its parked jobs back.
        let now = Instant::now();
        let back: Vec<String> = q
            .resting
            .iter()
            .filter(|(_, until)| **until <= now)
            .map(|(k, _)| k.clone())
            .collect();
        if !back.is_empty() {
            for k in &back {
                q.resting.remove(k);
            }
            let parked = std::mem::take(&mut q.parked);
            let (wake, keep): (Vec<Job>, Vec<Job>) =
                parked.into_iter().partition(|j| back.contains(&j.source));
            q.parked = keep;
            for j in wake {
                q.queued.insert(j.file, j.prio);
                q.heap.push(j);
            }
        }
        while let Some(job) = q.heap.pop() {
            // stale entry (re-queued at a higher priority, or already done)
            if q.queued.get(&job.file) != Some(&job.prio) {
                continue;
            }
            if q.resting.contains_key(&job.source) {
                q.parked.push(job);
                continue;
            }
            q.queued.remove(&job.file);
            q.running.insert(job.file);
            return Some(job);
        }
        None
    }

    fn peek_prio(&self) -> Option<Priority> {
        self.q.lock().unwrap().heap.peek().map(|j| j.prio)
    }

    pub fn start(self: &Arc<Self>) {
        for _ in 0..self.workers {
            let me = self.clone();
            tokio::spawn(async move { me.worker().await });
        }
        let me = self.clone();
        tokio::spawn(async move { me.feeder().await });
    }

    async fn worker(self: Arc<Self>) {
        loop {
            // Background work waits while someone is streaming.
            if self.peek_prio() == Some(Priority::Background) && self.busy() {
                tokio::time::sleep(Duration::from_secs(15)).await;
                continue;
            }
            let Some(job) = self.pop() else {
                let _ = tokio::time::timeout(Duration::from_secs(30), self.notify.notified()).await;
                continue;
            };
            // Indexing is background work: it gets half of a source's request budget at most,
            // or all of it but the viewer reserve once nobody has watched anything for a while.
            let retry = if self.idle() {
                tachyon_source::background_while_idle(self.run(&job)).await
            } else {
                tachyon_source::background(self.run(&job)).await
            };
            self.q.lock().unwrap().running.remove(&job.file);
            if retry {
                // The source said "too many requests": not this file's fault. Try it again later.
                self.push(job.prio, job.file, &job.source, &job.path);
            }
        }
    }

    /// Wait until the source has at least half its connections free, so plays never queue
    /// behind indexing. Work for something being played right now doesn't wait.
    /// False: more urgent work was queued meanwhile, so this job should go back in the queue
    /// and let this worker take that one (a title page opened while every worker was waiting).
    async fn wait_for_headroom(&self, job: &Job) -> bool {
        if job.prio == Priority::Now {
            return true;
        }
        let Some(src) = self.app.sources.get(&job.source).cloned() else {
            return true;
        };
        let want = src.config().max_connections.div_ceil(2);
        let started = Instant::now();
        // Also while the source is rate-limiting us (its limit is shared with playback), and
        // while anyone is watching something from this source: a slow provider answers one
        // request after another, so an index build there makes the viewer's next segment wait.
        while (src.free_connections() < want
            || src.health().backing_off_ms > 0
            || src.recently_busy()
            || self.watching_from(&job.source))
            && started.elapsed() < Duration::from_secs(600)
        {
            if self.peek_prio().is_some_and(|p| p > job.prio) {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        true
    }

    /// Builds one index. True: the source was throttling, so the job should be queued again.
    async fn run(&self, job: &Job) -> bool {
        if !self.wait_for_headroom(job).await {
            return true;
        }
        let key = IndexCache::key(&job.source, &job.path);
        // Next up and title pages also want the start chunk, which background builds leave out:
        // an indexed file without one is built again with it (one round trip).
        let wants_chunk = job.prio >= Priority::NextUp;
        if let Some(chunk) = self.app.indexed_start_chunk(&job.source, &job.path).await {
            let _ = self
                .catalog
                .record_index_entry(FileId(job.file), IndexKind::OpenIndex, 0, &key)
                .await;
            if chunk > 0 {
                let _ = self
                    .catalog
                    .record_index_entry(FileId(job.file), IndexKind::StartChunk, chunk as i64, &key)
                    .await;
            }
            if !wants_chunk || chunk > 0 {
                return false;
            }
        }
        match tokio::time::timeout(
            Duration::from_secs(600),
            self.app.build_index(
                &job.source,
                &job.path,
                wants_chunk.then(|| self.app.warm_chunk(&job.source)),
            ),
        )
        .await
        {
            Ok(Ok(r)) => {
                self.built.fetch_add(1, Relaxed);
                let _ = self
                    .catalog
                    .record_index_entry(
                        FileId(job.file),
                        IndexKind::OpenIndex,
                        r.index_bytes as i64,
                        &key,
                    )
                    .await;
                // Recorded even when empty (a file shorter than the chunk): it was tried, so the
                // next-up feed doesn't queue the file again every five minutes.
                if r.start_chunk_bytes > 0 || wants_chunk {
                    let _ = self
                        .catalog
                        .record_index_entry(
                            FileId(job.file),
                            IndexKind::StartChunk,
                            r.start_chunk_bytes as i64,
                            &key,
                        )
                        .await;
                }
                tracing::debug!(prio = ?job.prio, path = %job.path, ms = r.ms, "indexed");
                let _ = self.catalog.file_served(FileId(job.file)).await;
            }
            Ok(Err(e)) => {
                let why = e.to_string();
                // The source is down (its circuit is open): nothing wrong
                // with the file. Park every job for that source until it has had a rest, instead
                // of failing each one in turn (which marked 2,000 files failed for a day).
                if source_down(&why) {
                    self.rest(&job.source, Duration::from_secs(300));
                    return true;
                }
                if why.contains("429") || why.contains("Too Many Requests") {
                    self.throttled.fetch_add(1, Relaxed);
                    tracing::debug!(source = %job.source, path = %job.path, "index throttled; will retry");
                    // give the source room before this worker asks it for anything else
                    tokio::time::sleep(Duration::from_secs(20)).await;
                    return true;
                }
                self.fail(job, &why)
            }
            Err(_) => self.fail(job, "timed out"),
        }
        false
    }

    fn rest(&self, source: &str, for_: Duration) {
        let mut q = self.q.lock().unwrap();
        let until = Instant::now() + for_;
        let e = q.resting.entry(source.to_owned()).or_insert(until);
        if *e < until {
            *e = until;
        }
        tracing::info!(
            source,
            secs = for_.as_secs(),
            "indexer: source is down, its jobs wait"
        );
    }

    fn fail(&self, job: &Job, why: &str) {
        self.failures.fetch_add(1, Relaxed);
        tracing::warn!(prio = ?job.prio, source = %job.source, path = %job.path, "index failed: {why}");
        self.q
            .lock()
            .unwrap()
            .failed
            .insert(job.file, Instant::now());
        // The source refused this file (a dead debrid torrent answers 503, a removed file 404):
        // counted, and a copy that keeps being refused is retired so another copy plays.
        if refused(why) {
            let (catalog, file, path) = (self.catalog.clone(), job.file, job.path.clone());
            let why = why.to_owned();
            tokio::spawn(async move {
                if let Ok(true) = catalog.file_failed(FileId(file), &why).await {
                    tracing::warn!(%path, "retired a copy its source keeps refusing");
                }
            });
        }
    }

    async fn feeder(self: Arc<Self>) {
        if let Err(e) = self.backfill_entries().await {
            tracing::warn!("index entry backfill: {e}");
        }
        loop {
            if let Err(e) = self.feed().await {
                tracing::warn!("indexer feed: {e}");
            }
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    }

    /// Record index entries that exist on disk but not in the catalog (indexes built by
    /// `index-all` or before the catalog existed).
    async fn backfill_entries(&self) -> anyhow::Result<()> {
        let rows: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT f.id, s.name, f.path FROM files f JOIN sources s ON s.id = f.source_id
             WHERE f.state = 'available' AND NOT (f.release ? 'media')
               AND NOT EXISTS (SELECT 1 FROM index_entries e WHERE e.file_id = f.id AND e.kind = 'open_index')",
        )
        .fetch_all(self.catalog.pool())
        .await?;
        let cache = self.app.cache.clone();
        let found: Vec<(i64, String)> = tokio::task::spawn_blocking(move || {
            rows.into_iter()
                .filter(|(_, s, p)| cache.contains_sync(s, p))
                .map(|(id, s, p)| (id, IndexCache::key(&s, &p)))
                .collect()
        })
        .await?;
        for chunk in found.chunks(1000) {
            let ids: Vec<i64> = chunk.iter().map(|c| c.0).collect();
            let keys: Vec<String> = chunk.iter().map(|c| c.1.clone()).collect();
            sqlx::query(
                "INSERT INTO index_entries (file_id, kind, bytes, location)
                 SELECT id, 'open_index', 0, key FROM unnest($1::bigint[], $2::text[]) AS u(id, key)
                 ON CONFLICT DO NOTHING",
            )
            .bind(&ids)
            .bind(&keys)
            .execute(self.catalog.pool())
            .await?;
        }
        tracing::info!(files = found.len(), "recorded existing open indexes");
        Ok(())
    }

    async fn feed(self: &Arc<Self>) -> anyhow::Result<()> {
        // 1. Next up: for every show with activity in the last 60 days, the next twelve episodes from
        //    the latest one watched on. Each gets its index and its first seconds, so Play starts at
        //    once whether or not there is a local copy, and intro detection can read it.
        let next: Vec<(i64, String, String)> = sqlx::query_as(
            "WITH active AS (
                 SELECT DISTINCT ON (w.profile_id, se.parent_id) w.profile_id, se.parent_id AS show,
                        se.season_number AS s, e.episode_number AS n
                 FROM watch_state w JOIN titles e ON e.id = w.title_id AND e.kind = 'episode'
                 JOIN titles se ON se.id = e.parent_id
                 WHERE w.last_played > now() - interval '60 days'
                 ORDER BY w.profile_id, se.parent_id, w.last_played DESC
             ), upcoming AS (
                 SELECT e2.id, row_number() OVER (PARTITION BY a.profile_id, a.show ORDER BY se2.season_number, e2.episode_number) AS rn
                 FROM active a JOIN titles se2 ON se2.parent_id = a.show AND se2.season_number > 0
                 JOIN titles e2 ON e2.parent_id = se2.id
                 WHERE (se2.season_number, e2.episode_number) >= (a.s, a.n)
             )
             SELECT DISTINCT ON (f.title_id) f.id, s.name, f.path
             FROM upcoming u JOIN files f ON f.title_id = u.id AND f.state = 'available'
             JOIN sources s ON s.id = f.source_id
             WHERE u.rn <= 12
               AND NOT EXISTS (SELECT 1 FROM index_entries ie WHERE ie.file_id = f.id
                               AND ie.kind = 'start_chunk')
             ORDER BY f.title_id, f.size DESC",
        )
        .fetch_all(self.catalog.pool())
        .await?;
        for (id, s, p) in &next {
            self.push(Priority::NextUp, *id, s, p);
        }
        // What else people are likely to press Play on: watchlists, each profile's top picks and
        // new episodes of what they follow. Unprepared, a slow source makes them wait for seconds.
        match tachyon_api::copy_cache::candidates(
            self.catalog.pool(),
            chrono::Utc::now(),
            &tachyon_api::copy_cache::Options {
                recommended_per_profile: 30,
                ..Default::default()
            },
        )
        .await
        {
            Ok(likely) => {
                let ids: Vec<i64> = likely
                    .iter()
                    .filter(|c| !c.already_local)
                    .take(500)
                    .map(|c| c.title_id)
                    .collect();
                self.want_titles(&ids, Priority::NextUp).await;
            }
            Err(e) => tracing::warn!("what to prepare next: {}", e.message),
        }
        // 2. New arrivals.
        let new: Vec<(i64, String, String)> = sqlx::query_as(
            "WITH firsts AS (SELECT source_id, min(added_at) AS first FROM files GROUP BY source_id)
             SELECT f.id, s.name, f.path FROM files f JOIN sources s ON s.id = f.source_id
             JOIN firsts fi ON fi.source_id = f.source_id
             WHERE f.state = 'available' AND NOT (f.release ? 'media') AND f.added_at > now() - interval '14 days'
               -- not a source's first import: those files are only new to Tachyon
               AND f.added_at > fi.first + interval '1 hour'
               AND NOT EXISTS (SELECT 1 FROM index_entries ie WHERE ie.file_id = f.id AND ie.kind = 'open_index')
             ORDER BY f.added_at DESC LIMIT 2000",
        )
        .fetch_all(self.catalog.pool())
        .await?;
        for (id, s, p) in &new {
            self.push(Priority::New, *id, s, p);
        }
        // 3. Keep the background queue topped up, most likely to be played first, one file per
        //    title: every episode of a show anyone has watched or put on a list, and titles on
        //    a watchlist or favourited; then films and first episodes (where people start);
        //    then the rest. Newest first within each. Titles hidden for language wait.
        let backlog = self.q.lock().unwrap().queued.len();
        if backlog < self.workers * 50 {
            let rest: Vec<(i64, String, String)> = sqlx::query_as(
                "WITH liked AS (
                     SELECT title_id AS id FROM user_watchlist
                     UNION SELECT title_id FROM user_favorites
                     UNION SELECT title_id FROM watch_state
                 ), liked_shows AS (
                     SELECT id FROM liked
                     UNION SELECT se.parent_id FROM liked l JOIN titles e ON e.id = l.id AND e.kind = 'episode' JOIN titles se ON se.id = e.parent_id
                 ), picked AS (
                     SELECT DISTINCT ON (t.id) f.id, s.name, f.path, t.added_at, t.id AS tid,
                            CASE WHEN t.id IN (SELECT id FROM liked) OR sh.id IN (SELECT id FROM liked_shows) THEN 0
                                 WHEN t.kind = 'movie' OR (se.season_number = 1 AND t.episode_number = 1) THEN 1
                                 ELSE 2 END AS rank
                     FROM titles t JOIN files f ON f.title_id = t.id AND f.state = 'available'
                     JOIN sources s ON s.id = f.source_id
                     LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
                     LEFT JOIN titles sh ON sh.id = se.parent_id
                     WHERE t.kind IN ('movie', 'episode') AND NOT t.lang_hidden AND NOT coalesce(sh.lang_hidden, false)
                       AND NOT EXISTS (SELECT 1 FROM index_entries ie WHERE ie.file_id = f.id AND ie.kind = 'open_index')
                     ORDER BY t.id, f.size DESC
                 )
                 SELECT id, name, path FROM picked ORDER BY rank, added_at DESC, tid DESC LIMIT 1000",
            )
            .fetch_all(self.catalog.pool())
            .await?;
            for (id, s, p) in &rest {
                self.push(Priority::Background, *id, s, p);
            }
        }
        tracing::info!(next_up = next.len(), new = new.len(), stats = ?serde_json::to_string(&self.stats()).ok(), "indexer fed");
        Ok(())
    }

    /// Queue the files of titles someone is about to watch.
    /// After a title page asked for warm-up: once its file is indexed, probe it (streams,
    /// duration, chapters) and keep the result, so Play starts without a probe of its own (four
    /// round trips to the source, five seconds on a busy WebDAV server).
    pub async fn probe_when_indexed(
        &self,
        title: i64,
        playback: Arc<tachyon_playback::PlaybackService>,
    ) {
        let file: Option<(i64, String, String)> = sqlx::query_as(
            "SELECT f.id, s.name, f.path FROM files f JOIN sources s ON s.id = f.source_id
             WHERE f.title_id = $1 AND f.state = 'available' AND f.probed_at IS NULL ORDER BY f.size DESC LIMIT 1",
        )
        .bind(title)
        .fetch_optional(self.catalog.pool())
        .await
        .ok()
        .flatten();
        let Some((id, source, path)) = file else {
            return;
        };
        let started = Instant::now();
        while !self.app.has_index(&source, &path).await {
            if started.elapsed() > Duration::from_secs(180) {
                return;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        match playback.probe(&source, &path).await {
            Ok(p) => {
                let streams = tachyon_api::stream_infos(&p);
                if self
                    .catalog
                    .record_probe(
                        FileId(id),
                        p.duration_ms.unwrap_or(0),
                        &p.container,
                        &streams,
                    )
                    .await
                    .is_ok()
                {
                    let _ = self
                        .catalog
                        .record_chapters(FileId(id), &tachyon_api::chapter_rows(&p))
                        .await;
                    tracing::debug!(%path, "probed ahead of play");
                }
            }
            Err(e) => tracing::debug!(%path, "probe ahead of play failed: {e}"),
        }
    }

    pub async fn want_titles(self: &Arc<Self>, titles: &[i64], prio: Priority) {
        // Urgent work also wants the start chunk, so a file indexed in the background still qualifies.
        let kind = if prio >= Priority::NextUp {
            "start_chunk"
        } else {
            "open_index"
        };
        let rows: Result<Vec<(i64, String, String)>, _> = sqlx::query_as(
            "SELECT DISTINCT ON (f.title_id) f.id, s.name, f.path FROM files f JOIN sources s ON s.id = f.source_id
             WHERE f.title_id = ANY($1) AND f.state = 'available'
               AND NOT EXISTS (SELECT 1 FROM index_entries ie WHERE ie.file_id = f.id AND ie.kind = $2)
             ORDER BY f.title_id, f.size DESC",
        )
        .bind(titles)
        .bind(kind)
        .fetch_all(self.catalog.pool())
        .await;
        if let Ok(rows) = rows {
            for (id, s, p) in rows {
                if prio == Priority::Now {
                    self.run_now(id, s, p);
                } else {
                    self.push(prio, id, &s, &p);
                }
            }
        }
    }

    /// Builds one file's index straight away, for someone about to press Play (a title page
    /// opened, or the next episode of what is playing). Queued, it waited for one of the few
    /// workers, which on a slow source can each be several seconds into a background build, so
    /// Play often arrived first and the viewer waited for the build (14 s on a WebDAV source).
    /// It draws on the viewer's share of the source's budget, not the background share: these
    /// are the first requests of a play, made a little early.
    fn run_now(self: &Arc<Self>, file: i64, source: String, path: String) {
        if !self.q.lock().unwrap().claim_now(file) {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            let _slot = me.now_slots.clone().acquire_owned().await;
            let job = Job {
                prio: Priority::Now,
                seq: std::cmp::Reverse(me.seq.fetch_add(1, Relaxed)),
                file,
                source,
                path,
            };
            let retry = me.run(&job).await;
            me.q.lock().unwrap().now_running.remove(&job.file);
            if retry {
                me.push(job.prio, job.file, &job.source, &job.path);
            }
        });
    }
}

/// Whether the source refused this one file (as opposed to a timeout or a source-wide problem).
fn refused(why: &str) -> bool {
    !source_down(why)
        && ([
            "answered 404",
            "answered 410",
            "answered 500",
            "answered 502",
            "answered 503",
        ]
        .iter()
        .any(|s| why.contains(s))
            || why.starts_with("not found"))
}

/// Whether an index build failed because the source itself is down rather than the file: its
/// circuit is open (after a run of failures). A single 5xx stays the file's own failure: a debrid
/// source answers 503 for one dead link while the rest of it works.
fn source_down(why: &str) -> bool {
    why.contains("is failing; not trying it for a while")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_source_that_is_down_is_not_the_files_fault() {
        assert!(super::source_down(
            "rd is failing; not trying it for a while"
        ));
        assert!(
            !super::source_down("http://127.0.0.1:9116/x answered 503"),
            "one dead link"
        );
        assert!(!super::source_down("http://127.0.0.1:9116/x answered 404"));
        assert!(!super::source_down("not found: movies/x.mkv"));
        assert!(super::refused("http://127.0.0.1:9115/x answered 503"));
        assert!(super::refused("not found: movies/x.mkv"));
        assert!(!super::refused("timed out"));
        assert!(!super::refused("rd is failing; not trying it for a while"));
    }

    use super::*;

    #[tokio::test]
    async fn background_scanning_is_not_somebody_watching() {
        let dir = std::env::temp_dir().join(format!("tachyon-ix-view-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("m")).unwrap();
        std::fs::write(dir.join("m/f.bin"), vec![1u8; 1000]).unwrap();
        let (conf, d) = (dir.join("tachyon.toml"), dir.to_string_lossy());
        std::fs::write(
            &conf,
            format!("cache_dir = \"{d}/c\"\n[[sources]]\nname = \"l\"\nkind = \"local\"\nroot = \"{d}/m\"\n"),
        )
        .unwrap();
        let app = crate::load_with(&conf, crate::WebAdditions::default()).unwrap();
        let pool = sqlx::PgPool::connect_lazy("postgres://nobody@127.0.0.1:1/none").unwrap();
        let ix = Indexer::new(app.clone(), Catalog::from_pool(pool), 1);
        let f = crate::readahead::OpenFile::new(
            app.sources["l"].clone(),
            "f.bin".into(),
            1000,
            None,
            app.readahead.clone(),
        );
        app.open
            .lock()
            .unwrap()
            .insert(("l".into(), "f.bin".into()), f.clone());
        tachyon_source::background(async { f.ensure_window(0) }).await;
        assert!(!ix.watching_from("l") && ix.idle() && !ix.busy());
        f.ensure_window(0);
        assert!(ix.watching_from("l") && !ix.idle() && ix.busy());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn job_order() {
        let mut h = BinaryHeap::new();
        let j = |prio, seq, file| Job {
            prio,
            seq: std::cmp::Reverse(seq),
            file,
            source: String::new(),
            path: String::new(),
        };
        h.push(j(Priority::Background, 0, 1));
        h.push(j(Priority::NextUp, 2, 2));
        h.push(j(Priority::NextUp, 1, 3));
        h.push(j(Priority::Now, 3, 4));
        let order: Vec<i64> = std::iter::from_fn(|| h.pop().map(|j| j.file)).collect();
        assert_eq!(order, [4, 3, 2, 1], "priority first, then first in");
    }

    #[test]
    fn a_play_does_not_wait_behind_a_background_job_for_the_same_file() {
        let mut q = Queue::default();
        // a background worker has file 7, waiting for the source to be free
        q.running.insert(7);
        q.queued.insert(8, Priority::Background);
        assert!(q.claim_now(7), "the warm-up goes ahead");
        assert!(!q.claim_now(7), "but only once at a time");
        assert!(q.claim_now(8));
        assert!(
            !q.queued.contains_key(&8),
            "the stale queued copy is dropped"
        );
        q.failed.insert(9, Instant::now());
        assert!(
            !q.claim_now(9),
            "a file that failed today isn't tried again"
        );
    }
}
