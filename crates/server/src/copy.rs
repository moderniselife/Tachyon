//! The copy-to-local worker: pulls files from a remote source (WebDAV, a debrid bridge) onto local
//! disk, one long range request per file.
//!
//! Remote providers limit requests, not bytes, and the friend's WebDAV must never be hammered, so a
//! file is one `GET` with `Range: bytes=<partial size>-` that is read to the end. Only a failure
//! opens another request (back-off in between, resuming from the bytes already on disk). The
//! worker also keeps out of everyone else's way:
//!
//! - at most `concurrency` files at a time from one source (default 1, a setting),
//! - the request is made as background work, so it only gets half of the source's request budget,
//! - it does not start (and pauses a file in flight) while anyone is watching from that source,
//! - it does not start while the provider has recently said "too many requests" (`recently_busy`),
//! - an optional bandwidth cap (MB/s, shared by all copies),
//! - the adaptive pacer ([`crate::pacing`], an I/O lane): a start waits while the provider
//!   recently pushed back, the source's request budget is nearly spent, background reads are
//!   slow or over their share of the bandwidth, or after errors from the source (1, 4, 16, 60
//!   minutes). Copies asked for by hand go first, then the cache's by score.
//!
//! The same worker runs the automatic cache: every few minutes it asks
//! [`tachyon_api::copy_cache::cache_pass`] what to clean up and what to queue (see that module),
//! and it never starts a cached copy that would take the disk below the free space an admin said
//! to keep.
//!
//! A file is written to `<dest>.part`, checked against the size the source reported, renamed, and
//! then recorded in the catalog as a version of the same title, which hides the remote copy
//! ([`tachyon_api::copy::finish_copy`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt;
use tachyon_api::copy::{self as jobs, CopyJob};
use tachyon_api::copy_cache::{self, Disk};
use tachyon_catalog::Catalog;
use tachyon_source::{Source, SourceError};
use tokio::io::AsyncWriteExt;

use crate::admin_hooks::Tasks;
use crate::pacing::{Ceiling, Decision, Lane, Outcome, Pacing};
use crate::App;

/// Shares one bandwidth cap between every copy in flight.
#[derive(Default)]
pub struct Throttle {
    /// Bytes per second; 0 = unlimited.
    rate: AtomicU64,
    /// When the next byte may be read.
    next: tokio::sync::Mutex<Option<Instant>>,
}

impl Throttle {
    pub fn set_rate(&self, bytes_per_sec: u64) {
        self.rate.store(bytes_per_sec, Ordering::Relaxed);
    }

    /// Waits until `n` more bytes fit under the cap.
    pub async fn take(&self, n: usize) {
        let rate = self.rate.load(Ordering::Relaxed);
        if rate == 0 {
            return;
        }
        let wait = {
            let mut next = self.next.lock().await;
            let now = Instant::now();
            // At most a second of credit is kept while idle, so a long pause is not a burst.
            let start = next.filter(|t| *t > now).unwrap_or(now);
            *next = Some(start + Duration::from_secs_f64(n as f64 / rate as f64));
            start.saturating_duration_since(now)
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

/// What the transfer asks of its caller while it runs.
#[async_trait::async_trait]
pub trait Control: Send + Sync {
    /// About once a second with the bytes on disk so far: false means stop (paused or cancelled).
    async fn tick(&self, done: u64, total: Option<u64>) -> bool;
    /// Someone is watching from the source: the copy should stand aside.
    fn watching(&self) -> bool;
    /// Bytes just read, and how long the read took (for the pacer's bandwidth meter).
    fn read(&self, _bytes: u64, _took: Duration) {}
}

#[derive(Debug)]
pub enum CopyError {
    /// The job was paused or cancelled; the `.part` file is left for the caller to keep or delete.
    Stopped,
    /// Playback has the source: try again when it is free. The `.part` file is kept.
    Deferred,
    /// Gave up; the message is shown on the Copies page.
    Failed(String),
}

pub struct Options {
    /// Requests per file when it keeps failing (the first one included).
    pub attempts: u32,
    /// Wait before the first retry; doubles up to a minute.
    pub retry_delay: Duration,
    /// How long to hold a connection idle for playback before letting go of it.
    pub patience: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            attempts: 6,
            retry_delay: Duration::from_secs(5),
            patience: Duration::from_secs(120),
        }
    }
}

pub fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".part");
    dest.with_file_name(name)
}

