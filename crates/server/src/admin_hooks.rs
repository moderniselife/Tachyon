//! The server's side of the admin API: source probing, background re-syncs with progress,
//! the task list, and read-only config. See `tachyon_api::admin`.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde_json::{json, Value};
use tachyon_api::admin::{
    record_probe, AdminHooks, BacklogInfo, ConfigEntry, Last24h, PaceInfo, ProbeResult, SourceInfo,
    SyncJob, TaskInfo,
};
use tachyon_catalog::Catalog;
use tachyon_ingest::{IngestStats, Ingester, LibraryRules};
use tachyon_source::{Source, SourceConfig, SourceKind};
use tokio::sync::Notify;

use crate::indexer::Indexer;

// ---- task registry ------------------------------------------------------------------------

struct TaskRec {
    name: &'static str,
    description: &'static str,
    schedule: &'static str,
    interval: Option<Duration>,
    last_run: Option<DateTime<Utc>>,
    last_duration_ms: Option<u64>,
    last_result: Option<String>,
    next_run: Option<DateTime<Utc>>,
    running: bool,
    started: Option<Instant>,
    runnable: bool,
    pace: Option<PaceInfo>,
}

/// What the background loops report, for "Scheduled tasks".
#[derive(Default)]
pub struct Tasks {
    inner: Mutex<BTreeMap<&'static str, TaskRec>>,
    backlog: Mutex<BacklogCache>,
    /// When each background job last finished a run or was stopped to give way, for the last 24 hours.
    recent: Mutex<BTreeMap<String, Recent>>,
}

/// How long the counts of finished and stopped jobs reach back.
const RECENT_FOR: Duration = Duration::from_secs(24 * 3600);

#[derive(Default)]
struct Recent {
    made: std::collections::VecDeque<Instant>,
    stopped: std::collections::VecDeque<Instant>,
}

impl Recent {
    fn forget_old(&mut self) {
        for q in [&mut self.made, &mut self.stopped] {
            while q.front().is_some_and(|t| t.elapsed() > RECENT_FOR) {
                q.pop_front();
            }
        }
    }
}

/// The analysis backlog, counted now and then (never per job) and only while the admin panel
/// is being looked at.
#[derive(Default)]
struct BacklogCache {
    counted: Option<(DateTime<Utc>, tachyon_api::AnalysisBacklog)>,
    /// When a count was last tried, even if it failed.
    tried: Option<Instant>,
    /// When the tasks were last listed.
    wanted: Option<Instant>,
}

/// How often the backlog is counted at most, and how long after the panel was last open.
const BACKLOG_EVERY: Duration = Duration::from_secs(900);
const BACKLOG_WANTED_FOR: Duration = Duration::from_secs(600);

impl Tasks {
    pub fn register(
        &self,
        id: &'static str,
        name: &'static str,
        description: &'static str,
        schedule: &'static str,
        interval: Option<Duration>,
        runnable: bool,
    ) {
        self.inner.lock().unwrap().insert(
            id,
            TaskRec {
                name,
                description,
                schedule,
                interval,
                last_run: None,
                last_duration_ms: None,
                last_result: None,
                next_run: None,
                running: false,
                started: None,
                runnable,
                pace: None,
            },
        );
    }

    /// A pass of a loop that lives elsewhere finished: add the task if it isn't listed yet.
    pub fn report(
        &self,
        id: &'static str,
        name: &'static str,
        description: &'static str,
        every: Duration,
        result: String,
    ) {
        if !self.inner.lock().unwrap().contains_key(id) {
            self.register(id, name, description, "interval", Some(every), false);
        }
        self.start(id);
        self.finish(id, result);
    }

    pub fn start(&self, id: &str) {
        if let Some(t) = self.inner.lock().unwrap().get_mut(id) {
            t.running = true;
            t.started = Some(Instant::now());
            t.next_run = None;
        }
    }

    /// The run ended with `result`; the next one is due after the task's interval.
    pub fn finish(&self, id: &str, result: String) {
        if let Some(t) = self.inner.lock().unwrap().get_mut(id) {
            t.running = false;
            t.last_run = Some(Utc::now());
            t.last_duration_ms = t.started.take().map(|s| s.elapsed().as_millis() as u64);
            t.last_result = Some(result);
            t.next_run = t
                .interval
                .and_then(|i| chrono::Duration::from_std(i).ok())
                .map(|i| Utc::now() + i);
        }
    }

    /// Whether the backlog should be counted now: the panel was looked at lately and the last
    /// count (or try) is older than fifteen minutes.
    pub fn backlog_due(&self) -> bool {
        let b = self.backlog.lock().unwrap();
        b.wanted.is_some_and(|w| w.elapsed() < BACKLOG_WANTED_FOR)
            && b.tried.is_none_or(|t| t.elapsed() >= BACKLOG_EVERY)
    }

    /// The age of the last count, if any.
    pub fn backlog_age(&self) -> Option<Duration> {
        self.backlog
            .lock()
            .unwrap()
            .counted
            .map(|(at, _)| (Utc::now() - at).to_std().unwrap_or_default())
    }

    /// A count was tried (done: its result, else `None`).
    pub fn set_backlog(&self, counted: Option<tachyon_api::AnalysisBacklog>) {
        let mut b = self.backlog.lock().unwrap();
        b.tried = Some(Instant::now());
        if let Some(c) = counted {
            b.counted = Some((Utc::now(), c));
        }
    }

    /// A background job finished one item (a set of previews, a season's markers).
    pub fn note_made(&self, id: &str) {
        self.recent
            .lock()
            .unwrap()
            .entry(id.to_owned())
            .or_default()
            .made
            .push_back(Instant::now());
    }

    /// A background job was cut off to give way to a viewer or a source that pushed back.
    pub fn note_stopped(&self, id: &str) {
        self.recent
            .lock()
            .unwrap()
            .entry(id.to_owned())
            .or_default()
            .stopped
            .push_back(Instant::now());
    }

