//! Tachyon server (Phase 0): serves any byte range of any file on any source,
//! stitched from the open-index cache and read-ahead from the source.
//!
//! - `GET|HEAD /stream/{source}/{path}`: the file, with HTTP range support.
//! - `POST /index/{source}/{path}?start_chunk_mb=N`: builds and stores its open index.
//! - `DELETE /index/{source}/{path}`: forgets it (to measure cold starts).
//! - `GET /stats`: open files and source connections.

mod admin_hooks;
mod ai_match;
mod ai_tasks;
mod analysis;
mod api;
mod canary;
mod catalog_cli;
mod copy;
mod course_ai;
mod course_covers;
mod events;
mod fairshare;
mod focus;
mod hdhr_http;
mod indexer;
mod livetv;
mod logging;
mod media_job;
mod metadata_cli;
mod nats;
mod pacing;
mod playback;
mod posters;
mod predub;
mod prefetch;
mod readahead;
mod resume_frames;
mod source_speed;
mod worker;

use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use bytes::Bytes;
use clap::{Parser, Subcommand};
use readahead::{OpenFile, ReadaheadConfig};
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tachyon_container::RangeRead;
use tachyon_index_cache::{Entry, IndexCache};
use tachyon_source::{Source, SourceConfig, SourceError};

#[derive(Debug, Deserialize)]
struct Config {
    #[serde(default = "default_listen")]
    listen: String,
    cache_dir: PathBuf,
    /// Read-ahead segment size.
    #[serde(default = "default_segment_mb")]
    segment_mb: u64,
    /// Segments fetched ahead of the one being read.
    #[serde(default = "default_window")]
    prefetch_segments: u64,
    /// Connections one stream may use at once: one, and a second when a viewer runs dry on it (1 = never).
    #[serde(default = "default_parallel")]
    parallel_per_stream: usize,
    /// Media bytes after the header cached with each index (0 = index only).
    #[serde(default)]
    start_chunk_mb: u64,
    /// Or: seconds of media cached after the header, sized from each file's
    /// bitrate (a source's own `start_chunk_seconds` wins). Takes precedence
    /// over `start_chunk_mb` when set.
    #[serde(default)]
    start_chunk_seconds: f64,
    /// Build the index in the background the first time a file is opened.
    #[serde(default = "default_true")]
    auto_index: bool,
    #[serde(default)]
    sources: Vec<SourceConfig>,
    /// Postgres URL of the catalog. Enables `/api/v1`, the web app and stream auth.
    #[serde(default)]
    database_url: Option<String>,
    /// Secret for signing API tokens (hex or any string). Required with `database_url`.
    #[serde(default)]
    token_key: Option<String>,
    /// Token lifetime in days.
    #[serde(default = "default_token_days")]
    token_days: i64,
    /// The built web app (`web/dist`), served at `/` with SPA fallback.
    #[serde(default)]
    web_dir: Option<PathBuf>,
    /// Shared secret for `POST /api/v1/events` from other machines (loopback needs none).
    #[serde(default)]
    ingest_key: Option<String>,
    /// Absolute local path prefixes and the source each maps to, for path-only events.
    #[serde(default)]
    path_map: Vec<events::PathMap>,
    /// Open indexes built at once by the priority indexer (0 = off).
    #[serde(default = "default_index_workers")]
    index_workers: usize,
    /// Hours between full re-syncs of every source (0 = off).
    #[serde(default = "default_reconcile_hours")]
    reconcile_hours: f64,
    /// Optional NATS JetStream intake for file events (`[nats]`).
    #[serde(default)]
    nats: Option<nats::NatsConfig>,
    /// Artwork cache (originals and resized variants); default `<cache_dir>/art`.
    #[serde(default)]
    art_dir: Option<PathBuf>,
    /// Plex server to migrate from (`tachyon metadata plex-import`).
    #[serde(default)]
    plex_url: Option<String>,
    #[serde(default)]
    plex_token: Option<String>,
    /// How Plex file paths map to Tachyon sources: `[[plex_path_rules]]` with
    /// `plex_prefix`, `source`, optional `strip` and `add`.
    #[serde(default)]
    plex_path_rules: Vec<tachyon_metadata::PathRule>,
    /// Enables TMDB enrichment (and the background worker with `database_url`).
    #[serde(default)]
    tmdb_api_key: Option<String>,
    /// Optional metadata sources, each off without its key or switch: `omdb_api_key` (IMDb,
    /// Rotten Tomatoes, Metacritic ratings), `fanart_api_key` (logos, clear art, banners),
    /// `anilist` (anime titles and absolute numbering). `metadata_language` (default `en-US`) and
    /// `metadata_country` (age ratings; default AU, then US) shape what TMDB returns.
    #[serde(default)]
    omdb_api_key: Option<String>,
    #[serde(default)]
    fanart_api_key: Option<String>,
    #[serde(default)]
    metadata_language: Option<String>,
    #[serde(default)]
    metadata_country: Option<String>,
    #[serde(default)]
    anilist: bool,
    /// ffmpeg playback: `ffmpeg_path`, `ffprobe_path`, `transcode_dir`, `hwaccel`,
    /// `hwaccel_device`, `max_transcodes`, `probe_per_minute`.
    #[serde(flatten)]
    playback: playback::PlaybackSettings,
    /// Most scrub-preview thumbnail sheets started per hour: absent = automatic (the server finds
    /// its own pace), 0 = off; stored in `trickplay_dir`.
    #[serde(default)]
    trickplay_per_hour: Option<u32>,
    /// Posters made from the video, per hour, for titles without one (0 = off).
    #[serde(default = "default_posters_per_hour")]
    posters_per_hour: u32,
    /// Most episodes and films analysed per hour for intro and credits markers: absent =
    /// automatic, 0 = off.
    #[serde(default)]
    markers_per_hour: Option<u32>,
    /// Most files per hour measured for volume levelling (EBU R128 from a few sampled windows):
    /// absent = automatic, 0 = off.
    #[serde(default)]
    loudness_per_hour: Option<u32>,
    /// Where trickplay sheets go; default `<cache_dir>/trickplay`.
    #[serde(default)]
    trickplay_dir: Option<PathBuf>,
    /// Live TV and DVR: `[[tuners]]`, `recordings_dir`, `recording_container`,
    /// `guide_refresh_hours`, `dvr_pad_before_secs`, `dvr_pad_after_secs`, `live_dir`.
    #[serde(flatten)]
    livetv: livetv::LiveTvSettings,
    /// Music, photos and books: `enabled`, `tag_workers`, `files_per_minute`, `read_budget_mb`, `online_lookups`.
    #[serde(default)]
    media: media_job::MediaSettings,
    /// Name shown to Jellyfin apps (`/System/Info/Public`, discovery); default `tachyon`.
    #[serde(default)]
    server_name: Option<String>,
    /// Answer Jellyfin client auto-discovery probes on UDP 7359 (needs `database_url`).
    #[serde(default = "default_true")]
    jellyfin_discovery: bool,
    /// Let Tachyon apps find this server on the home network: mDNS (`_tachyon._tcp`) and a UDP
    /// probe on 7391 (needs `database_url`).
    #[serde(default = "default_true")]
    network_discovery: bool,
    /// Base URL to announce in discovery replies instead of the LAN address (reverse proxy).
    #[serde(default)]
    jellyfin_public_url: Option<String>,
    /// Bring-your-own-LLM defaults (`[ai]`: `provider`, `base_url`, `model`, `api_key`,
    /// `stt_provider`, `stt_base_url`, `stt_model`, `stt_api_key`, `stt_language`,
    /// `tts_provider`, `tts_base_url`, `tts_model`, `tts_api_key`, `tts_voice`, `tts_region`,
    /// `dubbing_cache_path`, `timeout_secs`, `retries`). Everything stays off until features are turned on in the
    /// admin panel, which also overrides these.
    #[serde(default)]
    ai: tachyon_ai::FileConfig,
    /// Where people reach this server from outside, e.g. `https://tachyon.example.com`. Shown in
    /// the admin panel's Remote access page and used in invite links. The `public_url` saved in the
    /// admin panel wins.
    #[serde(default)]
    public_url: Option<String>,
    /// Reverse proxies (addresses or CIDR ranges) whose `X-Forwarded-For` is believed. Default:
    /// this machine only (`127.0.0.0/8`, `::1`). `[]` trusts none.
    #[serde(default)]
    trusted_proxies: Option<Vec<String>>,
    /// Bitrate cap (kbps) for clients outside the local network (RFC 1918, loopback, ULA); 0 = none.
    /// The admin panel's setting wins once saved.
    #[serde(default)]
    remote_max_bitrate_kbps: u32,
    /// Ask GitHub for the latest release every 12 hours and show a notice in the admin panel.
    #[serde(default = "default_true")]
    update_check: bool,
}

fn default_index_workers() -> usize {
    4
}

fn default_posters_per_hour() -> u32 {
    // Twelve frames each, while nobody is watching: about eight source reads a minute.
    40
}

fn default_reconcile_hours() -> f64 {
    12.0
}

impl Config {
    /// The metadata settings the worker and `tachyon metadata` use.
    fn metadata(&self) -> tachyon_metadata::MetadataConfig {
        tachyon_metadata::MetadataConfig {
            tmdb_api_key: self.tmdb_api_key.clone(),
            omdb_api_key: self.omdb_api_key.clone(),
            fanart_api_key: self.fanart_api_key.clone(),
            metadata_language: self.metadata_language.clone(),
            metadata_country: self.metadata_country.clone(),
            anilist: self.anilist,
            ..Default::default()
        }
    }

    fn trickplay_dir(&self) -> PathBuf {
        self.trickplay_dir
            .clone()
            .unwrap_or_else(|| self.cache_dir.join("trickplay"))
    }

    /// The recordings folder is a local source (`recordings`), added here when the config has none.
    fn with_recordings_source(mut self) -> Self {
        if let Some(dir) = &self.livetv.recordings_dir {
            if !self
                .sources
                .iter()
                .any(|s| s.name == livetv::RECORDINGS_SOURCE)
            {
                self.sources.push(livetv::recordings_source(dir));
            }
        }
        self
    }

    fn remote(&self) -> anyhow::Result<tachyon_api::remote::RemoteConfig> {
        Ok(tachyon_api::remote::RemoteConfig {
            public_url: self
                .public_url
                .as_deref()
                .map(|u| u.trim().trim_end_matches('/').to_owned())
                .filter(|u| !u.is_empty()),
            trusted_proxies: tachyon_api::remote::parse_proxies(self.trusted_proxies.as_deref())
                .map_err(|e| anyhow::anyhow!("trusted_proxies: {e}"))?,
            remote_max_bitrate_kbps: self.remote_max_bitrate_kbps,
            update_check: self.update_check,
        })
    }

    fn art_dir(&self) -> PathBuf {
        self.art_dir
            .clone()
            .unwrap_or_else(|| self.cache_dir.join("art"))
    }
}

fn default_token_days() -> i64 {
    90
}

fn default_listen() -> String {
    "0.0.0.0:8790".into()
}
fn default_segment_mb() -> u64 {
    8
}
fn default_window() -> u64 {
    4
}
fn default_parallel() -> usize {
    // The most connections one stream may read ahead over; it uses what the file needs and its
    // share of the source allows, up to this (see fairshare.rs).
    6
}
fn default_true() -> bool {
    true
}

#[derive(Parser)]
#[command(
    name = "tachyon",
    version = env!("TACHYON_VERSION_LONG"),
    about = "Tachyon media server (Phase 0 prototype)"
)]
struct Cli {
    #[arg(long, short, env = "TACHYON_CONFIG", default_value = "tachyon.toml")]
    config: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the server.
    Serve,
    /// Create the look-only diagnostics account (for a support bot), or give it a new password.
    /// The password is read from the TACHYON_DIAGNOSTICS_PASSWORD environment variable, so it
    /// never appears in the process list or shell history.
    DiagnosticsAccount {
        /// The account's username.
        #[arg(long, default_value = "diagnostics")]
        name: String,
    },
    /// Put a database backup back (Settings, Backups). Stop the server first: everything in the
    /// database is replaced by what the backup holds.
    RestoreBackup {
        /// A `tachyon-….sql.gz` file.
        file: PathBuf,
    },
    /// Run a stateless transcode worker for a Tachyon server (see docs: "Transcode workers").
    Worker(worker::WorkerArgs),
    /// Build and store the open index of one file, and print what it cost.
    Index {
        #[arg(long)]
        source: String,
        #[arg(long)]
        path: String,
        #[arg(long)]
        start_chunk_mb: Option<u64>,
    },
    /// Index every file listed (one path per line), many at once. Files already
    /// indexed are skipped, so it can be stopped and run again.
    IndexAll {
        #[arg(long)]
        source: String,
        /// File with one path (relative to the source) per line.
        #[arg(long)]
        list: PathBuf,
        /// Files indexed at once (each takes a few requests to the source).
        #[arg(long, default_value_t = 6)]
        parallel: usize,
        /// Rebuild entries that already exist.
        #[arg(long)]
        force: bool,
        /// Start chunk per file in MB (0 = index only); default: the configured one.
        #[arg(long)]
        start_chunk_mb: Option<u64>,
    },
    /// Create or update a library and the path prefixes that feed it.
    Library {
        #[arg(long)]
        name: String,
        /// movies, shows, anime or mixed.
        #[arg(long)]
        kind: String,
        /// Path prefix (whole segments, any case); repeatable.
        #[arg(long = "prefix", required = true)]
        prefixes: Vec<String>,
        /// Only these sources (default: all); repeatable.
        #[arg(long = "source")]
        sources: Vec<String>,
    },
    /// Metadata: Plex migration, TMDB enrichment, status.
    Metadata {
        #[command(subcommand)]
        cmd: MetadataCmd,
    },
    /// Add a source's files to the catalog, from a path list or by walking the source.
    Ingest {
        #[arg(long)]
        source: String,
        /// `path` or `size<TAB>path` per line, relative to the source.
        #[arg(long)]
        list: Option<PathBuf>,
        #[arg(long, default_value_t = 2000)]
        batch: usize,
    },
}