/// Copies `path` of `src` to `dest` (an absolute local path): `<dest>.part`, then a rename once the
/// size matches. Resumes from a `.part` file already there. Returns the file's size.
pub async fn transfer(
    src: &Source,
    path: &str,
    dest: &Path,
    expected: Option<u64>,
    throttle: &Throttle,
    ctl: &dyn Control,
    opts: &Options,
) -> Result<u64, CopyError> {
    let part = part_path(dest);
    if let Some(dir) = dest.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|e| CopyError::Failed(format!("cannot create {}: {e}", dir.display())))?;
    }
    let mut delay = opts.retry_delay;
    let mut last = String::from("no attempt");
    let mut total: Option<u64> = expected.filter(|t| *t > 0);
    for attempt in 1..=opts.attempts.max(1) {
        let offset = tokio::fs::metadata(&part)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        if offset > 0 && total == Some(offset) {
            // Everything is already on disk (the last run stopped before the rename): no request at all.
            tokio::fs::rename(&part, dest).await.map_err(|e| {
                CopyError::Failed(format!("cannot move the finished file into place: {e}"))
            })?;
            let _ = ctl.tick(offset, Some(offset)).await;
            return Ok(offset);
        }
        // One request, from where the partial file ends to the end of the file.
        let stream = tachyon_source::background(src.stream(path, offset, None)).await;
        let mut stream = match stream {
            Ok(s) => s,
            Err(SourceError::NotFound(_)) => {
                return Err(CopyError::Failed(
                    "the file is no longer on the source".into(),
                ))
            }
            Err(e) => {
                last = e.to_string();
                if attempt < opts.attempts {
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(Duration::from_secs(60));
                }
                continue;
            }
        };
        total = stream.total_size().or(total);
        if let Some(t) = total {
            if offset > t {
                // More than the file has: that partial belongs to something else.
                let _ = tokio::fs::remove_file(&part).await;
                last = "the partial file was longer than the source's".into();
                continue;
            }
        }
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .await
            .map_err(|e| CopyError::Failed(format!("cannot write {}: {e}", part.display())))?;
        let mut out = tokio::io::BufWriter::with_capacity(1 << 20, &mut file);
        let mut done = offset;
        let mut ticked = Instant::now();
        let mut broke: Option<String> = None;
        while done < total.unwrap_or(u64::MAX) {
            let read_at = Instant::now();
            let Some(chunk) = stream.next().await else {
                break;
            };
            if let Ok(c) = &chunk {
                ctl.read(c.len() as u64, read_at.elapsed());
            }
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    broke = Some(e.to_string());
                    break;
                }
            };
            out.write_all(&chunk)
                .await
                .map_err(|e| CopyError::Failed(format!("write failed: {e}")))?;
            done += chunk.len() as u64;
            throttle.take(chunk.len()).await;
            if ticked.elapsed() >= Duration::from_secs(1) {
                ticked = Instant::now();
                out.flush()
                    .await
                    .map_err(|e| CopyError::Failed(format!("write failed: {e}")))?;
                if !ctl.tick(done, total).await {
                    return Err(CopyError::Stopped);
                }
                if ctl.watching() {
                    // Hold the connection for a while (nothing is read, the provider's side buffers),
                    // then let go of it; the job goes back in the queue and resumes from the .part file.
                    let began = Instant::now();
                    while ctl.watching() {
                        if began.elapsed() >= opts.patience {
                            out.flush()
                                .await
                                .map_err(|e| CopyError::Failed(format!("write failed: {e}")))?;
                            return Err(CopyError::Deferred);
                        }
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        if !ctl.tick(done, total).await {
                            out.flush()
                                .await
                                .map_err(|e| CopyError::Failed(format!("write failed: {e}")))?;
                            return Err(CopyError::Stopped);
                        }
                    }
                }
            }
        }
        out.flush()
            .await
            .map_err(|e| CopyError::Failed(format!("write failed: {e}")))?;
        drop(out);
        let complete = match total {
            Some(t) => done == t,
            // No size from the source: the stream ending cleanly is all there is to go on.
            None => broke.is_none(),
        };
        if complete {
            file.sync_all()
                .await
                .map_err(|e| CopyError::Failed(format!("write failed: {e}")))?;
            drop(file);
            let size = tokio::fs::metadata(&part)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            if let Some(t) = total {
                if size != t {
                    let _ = tokio::fs::remove_file(&part).await;
                    return Err(CopyError::Failed(format!(
                        "size check failed: {size} bytes on disk, the source has {t}"
                    )));
                }
            }
            tokio::fs::rename(&part, dest).await.map_err(|e| {
                CopyError::Failed(format!("cannot move the finished file into place: {e}"))
            })?;
            let _ = ctl.tick(size, Some(size)).await;
            return Ok(size);
        }
        last = broke.unwrap_or_else(|| {
            format!(
                "the connection ended at {done} of {} bytes",
                total.unwrap_or(0)
            )
        });
        drop(file);
        if attempt < opts.attempts {
            tracing::warn!(
                path,
                done,
                "copy interrupted ({last}); resuming in {delay:?}"
            );
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(60));
        }
    }
    Err(CopyError::Failed(format!(
        "gave up after {} attempts: {last}",
        opts.attempts
    )))
}