    /// Items `id` finished before this server started, as how long ago each was (so the count of
    /// the last 24 hours survives a restart).
    pub fn seed_made(&self, id: &str, ages: &[Duration]) {
        let mut r = self.recent.lock().unwrap();
        let q = &mut r.entry(id.to_owned()).or_default().made;
        let mut seeded: Vec<Instant> = ages
            .iter()
            .filter(|a| **a < RECENT_FOR)
            .filter_map(|a| Instant::now().checked_sub(*a))
            .collect();
        seeded.sort();
        for t in q.drain(..) {
            seeded.push(t);
        }
        q.extend(seeded);
    }

    /// Finished and stopped in the last 24 hours.
    fn last_day(&self, id: &str) -> Last24h {
        let mut r = self.recent.lock().unwrap();
        let rec = r.entry(id.to_owned()).or_default();
        rec.forget_old();
        Last24h {
            made: rec.made.len() as u64,
            stopped: rec.stopped.len() as u64,
        }
    }

    /// How a background analysis job is pacing itself (shown with the task).
    pub fn set_pace(&self, id: &str, pace: PaceInfo) {
        if let Some(t) = self.inner.lock().unwrap().get_mut(id) {
            t.pace = Some(pace);
        }
    }

    /// The next run is due at `at` (before the first run, or after a wait).
    pub fn schedule_at(&self, id: &str, at: DateTime<Utc>) {
        if let Some(t) = self.inner.lock().unwrap().get_mut(id) {
            t.next_run = Some(at);
        }
    }

    pub(crate) fn list(&self) -> Vec<TaskInfo> {
        let counted = {
            let mut b = self.backlog.lock().unwrap();
            b.wanted = Some(Instant::now());
            b.counted
        };
        self.inner
            .lock()
            .unwrap()
            .iter()
            .map(|(id, t)| TaskInfo {
                id: (*id).to_owned(),
                name: t.name.into(),
                description: t.description.into(),
                schedule: t.schedule.into(),
                interval_secs: t.interval.map(|i| i.as_secs()),
                last_run: t.last_run,
                last_duration_ms: t.last_duration_ms,
                last_result: t.last_result.clone(),
                next_run: t.next_run,
                state: if t.running {
                    "running"
                } else if t.schedule == "interval" && t.interval.is_none() {
                    "disabled"
                } else {
                    "idle"
                }
                .into(),
                runnable: t.runnable,
                pace: t.pace.clone().map(|mut p| {
                    p.backlog = counted.and_then(|(at, b)| backlog_of(id, &p, b, at));
                    p
                }),
                last_24h: t.pace.is_some().then(|| self.last_day(id)),
            })
            .collect()
    }
}

/// What waits for the job `id`, and how long it takes at its current pace.
fn backlog_of(
    id: &str,
    pace: &PaceInfo,
    b: tachyon_api::AnalysisBacklog,
    at: DateTime<Utc>,
) -> Option<BacklogInfo> {
    let (waiting, episodes, films) = match id {
        "trickplay" => (b.trickplay, None, None),
        "loudness" => (b.loudness, None, None),
        "markers" => (
            b.markers_episodes + b.markers_films,
            Some(b.markers_episodes),
            Some(b.markers_films),
        ),
        _ => return None,
    };
    let waiting = waiting.max(0) as u64;
    Some(BacklogInfo {
        waiting,
        episodes: episodes.map(|n| n.max(0) as u64),
        films: films.map(|n| n.max(0) as u64),
        eta_secs: if pace.state == "off" {
            None
        } else {
            crate::pacing::eta_secs(waiting, pace.per_hour)
        },
        counted_at: Some(at),
    })
}

/// The daily database backup, with its result among the scheduled tasks.
pub fn spawn_backups(catalog: Catalog, data: PathBuf, tasks: Arc<Tasks>) {
    tasks.register("backup", "Database backup", "Copies users, watch history, requests, matches and settings into one file a day. See Settings, Backups.", "interval", Some(Duration::from_secs(24 * 3600)), false);
    tachyon_api::backup::spawn(catalog, data, move |r| {
        tasks.start("backup");
        tasks.finish("backup", r);
    });
}

// ---- the hooks ----------------------------------------------------------------------------

pub struct ServerAdmin {
    pub catalog: Catalog,
    pub ingester: Arc<Ingester>,
    pub indexer: Arc<Indexer>,
    sources: Vec<SourceConfig>,
    live: std::collections::HashMap<String, Arc<Source>>,
    cache_dir: PathBuf,
    listen: String,
    config: Vec<ConfigEntry>,
    config_path: PathBuf,
    boot_settings: std::collections::BTreeMap<String, Value>,
    pub tasks: Arc<Tasks>,
    /// Wakes the reconcile loop early ("run now").
    pub reconcile_now: Arc<Notify>,
    jobs: Arc<Mutex<Vec<SyncJob>>>,
    next_job: AtomicU64,
    probe_now: Arc<Notify>,
    me: std::sync::OnceLock<std::sync::Weak<ServerAdmin>>,
    canary: std::sync::OnceLock<Arc<crate::canary::Canary>>,
    data_move: std::sync::OnceLock<Arc<tachyon_api::datamove::DataMove>>,
}

pub struct Init {
    pub catalog: Catalog,
    pub ingester: Arc<Ingester>,
    pub indexer: Arc<Indexer>,
    pub sources: Vec<SourceConfig>,
    pub live: std::collections::HashMap<String, Arc<Source>>,
    pub cache_dir: PathBuf,
    pub listen: String,
    pub config: Vec<ConfigEntry>,
    pub reconcile_hours: f64,
    /// The config file the server was started with, which saved settings are written back to.
    pub config_path: PathBuf,
    /// The settings saved in the database when the server started.
    pub boot_settings: std::collections::BTreeMap<String, Value>,
}

