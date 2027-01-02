//! Source client: byte-range reads from wherever the media lives.
//!
//! Two kinds of source:
//!
//! - **http**: anything that serves files with HTTP range requests: a WebDAV
//!   server, SchroDrive's debrid bridges, a plain HTTP file server. Busy (429)
//!   and failing (5xx) answers are retried with back-off, honouring `Retry-After`.
//! - **local**: a folder on this machine: a plain disk, a NAS share, or an
//!   rclone/FUSE mount such as SchroDrive's. Every filesystem call runs on a
//!   blocking thread, so a hung mount can stall only the reads that touch it,
//!   never the server.
//!
//! Every source has a budget of reads in flight (`max_connections`) shared by
//! everything that reads from it, so prefetching for many streams can never
//! push an account past a provider's limit or flood a slow mount.

pub mod health;

use bytes::Bytes;
use futures::{Stream, StreamExt};
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use serde::Deserialize;
use std::{
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub mod learn;
pub mod limit;
pub use limit::{background, background_while_idle, is_background};

/// Characters escaped in a path segment.
const SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'[')
    .add(b']')
    .add(b'^')
    .add(b'|')
    .add(b'\\');

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    #[default]
    Http,
    Local,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SourceConfig {
    /// Name used in stream URLs (`/stream/<name>/<path>`).
    pub name: String,
    #[serde(default)]
    pub kind: SourceKind,
    /// http: base URL every path is appended to, e.g. `http://127.0.0.1:8085/dav`.
    #[serde(default)]
    pub base_url: String,
    /// local: the folder paths are relative to, e.g. `/mnt/media` or a SchroDrive mount.
    #[serde(default)]
    pub root: Option<std::path::PathBuf>,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    /// Most connections open to this source at once, across all streams.
    #[serde(default = "default_connections")]
    pub max_connections: usize,
    /// Seconds of media cached after each file's header (the start chunk), so
    /// playback can begin while the first request to this source is still on
    /// its way. Set it to cover one round trip with room to spare.
    #[serde(default)]
    pub start_chunk_seconds: Option<f64>,
    /// Time to first byte (ms, p95) above which the source counts as degraded. Default 8000.
    #[serde(default)]
    pub slow_ms: Option<u32>,
    /// HTTP sources that redirect file reads (SchroDrive's WebDAV bridge and many debrid
    /// services answer with a 302 to a CDN): how long to keep reading from the URL a file
    /// redirected to before asking the source again. Default 1800 seconds; 0 = always ask.
    #[serde(default)]
    pub link_cache_secs: Option<u32>,
    /// Most requests a minute to this source, across playback, indexing and walks (background
    /// work gets half). Set it to the provider's limit, with margin: going over can get an
    /// account banned. Unset: no limit beyond `max_connections`.
    #[serde(default)]
    pub requests_per_minute: Option<u32>,
}

/// A path that stays under a remote source's base URL: no `.` or `..` segments (plain or
/// percent-encoded) and no control characters.
pub fn safe_remote_path(path: &str) -> bool {
    !path.chars().any(char::is_control)
        && path.trim_start_matches('/').split('/').all(|seg| {
            let decoded = percent_encoding::percent_decode_str(seg).decode_utf8_lossy();
            decoded != "." && decoded != ".." && !decoded.contains('/') && !decoded.contains('\\')
        })
}

fn default_connections() -> usize {
    16
}

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("{0} answered {1}")]
    Status(String, u16),
    #[error("request to {0} failed: {1}")]
    Request(String, String),
    #[error("{0}: no size in the answer")]
    NoSize(String),
    #[error("{0}: {1}")]
    Io(String, String),
    #[error("path not allowed: {0}")]
    BadPath(String),
    #[error("{0} is failing; not trying it for a while")]
    CircuitOpen(String),
}

pub type Result<T> = std::result::Result<T, SourceError>;

const ATTEMPTS: u32 = 6;