#[derive(Subcommand)]
enum MetadataCmd {
    /// Import metadata, artwork and watch history from the Plex server in the config.
    PlexImport {
        /// Profile that receives the watch history (default: the first profile).
        #[arg(long)]
        profile: Option<String>,
        /// Match and count only; write nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Enrich titles from TMDB: unenriched ones, one title (and its show), or everything.
    Refresh {
        #[arg(long)]
        title: Option<i64>,
        #[arg(long)]
        all: bool,
    },
    /// How much of the catalog has metadata and artwork.
    Status,
}

struct App {
    sources: HashMap<String, Arc<Source>>,
    cache: IndexCache,
    readahead: Arc<ReadaheadConfig>,
    start_chunk: u64,
    start_chunk_seconds: f64,
    auto_index: bool,
    open: Mutex<HashMap<(String, String), Arc<OpenFile>>>,
    /// Sizes of files seen before (source, path): lets the next open fetch head and tail together.
    size_hints: Mutex<HashMap<(String, String), u64>>,
    /// Index builds running now; each says when it is done (true).
    indexing: Mutex<HashMap<(String, String), tokio::sync::watch::Sender<bool>>>,
    hooks: std::sync::OnceLock<Arc<api::Hooks>>,
    /// The catalog, when configured: used to find identical copies for failover.
    catalog: std::sync::OnceLock<tachyon_catalog::Catalog>,
    /// Files whose reads failed recently (what the HLS sessions ask about when ffmpeg dies).
    read_errors: Mutex<HashMap<(String, String), (Instant, String)>>,
    /// Friends' Plex servers: their files are read through sources that come and go at runtime.
    friends: std::sync::OnceLock<Arc<tachyon_plexfriends::PlexFriends>>,
    /// Local folders that are remote storage mounted here (a `path_map` names the source that
    /// serves them): (local source, folder, that source). Reads go to that source instead, so
    /// they keep its rate limit and skip the mount's own cache and read-ahead.
    redirects: Vec<(String, String, String)>,
    /// How fast background reads (`?bg=1`) go: what the analysis pacing measures.
    bg_meter: Arc<pacing::BgMeter>,
    /// Files the health canary's test plays are transcoding: their reads are not a viewer.
    canary_files: Arc<canary::Files>,
    /// The files people are playing (their sessions, not their reads).
    viewers: Arc<tachyon_api::viewers::Viewers>,
}

/// Reads one file of a source, for the index builder.
struct SourceFile {
    source: Arc<Source>,
    path: String,
}

#[async_trait::async_trait]
impl RangeRead for SourceFile {
    async fn read_at(&self, offset: u64, len: usize) -> anyhow::Result<Bytes> {
        Ok(self.source.read(&self.path, offset, len).await?)
    }

    async fn read_head(&self, len: usize) -> anyhow::Result<(Bytes, Option<u64>)> {
        Ok(self.source.read_with_total(&self.path, 0, len).await?)
    }
}

/// An index build in progress; dropping it tells everyone waiting.
struct BuildGuard {
    app: Arc<App>,
    key: (String, String),
}

impl BuildGuard {
    fn subscribe(&self) -> tokio::sync::watch::Receiver<bool> {
        self.app
            .indexing
            .lock()
            .unwrap()
            .get(&self.key)
            .map(|tx| tx.subscribe())
            .expect("build is registered")
    }
}

impl Drop for BuildGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.app.indexing.lock().unwrap().remove(&self.key) {
            let _ = tx.send(true);
        }
    }
}

/// Reads an open file through its read-ahead (and kept tail): the index builder uses it to
/// share the play's own requests instead of making new ones.
struct FileReader(Arc<OpenFile>);

#[async_trait::async_trait]
impl RangeRead for FileReader {
    async fn read_at(&self, offset: u64, len: usize) -> anyhow::Result<Bytes> {
        let f = &self.0;
        let end = (offset + len as u64).min(f.size);
        let mut pos = offset;
        let mut out = Vec::with_capacity(len);
        while pos < end {
            let want = end - pos;
            if let Some(b) = f.tail_slice(pos, want) {
                pos += b.len() as u64;
                out.extend_from_slice(&b);
                continue;
            }
            let n = pos / f.segment_bytes();
            f.ensure_window(n);
            let seg = f.segment(n);
            let b = seg
                .read(
                    pos - seg.start,
                    want.min(f.uncached_until(pos).saturating_sub(pos).max(1)),
                )
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
            anyhow::ensure!(!b.is_empty(), "source ended early");
            pos += b.len() as u64;
            out.extend_from_slice(&b);
        }
        Ok(Bytes::from(out))
    }

    async fn read_head(&self, len: usize) -> anyhow::Result<(Bytes, Option<u64>)> {
        Ok((self.read_at(0, len).await?, Some(self.0.size)))
    }
}

#[derive(serde::Serialize)]
struct IndexReport {
    source: String,
    path: String,
    size: u64,
    format: String,
    duration_ms: Option<u64>,
    tracks: Vec<String>,
    index_bytes: u64,
    start_chunk_bytes: u64,
    reads: u32,
    ms: u64,
}

impl App {
    fn source(&self, name: &str) -> Result<Arc<Source>, AppError> {
        self.source_opt(name)
            .ok_or_else(|| AppError(StatusCode::NOT_FOUND, format!("no source named {name}")))
    }

    /// A configured source, or a friend's Plex server's (those are added and removed while running).
    fn source_opt(&self, name: &str) -> Option<Arc<Source>> {
        self.sources
            .get(name)
            .cloned()
            .or_else(|| self.friends.get().and_then(|f| f.source(name)))
    }

    /// How much media to cache after a file's header.
    fn chunk_plan(&self, src: &Source, explicit: Option<u64>) -> tachyon_container::StartChunk {
        use tachyon_container::StartChunk;
        if let Some(b) = explicit {
            return if b > 0 {
                StartChunk::Bytes(b)
            } else {
                StartChunk::None
            };
        }
        let secs = src
            .start_chunk_seconds()
            .unwrap_or(self.start_chunk_seconds);
        if secs > 0.0 {
            StartChunk::Seconds(secs)
        } else if self.start_chunk > 0 {
            StartChunk::Bytes(self.start_chunk)
        } else {
            StartChunk::None
        }
    }

    /// The size the catalog has for a file (None: not catalogued, or a local file).
    async fn known_size(&self, source: &str, path: &str) -> Option<u64> {
        if self
            .sources
            .get(source)
            .is_some_and(|s| s.kind() == tachyon_source::SourceKind::Local)
        {
            return None;
        }
        if let Some(s) = self
            .size_hints
            .lock()
            .unwrap()
            .get(&(source.to_string(), path.trim_start_matches('/').to_string()))
        {
            return Some(*s);
        }
        let cat = self.catalog.get()?;
        let size: Option<i64> = sqlx::query_scalar("SELECT f.size FROM files f JOIN sources s ON s.id = f.source_id WHERE s.name = $1 AND f.path = $2 LIMIT 1")
            .bind(source)
            .bind(path.trim_start_matches('/'))
            .fetch_optional(cat.pool())
            .await
            .ok()
            .flatten();
        size.filter(|s| *s > 0).map(|s| s as u64)
    }

    /// The start chunk for a file someone is about to play: at least what ffprobe reads past
    /// the header (5 MB), so the probe and the first segment are served without a new request.
    fn warm_chunk(&self, source: &str) -> u64 {
        let plan = self
            .sources
            .get(source)
            .map(|s| self.chunk_plan(s, None))
            .unwrap_or(tachyon_container::StartChunk::None);
        plan.bytes(1 << 40, None).max(8 << 20)
    }

    fn remember_size(&self, source: &str, path: &str, size: u64) {
        let mut h = self.size_hints.lock().unwrap();
        if h.len() > 50_000 {
            h.clear();
        }
        h.insert(
            (source.to_string(), path.trim_start_matches('/').to_string()),
            size,
        );
    }

    /// Builds a file's open index (and start chunk) and stores it.
    /// `start_chunk`: bytes to cache after the header, or None for the configured default.
    ///
    /// When the file's size is known the head and the tail are fetched together (two requests
    /// at once), which is all the container walkers need for nearly every file.
    async fn build_index(
        self: &Arc<Self>,
        source: &str,
        path: &str,
        start_chunk: Option<u64>,
    ) -> anyhow::Result<IndexReport> {
        let (source, path) = self.route(source, path.trim_start_matches('/'));
        let src = self.source(source).map_err(|e| anyhow::anyhow!(e.1))?;
        // Someone (a play, the indexer, a title page) is building this file's index right now:
        // wait for that one. A second build would repeat the same slow requests.
        let _guard = match self.begin_build(source, path) {
            Ok(g) => g,
            Err(mut rx) => {
                let _ = tokio::time::timeout(Duration::from_secs(300), async {
                    while !*rx.borrow() && rx.changed().await.is_ok() {}
                })
                .await;
                if let Some(e) = self.cache.get(source, path.trim_start_matches('/')).await? {
                    return Ok(IndexReport {
                        source: source.into(),
                        path: path.into(),
                        size: e.meta.size,
                        format: format!("{:?}", e.meta.format),
                        duration_ms: e.meta.duration_ms,
                        tracks: e
                            .meta
                            .tracks
                            .iter()
                            .map(|t| format!("{} {}", t.kind, t.codec))
                            .collect(),
                        index_bytes: e.bytes(),
                        start_chunk_bytes: e.meta.start_chunk,
                        reads: 0,
                        ms: 0,
                    });
                }
                anyhow::bail!("the index build that was running for {path} did not finish");
            }
        };
        let plan = self.chunk_plan(&src, start_chunk);
        let mut prefetched = None;
        if let Some(size) = self.known_size(source, path).await {
            // header (about 1 MB) plus the start chunk, so the chunk needs no second request
            let head_len = (prefetch::HEAD_GUESS + plan.bytes(size, None))
                .max(tachyon_container::HEAD_BYTES as u64);
            prefetched = prefetch::Prefetch::fetch(
                src.clone(),
                path.trim_start_matches('/'),
                size,
                head_len,
            )
            .await?;
        }
        let report = match prefetched {
            Some(p) => self.finish_index(source, path, &p, plan, true).await?,
            None => {
                self.finish_index(
                    source,
                    path,
                    &SourceFile {
                        source: src,
                        path: path.to_string(),
                    },
                    plan,
                    true,
                )
                .await?
            }
        };
        Ok(report)
    }

    /// Builds the open index through `reader`, stores it, and (when `forget_open`) drops the
    /// open file so the next open uses the index.
    async fn finish_index(
        &self,
        source: &str,
        path: &str,
        reader: &dyn RangeRead,
        plan: tachyon_container::StartChunk,
        forget_open: bool,
    ) -> anyhow::Result<IndexReport> {
        let started = Instant::now();
        let idx = tachyon_container::open_index_with(reader, None, plan).await?;
        let size = idx.size;
        self.remember_size(source, path, size);
        let chunk = idx.start_chunk.clone();
        let entry = Entry::from_index(source, path, &idx, chunk);
        self.cache.put(&entry).await?;
        if forget_open {
            // Files already open keep their old view; the next open uses the index
            self.open
                .lock()
                .unwrap()
                .remove(&(source.to_string(), path.trim_start_matches('/').to_string()));
        }
        Ok(IndexReport {
            source: source.into(),
            path: path.into(),
            size,
            format: format!("{:?}", idx.format),
            duration_ms: idx.duration_ms,
            tracks: idx
                .tracks
                .iter()
                .map(|t| format!("{} {}", t.kind, t.codec))
                .collect(),
            index_bytes: idx.bytes(),
            start_chunk_bytes: entry.meta.start_chunk,
            reads: idx.reads,
            ms: started.elapsed().as_millis() as u64,
        })
    }

