//! The admin API: everything under `/api/v1/admin/*` (admin accounts only), plus the public
//! invite sign-up routes. See "Admin" in `docs/api.md`.
//!
//! The server supplies [`AdminHooks`] for what only it knows (indexer, sources, background tasks).
//! Everything else is read from the catalog.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, FromRef, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tachyon_catalog::Catalog;

use crate::admin_queries as aq;
use crate::dto::{Card, Credentials, LoginResponse, PlaySession};
use crate::logbuf::{Level, LogBuffer, LogFilter};
use crate::{ApiError, ApiState, Authed};

// ---- hooks --------------------------------------------------------------------------------

/// A configured source as the server knows it. Never carries credentials.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub kind: String,
    /// The URL with any user info and query string removed.
    pub base_url: Option<String>,
    pub root: Option<String>,
    /// Whether the config carries credentials (the credentials themselves are never exposed).
    pub has_auth: bool,
    pub max_connections: usize,
    pub connections_in_use: usize,
    /// Streams reading ahead over several connections right now: file, connections, share.
    pub readahead: Vec<serde_json::Value>,
    pub start_chunk_seconds: Option<f64>,
    /// The request budget learned from the provider pushing back (429s), when it has.
    pub learned_requests_per_minute: Option<u32>,
    /// What the config file (not the admin panel's overrides) sets; the "default" in the edit form.
    #[serde(skip)]
    pub file_tuning: crate::ops::SourceTuning,
}

/// Result of probing a source live.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeResult {
    pub ok: bool,
    /// "healthy", "degraded" or "down".
    pub health: String,
    pub status: Option<u16>,
    pub latency_ms: u64,
    pub error: Option<String>,
    pub method: String,
    pub checked_at: DateTime<Utc>,
}

/// One re-sync of one source.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncJob {
    pub id: u64,
    pub source: String,
    /// "queued", "running", "done" or "failed".
    pub state: String,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    /// Files seen so far by the walk.
    pub scanned: u64,
    pub stats: Option<Value>,
    pub error: Option<String>,
}

/// A background task as shown in "Scheduled tasks".
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    /// "interval", "continuous" or "manual".
    pub schedule: String,
    pub interval_secs: Option<u64>,
    pub last_run: Option<DateTime<Utc>>,
    pub last_duration_ms: Option<u64>,
    pub last_result: Option<String>,
    pub next_run: Option<DateTime<Utc>>,
    /// "idle", "running" or "disabled".
    pub state: String,
    pub runnable: bool,
    /// For the background analysis jobs: how fast they go and what holds them back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace: Option<PaceInfo>,
    /// For the background analysis jobs: what they got done and had cut short in the last 24 hours,
    /// so a job that keeps being stopped before it finishes shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_24h: Option<Last24h>,
}

/// What a background job did in the last 24 hours (stops are counted since the server started).
#[derive(Debug, Clone, Copy, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Last24h {
    /// Items finished (sets of preview thumbnails made, for trickplay).
    pub made: u64,
    /// Times a running job was stopped to give way to a viewer or a source that pushed back.
    pub stopped: u64,
}

/// How a background analysis job paces itself, for the admin panel.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaceInfo {
    /// "automatic" (the server finds its pace), "ceiling" (automatic, capped per hour) or "off".
    pub mode: String,
    /// The cap, per hour, when `mode` is "ceiling".
    pub ceiling_per_hour: Option<u32>,
    /// "running", "waiting" (something holds it back), "idle" (nothing to do) or "off".
    pub state: String,
    /// What holds it back, in a word: viewers, errors, requests, cpu, slow_reads, bandwidth,
    /// ceiling. `None` when nothing does.
    pub limit: Option<String>,
    /// The same in plain words, e.g. "Waiting: someone is watching".
    pub message: String,
    /// Jobs started per hour at the current pace (the last hour, scaled while the server is new).
    pub per_hour: Option<f64>,
    /// What is waiting, and about how long it takes at the current pace. Absent until counted
    /// (the server counts when the admin panel is looked at, at most every 15 minutes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backlog: Option<BacklogInfo>,
}

/// The work waiting for a background analysis job.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BacklogInfo {
    /// Items waiting (for intro and credits: episodes and films together).
    pub waiting: u64,
    /// Of those, episodes and films (intro and credits only).
    pub episodes: Option<u64>,
    pub films: Option<u64>,
    /// Seconds to get through them at the current pace; `None` when nothing is getting done
    /// (paused, off) so there is no honest estimate.
    pub eta_secs: Option<u64>,
    /// When the library was counted.
    pub counted_at: Option<DateTime<Utc>>,
}

/// One config-file setting, read only.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigEntry {
    pub key: String,
    pub value: Value,
    pub note: String,
}

/// What the admin API needs from the running server. Every method has a harmless default.
#[async_trait::async_trait]
pub trait AdminHooks: Send + Sync + 'static {
    /// The index cache directory (its disk usage is shown on the dashboard).
    fn cache_dir(&self) -> Option<PathBuf> {
        None
    }
    /// Address the server listens on.
    fn listen(&self) -> Option<String> {
        None
    }
    /// The priority indexer's counters (`/indexer`).
    fn indexer_stats(&self) -> Option<Value> {
        None
    }
    fn source_info(&self, _name: &str) -> Option<SourceInfo> {
        None
    }
    /// Probe a source now (HEAD/PROPFIND the root, or stat the folder). `None` if unknown here.
    async fn probe_source(&self, _name: &str) -> Option<ProbeResult> {
        None
    }
    /// Start re-syncing sources in the background (`None` = all). Returns the jobs created.
    fn start_sync(&self, _sources: Option<Vec<String>>) -> Result<Vec<SyncJob>, String> {
        Err("re-sync is not available on this server".into())
    }
    fn sync_jobs(&self) -> Vec<SyncJob> {
        Vec::new()
    }
    /// Reload library rules after an edit.
    async fn reload_libraries(&self) {}
    /// Read these course folders again (the AI or an admin changed how they are read).
    async fn rebuild_courses(&self, _folders: &[(tachyon_catalog::SourceId, String)]) {}
    /// Reload rules and re-assign existing titles to libraries by them. Returns a summary.
    async fn refresh_libraries(&self) -> Result<Value, String> {
        Ok(json!({ "reassigned": 0 }))
    }
    /// Like `refresh_libraries`, for the files under one folder of one source only (the folder
    /// a rule was just added for), so a suggestion takes effect without reading every file.
    async fn refresh_libraries_in(&self, _source: &str, _prefix: &str) -> Result<Value, String> {
        self.refresh_libraries().await
    }
    fn tasks(&self) -> Vec<TaskInfo> {
        Vec::new()
    }
    fn run_task(&self, _id: &str) -> Result<(), String> {
        Err("unknown task".into())
    }
    /// A background loop in the API crate finished a pass: show it in "Scheduled tasks".
    fn task_report(
        &self,
        _id: &'static str,
        _name: &'static str,
        _description: &'static str,
        _every: std::time::Duration,
        _result: String,
    ) {
    }
    /// Config-file settings as they were when the server started (secrets already redacted).
    fn config_info(&self) -> Vec<ConfigEntry> {
        Vec::new()
    }
    /// Where the config file (`tachyon.toml`) is, so settings saved in the admin panel can be
    /// written back to it. `None`: not known (nothing is written).
    fn config_path(&self) -> Option<PathBuf> {
        None
    }
    /// The settings saved in the database when the server started, by key: what the running
    /// server is using, so the panel can tell which saved changes still wait for a restart.
    fn boot_settings(&self) -> Option<BTreeMap<String, Value>> {
        None
    }
    /// Apply a source's tunables to the running server (the request budget and the other cheap
    /// ones). `false` when the source is not running here; the values then apply at the next start.
    fn apply_source_tuning(&self, _name: &str, _tuning: &crate::ops::SourceTuning) -> bool {
        false
    }
    /// A runtime setting was saved.
    fn setting_changed(&self, _key: &str, _value: &Value) {}
    /// Probe a source that is not saved yet (the first-run wizard's "test connection").
    async fn probe_config(&self, _cfg: &tachyon_source::SourceConfig) -> Option<ProbeResult> {
        None
    }
    /// Moving the data folder to another disk (`/admin/storage`).
    fn data_move(&self) -> Option<std::sync::Arc<crate::datamove::DataMove>> {
        None
    }
    /// Whether `restart` works here (the server runs under something that starts it again).
    fn can_restart(&self) -> bool {
        false
    }
    /// Exit cleanly after a moment so the supervisor (systemd, Docker) starts the server again.
    fn restart(&self) -> Result<(), String> {
        Err("restart is not available on this server".into())
    }
    /// Run the health canary now and store the run (`POST /admin/health/canary/run`).
    async fn run_canary(&self) -> Result<(), CanaryError> {
        Err(CanaryError::Unavailable)
    }
    /// Whether a canary run is in progress.
    fn canary_running(&self) -> bool {
        false
    }
}

/// Why a canary run did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanaryError {
    Busy,
    Unavailable,
    Failed(String),
}

struct NoAdmin;
impl AdminHooks for NoAdmin {}

pub(crate) struct AdminState {
    pub hooks: Arc<dyn AdminHooks>,
    pub started: Instant,
    pub started_at: DateTime<Utc>,
    cache: Mutex<Option<(Instant, Value)>>,
    /// The Libraries page's report on files in no library (grouped, copies found): it reads
    /// every file, so it is reused for a few minutes.
    pub(crate) report: Mutex<Option<(Instant, Value)>>,
    pub(crate) report_running: std::sync::atomic::AtomicBool,
}

impl AdminState {
    pub(crate) fn new(hooks: Arc<dyn AdminHooks>) -> Self {
        Self {
            hooks,
            started: Instant::now(),
            started_at: Utc::now(),
            cache: Mutex::new(None),
            report: Mutex::new(None),
            report_running: std::sync::atomic::AtomicBool::new(false),
        }
    }
    pub(crate) fn none() -> Self {
        Self::new(Arc::new(NoAdmin))
    }
}

// ---- permissions --------------------------------------------------------------------------

pub fn is_admin(perms: &Value) -> bool {
    perms.get("admin").and_then(Value::as_bool).unwrap_or(false)
}

/// Libraries a user may see: `None` = all. Admins always see everything.
pub fn allowed_libraries(perms: &Value) -> Option<Vec<i64>> {
    if is_admin(perms) {
        return None;
    }
    match perms.get("libraries") {
        Some(Value::Array(a)) => Some(
            a.iter()
                .filter_map(|v| {
                    v.as_i64()
                        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                })
                .collect(),
        ),
        _ => None,
    }
}

pub fn permissions_json(admin: bool, libraries: Option<&[i64]>, max_rating: Option<&str>) -> Value {
    let mut m = Map::new();
    m.insert("admin".into(), json!(admin));
    m.insert(
        "libraries".into(),
        libraries.map(|l| json!(l)).unwrap_or(Value::Null),
    );
    if let Some(r) = max_rating.filter(|r| !r.is_empty()) {
        m.insert("maxRating".into(), json!(r));
    }
    Value::Object(m)
}

/// The diagnostics account: may read the admin's health pages (logs, sessions, history, tasks,
/// the dashboard), with keys taken out of the logs, and change nothing (see `is_read_only`).
pub fn is_diagnostics(perms: &Value) -> bool {
    perms
        .get("diagnostics")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// An account that can only look: every request other than GET is refused, except
/// [`read_only_may`]'s.
pub fn is_read_only(perms: &Value) -> bool {
    perms
        .get("readOnly")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// What a look-only account may still do: start playing a title, a live channel or a YouTube
/// video, and stop it, to see whether playback works; and link a Discord account with the code
/// its owner made (see `discord`). Not progress (no watch history), nothing
/// else. `path` with or without the `/api/v1` prefix.
pub fn read_only_may(method: &str, path: &str) -> bool {
    if method != "POST" {
        return false;
    }
    let p = path.strip_prefix("/api/v1").unwrap_or(path);
    let s: Vec<&str> = p.trim_matches('/').split('/').collect();
    matches!(
        s.as_slice(),
        ["titles", _, "play"]
            | ["channels", _, "play"]
            | ["sessions", _, "stop"]
            | ["sessions", _, "quality"]
            | ["youtube", "videos", _, "play"]
            | ["youtube", "sessions", _, "stop"]
            | ["discord", "link"]
    )
}

/// A caller with a valid token whose account is an admin; everyone else gets 403.
pub struct AdminAuthed(pub Authed);

/// Make `name` the look-only diagnostics account with `password` (`tachyon diagnostics-account`):
/// created if missing, else its password and permissions are set. Never an admin's account.
/// Returns whether it was created.
pub async fn ensure_diagnostics_account(
    pool: &sqlx::PgPool,
    name: &str,
    password: &str,
) -> Result<bool, ApiError> {
    let name = check_username(name)?;
    crate::accounts::check_password(password, &name)?;
    let hash =
        crate::auth::hash_password(password).map_err(|e| ApiError::internal(&e.to_string()))?;
    let perms =
        json!({ "diagnostics": true, "readOnly": true, "requests": { "manageIssues": true } });
    let existing: Option<(i64, Value)> =
        sqlx::query_as("SELECT id, permissions FROM users WHERE name = $1")
            .bind(&name)
            .fetch_optional(pool)
            .await?;
    match existing {
        Some((_, p)) if is_admin(&p) => Err(ApiError::conflict(
            "that username belongs to an admin: pick another name",
        )),
        Some((id, _)) => {
            aq::set_password(pool, id, &hash).await?;
            aq::update_user(pool, id, None, Some(&perms)).await?;
            Ok(false)
        }
        None => {
            aq::insert_user(pool, &name, &hash, &perms).await?;
            Ok(true)
        }
    }
}

/// An admin, or the diagnostics account: for pages that only show how the server is doing.
/// `admin` is false for the diagnostics account, which gets keys taken out of what it reads.
pub struct DiagAuthed {
    pub authed: Authed,
    pub admin: bool,
}

#[axum::async_trait]
impl<S> FromRequestParts<S> for DiagAuthed
where
    ApiState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        let a = Authed::from_request_parts(parts, state).await?;
        let st = ApiState::from_ref(state);
        match aq::permissions_of(st.catalog.pool(), a.user).await? {
            Some(p) if is_admin(&p) => Ok(DiagAuthed {
                authed: a,
                admin: true,
            }),
            Some(p) if is_diagnostics(&p) => Ok(DiagAuthed {
                authed: a,
                admin: false,
            }),
            Some(_) => Err(ApiError::forbidden("admin access required")),
            None => Err(ApiError::unauthorized("user no longer exists")),
        }
    }
}