pub struct Source {
    cfg: SourceConfig,
    client: reqwest::Client,
    permits: Arc<Semaphore>,
    health: Arc<health::Health>,
    /// path -> (the URL its reads redirected to, when that was learned)
    links: std::sync::Mutex<std::collections::HashMap<String, (String, Instant)>>,
    limit: limit::Limiter,
    /// What the provider's answers taught us about its rate limit.
    learner: std::sync::Mutex<learn::Learner>,
    /// Settings that can change while running; see [`Tuning`].
    tuning: std::sync::RwLock<Tuning>,
    /// Range requests sent upstream since start (a cold play's cost is how many of these it needs).
    upstream: std::sync::atomic::AtomicU64,
    /// Headers sent with every read (a friend's Plex server wants its token and who is asking).
    extra_headers: Vec<(String, String)>,
}

/// The per-source settings that apply without a restart.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Tuning {
    pub requests_per_minute: Option<u32>,
    pub start_chunk_seconds: Option<f64>,
    pub slow_ms: Option<u32>,
    pub link_cache_secs: Option<u32>,
}

impl Tuning {
    /// What a config carries.
    pub fn of(cfg: &SourceConfig) -> Self {
        Self {
            requests_per_minute: cfg.requests_per_minute,
            start_chunk_seconds: cfg.start_chunk_seconds,
            slow_ms: cfg.slow_ms,
            link_cache_secs: cfg.link_cache_secs,
        }
    }
}

impl Source {
    pub fn new(cfg: SourceConfig) -> anyhow::Result<Self> {
        match cfg.kind {
            SourceKind::Http => anyhow::ensure!(
                !cfg.base_url.is_empty(),
                "source {}: base_url is required",
                cfg.name
            ),
            SourceKind::Local => {
                anyhow::ensure!(cfg.root.is_some(), "source {}: root is required", cfg.name)
            }
        }
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .pool_max_idle_per_host(cfg.max_connections)
            .tcp_nodelay(true)
            .build()?;
        let permits = Arc::new(Semaphore::new(cfg.max_connections.max(1)));
        let health = Arc::new(health::Health::new(cfg.slow_ms.unwrap_or(8000)));
        let limit = limit::Limiter::with_rate(cfg.requests_per_minute);
        let tuning = std::sync::RwLock::new(Tuning::of(&cfg));
        Ok(Self {
            cfg,
            client,
            permits,
            health,
            links: Default::default(),
            limit,
            learner: Default::default(),
            tuning,
            upstream: Default::default(),
            extra_headers: Vec::new(),
        })
    }