    /// The source and path a read really goes to: a remote mount's file is read from the source
    /// that serves the mount (see `redirects`).
    fn route<'a>(&'a self, source: &'a str, path: &'a str) -> (&'a str, &'a str) {
        for (from, folder, to) in &self.redirects {
            if from == source {
                if let Some(rest) = path
                    .strip_prefix(folder.as_str())
                    .and_then(|r| r.strip_prefix('/'))
                {
                    return (to.as_str(), rest);
                }
            }
        }
        (source, path)
    }

    /// Whether a file has its index, asked where its reads really go (see `route`).
    /// The start chunk stored with a file's index: None when the file has no index yet.
    async fn indexed_start_chunk(&self, source: &str, path: &str) -> Option<u64> {
        let (source, path) = self.route(source, path.trim_start_matches('/'));
        self.cache
            .get(source, path)
            .await
            .ok()
            .flatten()
            .map(|e| e.meta.start_chunk)
    }

    async fn has_index(&self, source: &str, path: &str) -> bool {
        let (source, path) = self.route(source, path.trim_start_matches('/'));
        self.cache.contains(source, path).await
    }

    async fn open(self: &Arc<Self>, source: &str, path: &str) -> Result<Arc<OpenFile>, AppError> {
        self.open_with(source, path, true).await
    }

    /// `warm`: start fetching the media after the cached start chunk while the header is read
    /// (what a player wants; a sparse background read wants only the bytes it asks for).
    async fn open_with(
        self: &Arc<Self>,
        source: &str,
        path: &str,
        warm: bool,
    ) -> Result<Arc<OpenFile>, AppError> {
        let path = path.trim_start_matches('/');
        let (source, path) = self.route(source, path);
        let path = path.to_string();
        let key = (source.to_string(), path.clone());
        if let Some(f) = self.open.lock().unwrap().get(&key) {
            return Ok(f.clone());
        }
        let src = self.source(source)?;
        // A build already asking the source for this file's head and tail: let it finish, then
        // the index serves the head (a second cold open would repeat the same slow requests).
        if let Some(mut rx) = self.build_running(source, &path) {
            let _ = tokio::time::timeout(Duration::from_secs(30), async {
                while !*rx.borrow() && rx.changed().await.is_ok() {}
            })
            .await;
        }
        // With an index, the size is known and nothing touches the source yet
        let entry = self
            .cache
            .get(source, &path)
            .await
            .map_err(AppError::internal)?;
        let file = match entry {
            Some(e) => {
                let size = e.meta.size;
                let media = e.meta.media_start + e.meta.start_chunk;
                let file = OpenFile::new(
                    src,
                    path.clone(),
                    size,
                    Some(Arc::new(e)),
                    self.readahead.clone(),
                );
                // Start fetching the media while the player reads the header from disk
                if warm && media < size {
                    file.warm_from(media);
                }
                file
            }
            None => {
                // No index yet. One request from the start of the file that carries on (it also
                // tells us the size) and, when the size is already known, the file's tail beside
                // it: a player reads the start, jumps to the end for the index, and comes back,
                // and none of that should wait for a second round trip to a slow source.
                let t0 = Instant::now();
                let hint = self.known_size(source, &path).await;
                let (first, tail) = match hint {
                    Some(sz) if sz > self.readahead.segment_bytes + prefetch::TAIL_BYTES => {
                        let at = sz - prefetch::TAIL_BYTES;
                        let (f, t) = tokio::join!(
                            src.stream(&path, 0, None),
                            src.read(&path, at, prefetch::TAIL_BYTES as usize)
                        );
                        (f.map_err(AppError::from)?, t.ok().map(|b| (at, b)))
                    }
                    _ => (
                        src.stream(&path, 0, None).await.map_err(AppError::from)?,
                        None,
                    ),
                };
                let size = first.total_size().ok_or_else(|| {
                    AppError(
                        StatusCode::BAD_GATEWAY,
                        format!("{source} did not say how big {path} is"),
                    )
                })?;
                self.remember_size(source, &path, size);
                let file = OpenFile::new(src, path.clone(), size, None, self.readahead.clone());
                if let Some((at, b)) = tail.filter(|(at, b)| at + b.len() as u64 == size) {
                    file.set_tail(at, b);
                }
                file.adopt_open(0, first);
                tracing::debug!(%source, %path, ms = t0.elapsed().as_millis() as u64, tail = file.tail_start() < size, "opened cold: head and tail together");
                if self.auto_index && is_video_path(&path) {
                    self.index_open(&file);
                }
                file
            }
        };
        self.open.lock().unwrap().insert(key, file.clone());
        Ok(file)
    }

    /// Builds the index of an open file from what it has already read (its head and tail),
    /// without asking the source again. Returns when the build is done; a build already
    /// running for the file is joined, not repeated.
    fn index_open(self: &Arc<Self>, file: &Arc<OpenFile>) -> tokio::sync::watch::Receiver<bool> {
        let guard = match self.begin_build(file.source.name(), &file.path) {
            Ok(g) => g,
            Err(rx) => return rx,
        };
        let rx = guard.subscribe();
        let app = self.clone();
        let file = file.clone();
        tokio::spawn(async move {
            let _guard = guard;
            let plan = app.chunk_plan(&file.source, None);
            let reader = FileReader(file.clone());
            let (source, path) = (file.source.name().to_string(), file.path.clone());
            match tokio::time::timeout(
                Duration::from_secs(120),
                app.finish_index(&source, &path, &reader, plan, false),
            )
            .await
            {
                Ok(Ok(r)) => {
                    tracing::info!(source = %r.source, path = %r.path, bytes = r.index_bytes, ms = r.ms, "indexed")
                }
                Ok(Err(e)) => tracing::warn!(%source, %path, "index failed: {e}"),
                Err(_) => tracing::warn!(%source, %path, "index timed out"),
            }
        });
        rx
    }

    /// Claims the right to build this file's index: Ok(guard) (done when dropped), or Err(rx)
    /// when a build is already running (rx turns true when it ends).
    fn begin_build(
        self: &Arc<Self>,
        source: &str,
        path: &str,
    ) -> Result<BuildGuard, tokio::sync::watch::Receiver<bool>> {
        let key = (source.to_string(), path.trim_start_matches('/').to_string());
        let mut running = self.indexing.lock().unwrap();
        if let Some(tx) = running.get(&key) {
            return Err(tx.subscribe());
        }
        let (tx, _) = tokio::sync::watch::channel(false);
        running.insert(key.clone(), tx);
        Ok(BuildGuard {
            app: self.clone(),
            key,
        })
    }

    /// The build running for this file, if any.
    fn build_running(
        &self,
        source: &str,
        path: &str,
    ) -> Option<tokio::sync::watch::Receiver<bool>> {
        self.indexing
            .lock()
            .unwrap()
            .get(&(source.to_string(), path.trim_start_matches('/').to_string()))
            .map(|tx| tx.subscribe())
    }

    /// The open file for a play (probe or ffmpeg), with its index built from the same reads.
    async fn prepare(self: &Arc<Self>, source: &str, path: &str) -> Result<Option<u64>, AppError> {
        let path = path.trim_start_matches('/');
        if let Some(e) = self
            .cache
            .get(source, path)
            .await
            .map_err(AppError::internal)?
        {
            return Ok(e.meta.duration_ms);
        }
        // An index build for this file is already asking the source (the indexer, a title page
        // warming it): wait for its answer instead of asking again.
        if let Some(mut rx) = self.build_running(source, path) {
            let _ = tokio::time::timeout(Duration::from_secs(120), async {
                while !*rx.borrow() && rx.changed().await.is_ok() {}
            })
            .await;
            if let Some(e) = self
                .cache
                .get(source, path)
                .await
                .map_err(AppError::internal)?
            {
                return Ok(e.meta.duration_ms);
            }
        }
        let file = self.open(source, path).await?;
        if file.index.is_none() {
            let mut rx = self.index_open(&file);
            let _ = tokio::time::timeout(Duration::from_secs(120), async {
                while !*rx.borrow() && rx.changed().await.is_ok() {}
            })
            .await;
        }
        Ok(self
            .cache
            .get(source, path)
            .await
            .ok()
            .flatten()
            .and_then(|e| e.meta.duration_ms))
    }

    /// Other copies of the same title with the same size (the same release on another
    /// provider), healthiest source first.
    async fn identical_copies(&self, source: &str, path: &str) -> Vec<(String, String)> {
        let Some(cat) = self.catalog.get() else {
            return vec![];
        };
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT s2.name, f2.path FROM files f JOIN sources s ON s.id = f.source_id
             JOIN files f2 ON f2.title_id = f.title_id AND f2.size = f.size AND f2.id <> f.id AND f2.state = 'available'
             JOIN sources s2 ON s2.id = f2.source_id
             WHERE s.name = $1 AND f.path = $2 AND f.title_id IS NOT NULL",
        )
        .bind(source)
        .bind(path.trim_start_matches('/'))
        .fetch_all(cat.pool())
        .await
        .unwrap_or_default();
        let mut rows: Vec<(String, String)> = rows
            .into_iter()
            .filter(|(s, _)| self.sources.contains_key(s))
            .collect();
        rows.sort_by_key(|(s, _)| {
            self.sources
                .get(s)
                .map(|src| src.health().state as u8)
                .unwrap_or(9)
        });
        rows
    }

    /// A read of this file failed: remember it for a while and forget the open file, so the
    /// next request starts from the source again (or an identical copy).
    fn note_read_error(&self, source: &str, path: &str, why: &str) {
        let path = path.trim_start_matches('/').to_string();
        self.open
            .lock()
            .unwrap()
            .remove(&(source.to_string(), path.clone()));
        let mut e = self.read_errors.lock().unwrap();
        e.retain(|_, (at, _)| at.elapsed() < READ_ERROR_MEMORY);
        e.insert(
            (source.to_string(), path),
            (Instant::now(), why.to_string()),
        );
    }

    /// The last read error of this file, when it is recent.
    fn recent_read_error(&self, source: &str, path: &str) -> Option<String> {
        let e = self.read_errors.lock().unwrap();
        e.get(&(source.to_string(), path.trim_start_matches('/').to_string()))
            .filter(|(at, _)| at.elapsed() < READ_ERROR_MEMORY)
            .map(|(_, why)| why.clone())
    }

    /// Whether a source is known to be down: unknown, in state down, or its circuit is open.
    fn source_down(&self, name: &str) -> bool {
        self.source_opt(name).is_none_or(|s| {
            let h = s.health();
            h.state == tachyon_source::health::State::Down || h.circuit_open
        })
    }

    /// Seconds a client should wait before asking again for a file on this source.
    fn retry_after_secs(&self, source: &str) -> u64 {
        match self.sources.get(source).map(|s| s.health()) {
            Some(h) if h.backing_off_ms > 0 => h.backing_off_ms.div_ceil(1000),
            Some(h) if h.circuit_open || h.state == tachyon_source::health::State::Down => 30,
            _ => 10,
        }
        .clamp(1, 120)
    }

    /// Opens another copy of the same file (same title and size on a source that is not
    /// tried yet), healthiest source first. Err(true): a copy exists but is failing (worth a
    /// retry later); Err(false): none, or only copies that are gone.
    async fn open_other_copy(
        self: &Arc<Self>,
        source: &str,
        path: &str,
        size: Option<u64>,
        tried: &mut Vec<(String, String)>,
    ) -> Result<Arc<OpenFile>, bool> {
        let mut failing = false;
        for (alt_source, alt_path) in self.identical_copies(source, path).await {
            let key = (
                alt_source.clone(),
                alt_path.trim_start_matches('/').to_string(),
            );
            if tried.contains(&key) {
                continue;
            }
            tried.push(key);
            match tokio::time::timeout(OPEN_TIMEOUT, self.open(&alt_source, &alt_path)).await {
                Ok(Ok(f)) if size.is_none_or(|s| s == f.size) => {
                    tracing::warn!(%source, %path, to = %alt_source, "source failing; serving an identical copy");
                    return Ok(f);
                }
                Ok(Ok(_)) => tracing::debug!(%alt_source, "copy has another size; skipped"),
                Ok(Err(e)) => {
                    failing |= e.0 != StatusCode::NOT_FOUND;
                    tracing::debug!(%alt_source, "copy failed too: {}", e.1)
                }
                Err(_) => {
                    failing = true;
                    tracing::debug!(%alt_source, "copy did not open in time")
                }
            }
        }
        Err(failing)
    }

    /// Drops files nobody has read for five minutes.
    fn sweep(&self) {
        let cutoff = Duration::from_secs(300);
        self.open
            .lock()
            .unwrap()
            .retain(|_, f| f.last_used.lock().unwrap().elapsed() < cutoff);
    }
}

struct AppError(StatusCode, String);

impl AppError {
    fn internal(e: impl std::fmt::Display) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    }
}

