//! Playback wiring: the transcode manager's view of this server (loopback stream URLs, the
//! open-index cache, source folder listings) and the background probe worker.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use tachyon_api::auth::Tokens;
use tachyon_catalog::Catalog;
use tachyon_playback::ffmpeg::{FfmpegCaps, FfmpegConfig, Hwaccel};
use tachyon_playback::worker::WorkerSettings;
use tachyon_playback::{Backend, FileFacts, PlaybackConfig, PlaybackService, Siblings};
use tachyon_source::SourceKind;

use crate::App;

const SEG: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// The playback-related part of the config file.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct PlaybackSettings {
    /// ffmpeg binary (name on PATH or a path).
    #[serde(default = "default_ffmpeg")]
    pub ffmpeg_path: String,
    /// ffprobe binary; default: next to ffmpeg, else on PATH.
    #[serde(default)]
    pub ffprobe_path: Option<String>,
    /// Where transcode segments and extracted subtitles go; default `<cache_dir>/transcode`.
    #[serde(default)]
    pub transcode_dir: Option<std::path::PathBuf>,
    /// `none`, `vaapi`, `qsv` or `nvenc`.
    #[serde(default = "default_hwaccel")]
    pub hwaccel: String,
    /// Render node for vaapi/qsv (`/dev/dri/renderD128`), or the GPU number for nvenc.
    #[serde(default)]
    pub hwaccel_device: Option<String>,
    /// Video re-encodes running at once.
    #[serde(default = "default_max_transcodes")]
    pub max_transcodes: usize,
    /// Files probed per minute by the background worker (0 = off).
    #[serde(default = "default_probe_per_minute")]
    pub probe_per_minute: u32,
    /// Secret that `tachyon worker` processes on other machines authenticate with. Setting it
    /// turns remote transcode workers on; absent or empty = off.
    #[serde(default)]
    pub worker_key: Option<String>,
    /// Give transcodes to a worker whenever one can take them (false: only when the local
    /// `max_transcodes` is reached).
    #[serde(default = "default_true")]
    pub prefer_workers: bool,
    /// A worker silent for this many seconds is dead and its jobs run here instead.
    #[serde(default = "default_worker_dead_secs")]
    pub worker_dead_secs: u64,
    /// A worker job that uploads no segment for this many seconds (twice that before its
    /// first one) is taken back.
    #[serde(default = "default_worker_stall_secs")]
    pub worker_stall_secs: u64,
    /// Let the server tell players to step down to a lower quality (a transcode) when playback
    /// struggles. Off by default: on a slow source a transcode reads the same slow file and
    /// adds an encode, so it made playback worse, not better.
    #[serde(default)]
    pub auto_step_down: bool,
}

fn default_true() -> bool {
    true
}
fn default_worker_dead_secs() -> u64 {
    15
}
fn default_worker_stall_secs() -> u64 {
    15
}

fn default_ffmpeg() -> String {
    "ffmpeg".into()
}
fn default_hwaccel() -> String {
    "none".into()
}
fn default_max_transcodes() -> usize {
    4
}
fn default_probe_per_minute() -> u32 {
    30
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        Self {
            ffmpeg_path: default_ffmpeg(),
            ffprobe_path: None,
            transcode_dir: None,
            hwaccel: default_hwaccel(),
            hwaccel_device: None,
            max_transcodes: default_max_transcodes(),
            probe_per_minute: default_probe_per_minute(),
            worker_key: None,
            auto_step_down: false,
            prefer_workers: true,
            worker_dead_secs: default_worker_dead_secs(),
            worker_stall_secs: default_worker_stall_secs(),
        }
    }
}

/// ffprobe next to ffmpeg when it is there.
pub fn ffprobe_for(ffmpeg: &str, explicit: Option<&str>) -> String {
    if let Some(p) = explicit {
        return p.to_string();
    }
    let p = std::path::Path::new(ffmpeg);
    if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        let sibling = dir.join("ffprobe");
        if sibling.exists() {
            return sibling.to_string_lossy().into_owned();
        }
    }
    "ffprobe".into()
}

