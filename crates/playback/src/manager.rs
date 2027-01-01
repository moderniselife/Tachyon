//! The transcode manager: playback sessions, the ffmpeg processes behind them, and limits.
//!
//! An HLS session lists all its segments up front (see [`crate::plan`]). A segment request
//! starts ffmpeg at that segment if no process is already producing it; a process is
//! restarted when the client jumps outside what it is producing, killed when the client
//! stops fetching for [`PlaybackConfig::idle_secs`] or runs ahead by more than
//! [`PlaybackConfig::ahead_segments`], and everything is removed when the session stops.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use sha2::{Digest, Sha256};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex as AsyncMutex, OnceCell};

use crate::decision::{decide, Decision, Method, Selection};
use crate::failover::{
    adapt_decision, choose, looks_like_input_error, media_from_probe, AltKind, FailoverReport,
    OrigFacts, Siblings, Switch,
};
use crate::ffmpeg::{build_args, subtitle_args, FfmpegConfig, Job, SourceFacts};
use crate::fmp4::{self, TrackInfo};
use crate::hls::{self, Rendition};
use crate::media::{is_image_subtitle, MediaInfo};
use crate::plan::{SegmentPlan, SEGMENT_SECS};
use crate::probe::{run_ffprobe, ProbeResult};
use crate::profile::{ClientProfile, PlayRequest};
use crate::quality;
use crate::source_fit;
use crate::subs::{self, SidecarName};
use crate::vtt;
use crate::worker::{remote_input_url, JobStatus, WorkerHub, WorkerSettings};
use serde::Serialize;

/// Subtitle indexes of sidecar files start here (embedded ones keep their stream index).
pub const SIDECAR_BASE: i32 = 1000;
/// Subtitles downloaded for a file (OpenSubtitles) are numbered from 2000.
pub const DOWNLOADED_BASE: i32 = 2000;

/// What the manager needs from the media server.
#[async_trait]
pub trait Backend: Send + Sync + 'static {
    /// `http://127.0.0.1:<port>/stream/...`: reads go through the read-ahead and index cache.
    fn loopback_url(&self, source: &str, path: &str) -> String;
    /// Keyframe times (seconds) of the file, from its cached open index, if it has any.
    async fn keyframes(&self, source: &str, path: &str) -> Option<Vec<f64>>;
    /// File names in a folder of a source (cheap listing), None when it can't be listed.
    async fn list_dir(&self, source: &str, dir: &str) -> Option<Vec<String>>;
    /// Reads a small file.
    async fn fetch(&self, source: &str, path: &str, max_bytes: usize) -> anyhow::Result<Bytes>;
    /// Make the file quick to read (build its open index if it has none) and return the
    /// duration the index knows. Called before probing so ffprobe reads from the cache.
    async fn prepare(&self, _source: &str, _path: &str) -> Option<u64> {
        None
    }
    /// New range requests this source has sent upstream so far (for start timelines).
    fn upstream_requests(&self, _source: &str) -> u64 {
        0
    }
    /// A short-lived signed token that lets a remote transcode worker read `/stream`
    /// (None: the stream needs no token).
    fn stream_token(&self) -> Option<String> {
        None
    }
    /// The file's title and every other available file of it, best first, with live source
    /// health (a source whose circuit is open is `down`). None: failover is not available.
    async fn siblings(&self, _source: &str, _path: &str) -> Option<Siblings> {
        None
    }
    /// Why reads of this file are failing right now (its source is down, or reads through the
    /// loopback stream just failed), or None when nothing is known to be wrong.
    async fn input_trouble(&self, _source: &str, _path: &str) -> Option<String> {
        None
    }

    /// What the server measured of this source (speed of a connection, request times). None:
    /// nothing measured yet, or a source that needs no measuring (a local disk): the rules that
    /// use it then do nothing.
    fn source_stats(&self, _source: &str) -> Option<source_fit::SourceStats> {
        None
    }

    /// The file could not be read for this session (the session is failing over from it): the
    /// server counts it, and retires a copy its source keeps refusing.
    async fn input_failed(&self, _source: &str, _path: &str, _why: &str) {}
}

#[derive(Debug, Clone)]
pub struct PlaybackConfig {
    pub ffmpeg: FfmpegConfig,
    pub ffprobe_path: String,
    pub transcode_dir: PathBuf,
    /// Transcodes (video re-encodes) running at once.
    pub max_transcodes: usize,
    /// Kill ffmpeg when the client hasn't fetched anything for this long.
    pub idle_secs: u64,
    /// Forget a session nobody has touched for this long.
    pub session_ttl_secs: u64,
    /// Kill ffmpeg when it is this many segments ahead of the client.
    pub ahead_segments: usize,
    /// How long a segment request waits for ffmpeg.
    pub wait_secs: u64,
    /// Remote transcode workers; None: every transcode runs here.
    pub workers: Option<WorkerSettings>,
    /// ffmpeg making no progress for this long while the input is known to be failing counts
    /// as a dead input (the session then fails over).
    pub stall_secs: u64,
}

impl PlaybackConfig {
    pub fn new(ffmpeg: FfmpegConfig, ffprobe_path: String, transcode_dir: PathBuf) -> Self {
        Self {
            ffmpeg,
            ffprobe_path,
            transcode_dir,
            max_transcodes: 4,
            idle_secs: 60,
            session_ttl_secs: 1800,
            ahead_segments: 15,
            wait_secs: 60,
            workers: None,
            stall_secs: 15,
        }
    }
}

#[derive(Debug)]
pub enum StartError {
    /// `max_transcodes` is reached.
    Busy(usize),
    Failed(String),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy(n) => write!(f, "{n} transcodes are already running; try again shortly"),
            Self::Failed(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for StartError {}

#[derive(Debug)]
pub enum FetchError {
    NotFound,
    /// The session is over: the server was restarted (sessions live in memory) or its files were
    /// removed. The player should start a new session where it left off.
    SessionEnded,
    /// Image subtitles can't be turned into text.
    Unsupported(String),
    Timeout,
    Failed(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(f, "not found"),
            Self::SessionEnded => write!(f, "session ended"),
            Self::Unsupported(s) | Self::Failed(s) => write!(f, "{s}"),
            Self::Timeout => write!(f, "timed out waiting for ffmpeg"),
        }
    }
}

impl std::error::Error for FetchError {}

#[derive(Debug, Clone)]
pub struct Sidecar {
    pub name: SidecarName,
    /// Path of the file within the source.
    pub path: String,
}

#[derive(Debug, Clone, PartialEq)]
enum SubOrigin {
    Embedded(i32),
    Downloaded(PathBuf),
    Sidecar(String),
}

/// A text subtitle a client can load as WebVTT.
#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleEntry {
    pub index: i32,
    pub language: Option<String>,
    pub title: Option<String>,
    pub codec: String,
    pub external: bool,
    pub forced: bool,
    pub default: bool,
    origin: SubOrigin,
}

pub struct StartRequest {
    pub id: String,
    pub source: String,
    pub path: String,
    pub media: MediaInfo,
    /// None: the client sent no profile; the file is played directly.
    pub request: PlayRequest,
    pub start_ms: i64,
    /// Integrated loudness (LUFS) of the file, when it has been measured: converted audio is
    /// levelled from it (see `audio_level`).
    pub loudness_lufs: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Started {
    pub decision: Decision,
    /// Gain (dB) the server applies while converting the audio (0 when it is copied): what the
    /// player is told about the file's loudness must include it.
    pub audio_gain_db: f32,
    pub subtitles: Vec<SubtitleEntry>,
    pub quality: QualityInfo,
}

/// The quality a session plays at, for the play answer.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityInfo {
    /// What the player asked for: `auto`, `original`, `high`, `medium` or `low`.
    pub setting: String,
    /// What plays: the setting, or `original` when that level changes nothing for this file.
    pub level: quality::Level,
    /// The server lowered it by advice (the player followed it).
    pub automatic: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// A plain sentence for the player when `automatic`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The levels this file can be played at, original first.
    pub options: Vec<quality::LevelOption>,
}

/// What a session's quality was started with.
struct QualityState {
    auto: bool,
    level: quality::Level,
    reason: Option<String>,
    file_kbps: Option<i64>,
    file_height: Option<i32>,
}

struct RunState {
    child: Option<Child>,
    /// The job a remote worker is running instead of a local `child`.
    remote: Option<String>,
    first: usize,
    failures: u32,
    /// The local ffmpeg is stopped (SIGSTOP) because it got far ahead of the player.
    paused: bool,
    /// The run reached the end of the file and exited cleanly: what it wrote is all there is,
    /// and a request for one of its segments needs no new ffmpeg.
    finished: bool,
}

/// What ffmpeg reads for a session now: the original file until a failover switches it.
#[derive(Clone)]
struct Current {
    source: String,
    path: String,
    input_url: String,
    decision: Decision,
    facts: SourceFacts,
}

#[derive(Default)]
struct FailState {
    /// Inputs already used or tried; each is tried once per session.
    tried: HashSet<(String, String)>,
    switches: Vec<Switch>,
    exhausted: bool,
}