impl From<SourceError> for AppError {
    fn from(e: SourceError) -> Self {
        match e {
            SourceError::NotFound(_) => Self(StatusCode::NOT_FOUND, e.to_string()),
            SourceError::BadPath(_) => Self(StatusCode::BAD_REQUEST, e.to_string()),
            SourceError::CircuitOpen(_) => Self(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
            _ => Self(StatusCode::BAD_GATEWAY, e.to_string()),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}

/// `bytes=a-b`, `bytes=a-`, `bytes=-n` → inclusive (start, end); None = whole file.
fn parse_range(h: Option<&HeaderValue>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(v) = h.and_then(|v| v.to_str().ok()) else {
        return Ok(None);
    };
    let Some(spec) = v.strip_prefix("bytes=") else {
        return Ok(None);
    };
    let spec = spec.split(',').next().unwrap_or("").trim();
    let (a, b) = spec.split_once('-').ok_or(())?;
    if size == 0 {
        return Err(());
    }
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().map_err(|_| ())?;
        (size.saturating_sub(n), size - 1)
    } else {
        let start: u64 = a.parse().map_err(|_| ())?;
        let end = if b.is_empty() {
            size - 1
        } else {
            b.parse::<u64>().map_err(|_| ())?.min(size - 1)
        };
        (start, end)
    };
    if start > end || start >= size {
        return Err(());
    }
    Ok(Some((start, end)))
}

/// Only video gets an open index built on first read.
fn is_video_path(path: &str) -> bool {
    path.rsplit('/').next().is_some_and(|n| {
        n.rsplit_once('.').is_some_and(|(_, e)| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "mkv"
                    | "mp4"
                    | "m4v"
                    | "avi"
                    | "ts"
                    | "m2ts"
                    | "mts"
                    | "webm"
                    | "mov"
                    | "wmv"
                    | "flv"
                    | "mpg"
                    | "mpeg"
                    | "ogv"
                    | "vob"
                    | "divx"
            )
        })
    })
}

fn content_type(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("mkv") => "video/x-matroska",
        Some("mp4") | Some("m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("avi") => "video/x-msvideo",
        Some("ts") | Some("m2ts") => "video/mp2t",
        Some("mov") => "video/quicktime",
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("m4a") | Some("m4b") => "audio/mp4",
        Some("aac") => "audio/aac",
        Some("ogg") | Some("oga") | Some("opus") => "audio/ogg",
        Some("wav") => "audio/wav",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("epub") => "application/epub+zip",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// How long opening a file may take before it counts as failing (long enough for a start that
/// waits its turn in the source's request budget when several people press play at once).
const OPEN_TIMEOUT: Duration = Duration::from_secs(40);
/// How long a failed read is remembered (HLS sessions ask when ffmpeg dies).
const READ_ERROR_MEMORY: Duration = Duration::from_secs(60);

/// 503 with `Retry-After`: this file's source is failing and no identical copy answers.
fn unavailable(app: &App, tried: &[(String, String)], why: &str) -> Response {
    let wait = tried
        .iter()
        .map(|(s, _)| app.retry_after_secs(s))
        .max()
        .unwrap_or(10);
    let mut res = (
        StatusCode::SERVICE_UNAVAILABLE,
        format!("{why}; no other copy of this file is available. Try again in {wait} s"),
    )
        .into_response();
    res.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(wait));
    res
}

/// Bytes at `pos` (up to 1 MiB, never past `end`): from the open index if it holds them, else
/// from the read-ahead.
async fn read_chunk(file: &Arc<OpenFile>, pos: u64, end: u64) -> Result<Bytes, String> {
    let want = (end + 1 - pos).min(1 << 20);
    // The file's end, fetched with its start: a player jumping there for the index and back
    // costs nothing, and the running read from the start is left alone.
    if let Some(b) = file.tail_slice(pos, want) {
        return Ok(b);
    }
    if let Some(idx) = file.index.as_ref() {
        if let Some(b) = idx.slice_at(pos, want) {
            // Served from the index (a file's header and start chunk): already fetch what comes
            // after it, so a slow source's first answer (10-20 s on some) arrives before the
            // player runs out of cached bytes instead of after.
            let next = idx.cached_run_end(pos);
            if next < file.size {
                file.ensure_window(next / file.segment_bytes());
            }
            return Ok(b);
        }
    }
    let limit = want.min(file.uncached_until(pos) - pos).max(1);
    let n = pos / file.segment_bytes();
    file.ensure_window(n);
    let seg = file.segment(n);
    match seg.read(pos - seg.start, limit).await {
        Ok(b) if !b.is_empty() => Ok(b),
        Ok(_) => Err("source ended early".into()),
        Err(e) => Err(e),
    }
}

/// The most one sparse read takes from the source at a time.
const SPARSE_CHUNK: u64 = 512 << 10;

/// Like [`read_chunk`] for reads at scattered places: the open index and kept tail serve what
/// they hold, everything else is one small ranged request to the source for just those bytes.
/// No segment (8 MB), no read-ahead window, so a seek and one frame cost a few hundred kilobytes
/// instead of tens of megabytes.
async fn read_chunk_sparse(file: &Arc<OpenFile>, pos: u64, end: u64) -> Result<Bytes, String> {
    let want = (end + 1 - pos).min(SPARSE_CHUNK);
    if let Some(b) = file.tail_slice(pos, want) {
        return Ok(b);
    }
    if let Some(b) = file.index.as_ref().and_then(|i| i.slice_at(pos, want)) {
        return Ok(b);
    }
    let limit = want
        .min(file.uncached_until(pos).saturating_sub(pos))
        .max(1);
    match file.source.read(&file.path, pos, limit as usize).await {
        Ok(b) if !b.is_empty() => Ok(b),
        Ok(_) => Err("source ended early".into()),
        Err(e) => Err(e.to_string()),
    }
}

#[derive(Deserialize, Default)]
struct StreamQuery {
    /// `1`: Tachyon's own background work (trickplay, loudness, intro detection) reading over the
    /// loopback. Its reads come out of the source's background share, so a viewer pressing Play
    /// on a rate-limited source isn't left waiting behind them.
    bg: Option<String>,
    /// `1` with `bg=1`: reads at scattered places (single frames for credits detection). Only
    /// the bytes asked for are fetched from the source: no read-ahead, no warming of the start.
    sparse: Option<String>,
}

async fn stream(
    State(app): State<Arc<App>>,
    method: Method,
    Path((source, path)): Path<(String, String)>,
    Query(q): Query<StreamQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    // The health canary's test plays read like a viewer but are not one (the pacing of
    // background jobs counts people watching): its own requests say so, and so do the reads its
    // transcoder makes of the file it is playing.
    let quiet = headers
        .get("x-tachyon-client")
        .is_some_and(|c| c.as_bytes() == tachyon_api::canary::CANARY_CLIENT.as_bytes())
        || {
            let (s, p) = app.route(&source, path.trim_start_matches('/'));
            app.canary_files.contains(s, p)
        };
    if q.bg.as_deref() == Some("1") {
        let sparse = q.sparse.as_deref() == Some("1");
        return tachyon_source::background(stream_inner(
            app, method, source, path, headers, true, sparse, quiet,
        ))
        .await;
    }
    stream_inner(app, method, source, path, headers, false, false, quiet).await
}

#[allow(clippy::too_many_arguments)]
async fn stream_inner(
    app: Arc<App>,
    method: Method,
    source: String,
    path: String,
    headers: HeaderMap,
    bg: bool,
    sparse: bool,
    quiet: bool,
) -> Result<Response, AppError> {
    let t0 = Instant::now();
    let mut tried = vec![(source.clone(), path.trim_start_matches('/').to_string())];
    let opened =
        match tokio::time::timeout(OPEN_TIMEOUT, app.open_with(&source, &path, !sparse)).await {
            Ok(r) => r,
            Err(_) => Err(AppError(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("{source} did not answer in {} s", OPEN_TIMEOUT.as_secs()),
            )),
        };
    let mut file = match opened {
        Ok(f) => f,
        // The source is failing: an identical copy (same title, same size) on another source
        // has the same bytes, so the client can't tell the difference.
        Err(e)
            if matches!(
                e.0,
                StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::NOT_FOUND
            ) =>
        {
            match app.open_other_copy(&source, &path, None, &mut tried).await {
                Ok(f) => f,
                // a file gone everywhere stays a 404; a failing source or copy is a 503 to retry
                Err(false) if e.0 == StatusCode::NOT_FOUND => return Err(e),
                Err(_) => return Ok(unavailable(&app, &tried, &e.1)),
            }
        }
        Err(e) => return Err(e),
    };
    let size = file.size;
    let range = parse_range(headers.get(header::RANGE), size)
        .map_err(|_| AppError(StatusCode::RANGE_NOT_SATISFIABLE, format!("bytes */{size}")))?;
    let (start, end, status) = match range {
        Some((s, e)) => (s, e, StatusCode::PARTIAL_CONTENT),
        None => (0, size.saturating_sub(1), StatusCode::OK),
    };
    // The first bytes are read before the answer is sent: a file that is dead behind an open
    // index (nothing touched the source yet) fails over to a copy, or becomes a clean 503
    // instead of a broken body.
    let mut first = None;
    if method == Method::GET && size > 0 {
        loop {
            let t = Instant::now();
            let read = if sparse {
                read_chunk_sparse(&file, start, end).await
            } else {
                readahead::unwatched(quiet, read_chunk(&file, start, end)).await
            };
            match read {
                Ok(b) => {
                    if bg {
                        app.bg_meter.record(b.len() as u64, t.elapsed());
                    }
                    first = Some(b);
                    break;
                }
                Err(e) => {
                    tracing::warn!(source = %file.source.name(), path = %file.path, pos = start, "read failed: {e}");
                    app.note_read_error(file.source.name(), &file.path, &e);
                    match app
                        .open_other_copy(file.source.name(), &file.path, Some(size), &mut tried)
                        .await
                    {
                        Ok(f) => file = f,
                        Err(_) => return Ok(unavailable(&app, &tried, &e)),
                    }
                }
            }
        }
    }
    if start == 0 && method == Method::GET {
        if let Some(h) = app.hooks.get() {
            h.record_start(t0.elapsed().as_millis() as u64);
        }
    }
    let mut res = Response::builder()
        .status(status)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, content_type(&path))
        .header(
            header::CONTENT_LENGTH,
            if size == 0 { 0 } else { end - start + 1 },
        );
    if status == StatusCode::PARTIAL_CONTENT {
        res = res.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
    }
    if method == Method::HEAD || size == 0 {
        return res.body(Body::empty()).map_err(AppError::internal);
    }
    let body = async_stream::stream! {
        let mut pos = start;
        let mut next = first;
        while pos <= end {
            let chunk = match next.take() {
                Some(b) => Ok(b),
                // the body is read after the handler returns, outside its task's scope
                None if bg => {
                    let t = Instant::now();
                    let r = if sparse {
                        tachyon_source::background(read_chunk_sparse(&file, pos, end)).await
                    } else {
                        tachyon_source::background(read_chunk(&file, pos, end)).await
                    };
                    if let Ok(b) = &r {
                        app.bg_meter.record(b.len() as u64, t.elapsed());
                    }
                    r
                }
                None => readahead::unwatched(quiet, read_chunk(&file, pos, end)).await,
            };
            match chunk {
                Ok(b) => {
                    pos += b.len() as u64;
                    yield Ok::<Bytes, std::io::Error>(b);
                }
                Err(e) => {
                    tracing::warn!(path = %file.path, pos, "read failed: {e}");
                    app.note_read_error(file.source.name(), &file.path, &e);
                    // Mid-body: the same bytes from an identical copy, from where we are
                    match app.open_other_copy(file.source.name(), &file.path, Some(size), &mut tried).await {
                        Ok(f) => file = f,
                        Err(_) => {
                            yield Err(std::io::Error::other(e));
                            break;
                        }
                    }
                }
            }
        }
    };
    res.body(Body::from_stream(body))
        .map_err(AppError::internal)
}

#[derive(Deserialize)]
struct IndexQuery {
    start_chunk_mb: Option<u64>,
}

async fn put_index(
    State(app): State<Arc<App>>,
    Path((source, path)): Path<(String, String)>,
    Query(q): Query<IndexQuery>,
) -> Result<Json<IndexReport>, AppError> {
    app.build_index(&source, &path, q.start_chunk_mb.map(|m| m << 20))
        .await
        .map(Json)
        .map_err(|e| AppError(StatusCode::BAD_GATEWAY, e.to_string()))
}

async fn delete_index(
    State(app): State<Arc<App>>,
    Path((source, path)): Path<(String, String)>,
) -> Result<StatusCode, AppError> {
    let path = path.trim_start_matches('/').to_string();
    app.open
        .lock()
        .unwrap()
        .remove(&(source.clone(), path.clone()));
    let removed = app
        .cache
        .remove(&source, &path)
        .await
        .map_err(AppError::internal)?;
    Ok(if removed {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    })
}