impl ServerAdmin {
    pub fn new(i: Init) -> Arc<Self> {
        let tasks = Arc::new(Tasks::default());
        tasks.register("indexer", "Index builder", "Builds open indexes in the order people are likely to press Play: next up, new arrivals, then everything else.", "continuous", None, false);
        let every =
            (i.reconcile_hours > 0.0).then(|| Duration::from_secs_f64(i.reconcile_hours * 3600.0));
        tasks.register(
            "reconcile",
            "Re-sync sources",
            "Walks every source and catches files no event told us about.",
            "interval",
            every,
            true,
        );
        tasks.register(
            "source-health",
            "Source health check",
            "Probes every source's root and records latency.",
            "interval",
            Some(Duration::from_secs(60)),
            true,
        );
        Arc::new(Self {
            catalog: i.catalog,
            ingester: i.ingester,
            indexer: i.indexer,
            sources: i.sources,
            live: i.live,
            cache_dir: i.cache_dir,
            listen: i.listen,
            config: i.config,
            config_path: i.config_path,
            boot_settings: i.boot_settings,
            tasks,
            reconcile_now: Arc::new(Notify::new()),
            jobs: Arc::new(Mutex::new(Vec::new())),
            next_job: AtomicU64::new(1),
            probe_now: Arc::new(Notify::new()),
            me: std::sync::OnceLock::new(),
            canary: std::sync::OnceLock::new(),
            data_move: std::sync::OnceLock::new(),
        })
    }

    /// Moving the data folder (Settings > Storage).
    pub fn set_data_move(&self, m: Arc<tachyon_api::datamove::DataMove>) {
        let _ = self.data_move.set(m);
    }

    /// Probe every source each minute (or when asked to) and store health and latency.
    pub fn spawn_health_loop(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                me.tasks.start("source-health");
                let (mut up, mut total) = (0, 0);
                for s in &me.sources {
                    let p = probe(s).await;
                    total += 1;
                    up += usize::from(p.ok);
                    if let Err(e) = record_probe(me.catalog.pool(), &s.name, &p).await {
                        tracing::warn!(source = %s.name, "recording health failed: {}", e.message);
                    }
                }
                me.tasks.finish(
                    "source-health",
                    format!("{up} of {total} sources reachable"),
                );
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(60)) => {}
                    _ = me.probe_now.notified() => {}
                }
            }
        });
    }

    /// A courses library was added or its rules changed: what is already in the catalog from its
    /// folders becomes courses at once, and the sources are walked once so the downloads next to
    /// the videos (PDFs, zips, subtitles: not in the catalog until something reads them) follow.
    async fn convert_courses(&self) {
        match self.ingester.convert_course_libraries().await {
            Ok(c) if c.files > 0 => {
                tracing::info!(
                    files = c.files,
                    courses = c.courses,
                    "files turned into courses"
                );
                let sources: Vec<String> = c
                    .sources
                    .into_iter()
                    .filter(|s| self.cfg(s).is_some())
                    .collect();
                if !sources.is_empty() {
                    if let Err(e) = tachyon_api::admin::AdminHooks::start_sync(self, Some(sources))
                    {
                        tracing::warn!("scan for course downloads not started: {e}");
                    }
                }
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("turning files into courses failed: {e}"),
        }
    }

    fn cfg(&self, name: &str) -> Option<&SourceConfig> {
        self.sources.iter().find(|s| s.name == name)
    }

    fn set_job(jobs: &Mutex<Vec<SyncJob>>, id: u64, f: impl FnOnce(&mut SyncJob)) {
        if let Some(j) = jobs.lock().unwrap().iter_mut().find(|j| j.id == id) {
            f(j);
        }
    }

    /// Walks one source like `Ingester::sync_source`, counting files as it goes.
    async fn run_job(&self, id: u64, cfg: &SourceConfig) -> anyhow::Result<IngestStats> {
        const BATCH: usize = 2000;
        let source = self
            .catalog
            .source_by_name(&cfg.name)
            .await?
            .ok_or_else(|| anyhow::anyhow!("{} is not in the catalog", cfg.name))?;
        self.ingester.refresh_libraries().await?;
        let mut stats = IngestStats::default();
        let mut seen: HashSet<String> = HashSet::new();
        let mut errors = 0u64;
        // Paced like the scheduled re-sync, so a manual one never starves playback either.
        let pace = crate::events::stream_pace(self.live.get(&cfg.name).cloned());
        let mut chunks = Box::pin(tachyon_ingest::walk_source_all_paced(cfg, pace)?.chunks(BATCH));
        while let Some(chunk) = chunks.next().await {
            let mut evs = Vec::with_capacity(chunk.len());
            for item in chunk {
                match item {
                    Ok(e) => {
                        seen.insert(e.path.clone());
                        evs.push(e);
                    }
                    Err(e) => {
                        tracing::warn!(source = %cfg.name, error = %e, "walk error");
                        errors += 1;
                    }
                }
            }
            stats += self.ingester.ingest_events(evs).await?;
            let scanned = seen.len() as u64;
            Self::set_job(&self.jobs, id, |j| {
                j.scanned = scanned;
                j.stats = Some(stats_json(&stats));
            });
        }
        if errors > 0 {
            anyhow::bail!("the walk had {errors} errors, so missing files were not marked (the files it did find were added)");
        }
        let gone: Vec<String> = self
            .catalog
            .available_paths(source.id)
            .await?
            .into_iter()
            .filter(|p| !seen.contains(p))
            .collect();
        for part in gone.chunks(BATCH) {
            stats.removed += self
                .catalog
                .mark_files_missing_batch(source.id, part)
                .await?;
        }
        Ok(stats)
    }
}