struct Session {
    id: String,
    source: String,
    path: String,
    /// The decision the session started with (the method of an HLS session never becomes direct).
    decision: Decision,
    cur: Mutex<Current>,
    fail: Mutex<FailState>,
    orig: OrigFacts,
    plan: SegmentPlan,
    rendition: Rendition,
    dir: PathBuf,
    subs: Vec<SubtitleEntry>,
    start_segment: usize,
    last_seen: Mutex<Instant>,
    /// When the player last said it is paused (its progress report carries that). A paused
    /// player stops fetching, which is not the same as having gone away.
    paused_report: Mutex<Option<Instant>>,
    last_segment: AtomicUsize,
    /// Bumped by every media segment request. Only the newest request may restart ffmpeg: an
    /// older one still waiting (the segment before a seek, a cancelled prefetch) would otherwise
    /// restart it back at its own segment, and the two would take turns restarting it forever.
    want_gen: std::sync::atomic::AtomicU64,
    /// How many times ffmpeg was started for this session.
    starts: std::sync::atomic::AtomicU64,
    /// The slow-start rule has been looked at for this session (once per session).
    slow_start_checked: AtomicBool,
    run: AsyncMutex<RunState>,
    init: OnceCell<Bytes>,
    tracks: OnceCell<Vec<TrackInfo>>,
    /// Per ffmpeg run (keyed by the segment it started at): where its zero is on the file's
    /// timeline, once known. A segment belongs to the latest run that started at or before it.
    anchors: Mutex<std::collections::BTreeMap<usize, Option<f64>>>,
    /// Finished segments that left out an open GOP's leading frames (a run started at them).
    /// A run that starts earlier writes them whole, joined to what comes before: these go.
    trimmed: Mutex<std::collections::BTreeSet<usize>>,
    stopped: AtomicBool,
    /// The first media segment has gone out: the start is over.
    first_out: AtomicBool,
    quality: QualityState,
    health: Mutex<quality::Health>,
}

impl Session {
    fn touch(&self) {
        *self.last_seen.lock().unwrap() = Instant::now();
    }
    fn idle(&self) -> Duration {
        self.last_seen.lock().unwrap().elapsed()
    }
    /// The player reported a pause a moment ago (it reports every ten seconds or so).
    fn client_paused(&self) -> bool {
        self.paused_report
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed() < PAUSE_REPORT_FRESH)
    }
    fn current(&self) -> Current {
        self.cur.lock().unwrap().clone()
    }
    fn is_hls(&self) -> bool {
        self.decision.method != Method::Direct
    }
    fn raw(&self, n: usize) -> PathBuf {
        self.dir.join(format!("raw_{n:05}.mp4"))
    }
    fn fin(&self, n: usize) -> PathBuf {
        self.dir.join(format!("{n}.m4s"))
    }
}

/// A folder listing: when it was asked for, and the answer (shared by everyone asking at once).
type DirListing = (
    Instant,
    Arc<tokio::sync::OnceCell<Option<Arc<Vec<String>>>>>,
);

pub struct PlaybackService {
    cfg: PlaybackConfig,
    backend: Arc<dyn Backend>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    dir_cache: Mutex<HashMap<(String, String), DirListing>>,
    extract_locks: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
    hub: Option<Arc<WorkerHub>>,
    /// How each recent probe went, until the play that follows it starts: (ms, upstream requests).
    probes: Mutex<HashMap<(String, String), (u64, u64)>>,
    /// Sessions whose first segment is still to come, for the "start timeline" log.
    timelines: Mutex<HashMap<String, Timeline>>,
    /// How long recent plays took to their first segment, per source (ms, newest last).
    first_segments: Mutex<HashMap<String, std::collections::VecDeque<u64>>>,
    /// AI dubbing: the audio renditions a session offers besides its own.
    dub: std::sync::OnceLock<Arc<dyn crate::dub::DubHook>>,
}

/// Where a play start is, in steps a viewer can follow. The labels are the same in every app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartStage {
    /// 1-based step now under way.
    pub stage: u8,
    /// How many steps this kind of start has (2 for a direct play, 3 for a converted one).
    pub steps: u8,
    pub label: &'static str,
    /// The first part has gone out: nothing left to wait for.
    pub ready: bool,
}

impl StartStage {
    const CONTACTING: &'static str = "Contacting storage";
    const FETCHING: &'static str = "Fetching the first part";
    const PREPARING: &'static str = "Preparing the stream";

    /// `hls`: the server converts the file (remux or transcode). The other inputs say how far the
    /// start has got: ffmpeg is running, storage has answered it, its first output is on disk.
    fn of(
        hls: bool,
        ready: bool,
        ffmpeg_running: bool,
        storage_answered: bool,
        data: bool,
    ) -> Self {
        if !hls {
            return Self {
                stage: 2,
                steps: 2,
                label: Self::FETCHING,
                ready: false,
            };
        }
        let (stage, label) = if ready || data {
            (3, Self::PREPARING)
        } else if ffmpeg_running && storage_answered {
            (2, Self::FETCHING)
        } else {
            (1, Self::CONTACTING)
        };
        Self {
            stage,
            steps: 3,
            label,
            ready,
        }
    }
}

/// What a play start costs, logged once its first segment is out.
struct Timeline {
    began: Instant,
    requests_at_start: u64,
    source: String,
    probe: Option<(u64, u64)>,
}

/// Highest segment number with a finished file (`N.m4s`) or a complete raw one in the folder.
fn read_dir_max_done(dir: &Path) -> Option<usize> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            match name.strip_suffix(".m4s") {
                Some(n) => n.parse::<usize>().ok(),
                None => name
                    .strip_prefix("raw_")?
                    .strip_suffix(".mp4")?
                    .parse::<usize>()
                    .ok(),
            }
        })
        .max()
}

/// The newest raw segment and its size: changes while ffmpeg writes.
fn progress_mark(dir: &Path) -> (Option<usize>, u64) {
    let newest = read_dir_max_index(dir);
    let len = newest
        .and_then(|n| std::fs::metadata(dir.join(format!("raw_{n:05}.mp4"))).ok())
        .map_or(0, |m| m.len());
    (newest, len)
}

fn read_dir_max_index(dir: &Path) -> Option<usize> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            name.strip_prefix("raw_")?
                .strip_suffix(".mp4")?
                .parse::<usize>()
                .ok()
        })
        .max()
}

/// A pause report this fresh means the player is still there, just paused.
const PAUSE_REPORT_FRESH: Duration = Duration::from_secs(45);

/// How long a quiet player's ffmpeg is kept. A player that said it is paused is waiting for a
/// press of play, not gone: the ffmpeg is kept as long as one that was stopped for being far
/// ahead, because starting a new one means opening the source and seeking it again (nine
/// seconds on a good source, far more on a slow one) before the first segment after the press.
fn idle_limit(idle_secs: u64, ffmpeg_paused: bool, client_paused: bool) -> u64 {
    if ffmpeg_paused || client_paused {
        idle_secs.saturating_mul(10)
    } else {
        idle_secs
    }
}

/// How far ffmpeg's output runs ahead of the player: from the later of the segment the player
/// last asked for and the one this run started at (a run never counts as ahead of its own start).
fn segments_ahead(produced: Option<usize>, last_fetched: usize, run_first: usize) -> usize {
    produced
        .unwrap_or(0)
        .saturating_sub(last_fetched.max(run_first))
}

async fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    tokio::fs::write(&tmp, data).await?;
    tokio::fs::rename(&tmp, path).await
}

fn decode_text(b: &[u8]) -> String {
    if b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]) {
        let le = b[0] == 0xFF;
        let units: Vec<u16> = b[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            })
            .collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        // legacy single-byte files
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