async fn stats(State(app): State<Arc<App>>) -> Json<serde_json::Value> {
    let open: Vec<serde_json::Value> = app
        .open
        .lock()
        .unwrap()
        .values()
        .map(|f| {
            serde_json::json!({
                "source": f.source.name(),
                "path": f.path,
                "size": f.size,
                "indexed": f.index.is_some(),
                "segments": f.segment_count(),
                "open_for_s": f.opened_at.elapsed().as_secs(),
            })
        })
        .collect();
    let sources: serde_json::Map<String, serde_json::Value> =
        app.sources.iter().map(|(k, s)| (k.clone(), serde_json::json!({ "free_connections": s.free_connections(), "health": s.health() }))).collect();
    Json(serde_json::json!({ "open": open, "sources": sources }))
}

/// Every minute, store each source's live health in the catalog (version choice and the admin
/// panel read it from there).
fn spawn_health_writer(app: Arc<App>, catalog: tachyon_catalog::Catalog) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            for (name, src) in &app.sources {
                let h = src.health();
                if h.requests == 0 {
                    continue;
                }
                let _ = sqlx::query(
                    "UPDATE sources SET health = $2, latency_p50_ms = $3, latency_p95_ms = $4, updated_at = now() WHERE name = $1",
                )
                .bind(name)
                .bind(h.state.as_str())
                .bind(h.p50_ms.map(|v| v as i32))
                .bind(h.p95_ms.map(|v| v as i32))
                .execute(catalog.pool())
                .await;
            }
        }
    });
}

/// `/stream`, `/index` and `/stats`.
fn stream_router(app: Arc<App>) -> Router {
    Router::new()
        .route("/stats", get(stats))
        .route("/stream/:source/*path", get(stream))
        .route(
            "/index/:source/*path",
            axum::routing::post(put_index).delete(delete_index),
        )
        .with_state(app)
}

fn load(path: &std::path::Path) -> anyhow::Result<Arc<App>> {
    load_with(path, WebAdditions::default())
}

/// Sources added in the web app (stored in the catalog's settings) and the TMDB key entered there.
/// Anything that goes wrong reading them is logged and ignored: the config file still works.
/// What the admin panel saved in the catalog that the server applies over its config file.
#[derive(Default)]
struct WebAdditions {
    /// Sources added in the web app.
    extra: Vec<SourceConfig>,
    tmdb: Option<String>,
    /// Per-source overrides (`{ "<source>": { "max_connections": 8, ... } }`).
    source_overrides: serde_json::Value,
    /// Every saved setting (the Settings, Playback, Live TV pages), by key.
    saved: std::collections::BTreeMap<String, serde_json::Value>,
}

async fn web_additions(cfg: &Config, config_file: &std::path::Path) -> WebAdditions {
    let Some(url) = cfg.database_url.as_deref() else {
        return WebAdditions::default();
    };
    let catalog = match api::connect(url).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("could not read sources added in the web app: {e}");
            return WebAdditions::default();
        }
    };
    // The first start with Server settings: what the file says goes into the database, once.
    match std::fs::read_to_string(config_file) {
        Ok(text) => match tachyon_api::serversettings::import_file_once(&catalog, &text).await {
            Ok(0) => {}
            Ok(n) => {
                tracing::info!("copied {n} setting(s) from the config file into the admin settings")
            }
            Err(e) => tracing::warn!(
                "could not copy the config file's settings into the admin settings: {e}"
            ),
        },
        Err(e) => tracing::warn!("could not read the config file for the admin settings: {e}"),
    }
    let mut extra = Vec::new();
    if let Some(list) = tachyon_api::admin::saved_setting(&catalog, tachyon_api::ops::EXTRA_SOURCES)
        .await
        .and_then(|v| v.as_array().cloned())
    {
        for v in list {
            match serde_json::from_value::<SourceConfig>(v) {
                Ok(s) if cfg.sources.iter().any(|c| c.name == s.name) => {
                    tracing::warn!(source = %s.name, "a source added in the web app has the name of one in the config file; ignored")
                }
                Ok(s) => extra.push(s),
                Err(e) => tracing::warn!("a source added in the web app is invalid: {e}"),
            }
        }
    }
    let tmdb = tachyon_api::admin::saved_setting(&catalog, tachyon_api::ops::TMDB_KEY)
        .await
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|k| !k.is_empty());
    let source_overrides = tachyon_api::ops::source_overrides(&catalog).await;
    let saved = tachyon_api::admin::saved_settings(&catalog).await;
    WebAdditions {
        extra,
        tmdb,
        source_overrides,
        saved,
    }
}

impl Config {
    /// Puts settings saved in the admin panel over the config file's values. Each key is one the
    /// Settings pages offer; they are read here, at start.
    fn apply_saved(&mut self, saved: &std::collections::BTreeMap<String, serde_json::Value>) {
        let u = |k: &str| saved.get(k).and_then(|v| v.as_u64());
        let f = |k: &str| saved.get(k).and_then(|v| v.as_f64());
        let b = |k: &str| saved.get(k).and_then(|v| v.as_bool());
        let t = |k: &str| saved.get(k).and_then(|v| v.as_str()).map(str::to_owned);
        macro_rules! set {
            ($field:expr, $v:expr) => {
                if let Some(v) = $v {
                    $field = v;
                }
            };
        }
        set!(self.segment_mb, u("segment_mb"));
        set!(self.prefetch_segments, u("prefetch_segments"));
        set!(
            self.parallel_per_stream,
            u("parallel_per_stream").map(|v| v as usize)
        );
        set!(self.start_chunk_mb, u("start_chunk_mb"));
        set!(self.start_chunk_seconds, f("start_chunk_seconds"));
        set!(self.auto_index, b("auto_index"));
        set!(
            self.playback.probe_per_minute,
            u("probe_per_minute").map(|v| v as u32)
        );
        // a saved blank means automatic, over a number in the config file
        for (key, field) in [
            ("trickplay_per_hour", &mut self.trickplay_per_hour),
            ("markers_per_hour", &mut self.markers_per_hour),
            ("loudness_per_hour", &mut self.loudness_per_hour),
        ] {
            if let Some(v) = saved.get(key) {
                *field = v.as_u64().map(|v| v as u32);
            }
        }
        set!(
            self.posters_per_hour,
            u("posters_per_hour").map(|v| v as u32)
        );
        set!(self.livetv.guide_refresh_hours, f("guide_refresh_hours"));
        set!(
            self.livetv.dvr_pad_before_secs,
            u("dvr_pad_before_secs").map(|v| v as i32)
        );
        set!(
            self.livetv.dvr_pad_after_secs,
            u("dvr_pad_after_secs").map(|v| v as i32)
        );
        set!(
            self.livetv.channels_hdhr_enabled,
            b("channels_hdhr_enabled")
        );
        if let Some(k) = t("channels_hdhr_key") {
            self.livetv.channels_hdhr_key = Some(k).filter(|k| !k.is_empty());
        }
        if let Some(c) = t("recording_container") {
            self.livetv.recording_container = if c == "ts" {
                tachyon_livetv::Container::Ts
            } else {
                tachyon_livetv::Container::Mkv
            };
        }
        set!(self.media.enabled, b("media_enabled"));
        set!(
            self.media.tag_workers,
            u("media_tag_workers").map(|v| v as usize)
        );
        set!(
            self.media.files_per_minute,
            u("media_files_per_minute").map(|v| v as u32)
        );
        set!(self.media.read_budget_mb, u("media_read_budget_mb"));
        set!(self.media.online_lookups, b("media_online_lookups"));
        set!(self.metadata_language, t("metadata_language").map(Some));
        set!(self.metadata_country, t("metadata_country").map(Some));
        set!(self.anilist, b("anilist"));
        // API keys saved in the admin panel win over the config file's.
        let key = |k: &str| t(k).filter(|v| !v.trim().is_empty());
        set!(self.tmdb_api_key, key("tmdb_api_key").map(Some));
        set!(self.omdb_api_key, key("omdb_api_key").map(Some));
        set!(self.fanart_api_key, key("fanart_api_key").map(Some));
        set!(self.token_days, u("token_days").map(|v| v as i64));
        set!(self.jellyfin_discovery, b("jellyfin_discovery"));
        set!(self.network_discovery, b("network_discovery"));
        if let Some(u) = t("jellyfin_public_url") {
            self.jellyfin_public_url = Some(u).filter(|u| !u.is_empty());
        }
        set!(self.index_workers, u("index_workers").map(|v| v as usize));
        // Where Settings > Storage moved the data folder.
        set!(
            self.cache_dir,
            t(tachyon_api::datamove::DATA_DIR)
                .filter(|d| !d.is_empty())
                .map(PathBuf::from)
        );
        set!(self.reconcile_hours, f("reconcile_hours"));
        // The rest of the config file's keys that Admin > Server settings holds.
        let nonempty = |k: &str| t(k).map(|v| v.trim().to_owned());
        set!(
            self.playback.ffmpeg_path,
            nonempty("ffmpeg_path").filter(|v| !v.is_empty())
        );
        if let Some(v) = nonempty("ffprobe_path") {
            self.playback.ffprobe_path = Some(v).filter(|v| !v.is_empty());
        }
        set!(self.playback.hwaccel, t("hwaccel"));
        if let Some(v) = nonempty("hwaccel_device") {
            self.playback.hwaccel_device = Some(v).filter(|v| !v.is_empty());
        }
        set!(
            self.playback.max_transcodes,
            u("max_transcodes").map(|v| v as usize)
        );
        set!(self.playback.prefer_workers, b("prefer_workers"));
        set!(self.playback.worker_dead_secs, u("worker_dead_secs"));
        set!(self.playback.worker_stall_secs, u("worker_stall_secs"));
        if let Some(v) = nonempty("worker_key").filter(|v| !v.is_empty()) {
            self.playback.worker_key = Some(v);
        }
        if let Some(v) = nonempty("ingest_key").filter(|v| !v.is_empty()) {
            self.ingest_key = Some(v);
        }
        if let Some(list) = saved.get("trusted_proxies").and_then(|v| v.as_array()) {
            self.trusted_proxies = Some(
                list.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect(),
            );
        }
        if let Some(v) = nonempty("plex_url") {
            self.plex_url = Some(v).filter(|v| !v.is_empty());
        }
        if let Some(v) = nonempty("plex_token").filter(|v| !v.is_empty()) {
            self.plex_token = Some(v);
        }
        set!(
            self.livetv.channels_width,
            u("channels_width").map(|v| v as u32)
        );
        set!(
            self.livetv.channels_height,
            u("channels_height").map(|v| v as u32)
        );
        set!(
            self.livetv.channels_fps,
            u("channels_fps").map(|v| v as u32)
        );
        set!(self.livetv.channels_copy, b("channels_copy"));
        set!(
            self.server_name,
            nonempty("server_name").filter(|v| !v.is_empty()).map(Some)
        );
        set!(self.update_check, b("update_check_enabled"));
        if let Some(v) = nonempty("public_url") {
            self.public_url = Some(v).filter(|v| !v.is_empty());
        }
        set!(
            self.remote_max_bitrate_kbps,
            u("remote_max_bitrate_kbps").map(|v| v as u32)
        );
    }
}

fn load_with(path: &std::path::Path, web: WebAdditions) -> anyhow::Result<Arc<App>> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| anyhow::anyhow!("reading {}: {e}", path.display()))?;
    let mut cfg: Config = toml::from_str::<Config>(&text)?.with_recordings_source();
    cfg.sources.extend(web.extra);
    cfg.apply_saved(&web.saved);
    let redirects: Vec<(String, String, String)> = remote_mounts(&cfg.sources, &cfg.path_map)
        .into_iter()
        .filter(|(_, _, to)| cfg.sources.iter().any(|s| &s.name == to))
        .collect();
    let mut sources = HashMap::new();
    for mut s in cfg.sources {
        tachyon_api::ops::apply_source_overrides(&mut s, &web.source_overrides);
        sources.insert(s.name.clone(), Arc::new(Source::new(s)?));
    }
    Ok(Arc::new(App {
        sources,
        cache: IndexCache::new(&cfg.cache_dir)?,
        readahead: Arc::new(ReadaheadConfig {
            segment_bytes: cfg.segment_mb.max(1) << 20,
            window: cfg.prefetch_segments,
            parallel: cfg.parallel_per_stream,
            keep: (cfg.prefetch_segments as usize + 4).max(8),
            dry: readahead::DRY,
        }),
        start_chunk: cfg.start_chunk_mb << 20,
        start_chunk_seconds: cfg.start_chunk_seconds,
        auto_index: cfg.auto_index,
        open: Mutex::new(HashMap::new()),
        indexing: Mutex::new(Default::default()),
        size_hints: Mutex::new(Default::default()),
        hooks: std::sync::OnceLock::new(),
        catalog: std::sync::OnceLock::new(),
        read_errors: Mutex::new(HashMap::new()),
        friends: std::sync::OnceLock::new(),
        redirects,
        bg_meter: Arc::default(),
        canary_files: Arc::default(),
        viewers: Arc::default(),
    }))
}