/// Builds the transcode manager; None when ffmpeg can't be run.
/// `tokens` signs the stream tokens remote workers read files with.
pub async fn build(
    app: Arc<App>,
    settings: &PlaybackSettings,
    cache_dir: &std::path::Path,
    port: u16,
    tokens: Option<Tokens>,
) -> Option<Arc<PlaybackService>> {
    let hwaccel: Hwaccel = match settings.hwaccel.parse() {
        Ok(h) => h,
        Err(e) => {
            tracing::warn!("{e}; using software encoding");
            Hwaccel::None
        }
    };
    let caps = FfmpegCaps::detect(&settings.ffmpeg_path).await;
    if !caps.has_encoder("libx264")
        && !caps.has_encoder("h264_vaapi")
        && !caps.has_encoder("h264_nvenc")
        && !caps.has_encoder("h264_qsv")
    {
        tracing::warn!(
            "cannot run {} (or it has no H.264 encoder): playback stays direct-play only",
            settings.ffmpeg_path
        );
        return None;
    }
    if !caps.has_filter("zscale") {
        tracing::warn!("ffmpeg has no zscale filter: HDR will not be tone-mapped in software");
    }
    let ffmpeg = FfmpegConfig {
        path: settings.ffmpeg_path.clone(),
        hwaccel,
        device: settings.hwaccel_device.clone(),
        caps,
    };
    let dir = settings
        .transcode_dir
        .clone()
        .unwrap_or_else(|| cache_dir.join("transcode"));
    let mut cfg = PlaybackConfig::new(
        ffmpeg,
        ffprobe_for(&settings.ffmpeg_path, settings.ffprobe_path.as_deref()),
        dir,
    );
    cfg.max_transcodes = settings.max_transcodes.max(1);
    cfg.workers = worker_settings(settings);
    cfg.auto_step_down = settings.auto_step_down;
    if cfg.workers.is_some() {
        tracing::info!(
            prefer = settings.prefer_workers,
            "remote transcode workers enabled (tachyon worker --server ... --key ...)"
        );
    }
    tracing::info!(hwaccel = ?hwaccel, max_transcodes = cfg.max_transcodes, dir = %cfg.transcode_dir.display(), "ffmpeg playback enabled");
    Some(PlaybackService::new(
        cfg,
        Arc::new(LoopbackBackend { app, port, tokens }),
    ))
}

/// Reads go through this server's own `/stream`, so ffmpeg and ffprobe use the read-ahead and
/// the open-index cache like any player.
pub struct LoopbackBackend {
    pub app: Arc<App>,
    pub port: u16,
    pub tokens: Option<Tokens>,
}

/// How long a token handed to a transcode worker stays valid.
const WORKER_TOKEN_SECS: i64 = 2 * 3600;

/// The hub settings from the config; None without a `worker_key`.
pub fn worker_settings(s: &PlaybackSettings) -> Option<WorkerSettings> {
    let key = s
        .worker_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())?;
    let mut w = WorkerSettings::new(key);
    w.prefer = s.prefer_workers;
    w.dead_after = Duration::from_secs(s.worker_dead_secs.max(2));
    w.stall_after = Duration::from_secs(s.worker_stall_secs.max(2));
    Some(w)
}

/// A loopback URL read as background work (`?bg=1`): trickplay, loudness, intro detection and
/// posters read whole files, and on a rate-limited source they must not take a viewer's share.
pub fn background_url(url: String) -> String {
    format!("{url}?bg=1")
}

/// Like [`background_url`], for reads at scattered places (single frames): only the bytes asked
/// for come from the source, with no read-ahead.
pub fn sparse_url(url: String) -> String {
    format!("{url}?bg=1&sparse=1")
}

#[async_trait]
impl Backend for LoopbackBackend {
    fn loopback_url(&self, source: &str, path: &str) -> String {
        let enc: Vec<String> = path
            .trim_start_matches('/')
            .split('/')
            .map(|s| utf8_percent_encode(s, SEG).to_string())
            .collect();
        format!(
            "http://127.0.0.1:{}/stream/{}/{}",
            self.port,
            utf8_percent_encode(source, SEG),
            enc.join("/")
        )
    }