#[axum::async_trait]
impl<S> FromRequestParts<S> for AdminAuthed
where
    ApiState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        let a = Authed::from_request_parts(parts, state).await?;
        let st = ApiState::from_ref(state);
        match aq::permissions_of(st.catalog.pool(), a.user).await? {
            Some(p) if is_admin(&p) => Ok(AdminAuthed(a)),
            Some(_) => Err(ApiError::forbidden("admin access required")),
            None => Err(ApiError::unauthorized("user no longer exists")),
        }
    }
}

// ---- who is calling -----------------------------------------------------------------------

/// The client name and address of a request, for "now playing" and history, rate limits and the
/// remote bitrate cap. Forwarded addresses are only believed from `trusted_proxies`.
#[derive(Debug, Clone, Default)]
pub struct ClientInfo {
    pub client: String,
    pub ip: Option<String>,
    /// The connection's own peer address (the proxy, when there is one).
    pub peer: Option<SocketAddrIp>,
    /// On the local network (loopback, RFC 1918, link-local, unique-local); unknown counts as local.
    pub lan: bool,
}

/// An IP address (named so the field reads well).
pub type SocketAddrIp = std::net::IpAddr;

#[axum::async_trait]
impl<S> FromRequestParts<S> for ClientInfo
where
    ApiState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Infallible> {
        let st = ApiState::from_ref(state);
        let h = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        };
        let client = match h("x-tachyon-client") {
            Some(c) => c.chars().take(64).collect(),
            None => friendly_client(h("user-agent").unwrap_or("")),
        };
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip().to_canonical());
        let ip = crate::remote::client_ip(
            peer,
            h("x-forwarded-for"),
            h("x-real-ip"),
            &st.remote.trusted_proxies,
        );
        Ok(ClientInfo {
            client,
            ip: ip.map(|i| i.to_string()),
            peer,
            lan: ip.is_none_or(|i| crate::remote::is_lan(&i)),
        })
    }
}

/// "Chrome on Windows" from a User-Agent; app UAs ("Infuse/7.1 ...") keep their app name.
pub fn friendly_client(ua: &str) -> String {
    if ua.is_empty() {
        return "Unknown".into();
    }
    let apps = [
        "Infuse",
        "Swiftfin",
        "Findroid",
        "Jellyfin",
        "Moonfin",
        "VLC",
        "Kodi",
        "Plex",
        "ExoPlayer",
        "okhttp",
        "curl",
    ];
    if let Some(a) = apps.iter().find(|a| ua.contains(**a)) {
        return (*a).to_owned();
    }
    let browser = if ua.contains("Edg/") {
        "Edge"
    } else if ua.contains("OPR/") {
        "Opera"
    } else if ua.contains("Firefox/") {
        "Firefox"
    } else if ua.contains("Chrome/") || ua.contains("CriOS/") {
        "Chrome"
    } else if ua.contains("Safari/") {
        "Safari"
    } else {
        return ua
            .split(['/', ' '])
            .next()
            .unwrap_or("Unknown")
            .chars()
            .take(32)
            .collect();
    };
    let os = if ua.contains("Android") {
        "Android"
    } else if ua.contains("iPhone") || ua.contains("iPad") {
        "iOS"
    } else if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("Mac OS X") || ua.contains("Macintosh") {
        "macOS"
    } else if ua.contains("CrOS") {
        "ChromeOS"
    } else if ua.contains("Linux") {
        "Linux"
    } else {
        ""
    };
    if os.is_empty() {
        browser.into()
    } else {
        format!("{browser} on {os}")
    }
}

// ---- live sessions ------------------------------------------------------------------------

/// What the server knows about an open playback session beyond what progress needs.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct LiveMeta {
    pub user: i64,
    pub user_name: String,
    pub profile_name: String,
    pub title_name: String,
    pub group_name: String,
    /// The title alone (the episode's name, or the film's), for automations.
    pub item_title: String,
    pub show: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub year: Option<i32>,
    pub poster: Option<String>,
    pub kind: String,
    pub started_at: DateTime<Utc>,
    pub position_ms: i64,
    pub paused: bool,
    pub method: String,
    pub client: String,
    pub ip: Option<String>,
    pub bitrate_kbps: Option<i64>,
    pub source_label: String,
    pub history: Option<i64>,
}

fn display_names(card: &Card) -> (String, String, &'static str) {
    match card {
        Card::Episode(e) => {
            let name = if e.code.is_empty() {
                format!("{} · {}", e.show_title, e.card.title)
            } else {
                format!("{} · {} · {}", e.show_title, e.code, e.card.title)
            };
            (name, e.show_title.clone(), "episode")
        }
        Card::Title(t) => (t.title.clone(), t.title.clone(), "movie"),
    }
}

/// Called when a play starts: records history and builds the live entry. Never fails playback.
pub(crate) async fn session_started(
    state: &ApiState,
    a: &Authed,
    ci: &ClientInfo,
    session_id: &str,
    title: i64,
    play: &PlaySession,
) -> LiveMeta {
    let (title_name, group_name, kind) = display_names(&play.title);
    let (item_title, show, season, episode, year, poster) = match &play.title {
        Card::Episode(e) => (
            e.card.title.clone(),
            Some(e.show_title.clone()),
            e.season_number,
            e.episode_number,
            e.card.year,
            e.card.art.poster.clone(),
        ),
        Card::Title(t) => (
            t.title.clone(),
            None,
            None,
            None,
            t.year,
            t.art.poster.clone(),
        ),
    };
    // how the stream is delivered: the session says (it was always "direct" before)
    let method = match play.method.as_str() {
        m @ ("direct" | "remux" | "transcode") => m,
        _ => "direct",
    };
    let start = aq::PlayStart {
        session_id,
        user: a.user,
        profile: a.profile.0,
        title,
        title_name: &title_name,
        group_name: &group_name,
        kind,
        duration_ms: play.duration_ms,
        client: &ci.client,
        ip: ci.ip.as_deref(),
        method,
    };
    let (history, user_name, profile_name) =
        match aq::history_start(state.catalog.pool(), &start).await {
            Ok((h, u, p)) => (Some(h), u, p),
            Err(e) => {
                tracing::warn!("play history: {}", e.message);
                (None, String::new(), String::new())
            }
        };
    LiveMeta {
        user: a.user,
        user_name,
        profile_name,
        title_name,
        group_name,
        item_title,
        show,
        season,
        episode,
        year,
        poster,
        kind: kind.into(),
        started_at: Utc::now(),
        position_ms: play.start_ms,
        paused: false,
        method: method.into(),
        client: ci.client.clone(),
        ip: ci.ip.clone(),
        bitrate_kbps: play.video.as_ref().and_then(|v| v.bitrate_kbps),
        source_label: play.source_label.clone(),
        history,
    }
}

/// Progress or stop of a session: keeps history in step. Never fails playback.
pub(crate) async fn session_progress(state: &ApiState, history: Option<i64>, position_ms: i64) {
    if let Some(h) = history {
        if let Err(e) = aq::history_progress(state.catalog.pool(), h, position_ms).await {
            tracing::warn!("play history: {}", e.message);
        }
    }
}

impl ApiState {
    /// Set how a session is delivered ("direct", "remux" or "transcode"), for "now playing" and
    /// history. For the playback pipeline to call once it knows.
    pub async fn set_session_method(&self, session_id: &str, method: &str) {
        let history = {
            let mut s = self.sessions.lock().expect("sessions lock");
            s.get_mut(session_id).map(|s| {
                s.meta.method = method.to_owned();
                s.meta.history
            })
        };
        if let Some(Some(h)) = history {
            let _ = aq::history_method(self.catalog.pool(), h, method).await;
        }
        let row = sqlx::query(
            "UPDATE play_sessions SET meta = jsonb_set(meta, '{method}', to_jsonb($2::text)) \
             WHERE id = $1",
        )
        .bind(session_id)
        .bind(method)
        .execute(self.catalog.pool())
        .await;
        if let Err(e) = row {
            tracing::warn!("play sessions: {e}");
        }
    }

    /// Sessions seen in the last two and a half minutes.
    pub(crate) fn live_sessions(&self) -> Vec<Value> {
        let playback = self.hooks.playback();
        let s = self.sessions.lock().expect("sessions lock");
        let mut out: Vec<(DateTime<Utc>, Value)> = s
            .iter()
            .filter(|(_, s)| !s.gone && s.last_seen.elapsed() < Duration::from_secs(150))
            .map(|(id, s)| {
                let m = &s.meta;
                (
                    m.started_at,
                    json!({
                        "id": id,
                        "user": m.user_name,
                        "userId": m.user.to_string(),
                        "profile": m.profile_name,
                        "title": m.title_name,
                        "group": m.group_name,
                        "kind": m.kind,
                        "titleId": s.title.0.to_string(),
                        "state": if m.paused { "paused" } else { "playing" },
                        "method": m.method,
                        "positionMs": m.position_ms,
                        "durationMs": s.duration_ms,
                        "bitrateKbps": m.bitrate_kbps,
                        "client": m.client,
                        "ip": m.ip,
                        "startedAt": m.started_at,
                        "lastSeenSecs": s.last_seen.elapsed().as_secs(),
                        "sourceLabel": m.source_label,
                        "failover": failover_json(playback.as_ref().and_then(|p| p.failover_report(id))),
                    }),
                )
            })
            .collect();
        out.extend(self.other_streams());
        out.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
        out.into_iter().map(|(_, v)| v).collect()
    }
}

/// A session's failover for "now playing": null until the stream switched (or gave up).
fn failover_json(r: Option<tachyon_playback::FailoverReport>) -> Value {
    let Some(r) = r.filter(|r| !r.switches.is_empty() || r.exhausted) else {
        return Value::Null;
    };
    json!({
        "switches": r.switches.iter().map(|w| json!({
            "from": format!("{}:{}", w.from_source, w.from_path),
            "to": format!("{}:{}", w.to_source, w.to_path),
            "kind": match w.kind { tachyon_playback::AltKind::Identical => "identical", tachyon_playback::AltKind::Version => "version" },
            "reason": w.reason,
            "segment": w.segment,
            "atMs": w.at_ms,
            "summary": w.summary(),
        })).collect::<Vec<_>>(),
        "exhausted": r.exhausted,
        "current": format!("{}:{}", r.current.0, r.current.1),
    })
}

// ---- settings schema ----------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Ty {
    String,
    Bool,
    Int,
    Number,
    Select,
    /// An API key: written, never read back (the panel only learns whether one is set).
    Secret,
    /// A list of text values (for example network ranges).
    List,
}

pub(crate) struct Def {
    pub(crate) key: &'static str,
    pub(crate) label: &'static str,
    pub(crate) group: &'static str,
    pub(crate) ty: Ty,
    pub(crate) default: Value,
    pub(crate) restart: bool,
    pub(crate) description: &'static str,
    pub(crate) min: Option<f64>,
    pub(crate) max: Option<f64>,
    pub(crate) options: &'static [&'static str],
    /// A whole number that may be left blank (saved as null).
    pub(crate) nullable: bool,
}