// ---- the worker ---------------------------------------------------------------------------

pub struct Copier {
    app: Arc<App>,
    catalog: Catalog,
    throttle: Throttle,
    /// Files in flight per source.
    running: Mutex<HashMap<String, usize>>,
    /// The adaptive pacer's lane for copies.
    lane: Mutex<Lane>,
}

struct JobControl {
    pool: sqlx::PgPool,
    id: i64,
    app: Arc<App>,
    source: String,
}

#[async_trait::async_trait]
impl Control for JobControl {
    async fn tick(&self, done: u64, total: Option<u64>) -> bool {
        // A database that hiccups must not kill a copy: keep going when the status cannot be read.
        match jobs::report_progress(&self.pool, self.id, done, total).await {
            Ok(Some(status)) => status == "running",
            Ok(None) => false,
            Err(_) => true,
        }
    }

    fn watching(&self) -> bool {
        watching_from(&self.app, &self.source)
            || self
                .app
                .sources
                .get(&self.source)
                .is_some_and(|s| s.recently_busy())
    }

    fn read(&self, bytes: u64, took: Duration) {
        self.app.bg_meter.record(bytes, took);
    }
}

/// Whether anyone read from `source` for playback in the last minute.
/// Someone is playing a file from `source`: a viewer's read in the last minute. Tachyon's own
/// background reads (indexing, previews, intro detection, these copies) and the health canary's
/// test plays do not count, or the copies would wait for ever on a busy library.
///
/// A viewer who has just pressed Play (nothing read yet) or whose player is minutes ahead
/// (nothing read lately) counts too ([`crate::analysis::playing_remote`]): the copy used to start,
/// or resume, in exactly the seconds a film was starting from the same source.
fn watching_from(app: &App, source: &str) -> bool {
    app.open
        .lock()
        .unwrap()
        .iter()
        .any(|((s, _), f)| s == source && f.viewed_within(Duration::from_secs(60)))
        || app
            .sources
            .get(source)
            .is_some_and(|s| crate::analysis::playing_remote(app, s))
}