    fn stream_token(&self) -> Option<String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.tokens
            .as_ref()
            .map(|t| t.issue_stream(now, WORKER_TOKEN_SECS))
    }

    async fn keyframes(&self, source: &str, path: &str) -> Option<Vec<f64>> {
        let path = path.trim_start_matches('/');
        let mut entry = self.app.cache.get(source, path).await.ok()?;
        if entry.is_none() {
            // The index is what makes cutting segments cheap: build it now (once per file)
            self.app.prepare(source, path).await.ok()?;
            entry = self.app.cache.get(source, path).await.ok()?;
        }
        let e = entry?;
        if e.meta.format != tachyon_container::Format::Matroska {
            return None;
        }
        tachyon_container::mkv_keyframe_times(&e.ranges)
    }

    async fn prepare(&self, source: &str, path: &str) -> Option<u64> {
        // Opens the file the way ffprobe and ffmpeg will (one running read from the start, the
        // end fetched beside it) and builds its index from those same reads.
        match self.app.prepare(source, path).await {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!(source, path, "index before probe failed: {}", e.1);
                None
            }
        }
    }

    fn upstream_requests(&self, source: &str) -> u64 {
        self.app
            .source_opt(source)
            .map(|s| s.upstream_requests())
            .unwrap_or(0)
    }

    async fn list_dir(&self, source: &str, dir: &str) -> Option<Vec<String>> {
        let src = self.app.sources.get(source)?.clone();
        match src.kind() {
            SourceKind::Local => {
                let root = src.local_path(dir).ok()?;
                let mut rd = tokio::fs::read_dir(root).await.ok()?;
                let mut out = vec![];
                while let Ok(Some(e)) = rd.next_entry().await {
                    if let Ok(name) = e.file_name().into_string() {
                        out.push(name);
                    }
                }
                Some(out)
            }
            SourceKind::Http => {
                propfind_names(
                    &src.url(dir),
                    src.config().user.as_deref(),
                    src.config().password.as_deref(),
                )
                .await
            }
        }
    }

    async fn siblings(&self, source: &str, path: &str) -> Option<Siblings> {
        let pool = self.app.catalog.get()?.pool().clone();
        let path = path.trim_start_matches('/');
        let title: i64 = sqlx::query_scalar("SELECT f.title_id FROM files f JOIN sources s ON s.id = f.source_id WHERE s.name = $1 AND f.path = $2 AND f.title_id IS NOT NULL")
            .bind(source)
            .bind(path)
            .fetch_optional(&pool)
            .await
            .ok()??;
        let versions = tachyon_catalog::versions(&pool, &[title])
            .await
            .ok()?
            .remove(&title)?;
        // live health (the circuit breaker) rather than the value stored every minute
        let facts = |v: &tachyon_catalog::Version| FileFacts {
            source: v.source.clone(),
            path: v.path.clone(),
            size: v.size,
            duration_ms: v.duration_ms,
            edition: v.edition.clone(),
            down: self.app.source_down(&v.source),
        };
        let current = versions
            .iter()
            .find(|v| v.source == source && v.path.trim_start_matches('/') == path)
            .map(facts)?;
        let others = versions
            .iter()
            .filter(|v| !(v.source == source && v.path.trim_start_matches('/') == path))
            .map(facts)
            .collect();
        Some(Siblings { current, others })
    }

    async fn input_trouble(&self, source: &str, path: &str) -> Option<String> {
        if self.app.source_down(source) {
            return Some(format!("source {source} is down"));
        }
        self.app
            .recent_read_error(source, path)
            .map(|e| format!("reading {source}:{path} failed: {e}"))
    }

    async fn input_failed(&self, source: &str, path: &str, why: &str) {
        let Some(catalog) = self.app.catalog.get() else {
            return;
        };
        let file: Option<i64> = sqlx::query_scalar("SELECT f.id FROM files f JOIN sources s ON s.id = f.source_id WHERE s.name = $1 AND f.path = $2")
            .bind(source)
            .bind(path.trim_start_matches('/'))
            .fetch_optional(catalog.pool())
            .await
            .ok()
            .flatten();
        if let Some(id) = file {
            if let Ok(true) = catalog.file_failed(tachyon_catalog::FileId(id), why).await {
                tracing::warn!(%source, %path, "retired a copy its source keeps refusing (another copy plays instead)");
            }
        }
    }

    async fn fetch(&self, source: &str, path: &str, max_bytes: usize) -> anyhow::Result<Bytes> {
        let (source, path) = self.app.route(source, path.trim_start_matches('/'));
        let src = self
            .app
            .source_opt(source)
            .ok_or_else(|| anyhow::anyhow!("no source named {source}"))?;
        let size = src.size(path).await? as usize;
        Ok(src.read(path, 0, size.min(max_bytes)).await?)
    }
}

/// File names in a WebDAV folder (one PROPFIND, depth 1).
async fn propfind_names(
    url: &str,
    user: Option<&str>,
    password: Option<&str>,
) -> Option<Vec<String>> {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .expect("http client")
    });
    let url = format!("{}/", url.trim_end_matches('/'));
    let mut req = client
        .request(reqwest::Method::from_bytes(b"PROPFIND").ok()?, &url)
        .header("Depth", "1")
        .header("Content-Type", "application/xml")
        .body(r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/></d:prop></d:propfind>"#);
    if let Some(u) = user {
        req = req.basic_auth(u, password);
    }
    let res = req.send().await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    let entries = tachyon_ingest::parse_multistatus(&res.text().await.ok()?).ok()?;
    Some(
        entries
            .into_iter()
            .filter(|e| !e.is_dir)
            .filter_map(|e| e.href.rsplit('/').next().map(str::to_string))
            .filter(|n| !n.is_empty())
            .collect(),
    )
}