pub(crate) fn defs() -> Vec<Def> {
    let d = |key, label, group, ty, default: Value, restart, description| Def {
        key,
        label,
        group,
        ty,
        default,
        restart,
        description,
        min: None,
        max: None,
        options: &[],
        nullable: false,
    };
    vec![
        d("server_name", "Server name", "general", Ty::String, json!("Tachyon"), false, "Shown in clients and on the dashboard."),
        Def { min: Some(0.0), max: Some(32.0), ..d("index_workers", "Index workers", "general", Ty::Int, json!(4), true, "Open indexes built at once (0 turns the priority indexer off). Applied at the next start.") },
        Def { min: Some(0.0), max: Some(720.0), ..d("reconcile_hours", "Re-sync every (hours)", "general", Ty::Number, json!(12), true, "Hours between full re-syncs of every source (0 = off). Applied at the next start.") },
        d("email_signin_enabled", "Allow signing in by email", "general", Ty::Bool, json!(false), false, "When on, people whose email is confirmed can sign in with a link sent to it. Needs the server's public address (public_url) so the link can be made."),
        d("email_relay_url", "Sign-in relay address", "general", Ty::String, json!(""), false, "Lets people sign in by email from a device that does not know this server. Leave empty to keep it off. The address of a Tachyon sign-in relay (https). This server then tells the relay which confirmed emails belong to it and signs the calls with its own key; turning it off removes them again. Needs the server's public address (public_url) to be https."),
        d("link_previews", "Link previews", "general", Ty::Bool, json!(true), false, "When on, a shared link to a film, show or watch party shows a picture card with its name, poster and synopsis in chat apps (iMessage, Discord, WhatsApp). Chat apps cannot sign in, so these cards are public: titles that are hidden, adult or unrated get a plain Tachyon card instead. Turn off to show the plain card for every link."),
        d("invites_enabled", "Allow invite sign-ups", "general", Ty::Bool, json!(true), false, "When off, invite links stop working until it is turned back on."),
        d("transcode_enabled", "Allow transcoding", "playback", Ty::Bool, json!(true), false, "When off, clients that cannot direct play or remux get an error instead."),
        Def { min: Some(0.0), max: Some(64.0), ..d("transcode_max_sessions", "Simultaneous transcodes", "playback", Ty::Int, json!(2), false, "Most video transcodes running at once (0 = none).") },
        Def { min: Some(0.0), max: Some(200_000.0), ..d("transcode_max_bitrate_kbps", "Maximum transcode bitrate (kbps)", "playback", Ty::Int, json!(20_000), false, "Cap for transcoded video (0 = no cap).") },
        Def {
            options: &["auto", "none", "nvenc", "vaapi", "qsv"],
            ..d("transcode_hw_accel", "Hardware acceleration", "playback", Ty::Select, json!("auto"), false, "Encoder to prefer; auto picks what ffmpeg finds.")
        },
        Def { min: Some(0.0), max: Some(64.0), ..d("transcode_threads", "Software encoder threads", "playback", Ty::Int, json!(0), false, "Threads for software encodes (0 = let ffmpeg decide).") },
        Def { min: Some(0.0), max: Some(1440.0), ..d("pause_limit_minutes", "End what is left paused after (minutes)", "playback", Ty::Int, json!(30), false, "A film paused for this long no longer counts as being watched, so updates and background work go ahead. Its place is kept, and Play carries on (0 = never).") },
        d("cast_app_id", "Chromecast receiver app ID", "playback", Ty::String, json!(""), false, "The 8-character app ID of Tachyon's own Chromecast receiver, from the Google Cast SDK Developer Console (register <your server>/cast/receiver.html). Empty: Google's Default Media Receiver."),
        Def { min: Some(0.0), max: Some(200_000.0), ..d("remote_max_bitrate_kbps", "Remote bitrate cap (kbps)", "remote", Ty::Int, json!(0), false, "Most a client outside your local network may pull (0 = no cap). Files above it are transcoded when transcoding is on.") },
        d("update_check_enabled", "Check for updates", "general", Ty::Bool, json!(true), false, "Ask GitHub once every 12 hours whether a newer release exists, and show a notice on the dashboard."),
        Def { min: Some(0.0), max: Some(16.0), ..d("download_transcodes", "Download conversions", "playback", Ty::Int, json!(1), false, "Offline downloads converted at once. They pause while viewers need every transcode slot (0 = only original-quality downloads).") },
        Def { min: Some(1.0), max: Some(1_000_000.0), ..d("download_cache_gb", "Download cache (GB)", "playback", Ty::Int, json!(50), false, "Space for converted offline downloads. Past it, downloads not fetched for 7 days are removed, least recently used first.") },
        // Read when the server starts. The config file's value is the default shown; saving here overrides it.
        Def { min: Some(1.0), max: Some(512.0), ..d("segment_mb", "Read-ahead segment size (MB)", "streaming", Ty::Int, json!(8), true, "How much of a file is fetched from a source in one piece while streaming. Bigger pieces mean fewer requests to the source.") },
        Def { min: Some(0.0), max: Some(64.0), ..d("prefetch_segments", "Segments fetched ahead", "streaming", Ty::Int, json!(4), true, "How many pieces are fetched ahead of the one being played. More smooths out slow sources and uses more memory and requests.") },
        Def { min: Some(1.0), max: Some(64.0), ..d("parallel_per_stream", "Connections per stream", "streaming", Ty::Int, json!(6), true, "Most connections one stream may read ahead over. It uses what the file needs and its fair share of the source allows, never more than the source's own connection limit.") },
        Def { min: Some(0.0), max: Some(4096.0), ..d("start_chunk_mb", "Start chunk size (MB)", "streaming", Ty::Int, json!(0), true, "Media saved after each file's header so playback starts instantly (0 = save only the index). A source's own start chunk seconds, or the seconds below, win over this.") },
        Def { min: Some(0.0), max: Some(600.0), ..d("start_chunk_seconds", "Start chunk length (seconds)", "streaming", Ty::Number, json!(0), true, "Seconds of media saved after each header, sized from the file's bitrate (0 = use the size above). A source's own value wins.") },
        d("auto_index", "Index files when first played", "streaming", Ty::Bool, json!(true), true, "Build a file's index in the background the first time it is opened, so seeking is fast from then on."),
        Def { min: Some(0.0), max: Some(10_000.0), ..d("probe_per_minute", "Files probed per minute", "analysis", Ty::Int, json!(30), true, "How fast the background probe reads each file's streams and codecs (0 = off). Every probe is a request to the source; lower it if your provider limits requests.") },
        Def { min: Some(0.0), max: Some(10_000.0), nullable: true, ..d("trickplay_per_hour", "Scrub previews: most per hour", "analysis", Ty::Int, json!(null), true, "Most files started for scrub-preview thumbnails each hour. Leave blank for automatic: the next one starts when the last finishes, unless viewers, the source's request budget, bandwidth, the CPU or recent errors say wait. 0 = off.") },
        Def { min: Some(0.0), max: Some(1_000.0), ..d("posters_per_hour", "Generated posters per hour", "analysis", Ty::Int, json!(40), true, "Titles without a poster that get one made from their video each hour: the best frames, cropped, graded and set with the title. A real poster replaces it when one is found (0 = off).") },
        Def { min: Some(0.0), max: Some(10_000.0), nullable: true, ..d("markers_per_hour", "Intro and credits checks: most per hour", "analysis", Ty::Int, json!(null), true, "Most episodes and films analysed each hour for skip-intro and credits markers. Leave blank for automatic, which paces itself to what the server and its sources can sustain. 0 = off.") },
        Def { min: Some(0.0), max: Some(10_000.0), nullable: true, ..d("loudness_per_hour", "Volume levelling: most per hour", "analysis", Ty::Int, json!(null), true, "Most files measured each hour so loud and quiet titles play at a similar volume. Leave blank for automatic. 0 = off.") },
        Def { min: Some(0.0), max: Some(168.0), ..d("guide_refresh_hours", "Refresh the guide every (hours)", "livetv", Ty::Number, json!(6), true, "How often channel lineups and the programme guide are refreshed (0 = only when asked).") },
        Def { min: Some(0.0), max: Some(7200.0), ..d("dvr_pad_before_secs", "Start recordings early (seconds)", "livetv", Ty::Int, json!(60), true, "Extra time recorded before a programme starts, unless a recording says otherwise.") },
        Def { min: Some(0.0), max: Some(7200.0), ..d("dvr_pad_after_secs", "Keep recording after the end (seconds)", "livetv", Ty::Int, json!(180), true, "Extra time recorded after a programme ends.") },
        Def { options: &["mkv", "ts"], ..d("recording_container", "Recording format", "livetv", Ty::Select, json!("mkv"), true, "mkv is tidier and seekable; ts keeps the broadcast stream untouched.") },
        d("hide_dead_channels", "Hide channels that never worked", "livetv", Ty::Bool, json!(true), false, "Channels that have never once played, after at least five tries, are left out of every list, the guide and the apps. They are still tried once a week and come back by themselves when they work."),
        d("tidy_versions", "Tidy up a title's versions", "library", Ty::Bool, json!(true), false, "Copies that look the same as a better one (same resolution and HDR, about the same size) move under More ways to watch, so the version list only shows real choices. Nothing is deleted, and they are still used when another copy fails."),
        d("backups_enabled", "Back up the database every day", "backups", Ty::Bool, json!(true), false, "Users, watch history, requests, matches and settings. Not the films and shows themselves."),
        Def { min: Some(1.0), max: Some(365.0), ..d("backups_keep", "Backups to keep", "backups", Ty::Int, json!(7), false, "The oldest is removed when there are more.") },
        d("backups_dir", "Backup folder", "backups", Ty::String, json!(""), false, "Best on another disk than the database. Empty: a folder named backups in Tachyon's data folder."),
        d("media_enabled", "Read music, photo and book tags", "library", Ty::Bool, json!(true), true, "Read tags and covers of music, photo and book libraries in the background."),
        Def { min: Some(1.0), max: Some(32.0), ..d("media_tag_workers", "Files tagged at once", "library", Ty::Int, json!(2), true, "How many music, photo and book files are read at the same time.") },
        Def { min: Some(0.0), max: Some(100_000.0), ..d("media_files_per_minute", "Files tagged per minute", "library", Ty::Int, json!(1200), true, "Cap on tagging speed (0 = no cap). Each file read is a request to its source.") },
        Def { min: Some(1.0), max: Some(1024.0), ..d("media_read_budget_mb", "Most read per file (MB)", "library", Ty::Int, json!(16), true, "The most data read from a source to tag one file.") },
        d("media_online_lookups", "Look up missing covers online", "library", Ty::Bool, json!(false), true, "Look missing album and book covers up on MusicBrainz, Cover Art Archive and Open Library (one request a second). Off by default because it talks to third parties."),
        d("metadata_language", "Metadata language", "library", Ty::String, json!("en-US"), true, "Language for titles and summaries from TMDB, for example en-US or de-DE."),
        d("metadata_country", "Age rating country", "library", Ty::String, json!("AU"), true, "Country whose age ratings are shown, for example AU or US. Falls back to US."),
        d("anilist", "Use AniList for anime", "library", Ty::Bool, json!(false), true, "Match anime titles and absolute episode numbers with AniList."),
        Def { min: Some(1.0), max: Some(3650.0), ..d("token_days", "Sign-in lasts (days)", "general", Ty::Int, json!(90), true, "How long a sign-in token stays valid. Existing tokens keep the lifetime they were issued with.") },
        d("network_discovery", "Let apps find this server on your network", "general", Ty::Bool, json!(true), true, "Tachyon apps on your network list this server by name on their first screen, so nobody types an address. Uses mDNS (_tachyon._tcp) and a UDP probe on port 7391 (for networks that block mDNS). Only the server's name, id and port are shared."),
        d("jellyfin_discovery", "Answer Jellyfin app discovery", "general", Ty::Bool, json!(true), true, "Let Jellyfin apps on your network find this server automatically (UDP 7359)."),
        d("jellyfin_public_url", "Address announced to Jellyfin apps", "general", Ty::String, json!(""), true, "Use this instead of the network address when apps connect through a reverse proxy. Leave empty to announce the local address."),
        d("remote_access_enabled", "Remote access", "remote", Ty::Bool, json!(false), false, "Record that the server is reachable from outside your network."),
        d("canary_enabled", "Health checks", "health", Ty::Bool, json!(true), false, "Every few minutes play a movie and an episode, tune each live TV tuner and time the main pages, so you find problems before your viewers do. See the Health page."),
        Def { min: Some(1.0), max: Some(1440.0), ..d("canary_interval_minutes", "Health check every (minutes)", "health", Ty::Int, json!(15), false, "Minutes between health checks. Each one reads a few hundred kilobytes from your sources, so keep it modest.") },
        d("public_url", "Public URL", "remote", Ty::String, json!(""), false, "Where friends reach this server, for example https://tachyon.example.com. Used in invite links."),
        // Read from tachyon.toml when the server starts; saved here they are written back to the file.
        d("ffmpeg_path", "ffmpeg program", "playback", Ty::String, json!("ffmpeg"), true, "The name of ffmpeg on the PATH, or a full path to it. Used for every transcode, probe and preview."),
        d("ffprobe_path", "ffprobe program", "playback", Ty::String, json!(""), true, "The name or full path of ffprobe. Empty: the one next to ffmpeg, else on the PATH."),
        Def { options: &["none", "vaapi", "qsv", "nvenc"], ..d("hwaccel", "Hardware encoder at start", "playback", Ty::Select, json!("none"), true, "The video encoder the server starts with: none (software), vaapi, qsv or nvenc.") },
        d("hwaccel_device", "Hardware encoder device", "playback", Ty::String, json!(""), true, "The render node for vaapi or qsv (for example /dev/dri/renderD128), or the GPU number for nvenc. Empty: the default."),
        Def { min: Some(1.0), max: Some(64.0), ..d("max_transcodes", "Video re-encodes at once (at start)", "playback", Ty::Int, json!(4), true, "Video re-encodes this server runs at once. A remux is not counted.") },
        d("prefer_workers", "Give transcodes to workers first", "playback", Ty::Bool, json!(true), true, "Hand a transcode to a remote worker whenever one has a free slot. Off: only once this server's own slots are full."),
        Def { min: Some(3.0), max: Some(3600.0), ..d("worker_dead_secs", "Worker counts as gone after (seconds)", "playback", Ty::Int, json!(15), true, "A remote worker silent for this long is treated as dead and its jobs run on this server.") },
        Def { min: Some(3.0), max: Some(3600.0), ..d("worker_stall_secs", "Take a stuck worker job back after (seconds)", "playback", Ty::Int, json!(15), true, "A worker job that sends no video piece for this long is taken back.") },
        d("worker_key", "Remote transcode worker key", "general", Ty::Secret, json!(""), true, "The secret that `tachyon worker` programs on other machines sign in with. Setting it turns remote workers on; empty turns them off."),
        d("ingest_key", "File events key", "general", Ty::Secret, json!(""), true, "The shared secret other machines (such as SchroDrive) send with file events to this server. Events from this machine need none."),
        d("trusted_proxies", "Trusted reverse proxies", "general", Ty::List, json!(["127.0.0.0/8", "::1/128"]), true, "Addresses or ranges of reverse proxies whose X-Forwarded-For is believed, one per line. An empty list trusts none."),
        d("plex_url", "Plex server to migrate from", "library", Ty::String, json!(""), true, "The address of the Plex server that `tachyon metadata plex-import` reads. Empty: none."),
        d("plex_token", "Plex token", "keys", Ty::Secret, json!(""), true, "The token for the Plex server above."),
        Def { min: Some(160.0), max: Some(7680.0), ..d("channels_width", "Built-in channels: picture width", "livetv", Ty::Int, json!(1280), true, "Every built-in channel is converted to this width.") },
        Def { min: Some(90.0), max: Some(4320.0), ..d("channels_height", "Built-in channels: picture height", "livetv", Ty::Int, json!(720), true, "Every built-in channel is converted to this height.") },
        Def { min: Some(1.0), max: Some(120.0), ..d("channels_fps", "Built-in channels: frames per second", "livetv", Ty::Int, json!(25), true, "Every built-in channel is converted to this frame rate.") },
        d("channels_copy", "Built-in channels: copy matching video", "livetv", Ty::Bool, json!(true), true, "A programme whose video already matches the channel's picture is copied instead of re-encoded."),
        Def { options: &["change", "hourly", "daily", "weekly"], ..d("config_backup_cadence", "Back up tachyon.toml at most", "configbackup", Ty::Select, json!("daily"), false, "Before a change is written to tachyon.toml its previous version is kept: on every change, or at most once an hour, a day or a week.") },
        Def { min: Some(1.0), max: Some(3650.0), ..d("config_backup_keep", "Keep tachyon.toml backups for", "configbackup", Ty::Int, json!(30), false, "How long old copies are kept, in the unit below. The newest copy is always kept.") },
        Def { options: &["days", "weeks", "months"], ..d("config_backup_keep_unit", "Keep them for (unit)", "configbackup", Ty::Select, json!("days"), false, "Days, weeks or months (a month is 30 days).") },
        d("tmdb_api_key", "TMDB API key", "keys", Ty::Secret, json!(""), true, "Posters, summaries, cast, seasons and episodes, and the TMDB score. A v3 key or a v4 read token from themoviedb.org › Settings › API. Checked with TMDB when saved."),
        d("omdb_api_key", "OMDb API key", "keys", Ty::Secret, json!(""), true, "Rotten Tomatoes, IMDb and Metacritic scores. A free key from omdbapi.com (1,000 lookups a day). Checked with OMDb when saved."),
        d("fanart_api_key", "fanart.tv API key", "keys", Ty::Secret, json!(""), true, "Clear logos, clear art and banners. A personal key from fanart.tv."),
    ]
}