    /// Headers to send with every read to the source (never to a redirect target).
    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.extra_headers = headers;
        self
    }

    pub fn name(&self) -> &str {
        &self.cfg.name
    }

    /// Live health: latency percentiles, errors, circuit and back-off state.
    pub fn health(&self) -> health::Snapshot {
        self.health.snapshot()
    }

    /// Connections free right now (for metrics).
    pub fn free_connections(&self) -> usize {
        self.permits.available_permits()
    }

    pub fn url(&self, path: &str) -> String {
        let base = self.cfg.base_url.trim_end_matches('/');
        let encoded: Vec<String> = path
            .trim_start_matches('/')
            .split('/')
            .map(|s| utf8_percent_encode(s, SEGMENT).to_string())
            .collect();
        format!("{base}/{}", encoded.join("/"))
    }

    fn request(&self, url: &str, range: &str) -> reqwest::RequestBuilder {
        let mut req = self.client.get(url).header(reqwest::header::RANGE, range);
        if let Some(user) = &self.cfg.user {
            req = req.basic_auth(user, self.cfg.password.as_deref());
        }
        for (k, v) in &self.extra_headers {
            req = req.header(k.as_str(), v.as_str());
        }
        req
    }

    /// Sends a range request, retrying busy and failing answers. The permit
    /// is held for as long as the caller reads the body.
    fn link_ttl(&self) -> Duration {
        Duration::from_secs(self.tuning().link_cache_secs.unwrap_or(1800) as u64)
    }

    /// The URL `path` last redirected to, while fresh.
    fn cached_link(&self, path: &str) -> Option<String> {
        let ttl = self.link_ttl();
        if ttl.is_zero() {
            return None;
        }
        let mut links = self.links.lock().unwrap();
        match links.get(path) {
            Some((u, at)) if at.elapsed() < ttl => Some(u.clone()),
            Some(_) => {
                links.remove(path);
                None
            }
            None => None,
        }
    }

    fn remember_link(&self, path: &str, asked: &str, res: &reqwest::Response) {
        let landed = res.url().as_str();
        if landed == asked || self.link_ttl().is_zero() {
            return;
        }
        let mut links = self.links.lock().unwrap();
        if links.len() > 20_000 {
            let ttl = self.link_ttl();
            links.retain(|_, (_, at)| at.elapsed() < ttl);
        }
        links.insert(path.to_string(), (landed.to_string(), Instant::now()));
    }

    /// One read straight from a cached CDN link; any failure forgets the link (the caller then
    /// asks the source again).
    async fn send_direct(
        &self,
        path: &str,
        link: &str,
        range: &str,
    ) -> Option<(reqwest::Response, OwnedSemaphorePermit)> {
        let permit = self
            .permits
            .clone()
            .acquire_owned()
            .await
            .expect("semaphore never closes");
        let sent = Instant::now();
        // No source credentials: the link is a different host.
        match self
            .client
            .get(link)
            .header(reqwest::header::RANGE, range)
            .send()
            .await
        {
            Ok(res) if matches!(res.status().as_u16(), 200 | 206) => {
                self.health.success(sent.elapsed());
                Some((res, permit))
            }
            _ => {
                self.links.lock().unwrap().remove(path);
                None
            }
        }
    }

    /// New range requests this source has sent upstream since start.
    pub fn upstream_requests(&self) -> u64 {
        self.upstream.load(std::sync::atomic::Ordering::Relaxed)
    }

    async fn send(
        &self,
        path: &str,
        range: String,
    ) -> Result<(reqwest::Response, OwnedSemaphorePermit)> {
        // `..` would climb out of the source's base path on its host (URLs resolve dot segments),
        // and control characters have no business in a path.
        if !safe_remote_path(path) {
            return Err(SourceError::BadPath(path.to_string()));
        }
        let n = self
            .upstream
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        tracing::debug!(source = %self.cfg.name, path, %range, n, "upstream range request");
        if let Some(link) = self.cached_link(path) {
            if let Some(hit) = self.send_direct(path, &link, &range).await {
                return Ok(hit);
            }
        }
        let url = self.url(path);
        let mut delay = Duration::from_millis(500);
        let mut last = SourceError::Request(url.clone(), "no attempt".into());
        for attempt in 1..=ATTEMPTS {
            match self.health.peek() {
                health::Gate::Open => return Err(SourceError::CircuitOpen(self.cfg.name.clone())),
                health::Gate::Wait(d) => tokio::time::sleep(d).await,
                health::Gate::Go => {}
            }
            self.pace().await;
            let permit = self
                .permits
                .clone()
                .acquire_owned()
                .await
                .expect("semaphore never closes");
            // Asked only now, right before sending: a request that claimed the one half-open test
            // and then waited in the budget or for a connection (or was dropped there) kept the
            // whole source refused.
            match self.health.gate() {
                health::Gate::Open => return Err(SourceError::CircuitOpen(self.cfg.name.clone())),
                health::Gate::Wait(_) | health::Gate::Go => {}
            }
            let sent = Instant::now();
            self.note_request();
            match self.request(&url, &range).send().await {
                Ok(res) => {
                    let status = res.status().as_u16();
                    self.learn_from(status, res.headers());
                    if status == 200 || status == 206 {
                        self.health.success(sent.elapsed());
                        self.remember_link(path, &url, &res);
                        return Ok((res, permit));
                    }
                    if status == 404 || status == 410 {
                        self.health.neutral();
                        return Err(SourceError::NotFound(path.to_string()));
                    }
                    let retry_after = res
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<u64>().ok())
                        .map(|s| Duration::from_secs(s.min(60)));
                    last = SourceError::Status(url.clone(), status);
                    if status == 429 || (status == 503 && retry_after.is_some()) {
                        self.health.throttled(retry_after);
                    } else if status >= 500 {
                        if self.health.failure() {
                            tracing::warn!(source = %self.cfg.name, "{} failing (it answered {status}); pausing it for a moment", self.cfg.name);
                        }
                    } else {
                        self.health.neutral();
                        return Err(last);
                    }
                    drop(permit);
                    if attempt < ATTEMPTS {
                        tokio::time::sleep(
                            retry_after.unwrap_or(delay).min(Duration::from_secs(10)),
                        )
                        .await;
                    }
                }
                Err(e) => {
                    if self.health.failure() {
                        tracing::warn!(source = %self.cfg.name, "{} failing ({e}); pausing it for a moment", self.cfg.name);
                    }
                    last = SourceError::Request(url.clone(), e.to_string());
                    drop(permit);
                    if attempt < ATTEMPTS {
                        tokio::time::sleep(delay).await;
                    }
                }
            }
            delay = (delay * 2).min(Duration::from_secs(8));
        }
        Err(last)
    }

    /// Waits for room in this source's request budget (`requests_per_minute`); background work
    /// (see [`limit::background`]) only gets half of it.
    pub async fn pace(&self) {
        // Background work stands aside entirely while the provider has recently pushed back, so
        // playback gets the whole (shared, per-account) budget; it resumes after ten calm minutes.
        while limit::is_background() && self.recently_busy() {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
        self.limit.acquire().await;
    }

    /// The request budget in force, requests per minute (`None` = no limit set or learned).
    pub fn requests_per_minute(&self) -> Option<u32> {
        self.limit.requests_per_minute()
    }

    /// The settings in force now (the config's, or what [`Source::tune`] last set).
    pub fn tuning(&self) -> Tuning {
        *self.tuning.read().unwrap()
    }

    /// Applies new per-source settings without a restart. The request budget changes at once;
    /// the others are used from the next request or file on.
    pub fn tune(&self, t: Tuning) {
        self.health.set_slow_ms(t.slow_ms.unwrap_or(8000));
        *self.tuning.write().unwrap() = t;
        self.apply_rate();
    }

    /// The budget in force: the lower of the one set by hand and the one learned.
    fn apply_rate(&self) {
        let set = self.tuning.read().unwrap().requests_per_minute;
        let learned = self.learner.lock().unwrap().learned();
        let rate = match (set, learned) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.limit.set_rate(rate);
    }

    /// The request budget learned from the provider's answers, if it has pushed back.
    pub fn learned_requests_per_minute(&self) -> Option<u32> {
        self.learner.lock().unwrap().learned()
    }

    /// Something else talking to this source (a library walk) was told "too many requests":
    /// lower the shared budget the same way.
    pub fn report_busy(&self) {
        let n = self.learner.lock().unwrap().busy(Instant::now());
        tracing::warn!(source = %self.cfg.name, "{} said it is busy; keeping to {n} requests a minute", self.cfg.name);
        self.apply_rate();
    }

    /// The provider said "too many requests" in the last ten minutes. Optional work (index
    /// builds, scans) should leave the whole budget to playback until it has been calm a while:
    /// the limit is usually per account, shared with whatever else (Plex, Tunarr) uses it.
    pub fn recently_busy(&self) -> bool {
        self.learner
            .lock()
            .unwrap()
            .busy_within(Instant::now(), std::time::Duration::from_secs(600))
    }

    /// Requests this source has sent in the last minute (what the learned budget is measured against).
    pub fn requests_last_minute(&self) -> u32 {
        self.learner
            .lock()
            .unwrap()
            .requests_last_minute(Instant::now())
    }

    /// Counts a request (from here or from a walk) toward the learned budget.
    pub fn note_request(&self) {
        self.learner.lock().unwrap().sent(Instant::now());
    }

    fn learn_from(&self, status: u16, headers: &reqwest::header::HeaderMap) {
        if let Some((n, w)) = learn::published_limit(headers) {
            // Bound first: an `if let` keeps the guard for its whole body, and apply_rate locks
            // the learner again (a std Mutex isn't re-entrant: that hung every request).
            let published = self.learner.lock().unwrap().published(n, w);
            if let Some(r) = published {
                tracing::info!(source = %self.cfg.name, "{} publishes a rate limit; keeping to {r} requests a minute", self.cfg.name);
                self.apply_rate();
            }
        }
        if status == 429 {
            self.report_busy();
        } else if status < 400 {
            let raised = self.learner.lock().unwrap().quiet(Instant::now());
            if let Some(r) = raised {
                tracing::info!(source = %self.cfg.name, "{} has been calm; allowing {r} requests a minute", self.cfg.name);
                self.apply_rate();
            }
        }
    }

    pub fn config(&self) -> &SourceConfig {
        &self.cfg
    }

    pub fn kind(&self) -> SourceKind {
        self.cfg.kind
    }

    pub fn start_chunk_seconds(&self) -> Option<f64> {
        self.tuning().start_chunk_seconds
    }

    /// The file on disk for a local source; `..` and absolute paths are refused.
    pub fn local_path(&self, path: &str) -> Result<std::path::PathBuf> {
        let root = self
            .cfg
            .root
            .as_ref()
            .ok_or_else(|| SourceError::BadPath(path.to_string()))?;
        let rel = std::path::Path::new(path.trim_start_matches('/'));
        if rel
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(SourceError::BadPath(path.to_string()));
        }
        Ok(root.join(rel))
    }

    /// Total size of a file (http: from a one-byte range request).
    pub async fn size(&self, path: &str) -> Result<u64> {
        if self.cfg.kind == SourceKind::Local {
            let file = self.local_path(path)?;
            let _permit = self
                .permits
                .clone()
                .acquire_owned()
                .await
                .expect("semaphore never closes");
            return blocking(path, move || std::fs::metadata(&file).map(|m| m.len())).await;
        }
        let (res, _permit) = self.send(path, "bytes=0-0".into()).await?;
        let total = res
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit('/').next())
            .and_then(|v| v.parse::<u64>().ok());
        match (res.status().as_u16(), total) {
            (206, Some(t)) => Ok(t),
            (200, _) => res
                .content_length()
                .ok_or_else(|| SourceError::NoSize(path.to_string())),
            _ => Err(SourceError::NoSize(path.to_string())),
        }
    }

    /// Reads `len` bytes at `offset`, and the file's total size when the source says.
    pub async fn read_with_total(
        &self,
        path: &str,
        offset: u64,
        len: usize,
    ) -> Result<(Bytes, Option<u64>)> {
        let mut stream = self
            .stream(path, offset, Some(offset + len.max(1) as u64 - 1))
            .await?;
        let total = stream.total_size();
        let mut buf = Vec::with_capacity(len);
        while let Some(chunk) = stream.next().await {
            buf.extend_from_slice(&chunk?);
            if buf.len() >= len {
                break;
            }
        }
        buf.truncate(len);
        Ok((Bytes::from(buf), total))
    }

    /// Reads `len` bytes at `offset` (fewer at the end of the file).
    pub async fn read(&self, path: &str, offset: u64, len: usize) -> Result<Bytes> {
        if len == 0 {
            return Ok(Bytes::new());
        }
        let started = Instant::now();
        let end = offset + len as u64 - 1;
        let mut stream = self.stream(path, offset, Some(end)).await?;
        let mut buf = Vec::with_capacity(len);
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            buf.extend_from_slice(&chunk);
            if buf.len() >= len {
                break;
            }
        }
        buf.truncate(len);
        tracing::debug!(source = %self.cfg.name, path, offset, len, ms = started.elapsed().as_millis() as u64, "read");
        Ok(Bytes::from(buf))
    }

    /// Opens a streaming read from `offset` to `end` (inclusive) or the end of the file.
    pub async fn stream(&self, path: &str, offset: u64, end: Option<u64>) -> Result<RangeStream> {
        if self.cfg.kind == SourceKind::Local {
            return self.stream_local(path, offset, end).await;
        }
        let range = match end {
            Some(e) => format!("bytes={offset}-{e}"),
            None => format!("bytes={offset}-"),
        };
        let (res, permit) = self.send(path, range).await?;
        // A server that ignores Range sends the whole file from byte 0
        let skip = if res.status().as_u16() == 200 {
            offset
        } else {
            0
        };
        let total = if res.status().as_u16() == 200 {
            res.content_length()
        } else {
            res.headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit('/').next())
                .and_then(|v| v.parse::<u64>().ok())
        };
        let url = self.url(path);
        let health = self.health.clone();
        let inner = res
            .bytes_stream()
            .map(move |r| {
                if let Ok(b) = &r {
                    health.add_bytes(b.len() as u64);
                }
                r.map_err(|e| SourceError::Request(url.clone(), e.to_string()))
            })
            .boxed();
        Ok(RangeStream {
            inner,
            _permit: permit,
            skip,
            total,
        })
    }
}