pub fn spawn(app: Arc<App>, catalog: Catalog, tasks: Arc<Tasks>) {
    let pacing = {
        let (a, b) = (app.clone(), app.clone());
        Pacing::new(
            app.bg_meter.clone(),
            Arc::new(move || crate::analysis::active_files(&a)),
            Arc::new(move |name| {
                b.sources
                    .get(name)
                    .map(|s| crate::analysis::source_state(s))
            }),
            tasks,
        )
    };
    let me = Arc::new(Copier {
        app,
        catalog,
        throttle: Throttle::default(),
        running: Default::default(),
        // viewers are handled per source by the worker itself, so the pacer's global count is off
        lane: Mutex::new(pacing.lane("copy", Ceiling::Auto, usize::MAX / 2).io_only()),
    });
    tokio::spawn(me.clone().cache_loop());
    // A copy that was running when the server stopped is queued again; its .part file is resumed.
    tokio::spawn(async move {
        let _ = sqlx::query("UPDATE copy_jobs SET status = 'queued', note = 'resuming after a restart' WHERE status = 'running'").execute(me.catalog.pool()).await;
        let mut round = 0u64;
        loop {
            if let Err(e) = me.dispatch().await {
                tracing::warn!("copy worker: {e}");
            }
            round += 1;
            if round % 200 == 1 {
                let _ = tachyon_catalog::drop_orphan_shadows(me.catalog.pool()).await;
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
}

impl Copier {
    /// The automatic cache: every few minutes, queue what is worth copying (and drop what is not).
    async fn cache_loop(self: Arc<Self>) {
        // let the server settle after a start
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            let settings = jobs::load_settings(self.catalog.pool()).await;
            let app = self.app.clone();
            let weight = move |name: &str| {
                app.sources.get(name).map_or(1.0, |s| {
                    let st = crate::analysis::source_state(s);
                    copy_cache::source_weight(st.rpm.is_some(), st.unhealthy)
                })
            };
            // a file someone is reading right now is never cleaned up
            let app = self.app.clone();
            let in_use = move |source: &str, path: &str| {
                app.open.lock().unwrap().iter().any(|((s, p), f)| {
                    s == source
                        && p == path
                        && f.last_used.lock().unwrap().elapsed() < Duration::from_secs(300)
                })
            };
            match copy_cache::cache_pass(
                self.catalog.pool(),
                &settings,
                &copy_cache::FsDisk,
                &weight,
                &in_use,
                chrono::Utc::now(),
            )
            .await
            {
                Ok(st) => {
                    tracing::debug!(state = %st.state, queued = st.queued, "auto cache: {}", st.message)
                }
                Err(e) => tracing::warn!("auto cache: {}", e.message),
            }
            tokio::time::sleep(Duration::from_secs(180)).await;
        }
    }

    /// Whether a cached copy of `bytes` still fits on the destination disk without going below
    /// the free space to keep (the disk may have filled since it was queued).
    fn cached_copy_fits(&self, settings: &jobs::CopySettings, dest: &Source, bytes: u64) -> bool {
        let Ok(root) = dest.local_path("") else {
            return false;
        };
        match copy_cache::FsDisk.usage(&root) {
            Some(u) => u.free.saturating_sub(bytes) >= settings.auto_cache.reserve_bytes(u.total),
            None => false,
        }
    }

    async fn dispatch(self: &Arc<Self>) -> anyhow::Result<()> {
        let pool = self.catalog.pool();
        let settings = jobs::load_settings(pool).await;
        self.throttle.set_rate(settings.bytes_per_sec());
        let queued = jobs::queued_jobs(pool).await?;
        let mut waiting: HashMap<String, Vec<i64>> = HashMap::new();
        for job in queued {
            let Some(src) = self.app.sources.get(&job.src_source).cloned() else {
                waiting
                    .entry(format!("{} is not a running source", job.src_source))
                    .or_default()
                    .push(job.id);
                continue;
            };
            if !self.app.sources.contains_key(&job.dest_source) {
                waiting
                    .entry(
                        "the destination is not running yet (restart Tachyon after adding it)"
                            .into(),
                    )
                    .or_default()
                    .push(job.id);
                continue;
            }
            if self
                .running
                .lock()
                .unwrap()
                .get(&job.src_source)
                .copied()
                .unwrap_or(0)
                >= settings.concurrency_for(&job.src_source)
            {
                continue;
            }
            if watching_from(&self.app, &job.src_source) {
                waiting
                    .entry(format!(
                        "waiting for playback from {} to finish",
                        job.src_source
                    ))
                    .or_default()
                    .push(job.id);
                continue;
            }
            if src.recently_busy() {
                waiting
                    .entry(format!("{} asked us to slow down; waiting", job.src_source))
                    .or_default()
                    .push(job.id);
                continue;
            }
            if src.health().backing_off_ms > 0 {
                continue;
            }
            if job.kind == "cached" {
                let dest = self.app.sources.get(&job.dest_source).cloned();
                let left = (job.bytes_total - job.bytes_done).max(0) as u64;
                if !dest.is_some_and(|d| self.cached_copy_fits(&settings, &d, left)) {
                    waiting
                        .entry("waiting: the disk is low, so the cache stops".into())
                        .or_default()
                        .push(job.id);
                    continue;
                }
            }
            // The pacer: request budget, errors, slow reads, bandwidth share. Copies asked for
            // by hand are not held to the gap between starts as long.
            let decision = self
                .lane
                .lock()
                .unwrap()
                .check(Some(&job.src_source), job.kind == "kept");
            if let Decision::Wait { limit, .. } = decision {
                waiting
                    .entry(limit.message(Some(&job.src_source)))
                    .or_default()
                    .push(job.id);
                continue;
            }
            if !jobs::start_job(pool, job.id).await? {
                continue;
            }
            self.lane.lock().unwrap().started();
            *self
                .running
                .lock()
                .unwrap()
                .entry(job.src_source.clone())
                .or_default() += 1;
            let me = self.clone();
            tokio::spawn(async move {
                let outcome = me.run(job.clone()).await;
                if let Some(o) = outcome {
                    me.lane.lock().unwrap().done(Some(&job.src_source), o);
                }
                let mut r = me.running.lock().unwrap();
                if let Some(n) = r.get_mut(&job.src_source) {
                    *n = n.saturating_sub(1);
                }
            });
        }
        for (note, ids) in waiting {
            jobs::set_note(pool, &ids, Some(&note)).await?;
        }
        Ok(())
    }

    /// Copies one file. How it went, for the pacer (`None`: paused, cancelled or deferred).
    async fn run(&self, job: CopyJob) -> Option<Outcome> {
        let pool = self.catalog.pool();
        let (Some(src), Some(dest)) = (
            self.app.sources.get(&job.src_source).cloned(),
            self.app.sources.get(&job.dest_source).cloned(),
        ) else {
            let _ = jobs::requeue(pool, job.id, "a source is not running").await;
            return None;
        };
        let target = match dest.local_path(&job.dest_path) {
            Ok(p) => p,
            Err(e) => {
                let _ = jobs::fail_job(pool, job.id, &e.to_string()).await;
                return Some(Outcome::FileError);
            }
        };
        tracing::info!(job = job.id, source = %job.src_source, path = %job.src_path, to = %target.display(), "copying to local storage");
        let ctl = JobControl {
            pool: pool.clone(),
            id: job.id,
            app: self.app.clone(),
            source: job.src_source.clone(),
        };
        let expected = Some(job.bytes_total as u64).filter(|t| *t > 0);
        match transfer(
            &src,
            &job.src_path,
            &target,
            expected,
            &self.throttle,
            &ctl,
            &Options::default(),
        )
        .await
        {
            Ok(size) => match jobs::finish_copy(pool, &job, size).await {
                Ok(file) => {
                    tracing::info!(
                        job = job.id,
                        file,
                        "copied; the remote copy is hidden behind it"
                    );
                    // Anything already caching this title's index (the remote copy's) stays valid for
                    // that copy; the local one is indexed on first play.
                    Some(Outcome::Ok)
                }
                Err(e) => {
                    let _ = jobs::fail_job(
                        pool,
                        job.id,
                        &format!("copied, but recording it failed: {}", e.message),
                    )
                    .await;
                    // the bytes arrived: the source did its part
                    Some(Outcome::Ok)
                }
            },
            Err(CopyError::Stopped) => {
                // Paused keeps the partial file; cancelled removes it.
                if let Ok(Some(j)) = jobs::job(pool, job.id).await {
                    if j.status == "cancelled" {
                        let _ = tokio::fs::remove_file(part_path(&target)).await;
                    }
                }
                None
            }
            Err(CopyError::Deferred) => {
                let _ = jobs::requeue(
                    pool,
                    job.id,
                    &format!("waiting for playback from {} to finish", job.src_source),
                )
                .await;
                None
            }
            Err(CopyError::Failed(msg)) => {
                tracing::warn!(job = job.id, "copy failed: {msg}");
                let _ = jobs::fail_job(pool, job.id, &msg).await;
                Some(
                    self.lane
                        .lock()
                        .unwrap()
                        .classify(Some(&job.src_source), &msg),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::State;
    use axum::http::{header, HeaderMap, StatusCode};
    use axum::response::{IntoResponse, Response};
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use tachyon_source::{SourceConfig, SourceKind};

    struct Mock {
        data: Vec<u8>,
        /// Ranges asked for, in order.
        ranges: Mutex<Vec<String>>,
        requests: AtomicUsize,
        /// Cut the first response off after this many bytes.
        cut_first_at: AtomicU64,
        cut: AtomicBool,
    }

    async fn dav(State(m): State<Arc<Mock>>, headers: HeaderMap) -> Response {
        m.requests.fetch_add(1, Ordering::SeqCst);
        let range = headers
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        m.ranges.lock().unwrap().push(range.clone());
        let start: usize = range
            .strip_prefix("bytes=")
            .and_then(|r| r.split('-').next())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let total = m.data.len();
        let body = m.data[start..].to_vec();
        let cut_at = m.cut_first_at.load(Ordering::SeqCst) as usize;
        let stream: Body = if cut_at > 0 && !m.cut.swap(true, Ordering::SeqCst) {
            let head = body[..cut_at.min(body.len())].to_vec();
            Body::from_stream(futures::stream::iter(vec![
                Ok::<_, std::io::Error>(bytes::Bytes::from(head)),
                Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionReset,
                    "cut",
                )),
            ]))
        } else {
            Body::from(body)
        };
        (
            StatusCode::PARTIAL_CONTENT,
            [
                (
                    header::CONTENT_RANGE,
                    format!("bytes {start}-{}/{total}", total - 1),
                ),
                (header::ACCEPT_RANGES, "bytes".to_string()),
            ],
            stream,
        )
            .into_response()
    }

    async fn serve(data: Vec<u8>, cut_at: u64) -> (Arc<Mock>, Source) {
        let mock = Arc::new(Mock {
            data,
            ranges: Default::default(),
            requests: AtomicUsize::new(0),
            cut_first_at: AtomicU64::new(cut_at),
            cut: AtomicBool::new(false),
        });
        let app = axum::Router::new()
            .route("/dav/*p", axum::routing::get(dav))
            .with_state(mock.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let src = Source::new(SourceConfig {
            name: "dav".into(),
            kind: SourceKind::Http,
            base_url: format!("http://{addr}/dav"),
            root: None,
            user: None,
            password: None,
            max_connections: 4,
            start_chunk_seconds: None,
            slow_ms: None,
            link_cache_secs: Some(0),
            requests_per_minute: None,
        })
        .unwrap();
        (mock, src)
    }

    struct Quiet {
        stop_after_ticks: Option<usize>,
        ticks: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl Control for Quiet {
        async fn tick(&self, _done: u64, _total: Option<u64>) -> bool {
            let n = self.ticks.fetch_add(1, Ordering::SeqCst) + 1;
            self.stop_after_ticks.is_none_or(|s| n < s)
        }
        fn watching(&self) -> bool {
            false
        }
    }

    fn quiet() -> Quiet {
        Quiet {
            stop_after_ticks: None,
            ticks: AtomicUsize::new(0),
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tachyon-copy-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn payload(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i % 251) as u8).collect()
    }

    fn fast() -> Options {
        Options {
            attempts: 4,
            retry_delay: Duration::from_millis(10),
            patience: Duration::from_millis(50),
        }
    }

    #[tokio::test]
    async fn one_request_per_file_then_part_is_renamed() {
        let data = payload(3 << 20);
        let (mock, src) = serve(data.clone(), 0).await;
        let dir = tmp("one");
        let dest = dir.join("Movies/Heat (1995)/Heat (1995).mkv");
        let size = transfer(
            &src,
            "a/heat.mkv",
            &dest,
            None,
            &Throttle::default(),
            &quiet(),
            &fast(),
        )
        .await
        .unwrap();
        assert_eq!(size, data.len() as u64);
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(!part_path(&dest).exists(), "the .part file is renamed away");
        assert_eq!(
            mock.requests.load(Ordering::SeqCst),
            1,
            "a whole file is one request, not one per chunk"
        );
        assert_eq!(mock.ranges.lock().unwrap().as_slice(), ["bytes=0-"]);
    }

    #[tokio::test]
    async fn resumes_from_the_partial_size_after_a_cut() {
        let data = payload(3 << 20);
        let (mock, src) = serve(data.clone(), 1 << 20).await;
        let dir = tmp("cut");
        let dest = dir.join("x.mkv");
        let size = transfer(
            &src,
            "x.mkv",
            &dest,
            Some(data.len() as u64),
            &Throttle::default(),
            &quiet(),
            &fast(),
        )
        .await
        .unwrap();
        assert_eq!(size, data.len() as u64);
        assert_eq!(
            std::fs::read(&dest).unwrap(),
            data,
            "no byte lost or doubled across the resume"
        );
        assert_eq!(
            mock.requests.load(Ordering::SeqCst),
            2,
            "one request, and one more for the resume"
        );
        let ranges = mock.ranges.lock().unwrap().clone();
        assert_eq!(ranges[0], "bytes=0-");
        let resumed: u64 = ranges[1]
            .trim_start_matches("bytes=")
            .trim_end_matches('-')
            .parse()
            .unwrap();
        assert!(resumed > 0 && resumed <= 1 << 20, "{ranges:?}");
        assert!(!part_path(&dest).exists());
    }

    #[tokio::test]
    async fn picks_up_a_part_file_left_by_an_earlier_run() {
        let data = payload(2 << 20);
        let (mock, src) = serve(data.clone(), 0).await;
        let dir = tmp("resume");
        let dest = dir.join("x.mkv");
        std::fs::write(part_path(&dest), &data[..700_000]).unwrap();
        transfer(
            &src,
            "x.mkv",
            &dest,
            None,
            &Throttle::default(),
            &quiet(),
            &fast(),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert_eq!(mock.ranges.lock().unwrap().as_slice(), ["bytes=700000-"]);
        assert_eq!(mock.requests.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_pause_stops_and_keeps_the_partial_file() {
        let data = payload(4 << 20);
        let (_mock, src) = serve(data, 0).await;
        let dir = tmp("pause");
        let dest = dir.join("x.mkv");
        // A tiny bandwidth cap makes the transfer last long enough for a tick.
        let throttle = Throttle::default();
        throttle.set_rate(2 << 20);
        let ctl = Quiet {
            stop_after_ticks: Some(1),
            ticks: AtomicUsize::new(0),
        };
        let r = transfer(&src, "x.mkv", &dest, None, &throttle, &ctl, &fast()).await;
        assert!(matches!(r, Err(CopyError::Stopped)), "{r:?}");
        assert!(!dest.exists(), "not renamed before it is complete");
        assert!(part_path(&dest).exists());
    }

    #[tokio::test]
    async fn a_wrong_size_is_not_kept() {
        let data = payload(100_000);
        let (_mock, src) = serve(data, 0).await;
        let dir = tmp("size");
        let dest = dir.join("x.mkv");
        // The catalog thought it was bigger and the source reports its real size: trust the source.
        let size = transfer(
            &src,
            "x.mkv",
            &dest,
            Some(999_999),
            &Throttle::default(),
            &quiet(),
            &fast(),
        )
        .await
        .unwrap();
        assert_eq!(size, 100_000);
    }

    #[tokio::test]
    async fn the_cap_is_shared_and_paces_reads() {
        let t = Throttle::default();
        t.set_rate(1_000_000);
        let began = Instant::now();
        t.take(300_000).await;
        t.take(300_000).await;
        t.take(100_000).await;
        // 700 kB at 1 MB/s: the last two waits add up to ~0.6 s (the first is free)
        assert!(
            began.elapsed() >= Duration::from_millis(500),
            "{:?}",
            began.elapsed()
        );
        t.set_rate(0);
        let began = Instant::now();
        t.take(1 << 30).await;
        assert!(began.elapsed() < Duration::from_millis(50));
    }
}