/// The keys of the settings that are secrets (never sent back to the panel).
pub fn secret_settings() -> Vec<&'static str> {
    defs()
        .into_iter()
        .filter(|d| d.ty == Ty::Secret)
        .map(|d| d.key)
        .collect()
}

/// "…3f9a": enough to tell two keys apart, nothing to use.
#[allow(dead_code)]
fn key_hint(v: &Value) -> Option<String> {
    let s = v.as_str()?.trim();
    (s.chars().count() >= 8).then(|| {
        format!(
            "\u{2026}{}",
            s.chars()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>()
        )
    })
}

/// Ask the service whether a key works: Err when it says no, Ok(false) when it couldn't be asked.
pub(crate) async fn check_key(key: &str, value: &str) -> Result<bool, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    match key {
        "tmdb_api_key" => {
            let req = client.get("https://api.themoviedb.org/3/configuration");
            let req = if value.len() > 60 { req.bearer_auth(value) } else { req.query(&[("api_key", value)]) };
            match req.send().await {
                Ok(r) if r.status().as_u16() == 401 => Err("was rejected by TMDB".into()),
                Ok(r) => Ok(r.status().is_success()),
                Err(_) => Ok(false),
            }
        }
        "omdb_api_key" => match client.get("https://www.omdbapi.com/").query(&[("apikey", value), ("i", "tt0111161")]).send().await {
            Ok(r) if r.status().as_u16() == 401 => Err("was rejected by OMDb (check the key, and that you clicked the link in OMDb's email)".into()),
            Ok(r) => Ok(r.status().is_success()),
            Err(_) => Ok(false),
        },
        _ => Ok(false),
    }
}

pub(crate) fn validate_setting(d: &Def, v: &Value) -> Result<Value, String> {
    // a blank number: "automatic" for the settings that allow it
    if d.nullable && (v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty())) {
        return Ok(Value::Null);
    }
    match d.ty {
        Ty::String => {
            let s = v.as_str().ok_or("must be text")?.trim();
            if s.chars().count() > 200 {
                return Err("must be at most 200 characters".into());
            }
            if d.key == "server_name" && s.is_empty() {
                return Err("must not be empty".into());
            }
            if d.key == "metadata_country"
                && !s.is_empty()
                && !(s.len() == 2 && s.chars().all(|c| c.is_ascii_alphabetic()))
            {
                return Err("must be a two-letter country code, for example AU".into());
            }
            if (d.key == "metadata_language" || d.key == "ffmpeg_path") && s.is_empty() {
                return Err("must not be empty".into());
            }
            if d.key == "plex_url"
                && !s.is_empty()
                && !(s.starts_with("http://") || s.starts_with("https://"))
            {
                return Err("must start with http:// or https://".into());
            }
            if (d.key == "public_url" || d.key == "jellyfin_public_url")
                && !s.is_empty()
                && !(s.starts_with("http://") || s.starts_with("https://"))
            {
                return Err("must start with http:// or https://".into());
            }
            Ok(json!(s))
        }
        Ty::Bool => v
            .as_bool()
            .map(Value::Bool)
            .ok_or_else(|| "must be true or false".into()),
        Ty::Int | Ty::Number => {
            let n = v.as_f64().ok_or("must be a number")?;
            if !n.is_finite() {
                return Err("must be a number".into());
            }
            if d.ty == Ty::Int && n.fract() != 0.0 {
                return Err("must be a whole number".into());
            }
            if d.min.is_some_and(|m| n < m) || d.max.is_some_and(|m| n > m) {
                return Err(format!(
                    "must be between {} and {}",
                    d.min.unwrap_or(f64::MIN),
                    d.max.unwrap_or(f64::MAX)
                ));
            }
            Ok(if d.ty == Ty::Int {
                json!(n as i64)
            } else {
                json!(n)
            })
        }
        Ty::Select => {
            let s = v.as_str().ok_or("must be text")?;
            if d.options.contains(&s) {
                Ok(json!(s))
            } else {
                Err(format!("must be one of {}", d.options.join(", ")))
            }
        }
        Ty::List => {
            let items = v.as_array().ok_or("must be a list")?;
            let mut out = Vec::new();
            for i in items {
                let s = i.as_str().ok_or("must be a list of text values")?.trim();
                if !s.is_empty() {
                    out.push(s.to_owned());
                }
            }
            if out.len() > 100 {
                return Err("must have at most 100 entries".into());
            }
            if d.key == "trusted_proxies" {
                crate::remote::parse_proxies(Some(&out))
                    .map_err(|e| format!("has an entry that is not an address or range ({e})"))?;
            }
            Ok(json!(out))
        }
        Ty::Secret => {
            let s = v.as_str().ok_or("must be text")?.trim();
            if s.len() > 400 || s.chars().any(char::is_whitespace) {
                return Err("does not look like an API key".into());
            }
            Ok(json!(s))
        }
    }
}

/// Every runtime setting that has been saved (applied over the config file at start).
pub async fn saved_settings(catalog: &Catalog) -> std::collections::BTreeMap<String, Value> {
    let rows: Vec<(String, Value)> = sqlx::query_as("SELECT key, value FROM settings")
        .fetch_all(catalog.pool())
        .await
        .unwrap_or_default();
    rows.into_iter().collect()
}

/// A runtime setting from the `settings` table, if it has been saved.
pub async fn saved_setting(catalog: &Catalog, key: &str) -> Option<Value> {
    sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(key)
        .fetch_optional(catalog.pool())
        .await
        .ok()
        .flatten()
}

/// A runtime setting, falling back to its default.
pub async fn setting(catalog: &Catalog, key: &str) -> Value {
    match saved_setting(catalog, key).await {
        Some(v) => v,
        None => defs()
            .into_iter()
            .find(|d| d.key == key)
            .map(|d| d.default)
            .unwrap_or(Value::Null),
    }
}

// ---- router -------------------------------------------------------------------------------

pub fn router() -> Router<ApiState> {
    Router::new()
        .merge(crate::stopstream::admin_router())
        .route("/dashboard", get(dashboard))
        .route("/sessions", get(sessions))
        .route("/activity/history", get(history))
        .route("/activity/stats", get(stats))
        .route("/libraries", get(libraries).post(create_library))
        .route("/libraries/refresh", post(refresh_libraries))
        .route("/libraries/suggestions", get(library_suggestions))
        .route(
            "/libraries/:id",
            axum::routing::put(update_library).delete(delete_library),
        )
        .route("/sources", get(sources))
        .route("/sources/sync", post(sync_sources))
        .route("/sources/:name/test", post(test_source))
        .route("/sources/:name/sync", post(sync_one))
        .route("/sync", get(sync_jobs))
        .route("/users", get(users).post(create_user))
        .route(
            "/users/:id",
            axum::routing::patch(update_user).delete(delete_user),
        )
        .route("/users/:id/password", post(reset_password))
        .route("/users/:id/profiles", post(create_profile))
        .route(
            "/profiles/:id",
            axum::routing::patch(rename_profile).delete(delete_profile),
        )
        .route("/invites", get(invites).post(create_invite))
        .route("/invites/:code", delete(delete_invite))
        .merge(crate::serversettings::admin_router())
        .route("/workers", get(workers))
        .route("/tasks", get(tasks))
        .route("/tasks/:id/run", post(run_task))
        .route("/logs", get(logs))
        .route("/logs/stream", get(log_stream))
        .route("/about", get(about))
        .merge(crate::collections::admin_router())
        .merge(crate::automation::admin_router())
        .merge(crate::livetv::admin_router())
        .merge(crate::channels::admin_router())
        .merge(crate::ai::admin_router())
        .merge(crate::course_ai::admin_router())
        .merge(crate::library_suggest::admin_router())
        .merge(crate::requests::admin_router())
        .merge(crate::playlist_import::admin_router())
        .merge(crate::notify::admin_router())
        .merge(crate::updatepoll::admin_router())
        .merge(crate::languages::admin_router())
        .merge(crate::langhide::admin_router())
        .merge(crate::trakt::admin_router())
        .merge(crate::plexsync::admin_router())
        .merge(crate::youtube::admin_router())
        .merge(crate::charts::admin_router())
        .merge(crate::opensubs::admin_router())
        .merge(crate::versions::admin_router())
        .merge(crate::torrents::admin_router())
        .merge(crate::indexers::admin_router())
        .merge(crate::copy::admin_router())
        .merge(crate::edit::admin_router())
        .merge(crate::ops::admin_router())
        .merge(crate::backup::admin_router())
        .merge(crate::canary::admin_router())
        .merge(crate::playback_errors::admin_router())
        .merge(crate::accounts::admin_router())
}

/// The public invite routes, mounted at `/auth/invite/:code` by the main router.
pub fn invite_router() -> Router<ApiState> {
    Router::new().route("/auth/invite/:code", get(invite_info).post(invite_signup))
}

fn parse_id(s: &str, what: &'static str) -> Result<i64, ApiError> {
    s.parse().map_err(|_| ApiError::not_found(what))
}

// ---- dashboard ----------------------------------------------------------------------------