impl Source {
    /// Reads a local file in 1 MiB blocks on a blocking thread, handing each
    /// block over as it arrives. Stops when the reader is dropped.
    async fn stream_local(&self, path: &str, offset: u64, end: Option<u64>) -> Result<RangeStream> {
        let file = self.local_path(path)?;
        let permit = self
            .permits
            .clone()
            .acquire_owned()
            .await
            .expect("semaphore never closes");
        let name = path.to_string();
        let (f, total) = blocking(path, move || {
            let f = std::fs::File::open(&file)?;
            let len = f.metadata()?.len();
            Ok((f, len))
        })
        .await?;
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes>>(4);
        tokio::task::spawn_blocking(move || {
            use std::os::unix::fs::FileExt;
            let limit = end.map(|e| e + 1).unwrap_or(u64::MAX);
            let mut pos = offset;
            while pos < limit {
                let want = (limit - pos).min(1 << 20) as usize;
                let mut buf = vec![0u8; want];
                match f.read_at(&mut buf, pos) {
                    Ok(0) => break,
                    Ok(n) => {
                        buf.truncate(n);
                        pos += n as u64;
                        if tx.blocking_send(Ok(Bytes::from(buf))).is_err() {
                            break; // reader went away
                        }
                    }
                    Err(e) => {
                        let _ = tx.blocking_send(Err(SourceError::Io(name.clone(), e.to_string())));
                        break;
                    }
                }
            }
        });
        let inner = tokio_stream_from(rx);
        Ok(RangeStream {
            inner,
            _permit: permit,
            skip: 0,
            total: Some(total),
        })
    }
}