fn stats_json(s: &IngestStats) -> Value {
    json!({
        "events": s.events, "added": s.added, "changed": s.changed, "relinked": s.relinked, "unchanged": s.unchanged,
        "removed": s.removed, "skipped": s.skipped, "unmatched": s.unmatched, "failed": s.failed,
    })
}

/// Whether something will start the server again when it exits: a systemd service
/// (`INVOCATION_ID`) or a container (Docker's restart policy, which Compose sets).
pub(crate) fn supervised() -> bool {
    std::env::var_os("INVOCATION_ID").is_some() || std::path::Path::new("/.dockerenv").exists()
}

/// A message with URLs' credentials and query strings removed.
fn scrub(msg: &str) -> String {
    msg.split_whitespace()
        .map(|w| {
            if w.contains("://") {
                tachyon_api::admin::redact_url(w.trim_matches(['(', ')', '"', '\'', ',']))
            } else {
                w.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub async fn probe(cfg: &SourceConfig) -> ProbeResult {
    let t = Instant::now();
    let checked_at = Utc::now();
    let done =
        |ok: bool, health: &str, status: Option<u16>, error: Option<String>, method: &str| {
            ProbeResult {
                ok,
                health: health.into(),
                status,
                latency_ms: t.elapsed().as_millis() as u64,
                error: error.map(|e| scrub(&e)),
                method: method.into(),
                checked_at,
            }
        };
    // A local folder answering slowly means a struggling disk or mount; a remote WebDAV root
    // (a debrid bridge listing thousands of torrents, a cloud host) normally takes seconds.
    // Degraded is for real trouble: errors, throttling, or a root that barely answers.
    let slow_ms: u128 = if cfg.kind == SourceKind::Local {
        1500
    } else {
        6000
    };
    let grade = move |ms: u128| if ms > slow_ms { "degraded" } else { "healthy" };
    match cfg.kind {
        SourceKind::Local => {
            let Some(root) = cfg.root.clone() else {
                return done(
                    false,
                    "down",
                    None,
                    Some("no root folder configured".into()),
                    "stat",
                );
            };
            let r = tokio::time::timeout(Duration::from_secs(8), tokio::fs::read_dir(root)).await;
            match r {
                Ok(Ok(_)) => done(true, grade(t.elapsed().as_millis()), None, None, "stat"),
                Ok(Err(e)) => done(false, "down", None, Some(e.to_string()), "stat"),
                Err(_) => done(
                    false,
                    "down",
                    None,
                    Some("timed out after 8 s (a hung mount?)".into()),
                    "stat",
                ),
            }
        }
        SourceKind::Http => {
            let client = match reqwest::Client::builder()
                .timeout(Duration::from_secs(8))
                .redirect(reqwest::redirect::Policy::limited(3))
                .build()
            {
                Ok(c) => c,
                Err(e) => return done(false, "down", None, Some(e.to_string()), "PROPFIND"),
            };
            let url = cfg.base_url.trim_end_matches('/').to_owned() + "/";
            let send = |method: reqwest::Method| {
                let mut r = client.request(method, &url);
                if let Some(u) = &cfg.user {
                    r = r.basic_auth(u, cfg.password.as_deref());
                }
                r
            };
            let propfind = reqwest::Method::from_bytes(b"PROPFIND").expect("valid method");
            let mut method = "PROPFIND";
            let mut res = send(propfind).header("Depth", "0").send().await;
            if matches!(&res, Ok(r) if matches!(r.status().as_u16(), 405 | 501)) {
                method = "HEAD";
                res = send(reqwest::Method::HEAD).send().await;
            }
            match res {
                Ok(r) => {
                    let s = r.status().as_u16();
                    match s {
                        200..=399 => {
                            done(true, grade(t.elapsed().as_millis()), Some(s), None, method)
                        }
                        401 | 403 => done(
                            false,
                            "degraded",
                            Some(s),
                            Some(format!("the source answered {s}: check the credentials")),
                            method,
                        ),
                        404 => done(
                            false,
                            "degraded",
                            Some(s),
                            Some("the root answered 404 Not Found".into()),
                            method,
                        ),
                        _ => done(
                            false,
                            "down",
                            Some(s),
                            Some(format!("the source answered {s}")),
                            method,
                        ),
                    }
                }
                Err(e) => done(
                    false,
                    "down",
                    None,
                    Some(if e.is_timeout() {
                        "timed out after 8 s".into()
                    } else {
                        e.without_url().to_string()
                    }),
                    method,
                ),
            }
        }
    }
}

#[async_trait::async_trait]
impl AdminHooks for ServerAdmin {
    async fn run_canary(&self) -> Result<(), tachyon_api::admin::CanaryError> {
        match self.canary.get() {
            Some(c) => c.run_once().await,
            None => Err(tachyon_api::admin::CanaryError::Unavailable),
        }
    }

    fn canary_running(&self) -> bool {
        self.canary.get().is_some_and(|c| c.is_running())
    }

    fn cache_dir(&self) -> Option<PathBuf> {
        Some(self.cache_dir.clone())
    }

    fn listen(&self) -> Option<String> {
        Some(self.listen.clone())
    }

    fn indexer_stats(&self) -> Option<Value> {
        let s = self.indexer.stats();
        Some(
            json!({ "queued": s.queued, "queuedByPriority": s.queued_by_priority, "running": s.running, "built": s.built, "failed": s.failed, "perMinute": s.per_minute, "waiting": s.waiting, "sourcesDown": s.sources_down }),
        )
    }

    fn source_info(&self, name: &str) -> Option<SourceInfo> {
        let c = self.cfg(name)?;
        let max = c.max_connections;
        let free = self
            .live
            .get(name)
            .map(|s| s.free_connections())
            .unwrap_or(max);
        Some(SourceInfo {
            kind: match c.kind {
                SourceKind::Http => "http",
                SourceKind::Local => "local",
            }
            .into(),
            base_url: (c.kind == SourceKind::Http)
                .then(|| tachyon_api::admin::redact_url(&c.base_url)),
            root: c.root.as_ref().map(|r| r.display().to_string()),
            has_auth: c.user.is_some() || c.password.is_some(),
            max_connections: max,
            connections_in_use: max.saturating_sub(free),
            start_chunk_seconds: self
                .live
                .get(name)
                .map(|s| s.tuning().start_chunk_seconds)
                .unwrap_or(c.start_chunk_seconds),
            learned_requests_per_minute: self
                .live
                .get(name)
                .and_then(|s| s.learned_requests_per_minute()),
            file_tuning: tachyon_api::ops::SourceTuning::of_config(c),
        })
    }

    fn apply_source_tuning(&self, name: &str, t: &tachyon_api::ops::SourceTuning) -> bool {
        let Some(src) = self.live.get(name) else {
            return false;
        };
        src.tune(tachyon_source::Tuning {
            requests_per_minute: t.requests_per_minute,
            start_chunk_seconds: t.start_chunk_seconds,
            slow_ms: t.slow_ms,
            link_cache_secs: t.link_cache_secs,
        });
        tracing::info!(source = name, requests_per_minute = ?t.requests_per_minute, "source settings changed in the admin panel");
        true
    }

    async fn probe_source(&self, name: &str) -> Option<ProbeResult> {
        Some(probe(self.cfg(name)?).await)
    }

    async fn probe_config(&self, cfg: &SourceConfig) -> Option<ProbeResult> {
        Some(probe(cfg).await)
    }

    fn data_move(&self) -> Option<Arc<tachyon_api::datamove::DataMove>> {
        self.data_move.get().cloned()
    }

    fn can_restart(&self) -> bool {
        supervised()
    }

    fn restart(&self) -> Result<(), String> {
        if !supervised() {
            return Err("Tachyon is not running under systemd or Docker, so nothing would start it again. Restart it yourself.".into());
        }
        tracing::warn!("restart requested from the admin panel; exiting so the supervisor starts the server again");
        tokio::spawn(async {
            // Let the HTTP answer go out first.
            tokio::time::sleep(Duration::from_millis(800)).await;
            std::process::exit(0);
        });
        Ok(())
    }

    fn start_sync(&self, sources: Option<Vec<String>>) -> Result<Vec<SyncJob>, String> {
        let names: Vec<String> =
            sources.unwrap_or_else(|| self.sources.iter().map(|s| s.name.clone()).collect());
        if names.is_empty() {
            return Err("no sources are configured".into());
        }
        let mut created = Vec::new();
        {
            let mut jobs = self.jobs.lock().unwrap();
            for n in &names {
                if self.cfg(n).is_none() {
                    return Err(format!("{n} is not a configured source"));
                }
                if jobs
                    .iter()
                    .any(|j| &j.source == n && (j.state == "queued" || j.state == "running"))
                {
                    continue;
                }
                let job = SyncJob {
                    id: self.next_job.fetch_add(1, Ordering::SeqCst),
                    source: n.clone(),
                    state: "queued".into(),
                    started_at: None,
                    finished_at: None,
                    scanned: 0,
                    stats: None,
                    error: None,
                };
                jobs.push(job.clone());
                created.push(job);
            }
            // keep the list short: the 30 newest
            let excess = jobs.len().saturating_sub(30);
            if excess > 0 {
                let mut drop = excess;
                jobs.retain(|j| {
                    let old = drop > 0 && (j.state == "done" || j.state == "failed");
                    if old {
                        drop -= 1;
                    }
                    !old
                });
            }
        }
        if created.is_empty() {
            return Err("those sources are already being synced".into());
        }
        let ids: Vec<(u64, String)> = created.iter().map(|j| (j.id, j.source.clone())).collect();
        let me = self.me();
        tokio::spawn(async move {
            // One walk at a time: a walk can read millions of paths.
            for (id, name) in ids {
                let Some(cfg) = me.cfg(&name).cloned() else {
                    continue;
                };
                let now = Utc::now();
                Self::set_job(&me.jobs, id, |j| {
                    j.state = "running".into();
                    j.started_at = Some(now);
                });
                let t = Instant::now();
                match me.run_job(id, &cfg).await {
                    Ok(stats) => {
                        tracing::info!(source = %name, secs = t.elapsed().as_secs(), "re-sync finished: {stats:?}");
                        Self::set_job(&me.jobs, id, |j| {
                            j.state = "done".into();
                            j.finished_at = Some(Utc::now());
                            j.stats = Some(stats_json(&stats));
                        });
                    }
                    Err(e) => {
                        tracing::warn!(source = %name, "re-sync failed: {e}");
                        let msg = scrub(&e.to_string());
                        Self::set_job(&me.jobs, id, |j| {
                            j.state = "failed".into();
                            j.finished_at = Some(Utc::now());
                            j.error = Some(msg);
                        });
                    }
                }
            }
        });
        Ok(created)
    }

    fn sync_jobs(&self) -> Vec<SyncJob> {
        let mut v = self.jobs.lock().unwrap().clone();
        v.sort_by_key(|j| std::cmp::Reverse(j.id));
        v
    }

    async fn reload_libraries(&self) {
        if let Err(e) = self.ingester.refresh_libraries().await {
            tracing::warn!("reloading library rules failed: {e}");
            return;
        }
        self.convert_courses().await;
    }

    async fn rebuild_courses(&self, folders: &[(tachyon_catalog::SourceId, String)]) {
        let mut by: BTreeMap<i64, Vec<String>> = BTreeMap::new();
        for (s, f) in folders {
            by.entry(s.0).or_default().push(f.clone());
        }
        for (source, list) in by {
            if let Err(e) = self
                .ingester
                .rebuild_course_folders(tachyon_catalog::SourceId(source), &list)
                .await
            {
                tracing::warn!("reading course folders again failed: {e}");
            }
        }
    }

    async fn refresh_libraries(&self) -> Result<Value, String> {
        self.assign_libraries(None).await
    }

    async fn refresh_libraries_in(&self, source: &str, prefix: &str) -> Result<Value, String> {
        self.assign_libraries(Some((source, prefix))).await
    }

    fn tasks(&self) -> Vec<TaskInfo> {
        let mut list = self.tasks.list();
        let s = self.indexer.stats();
        for t in list.iter_mut().filter(|t| t.id == "indexer") {
            t.state = if self.indexer_workers_off() {
                "disabled"
            } else if s.running > 0 {
                "running"
            } else {
                "idle"
            }
            .into();
            t.last_result = Some(format!(
                "{} queued, {} running, {} built, {} failed ({:.1}/min)",
                s.queued, s.running, s.built, s.failed, s.per_minute
            ));
        }
        list
    }

    fn task_report(
        &self,
        id: &'static str,
        name: &'static str,
        description: &'static str,
        every: Duration,
        result: String,
    ) {
        self.tasks.report(id, name, description, every, result);
    }

    fn run_task(&self, id: &str) -> Result<(), String> {
        match id {
            "reconcile" => {
                if self
                    .tasks
                    .list()
                    .iter()
                    .any(|t| t.id == "reconcile" && t.state == "running")
                {
                    return Err("a re-sync is already running".into());
                }
                self.reconcile_now.notify_one();
                Ok(())
            }
            "source-health" => {
                self.probe_now.notify_one();
                Ok(())
            }
            "indexer" => Err("the indexer runs continuously".into()),
            _ => Err("unknown task".into()),
        }
    }

    fn config_info(&self) -> Vec<ConfigEntry> {
        self.config.clone()
    }

    fn config_path(&self) -> Option<PathBuf> {
        Some(self.config_path.clone())
    }

    fn boot_settings(&self) -> Option<std::collections::BTreeMap<String, Value>> {
        Some(self.boot_settings.clone())
    }
}

/// Gives the titles their library by the rules (the first library whose rules match one of the
/// title's files); with `scope` only titles with files under that folder of that source. Returns
/// how many title rows changed.
async fn assign_titles(
    pool: &sqlx::PgPool,
    rules: &LibraryRules,
    scope: Option<(&str, &str)>,
) -> Result<u64, String> {
    // One file per top-level title decides its library: the first library whose rules match it.
    let rows: Vec<(i64, Option<i64>, String, String)> = sqlx::query_as(
            "SELECT DISTINCT ON (root) root, library_id, source, path FROM (
                 SELECT coalesce(sh.id, se.id, t.id) AS root,
                        (SELECT r.library_id FROM titles r WHERE r.id = coalesce(sh.id, se.id, t.id)) AS library_id,
                        s.name AS source, f.path
                 FROM files f JOIN sources s ON s.id = f.source_id JOIN titles t ON t.id = f.title_id
                 LEFT JOIN titles se ON se.id = t.parent_id LEFT JOIN titles sh ON sh.id = se.parent_id
                 WHERE f.state = 'available'
                   AND ($1::text IS NULL OR (s.name = $1 AND ($2 = '' OR starts_with(lower(f.path), lower($2) || '/')))))
                 x
             ORDER BY root, path",
        )
        .bind(scope.map(|s| s.0.to_owned()))
        .bind(
            scope
                .map(|s| s.1.trim_matches('/').to_owned())
                .unwrap_or_default(),
        )
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    let mut by_lib: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for (root, current, source, path) in rows {
        if let Some(lib) = rules.resolve(&source, &path) {
            if current != Some(lib.0) {
                by_lib.entry(lib.0).or_default().push(root);
            }
        }
    }
    let mut moved = 0u64;
    for (lib, roots) in by_lib {
        for part in roots.chunks(5000) {
            let r = sqlx::query(
                    "UPDATE titles SET library_id = $2
                     WHERE id = ANY($1) OR parent_id = ANY($1) OR parent_id IN (SELECT id FROM titles WHERE parent_id = ANY($1))",
                )
                .bind(part)
                .bind(lib)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
            moved += r.rows_affected();
        }
    }
    Ok(moved)
}

impl ServerAdmin {
    /// Gives every file its library by the rules; with `scope` only the files under that folder of
    /// that source (what a rule just added for it changes), not every file of the catalog.
    async fn assign_libraries(&self, scope: Option<(&str, &str)>) -> Result<Value, String> {
        self.ingester
            .refresh_libraries()
            .await
            .map_err(|e| e.to_string())?;
        let libs = self.catalog.libraries().await.map_err(|e| e.to_string())?;
        let rules = LibraryRules::from_libraries(&libs);
        let moved = assign_titles(self.catalog.pool(), &rules, scope).await?;
        self.ingester.clear_cache().await;
        self.convert_courses().await;
        tracing::info!(rows = moved, "library assignment refreshed");
        Ok(json!({ "reassigned": moved }))
    }

    fn indexer_workers_off(&self) -> bool {
        self.indexer.workers() == 0
    }

    /// An `Arc` of self for background tasks (jobs outlive the request).
    fn me(&self) -> Arc<ServerAdmin> {
        self.me
            .get()
            .and_then(|w| w.upgrade())
            .expect("ServerAdmin::install was called")
    }

    /// Call once after `new`, so jobs can hold the hooks.
    /// The health canary, for "run now" on the Health page.
    pub fn set_canary(&self, c: Arc<crate::canary::Canary>) {
        let _ = self.canary.set(c);
    }

    pub fn install(self: &Arc<Self>) {
        let _ = self.me.set(Arc::downgrade(self));
    }
}

/// The config file as the admin panel shows it: read only, secrets replaced by "set" / "not set".
pub fn config_entries(cfg: &crate::Config) -> Vec<ConfigEntry> {
    let e = |key: &str, value: Value, note: &str| ConfigEntry {
        key: key.into(),
        value,
        note: note.into(),
    };
    let secret = |set: bool| json!(if set { "set" } else { "not set" });
    vec![
        e("listen", json!(cfg.listen), "Address and port the server listens on."),
        e("cache_dir", json!(cfg.cache_dir.display().to_string()), "Where open indexes and start chunks are stored."),
        e("database_url", cfg.database_url.as_deref().map(tachyon_api::admin::redact_url).map(Value::from).unwrap_or(Value::Null), "Postgres catalog (credentials hidden)."),
        e("token_key", secret(cfg.token_key.is_some()), "Secret that signs sign-in tokens. Changing it signs everyone out."),
        e("token_days", json!(cfg.token_days), "Sign-in token lifetime in days."),
        e("web_dir", cfg.web_dir.as_ref().map(|p| p.display().to_string()).into(), "Folder holding the built web app."),
        e("ingest_key", secret(cfg.ingest_key.is_some()), "Shared secret for file events from other machines."),
        e("path_map", json!(format!("{} mapping(s)", cfg.path_map.len())), "Absolute local prefixes mapped to sources for path-only events."),
        e("sources", json!(cfg.sources.iter().map(|s| s.name.clone()).collect::<Vec<_>>()), "Sources, with their URLs and credentials, are defined in the config file."),
        e("segment_mb", json!(cfg.segment_mb), "Read-ahead segment size."),
        e("prefetch_segments", json!(cfg.prefetch_segments), "Segments fetched ahead of the one being read."),
        e("parallel_per_stream", json!(cfg.parallel_per_stream), "Connections one stream may use at once."),
        e("start_chunk_mb", json!(cfg.start_chunk_mb), "Media cached after each header, in MB."),
        e("start_chunk_seconds", json!(cfg.start_chunk_seconds), "Media cached after each header, in seconds (wins over start_chunk_mb)."),
        e("auto_index", json!(cfg.auto_index), "Build an index in the background the first time a file is opened."),
        e("index_workers", json!(cfg.index_workers), "Config-file value; the Settings page overrides it once saved."),
        e("reconcile_hours", json!(cfg.reconcile_hours), "Config-file value; the Settings page overrides it once saved."),
        e("trickplay_per_hour", json!(cfg.trickplay_per_hour), "Most files started for scrub-preview thumbnails per hour (blank = automatic, 0 = off)."),
        e("posters_per_hour", json!(cfg.posters_per_hour), "Titles without a poster that get one made from the video, per hour (0 = off)."),
        e("markers_per_hour", json!(cfg.markers_per_hour), "Most episodes and films analysed per hour for intro and credits markers (blank = automatic, 0 = off)."),
        e("public_url", cfg.public_url.clone().map(Value::from).unwrap_or(Value::Null), "Where people reach this server from outside. The Remote access page can override it."),
        e("trusted_proxies", cfg.trusted_proxies.clone().map(|v| json!(v)).unwrap_or(json!(["127.0.0.0/8", "::1/128"])), "Reverse proxies whose X-Forwarded-For is believed (default: this machine only)."),
        e("remote_max_bitrate_kbps", json!(cfg.remote_max_bitrate_kbps), "Bitrate cap for clients outside the local network (0 = none). The Settings page overrides it once saved."),
        e("update_check", json!(cfg.update_check), "Ask GitHub for the latest release every 12 hours."),
        e("loudness_per_hour", json!(cfg.loudness_per_hour), "Most files measured per hour for volume levelling (blank = automatic, 0 = off)."),
        e("probe_per_minute", json!(cfg.playback.probe_per_minute), "Files probed per minute by the background worker (0 = off)."),
        e("guide_refresh_hours", json!(cfg.livetv.guide_refresh_hours), "Hours between lineup and guide refreshes."),
        e("dvr_pad_before_secs", json!(cfg.livetv.dvr_pad_before_secs), "Seconds recorded before a programme starts."),
        e("dvr_pad_after_secs", json!(cfg.livetv.dvr_pad_after_secs), "Seconds recorded after a programme ends."),
        e("recording_container", json!(format!("{:?}", cfg.livetv.recording_container).to_lowercase()), "Recording file format."),
        e("media_enabled", json!(cfg.media.enabled), "Read tags of music, photo and book libraries."),
        e("media_tag_workers", json!(cfg.media.tag_workers), "Files tagged at the same time."),
        e("media_files_per_minute", json!(cfg.media.files_per_minute), "Files tagged per minute (0 = no cap)."),
        e("media_read_budget_mb", json!(cfg.media.read_budget_mb), "Most megabytes read to tag one file."),
        e("media_online_lookups", json!(cfg.media.online_lookups), "Look missing covers up online."),
        e("tmdb_api_key", secret(cfg.tmdb_api_key.is_some()), "TMDB API key. The Settings page's Metadata keys override it."),
        e("omdb_api_key", secret(cfg.omdb_api_key.is_some()), "OMDb API key (Rotten Tomatoes, IMDb, Metacritic). The Settings page's Metadata keys override it."),
        e("fanart_api_key", secret(cfg.fanart_api_key.is_some()), "fanart.tv API key. The Settings page's Metadata keys override it."),
        e("metadata_language", cfg.metadata_language.clone().map(Value::from).unwrap_or(Value::Null), "Language for TMDB titles and summaries."),
        e("metadata_country", cfg.metadata_country.clone().map(Value::from).unwrap_or(Value::Null), "Country for age ratings."),
        e("anilist", json!(cfg.anilist), "Use AniList for anime."),
        e("network_discovery", json!(cfg.network_discovery), "Answer Tachyon app discovery (mDNS and UDP 7391)."),
        e("jellyfin_discovery", json!(cfg.jellyfin_discovery), "Answer Jellyfin app discovery on UDP 7359."),
        e("jellyfin_public_url", cfg.jellyfin_public_url.clone().map(Value::from).unwrap_or(Value::Null), "Address announced to Jellyfin apps."),
        e("trickplay_dir", json!(cfg.trickplay_dir().display().to_string()), "Where scrub-preview sheets are stored."),
        e("server_name", cfg.server_name.clone().map(Value::from).unwrap_or(Value::Null), "Name shown to Jellyfin apps and in discovery."),
        e("ffmpeg_path", json!(cfg.playback.ffmpeg_path), "ffmpeg program."),
        e("ffprobe_path", cfg.playback.ffprobe_path.clone().map(Value::from).unwrap_or(Value::Null), "ffprobe program."),
        e("hwaccel", json!(cfg.playback.hwaccel), "Hardware encoder the server starts with."),
        e("hwaccel_device", cfg.playback.hwaccel_device.clone().map(Value::from).unwrap_or(Value::Null), "Render node or GPU number for the hardware encoder."),
        e("max_transcodes", json!(cfg.playback.max_transcodes), "Video re-encodes at once."),
        e("prefer_workers", json!(cfg.playback.prefer_workers), "Give transcodes to remote workers first."),
        e("auto_step_down", json!(cfg.playback.auto_step_down), "Tell players to step down to a lower quality when playback stalls."),
        e("worker_dead_secs", json!(cfg.playback.worker_dead_secs), "A silent worker counts as gone after this many seconds."),
        e("worker_stall_secs", json!(cfg.playback.worker_stall_secs), "A stuck worker job is taken back after this many seconds."),
        e("worker_key", secret(cfg.playback.worker_key.is_some()), "Secret that remote transcode workers sign in with."),
        e("plex_url", cfg.plex_url.clone().map(Value::from).unwrap_or(Value::Null), "Plex server to migrate from."),
        e("plex_token", secret(cfg.plex_token.is_some()), "Token for the Plex server to migrate from."),
        e("channels_width", json!(cfg.livetv.channels_width), "Built-in channels picture width."),
        e("channels_height", json!(cfg.livetv.channels_height), "Built-in channels picture height."),
        e("channels_fps", json!(cfg.livetv.channels_fps), "Built-in channels frame rate."),
        e("channels_copy", json!(cfg.livetv.channels_copy), "Copy video that already matches the channel picture."),
    ]
}

#[cfg(test)]
mod assign_tests {
    use super::*;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use std::str::FromStr;
    use tachyon_catalog::{LibraryKind, NewTitle, SourceKind};

    /// Adding a rule for one folder files just that folder's titles, whole path segments only;
    /// the other titles wait for the full refresh. Needs `TACHYON_TEST_DATABASE_URL`.
    #[tokio::test]
    async fn a_scoped_refresh_files_only_the_titles_under_that_folder() {
        let Ok(url) = std::env::var("TACHYON_TEST_DATABASE_URL") else {
            eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
            return;
        };
        let opts = PgConnectOptions::from_str(&url).unwrap();
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.clone())
            .await
            .unwrap();
        let name = format!("tachyon_assign_{}", std::process::id());
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&admin)
            .await
            .unwrap();
        let cat = Catalog::from_pool(
            PgPoolOptions::new()
                .max_connections(4)
                .connect_with(opts.database(&name))
                .await
                .unwrap(),
        );
        cat.migrate().await.unwrap();
        let src = cat
            .upsert_source("dav", SourceKind::Http, &json!({}))
            .await
            .unwrap();
        let other = cat
            .upsert_source("other", SourceKind::Http, &json!({}))
            .await
            .unwrap();
        let shows = cat
            .upsert_library(
                "Shows",
                LibraryKind::Shows,
                &json!({"rules": [{"sources": ["dav", "other"], "path_prefixes": ["kdrama", "rest"]}]}),
            )
            .await
            .unwrap();
        let mut ids = Vec::new();
        for (s, path) in [
            (src, "kdrama/A (2020)/a.mkv"),
            (src, "Kdrama/B (2021)/b.mkv"),
            (src, "kdrama2/C (2022)/c.mkv"),
            (src, "rest/D (2023)/d.mkv"),
            (other, "kdrama/E (2024)/e.mkv"),
        ] {
            let t = cat
                .upsert_movie(&NewTitle {
                    year: Some(2020),
                    ..NewTitle::new(path.split('/').nth(1).unwrap())
                })
                .await
                .unwrap();
            let f = cat
                .upsert_file(s, path, 10, None, None, &json!({}))
                .await
                .unwrap();
            cat.attach_file_to_title(f, t).await.unwrap();
            ids.push(t);
        }
        let rules = LibraryRules::from_libraries(&cat.libraries().await.unwrap());
        let lib_of = |t: tachyon_catalog::TitleId| {
            let pool = cat.pool().clone();
            async move {
                sqlx::query_scalar::<_, Option<i64>>("SELECT library_id FROM titles WHERE id = $1")
                    .bind(t.0)
                    .fetch_one(&pool)
                    .await
                    .unwrap()
            }
        };
        let moved = assign_titles(cat.pool(), &rules, Some(("dav", "kdrama")))
            .await
            .unwrap();
        assert_eq!(moved, 2, "A and B (any case), nothing else");
        assert_eq!(lib_of(ids[0]).await, Some(shows.0));
        assert_eq!(lib_of(ids[1]).await, Some(shows.0));
        assert_eq!(lib_of(ids[2]).await, None, "kdrama2 is another folder");
        assert_eq!(lib_of(ids[3]).await, None, "rest waits for a full refresh");
        assert_eq!(lib_of(ids[4]).await, None, "another source");
        let moved = assign_titles(cat.pool(), &rules, None).await.unwrap();
        assert_eq!(moved, 2, "D and E; C matches no rule");
        assert_eq!(lib_of(ids[2]).await, None);
        cat.pool().close().await;
        let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))
            .execute(&admin)
            .await;
    }
}