async fn library_summary(st: &ApiState) -> Result<Value, ApiError> {
    if let Some((at, v)) = st.admin.cache.lock().expect("admin cache").as_ref() {
        if at.elapsed() < Duration::from_secs(20) {
            return Ok(v.clone());
        }
    }
    let pool = st.catalog.pool();
    let libs = aq::libraries(pool).await?;
    let stats = aq::library_stats(pool).await?;
    let of = |id: Option<i64>| {
        stats
            .iter()
            .find(|s| s.0 == id)
            .map(|s| (s.1, s.2, s.3))
            .unwrap_or((0, 0, 0))
    };
    let rows: Vec<Value> = libs
        .iter()
        .map(|l| {
            let (t, f, b) = of(Some(l.id));
            json!({ "id": l.id.to_string(), "name": l.name, "kind": l.kind, "titles": t, "files": f, "bytes": b })
        })
        .collect();
    let (ut, uf, ub) = of(None);
    // Copies of files a library already holds through another source are not "in no library".
    let (cf, cb) = crate::library_suggest::copies_known(st);
    let (uf, ub) = ((uf - cf).max(0), (ub - cb).max(0));
    let ut = if uf == 0 { 0 } else { ut };
    let v = json!({
        "libraries": rows,
        "unassigned": { "titles": ut, "files": uf, "bytes": ub },
        "totals": { "titles": stats.iter().map(|s| s.1).sum::<i64>(), "files": stats.iter().map(|s| s.2).sum::<i64>(), "bytes": stats.iter().map(|s| s.3).sum::<i64>() },
    });
    *st.admin.cache.lock().expect("admin cache") = Some((Instant::now(), v.clone()));
    Ok(v)
}

async fn source_rows(st: &ApiState) -> Result<Vec<Value>, ApiError> {
    let rows = aq::sources(st.catalog.pool()).await?;
    let overrides = crate::ops::source_overrides(&st.catalog).await;
    let web: Vec<Value> = saved_setting(&st.catalog, crate::ops::EXTRA_SOURCES)
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    Ok(rows
        .into_iter()
        .map(|r| {
            let info = st.admin.hooks.source_info(&r.name);
            let entry = web.iter().find(|s| s.get("name").and_then(Value::as_str) == Some(&r.name));
            // The config file's values (for a web source, what it was added with), then the overrides.
            let file = match (&info, entry) {
                (Some(i), _) => i.file_tuning.clone(),
                (None, Some(e)) => crate::ops::SourceTuning::from_stored(e),
                (None, None) => Default::default(),
            };
            let over = overrides.get(&r.name).cloned().unwrap_or(Value::Null);
            let over_t = crate::ops::SourceTuning::from_stored(&over);
            let now = file.over(&over_t);
            let field = |f: Value, d: Value, o: Value| json!({ "value": f, "default": d, "overridden": !o.is_null() });
            let tuning = json!({
                "maxConnections": field(json!(now.max_connections.unwrap_or(16)), json!(file.max_connections.unwrap_or(16)), json!(over_t.max_connections)),
                "requestsPerMinute": field(json!(now.requests_per_minute), json!(file.requests_per_minute), json!(over_t.requests_per_minute)),
                "startChunkSeconds": field(json!(now.start_chunk_seconds), json!(file.start_chunk_seconds), json!(over_t.start_chunk_seconds)),
                "slowMs": field(json!(now.slow_ms), json!(file.slow_ms), json!(over_t.slow_ms)),
                "linkCacheSecs": field(json!(now.link_cache_secs), json!(file.link_cache_secs), json!(over_t.link_cache_secs)),
            });
            let in_use = info.as_ref().map(|i| {
                let mut c = json!({ "inUse": i.connections_in_use, "max": i.max_connections });
                if !i.readahead.is_empty() {
                    c["readahead"] = json!(i.readahead);
                }
                c
            });
            // Only a whitelist of the stored config: it is a catalog row, but never trust it with secrets.
            let base_url = info.as_ref().and_then(|i| i.base_url.clone()).or_else(|| r.config.get("base_url").and_then(Value::as_str).map(redact_url));
            let root = info.as_ref().and_then(|i| i.root.clone()).or_else(|| r.config.get("root").and_then(Value::as_str).map(str::to_owned));
            json!({
                "id": r.id.to_string(), "name": r.name, "kind": r.kind, "health": r.health,
                "latencyP50Ms": r.p50, "latencyP95Ms": r.p95, "checkedAt": r.updated_at,
                "files": r.files, "bytes": r.bytes,
                "baseUrl": base_url, "root": root,
                "hasAuth": info.as_ref().map(|i| i.has_auth).unwrap_or(false) || entry.is_some_and(|e| e.get("user").is_some() || e.get("password").is_some()),
                "maxConnections": info.as_ref().map(|i| i.max_connections),
                "startChunkSeconds": info.as_ref().and_then(|i| i.start_chunk_seconds),
                "learnedRequestsPerMinute": info.as_ref().and_then(|i| i.learned_requests_per_minute),
                "connections": in_use,
                "tuning": tuning,
                // Address and sign-in can be edited here only for sources added in the web app.
                "webAdded": entry.is_some(),
                "user": entry.and_then(|e| e.get("user")).and_then(Value::as_str),
                "restartPending": restart_pending(info.as_ref(), &now),
            })
        })
        .collect())
}

/// Whether the running connection limit differs from what is saved (it needs a restart).
fn restart_pending(info: Option<&SourceInfo>, now: &crate::ops::SourceTuning) -> bool {
    info.is_some_and(|i| now.max_connections.is_some_and(|n| n != i.max_connections))
}

/// A URL without user info, query or fragment (they may carry credentials or tokens).
pub fn redact_url(u: &str) -> String {
    let (scheme, rest) = u
        .split_once("://")
        .map(|(s, r)| (format!("{s}://"), r))
        .unwrap_or((String::new(), u));
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let rest = match rest.split_once('/') {
        Some((host, path)) => format!("{}/{}", host.rsplit('@').next().unwrap_or(host), path),
        None => rest.rsplit('@').next().unwrap_or(rest).to_owned(),
    };
    format!("{scheme}{rest}")
}

async fn dashboard(State(st): State<ApiState>, _d: DiagAuthed) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let cache_dir = st.admin.hooks.cache_dir();
    let cd = cache_dir.clone();
    let system = tokio::task::spawn_blocking(move || crate::sysinfo::read(cd.as_deref()))
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))?;
    let libs = library_summary(&st).await?;
    let (cache_entries, cache_bytes) = aq::cache_totals(pool).await?;
    let sessions = st.live_sessions();
    let server_name = setting(&st.catalog, "server_name").await;
    let recent_plays: Vec<Value> = aq::history(pool, "", None, 8, 0)
        .await?
        .iter()
        .map(history_json)
        .collect();
    Ok(Json(json!({
        "server": {
            "name": server_name,
            "version": env!("CARGO_PKG_VERSION"),
            "uptimeSecs": st.admin.started.elapsed().as_secs(),
            "startedAt": st.admin.started_at,
            "listen": st.admin.hooks.listen(),
        },
        "system": system,
        "cache": { "entries": cache_entries, "bytes": cache_bytes, "dir": cache_dir.map(|p| p.display().to_string()) },
        "libraries": libs["libraries"],
        "unassigned": libs["unassigned"],
        "totals": libs["totals"],
        "indexer": st.admin.hooks.indexer_stats(),
        "sources": source_rows(&st).await?,
        "nowPlaying": sessions,
        "recentPlays": recent_plays,
        "recentAdditions": aq::recent_additions(pool, 10).await?,
    })))
}

/// Remote transcode workers: capabilities, slots in use, last heartbeat.
async fn workers(State(st): State<ApiState>, _a: AdminAuthed) -> Json<Value> {
    let hub = st.hooks.playback().and_then(|p| p.workers().cloned());
    Json(json!({ "enabled": hub.is_some(), "workers": hub.map(|h| h.list()).unwrap_or_default() }))
}

async fn sessions(State(st): State<ApiState>, _d: DiagAuthed) -> Json<Value> {
    Json(json!({ "sessions": st.live_sessions() }))
}

// ---- activity -----------------------------------------------------------------------------

/// The latest plays of one account (by its name), as the activity history shows them.
pub(crate) async fn history_of(
    pool: &sqlx::PgPool,
    user: &str,
    limit: i64,
) -> Result<Vec<Value>, ApiError> {
    Ok(aq::history(pool, "", Some(user), limit, 0)
        .await?
        .iter()
        .map(history_json)
        .collect())
}

fn history_json(h: &aq::HistoryRow) -> Value {
    json!({
        "id": h.id.to_string(), "user": h.user, "profile": h.profile, "title": h.title, "group": h.group, "kind": h.kind,
        "startedAt": h.started_at, "endedAt": h.ended_at, "positionMs": h.position_ms, "durationMs": h.duration_ms,
        "watchedSecs": h.ended_at.map(|e| (e - h.started_at).num_seconds().max(0)),
        "client": h.client, "ip": h.ip, "method": h.method,
    })
}

#[derive(Deserialize)]
struct HistoryQuery {
    q: Option<String>,
    user: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

async fn history(
    State(st): State<ApiState>,
    _d: DiagAuthed,
    Query(q): Query<HistoryQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let offset: i64 = match q.cursor.as_deref() {
        None | Some("") => 0,
        Some(c) => c.parse().map_err(|_| ApiError::bad_request("bad cursor"))?,
    };
    let mut rows = aq::history(
        st.catalog.pool(),
        q.q.as_deref().unwrap_or("").trim(),
        q.user.as_deref().filter(|u| !u.is_empty()),
        limit + 1,
        offset,
    )
    .await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    Ok(Json(
        json!({ "items": rows.iter().map(history_json).collect::<Vec<_>>(), "nextCursor": more.then(|| (offset + limit).to_string()) }),
    ))
}

#[derive(Deserialize)]
struct StatsQuery {
    days: Option<i32>,
}

async fn stats(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<StatsQuery>,
) -> Result<Json<Value>, ApiError> {
    let days = q.days.unwrap_or(30).clamp(1, 365);
    let s = aq::stats(st.catalog.pool(), days).await?;
    // One entry per day, zero-filled.
    let today = Utc::now().date_naive();
    let per_day: Vec<Value> = (0..days)
        .rev()
        .map(|i| {
            let d = today - chrono::Duration::days(i as i64);
            let (plays, minutes) = s
                .per_day
                .iter()
                .find(|x| x.0 == d)
                .map(|x| (x.1, x.2))
                .unwrap_or((0, 0.0));
            json!({ "day": d.to_string(), "plays": plays, "minutes": minutes.round() })
        })
        .collect();
    Ok(Json(json!({
        "days": days,
        "totals": { "plays": s.plays, "minutes": s.minutes.round(), "users": s.users },
        "perDay": per_day,
        "topTitles": s.top_titles.iter().map(|t| json!({ "title": t.0, "kind": t.1, "plays": t.2, "users": t.3 })).collect::<Vec<_>>(),
        "perUser": s.per_user.iter().map(|u| json!({ "user": u.0, "plays": u.1, "minutes": u.2.round(), "lastPlayed": u.3 })).collect::<Vec<_>>(),
        "byClient": s.by_client.iter().map(|c| json!({ "client": c.0, "plays": c.1 })).collect::<Vec<_>>(),
        "byMethod": s.by_method.iter().map(|c| json!({ "method": c.0, "plays": c.1 })).collect::<Vec<_>>(),
    })))
}

// ---- libraries ----------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct RuleIn {
    pub(crate) sources: Vec<String>,
    pub(crate) path_prefixes: Vec<String>,
    pub(crate) exclude_prefixes: Vec<String>,
    pub(crate) all: bool,
}

/// A rule in the API's shape (`rules_out`) back as input.
pub(crate) fn rule_in_of(v: Value) -> RuleIn {
    serde_json::from_value(v).unwrap_or_default()
}

/// Forget the cached dashboard numbers (after libraries or their files changed).
pub(crate) fn clear_cache(st: &ApiState) {
    *st.admin.cache.lock().expect("admin cache") = None;
}

#[derive(Debug, Deserialize)]
pub(crate) struct LibraryIn {
    pub(crate) name: String,
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) rules: Vec<RuleIn>,
}

const LIBRARY_KINDS: [&str; 8] = [
    "movies", "shows", "anime", "mixed", "music", "photos", "books", "courses",
];

fn clean_list(v: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in v {
        let s = s.trim().trim_matches('/').trim().to_owned();
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// Validates a library body and returns (name, kind, stored rules json).
pub(crate) async fn check_library(
    pool: &sqlx::PgPool,
    b: LibraryIn,
) -> Result<(String, String, Value), ApiError> {
    let name = b.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ApiError::bad_request(
            "name is required (80 characters at most)",
        ));
    }
    if !LIBRARY_KINDS.contains(&b.kind.as_str()) {
        return Err(ApiError::bad_request(
            "kind must be movies, shows, anime, mixed, music, photos, books or courses",
        ));
    }
    if b.rules.is_empty() {
        return Err(ApiError::bad_request("add at least one rule"));
    }
    let known = aq::source_names(pool).await?;
    let mut rules = Vec::new();
    for (i, r) in b.rules.iter().enumerate() {
        let (sources, prefixes, excludes) = (
            clean_list(&r.sources),
            clean_list(&r.path_prefixes),
            clean_list(&r.exclude_prefixes),
        );
        if sources.is_empty() && prefixes.is_empty() && !r.all {
            return Err(ApiError::bad_request(&format!(
                "rule {}: pick a source or a path prefix (a rule with neither matches nothing)",
                i + 1
            )));
        }
        if let Some(s) = sources.iter().find(|s| !known.contains(s)) {
            return Err(ApiError::bad_request(&format!(
                "rule {}: no source named {s}",
                i + 1
            )));
        }
        let mut m = Map::new();
        if !sources.is_empty() {
            m.insert("sources".into(), json!(sources));
        }
        if !prefixes.is_empty() {
            m.insert("path_prefixes".into(), json!(prefixes));
        }
        if !excludes.is_empty() {
            m.insert("exclude_prefixes".into(), json!(excludes));
        }
        if r.all {
            m.insert("all".into(), json!(true));
        }
        rules.push(Value::Object(m));
    }
    Ok((name, b.kind, json!({ "rules": rules })))
}