/// Indexes every path in `list`, `parallel` at a time, printing progress.
async fn index_all(
    app: Arc<App>,
    source: &str,
    list: &std::path::Path,
    parallel: usize,
    force: bool,
    chunk: Option<u64>,
) -> anyhow::Result<()> {
    use futures::StreamExt;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    let paths: Vec<String> = std::fs::read_to_string(list)?
        .lines()
        .map(|l| l.trim().trim_start_matches('/').to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let total = paths.len() as u64;
    let (done, skipped, failed, index_bytes, chunk_bytes, build_ms) = (
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
    );
    let failures = Mutex::new(Vec::<String>::new());
    let started = Instant::now();
    let last_print = Mutex::new(Instant::now());
    let print = |force_print: bool| {
        let mut lp = last_print.lock().unwrap();
        if !force_print && lp.elapsed() < Duration::from_secs(30) {
            return;
        }
        *lp = Instant::now();
        let (d, s, f) = (
            done.load(Relaxed),
            skipped.load(Relaxed),
            failed.load(Relaxed),
        );
        let mins = started.elapsed().as_secs_f64() / 60.0;
        let rate = d as f64 / mins.max(1.0 / 60.0);
        let left = total.saturating_sub(d + s + f) as f64;
        println!(
            "{:>6}/{total} indexed, {s} already done, {f} failed | {:.1}/min, ~{:.0} min left | index {:.1} MB, start chunks {:.1} MB | avg build {:.1} s",
            d,
            rate,
            if rate > 0.0 { left / rate } else { 0.0 },
            index_bytes.load(Relaxed) as f64 / 1e6,
            chunk_bytes.load(Relaxed) as f64 / 1e6,
            build_ms.load(Relaxed) as f64 / 1000.0 / d.max(1) as f64,
        );
    };
    futures::stream::iter(paths)
        .for_each_concurrent(parallel.max(1), |path| {
            let app = app.clone();
            let (done, skipped, failed, index_bytes, chunk_bytes, build_ms, failures, print) = (
                &done,
                &skipped,
                &failed,
                &index_bytes,
                &chunk_bytes,
                &build_ms,
                &failures,
                &print,
            );
            async move {
                if !force && app.has_index(source, &path).await {
                    skipped.fetch_add(1, Relaxed);
                    return;
                }
                match tokio::time::timeout(
                    Duration::from_secs(600),
                    app.build_index(source, &path, chunk),
                )
                .await
                {
                    Ok(Ok(r)) => {
                        done.fetch_add(1, Relaxed);
                        index_bytes.fetch_add(r.index_bytes, Relaxed);
                        chunk_bytes.fetch_add(r.start_chunk_bytes, Relaxed);
                        build_ms.fetch_add(r.ms, Relaxed);
                    }
                    Ok(Err(e)) => {
                        failed.fetch_add(1, Relaxed);
                        failures.lock().unwrap().push(format!("{path}\t{e}"));
                    }
                    Err(_) => {
                        failed.fetch_add(1, Relaxed);
                        failures
                            .lock()
                            .unwrap()
                            .push(format!("{path}\ttimed out after 10 min"));
                    }
                }
                print(false);
            }
        })
        .await;
    print(true);
    let failures = failures.into_inner().unwrap();
    if !failures.is_empty() {
        let out = list.with_extension("failed");
        std::fs::write(&out, failures.join("\n") + "\n")?;
        println!("{} failures listed in {}", failures.len(), out.display());
    }
    Ok(())
}

/// Connects to the configured catalog and registers the configured sources in it.
async fn open_catalog(
    path: &std::path::Path,
) -> anyhow::Result<(tachyon_catalog::Catalog, Config)> {
    let cfg: Config =
        toml::from_str::<Config>(&std::fs::read_to_string(path)?)?.with_recordings_source();
    let url = cfg
        .database_url
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("set database_url in the config"))?;
    let catalog = api::connect(url).await?;
    catalog_cli::register_sources(&catalog, &cfg.sources).await?;
    Ok((catalog, cfg))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        // The last 5,000 lines are also kept in memory for the admin panel's log viewer.
        tracing_subscriber::registry()
            .with(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| "info".into()),
            )
            .with(tracing_subscriber::fmt::layer())
            .with(logging::LogLayer)
            .init();
    }
    let cli = Cli::parse();
    // a worker has no config file, catalog or sources: it only talks to the server
    if let Cmd::Worker(args) = cli.cmd {
        return worker::run(args).await;
    }
    if std::env::var("TACHYON_WATCHDOG").map_or(true, |v| v != "0") {
        spawn_watchdog(tokio::runtime::Handle::current());
    }
    let app = load(&cli.config)?;
    match cli.cmd {
        Cmd::Worker(_) => unreachable!("handled above"),
        Cmd::Index {
            source,
            path,
            start_chunk_mb,
        } => {
            let report = app
                .build_index(&source, &path, start_chunk_mb.map(|m| m << 20))
                .await?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Cmd::IndexAll {
            source,
            list,
            parallel,
            force,
            start_chunk_mb,
        } => {
            index_all(
                app,
                &source,
                &list,
                parallel,
                force,
                start_chunk_mb.map(|m| m << 20),
            )
            .await?
        }
        Cmd::Library {
            name,
            kind,
            prefixes,
            sources,
        } => {
            let (catalog, _) = open_catalog(&cli.config).await?;
            catalog_cli::add_library(&catalog, &name, &kind, &prefixes, &sources).await?;
        }
        Cmd::Ingest {
            source,
            list,
            batch,
        } => {
            let (catalog, cfg) = open_catalog(&cli.config).await?;
            let src = cfg
                .sources
                .iter()
                .find(|s| s.name == source)
                .ok_or_else(|| anyhow::anyhow!("no source named {source}"))?;
            catalog_cli::ingest(catalog, src, list.as_deref(), batch).await?;
        }
        Cmd::Metadata { cmd } => {
            let (catalog, cfg) = open_catalog(&cli.config).await?;
            metadata_cli::run(catalog, &cfg, cmd).await?;
        }
        Cmd::DiagnosticsAccount { name } => {
            let password = std::env::var("TACHYON_DIAGNOSTICS_PASSWORD").map_err(|_| {
                anyhow::anyhow!("set TACHYON_DIAGNOSTICS_PASSWORD to the account's password")
            })?;
            let (catalog, _) = open_catalog(&cli.config).await?;
            let made =
                tachyon_api::admin::ensure_diagnostics_account(catalog.pool(), &name, &password)
                    .await
                    .map_err(|e| anyhow::anyhow!("{e:?}"))?;
            println!(
                "{name}: {} (look-only diagnostics account)",
                if made {
                    "created"
                } else {
                    "password and permissions updated"
                }
            );
        }
        Cmd::RestoreBackup { file } => {
            let (catalog, _) = open_catalog(&cli.config).await?;
            let n = tachyon_api::backup::restore(catalog.pool(), &file).await?;
            println!("{n} tables put back from {}", file.display());
        }
        Cmd::Serve => {
            let mut cfg: Config = toml::from_str::<Config>(&std::fs::read_to_string(&cli.config)?)?
                .with_recordings_source();
            let web = web_additions(&cfg, &cli.config).await;
            if !web.extra.is_empty() {
                tracing::info!(
                    "{} source(s) added in the web app: {}",
                    web.extra.len(),
                    web.extra
                        .iter()
                        .map(|s| s.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            let (extra, saved_tmdb, saved) =
                (web.extra.clone(), web.tmdb.clone(), web.saved.clone());
            let app = load_with(&cli.config, web)?;
            cfg.sources.extend(extra);
            // What the config file says, for the admin panel's "default" column, before the saved settings go over it.
            let file_entries = admin_hooks::config_entries(&cfg);
            cfg.apply_saved(&saved);
            if cfg.tmdb_api_key.is_none() {
                cfg.tmdb_api_key = saved_tmdb;
            }
            let remote = cfg.remote()?;
            let sweeper = app.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    sweeper.sweep();
                }
            });
            let listen = cfg.listen.clone();
            // The same `/stream` handler without the token layer: the Jellyfin API authenticates
            // its own requests and calls this in process (exact Range semantics, no redirect).
            let stream_service = Router::new()
                .route("/stream/:source/*path", get(stream))
                .with_state(app.clone());
            let mut base = stream_router(app.clone());
            let mut extra = Router::new().route("/health", get(|| async { "ok" }));
            if let Some(url) = cfg.database_url.as_deref() {
                let key = cfg.token_key.clone().ok_or_else(|| {
                    anyhow::anyhow!(
                        "database_url needs token_key; for example token_key = \"{}\"",
                        tachyon_api::auth::Tokens::generate_key()
                    )
                })?;
                let catalog = api::connect(url).await?;
                // Tokens name a sign-in session; signing out (or a password change) ends them at once.
                let tokens =
                    tachyon_api::auth::Tokens::new(key.into_bytes(), cfg.token_days * 86_400)
                        .with_sessions(tachyon_api::accounts::SessionStore::new(
                            catalog.pool().clone(),
                        ));
                let hooks = api::Hooks::new(app.cache.clone());
                let _ = app.hooks.set(hooks.clone());
                let _ = app.catalog.set(catalog.clone());
                // Friends' Plex servers: their files are read through sources the service keeps.
                let friends =
                    tachyon_plexfriends::PlexFriends::new(catalog.pool().clone(), None).await?;
                let _ = app.friends.set(friends.clone());
                hooks.set_friends(friends.clone());
                tokio::spawn(friends.run());
                spawn_health_writer(app.clone(), catalog.clone());
                tachyon_api::trakt::spawn_workers(catalog.pool().clone());
                tachyon_api::plexsync::spawn_workers(catalog.pool().clone());
                hooks.set_trickplay_dir(cfg.trickplay_dir());
                hooks.set_downloads_dir(tachyon_api::downloads::dir_in(&cfg.cache_dir));
                let port = listen
                    .rsplit(':')
                    .next()
                    .and_then(|p| p.parse().ok())
                    .unwrap_or(8790);
                let playback_service = playback::build(
                    app.clone(),
                    &cfg.playback,
                    &cfg.cache_dir,
                    port,
                    Some(tokens.clone()),
                )
                .await;
                if let Some(pb) = playback_service.clone() {
                    // YouTube: yt-dlp in the cache's tools folder, remuxed by the same ffmpeg
                    let ff = pb.config().ffmpeg.clone();
                    let encoder = match ff.hwaccel {
                        tachyon_playback::ffmpeg::Hwaccel::Nvenc => "h264_nvenc",
                        tachyon_playback::ffmpeg::Hwaccel::Vaapi => "h264_vaapi",
                        tachyon_playback::ffmpeg::Hwaccel::Qsv => "h264_qsv",
                        _ => "libx264",
                    };
                    match tachyon_youtube::YouTube::new(tachyon_youtube::YouTubeConfig {
                        ffmpeg: ff.path.clone(),
                        work_dir: cfg.cache_dir.join("youtube"),
                        tools_dir: cfg.cache_dir.join("tools"),
                        // VAAPI/QSV need device setup the remuxer doesn't do; software is fine for the rare re-encode
                        encoder: if encoder == "h264_nvenc" {
                            encoder
                        } else {
                            "libx264"
                        }
                        .into(),
                        max_sessions: 12,
                    })
                    .await
                    {
                        Ok(yt) => hooks.set_youtube(yt),
                        Err(e) => tracing::warn!(error = %e, "YouTube is unavailable"),
                    }
                    hooks.set_playback(pb.clone());
                    playback::spawn_probe_worker(
                        catalog.clone(),
                        app.clone(),
                        pb,
                        cfg.playback.probe_per_minute,
                    );
                }
                hooks.set_sources(app.sources.clone());
                hooks.set_parallel(app.readahead.parallel);
                hooks.spawn_indexed_counter(catalog.clone());
                // Settings saved in the admin panel win over the config file (applied at start).
                let index_workers = tachyon_api::admin::saved_setting(&catalog, "index_workers")
                    .await
                    .and_then(|v| v.as_u64())
                    .map(|v| v as usize)
                    .unwrap_or(cfg.index_workers);
                let reconcile_hours =
                    tachyon_api::admin::saved_setting(&catalog, "reconcile_hours")
                        .await
                        .and_then(|v| v.as_f64())
                        .unwrap_or(cfg.reconcile_hours);
                let indexer = indexer::Indexer::new(app.clone(), catalog.clone(), index_workers);
                indexer.set_remote_mounts(
                    remote_mounts(&cfg.sources, &cfg.path_map)
                        .into_iter()
                        .map(|(s, p, _)| (s, p))
                        .collect(),
                );
                if index_workers > 0 {
                    indexer.start();
                }
                hooks.set_indexer(indexer.clone());
                catalog_cli::register_sources(&catalog, &cfg.sources).await?;
                let ingester = Arc::new(tachyon_ingest::Ingester::new(catalog.clone()));
                ingester.refresh_libraries().await?;
                let livetv = livetv::start(
                    &cfg.livetv,
                    &catalog,
                    ingester.clone(),
                    playback_service.clone(),
                    &cfg.playback.ffmpeg_path,
                    &cfg.cache_dir,
                    app.clone(),
                )
                .await?;
                if let Some(key) = livetv::hdhr_key(&cfg.livetv, &catalog).await {
                    extra = extra.merge(hdhr_http::routes(livetv.clone(), key));
                }
                let admin = admin_hooks::ServerAdmin::new(admin_hooks::Init {
                    catalog: catalog.clone(),
                    ingester: ingester.clone(),
                    indexer: indexer.clone(),
                    sources: cfg.sources.clone(),
                    live: app.sources.clone(),
                    cache_dir: cfg.cache_dir.clone(),
                    listen: cfg.listen.clone(),
                    config: file_entries,
                    reconcile_hours,
                    config_path: cli.config.clone(),
                    boot_settings: saved.clone(),
                });
                admin.install();
                admin.spawn_health_loop();
                {
                    // Someone is watching: a file read for playback lately, or a live channel running.
                    let (watch_app, live_dir) = (
                        app.clone(),
                        cfg.livetv
                            .live_dir
                            .clone()
                            .unwrap_or_else(|| cfg.cache_dir.join("live")),
                    );
                    let watched_within = move |d: Duration| {
                        watch_app
                            .open
                            .lock()
                            .unwrap()
                            .values()
                            .any(|f| f.last_used.lock().unwrap().elapsed() < d)
                            || std::fs::read_dir(&live_dir).is_ok_and(|mut r| {
                                r.any(|e| e.is_ok_and(|e| e.file_name() != "playout"))
                            })
                    };
                    let restart = || {
                        if !admin_hooks::supervised() {
                            return Err("not supervised".to_string());
                        }
                        tokio::spawn(async {
                            tokio::time::sleep(Duration::from_millis(800)).await;
                            std::process::exit(0);
                        });
                        Ok(())
                    };
                    admin.set_data_move(tachyon_api::datamove::DataMove::new(
                        cfg.cache_dir.clone(),
                        catalog.pool().clone(),
                        watched_within,
                        restart,
                    ));
                }
                let canary = canary::Canary::new(
                    app.canary_files.clone(),
                    playback_service.clone(),
                    catalog.clone(),
                    tokens.clone(),
                    port,
                    app.sources.clone(),
                    cfg.cache_dir.clone(),
                    admin.tasks.clone(),
                    {
                        let (a, b) = (app.clone(), app.clone());
                        canary::Watched {
                            source: Box::new(move |name| {
                                a.sources.get(name).is_some_and(|s| {
                                    analysis::watched_remote(&a, s)
                                        || analysis::playing_remote(&a, s)
                                })
                            }),
                            playing: Box::new(move || {
                                b.sources.values().any(|s| analysis::playing_remote(&b, s))
                            }),
                        }
                    },
                );
                canary.spawn();
                admin.set_canary(canary);
                let ai = tachyon_ai::AiService::new(
                    catalog.pool().clone(),
                    cfg.cache_dir.join("ai"),
                    cfg.ai.clone(),
                );
                ai.load().await;
                if let Some(pb) = &playback_service {
                    ai.enable_dubbing(pb);
                }
                ai_tasks::spawn(ai.clone(), admin.tasks.clone());
                predub::spawn(ai.clone(), app.viewers.clone(), admin.tasks.clone());
                let admin_tasks = admin.tasks.clone();
                analysis::spawn(
                    app.clone(),
                    catalog.clone(),
                    port,
                    analysis::Settings {
                        ffmpeg: cfg.playback.ffmpeg_path.clone(),
                        dir: cfg.trickplay_dir(),
                        trickplay_per_hour: cfg.trickplay_per_hour,
                        markers_per_hour: cfg.markers_per_hour,
                        loudness_per_hour: cfg.loudness_per_hour,
                    },
                    admin.tasks.clone(),
                );
                events::spawn_reconcile(
                    ingester.clone(),
                    cfg.sources.clone(),
                    app.sources.clone(),
                    Duration::from_secs_f64(reconcile_hours.max(0.0) * 3600.0),
                    admin.tasks.clone(),
                    admin.reconcile_now.clone(),
                );
                {
                    // Bonus files loose in a film's folder, ingested as films of their own name.
                    let pool = catalog.pool().clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(120)).await;
                        loop {
                            match tachyon_ingest::loose_extras::hide_loose_extras(&pool).await {
                                Ok(0) => {}
                                Ok(n) => tracing::info!(
                                    files = n,
                                    "hid bonus files loose in film folders"
                                ),
                                Err(e) => tracing::warn!("loose extras: {e}"),
                            }
                            tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
                        }
                    });
                }
                let evs = events::Events {
                    ingester,
                    indexer: indexer.clone(),
                    key: cfg.ingest_key.clone(),
                    map: Arc::new(cfg.path_map.clone()),
                };
                if let Some(n) = cfg.nats.clone() {
                    nats::spawn(n, evs.clone());
                }
                extra = extra.merge(events::routes(evs));
                // Behind stream_auth with /stats: for this machine only. (It was added to `extra`,
                // after the layer, and answered anyone.)
                let ix = indexer.clone();
                base = base.route(
                    "/indexer",
                    get(move || {
                        let ix = ix.clone();
                        async move { Json(ix.stats()) }
                    }),
                );
                base = base.layer(axum::middleware::from_fn_with_state(
                    tokens.clone(),
                    api::stream_auth,
                ));
                let art = tachyon_metadata::ArtStore::new(cfg.art_dir())?;
                posters::spawn(
                    app.clone(),
                    catalog.clone(),
                    art.clone(),
                    port,
                    posters::Settings {
                        ffmpeg: cfg.playback.ffmpeg_path.clone(),
                        per_hour: cfg.posters_per_hour,
                    },
                    admin.tasks.clone(),
                    Some(ai.clone()),
                );
                let mut api_enricher = None;
                if let Some(enricher) = cfg
                    .metadata()
                    .enricher(catalog.pool().clone(), art.clone())?
                {
                    let progress = hooks.metadata_progress();
                    api_enricher = Some(enricher.clone());
                    tokio::spawn(tachyon_metadata::worker::run_forever(
                        enricher,
                        catalog.pool().clone(),
                        progress,
                        Default::default(),
                    ));
                    tracing::info!("TMDB metadata worker enabled");
                }
                // Kodi .nfo files next to movies and shows win over TMDB; they need no key.
                tokio::spawn(
                    tachyon_metadata::nfo::NfoImporter::new(
                        catalog.pool().clone(),
                        art.clone(),
                        app.sources.clone(),
                    )
                    .run_forever(),
                );
                media_job::spawn(
                    &cfg.media,
                    catalog.clone(),
                    app.sources.clone(),
                    art.clone(),
                );
                focus::spawn(
                    app.clone(),
                    catalog.clone(),
                    art.clone(),
                    admin.tasks.clone(),
                );
                course_covers::spawn(
                    app.clone(),
                    catalog.clone(),
                    art.clone(),
                    port,
                    cfg.playback.ffmpeg_path.clone(),
                );
                {
                    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                    hooks.set_stopped_sender(tx);
                    resume_frames::spawn(
                        app.clone(),
                        catalog.clone(),
                        art.clone(),
                        port,
                        cfg.playback.ffmpeg_path.clone(),
                        rx,
                        admin.tasks.clone(),
                    );
                }
                copy::spawn(app.clone(), catalog.clone(), admin.tasks.clone());
                let server_name = cfg.server_name.clone().unwrap_or_else(|| "tachyon".into());
                let server_id = tachyon_jellyfin_server::ids::server_id(
                    cfg.token_key.as_deref().unwrap_or_default().as_bytes(),
                );
                if cfg.jellyfin_discovery {
                    let discovery = tachyon_jellyfin_server::discovery::DiscoveryConfig {
                        id: server_id.clone(),
                        name: server_name.clone(),
                        http_port: listen
                            .rsplit(':')
                            .next()
                            .and_then(|p| p.parse().ok())
                            .unwrap_or(8790),
                        address_override: cfg.jellyfin_public_url.clone(),
                    };
                    tokio::spawn(async move {
                        if let Err(e) = tachyon_jellyfin_server::discovery::serve(discovery).await {
                            tracing::warn!("Jellyfin discovery (udp/7359) not running: {e}");
                        }
                    });
                }
                if cfg.network_discovery {
                    // The name people set in Settings, else the config file's.
                    let shown = tachyon_api::admin::setting(&catalog, "server_name")
                        .await
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| server_name.clone());
                    let announce = tachyon_discovery::Announce {
                        id: server_id.clone(),
                        name: shown,
                        http_port: listen
                            .rsplit(':')
                            .next()
                            .and_then(|p| p.parse().ok())
                            .unwrap_or(8790),
                    };
                    match tachyon_discovery::advertise(&announce) {
                        // kept for as long as the server runs
                        Ok(adv) => std::mem::forget(adv),
                        Err(e) => tracing::warn!("mDNS advertising not running: {e}"),
                    }
                    tokio::spawn(async move {
                        if let Err(e) = tachyon_discovery::serve_probe(announce).await {
                            tracing::warn!("Tachyon discovery (udp/7391) not running: {e}");
                        }
                    });
                }
                tachyon_api::requests::spawn_worker(
                    catalog.pool().clone(),
                    api_enricher.clone().map(std::sync::Arc::new),
                );
                tachyon_api::languages::spawn_worker(catalog.pool().clone());
                tachyon_api::chanhealth::spawn_worker(catalog.pool().clone());
                livetv::spawn_channel_plans(
                    catalog.pool().clone(),
                    livetv.clone(),
                    admin_tasks.clone(),
                );
                admin_hooks::spawn_backups(
                    catalog.clone(),
                    cfg.cache_dir.clone(),
                    admin_tasks.clone(),
                );
                tachyon_api::langhide::spawn_worker(catalog.pool().clone());
                course_ai::spawn(
                    ai.clone(),
                    catalog.clone(),
                    admin.clone(),
                    admin_tasks.clone(),
                );
                if let Some(e) = api_enricher.clone() {
                    ai_match::spawn(ai.clone(), e, catalog.pool().clone(), admin_tasks.clone());
                }
                extra = extra.merge(api::routes(
                    catalog,
                    tokens,
                    hooks,
                    cfg.web_dir.clone(),
                    admin,
                    art,
                    stream_service,
                    server_name,
                    server_id,
                    Some(livetv),
                    ai,
                    remote,
                    api_enricher,
                    app.viewers.clone(),
                ));
                tracing::info!(
                    "client API and Jellyfin-compatible API enabled{}",
                    if cfg.web_dir.is_some() {
                        " with the web app"
                    } else {
                        ""
                    }
                );
            }
            let router = base
                .merge(extra)
                .layer(axum::middleware::from_fn(api::media_cors))
                .layer(axum::middleware::from_fn(api::security_headers));
            let listener = tokio::net::TcpListener::bind(&listen).await?;
            tracing::info!("tachyon listening on {listen}");
            // Jellyfin matches paths case-insensitively: lower-case those requests before routing.
            let service = tachyon_jellyfin_server::case_insensitive(router);
            axum::serve(
                listener,
                axum::ServiceExt::<axum::extract::Request>::into_make_service_with_connect_info::<
                    std::net::SocketAddr,
                >(service),
            )
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod cold_start_it;
#[cfg(test)]
mod failover_it;
#[cfg(test)]
mod playback_it;
#[cfg(test)]
mod playthrough_it;