/// Runs a filesystem call on a blocking thread, mapping "not found".
async fn blocking<T: Send + 'static>(
    path: &str,
    f: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T> {
    let name = path.to_string();
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Err(SourceError::NotFound(name)),
        Ok(Err(e)) => Err(SourceError::Io(name, e.to_string())),
        Err(e) => Err(SourceError::Io(name, e.to_string())),
    }
}

fn tokio_stream_from(
    mut rx: tokio::sync::mpsc::Receiver<Result<Bytes>>,
) -> Pin<Box<dyn Stream<Item = Result<Bytes>> + Send>> {
    futures::stream::poll_fn(move |cx| rx.poll_recv(cx)).boxed()
}

/// A body being read from a source; holds its connection permit until dropped.
pub struct RangeStream {
    inner: Pin<Box<dyn Stream<Item = Result<Bytes>> + Send>>,
    _permit: OwnedSemaphorePermit,
    skip: u64,
    total: Option<u64>,
}

impl RangeStream {
    /// The whole file's size, when the source said (Content-Range, or the file itself).
    pub fn total_size(&self) -> Option<u64> {
        self.total
    }
}

impl Stream for RangeStream {
    type Item = Result<Bytes>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            match self.inner.as_mut().poll_next(cx) {
                Poll::Ready(Some(Ok(mut chunk))) if self.skip > 0 => {
                    let n = (self.skip as usize).min(chunk.len());
                    self.skip -= n as u64;
                    let _ = chunk.split_to(n);
                    if chunk.is_empty() {
                        continue;
                    }
                    return Poll::Ready(Some(Ok(chunk)));
                }
                other => return other,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(base: &str) -> Source {
        Source::new(SourceConfig {
            name: "t".into(),
            kind: SourceKind::Http,
            base_url: base.into(),
            root: None,
            user: None,
            password: None,
            max_connections: 2,
            start_chunk_seconds: None,
            slow_ms: None,
            link_cache_secs: None,
            requests_per_minute: None,
        })
        .unwrap()
    }

    /// Learning a published limit sets the rate, which locks the learner again: this used to
    /// deadlock (the guard from `if let` lived on) and froze every request to the source.
    #[test]
    fn learning_a_limit_does_not_deadlock() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let s = source("http://127.0.0.1:9");
            let mut h = reqwest::header::HeaderMap::new();
            h.insert("x-ratelimit-limit", "120".parse().unwrap());
            s.learn_from(200, &h);
            s.learn_from(429, &h);
            s.learn_from(200, &reqwest::header::HeaderMap::new());
            let _ = tx.send(s.learned_requests_per_minute());
        });
        let learned = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("learn_from must not deadlock");
        assert!(learned.is_some());
    }

    fn local(root: &std::path::Path) -> Source {
        Source::new(SourceConfig {
            name: "l".into(),
            kind: SourceKind::Local,
            base_url: String::new(),
            root: Some(root.into()),
            user: None,
            password: None,
            max_connections: 2,
            start_chunk_seconds: None,
            slow_ms: None,
            link_cache_secs: None,
            requests_per_minute: None,
        })
        .unwrap()
    }

    /// A bridge that redirects every file to a CDN path, and the CDN, which can be told to fail.
    async fn redirecting_server() -> (
        String,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<std::sync::atomic::AtomicBool>,
    ) {
        use axum::http::{header, HeaderMap, StatusCode};
        use axum::response::IntoResponse;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let bridge_hits = Arc::new(AtomicUsize::new(0));
        let cdn_down = Arc::new(AtomicBool::new(false));
        let (hits, down) = (bridge_hits.clone(), cdn_down.clone());
        let data: Arc<Vec<u8>> = Arc::new((0..100_000u32).map(|i| (i % 253) as u8).collect());
        let app = axum::Router::new()
            .route(
                "/dav/*p",
                axum::routing::get(move |axum::extract::Path(p): axum::extract::Path<String>| {
                    let hits = hits.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        (
                            StatusCode::FOUND,
                            [(header::LOCATION, format!("/cdn/{p}?sig=abc"))],
                        )
                            .into_response()
                    }
                }),
            )
            .route(
                "/cdn/*p",
                axum::routing::get(move |headers: HeaderMap| {
                    let (down, data) = (down.clone(), data.clone());
                    async move {
                        if down.load(Ordering::SeqCst) {
                            return StatusCode::FORBIDDEN.into_response();
                        }
                        let r = headers
                            .get(header::RANGE)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("bytes=0-")
                            .trim_start_matches("bytes=")
                            .to_string();
                        let (a, b) = r.split_once('-').unwrap();
                        let a: usize = a.parse().unwrap();
                        let b: usize = b.parse().unwrap_or(data.len() - 1).min(data.len() - 1);
                        (
                            StatusCode::PARTIAL_CONTENT,
                            [(
                                header::CONTENT_RANGE,
                                format!("bytes {a}-{b}/{}", data.len()),
                            )],
                            data[a..=b].to_vec(),
                        )
                            .into_response()
                    }
                }),
            );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/dav", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (base, bridge_hits, cdn_down)
    }

    #[tokio::test]
    async fn redirect_links_are_cached_and_dropped_when_they_fail() {
        use std::sync::atomic::Ordering;
        let (base, hits, down) = redirecting_server().await;
        let s = source(&base);
        assert_eq!(
            &s.read("shows/a.mkv", 10, 5).await.unwrap()[..],
            &[10, 11, 12, 13, 14]
        );
        assert_eq!(s.read("shows/a.mkv", 300, 3).await.unwrap().len(), 3);
        assert_eq!(s.size("shows/a.mkv").await.unwrap(), 100_000);
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "later reads go straight to the CDN link"
        );
        // the link stops working: the source is asked again, and the new link is used
        down.store(true, Ordering::SeqCst);
        assert!(s.read("shows/a.mkv", 0, 4).await.is_err());
        down.store(false, Ordering::SeqCst);
        assert_eq!(s.read("shows/a.mkv", 0, 4).await.unwrap().len(), 4);
        assert!(hits.load(Ordering::SeqCst) >= 2);
        // another file has its own link
        s.read("shows/b.mkv", 0, 1).await.unwrap();
        let before = hits.load(Ordering::SeqCst);
        s.read("shows/b.mkv", 1, 1).await.unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), before);
    }

    #[tokio::test]
    async fn local_reads_ranges_and_sizes() {
        let dir = std::env::temp_dir().join(format!("tachyon-src-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("shows")).unwrap();
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(dir.join("shows/ep 1.mkv"), &data).unwrap();
        let s = local(&dir);
        assert_eq!(s.size("shows/ep 1.mkv").await.unwrap(), 3_000_000);
        let got = s
            .read("/shows/ep 1.mkv", 1_500_000, 1_200_000)
            .await
            .unwrap();
        assert_eq!(&got[..], &data[1_500_000..2_700_000]);
        let tail = s.read("shows/ep 1.mkv", 2_999_990, 100).await.unwrap();
        assert_eq!(&tail[..], &data[2_999_990..]);
        assert!(matches!(
            s.size("shows/missing.mkv").await,
            Err(SourceError::NotFound(_))
        ));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn remote_paths_cannot_climb_out_of_the_base() {
        assert!(safe_remote_path("tvs/Show/S01E01.mkv"));
        assert!(safe_remote_path("/movies/A (2020)/a.mkv"));
        assert!(safe_remote_path("movies/Mr. Robot/x..y.mkv"));
        for bad in [
            "../etc/passwd",
            "tvs/../../admin",
            "a/./b",
            "%2e%2e/x",
            "a/%2E%2E/b",
            "a%2Fb",
            "x\u{0}y",
            "a\r\nb",
            "a/..%2f..%2fb",
        ] {
            assert!(!safe_remote_path(bad), "{bad}");
        }
    }

    #[test]
    fn local_paths_cannot_escape_the_root() {
        let s = local(std::path::Path::new("/media"));
        assert!(s.local_path("../etc/passwd").is_err());
        assert!(s.local_path("shows/../../etc").is_err());
        assert_eq!(
            s.local_path("/shows/a.mkv").unwrap(),
            std::path::PathBuf::from("/media/shows/a.mkv")
        );
    }

    #[test]
    fn urls_escape_each_segment_but_keep_slashes() {
        let s = source("http://host/dav/");
        assert_eq!(
            s.url("/anime/Attack on Titan (2013)/S01E01 [1080p] #1.mkv"),
            "http://host/dav/anime/Attack%20on%20Titan%20(2013)/S01E01%20%5B1080p%5D%20%231.mkv"
        );
    }
}