/// The rules of a stored library as the API shows them (camelCase), from either stored form.
pub(crate) fn rules_out(stored: &Value) -> Vec<Value> {
    let list = |v: Option<&Value>| -> Vec<String> {
        match v {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        }
    };
    let one = |r: &Value| {
        json!({
            "sources": list(r.get("sources").or_else(|| r.get("source"))),
            "pathPrefixes": list(r.get("path_prefixes").or_else(|| r.get("path_prefix"))),
            "excludePrefixes": list(r.get("exclude_prefixes")),
            "all": r.get("all").and_then(Value::as_bool).unwrap_or(false),
        })
    };
    match stored.get("rules").and_then(Value::as_array) {
        Some(a) => a.iter().map(one).collect(),
        None => vec![one(stored)],
    }
}

/// Folder names that mean "courses" (matched in the first two path segments, any case).
const COURSE_FOLDERS: [&str; 10] = [
    "edu",
    "education",
    "course",
    "courses",
    "tutorial",
    "tutorials",
    "training",
    "learning",
    "elearning",
    "udemy",
];

/// Libraries worth adding, from what is on the sources: today the folders that hold courses
/// (`misc/edu`), unless a courses library already covers them. `currentLibrary` is where those
/// files are filed now (libraries are tried in order, so a broader library listed first keeps
/// them: the setup screen says to exclude the folder there).
async fn library_suggestions(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let names: Vec<&str> = COURSE_FOLDERS.to_vec();
    let rows: Vec<(String, String, i64, i64, Option<String>)> = sqlx::query_as(
        "WITH f AS (
             SELECT s.name AS source, f.size, f.title_id,
                    CASE WHEN lower(split_part(f.path, '/', 1)) = ANY($1) AND strpos(f.path, '/') > 0 THEN split_part(f.path, '/', 1)
                         WHEN lower(split_part(f.path, '/', 2)) = ANY($1) AND split_part(f.path, '/', 3) <> '' THEN split_part(f.path, '/', 1) || '/' || split_part(f.path, '/', 2)
                    END AS prefix
             FROM files f JOIN sources s ON s.id = f.source_id WHERE f.state = 'available'
         )
         SELECT f.source, f.prefix, count(*), coalesce(sum(f.size), 0)::bigint,
                (SELECT l.name FROM libraries l WHERE l.id = mode() WITHIN GROUP (ORDER BY coalesce(t.library_id, se.library_id, sh.library_id)))
         FROM f
         LEFT JOIN titles t ON t.id = f.title_id
         LEFT JOIN titles se ON se.id = t.parent_id
         LEFT JOIN titles sh ON sh.id = se.parent_id
         WHERE f.prefix IS NOT NULL
         GROUP BY f.source, f.prefix ORDER BY count(*) DESC",
    )
    .bind(&names)
    .fetch_all(pool)
    .await?;
    let libs = aq::libraries(pool).await?;
    let covered = |source: &str, prefix: &str| -> bool {
        libs.iter().filter(|l| l.kind == "courses").any(|l| {
            rules_out(&l.rules).iter().any(|r| {
                let list = |k: &str| -> Vec<String> {
                    r[k].as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| {
                                    x.as_str().map(|s| s.trim_matches('/').to_lowercase())
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                };
                let (sources, prefixes) = (list("sources"), list("pathPrefixes"));
                let p = prefix.to_lowercase();
                (sources.is_empty() || sources.iter().any(|s| s.eq_ignore_ascii_case(source)))
                    && (r["all"].as_bool() == Some(true)
                        || (!sources.is_empty() || !prefixes.is_empty())
                            && (prefixes.is_empty()
                                || prefixes
                                    .iter()
                                    .any(|x| p == *x || p.starts_with(&format!("{x}/")))))
            })
        })
    };
    let out: Vec<Value> = rows
        .into_iter()
        .filter(|(source, prefix, ..)| !covered(source, prefix))
        .map(|(source, prefix, files, bytes, current)| {
            json!({
                "kind": "courses", "name": "Courses", "source": source, "pathPrefix": prefix,
                "files": files, "bytes": bytes, "currentLibrary": current,
                "rules": [{ "sources": [source], "pathPrefixes": [prefix], "excludePrefixes": [], "all": false }],
            })
        })
        .collect();
    Ok(Json(json!({ "suggestions": out })))
}

async fn libraries(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let libs = aq::libraries(pool).await?;
    let stats = aq::library_stats(pool).await?;
    let out: Vec<Value> = libs
        .iter()
        .map(|l| {
            let (t, f, b) = stats.iter().find(|s| s.0 == Some(l.id)).map(|s| (s.1, s.2, s.3)).unwrap_or((0, 0, 0));
            json!({ "id": l.id.to_string(), "name": l.name, "kind": l.kind, "rules": rules_out(&l.rules), "titles": t, "files": f, "bytes": b, "createdAt": l.created_at })
        })
        .collect();
    let unassigned = stats
        .iter()
        .find(|s| s.0.is_none())
        .map(|s| json!({ "titles": s.1, "files": s.2, "bytes": s.3 }));
    Ok(Json(
        json!({ "libraries": out, "unassigned": unassigned, "sources": aq::source_names(pool).await? }),
    ))
}

async fn create_library(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<LibraryIn>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (name, kind, rules) = check_library(st.catalog.pool(), b).await?;
    let id = aq::insert_library(st.catalog.pool(), &name, &kind, &rules).await?;
    st.admin.hooks.reload_libraries().await;
    *st.admin.cache.lock().expect("admin cache") = None;
    Ok((
        StatusCode::CREATED,
        Json(
            json!({ "id": id.to_string(), "name": name, "kind": kind, "rules": rules_out(&rules) }),
        ),
    ))
}

async fn update_library(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
    Json(b): Json<LibraryIn>,
) -> Result<Json<Value>, ApiError> {
    let id = parse_id(&id, "no such library")?;
    let (name, kind, rules) = check_library(st.catalog.pool(), b).await?;
    if !aq::update_library(st.catalog.pool(), id, &name, &kind, &rules).await? {
        return Err(ApiError::not_found("no such library"));
    }
    st.admin.hooks.reload_libraries().await;
    *st.admin.cache.lock().expect("admin cache") = None;
    Ok(Json(
        json!({ "id": id.to_string(), "name": name, "kind": kind, "rules": rules_out(&rules) }),
    ))
}

async fn delete_library(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&id, "no such library")?;
    if !aq::delete_library(st.catalog.pool(), id).await? {
        return Err(ApiError::not_found("no such library"));
    }
    st.admin.hooks.reload_libraries().await;
    *st.admin.cache.lock().expect("admin cache") = None;
    Ok(StatusCode::NO_CONTENT)
}

async fn refresh_libraries(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let r = st
        .admin
        .hooks
        .refresh_libraries()
        .await
        .map_err(|e| ApiError::internal(&e))?;
    *st.admin.cache.lock().expect("admin cache") = None;
    Ok(Json(r))
}

// ---- sources ------------------------------------------------------------------------------

async fn sources(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "sources": source_rows(&st).await?, "jobs": st.admin.hooks.sync_jobs() }),
    ))
}

/// Records a probe result in the catalog (health and latency) and returns it.
pub async fn record_probe(
    pool: &sqlx::PgPool,
    name: &str,
    p: &ProbeResult,
) -> Result<(), ApiError> {
    aq::set_source_health(pool, name, &p.health, i32::try_from(p.latency_ms).ok()).await?;
    Ok(())
}

async fn test_source(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(name): Path<String>,
) -> Result<Json<ProbeResult>, ApiError> {
    if !aq::source_names(st.catalog.pool()).await?.contains(&name) {
        return Err(ApiError::not_found("no such source"));
    }
    let p = st.admin.hooks.probe_source(&name).await.ok_or_else(|| {
        ApiError::not_found("this server has no configured source with that name")
    })?;
    record_probe(st.catalog.pool(), &name, &p).await?;
    Ok(Json(p))
}

#[derive(Deserialize, Default)]
struct SyncBody {
    sources: Option<Vec<String>>,
}

async fn start_sync(st: &ApiState, sources: Option<Vec<String>>) -> Result<Json<Value>, ApiError> {
    if let Some(list) = &sources {
        let known = aq::source_names(st.catalog.pool()).await?;
        if let Some(bad) = list.iter().find(|s| !known.contains(s)) {
            return Err(ApiError::not_found(&format!("no source named {bad}")));
        }
    }
    let jobs = st
        .admin
        .hooks
        .start_sync(sources)
        .map_err(|e| ApiError::conflict(&e))?;
    Ok(Json(json!({ "jobs": jobs })))
}

async fn sync_sources(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    body: Option<Json<SyncBody>>,
) -> Result<Json<Value>, ApiError> {
    start_sync(&st, body.and_then(|b| b.0.sources)).await
}

async fn sync_one(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(name): Path<String>,
) -> Result<Json<Value>, ApiError> {
    start_sync(&st, Some(vec![name])).await
}

async fn sync_jobs(State(st): State<ApiState>, _a: AdminAuthed) -> Json<Value> {
    Json(json!({ "jobs": st.admin.hooks.sync_jobs() }))
}

// ---- users --------------------------------------------------------------------------------

fn user_json(u: &aq::UserRow) -> Value {
    let libs = allowed_libraries(&json!({ "libraries": u.permissions.get("libraries") }));
    json!({
        "id": u.id.to_string(),
        "name": u.name,
        "admin": is_admin(&u.permissions),
        "diagnostics": is_diagnostics(&u.permissions),
        "libraries": libs.map(|l| l.iter().map(i64::to_string).collect::<Vec<_>>()),
        "maxRating": u.permissions.get("maxRating"),
        "requests": crate::reqperm::editable(&u.permissions, &Default::default()),
        "createdAt": u.created_at,
        "lastPlayed": u.last_played,
        "playlistImportLimit": u.playlist_import_limit,
        "profiles": u.profiles.iter().map(|(id, name)| json!({ "id": id.to_string(), "name": name })).collect::<Vec<_>>(),
    })
}

async fn users(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let users = aq::users(st.catalog.pool()).await?;
    Ok(Json(
        json!({ "users": users.iter().map(user_json).collect::<Vec<_>>() }),
    ))
}

fn check_username(name: &str) -> Result<String, ApiError> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 64 {
        return Err(ApiError::bad_request(
            "username is required (64 characters at most)",
        ));
    }
    Ok(n.to_owned())
}