#[cfg(test)]
mod worker_it;

/// Folders of local sources that a `path_map` sends to another source: remote storage mounted
/// locally (SchroDrive's rclone mounts). As (local source name, path relative to its root,
/// the source that serves it).
fn remote_mounts(
    sources: &[SourceConfig],
    map: &[events::PathMap],
) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for s in sources
        .iter()
        .filter(|s| matches!(s.kind, tachyon_source::SourceKind::Local))
    {
        let Some(root) = s
            .root
            .as_ref()
            .map(|r| r.to_string_lossy().trim_end_matches('/').to_string())
        else {
            continue;
        };
        for m in map.iter().filter(|m| m.source != s.name) {
            if let Some(rel) = m
                .prefix
                .trim_end_matches('/')
                .strip_prefix(&format!("{root}/"))
            {
                out.push((s.name.clone(), rel.to_string(), m.source.clone()));
            }
        }
    }
    out
}

/// If the async runtime stops running tasks (every worker thread blocked, as a lock taken twice
/// once did), nothing inside it can notice. A plain thread asks the runtime to run a tiny task
/// every 15 s; after three unanswered asks in a row it logs and exits, so Docker's restart
/// policy brings the server back instead of it hanging until someone looks.
fn spawn_watchdog(rt: tokio::runtime::Handle) {
    let _ = std::thread::Builder::new()
        .name("watchdog".into())
        .spawn(move || {
            let mut misses = 0u32;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(15));
                let (tx, rx) = std::sync::mpsc::channel::<()>();
                rt.spawn(async move {
                    let _ = tx.send(());
                });
                if rx.recv_timeout(std::time::Duration::from_secs(15)).is_ok() {
                    misses = 0;
                    continue;
                }
                misses += 1;
                eprintln!(
                    "watchdog: the runtime did not run a task within 15 s ({misses} in a row)"
                );
                if misses >= 3 {
                    eprintln!("watchdog: the server is stuck; exiting so it restarts");
                    std::process::exit(70);
                }
            }
        });
}