impl PlaybackService {
    pub fn new(cfg: PlaybackConfig, backend: Arc<dyn Backend>) -> Arc<Self> {
        // leftovers of a crashed run
        let _ = std::fs::remove_dir_all(cfg.transcode_dir.join("sessions"));
        let _ = std::fs::create_dir_all(cfg.transcode_dir.join("sessions"));
        let _ = std::fs::create_dir_all(cfg.transcode_dir.join("subs"));
        let hub = cfg.workers.clone().map(WorkerHub::new);
        let svc = Arc::new(Self {
            cfg,
            backend,
            sessions: Default::default(),
            dir_cache: Default::default(),
            extract_locks: Default::default(),
            hub,
            probes: Default::default(),
            timelines: Default::default(),
            first_segments: Default::default(),
            dub: Default::default(),
        });
        let weak: Weak<Self> = Arc::downgrade(&svc);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let Some(s) = weak.upgrade() else { break };
                s.reap().await;
            }
        });
        svc
    }

    pub fn config(&self) -> &PlaybackConfig {
        &self.cfg
    }

    /// The remote transcode worker hub, when `worker_key` is set.
    pub fn workers(&self) -> Option<&Arc<WorkerHub>> {
        self.hub.as_ref()
    }

    /// The URL ffmpeg reads a file from (this server's own `/stream`, no token needed).
    pub fn loopback_url(&self, source: &str, path: &str) -> String {
        self.backend.loopback_url(source, path)
    }

    // ---- probing ----

    /// ffprobe of a file through the loopback stream.
    pub async fn probe(&self, source: &str, path: &str) -> anyhow::Result<ProbeResult> {
        let url = self.backend.loopback_url(source, path);
        self.probe_at(source, path, &url).await
    }

    /// The same for a file nobody is waiting for: read as background work, so it takes nothing from
    /// a viewer and is not taken for one.
    pub async fn probe_in_background(
        &self,
        source: &str,
        path: &str,
    ) -> anyhow::Result<ProbeResult> {
        let url = format!("{}?bg=1", self.backend.loopback_url(source, path));
        self.probe_at(source, path, &url).await
    }

    async fn probe_at(&self, source: &str, path: &str, url: &str) -> anyhow::Result<ProbeResult> {
        let t0 = Instant::now();
        let req0 = self.backend.upstream_requests(source);
        let indexed_duration = self.backend.prepare(source, path).await;
        let prepared = t0.elapsed();
        let mut r = run_ffprobe(&self.cfg.ffprobe_path, url, Duration::from_secs(30)).await?;
        let (ms, reqs) = (
            t0.elapsed().as_millis() as u64,
            self.backend.upstream_requests(source).saturating_sub(req0),
        );
        tracing::debug!(
            source,
            path,
            prepare_ms = prepared.as_millis() as u64,
            probe_ms = ms,
            requests = reqs,
            "probed"
        );
        {
            let mut p = self.probes.lock().unwrap();
            if p.len() > 256 {
                p.clear();
            }
            p.insert((source.to_string(), path.to_string()), (ms, reqs));
        }
        if r.duration_ms.filter(|d| *d > 0).is_none() {
            r.duration_ms = indexed_duration.map(|d| d as i64);
        }
        Ok(r)
    }

    // ---- sessions ----

    fn session(&self, id: &str) -> Option<Arc<Session>> {
        let s = self.sessions.lock().unwrap().get(id).cloned()?;
        s.touch();
        Some(s)
    }

    /// The `(source, path)` of the file a session plays.
    pub fn session_file(&self, id: &str) -> Option<(String, String)> {
        self.session(id).map(|s| (s.source.clone(), s.path.clone()))
    }

    /// Stream index of the audio track a session plays.
    pub fn session_audio_index(&self, id: &str) -> Option<i32> {
        self.session(id).and_then(|s| s.decision.audio_index)
    }

    /// The player's progress report: whether it is paused. Not activity (a paused player fetches
    /// nothing), but it keeps the session and its ffmpeg from being dropped as abandoned.
    pub fn note_paused(&self, id: &str, paused: bool) {
        if let Some(s) = self.session(id) {
            *s.paused_report.lock().unwrap() = paused.then(Instant::now);
        }
        if let Some(h) = self.dub.get() {
            h.paused(id, paused);
        }
    }

    /// Plug in AI dubbing (once): the master playlist then lists a session's dubs and the
    /// `dub/...` files are answered by `hook`.
    pub fn set_dub_hook(&self, hook: Arc<dyn crate::dub::DubHook>) {
        let _ = self.dub.set(hook);
    }

    pub fn dub_hook(&self) -> Option<&Arc<dyn crate::dub::DubHook>> {
        self.dub.get()
    }

    pub fn has_session(&self, id: &str) -> bool {
        self.sessions.lock().unwrap().contains_key(id)
    }

    /// Transcodes that count against `max_transcodes`: registered and not gone quiet.
    pub fn transcodes_in_use(&self) -> usize {
        let idle = Duration::from_secs(self.cfg.idle_secs);
        self.sessions
            .lock()
            .unwrap()
            .values()
            .filter(|s| {
                s.cur.lock().unwrap().decision.method == Method::Transcode
                    && !s.stopped.load(Ordering::Relaxed)
                    && s.idle() < idle
            })
            .count()
    }

    async fn dir_names(&self, source: &str, dir: &str) -> Option<Arc<Vec<String>>> {
        let key = (source.to_string(), dir.to_string());
        // One listing per folder at a time: a play asks while the same folder is already being
        // listed ahead of it (see `warm_sidecars`), and waits for that answer.
        let cell = {
            let mut c = self.dir_cache.lock().unwrap();
            c.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(300));
            c.entry(key.clone())
                .or_insert_with(|| (Instant::now(), Arc::new(tokio::sync::OnceCell::new())))
                .1
                .clone()
        };
        let names = cell
            .get_or_init(|| async { self.backend.list_dir(source, dir).await.map(Arc::new) })
            .await
            .clone();
        if names.is_none() {
            // not remembered: the next play asks again
            let mut c = self.dir_cache.lock().unwrap();
            if c.get(&key).is_some_and(|(_, x)| Arc::ptr_eq(x, &cell)) {
                c.remove(&key);
            }
        }
        names
    }

    /// Lists a file's folder now, so the subtitle files beside it are known by the time its
    /// play starts (on a slow source the listing is a round trip of its own).
    pub async fn warm_sidecars(&self, source: &str, path: &str) {
        let _ = self.sidecars(source, path).await;
    }

    /// Sidecar subtitle files next to a file, from a cached folder listing.
    pub async fn sidecars(&self, source: &str, path: &str) -> Vec<Sidecar> {
        let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
        let Some(names) = self.dir_names(source, dir).await else {
            return vec![];
        };
        subs::find_sidecars(file, &names)
            .into_iter()
            .map(|name| {
                let path = if dir.is_empty() {
                    name.file.clone()
                } else {
                    format!("{dir}/{}", name.file)
                };
                Sidecar { name, path }
            })
            .collect()
    }

    /// The text subtitles of a file: embedded text tracks (their stream index) then sidecars (1000+).
    pub async fn subtitle_entries(
        &self,
        source: &str,
        path: &str,
        media: &MediaInfo,
    ) -> Vec<SubtitleEntry> {
        let mut out: Vec<SubtitleEntry> = media
            .subs
            .iter()
            .filter(|s| !is_image_subtitle(&s.codec))
            .map(|s| SubtitleEntry {
                index: s.index,
                language: s.language.clone(),
                title: s.title.clone(),
                codec: crate::profile::norm_codec(&s.codec),
                external: false,
                forced: s.forced,
                default: s.default,
                origin: SubOrigin::Embedded(s.index),
            })
            .collect();
        for (k, sc) in self.sidecars(source, path).await.into_iter().enumerate() {
            out.push(SubtitleEntry {
                index: SIDECAR_BASE + k as i32,
                language: sc.name.language.clone(),
                title: sc.name.title.clone(),
                codec: sc.name.ext.clone(),
                external: true,
                forced: sc.name.forced,
                default: false,
                origin: SubOrigin::Sidecar(sc.path),
            });
        }
        for (k, (file, lang, label)) in self.downloaded(source, path).await.into_iter().enumerate()
        {
            out.push(SubtitleEntry {
                index: DOWNLOADED_BASE + k as i32,
                language: Some(lang),
                title: Some(if label.is_empty() {
                    "Downloaded".into()
                } else {
                    label
                }),
                codec: "vtt".into(),
                external: true,
                forced: false,
                default: false,
                origin: SubOrigin::Downloaded(file),
            });
        }
        out
    }

    /// Decides how to play a file, and registers the session (subtitles, and the HLS state
    /// when the decision is not direct play).
    pub async fn start(&self, req: StartRequest) -> Result<Started, StartError> {
        let subs = self
            .subtitle_entries(&req.source, &req.path, &req.media)
            .await;
        let sel = Selection {
            audio_index: req.request.audio_index,
            subtitle_index: req.request.subtitle_index,
            no_video_copy: None,
            force_hls: req.request.force_hls,
        };
        let mut decision = match &req.request.profile {
            Some(p) => decide(&req.media, p, &sel),
            None => Decision {
                method: Method::Direct,
                reasons: vec![],
                video: crate::decision::VideoPlan::Copy,
                audio: crate::decision::AudioPlan::Copy,
                audio_index: None,
                burn_subtitle: None,
                tonemap: false,
                software_decode: false,
            },
        };
        let profile: ClientProfile = req.request.profile.clone().unwrap_or_default();
        let mut plan = SegmentPlan::grid(1.0);
        if decision.method != Method::Direct {
            let dur_s = req
                .media
                .duration_ms
                .filter(|d| *d > 0)
                .ok_or_else(|| StartError::Failed("the file's duration is unknown".into()))?
                as f64
                / 1000.0;
            if decision.method == Method::Remux {
                let kf = self.backend.keyframes(&req.source, &req.path).await;
                match kf.and_then(|k| SegmentPlan::from_keyframes(&k, dur_s, SEGMENT_SECS)) {
                    Some(p) => plan = p,
                    None => {
                        let why = "no keyframe index for this file yet, so the video is re-encoded";
                        decision = decide(
                            &req.media,
                            &profile,
                            &Selection {
                                no_video_copy: Some(why),
                                ..sel
                            },
                        );
                    }
                }
            }
            if decision.method != Method::Remux {
                plan = SegmentPlan::grid(dur_s);
            }
            if decision.method == Method::Transcode {
                // workers add their slots to the limit
                let n = self.cfg.max_transcodes + self.hub.as_ref().map_or(0, |h| h.total_slots());
                if self.transcodes_in_use() >= n {
                    return Err(StartError::Busy(n));
                }
            }
        }
        let dir = self.cfg.transcode_dir.join("sessions").join(&req.id);
        if decision.method != Method::Direct {
            std::fs::create_dir_all(&dir).map_err(|e| StartError::Failed(e.to_string()))?;
        }
        let v = req.media.video.as_ref();
        let out_h = match &decision.video {
            crate::decision::VideoPlan::Encode {
                max_height: Some(h),
                ..
            } => Some(*h),
            _ => v.and_then(|v| v.height),
        };
        let out_w = match (v.and_then(|v| v.width), v.and_then(|v| v.height), out_h) {
            (Some(w), Some(h), Some(oh)) if h > 0 => {
                Some(((w as i64 * oh as i64 / h as i64) as i32 + 1) & !1)
            }
            _ => None,
        };
        // The file's bitrate when it is known (the API measures it from size and duration when the
        // probe has none); 8 Mbit/s only when nothing is known at all.
        let bandwidth_kbps = req.media.total_bitrate_kbps().unwrap_or(8000);
        let start_s = req.start_ms.max(0) as f64 / 1000.0;
        let q_kbps = req.media.total_bitrate_kbps();
        let q_height = v.and_then(|v| v.height);
        let q_level = quality::effective(quality::requested(&req.request), q_kbps, q_height);
        let q_info = QualityInfo {
            setting: req
                .request
                .quality
                .clone()
                .unwrap_or_else(|| "original".into())
                .to_ascii_lowercase(),
            level: q_level,
            automatic: q_level != quality::Level::Original && req.request.quality_reason.is_some(),
            reason: req.request.quality_reason.clone(),
            message: req.request.quality_reason.as_deref().map(|r| {
                match r {
                    "server" => "Playing in lower quality to keep it smooth (the server can't keep up with the original).",
                    _ => "Playing in lower quality to keep it smooth (your connection can't keep up with the original).",
                }
                .to_string()
            }),
            options: quality::options(q_kbps, q_height),
        };
        let (audio_channels, audio_gain_db) = crate::audio_level::for_track(
            &req.media,
            decision.audio_index,
            &decision.audio,
            req.loudness_lufs,
        );
        let session = Arc::new(Session {
            id: req.id.clone(),
            source: req.source.clone(),
            path: req.path.clone(),
            cur: Mutex::new(Current {
                source: req.source.clone(),
                path: req.path.clone(),
                input_url: self.backend.loopback_url(&req.source, &req.path),
                decision: decision.clone(),
                facts: SourceFacts {
                    width: v.and_then(|v| v.width),
                    height: v.and_then(|v| v.height),
                    hevc: v.is_some_and(|v| crate::profile::norm_codec(&v.codec) == "hevc"),
                    audio_channels,
                    audio_gain_db,
                },
            }),
            fail: Mutex::new(FailState::default()),
            orig: OrigFacts::from_media(&req.media, decision.audio_index),
            plan: plan.clone(),
            rendition: hls::rendition_for(&decision, &req.media, out_w.zip(out_h), bandwidth_kbps),
            dir,
            subs: subs.clone(),
            start_segment: if decision.method == Method::Direct {
                0
            } else {
                plan.index_at(start_s)
            },
            decision: decision.clone(),
            last_seen: Mutex::new(Instant::now()),
            paused_report: Mutex::new(None),
            // Where the player starts: until it fetches something, that is where it "is". (From
            // 0, a session starting mid-file looked hundreds of segments ahead, so its ffmpeg was
            // paused before making the init the player was waiting for, and neither moved.)
            last_segment: AtomicUsize::new(if decision.method == Method::Direct {
                0
            } else {
                plan.index_at(start_s)
            }),
            want_gen: std::sync::atomic::AtomicU64::new(0),
            starts: std::sync::atomic::AtomicU64::new(0),
            slow_start_checked: AtomicBool::new(false),
            run: AsyncMutex::new(RunState {
                child: None,
                remote: None,
                first: 0,
                failures: 0,
                paused: false,
                finished: false,
            }),
            init: OnceCell::new(),
            tracks: OnceCell::new(),
            anchors: Mutex::new(Default::default()),
            trimmed: Mutex::new(Default::default()),
            stopped: AtomicBool::new(false),
            first_out: AtomicBool::new(false),
            quality: QualityState {
                auto: quality::is_auto(&req.request) || req.request.quality_reason.is_some(),
                level: q_level,
                reason: req.request.quality_reason.clone(),
                file_kbps: q_kbps,
                file_height: q_height,
            },
            health: Mutex::new(quality::Health::new()),
        });
        if decision.method != Method::Direct {
            let probe = self
                .probes
                .lock()
                .unwrap()
                .remove(&(req.source.clone(), req.path.clone()));
            let mut t = self.timelines.lock().unwrap();
            if t.len() > 256 {
                t.clear();
            }
            t.insert(
                req.id.clone(),
                Timeline {
                    began: Instant::now(),
                    requests_at_start: self.backend.upstream_requests(&req.source),
                    source: req.source.clone(),
                    probe,
                },
            );
        }
        self.sessions.lock().unwrap().insert(req.id, session);
        Ok(Started {
            audio_gain_db,
            decision,
            subtitles: subs,
            quality: q_info,
        })
    }

    pub async fn stop(&self, id: &str) {
        let s = self.sessions.lock().unwrap().remove(id);
        if let Some(s) = s {
            self.close(&s).await;
        }
    }

    async fn close(&self, s: &Session) {
        s.stopped.store(true, Ordering::Relaxed);
        let mut run = s.run.lock().await;
        self.kill_run(&mut run).await;
        drop(run);
        let _ = tokio::fs::remove_dir_all(&s.dir).await;
    }

    /// Background upkeep: idle and runaway ffmpeg processes, old segments, stale sessions.
    async fn reap(&self) {
        let sessions: Vec<Arc<Session>> = self.sessions.lock().unwrap().values().cloned().collect();
        for s in sessions {
            if s.idle() > Duration::from_secs(self.cfg.session_ttl_secs) && !s.client_paused() {
                self.sessions.lock().unwrap().remove(&s.id);
                self.close(&s).await;
                continue;
            }
            if !s.is_hls() {
                continue;
            }
            let Ok(mut run) = s.run.try_lock() else {
                continue;
            };
            let running = run.remote.is_some()
                || match run.child.as_mut() {
                    Some(c) => matches!(c.try_wait(), Ok(None)),
                    None => false,
                };
            if running {
                let ahead = segments_ahead(
                    read_dir_max_index(&s.dir),
                    s.last_segment.load(Ordering::Relaxed),
                    run.first,
                );
                // A player with a full buffer stops fetching for a while (AVPlayer often holds
                // a minute or more). A paused ffmpeg costs nothing and carries on from where it
                // was; killing it means the next segment waits for a fresh ffmpeg to reopen and
                // seek the file, which on a slow source stalls playback. So a paused one is
                // kept ten times as long.
                let idle_limit = idle_limit(self.cfg.idle_secs, run.paused, s.client_paused());
                if s.idle() > Duration::from_secs(idle_limit) {
                    tracing::info!(session = %s.id, paused = run.paused, "client stopped fetching: stopping ffmpeg");
                    self.kill_run(&mut run).await;
                } else if ahead > self.cfg.ahead_segments && !run.paused {
                    // Pause, don't kill: a new ffmpeg has to open and seek the input again,
                    // which on a slow source costs ten seconds or more each time. A paused one
                    // carries on from where it was when the player catches up.
                    if run.remote.is_none() && signal(&run, libc::SIGSTOP) {
                        tracing::debug!(session = %s.id, ahead, "ffmpeg is far ahead: pausing it");
                        run.paused = true;
                    } else {
                        tracing::debug!(session = %s.id, ahead, "ffmpeg is far ahead: stopping it");
                        self.kill_run(&mut run).await;
                    }
                } else if run.paused && ahead <= self.cfg.ahead_segments / 2 {
                    resume(&mut run);
                }
            }
            drop(run);
            // drop finished segments well behind the client (a seek back regenerates them)
            let last = s.last_segment.load(Ordering::Relaxed);
            if last > 40 {
                if let Ok(rd) = std::fs::read_dir(&s.dir) {
                    for e in rd.flatten() {
                        let n = e.file_name().into_string().ok().and_then(|n| {
                            n.strip_suffix(".m4s").and_then(|x| x.parse::<usize>().ok())
                        });
                        if n.is_some_and(|n| n + 30 < last) {
                            let _ = std::fs::remove_file(e.path());
                        }
                    }
                }
            }
        }
    }

    // ---- HLS ----

    fn hls_session(&self, id: &str) -> Result<Arc<Session>, FetchError> {
        let s = self.session(id).ok_or(FetchError::SessionEnded)?;
        if !s.is_hls() {
            return Err(FetchError::NotFound);
        }
        Ok(s)
    }

    pub fn master_playlist(&self, id: &str) -> Result<String, FetchError> {
        self.master_playlist_with(id, false)
    }

    /// The master playlist; `separate_original` asks for the original sound as a rendition of its
    /// own when the session offers a dub (for a player that mishandles the default).
    pub fn master_playlist_with(
        &self,
        id: &str,
        separate_original: bool,
    ) -> Result<String, FetchError> {
        let s = self.hls_session(id)?;
        if let Some(mut offer) = self.dub.get().and_then(|h| h.offer(id)) {
            offer.separate_original |= separate_original;
            return Ok(hls::master_playlist_with_audio(
                &s.rendition,
                "index.m3u8",
                &offer,
            ));
        }
        Ok(hls::master_playlist(&s.rendition, "index.m3u8"))
    }

    /// Whether `id` is a session with an HLS playlist (dub files are only served for those).
    pub fn is_hls_session(&self, id: &str) -> bool {
        self.hls_session(id).is_ok()
    }

    pub fn media_playlist(&self, id: &str) -> Result<String, FetchError> {
        let s = self.hls_session(id)?;
        Ok(hls::media_playlist(&s.plan, s.start_segment))
    }

    /// Whether this session's next run goes to a remote worker.
    fn wants_worker(&self, cur: &Current) -> bool {
        let Some(hub) = &self.hub else { return false };
        cur.decision.method == Method::Transcode
            && matches!(
                cur.decision.video,
                crate::decision::VideoPlan::Encode { .. }
            )
            && (hub.prefer() || self.transcodes_in_use() > self.cfg.max_transcodes)
    }

    /// Hands the run to a worker. None: no worker can take it right now.
    fn start_remote(&self, s: &Session, cur: &Current, from: usize) -> Option<String> {
        let hub = self.hub.as_ref()?;
        if !self.wants_worker(cur) {
            return None;
        }
        let token = self.backend.stream_token();
        let job = hub.schedule(&cur.decision, &s.id, &s.dir, from, |t| {
            let url = remote_input_url(&cur.input_url, &t.server_url, token.as_deref());
            // the output pattern is relative: the worker runs ffmpeg in its own scratch folder
            let job = Job {
                input_url: &url,
                first_segment: from,
                plan: &s.plan,
                decision: &cur.decision,
                source: cur.facts,
                out_dir: Path::new(""),
            };
            build_args(&t.ffmpeg, &job)
        })?;
        tracing::info!(session = %s.id, segment = from, job = %job, "transcode runs on a worker");
        Some(job)
    }

    /// Stops the local ffmpeg and tells a worker to stop its job.
    async fn kill_run(&self, run: &mut RunState) {
        if let (Some(job), Some(hub)) = (run.remote.take(), &self.hub) {
            // the record stays for a while, so late uploads get "gone" and the worker stops
            hub.cancel(&job);
        }
        kill(run).await;
    }

    /// Whether the current run is producing (or has produced) segment `n`.
    async fn covers(&self, s: &Arc<Session>, n: usize) -> bool {
        let run = s.run.lock().await;
        let newest = read_dir_max_index(&s.dir);
        (run.child.is_some() || run.remote.is_some())
            && n >= run.first
            && newest.is_none_or(|m| n <= m + 3)
            || s.raw(n).exists()
    }

    /// Makes sure an ffmpeg run (local, or a job on a worker) is producing segment `n`.
    async fn ensure_run(&self, s: &Arc<Session>, n: usize) -> Result<(), FetchError> {
        let mut run = s.run.lock().await;
        if run.paused {
            resume(&mut run);
        }
        let mut exited_ok = false;
        // Why the run ended badly, when it did: the input may be what died
        let mut died: Option<String> = None;
        if let Some(c) = run.child.as_mut() {
            if let Ok(Some(status)) = c.try_wait() {
                exited_ok = status.success();
                run.finished = exited_ok;
                run.child = None;
                if !exited_ok {
                    run.failures += 1;
                    died = Some(format!("ffmpeg exited with {status}"));
                } else if n >= run.first
                    && n < s.plan.len()
                    && !holds_media(&s.raw(n))
                    && !s.fin(n).exists()
                {
                    died = Some(format!(
                        "ffmpeg ended before segment {n} (the input stopped early)"
                    ));
                }
            }
        }
        let mut remote_running = false;
        let mut lost = false;
        if let (Some(job), Some(hub)) = (run.remote.clone(), &self.hub) {
            match hub.status(&job) {
                JobStatus::Running => remote_running = true,
                JobStatus::Finished => {
                    exited_ok = true;
                    run.finished = true;
                    run.remote = None;
                    hub.forget(&job);
                }
                JobStatus::Failed(e) => {
                    tracing::warn!(session = %s.id, "worker ffmpeg failed: {e}; running it here");
                    let _ = std::fs::write(s.dir.join("ffmpeg.log"), &e);
                    run.remote = None;
                    run.failures += 1;
                    died = Some("the worker's ffmpeg failed".into());
                    lost = true;
                    hub.forget(&job);
                }
                JobStatus::Lost => {
                    run.remote = None;
                    lost = true;
                    hub.forget(&job);
                }
            }
        }
        if let Some(reason) = died {
            let cur = s.current();
            let log = tokio::fs::read_to_string(s.dir.join("ffmpeg.log"))
                .await
                .unwrap_or_default();
            let trouble = self.backend.input_trouble(&cur.source, &cur.path).await;
            if trouble.is_some() || looks_like_input_error(&log) {
                let why = trouble.unwrap_or_else(|| {
                    log.lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("input error")
                        .trim()
                        .to_string()
                });
                if self.fail_over(s, n, &format!("{reason}: {why}")).await {
                    run.failures = 0;
                    exited_ok = false;
                    run.finished = false;
                    lost = false;
                } else if s.fail.lock().unwrap().exhausted {
                    return Err(FetchError::Failed(format!(
                        "the source failed ({why}) and no other copy or version is available"
                    )));
                }
            }
        }
        let newest = read_dir_max_index(&s.dir);
        let covered = n >= run.first && newest.is_none_or(|m| n <= m + 3);
        match run.child {
            Some(_) if covered => return Ok(()),
            None if remote_running && covered => return Ok(()),
            // A run that already wrote everything to the end (a remux does in seconds) covers
            // its segments for as long as they're on disk: restarting it deleted them, and
            // started ffmpeg again mid-file for every request after the first (South Park: a
            // restart a few seconds into playback, then the picture repeating and freezing)
            None if (exited_ok || run.finished)
                && n >= run.first
                && (s.fin(n).exists() || holds_media(&s.raw(n))) =>
            {
                return Ok(())
            }
            _ => {}
        }
        if run.failures >= 3 {
            let log = tokio::fs::read_to_string(s.dir.join("ffmpeg.log"))
                .await
                .unwrap_or_default();
            return Err(FetchError::Failed(format!(
                "ffmpeg keeps failing: {}",
                log.lines().last().unwrap_or("no output")
            )));
        }
        self.kill_run(&mut run).await;
        // A worker that was lost keeps what it uploaded: carry on here from the next segment
        // that is missing, instead of from `n`.
        let resume = lost && n >= run.first && read_dir_max_done(&s.dir).is_none_or(|m| n <= m + 3);
        let from = if resume {
            read_dir_max_done(&s.dir).map_or(run.first, |m| m + 1)
        } else {
            n
        };
        if from >= s.plan.len() {
            return Ok(());
        }
        if !resume {
            if let Ok(rd) = std::fs::read_dir(&s.dir) {
                for e in rd.flatten() {
                    if e.file_name().to_string_lossy().starts_with("raw_") {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        }
        // A new ffmpeg process has its own zero: segments from `from` on are placed by it
        {
            let mut a = s.anchors.lock().unwrap();
            a.retain(|k, _| *k < from);
            a.insert(from, None);
        }
        let stale: Vec<usize> = s.trimmed.lock().unwrap().range(from..).copied().collect();
        for k in stale {
            let _ = std::fs::remove_file(s.fin(k));
            s.trimmed.lock().unwrap().remove(&k);
        }
        run.finished = false;
        if !lost {
            if let Some(job) = self.start_remote(s, &s.current(), from) {
                run.remote = Some(job);
                run.first = from;
                return Ok(());
            }
        }
        let cur = s.current();
        let job = Job {
            input_url: &cur.input_url,
            first_segment: from,
            plan: &s.plan,
            decision: &cur.decision,
            source: cur.facts,
            out_dir: &s.dir,
        };
        let args = build_args(&self.cfg.ffmpeg, &job);
        let log = std::fs::File::create(s.dir.join("ffmpeg.log")).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                // The session's folder is gone (cleaned up under it): the session is over.
                FetchError::SessionEnded
            } else {
                FetchError::Failed(e.to_string())
            }
        })?;
        tracing::info!(session = %s.id, segment = from, method = ?cur.decision.method, input = %format!("{}:{}", cur.source, cur.path), "starting ffmpeg");
        s.starts.fetch_add(1, Ordering::Relaxed);
        let child = Command::new(&self.cfg.ffmpeg.path)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| FetchError::Failed(format!("cannot run {}: {e}", self.cfg.ffmpeg.path)))?;
        run.child = Some(child);
        run.first = if resume { run.first.min(from) } else { from };
        Ok(())
    }

    /// The input of this session died: switch to another file. Ok(true): the session reads a
    /// different file now (the caller restarts ffmpeg at segment `segment`). Each input is
    /// tried once; false and `exhausted` when none is left.
    async fn fail_over(&self, s: &Arc<Session>, segment: usize, reason: &str) -> bool {
        self.switch_input(s, segment, reason, false).await
    }

    /// Moves the session to another input. `slow`: the current file is fine but its source is too
    /// slow for it (a slow start), so only a copy the source of which can carry it qualifies, the
    /// file is not blamed, and a copy of the same bytes on the same source is no use.
    async fn switch_input(
        &self,
        s: &Arc<Session>,
        segment: usize,
        reason: &str,
        slow: bool,
    ) -> bool {
        let cur = s.current();
        // Not when the whole source is down: that says nothing about this file.
        if !slow && !reason.contains("is down") {
            self.backend
                .input_failed(&cur.source, &cur.path, reason)
                .await;
        }
        let mut tried = {
            let mut f = s.fail.lock().unwrap();
            f.tried.insert((
                cur.source.clone(),
                cur.path.trim_start_matches('/').to_string(),
            ));
            f.tried.clone()
        };
        // Always compared with the file the session started with (its size and duration are
        // what the segment plan was made from)
        let Some(mut sib) = self.backend.siblings(&s.source, &s.path).await else {
            return false;
        };
        if slow {
            let now = source_fit::need_kbps(sib.current.size, sib.current.duration_ms);
            sib.others.retain(|o| {
                let need = source_fit::need_kbps(o.size, o.duration_ms);
                let lighter = match (now, need) {
                    (Some(n), Some(m)) => m as f64 <= n as f64 * 0.85,
                    _ => false,
                };
                // another source, or a copy that needs clearly less from this one
                let better = o.source != cur.source || lighter;
                better && source_fit::carries(need, self.source_stats(&o.source).as_ref())
            });
        }
        loop {
            let Some(choice) = choose(&sib.current, &sib.others, &tried) else {
                if slow {
                    // nothing better to move to: the session simply carries on
                    tracing::info!(session = %s.id, %reason, "no smaller copy this source can carry");
                    return false;
                }
                s.fail.lock().unwrap().exhausted = true;
                tracing::warn!(session = %s.id, %reason, "no other copy or version to fail over to");
                return false;
            };
            let key = choice.file.key();
            tried.insert(key.clone());
            s.fail.lock().unwrap().tried.insert(key);
            let (source, path) = (
                choice.file.source.clone(),
                choice.file.path.trim_start_matches('/').to_string(),
            );
            let next = match choice.kind {
                AltKind::Identical => Current {
                    source: source.clone(),
                    path: path.clone(),
                    input_url: self.backend.loopback_url(&source, &path),
                    ..cur.clone()
                },
                AltKind::Version => {
                    let probed = match self.probe(&source, &path).await {
                        Ok(p) => p,
                        Err(e) => {
                            tracing::warn!(session = %s.id, %source, %path, "cannot probe the alternative version: {e}");
                            continue;
                        }
                    };
                    match adapt_decision(&cur.decision, &s.orig, &media_from_probe(&probed)) {
                        Ok((decision, facts)) => Current {
                            source: source.clone(),
                            path: path.clone(),
                            input_url: self.backend.loopback_url(&source, &path),
                            decision,
                            facts,
                        },
                        Err(why) => {
                            tracing::warn!(session = %s.id, %source, %path, "alternative version unusable: {why}");
                            continue;
                        }
                    }
                }
            };
            let at_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let sw = Switch {
                from_source: cur.source.clone(),
                from_path: cur.path.clone(),
                to_source: source,
                to_path: path,
                kind: choice.kind,
                reason: reason.to_string(),
                segment,
                at_ms,
            };
            tracing::warn!(session = %s.id, segment, kind = ?sw.kind, "{}", sw.summary());
            s.fail.lock().unwrap().switches.push(sw);
            *s.cur.lock().unwrap() = next;
            return true;
        }
    }

    /// What is known of a source: the server's measurements plus how long its plays usually take
    /// to their first segment (the median of the last twenty, once there are three).
    fn source_stats(&self, source: &str) -> Option<source_fit::SourceStats> {
        let mut st = self.backend.source_stats(source)?;
        let seen = self.first_segments.lock().unwrap();
        if let Some(v) = seen.get(source).filter(|v| v.len() >= 3) {
            let mut m: Vec<u64> = v.iter().copied().collect();
            m.sort_unstable();
            st.typical_first_ms = Some(m[m.len() / 2]);
        }
        Some(st)
    }

    /// The first segment is late and the source is measured not to carry the file: move the
    /// session to a smaller copy the source can carry, if there is one, instead of waiting for
    /// the player to give up. Looked at once per session; a transcode would read the same bytes,
    /// so nothing else is tried: with no such copy the session carries on and the quality advice
    /// says the storage is the limit.
    async fn on_slow_start(&self, s: &Arc<Session>, n: usize) {
        let waited = {
            let t = self.timelines.lock().unwrap();
            match t.get(&s.id) {
                Some(t) => t.began.elapsed(),
                None => return, // the first segment is out already
            }
        };
        if s.slow_start_checked.load(Ordering::Relaxed) {
            return;
        }
        let cur = s.current();
        let stats = self.source_stats(&cur.source);
        if !source_fit::slow_start(waited, s.quality.file_kbps, stats.as_ref()) {
            return;
        }
        if s.slow_start_checked.swap(true, Ordering::Relaxed) {
            return;
        }
        let first_switch = s.fail.lock().unwrap().switches.is_empty();
        tracing::info!(
            session = %s.id, source = %cur.source, waited_ms = waited.as_millis() as u64,
            file_kbps = s.quality.file_kbps, source_kbps = stats.map(|x| x.capacity_kbps()),
            "slow start: the source cannot carry this file"
        );
        if !first_switch {
            return;
        }
        let mut run = s.run.lock().await;
        let why = "the source is too slow for this file";
        if self.switch_input(s, n, why, true).await {
            // what ffmpeg read so far came from the slow copy: start again on the new input
            self.kill_run(&mut run).await;
            run.failures = 0;
        }
    }

    /// ffmpeg has made no progress while waiting for segment `n`: when the input is known to
    /// be failing, stop it and switch input. Err: nothing is left to switch to.
    async fn on_stall(&self, s: &Arc<Session>, n: usize) -> Result<(), FetchError> {
        let cur = s.current();
        let Some(trouble) = self.backend.input_trouble(&cur.source, &cur.path).await else {
            return Ok(());
        };
        let mut run = s.run.lock().await;
        let running = run.remote.is_some()
            || run
                .child
                .as_mut()
                .is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        if !running {
            return Ok(());
        }
        self.kill_run(&mut run).await;
        if self
            .fail_over(s, n, &format!("ffmpeg stalled: {trouble}"))
            .await
        {
            run.failures = 0;
        } else if s.fail.lock().unwrap().exhausted {
            return Err(FetchError::Failed(format!(
                "the source failed ({trouble}) and no other copy or version is available"
            )));
        }
        Ok(())
    }

    /// Where a session's start is, for the loading screen (None: no such session). Cheap: reads
    /// counters and one folder listing, no waiting. Does not count as activity.
    pub fn start_stage(&self, id: &str) -> Option<StartStage> {
        let s = self.sessions.lock().unwrap().get(id).cloned()?;
        if !s.is_hls() {
            // The player reads the file itself: the server only sees it handed over.
            return Some(StartStage::of(false, false, false, false, false));
        }
        let ready = s.first_out.load(Ordering::Relaxed);
        let ffmpeg_running = s.starts.load(Ordering::Relaxed) > 0;
        let storage_answered = self.timelines.lock().unwrap().get(id).is_some_and(|t| {
            self.backend
                .upstream_requests(&t.source)
                .saturating_sub(t.requests_at_start)
                > 0
        });
        let data = !ready && progress_mark(&s.dir).1 > 0;
        Some(StartStage::of(
            true,
            ready,
            ffmpeg_running,
            storage_answered,
            data,
        ))
    }

    /// How many times ffmpeg has been started for a session (None: no such session).
    pub fn ffmpeg_starts(&self, id: &str) -> Option<u64> {
        Some(
            self.sessions
                .lock()
                .unwrap()
                .get(id)?
                .starts
                .load(Ordering::Relaxed),
        )
    }

    /// Where a session's failover stands (None: no such session). Does not count as activity.
    pub fn failover_report(&self, id: &str) -> Option<FailoverReport> {
        let s = self.sessions.lock().unwrap().get(id).cloned()?;
        let f = s.fail.lock().unwrap();
        let cur = s.current();
        Some(FailoverReport {
            switches: f.switches.clone(),
            exhausted: f.exhausted,
            current: (cur.source, cur.path),
        })
    }

    /// Whether raw segment `n` is fully written: the next one exists, or ffmpeg finished.
    async fn raw_complete(&self, s: &Session, n: usize) -> bool {
        if !s.raw(n).exists() {
            return false;
        }
        if s.raw(n + 1).exists() || s.fin(n + 1).exists() {
            return true;
        }
        let mut run = s.run.lock().await;
        match run.child.as_mut() {
            None => true,
            Some(c) => matches!(c.try_wait(), Ok(Some(st)) if st.success()),
        }
    }

    async fn ensure_init(&self, s: &Session, raw_bytes: &[u8]) -> Option<()> {
        if s.init.get().is_some() {
            return Some(());
        }
        let len = fmp4::init_len(raw_bytes)?;
        let init = Bytes::from(fmp4::strip_edits(&raw_bytes[..len]));
        let _ = write_atomic(&s.dir.join("init.mp4"), &init).await;
        let _ = s.tracks.set(fmp4::parse_tracks(&init));
        let _ = s.init.set(init);
        Some(())
    }

    /// The init segment (`init.mp4`).
    pub async fn init_segment(&self, id: &str) -> Result<Bytes, FetchError> {
        let s = self.hls_session(id)?;
        let deadline = Instant::now() + Duration::from_secs(self.cfg.wait_secs);
        loop {
            s.touch();
            if let Some(i) = s.init.get() {
                return Ok(i.clone());
            }
            // Any run's first file carries the init. A run already going for a media segment
            // (a resume at segment 275, say) is left alone: forcing one from the start segment
            // here killed it, the media request then killed this one, and the two took turns
            // restarting ffmpeg every half second until the player gave up.
            let running = {
                let r = s.run.lock().await;
                r.child.is_some() || r.remote.is_some()
            };
            if !running {
                self.ensure_run(&s, s.start_segment).await?;
            }
            // any raw file with a complete moov will do
            let first = { s.run.lock().await.first };
            if let Ok(bytes) = tokio::fs::read(s.raw(first)).await {
                if self.ensure_init(&s, &bytes).await.is_some() {
                    continue;
                }
            }
            if Instant::now() > deadline {
                return Err(FetchError::Timeout);
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }

    /// Media segment `n`.
    pub async fn media_segment(&self, id: &str, n: usize) -> Result<Bytes, FetchError> {
        let s = self.hls_session(id)?;
        if n >= s.plan.len() {
            return Err(FetchError::NotFound);
        }
        if !s.dir.is_dir() {
            return Err(FetchError::SessionEnded);
        }
        let asked_at = Instant::now();
        let starts_before = s.starts.load(Ordering::Relaxed);
        let ready_ahead = read_dir_max_done(&s.dir).map_or(0, |m| m.saturating_sub(n));
        s.last_segment.store(n, Ordering::Relaxed);
        if let (Some(h), Some(seg)) = (self.dub.get(), s.plan.segments.get(n)) {
            h.video_position(id, seg.start);
        }
        let gen = s.want_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let deadline = Instant::now() + Duration::from_secs(self.cfg.wait_secs);
        let mut mark = (progress_mark(&s.dir), Instant::now());
        loop {
            s.touch();
            if let Ok(b) = tokio::fs::read(s.fin(n)).await {
                self.log_timeline(&s);
                self.note_segment(&s, n, asked_at, starts_before, ready_ahead);
                return Ok(Bytes::from(b));
            }
            let newest = s.want_gen.load(Ordering::SeqCst) == gen;
            if newest {
                self.ensure_run(&s, n).await?;
            } else if !self.covers(&s, n).await {
                // Superseded and not being produced: the client has moved on (a seek). Answer
                // now rather than hold a connection for a segment nobody is making.
                return Err(FetchError::NotFound);
            }
            self.on_slow_start(&s, n).await;
            let now_mark = progress_mark(&s.dir);
            if now_mark != mark.0 {
                mark = (now_mark, Instant::now());
            } else if mark.1.elapsed() >= Duration::from_secs(self.cfg.stall_secs) {
                self.on_stall(&s, n).await?;
                mark.1 = Instant::now();
            }
            if self.raw_complete(&s, n).await {
                if let Ok(bytes) = tokio::fs::read(s.raw(n)).await {
                    if let Some(out) = self.finalize(&s, n, bytes).await {
                        self.log_timeline(&s);
                        self.note_segment(&s, n, asked_at, starts_before, ready_ahead);
                        return Ok(out);
                    }
                }
            }
            if Instant::now() > deadline {
                return Err(FetchError::Timeout);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Records how long a segment took to be there when the player asked for it.
    fn note_segment(
        &self,
        s: &Session,
        n: usize,
        asked_at: Instant,
        starts_before: u64,
        ahead: usize,
    ) {
        let Some(seg) = s.plan.segments.get(n) else {
            return;
        };
        s.health.lock().unwrap().note_segment(quality::Sample {
            wait: asked_at.elapsed(),
            dur: Duration::from_secs_f64(seg.dur.max(0.1)),
            ahead,
            cold: s.starts.load(Ordering::Relaxed) != starts_before || n == s.start_segment,
        });
    }

    /// What the player says about its stalls (running totals), and what to do about them, given
    /// everything measured on the way from the storage to the player.
    pub fn quality_advice(
        &self,
        id: &str,
        stalls: u32,
        buffering_ms: u64,
        bandwidth_kbps: Option<u64>,
        buffer_ahead_ms: Option<u64>,
    ) -> Option<quality::Advice> {
        let s = self.session(id)?;
        let can_transcode = self.transcodes_in_use()
            < self.cfg.max_transcodes + self.hub.as_ref().map_or(0, |h| h.total_slots());
        let mut h = s.health.lock().unwrap();
        h.note_client(stalls, buffering_ms, bandwidth_kbps, buffer_ahead_ms);
        let ctx = quality::Context {
            method: s.decision.method,
            auto: s.quality.auto,
            level: s.quality.level,
            file_kbps: s.quality.file_kbps,
            file_height: s.quality.file_height,
            can_transcode,
            lowered_by_server: s.quality.reason.is_some(),
            source: self.source_stats(&s.current().source),
        };
        let advice = quality::assess(&h, &ctx);
        // said once per change, not on every report
        let level = advice
            .level
            .filter(|_| advice.action != quality::Action::None);
        if level != h.advised {
            h.advised = level;
            if advice.action != quality::Action::None {
                tracing::info!(
                    session = %s.id,
                    action = ?advice.action,
                    cause = ?advice.cause,
                    first_segment_ms = h.first_segment.map(|d| d.as_millis() as u64),
                    stalls, buffering_ms,
                    "playback quality advice"
                );
            }
        } else if advice.action == quality::Action::None
            && advice.cause == Some(quality::Cause::Storage)
        {
            // nothing to change: the log says why a viewer is stalling
            tracing::debug!(session = %s.id, stalls, buffering_ms, "stalling on slow storage");
        }
        Some(advice)
    }

    /// The first segment of a session is out: log what the start cost.
    fn log_timeline(&self, s: &Session) {
        s.first_out.store(true, Ordering::Relaxed);
        let Some(t) = self.timelines.lock().unwrap().remove(&s.id) else {
            return;
        };
        let first_ms = t.began.elapsed().as_millis() as u64;
        {
            let mut f = self.first_segments.lock().unwrap();
            let v = f.entry(t.source.clone()).or_default();
            if v.len() >= 20 {
                v.pop_front();
            }
            v.push_back(first_ms);
        }
        let reqs = self
            .backend
            .upstream_requests(&t.source)
            .saturating_sub(t.requests_at_start);
        match t.probe {
            Some((ms, n)) => {
                tracing::info!(session = %s.id, "start timeline: probe {ms} ms ({n} requests), first segment {first_ms} ms ({reqs} requests)")
            }
            None => {
                tracing::info!(session = %s.id, "start timeline: probe none (already known), first segment {first_ms} ms ({reqs} requests)")
            }
        }
    }

    /// Turns a finished raw segment into an HLS media segment and stores it.
    async fn finalize(&self, s: &Session, n: usize, raw: Vec<u8>) -> Option<Bytes> {
        self.ensure_init(s, &raw)
            .await
            .or_else(|| s.init.get().map(|_| ()))?;
        let tracks = s.tracks.get()?;
        let start = fmp4::media_start(&raw)?;
        // ffmpeg starts every segment file's timestamps at zero: put this one at its place. Its
        // edit lists say where each track starts in the run; the run's zero is pinned by its
        // first file. Without them (a worker on an older version), assume the plan was hit.
        let mut anchored = None;
        if let Some(e) = fmp4::edits(&raw[..start]) {
            if let Some(zero) = self.run_zero(s, n, &e, tracks).await {
                anchored = fmp4::anchored_base(&e, tracks, zero);
            }
        }
        let base = anchored
            .unwrap_or_else(|| fmp4::segment_base(&raw[start..], tracks, s.plan.boundary(n)));
        let mut media = raw[start..].to_vec();
        // The first segment of a run that started at an open GOP's keyframe: its leading frames
        // can't be decoded and have no real times; leave them out
        if s.anchors.lock().unwrap().contains_key(&n) {
            if let Some(v) = tracks.iter().find(|t| t.video) {
                if let Some(trimmed) = fmp4::drop_leading(&media, v.id) {
                    media = trimmed;
                    s.trimmed.lock().unwrap().insert(n);
                }
            }
        }
        fmp4::apply_base(&mut media, &base);
        let _ = write_atomic(&s.fin(n), &media).await;
        let _ = tokio::fs::remove_file(s.raw(n)).await;
        Some(Bytes::from(media))
    }

    /// The zero of the run that wrote segment `n` (seconds on the file's timeline): its first
    /// file's video keyframe is the plan boundary it started at.
    async fn run_zero(
        &self,
        s: &Session,
        n: usize,
        edits: &fmp4::Edits,
        tracks: &[TrackInfo],
    ) -> Option<f64> {
        let (first, known) = s
            .anchors
            .lock()
            .unwrap()
            .range(..=n)
            .next_back()
            .map(|(k, v)| (*k, *v))?;
        if let Some(z) = known {
            return Some(z);
        }
        let z = if first == n {
            fmp4::run_zero(edits, tracks, s.plan.boundary(n))?
        } else {
            let raw = tokio::fs::read(s.raw(first)).await.ok()?;
            let len = fmp4::init_len(&raw)?;
            fmp4::run_zero(&fmp4::edits(&raw[..len])?, tracks, s.plan.boundary(first))?
        };
        if let Some(slot) = s.anchors.lock().unwrap().get_mut(&first) {
            *slot = Some(z);
        }
        Some(z)
    }

    // ---- subtitles ----

    fn cache_dir(&self, source: &str, path: &str) -> PathBuf {
        let h = hex::encode(&Sha256::digest(format!("{source}\0{path}").as_bytes())[..12]);
        self.cfg.transcode_dir.join("subs").join(h)
    }

    /// A subtitle track as WebVTT.
    pub async fn subtitle_vtt(&self, id: &str, index: i32) -> Result<String, FetchError> {
        let s = self.session(id).ok_or(FetchError::SessionEnded)?;
        let Some(entry) = s.subs.iter().find(|e| e.index == index) else {
            return Err(FetchError::NotFound);
        };
        match &entry.origin {
            SubOrigin::Sidecar(path) => {
                let bytes = self
                    .backend
                    .fetch(&s.source, path, 8 << 20)
                    .await
                    .map_err(|e| FetchError::Failed(e.to_string()))?;
                Ok(vtt::to_vtt(&decode_text(&bytes)))
            }
            SubOrigin::Embedded(stream) => self.embedded_vtt(&s, *stream).await,
            SubOrigin::Downloaded(p) => tokio::fs::read_to_string(p)
                .await
                .map_err(|e| FetchError::Failed(e.to_string())),
        }
    }

    /// One subtitle entry of a file (see [`Self::subtitle_entries`]) as WebVTT, without a session
    /// (offline downloads keep these next to the MP4).
    pub async fn entry_vtt(
        &self,
        source: &str,
        path: &str,
        entry: &SubtitleEntry,
    ) -> Result<String, FetchError> {
        match &entry.origin {
            SubOrigin::Sidecar(p) => {
                let bytes = self
                    .backend
                    .fetch(source, p, 8 << 20)
                    .await
                    .map_err(|e| FetchError::Failed(e.to_string()))?;
                Ok(vtt::to_vtt(&decode_text(&bytes)))
            }
            SubOrigin::Downloaded(p) => tokio::fs::read_to_string(p)
                .await
                .map_err(|e| FetchError::Failed(e.to_string())),
            SubOrigin::Embedded(stream) => {
                let url = self.backend.loopback_url(source, path);
                let dir = self
                    .cfg
                    .transcode_dir
                    .join("subs")
                    .join(format!("dl-{}", hex::encode(rand_bytes())));
                tokio::fs::create_dir_all(&dir)
                    .await
                    .map_err(|e| FetchError::Failed(e.to_string()))?;
                let out = async {
                    for fmt in ["webvtt", "srt", "ass"] {
                        let tmp = dir.join(format!("{stream}.{fmt}"));
                        if self
                            .run_extract(&url, &[(*stream, tmp.clone())], fmt)
                            .await
                            .is_ok()
                        {
                            if let Ok(bytes) = tokio::fs::read(&tmp).await {
                                let text = vtt::to_vtt(&decode_text(&bytes));
                                if text.contains("-->") {
                                    return Ok(text);
                                }
                            }
                        }
                    }
                    Err(FetchError::Failed(
                        "could not extract this subtitle track".into(),
                    ))
                }
                .await;
                let _ = tokio::fs::remove_dir_all(&dir).await;
                out
            }
        }
    }

    fn downloaded_dir(&self, source: &str, path: &str) -> PathBuf {
        let h = hex::encode(&Sha256::digest(format!("{source}\0{path}").as_bytes())[..12]);
        self.cfg.transcode_dir.join("downloaded-subs").join(h)
    }

    /// Stores a subtitle downloaded for a file (SRT, ASS or VTT text) as WebVTT. `language` is a
    /// language code, `label` a short description (provider and release). Returns the file.
    pub async fn save_downloaded(
        &self,
        source: &str,
        path: &str,
        language: &str,
        label: &str,
        text: &str,
    ) -> std::io::Result<PathBuf> {
        let dir = self.downloaded_dir(source, path);
        tokio::fs::create_dir_all(&dir).await?;
        let clean = |s: &str, n: usize| {
            s.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(n)
                .collect::<String>()
        };
        let file = dir.join(format!("{}.{}.vtt", clean(language, 8), clean(label, 80)));
        let tmp = file.with_extension("tmp");
        tokio::fs::write(&tmp, vtt::to_vtt(text)).await?;
        tokio::fs::rename(&tmp, &file).await?;
        Ok(file)
    }

    /// Downloaded subtitles of a file: `(file, language, label)`, in name order.
    pub async fn downloaded(&self, source: &str, path: &str) -> Vec<(PathBuf, String, String)> {
        let Ok(mut rd) = tokio::fs::read_dir(self.downloaded_dir(source, path)).await else {
            return vec![];
        };
        let mut out = Vec::new();
        while let Ok(Some(e)) = rd.next_entry().await {
            let p = e.path();
            let Some(name) = p
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".vtt"))
                .map(str::to_owned)
            else {
                continue;
            };
            let (lang, label) = name.split_once('.').unwrap_or((name.as_str(), ""));
            out.push((
                p.clone(),
                lang.to_string(),
                label.replace('_', " ").trim().to_string(),
            ));
        }
        out.sort();
        out
    }

    /// Removes a downloaded subtitle by its position in [`Self::downloaded`].
    pub async fn remove_downloaded(&self, source: &str, path: &str, n: usize) -> bool {
        match self.downloaded(source, path).await.get(n) {
            Some((p, _, _)) => tokio::fs::remove_file(p).await.is_ok(),
            None => false,
        }
    }

    async fn embedded_vtt(&self, s: &Session, stream: i32) -> Result<String, FetchError> {
        let dir = self.cache_dir(&s.source, &s.path);
        let file = dir.join(format!("{stream}.vtt"));
        if let Ok(t) = tokio::fs::read_to_string(&file).await {
            return Ok(t);
        }
        // one extraction at a time per file; waiters find the cache filled
        let lock = self
            .extract_locks
            .lock()
            .unwrap()
            .entry(dir.to_string_lossy().into_owned())
            .or_default()
            .clone();
        let _guard = lock.lock().await;
        if let Ok(t) = tokio::fs::read_to_string(&file).await {
            return Ok(t);
        }
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| FetchError::Failed(e.to_string()))?;
        // all the file's embedded text tracks in one pass: the whole file is read once
        let all: Vec<i32> = s
            .subs
            .iter()
            .filter_map(|e| {
                if let SubOrigin::Embedded(i) = e.origin {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();
        let outputs: Vec<(i32, PathBuf)> = all
            .iter()
            .map(|i| (*i, dir.join(format!("{i}.part.vtt"))))
            .collect();
        let input_url = s.current().input_url;
        let _ = self.run_extract(&input_url, &outputs, "webvtt").await;
        for (i, part) in &outputs {
            if tokio::fs::metadata(part)
                .await
                .map(|m| m.len() > 0)
                .unwrap_or(false)
            {
                let _ = tokio::fs::rename(part, dir.join(format!("{i}.vtt"))).await;
            } else {
                let _ = tokio::fs::remove_file(part).await;
            }
        }
        if let Ok(t) = tokio::fs::read_to_string(&file).await {
            return Ok(t);
        }
        // ffmpeg's WebVTT writer refused the track (or the combined run failed): get SRT, then
        // ASS, and convert the text ourselves
        for fmt in ["srt", "ass"] {
            let tmp = dir.join(format!("{stream}.part.{fmt}"));
            if self
                .run_extract(&input_url, &[(stream, tmp.clone())], fmt)
                .await
                .is_ok()
            {
                if let Ok(bytes) = tokio::fs::read(&tmp).await {
                    let _ = tokio::fs::remove_file(&tmp).await;
                    let text = vtt::to_vtt(&decode_text(&bytes));
                    if text.contains("-->") {
                        let _ = write_atomic(&file, text.as_bytes()).await;
                        return Ok(text);
                    }
                }
            }
        }
        Err(FetchError::Failed(
            "could not extract this subtitle track".into(),
        ))
    }

    async fn run_extract(
        &self,
        url: &str,
        outputs: &[(i32, PathBuf)],
        format: &str,
    ) -> anyhow::Result<()> {
        let args = subtitle_args(url, outputs, format);
        let child = Command::new(&self.cfg.ffmpeg.path)
            .args(args)
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output();
        // a whole file may have to be read: allow a long time
        let out = tokio::time::timeout(Duration::from_secs(900), child)
            .await
            .map_err(|_| anyhow::anyhow!("subtitle extraction timed out"))??;
        anyhow::ensure!(
            out.status.success(),
            "ffmpeg: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok(())
    }
}

/// Sends `sig` to the local ffmpeg. False when there is none (or it's gone).
fn signal(run: &RunState, sig: libc::c_int) -> bool {
    let Some(pid) = run.child.as_ref().and_then(|c| c.id()) else {
        return false;
    };
    // SAFETY: kill(2) on our own child's pid; it can't touch memory.
    unsafe { libc::kill(pid as libc::pid_t, sig) == 0 }
}

/// Lets a paused ffmpeg carry on.
fn resume(run: &mut RunState) {
    if run.paused {
        signal(run, libc::SIGCONT);
        run.paused = false;
    }
}

async fn kill(run: &mut RunState) {
    run.paused = false;
    if let Some(mut c) = run.child.take() {
        let _ = c.start_kill();
        let _ = c.wait().await;
    }
}

fn rand_bytes() -> [u8; 6] {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0) as u64;
    let c = {
        static C: AtomicUsize = AtomicUsize::new(0);
        C.fetch_add(1, Ordering::Relaxed) as u64
    };
    let v = n.wrapping_mul(6364136223846793005).wrapping_add(c);
    let b = v.to_be_bytes();
    [b[0], b[1], b[2], b[3], b[4], b[5]]
}

/// Whether a raw segment file has media in it: ffmpeg leaves an empty one behind when the input
/// ended before it (a file cut short on its source).
fn holds_media(path: &std::path::Path) -> bool {
    std::fs::read(path).is_ok_and(|b| b.windows(4).any(|w| w == b"moof"))
}

#[cfg(test)]
mod ahead_tests {
    use super::{idle_limit, segments_ahead};

    #[test]
    fn a_paused_player_keeps_its_ffmpeg_ten_times_as_long() {
        assert_eq!(idle_limit(60, false, false), 60);
        assert_eq!(idle_limit(60, true, false), 600);
        assert_eq!(idle_limit(60, false, true), 600);
    }

    #[test]
    fn a_run_starting_mid_file_is_not_ahead_of_itself() {
        // started at segment 327, nothing fetched yet: not ahead (it used to count 327 and pause)
        assert_eq!(segments_ahead(Some(327), 0, 327), 0);
        assert_eq!(segments_ahead(Some(330), 327, 327), 3);
        // the player is behind the run's output
        assert_eq!(segments_ahead(Some(360), 340, 327), 20);
        assert_eq!(segments_ahead(None, 5, 0), 0);
    }
}

#[cfg(test)]
mod start_stage_tests {
    use super::StartStage;

    #[test]
    fn a_converted_start_moves_through_three_steps() {
        // hls, ready, ffmpeg running, storage answered, data on disk
        let s = StartStage::of(true, false, false, false, false);
        assert_eq!((s.stage, s.steps, s.label), (1, 3, "Contacting storage"));
        // ffmpeg is up but storage has not answered yet: still the first step
        let s = StartStage::of(true, false, true, false, false);
        assert_eq!(s.stage, 1);
        let s = StartStage::of(true, false, true, true, false);
        assert_eq!((s.stage, s.label), (2, "Fetching the first part"));
        let s = StartStage::of(true, false, true, true, true);
        assert_eq!(
            (s.stage, s.label, s.ready),
            (3, "Preparing the stream", false)
        );
        let s = StartStage::of(true, true, true, true, false);
        assert_eq!((s.stage, s.ready), (3, true));
    }

    #[test]
    fn a_direct_play_has_two_steps() {
        let s = StartStage::of(false, false, false, false, false);
        assert_eq!(
            (s.stage, s.steps, s.label),
            (2, 2, "Fetching the first part")
        );
    }

    #[test]
    fn serialises_in_camel_case() {
        let v = serde_json::to_value(StartStage::of(true, false, false, false, false)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"stage":1,"steps":3,"label":"Contacting storage","ready":false})
        );
    }
}