/// Library ids from a request (numbers or numeric strings), checked against the catalog.
async fn check_libraries(pool: &sqlx::PgPool, v: &Value) -> Result<Option<Vec<i64>>, ApiError> {
    if v.is_null() {
        return Ok(None);
    }
    let arr = v.as_array().ok_or_else(|| {
        ApiError::bad_request("libraries must be a list of library ids, or null for all")
    })?;
    let mut ids = Vec::new();
    for x in arr {
        let id = x
            .as_i64()
            .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
            .ok_or_else(|| ApiError::bad_request("libraries must be library ids"))?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let found = aq::existing_library_ids(pool, &ids).await?;
    if let Some(missing) = ids.iter().find(|i| !found.contains(i)) {
        return Err(ApiError::bad_request(&format!(
            "no library with id {missing}"
        )));
    }
    Ok(Some(ids))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewUser {
    name: String,
    /// Optional when an email is given: the person then signs in by email only.
    #[serde(default)]
    password: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    admin: bool,
    #[serde(default)]
    libraries: Value,
    max_rating: Option<String>,
}

async fn create_user(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<NewUser>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let pool = st.catalog.pool();
    let name = check_username(&b.name)?;
    let no_password =
        b.password.is_empty() && b.email.as_deref().is_some_and(|e| !e.trim().is_empty());
    if let Some(e) = b.email.as_deref().filter(|e| !e.trim().is_empty()) {
        crate::emailauth::normalise(e)?;
    }
    if !no_password {
        crate::accounts::check_password(&b.password, &name)?;
    }
    if aq::name_taken(pool, &name, None).await? {
        return Err(ApiError::conflict("that username is taken"));
    }
    let libs = check_libraries(pool, &b.libraries).await?;
    // '!' matches no password: the account signs in by email only
    let hash = if no_password {
        "!".to_owned()
    } else {
        crate::auth::hash_password(&b.password).map_err(|e| ApiError::internal(&e.to_string()))?
    };
    let perms = permissions_json(b.admin, libs.as_deref(), b.max_rating.as_deref());
    let (id, _) = aq::insert_user(pool, &name, &hash, &perms).await?;
    if let Some(e) = b.email.as_deref().filter(|e| !e.trim().is_empty()) {
        // the address counts once its link is opened; if the mail can't go (no public address yet) the
        // account is still made and the admin can add the email again
        if let Err(err) = crate::emailauth::ask_to_confirm(&st, id, e).await {
            tracing::warn!(error = ?err, "the new account's confirmation email was not sent");
        }
    }
    let u = aq::users(pool)
        .await?
        .into_iter()
        .find(|u| u.id == id)
        .ok_or_else(|| ApiError::internal("user vanished"))?;
    Ok((StatusCode::CREATED, Json(user_json(&u))))
}

async fn update_user(
    State(st): State<ApiState>,
    a: AdminAuthed,
    Path(id): Path<String>,
    Json(b): Json<Map<String, Value>>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let id = parse_id(&id, "no such user")?;
    let current = aq::permissions_of(pool, id)
        .await?
        .ok_or_else(|| ApiError::not_found("no such user"))?;
    let name = match b.get("name") {
        Some(v) => {
            let n = check_username(
                v.as_str()
                    .ok_or_else(|| ApiError::bad_request("name must be text"))?,
            )?;
            if aq::name_taken(pool, &n, Some(id)).await? {
                return Err(ApiError::conflict("that username is taken"));
            }
            Some(n)
        }
        None => None,
    };
    let admin = match b.get("admin") {
        Some(v) => v
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("admin must be true or false"))?,
        None => is_admin(&current),
    };
    if is_admin(&current) && !admin && (a.0.user == id || aq::admin_count(pool).await? <= 1) {
        return Err(ApiError::conflict(if a.0.user == id {
            "you cannot remove your own admin access"
        } else {
            "there must be at least one admin"
        }));
    }
    let libs = match b.get("libraries") {
        Some(v) => check_libraries(pool, v).await?,
        None => match current.get("libraries") {
            Some(Value::Array(_)) => Some(
                allowed_libraries(&json!({ "libraries": current.get("libraries") }))
                    .unwrap_or_default(),
            ),
            _ => None,
        },
    };
    let max_rating = match b.get("maxRating") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Null) => None,
        Some(_) => return Err(ApiError::bad_request("maxRating must be text or null")),
        None => current
            .get("maxRating")
            .and_then(Value::as_str)
            .map(str::to_owned),
    };
    let mut perms = permissions_json(admin, libs.as_deref(), max_rating.as_deref());
    crate::reqperm::carry(&mut perms, &current, &b)?;
    // The diagnostics account (for a support bot): reads the health pages and logs (keys taken
    // out), changes nothing. Never an admin as well.
    let diagnostics = match b.get("diagnostics") {
        Some(v) => v
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("diagnostics must be true or false"))?,
        None => is_diagnostics(&current),
    };
    if diagnostics && admin {
        return Err(ApiError::bad_request(
            "an admin can't also be the look-only diagnostics account",
        ));
    }
    if diagnostics {
        perms["diagnostics"] = json!(true);
        perms["readOnly"] = json!(true);
        // reads everyone's issue reports (changing them is still refused: read-only)
        if !perms["requests"].is_object() {
            perms["requests"] = json!({});
        }
        perms["requests"]["manageIssues"] = json!(true);
    }
    aq::update_user(pool, id, name.as_deref(), Some(&perms)).await?;
    let u = aq::users(pool)
        .await?
        .into_iter()
        .find(|u| u.id == id)
        .ok_or_else(|| ApiError::not_found("no such user"))?;
    Ok(Json(user_json(&u)))
}

#[derive(Deserialize)]
struct PasswordBody {
    password: String,
}