#[cfg(test)]
mod tests {
    /// The health canary's test plays (its own requests, and its transcoder's reads of the file
    /// it plays) are not somebody watching; a person's read of the same kind is.
    #[tokio::test]
    async fn the_canarys_reads_are_not_a_viewer() {
        let dir = std::env::temp_dir().join(format!("tachyon-canary-view-{}", std::process::id()));
        let media = dir.join("media");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::write(media.join("f.bin"), vec![1u8; 200_000]).unwrap();
        let conf = dir.join("tachyon.toml");
        std::fs::write(
            &conf,
            format!(
                "cache_dir = {:?}\n[[sources]]\nname = \"l\"\nkind = \"local\"\nroot = {:?}\n",
                dir.join("cache").to_string_lossy(),
                media.to_string_lossy()
            ),
        )
        .unwrap();
        let app = load_with(&conf, WebAdditions::default()).unwrap();
        let get = |client: Option<&'static str>| {
            let app = app.clone();
            async move {
                let mut h = HeaderMap::new();
                if let Some(c) = client {
                    h.insert("x-tachyon-client", c.parse().unwrap());
                }
                let res = stream(
                    State(app),
                    Method::GET,
                    Path(("l".to_string(), "f.bin".to_string())),
                    Query(StreamQuery::default()),
                    h,
                )
                .await
                .ok()
                .expect("stream answered");
                axum::body::to_bytes(res.into_body(), usize::MAX)
                    .await
                    .unwrap();
            }
        };
        let watching = || active_files_for_test(&app);
        // the canary asking for itself
        get(Some(tachyon_api::canary::CANARY_CLIENT)).await;
        assert_eq!(watching(), 0, "a canary read counted as a viewer");
        // the canary's transcoder reading the file of a canary session
        app.canary_files.add("l", "f.bin");
        get(None).await;
        assert_eq!(watching(), 0, "a canary session's read counted as a viewer");
        // once that session is over, and for someone else's client, it is a viewer
        app.canary_files.remove("l", "f.bin");
        get(Some("Tachyon web")).await;
        assert_eq!(watching(), 1, "a person's read did not count");
        std::fs::remove_dir_all(&dir).ok();
    }

    fn active_files_for_test(app: &App) -> usize {
        app.open
            .lock()
            .unwrap()
            .values()
            .filter(|f| f.viewed_within(Duration::from_secs(120)))
            .count()
    }

    #[tokio::test]
    async fn a_sparse_read_fetches_only_the_bytes_asked_for() {
        let dir = std::env::temp_dir().join(format!("tachyon-sparse-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(dir.join("f.bin"), &data).unwrap();
        let cfg: SourceConfig = toml::from_str(&format!(
            "name = \"l\"\nkind = \"local\"\nroot = {:?}",
            dir.to_string_lossy()
        ))
        .unwrap();
        let source = Arc::new(Source::new(cfg).unwrap());
        let file = readahead::OpenFile::new(
            source,
            "f.bin".into(),
            data.len() as u64,
            None,
            Arc::new(readahead::ReadaheadConfig {
                segment_bytes: 1 << 20,
                window: 4,
                parallel: 1,
                keep: 8,
                dry: readahead::DRY,
            }),
        );
        let end = data.len() as u64 - 1;
        // in the middle of the file: one small read, no segments, no read-ahead
        let b = read_chunk_sparse(&file, 1_500_000, end).await.unwrap();
        assert_eq!(b.len() as u64, SPARSE_CHUNK);
        assert_eq!(&b[..], &data[1_500_000..1_500_000 + b.len()]);
        assert_eq!(file.segment_count(), 0);
        // near the end: what is left, and never past it
        let b = read_chunk_sparse(&file, 2_999_000, end).await.unwrap();
        assert_eq!(&b[..], &data[2_999_000..]);
        // the kept tail is served from memory
        file.set_tail(2_900_000, Bytes::copy_from_slice(&data[2_900_000..]));
        let b = read_chunk_sparse(&file, 2_950_000, end).await.unwrap();
        assert_eq!(&b[..], &data[2_950_000..2_950_000 + b.len()]);
        assert_eq!(file.segment_count(), 0);
        // background reads of a file nobody watches do not make a viewer
        assert!(!file.viewed_within(Duration::from_secs(120)));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Background analysis leaves a remote source to the person playing from it (over HTTP, or through
    /// a folder it is mounted at), but may read another source, or a disk.
    #[tokio::test]
    async fn a_watched_remote_source_is_known_through_its_mount_too() {
        let dir = std::env::temp_dir().join(format!("tachyon-watched-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("disk")).unwrap();
        std::fs::create_dir_all(dir.join("drive")).unwrap();
        std::fs::write(dir.join("disk/f.bin"), vec![1u8; 1000]).unwrap();
        let conf = dir.join("tachyon.toml");
        let d = dir.to_string_lossy();
        std::fs::write(
            &conf,
            format!(
                "cache_dir = \"{d}/cache\"\n\
                 [[sources]]\nname = \"disk\"\nkind = \"local\"\nroot = \"{d}/disk\"\n\
                 [[sources]]\nname = \"mounts\"\nkind = \"local\"\nroot = \"{d}/drive\"\n\
                 [[sources]]\nname = \"dav\"\nkind = \"http\"\nbase_url = \"http://127.0.0.1:9\"\n\
                 [[sources]]\nname = \"other\"\nkind = \"http\"\nbase_url = \"http://127.0.0.1:9\"\n\
                 [[path_map]]\nprefix = \"{d}/drive/dav/\"\nsource = \"dav\"\n"
            ),
        )
        .unwrap();
        let app = load_with(&conf, WebAdditions::default()).unwrap();
        let watched = |name: &str| analysis::watched_remote(&app, &app.sources[name]);
        let play = |name: &'static str, background: bool| {
            let app = app.clone();
            async move {
                let file = readahead::OpenFile::new(
                    app.sources["disk"].clone(),
                    "f.bin".into(),
                    1000,
                    None,
                    app.readahead.clone(),
                );
                if background {
                    tachyon_source::background(async { file.ensure_window(0) }).await;
                } else {
                    file.ensure_window(0);
                }
                app.open
                    .lock()
                    .unwrap()
                    .insert((name.to_string(), "f.bin".to_string()), file);
            }
        };
        play("dav", true).await;
        assert!(!watched("dav"), "the analysis is not its own viewer");
        play("disk", false).await;
        assert!(!watched("disk"), "a disk has room for both");
        play("dav", false).await;
        assert!(watched("dav"));
        assert!(watched("mounts"), "its folder is the same storage");
        assert!(!watched("other"));

        // somebody who has only just pressed Play, or whose player is minutes ahead, reads nothing
        let playing = |name: &str| analysis::playing_remote(&app, &app.sources[name]);
        assert!(!playing("dav"), "nobody has a film open");
        app.viewers.started("one", "disk".into(), "f.mkv".into());
        assert!(!playing("disk") && !playing("dav"));
        app.viewers
            .started("two", "mounts".into(), "dav/f.mkv".into());
        assert!(playing("mounts"));
        assert!(playing("dav"), "the mount's file is read from there");
        assert!(!playing("other"));
        app.viewers.ended("two");
        assert!(!playing("dav"));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The first-start copy puts the file's values into the database, which then win over the
    /// file at start: the server must come out with exactly what the file alone gave it.
    #[test]
    fn copying_the_file_into_the_settings_changes_nothing_at_start() {
        let text = r#"
            cache_dir = "/tmp/x"
            segment_mb = 16
            prefetch_segments = 2
            parallel_per_stream = 3
            auto_index = false
            index_workers = 2
            reconcile_hours = 3.5
            probe_per_minute = 7
            posters_per_hour = 11
            trickplay_per_hour = 4
            token_days = 12
            update_check = false
            public_url = "https://t.example.com"
            remote_max_bitrate_kbps = 5000
            server_name = "friends"
            ffmpeg_path = "/usr/bin/ffmpeg"
            hwaccel = "vaapi"
            hwaccel_device = "/dev/dri/renderD129"
            max_transcodes = 6
            prefer_workers = false
            worker_dead_secs = 20
            worker_key = "wk"
            ingest_key = "ik"
            trusted_proxies = ["10.0.0.0/8"]
            plex_url = "http://plex:32400"
            plex_token = "pt"
            channels_width = 1920
            channels_height = 1080
            channels_fps = 30
            channels_copy = false
            guide_refresh_hours = 2
            dvr_pad_before_secs = 5
            recording_container = "ts"
            metadata_language = "de-DE"
            anilist = true
            tmdb_api_key = "tk"
            network_discovery = false
            jellyfin_public_url = "http://j"
            [media]
            enabled = false
            tag_workers = 3
        "#;
        let file: toml::Value = text.parse().unwrap();
        let (values, skipped) = tachyon_api::serversettings::file_values(&file);
        assert!(skipped.is_empty(), "{skipped:?}");
        let alone: Config = toml::from_str(text).unwrap();
        let mut copied: Config = toml::from_str(text).unwrap();
        copied.apply_saved(&values);
        macro_rules! same {
            ($($f:tt).+) => {
                assert_eq!(alone.$($f).+, copied.$($f).+, stringify!($($f).+));
            };
        }
        same!(segment_mb);
        same!(prefetch_segments);
        same!(parallel_per_stream);
        same!(auto_index);
        same!(index_workers);
        same!(reconcile_hours);
        same!(playback.probe_per_minute);
        same!(posters_per_hour);
        same!(trickplay_per_hour);
        same!(token_days);
        same!(update_check);
        same!(public_url);
        same!(remote_max_bitrate_kbps);
        same!(server_name);
        same!(playback.ffmpeg_path);
        same!(playback.hwaccel);
        same!(playback.hwaccel_device);
        same!(playback.max_transcodes);
        same!(playback.prefer_workers);
        same!(playback.worker_dead_secs);
        same!(playback.worker_key);
        same!(ingest_key);
        same!(trusted_proxies);
        same!(plex_url);
        same!(plex_token);
        same!(livetv.channels_width);
        same!(livetv.channels_height);
        same!(livetv.channels_fps);
        same!(livetv.channels_copy);
        same!(livetv.guide_refresh_hours);
        same!(livetv.dvr_pad_before_secs);
        same!(metadata_language);
        same!(anilist);
        same!(tmdb_api_key);
        same!(network_discovery);
        same!(jellyfin_public_url);
        same!(media.enabled);
        same!(media.tag_workers);
        assert_eq!(
            format!("{:?}", alone.livetv.recording_container),
            format!("{:?}", copied.livetv.recording_container)
        );
        assert_eq!(copied.segment_mb, 16);
        assert_eq!(copied.playback.worker_key.as_deref(), Some("wk"));
        assert!(!copied.update_check);
    }

    #[test]
    fn remote_mounts_are_the_mapped_folders_of_local_sources() {
        let local: SourceConfig =
            toml::from_str("name = \"mounts\"\nkind = \"local\"\nroot = \"/srv/drive/\"").unwrap();
        let http: SourceConfig =
            toml::from_str("name = \"dav\"\nkind = \"http\"\nbase_url = \"https://x\"").unwrap();
        let map = vec![
            events::PathMap {
                prefix: "/srv/drive/webdav/1/".into(),
                source: "dav".into(),
            },
            events::PathMap {
                prefix: "/elsewhere/x".into(),
                source: "dav".into(),
            },
        ];
        assert_eq!(
            remote_mounts(&[local, http], &map),
            vec![(
                "mounts".to_string(),
                "webdav/1".to_string(),
                "dav".to_string()
            )]
        );
    }

    use super::*;

    #[test]
    fn ranges() {
        let h = |s: &str| HeaderValue::from_str(s).unwrap();
        assert_eq!(parse_range(Some(&h("bytes=0-99")), 1000), Ok(Some((0, 99))));
        assert_eq!(
            parse_range(Some(&h("bytes=900-")), 1000),
            Ok(Some((900, 999)))
        );
        assert_eq!(
            parse_range(Some(&h("bytes=-100")), 1000),
            Ok(Some((900, 999)))
        );
        assert_eq!(
            parse_range(Some(&h("bytes=990-5000")), 1000),
            Ok(Some((990, 999)))
        );
        assert_eq!(parse_range(Some(&h("bytes=1000-")), 1000), Err(()));
        assert_eq!(parse_range(None, 1000), Ok(None));
    }
}