/// A file the probe worker can take: id, source name, path.
type ToProbe = (i64, String, String);

/// One indexed file of each episode people watch next, nearest first, when none of its files was probed:
/// until one is, the length is unknown and no scan (intros, previews, volume) can take the episode.
async fn next_up_to_probe(catalog: &Catalog) -> Result<Vec<ToProbe>, sqlx::Error> {
    sqlx::query_as(&format!(
        "WITH {}
         SELECT id, name, path FROM (
             SELECT DISTINCT ON (u.id) f.id, s.name, f.path, u.rn, u.last_played FROM upcoming u
             JOIN files f ON f.title_id = u.id AND f.state = 'available' AND f.probed_at IS NULL
             JOIN sources s ON s.id = f.source_id
             WHERE EXISTS (SELECT 1 FROM index_entries ie WHERE ie.file_id = f.id AND ie.kind = 'open_index')
               AND NOT EXISTS (SELECT 1 FROM files p WHERE p.title_id = u.id AND p.state = 'available'
                               AND p.duration_ms > 0
                               AND EXISTS (SELECT 1 FROM index_entries ie WHERE ie.file_id = p.id AND ie.kind = 'open_index'))
             ORDER BY u.id, f.size DESC) x
         ORDER BY rn, last_played DESC, id LIMIT 500",
        crate::analysis::UPCOMING
    ))
    .fetch_all(catalog.pool())
    .await
}

/// Probes files that already have a cached open index (cheap: the header is local) at a
/// bounded rate, and stores the tracks in the catalog. What people watch next goes first.
pub fn spawn_probe_worker(
    catalog: Catalog,
    app: Arc<App>,
    playback: Arc<PlaybackService>,
    per_minute: u32,
) {
    if per_minute == 0 {
        return;
    }
    tokio::spawn(async move {
        let pause = Duration::from_secs_f64(60.0 / per_minute as f64);
        let mut failed: HashSet<i64> = HashSet::new();
        let mut names: std::collections::HashMap<i64, String> = Default::default();
        loop {
            let mut todo = next_up_to_probe(&catalog).await.unwrap_or_else(|e| {
                tracing::warn!("probe worker, next up: {e}");
                vec![]
            });
            todo.retain(|f| !failed.contains(&f.0));
            if todo.is_empty() {
                // the rest, oldest first
                let rest = match catalog.files_needing_probe(2000).await {
                    Ok(t) => t,
                    Err(e) => {
                        tracing::warn!("probe worker: {e}");
                        tokio::time::sleep(Duration::from_secs(60)).await;
                        continue;
                    }
                };
                for f in rest.into_iter().filter(|f| !failed.contains(&f.id.0)) {
                    let name = match names.get(&f.source_id.0) {
                        Some(n) => n.clone(),
                        None => match catalog.source(f.source_id).await {
                            Ok(Some(s)) => {
                                names.insert(f.source_id.0, s.name.clone());
                                s.name
                            }
                            _ => continue,
                        },
                    };
                    todo.push((f.id.0, name, f.path));
                }
            }
            let mut did = false;
            let round = std::time::Instant::now();
            for (id, name, path) in todo {
                // new next-up files don't wait for a long round
                if round.elapsed() > Duration::from_secs(300) {
                    break;
                }
                let watched = app
                    .sources
                    .get(&name)
                    .is_some_and(|s| crate::analysis::watched_remote(&app, s));
                if watched || !app.has_index(&name, &path).await {
                    continue;
                }
                did = true;
                let id = tachyon_catalog::FileId(id);
                match playback.probe_in_background(&name, &path).await {
                    Ok(p) => {
                        let streams = tachyon_api::stream_infos(&p);
                        if let Err(e) = catalog
                            .record_probe(id, p.duration_ms.unwrap_or(0), &p.container, &streams)
                            .await
                        {
                            tracing::warn!(%path, "storing probe: {e}");
                            failed.insert(id.0);
                        } else if let Err(e) = catalog
                            .record_chapters(id, &tachyon_api::chapter_rows(&p))
                            .await
                        {
                            tracing::warn!(%path, "storing chapters: {e}");
                        }
                    }
                    Err(e) => {
                        tracing::debug!(%path, "probe failed: {e}");
                        failed.insert(id.0);
                    }
                }
                tokio::time::sleep(pause).await;
            }
            if !did {
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        }
    });
}