async fn reset_password(
    State(st): State<ApiState>,
    a: AdminAuthed,
    ci: ClientInfo,
    Path(id): Path<String>,
    Json(b): Json<PasswordBody>,
) -> Result<StatusCode, ApiError> {
    let pool = st.catalog.pool();
    let id = parse_id(&id, "no such user")?;
    let name: String = sqlx::query_scalar("SELECT name FROM users WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| ApiError::not_found("no such user"))?;
    crate::accounts::check_password(&b.password, &name)?;
    let hash =
        crate::auth::hash_password(&b.password).map_err(|e| ApiError::internal(&e.to_string()))?;
    if !aq::set_password(pool, id, &hash).await? {
        return Err(ApiError::not_found("no such user"));
    }
    sqlx::query("UPDATE users SET password_changed_at = now() WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    // Whoever had the old password is signed out (the admin's own session stays when it is theirs).
    if let Some(s) = st.tokens.sessions() {
        let keep = if a.0.user == id {
            a.0.session.clone()
        } else {
            None
        };
        s.revoke_user(id, keep.as_deref()).await?;
    }
    crate::accounts::log_event(
        pool,
        Some(id),
        Some(&name),
        "password_reset_by_admin",
        Some(&ci),
        Some(&format!("by user {}", a.0.user)),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_user(
    State(st): State<ApiState>,
    a: AdminAuthed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let pool = st.catalog.pool();
    let id = parse_id(&id, "no such user")?;
    let perms = aq::permissions_of(pool, id)
        .await?
        .ok_or_else(|| ApiError::not_found("no such user"))?;
    if a.0.user == id {
        return Err(ApiError::conflict("you cannot delete your own account"));
    }
    if is_admin(&perms) && aq::admin_count(pool).await? <= 1 {
        return Err(ApiError::conflict("there must be at least one admin"));
    }
    aq::delete_user(pool, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct NameBody {
    name: String,
}

fn check_profile_name(n: &str) -> Result<String, ApiError> {
    let n = n.trim();
    if n.is_empty() || n.chars().count() > 40 {
        return Err(ApiError::bad_request(
            "profile name is required (40 characters at most)",
        ));
    }
    Ok(n.to_owned())
}

async fn create_profile(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
    Json(b): Json<NameBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let pool = st.catalog.pool();
    let user = parse_id(&id, "no such user")?;
    if aq::permissions_of(pool, user).await?.is_none() {
        return Err(ApiError::not_found("no such user"));
    }
    let name = check_profile_name(&b.name)?;
    let pid = aq::insert_profile(pool, user, &name).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": pid.to_string(), "name": name })),
    ))
}

async fn rename_profile(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
    Json(b): Json<NameBody>,
) -> Result<Json<Value>, ApiError> {
    let name = check_profile_name(&b.name)?;
    let pid = parse_id(&id, "no such profile")?;
    if !aq::rename_profile(st.catalog.pool(), pid, &name).await? {
        return Err(ApiError::not_found("no such profile"));
    }
    Ok(Json(json!({ "id": pid.to_string(), "name": name })))
}

async fn delete_profile(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let pool = st.catalog.pool();
    let pid = parse_id(&id, "no such profile")?;
    let (_, count) = aq::profile_owner(pool, pid)
        .await?
        .ok_or_else(|| ApiError::not_found("no such profile"))?;
    if count <= 1 {
        return Err(ApiError::conflict("a user needs at least one profile"));
    }
    aq::delete_profile(pool, pid).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- invites ------------------------------------------------------------------------------

/// Where the invite landing page lives: the one place the server names it (the apps and the landing page
/// each have their own copy; see `landing/README.md`). Change it when the domain is settled.
pub const INVITE_LANDING_URL: &str = "https://join.tachyon.mojolayers.com/join";

/// The link an admin sends: `<landing>#s=<server URL>&c=<code>&n=<server name>`. Everything after `#` stays in the
/// browser, so the landing page's host never sees the server address.
pub fn invite_join_link(landing: &str, server_url: &str, code: &str, server_name: &str) -> String {
    use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
    let enc = |s: &str| utf8_percent_encode(s, NON_ALPHANUMERIC).to_string();
    format!(
        "{landing}#s={}&c={}&n={}",
        enc(server_url.trim_end_matches('/')),
        enc(code),
        enc(server_name)
    )
}

fn invite_json(i: &aq::InviteRow, public_url: &str, server_name: &str) -> Value {
    let expired = i.expires_at <= Utc::now();
    json!({
        "code": i.code, "note": i.note, "libraries": i.libraries.as_ref().and_then(|l| allowed_libraries(&json!({ "libraries": l })))
            .map(|l| l.iter().map(i64::to_string).collect::<Vec<_>>()),
        "maxUses": i.max_uses, "uses": i.uses, "expiresAt": i.expires_at, "createdAt": i.created_at, "createdBy": i.created_by,
        "status": if expired { "expired" } else if i.uses >= i.max_uses { "used" } else { "active" },
        "path": format!("/invite/{}", i.code),
        "url": if public_url.is_empty() { Value::Null } else { json!(format!("{}/invite/{}", public_url.trim_end_matches('/'), i.code)) },
        // the link that opens the app (null until a public URL is set: friends outside the home network could not reach the server)
        "joinLink": if public_url.is_empty() { Value::Null } else { json!(invite_join_link(INVITE_LANDING_URL, public_url, &i.code, server_name)) },
        "publicUrlSet": !public_url.is_empty(),
    })
}

async fn invites(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let public = setting(&st.catalog, "public_url").await;
    let public = public.as_str().unwrap_or("");
    let name = setting(&st.catalog, "server_name").await;
    let name = name.as_str().unwrap_or("Tachyon");
    let rows = aq::invites(st.catalog.pool()).await?;
    Ok(Json(
        json!({ "invites": rows.iter().map(|i| invite_json(i, public, name)).collect::<Vec<_>>(), "publicUrlSet": !public.is_empty() }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewInvite {
    #[serde(default = "default_expiry_hours")]
    expires_in_hours: i64,
    #[serde(default)]
    libraries: Value,
    #[serde(default = "one")]
    max_uses: i32,
    note: Option<String>,
}

fn default_expiry_hours() -> i64 {
    72
}
fn one() -> i32 {
    1
}

const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

fn new_code() -> String {
    (0..16)
        .map(|_| CODE_ALPHABET[rand::random::<usize>() % CODE_ALPHABET.len()] as char)
        .collect()
}

async fn create_invite(
    State(st): State<ApiState>,
    a: AdminAuthed,
    Json(b): Json<NewInvite>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let pool = st.catalog.pool();
    if !(1..=24 * 365).contains(&b.expires_in_hours) {
        return Err(ApiError::bad_request(
            "expiry must be between 1 hour and one year",
        ));
    }
    if !(1..=1000).contains(&b.max_uses) {
        return Err(ApiError::bad_request("uses must be between 1 and 1000"));
    }
    let libs = check_libraries(pool, &b.libraries).await?;
    let code = new_code();
    let expires = Utc::now() + chrono::Duration::hours(b.expires_in_hours);
    let note = b
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(120).collect::<String>());
    aq::insert_invite(
        pool,
        &code,
        a.0.user,
        note.as_deref(),
        libs.as_ref().map(|l| json!(l)).as_ref(),
        b.max_uses,
        expires,
    )
    .await?;
    let public = setting(&st.catalog, "public_url").await;
    let name = setting(&st.catalog, "server_name").await;
    let row = aq::invites(pool)
        .await?
        .into_iter()
        .find(|i| i.code == code)
        .ok_or_else(|| ApiError::internal("invite vanished"))?;
    Ok((
        StatusCode::CREATED,
        Json(invite_json(
            &row,
            public.as_str().unwrap_or(""),
            name.as_str().unwrap_or("Tachyon"),
        )),
    ))
}

async fn delete_invite(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(code): Path<String>,
) -> Result<StatusCode, ApiError> {
    if !aq::delete_invite(st.catalog.pool(), &code).await? {
        return Err(ApiError::not_found("no such invite"));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Public: is this code usable, and what does it give?
async fn invite_info(
    State(st): State<ApiState>,
    ci: ClientInfo,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let code = code.trim().to_ascii_uppercase();
    let enabled = setting(&st.catalog, "invites_enabled")
        .await
        .as_bool()
        .unwrap_or(true);
    // Checking codes is slowed like sign-in, so they can't be tried one after another.
    let ip = ci.ip.clone().unwrap_or_else(|| "unknown".into());
    if let Err(wait) = st
        .login_limiter
        .check(&format!("invite:{ip}"), "invite", Instant::now())
    {
        return Err(ApiError::too_many_requests(
            &format!("too many attempts; try again in {wait} seconds"),
            wait,
        ));
    }
    match aq::usable_invite(st.catalog.pool(), &code).await? {
        Some((_, expires)) if enabled => Ok(Json(
            json!({ "valid": true, "expiresAt": expires, "serverName": setting(&st.catalog, "server_name").await }),
        )),
        _ => {
            st.login_limiter
                .failure(&format!("invite:{ip}"), "invite", Instant::now());
            Err(ApiError::not_found(
                "this invite is invalid, expired or already used",
            ))
        }
    }
}

/// Public: sign up with an invite code.
async fn invite_signup(
    State(st): State<ApiState>,
    ci: ClientInfo,
    Path(code): Path<String>,
    Json(c): Json<Credentials>,
) -> Result<Json<LoginResponse>, ApiError> {
    let pool = st.catalog.pool();
    let code = code.trim().to_ascii_uppercase();
    if !setting(&st.catalog, "invites_enabled")
        .await
        .as_bool()
        .unwrap_or(true)
    {
        return Err(ApiError::not_found(
            "this invite is invalid, expired or already used",
        ));
    }
    // Codes are long enough not to be guessed, and guessing is slowed like sign-in anyway.
    let ip = ci.ip.clone().unwrap_or_else(|| "unknown".into());
    if let Err(wait) = st
        .login_limiter
        .check(&format!("invite:{ip}"), "invite", Instant::now())
    {
        return Err(ApiError::too_many_requests(
            &format!("too many attempts; try again in {wait} seconds"),
            wait,
        ));
    }
    let name = check_username(&c.username)?;
    crate::accounts::check_password(&c.password, &name)?;
    if aq::usable_invite(pool, &code).await?.is_none() {
        st.login_limiter
            .failure(&format!("invite:{ip}"), "invite", Instant::now());
        return Err(ApiError::not_found(
            "this invite is invalid, expired or already used",
        ));
    }
    if aq::name_taken(pool, &name, None).await? {
        return Err(ApiError::conflict("that username is taken"));
    }
    let hash =
        crate::auth::hash_password(&c.password).map_err(|e| ApiError::internal(&e.to_string()))?;
    let (user, _) = aq::redeem_invite(pool, &code, &name, &hash)
        .await?
        .ok_or_else(|| ApiError::not_found("this invite is invalid, expired or already used"))?;
    crate::accounts::log_event(
        pool,
        Some(user),
        Some(&name),
        "signed_up",
        Some(&ci),
        Some("with an invite"),
    )
    .await;
    Ok(Json(crate::issue_login(&st, user, Some(&ci)).await?))
}

// ---- tasks, logs, about -------------------------------------------------------------------

async fn tasks(State(st): State<ApiState>, _d: DiagAuthed) -> Json<Value> {
    Json(json!({ "tasks": st.admin.hooks.tasks() }))
}

async fn run_task(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if !st.admin.hooks.tasks().iter().any(|t| t.id == id) {
        return Err(ApiError::not_found("no such task"));
    }
    st.admin
        .hooks
        .run_task(&id)
        .map_err(|e| ApiError::conflict(&e))?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
struct LogQuery {
    level: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
    after: Option<u64>,
}

fn log_filter(q: &LogQuery) -> Result<LogFilter, ApiError> {
    let level = match q.level.as_deref().filter(|l| !l.is_empty() && *l != "all") {
        Some(l) => Some(Level::parse(l).ok_or_else(|| {
            ApiError::bad_request("level must be trace, debug, info, warn or error")
        })?),
        None => None,
    };
    Ok(LogFilter {
        level,
        text: q.q.clone().filter(|t| !t.is_empty()),
        after: q.after,
    })
}

async fn logs(a: DiagAuthed, Query(q): Query<LogQuery>) -> Result<Json<Value>, ApiError> {
    let f = log_filter(&q)?;
    let buf = LogBuffer::global();
    let mut lines = buf.query(&f, q.limit.unwrap_or(500).clamp(1, 5000));
    if !a.admin {
        for l in &mut lines {
            l.message = crate::logbuf::redact(&l.message);
        }
    }
    Ok(Json(
        json!({ "lines": lines, "latest": buf.latest(), "capacity": crate::logbuf::CAPACITY }),
    ))
}

/// Server-sent events: the newest matching lines, then every new one. `?token=` authenticates
/// (EventSource cannot send headers).
async fn log_stream(
    _a: AdminAuthed,
    Query(q): Query<LogQuery>,
) -> Result<Sse<impl futures::Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let f = log_filter(&q)?;
    let buf = LogBuffer::global();
    // Subscribe first so nothing falls between the backlog and the live feed.
    let rx = buf.subscribe();
    let backlog = buf.query(&f, q.limit.unwrap_or(100).clamp(0, 1000));
    let last = backlog
        .last()
        .map(|l| l.seq)
        .unwrap_or(0)
        .max(q.after.unwrap_or(0));
    let ev = |l: &crate::logbuf::LogLine| {
        Event::default()
            .id(l.seq.to_string())
            .event("log")
            .json_data(l)
            .unwrap_or_else(|_| Event::default())
    };
    let head = futures::stream::iter(backlog.iter().map(ev).map(Ok).collect::<Vec<_>>());
    let live = futures::stream::unfold((rx, f, last), move |(mut rx, f, mut last)| async move {
        loop {
            match rx.recv().await {
                Ok(l) if l.seq > last && f.matches(&l) => {
                    last = l.seq;
                    return Some((Ok(ev(&l)), (rx, f, last)));
                }
                Ok(l) => last = last.max(l.seq),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return None,
            }
        }
    });
    use futures::StreamExt;
    Ok(Sse::new(head.chain(live)).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

/// `deploy-status.json` in the server's folder: what the deploy scripts last said (a build
/// waiting for nobody to be watching, or the one that went live), so the admin panel and the
/// diagnostics account can tell what's running from what's coming.
async fn deploy_status() -> Option<Value> {
    let raw = tokio::fs::read("deploy-status.json").await.ok()?;
    serde_json::from_slice(&raw).ok()
}

async fn about(State(st): State<ApiState>, _d: DiagAuthed) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({
        "name": "Tachyon",
        "version": env!("CARGO_PKG_VERSION"),
        // the git commit this server was built from (set by the build), and the deploy waiting
        // to go in, if any (`deploy-status.json` beside the server, written by the deploy scripts)
        "commit": option_env!("TACHYON_COMMIT").filter(|c| !c.is_empty()),
        "deploy": deploy_status().await,
        "license": "AGPL-3.0-or-later",
        "repository": "https://github.com/moderniselife/tachyon",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "startedAt": st.admin.started_at,
        "uptimeSecs": st.admin.started.elapsed().as_secs(),
        "database": aq::db_version(st.catalog.pool()).await?,
        "cacheDir": st.admin.hooks.cache_dir().map(|p| p.display().to_string()),
        "logBuffer": { "lines": LogBuffer::global().len(), "capacity": crate::logbuf::CAPACITY },
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_only_account_may_only_play_and_stop() {
        assert!(read_only_may("POST", "/api/v1/titles/5/play"));
        assert!(read_only_may("POST", "/titles/5/play"));
        assert!(read_only_may("POST", "/channels/c9/play"));
        assert!(read_only_may("POST", "/sessions/abc/stop"));
        assert!(read_only_may("POST", "/youtube/videos/xyz/play"));
        assert!(read_only_may("POST", "/youtube/sessions/s1/stop"));
        assert!(!read_only_may("POST", "/sessions/abc/progress"));
        // an admin ending someone's stream is not "stopping your own test play"
        assert!(!read_only_may("POST", "/admin/sessions/abc/stop"));
        assert!(!read_only_may("POST", "/api/v1/admin/sessions/stop-all"));
        assert!(!read_only_may("POST", "/titles/5/watched"));
        assert!(!read_only_may("DELETE", "/titles/5/play"));
        assert!(!read_only_may("POST", "/admin/users"));
        assert!(!read_only_may("POST", "/titles/5/play/extra"));
        assert!(read_only_may("POST", "/discord/link"));
    }

    #[test]
    fn permissions_parse() {
        assert_eq!(
            allowed_libraries(&json!({"admin": false, "libraries": [1, "2"]})),
            Some(vec![1, 2])
        );
        assert_eq!(
            allowed_libraries(&json!({"admin": false, "libraries": null})),
            None
        );
        assert_eq!(allowed_libraries(&json!({})), None);
        assert_eq!(
            allowed_libraries(&json!({"admin": true, "libraries": [1]})),
            None,
            "admins see everything"
        );
        assert_eq!(allowed_libraries(&json!({"libraries": []})), Some(vec![]));
        assert!(is_admin(&json!({"admin": true})));
        assert!(!is_admin(&json!({"admin": "true"})));
    }

    #[test]
    fn friendly_clients() {
        assert_eq!(friendly_client("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36"), "Chrome on Windows");
        assert_eq!(friendly_client("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605 (KHTML, like Gecko) Version/17 Safari/605"), "Safari on macOS");
        assert_eq!(friendly_client("Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605 Version/17 Mobile Safari/604"), "Safari on iOS");
        assert_eq!(
            friendly_client(
                "Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537 Chrome/126 Safari/537 Edg/126"
            ),
            "Edge on Windows"
        );
        assert_eq!(
            friendly_client("Infuse/7.7 CFNetwork/1494 Darwin/23"),
            "Infuse"
        );
        assert_eq!(friendly_client("Findroid/0.15"), "Findroid");
        assert_eq!(friendly_client("mything/1.2 (x)"), "mything");
        assert_eq!(friendly_client(""), "Unknown");
    }

    #[test]
    fn urls_lose_credentials() {
        assert_eq!(
            redact_url("https://user:pw@dav.example.com/dav?token=abc#x"),
            "https://dav.example.com/dav"
        );
        assert_eq!(
            redact_url("http://127.0.0.1:8085/dav"),
            "http://127.0.0.1:8085/dav"
        );
        assert_eq!(redact_url("https://a:b@host"), "https://host");
    }

    #[test]
    fn setting_validation() {
        let all = defs();
        let d = |k: &str| all.iter().find(|d| d.key == k).unwrap();
        assert_eq!(
            validate_setting(d("index_workers"), &json!(8)),
            Ok(json!(8))
        );
        assert!(validate_setting(d("index_workers"), &json!(-1)).is_err());
        assert!(validate_setting(d("index_workers"), &json!(2.5)).is_err());
        assert!(validate_setting(d("index_workers"), &json!("4")).is_err());
        assert_eq!(
            validate_setting(d("reconcile_hours"), &json!(0.5)),
            Ok(json!(0.5))
        );
        assert!(validate_setting(d("server_name"), &json!("  ")).is_err());
        assert_eq!(
            validate_setting(d("server_name"), &json!(" Home ")),
            Ok(json!("Home"))
        );
        assert!(validate_setting(d("transcode_hw_accel"), &json!("magic")).is_err());
        assert_eq!(
            validate_setting(d("transcode_hw_accel"), &json!("nvenc")),
            Ok(json!("nvenc"))
        );
        assert!(validate_setting(d("public_url"), &json!("example.com")).is_err());
        assert!(validate_setting(d("remote_access_enabled"), &json!("yes")).is_err());
    }

    #[test]
    fn stored_rules_read_either_form() {
        let wrapped = rules_out(
            &json!({"rules": [{"sources": ["a"], "path_prefixes": ["movies"], "exclude_prefixes": ["movies/kids"]}]}),
        );
        assert_eq!(wrapped[0]["pathPrefixes"], json!(["movies"]));
        assert_eq!(wrapped[0]["excludePrefixes"], json!(["movies/kids"]));
        let single = rules_out(&json!({"path_prefix": "shows", "source": "b"}));
        assert_eq!(single[0]["pathPrefixes"], json!(["shows"]));
        assert_eq!(single[0]["sources"], json!(["b"]));
    }

    #[test]
    fn the_join_link_keeps_the_server_address_after_the_hash() {
        let link = invite_join_link(
            "https://join.example.com/join",
            "https://tv.example.com:8443/",
            "ABCD2345",
            "Home & Co",
        );
        assert_eq!(
            link,
            "https://join.example.com/join#s=https%3A%2F%2Ftv%2Eexample%2Ecom%3A8443&c=ABCD2345&n=Home%20%26%20Co"
        );
        // nothing about the server sits before the #: the landing page's host never sees it
        assert!(!link.split('#').next().unwrap().contains("tv.example.com"));
    }

    #[test]
    fn invite_codes_are_unambiguous() {
        let c = new_code();
        assert_eq!(c.len(), 16);
        assert!(c.bytes().all(|b| CODE_ALPHABET.contains(&b)));
        assert_ne!(new_code(), new_code());
    }
}

#[cfg(test)]
mod failover_tests {
    use super::*;
    use tachyon_playback::{AltKind, FailoverReport, Switch};

    #[test]
    fn now_playing_failover_is_null_until_something_happened() {
        assert_eq!(failover_json(None), Value::Null);
        let quiet = FailoverReport {
            switches: vec![],
            exhausted: false,
            current: ("a".into(), "F.mkv".into()),
        };
        assert_eq!(failover_json(Some(quiet)), Value::Null);
        let r = FailoverReport {
            switches: vec![Switch {
                from_source: "a".into(),
                from_path: "F.mkv".into(),
                to_source: "b".into(),
                to_path: "F.mkv".into(),
                kind: AltKind::Identical,
                reason: "source a is down".into(),
                segment: 7,
                at_ms: 1,
            }],
            exhausted: false,
            current: ("b".into(), "F.mkv".into()),
        };
        let v = failover_json(Some(r));
        assert_eq!(
            v["switches"][0]["summary"],
            "switched from a:F.mkv to b:F.mkv because source a is down"
        );
        assert_eq!(
            (
                v["switches"][0]["kind"].as_str(),
                v["switches"][0]["segment"].as_u64(),
                v["current"].as_str()
            ),
            (Some("identical"), Some(7), Some("b:F.mkv"))
        );
        assert_eq!(v["exhausted"], false);
    }
}
