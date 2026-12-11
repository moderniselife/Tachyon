//! Offline downloads ("Plex Downloads"): `POST /titles/{id}/downloads`, `GET /downloads`,
//! `GET /downloads/{id}/file`, `DELETE /downloads/{id}`, offline progress reports and the
//! queue that makes the MP4s. See "Offline downloads" in `docs/api.md`.
//!
//! A job is a row in `downloads`. `original` jobs are ready at once (their file URL is the
//! source's stream URL). The others wait in a queue that [`spawn_runner`] drains with ffmpeg:
//! at most `download_transcodes` at a time, paused (SIGSTOP) while live playback has every
//! transcode slot, into `<cache>/downloads` under the `download_cache_gb` budget.

use std::collections::HashMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tachyon_catalog::{ProfileId, TitleId};
use tachyon_playback::download::{self, DownloadPlan, Quality};
use tachyon_playback::ClientProfile;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncSeekExt};

use crate::admin::AdminAuthed;
use crate::dto::{Art, Card};
use crate::{ApiError, ApiState, Authed};

/// A finished download nobody has fetched for this many days may be evicted to make room.
pub const IDLE_DAYS: i64 = 7;
const DEFAULT_TRANSCODES: i64 = 1;
const DEFAULT_CACHE_GB: i64 = 50;

pub fn router() -> Router<ApiState> {
    Router::new()
        .route("/titles/:id/downloads", post(create))
        .route("/titles/:id/progress-offline", post(progress_offline))
        .route("/downloads", get(list))
        .route("/downloads/:id", delete(remove))
        .route("/downloads/:id/file", get(file))
        .route("/downloads/:id/subtitles/:file", get(subtitle))
        .route("/admin/downloads", get(admin_list))
        .route("/admin/downloads/:id", delete(admin_remove))
}

// ---- the queue's moving parts (pure, tested) ----------------------------------------------

/// What the runner may do with the transcode slots right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slots {
    /// Live playback has every slot: running downloads are paused, none start.
    Hold,
    /// Start up to this many more jobs.
    Run(usize),
}

/// `live` transcodes of viewers against `max` slots; `running` downloads against `limit`.
pub fn slots(live: usize, max: usize, running: usize, limit: usize) -> Slots {
    if live >= max {
        Slots::Hold
    } else {
        Slots::Run(limit.saturating_sub(running))
    }
}

/// A finished download occupying the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntry {
    pub id: i64,
    pub bytes: i64,
    /// When it was last fetched (or finished, when never fetched).
    pub last_used: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Eviction {
    /// Jobs to delete, least recently used first.
    pub evict: Vec<i64>,
    /// Whether `incoming` bytes fit under the budget once they are gone.
    pub fits: bool,
}

/// Makes room for `incoming` bytes under `budget`, counting `reserved` bytes (jobs being
/// made) as used. Only entries not fetched for [`IDLE_DAYS`] days may go, oldest first.
pub fn plan_eviction(
    entries: &[CacheEntry],
    reserved: i64,
    budget: i64,
    incoming: i64,
    now: DateTime<Utc>,
) -> Eviction {
    let mut used = reserved + entries.iter().map(|e| e.bytes).sum::<i64>();
    let mut idle: Vec<&CacheEntry> = entries
        .iter()
        .filter(|e| now - e.last_used >= chrono::Duration::days(IDLE_DAYS))
        .collect();
    idle.sort_by_key(|e| (e.last_used, e.id));
    let mut evict = vec![];
    for e in idle {
        if used + incoming <= budget {
            break;
        }
        used -= e.bytes;
        evict.push(e.id);
    }
    Eviction {
        evict,
        fits: used + incoming <= budget,
    }
}

/// The `at` of an offline progress report: RFC 3339 text or epoch milliseconds.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum At {
    Ms(i64),
    Text(String),
}

pub fn parse_at(at: &At) -> Option<DateTime<Utc>> {
    match at {
        At::Ms(ms) => DateTime::from_timestamp_millis(*ms),
        At::Text(s) => DateTime::parse_from_rfc3339(s.trim())
            .ok()
            .map(|d| d.with_timezone(&Utc)),
    }
}

/// A byte range `(first, last)`, inclusive, from a `Range` header over a file of `len` bytes.
/// `None` when it is malformed or cannot be satisfied.
pub fn parse_range(h: &str, len: u64) -> Option<(u64, u64)> {
    let spec = h.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || len == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    match (a.trim(), b.trim()) {
        ("", n) => {
            let n: u64 = n.parse().ok()?;
            (n > 0).then(|| (len.saturating_sub(n), len - 1))
        }
        (s, "") => {
            let s: u64 = s.parse().ok()?;
            (s < len).then_some((s, len - 1))
        }
        (s, e) => {
            let (s, e): (u64, u64) = (s.parse().ok()?, e.parse().ok()?);
            (s <= e && s < len).then_some((s, e.min(len - 1)))
        }
    }
}

// ---- state shared with the API ------------------------------------------------------------

struct Running {
    pid: Option<u32>,
    cancelled: Arc<AtomicBool>,
}

/// The queue's in-memory side: what is running, and a wake-up for new jobs.
#[derive(Default)]
pub struct Runner {
    wake: tokio::sync::Notify,
    running: Mutex<HashMap<i64, Running>>,
    paused: AtomicBool,
}

impl Runner {
    fn set_paused(&self, hold: bool) {
        if self.paused.swap(hold, Ordering::SeqCst) == hold {
            return;
        }
        for r in self.running.lock().expect("running").values() {
            signal(r.pid, if hold { libc::SIGSTOP } else { libc::SIGCONT });
        }
    }

    /// Stops a running job's ffmpeg (for a delete). Returns whether it was running.
    fn cancel(&self, id: i64) -> bool {
        match self.running.lock().expect("running").get(&id) {
            Some(r) => {
                r.cancelled.store(true, Ordering::SeqCst);
                signal(r.pid, libc::SIGCONT);
                signal(r.pid, libc::SIGKILL);
                true
            }
            None => false,
        }
    }
}

fn signal(pid: Option<u32>, sig: i32) {
    if let Some(p) = pid {
        // SAFETY: plain kill(2) on a child process we spawned.
        unsafe {
            libc::kill(p as i32, sig);
        }
    }
}

// ---- wire types ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewDownload {
    quality: String,
    #[serde(default)]
    profile: Option<ClientProfile>,
    #[serde(default)]
    file_id: Option<Value>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadSub {
    pub index: i32,
    pub language: Option<String>,
    pub title: Option<String>,
    pub url: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadDto {
    pub id: String,
    pub title_id: String,
    /// `movie` or `episode`.
    pub kind: String,
    /// The movie's or the show's name.
    pub title: String,
    /// `S01E02 · Episode name` for episodes.
    pub subtitle: Option<String>,
    pub art: Option<Art>,
    pub year: Option<i32>,
    pub quality: String,
    /// What was asked for (`original` is upgraded to `high` when the device can't play the file).
    pub requested_quality: String,
    pub state: String,
    pub progress: f64,
    pub size_bytes: Option<i64>,
    pub estimated_bytes: Option<i64>,
    pub duration_ms: Option<i64>,
    /// Where to fetch the file, with the caller's token; only when `state` is `ready`.
    pub file_url: Option<String>,
    pub subtitles: Vec<DownloadSub>,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub ready_at: Option<DateTime<Utc>>,
    /// When the server may drop its copy (unfetched for 7 days); null for `original`.
    pub expires_at: Option<DateTime<Utc>>,
    pub reasons: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AdminDownloadDto {
    #[serde(flatten)]
    job: DownloadDto,
    profile_id: String,
    profile: String,
    user: String,
}

/// What the runner needs to make a job again after a restart.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spec {
    source: String,
    path: String,
    container: String,
    duration_ms: Option<i64>,
    plan: DownloadPlan,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    profile_id: i64,
    title_id: i64,
    file_id: i64,
    requested_quality: String,
    quality: String,
    state: String,
    progress: f32,
    size_bytes: Option<i64>,
    est_bytes: Option<i64>,
    duration_ms: Option<i64>,
    path: Option<String>,
    spec: Value,
    subtitles: Value,
    error: Option<String>,
    created_at: DateTime<Utc>,
    ready_at: Option<DateTime<Utc>>,
    last_fetched_at: Option<DateTime<Utc>>,
}

const COLS: &str = "id, profile_id, title_id, file_id, requested_quality, quality, state, progress, size_bytes, est_bytes, duration_ms, path, spec, subtitles, error, created_at, ready_at, last_fetched_at";

impl Row {
    fn spec(&self) -> Option<Spec> {
        serde_json::from_value(self.spec.clone()).ok()
    }

    fn last_used(&self) -> DateTime<Utc> {
        self.last_fetched_at
            .or(self.ready_at)
            .unwrap_or(self.created_at)
    }
}

// ---- settings -----------------------------------------------------------------------------

async fn int_setting(state: &ApiState, key: &str, default: i64) -> i64 {
    crate::admin::setting(&state.catalog, key)
        .await
        .as_f64()
        .map(|v| v as i64)
        .unwrap_or(default)
}

async fn limit(state: &ApiState) -> usize {
    int_setting(state, "download_transcodes", DEFAULT_TRANSCODES)
        .await
        .clamp(0, 16) as usize
}

async fn budget_bytes(state: &ApiState) -> i64 {
    int_setting(state, "download_cache_gb", DEFAULT_CACHE_GB)
        .await
        .clamp(1, 1_000_000)
        * 1_000_000_000
}

// ---- API: create --------------------------------------------------------------------------

async fn create(
    State(state): State<ApiState>,
    a: Authed,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<NewDownload>,
) -> Result<(StatusCode, Json<DownloadDto>), ApiError> {
    let requested: Quality = req
        .quality
        .parse()
        .map_err(|e: String| ApiError::bad_request(&e))?;
    let file_id: Option<i64> = match &req.file_id {
        None | Some(Value::Null) => None,
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => Some(
            s.trim()
                .parse()
                .map_err(|_| ApiError::bad_request("fileId must be a number"))?,
        ),
        Some(_) => return Err(ApiError::bad_request("fileId must be a number")),
    };
    let id = crate::parse_id(&id)?;
    let q = state.qa(&a).await?;
    q.check_title(id).await?;
    let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM titles WHERE id = $1")
        .bind(id.0)
        .fetch_optional(state.catalog.pool())
        .await?;
    match kind.as_deref() {
        None => return Err(ApiError::not_found("no such title")),
        Some("movie") | Some("episode") => {}
        Some(_) => return Err(ApiError::bad_request("download a movie or an episode")),
    }
    let versions = tachyon_catalog::versions(state.catalog.pool(), &[id.0])
        .await?
        .remove(&id.0)
        .unwrap_or_default();
    let profile = req.profile.clone().unwrap_or_default();
    let pr = tachyon_playback::PlayRequest {
        profile: req.profile.clone(),
        file_id,
        ..Default::default()
    };
    let mut v = q
        .choose_version(&versions, Some(&pr), a.profile, id)
        .await?
        .clone();
    let pb = state.hooks.playback();
    let mut streams = q.track_rows(v.file_id).await?;
    if streams.is_empty() {
        if let Some(pb) = &pb {
            // not probed yet: look at the file now and keep the result
            if let Ok(p) = pb.probe(&v.source, &v.path).await {
                let infos: Vec<tachyon_catalog::StreamInfo> = p
                    .streams
                    .iter()
                    .map(crate::queries::probed_to_info)
                    .collect();
                let cat = tachyon_catalog::Catalog::from_pool(state.catalog.pool().clone());
                let dur = p.duration_ms.unwrap_or(v.duration_ms.unwrap_or(0));
                if cat
                    .record_probe(
                        tachyon_catalog::FileId(v.file_id),
                        dur,
                        &p.container,
                        &infos,
                    )
                    .await
                    .is_ok()
                {
                    let _ = cat
                        .record_chapters(
                            tachyon_catalog::FileId(v.file_id),
                            &crate::chapter_rows(&p),
                        )
                        .await;
                    streams = q.track_rows(v.file_id).await?;
                    // the probe filled in the duration and container
                    if let Some(fresh) = tachyon_catalog::versions(state.catalog.pool(), &[id.0])
                        .await?
                        .remove(&id.0)
                        .and_then(|l| l.into_iter().find(|x| x.file_id == v.file_id))
                    {
                        v = fresh;
                    }
                }
            }
        }
    }
    let ext = v.path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let container = v.container.clone().unwrap_or(ext);
    let duration = v.duration_ms;
    let media = crate::queries::media_info(&container, duration, &streams);
    let mut plan = download::plan(&media, &profile, requested);
    if !plan.is_original() {
        // a converted copy keeps one audio track: the one in the server's language
        let wanted = crate::languages::audio_language_names(state.catalog.pool())
            .await
            .unwrap_or_default();
        if let Some(i) = media.preferred_audio(&wanted) {
            plan.audio_index = Some(i);
        }
        if pb.is_none() {
            return Err(ApiError::unavailable("transcoding is not set up on this server, so only the original file can be downloaded"));
        }
        if crate::admin::setting(&state.catalog, "transcode_enabled")
            .await
            .as_bool()
            == Some(false)
        {
            return Err(ApiError::forbidden(
                "transcoding is turned off on this server",
            ));
        }
        if state.hooks.downloads_dir().is_none() {
            return Err(ApiError::unavailable(
                "downloads are not set up on this server",
            ));
        }
    }
    // The same download asked for twice is one job.
    let existing: Option<Row> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM downloads WHERE profile_id = $1 AND title_id = $2 AND file_id = $3 AND quality = $4 AND state <> 'failed' ORDER BY id DESC LIMIT 1"
    ))
    .bind(a.profile.0)
    .bind(id.0)
    .bind(v.file_id)
    .bind(plan.quality.as_str())
    .fetch_optional(state.catalog.pool())
    .await?;
    if let Some(row) = existing {
        return Ok((StatusCode::OK, Json(one(&state, &a.token, row).await?)));
    }
    let est = download::estimate_bytes(&plan, duration, v.size);
    // Text subtitles the device can load as WebVTT; made when the download is, or on first request.
    let mut subs: Vec<Value> = vec![];
    if let Some(pb) = &pb {
        for e in pb
            .subtitle_entries(&v.source, &v.path, &media)
            .await
            .into_iter()
            .take(24)
        {
            subs.push(json!({"index": e.index, "language": e.language, "title": e.title, "forced": e.forced}));
        }
    }
    let spec = Spec {
        source: v.source.clone(),
        path: v.path.clone(),
        container,
        duration_ms: duration,
        plan: plan.clone(),
    };
    let original = plan.is_original();
    let row: Row = sqlx::query_as(&format!(
        "INSERT INTO downloads (profile_id, title_id, file_id, requested_quality, quality, state, progress, size_bytes, est_bytes, duration_ms, spec, subtitles, ready_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, CASE WHEN $13 THEN now() END)
         RETURNING {COLS}"
    ))
    .bind(a.profile.0)
    .bind(id.0)
    .bind(v.file_id)
    .bind(requested.as_str())
    .bind(plan.quality.as_str())
    .bind(if original { "ready" } else { "queued" })
    .bind(if original { 1.0f32 } else { 0.0 })
    .bind(original.then_some(v.size))
    .bind(est)
    .bind(duration)
    .bind(serde_json::to_value(&spec).unwrap_or(Value::Null))
    .bind(Value::Array(subs))
    .bind(original)
    .fetch_one(state.catalog.pool())
    .await?;
    if !original {
        state.downloads.wake.notify_one();
    }
    Ok((StatusCode::CREATED, Json(one(&state, &a.token, row).await?)))
}

// ---- API: list, file, delete --------------------------------------------------------------

async fn list(
    State(state): State<ApiState>,
    a: Authed,
) -> Result<Json<Vec<DownloadDto>>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM downloads WHERE profile_id = $1 ORDER BY created_at DESC, id DESC"
    ))
    .bind(a.profile.0)
    .fetch_all(state.catalog.pool())
    .await?;
    Ok(Json(dtos(&state, &a.token, rows).await?))
}

async fn owned(state: &ApiState, a: &Authed, id: &str) -> Result<Row, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such download"))?;
    let row: Option<Row> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM downloads WHERE id = $1 AND profile_id = $2"
    ))
    .bind(id)
    .bind(a.profile.0)
    .fetch_optional(state.catalog.pool())
    .await?;
    let row = row.ok_or_else(|| ApiError::not_found("no such download"))?;
    // The same library and age limits as playback.
    state
        .qa(a)
        .await?
        .check_title(TitleId(row.title_id))
        .await?;
    Ok(row)
}

async fn file(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let row = owned(&state, &a, &id).await?;
    if row.state != "ready" {
        return Err(ApiError::conflict("this download is not ready yet"));
    }
    sqlx::query("UPDATE downloads SET last_fetched_at = now() WHERE id = $1")
        .bind(row.id)
        .execute(state.catalog.pool())
        .await?;
    let Some(rel) = &row.path else {
        // original quality: the source file through the normal stream path
        let spec = row
            .spec()
            .ok_or_else(|| ApiError::internal("bad download record"))?;
        let gone: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS (SELECT 1 FROM files WHERE id = $1 AND state = 'available')",
        )
        .bind(row.file_id)
        .fetch_one(state.catalog.pool())
        .await?;
        if gone {
            return Err(ApiError::not_found(
                "the source file is no longer in the library",
            ));
        }
        let file_token = state.tokens.issue_file_for(
            &a.token,
            &spec.source,
            &spec.path,
            chrono::Utc::now().timestamp(),
        );
        return Ok(Redirect::temporary(&state.hooks.stream_url(
            &spec.source,
            &spec.path,
            &file_token,
        ))
        .into_response());
    };
    let dir = state
        .hooks
        .downloads_dir()
        .ok_or_else(|| ApiError::unavailable("downloads are not set up on this server"))?;
    serve_file(&dir.join(rel), &headers).await
}

async fn serve_file(path: &FsPath, headers: &HeaderMap) -> Result<Response, ApiError> {
    let mut f = tokio::fs::File::open(path)
        .await
        .map_err(|_| ApiError::not_found("the file is gone from the server"))?;
    let len = f
        .metadata()
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))?
        .len();
    let base = |mut r: axum::http::response::Builder| {
        r = r
            .header(header::CONTENT_TYPE, "video/mp4")
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CACHE_CONTROL, "private, no-store");
        r
    };
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let (status, start, end) = match range {
        None => (StatusCode::OK, 0, len.saturating_sub(1)),
        Some(r) => match parse_range(r, len) {
            Some((s, e)) => (StatusCode::PARTIAL_CONTENT, s, e),
            None => {
                return Ok(
                    base(Response::builder().status(StatusCode::RANGE_NOT_SATISFIABLE))
                        .header(header::CONTENT_RANGE, format!("bytes */{len}"))
                        .body(Body::empty())
                        .expect("response"),
                );
            }
        },
    };
    let n = if len == 0 { 0 } else { end - start + 1 };
    f.seek(std::io::SeekFrom::Start(start))
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))?;
    let body = Body::from_stream(tokio_util::io::ReaderStream::new(f.take(n)));
    let mut r = base(Response::builder().status(status)).header(header::CONTENT_LENGTH, n);
    if status == StatusCode::PARTIAL_CONTENT {
        r = r.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    Ok(r.body(body).expect("response"))
}

/// A subtitle of a download as WebVTT: the file made with the download, else extracted now.
async fn subtitle(
    State(state): State<ApiState>,
    a: Authed,
    Path((id, file)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let row = owned(&state, &a, &id).await?;
    let index: i32 = file
        .strip_suffix(".vtt")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| ApiError::not_found("no such subtitle"))?;
    if !row
        .subtitles
        .as_array()
        .is_some_and(|l| l.iter().any(|s| s["index"].as_i64() == Some(index as i64)))
    {
        return Err(ApiError::not_found("no such subtitle"));
    }
    let vtt_response = |t: String| {
        (
            [
                (header::CONTENT_TYPE, "text/vtt; charset=utf-8"),
                (header::CACHE_CONTROL, "private, max-age=3600"),
            ],
            t,
        )
            .into_response()
    };
    let dir = state.hooks.downloads_dir();
    let cached = dir
        .as_ref()
        .map(|d| d.join(format!("{}.{index}.vtt", row.id)));
    if let Some(p) = &cached {
        if let Ok(t) = tokio::fs::read_to_string(p).await {
            return Ok(vtt_response(t));
        }
    }
    let (Some(pb), Some(spec)) = (state.hooks.playback(), row.spec()) else {
        return Err(ApiError::not_found("no such subtitle"));
    };
    let text = subtitle_text(&state, &pb, &spec, row.file_id, index)
        .await
        .map_err(|e| ApiError::bad_gateway(&e))?;
    if let Some(p) = &cached {
        let _ = tokio::fs::write(p, &text).await;
    }
    Ok(vtt_response(text))
}

async fn subtitle_text(
    state: &ApiState,
    pb: &Arc<tachyon_playback::PlaybackService>,
    spec: &Spec,
    file_id: i64,
    index: i32,
) -> Result<String, String> {
    let streams = state.q().track_rows(file_id).await.map_err(|e| e.message)?;
    let media = crate::queries::media_info(&spec.container, spec.duration_ms, &streams);
    let entries = pb.subtitle_entries(&spec.source, &spec.path, &media).await;
    let e = entries
        .iter()
        .find(|e| e.index == index)
        .ok_or("no such subtitle")?;
    pb.entry_vtt(&spec.source, &spec.path, e)
        .await
        .map_err(|e| format!("{e:?}"))
}

async fn remove(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such download"))?;
    let n = delete_job(&state, id, Some(a.profile)).await?;
    if n == 0 {
        return Err(ApiError::not_found("no such download"));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn admin_remove(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such download"))?;
    if delete_job(&state, id, None).await? == 0 {
        return Err(ApiError::not_found("no such download"));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Stops the job's ffmpeg, forgets the row and removes its files. Returns rows deleted.
async fn delete_job(state: &ApiState, id: i64, only: Option<ProfileId>) -> Result<u64, ApiError> {
    let r = sqlx::query(
        "DELETE FROM downloads WHERE id = $1 AND ($2::bigint IS NULL OR profile_id = $2)",
    )
    .bind(id)
    .bind(only.map(|p| p.0))
    .execute(state.catalog.pool())
    .await?;
    if r.rows_affected() > 0 {
        state.downloads.cancel(id);
        if let Some(dir) = state.hooks.downloads_dir() {
            remove_files(&dir, id).await;
        }
    }
    Ok(r.rows_affected())
}

async fn remove_files(dir: &FsPath, id: i64) {
    let prefix = format!("{id}.");
    if let Ok(mut rd) = tokio::fs::read_dir(dir).await {
        while let Ok(Some(e)) = rd.next_entry().await {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = tokio::fs::remove_file(e.path()).await;
            }
        }
    }
}

async fn admin_list(
    State(state): State<ApiState>,
    a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM downloads ORDER BY created_at DESC, id DESC LIMIT 500"
    ))
    .fetch_all(state.catalog.pool())
    .await?;
    let names: HashMap<i64, (String, String)> = sqlx::query_as::<_, (i64, String, String)>(
        "SELECT p.id, p.name, u.name FROM profiles p JOIN users u ON u.id = p.user_id",
    )
    .fetch_all(state.catalog.pool())
    .await?
    .into_iter()
    .map(|(id, p, u)| (id, (p, u)))
    .collect();
    let owners: Vec<i64> = rows.iter().map(|r| r.profile_id).collect();
    let jobs = dtos_for(&state, &a.0.token, rows, None).await?;
    let used: i64 = sqlx::query_scalar("SELECT coalesce(sum(coalesce(size_bytes, est_bytes, 0)), 0)::bigint FROM downloads WHERE path IS NOT NULL OR state = 'preparing'").fetch_one(state.catalog.pool()).await?;
    let items: Vec<AdminDownloadDto> = jobs
        .into_iter()
        .zip(owners)
        .map(|(job, pid)| {
            let (profile, user) = names.get(&pid).cloned().unwrap_or_default();
            AdminDownloadDto {
                job,
                profile_id: pid.to_string(),
                profile,
                user,
            }
        })
        .collect();
    Ok(Json(json!({
        "items": items,
        "usedBytes": used,
        "budgetBytes": budget_bytes(&state).await,
        "transcodes": limit(&state).await,
        "running": state.downloads.running.lock().expect("running").len(),
        "paused": state.downloads.paused.load(Ordering::SeqCst),
    })))
}

async fn one(state: &ApiState, token: &str, row: Row) -> Result<DownloadDto, ApiError> {
    let pid = row.profile_id;
    dtos_for(state, token, vec![row], Some(ProfileId(pid)))
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found("no such title"))
}

async fn dtos(state: &ApiState, token: &str, rows: Vec<Row>) -> Result<Vec<DownloadDto>, ApiError> {
    // rows of one profile
    let p = rows.first().map(|r| ProfileId(r.profile_id));
    dtos_for(state, token, rows, p).await
}

/// Jobs as the API shows them. Jobs whose title is gone are dropped; `profile` decides whose
/// watch state the cards carry (admin lists pass None).
async fn dtos_for(
    state: &ApiState,
    token: &str,
    rows: Vec<Row>,
    profile: Option<ProfileId>,
) -> Result<Vec<DownloadDto>, ApiError> {
    let ids: Vec<i64> = rows.iter().map(|r| r.title_id).collect();
    let cards = state
        .q()
        .cards(&ids, profile.unwrap_or(ProfileId(0)))
        .await?;
    let mut by_id: HashMap<i64, Card> = HashMap::new();
    for c in cards {
        let id = match &c {
            Card::Episode(e) => e.card.id.clone(),
            Card::Title(t) => t.id.clone(),
        };
        if let Ok(id) = id.parse() {
            by_id.insert(id, c);
        }
    }
    let mut out = vec![];
    for r in rows {
        let Some(card) = by_id.get(&r.title_id) else {
            continue;
        };
        let (kind, title, subtitle, art, year) = match card {
            Card::Episode(e) => (
                "episode",
                e.show_title.clone(),
                Some(format!("{} \u{b7} {}", e.code, e.card.title)),
                Some(e.card.art.clone()),
                e.card.year,
            ),
            Card::Title(t) => ("movie", t.title.clone(), None, Some(t.art.clone()), t.year),
        };
        let spec = r.spec();
        let ready = r.state == "ready";
        let file_url = ready.then(|| match (&r.path, &spec) {
            (None, Some(s)) => state.hooks.stream_url(
                &s.source,
                &s.path,
                &state.tokens.issue_file_for(
                    token,
                    &s.source,
                    &s.path,
                    chrono::Utc::now().timestamp(),
                ),
            ),
            _ => format!("/api/v1/downloads/{}/file?token={token}", r.id),
        });
        let subtitles = r
            .subtitles
            .as_array()
            .map(|l| {
                l.iter()
                    .filter_map(|s| {
                        let index = s["index"].as_i64()? as i32;
                        Some(DownloadSub {
                            index,
                            language: s["language"].as_str().map(str::to_owned),
                            title: s["title"].as_str().map(str::to_owned),
                            url: format!(
                                "/api/v1/downloads/{}/subtitles/{index}.vtt?token={token}",
                                r.id
                            ),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let expires_at =
            (ready && r.path.is_some()).then(|| r.last_used() + chrono::Duration::days(IDLE_DAYS));
        out.push(DownloadDto {
            id: r.id.to_string(),
            title_id: r.title_id.to_string(),
            kind: kind.into(),
            title,
            subtitle,
            art,
            year,
            quality: r.quality.clone(),
            requested_quality: r.requested_quality.clone(),
            state: r.state.clone(),
            progress: (r.progress as f64).clamp(0.0, 1.0),
            size_bytes: r.size_bytes,
            estimated_bytes: r.est_bytes,
            duration_ms: r.duration_ms,
            file_url,
            subtitles,
            error: r.error.clone(),
            created_at: r.created_at,
            ready_at: r.ready_at,
            expires_at,
            reasons: spec.map(|s| s.plan.reasons).unwrap_or_default(),
        });
    }
    Ok(out)
}

// ---- API: offline progress ----------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OfflineProgress {
    position_ms: i64,
    #[serde(default)]
    played: bool,
    at: At,
}

/// `POST /titles/{id}/progress-offline`: what a device watched while offline. The newer of
/// this report and the server's own record wins, so an old report never undoes a later watch.
async fn progress_offline(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(p): Json<OfflineProgress>,
) -> Result<Json<Value>, ApiError> {
    let id = crate::parse_id(&id)?;
    state.qa(&a).await?.check_title(id).await?;
    let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM titles WHERE id = $1")
        .bind(id.0)
        .fetch_optional(state.catalog.pool())
        .await?;
    if !matches!(kind.as_deref(), Some("movie") | Some("episode")) {
        return Err(ApiError::not_found("no such title"));
    }
    let at = parse_at(&p.at).ok_or_else(|| {
        ApiError::bad_request("at must be an RFC 3339 time or epoch milliseconds")
    })?;
    // a device clock running ahead can't win forever
    let at = at.min(Utc::now());
    let applied = merge_offline(
        state.catalog.pool(),
        a.profile,
        id,
        p.position_ms,
        p.played,
        at,
    )
    .await?;
    Ok(Json(json!({ "applied": applied })))
}

/// Writes the report when it is newer than the stored state. Returns whether it was applied.
pub async fn merge_offline(
    pool: &sqlx::PgPool,
    profile: ProfileId,
    title: TitleId,
    position_ms: i64,
    played: bool,
    at: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let r = sqlx::query(
        "INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played, updated_at)
         VALUES ($1, $2, $3, $4, CASE WHEN $4 THEN 1 ELSE 0 END, $5, $5)
         ON CONFLICT (profile_id, title_id) DO UPDATE SET
             position_ms = EXCLUDED.position_ms,
             played = EXCLUDED.played,
             play_count = watch_state.play_count + CASE WHEN EXCLUDED.played AND NOT watch_state.played THEN 1 ELSE 0 END,
             last_played = EXCLUDED.last_played,
             updated_at = EXCLUDED.updated_at
         WHERE watch_state.updated_at < EXCLUDED.updated_at",
    )
    .bind(profile.0)
    .bind(title.0)
    .bind(if played { 0 } else { position_ms.max(0) })
    .bind(played)
    .bind(at)
    .execute(pool)
    .await?;
    Ok(r.rows_affected() > 0)
}

// ---- the runner ---------------------------------------------------------------------------

/// Starts the queue: picks up queued jobs, makes the MP4s, evicts old ones. Call once, from
/// inside the server's runtime.
pub fn spawn_runner(state: ApiState) {
    tokio::spawn(async move {
        // jobs interrupted by a restart start again
        let _ = sqlx::query(
            "UPDATE downloads SET state = 'queued', progress = 0 WHERE state = 'preparing'",
        )
        .execute(state.catalog.pool())
        .await;
        let mut last_sweep = Instant::now();
        loop {
            tokio::select! {
                _ = state.downloads.wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            }
            if let Err(e) = tick(&state).await {
                tracing::warn!("download queue: {e}");
            }
            if last_sweep.elapsed() > Duration::from_secs(300) {
                last_sweep = Instant::now();
                let _ = make_room(&state, 0).await;
            }
        }
    });
}

async fn tick(state: &ApiState) -> Result<(), sqlx::Error> {
    let (Some(pb), Some(dir)) = (state.hooks.playback(), state.hooks.downloads_dir()) else {
        return Ok(());
    };
    let live = pb.transcodes_in_use();
    let max = pb.config().max_transcodes + pb.workers().map_or(0, |h| h.total_slots());
    let running = state.downloads.running.lock().expect("running").len();
    match slots(live, max, running, limit(state).await) {
        Slots::Hold => state.downloads.set_paused(true),
        Slots::Run(n) => {
            state.downloads.set_paused(false);
            for _ in 0..n {
                if !start_next(state, &pb, &dir).await? {
                    break;
                }
            }
        }
    }
    Ok(())
}

/// Takes the oldest queued job and runs it. False when there is none.
async fn start_next(
    state: &ApiState,
    pb: &Arc<tachyon_playback::PlaybackService>,
    dir: &FsPath,
) -> Result<bool, sqlx::Error> {
    let row: Option<Row> = sqlx::query_as(&format!(
        "UPDATE downloads SET state = 'preparing', error = NULL, updated_at = now()
         WHERE id = (SELECT id FROM downloads WHERE state = 'queued' ORDER BY id LIMIT 1 FOR UPDATE SKIP LOCKED)
         RETURNING {COLS}"
    ))
    .fetch_optional(state.catalog.pool())
    .await?;
    let Some(row) = row else { return Ok(false) };
    let Some(spec) = row.spec() else {
        fail(state, row.id, "bad download record").await;
        return Ok(true);
    };
    if let Err(e) = tokio::fs::create_dir_all(dir).await {
        fail(
            state,
            row.id,
            &format!("cannot create the downloads folder: {e}"),
        )
        .await;
        return Ok(true);
    }
    // the job's own estimate is already counted among the jobs being made
    if !make_room(state, 0).await? {
        fail(state, row.id, &format!("the download cache is full ({} GB budget); delete old downloads or raise download_cache_gb", budget_bytes(state).await / 1_000_000_000)).await;
        return Ok(true);
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    state.downloads.running.lock().expect("running").insert(
        row.id,
        Running {
            pid: None,
            cancelled: cancelled.clone(),
        },
    );
    let (st, pb, dir) = (state.clone(), pb.clone(), dir.to_path_buf());
    tokio::spawn(async move {
        let id = row.id;
        let res = run_job(&st, &pb, &dir, &row, &spec, &cancelled).await;
        st.downloads.running.lock().expect("running").remove(&id);
        if cancelled.load(Ordering::SeqCst) {
            remove_files(&dir, id).await;
            return;
        }
        if let Err(e) = res {
            tracing::warn!(download = id, "download failed: {e}");
            remove_files(&dir, id).await;
            fail(&st, id, &e).await;
        }
        st.downloads.wake.notify_one();
    });
    Ok(true)
}

async fn fail(state: &ApiState, id: i64, why: &str) {
    let _ = sqlx::query(
        "UPDATE downloads SET state = 'failed', error = $2, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(why.chars().take(500).collect::<String>())
    .execute(state.catalog.pool())
    .await;
}

async fn run_job(
    state: &ApiState,
    pb: &Arc<tachyon_playback::PlaybackService>,
    dir: &FsPath,
    row: &Row,
    spec: &Spec,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    use std::process::Stdio;
    let streams = state
        .q()
        .track_rows(row.file_id)
        .await
        .map_err(|e| e.message)?;
    let media = crate::queries::media_info(&spec.container, spec.duration_ms, &streams);
    let tracks = download::text_tracks(&media);
    let input = pb.loopback_url(&spec.source, &spec.path);
    let part = dir.join(format!("{}.part", row.id));
    let out = dir.join(format!("{}.mp4", row.id));
    let args = download::build_args(&pb.config().ffmpeg, &spec.plan, &input, &part, &tracks);
    let mut child = tokio::process::Command::new(&pb.config().ffmpeg.path)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("cannot run ffmpeg: {e}"))?;
    if let Some(r) = state
        .downloads
        .running
        .lock()
        .expect("running")
        .get_mut(&row.id)
    {
        r.pid = child.id();
        // started while live playback holds every slot? stay stopped until it frees one
        if state.downloads.paused.load(Ordering::SeqCst) {
            signal(r.pid, libc::SIGSTOP);
        }
    }
    let mut err = child.stderr.take().expect("piped");
    let errs = tokio::spawn(async move {
        let mut s = String::new();
        let _ = (&mut err).take(64 * 1024).read_to_string(&mut s).await;
        s
    });
    let mut lines = tokio::io::BufReader::new(child.stdout.take().expect("piped")).lines();
    let total = spec.duration_ms.unwrap_or(0) as f64 / 1000.0;
    let mut last = Instant::now() - Duration::from_secs(10);
    while let Ok(Some(line)) = lines.next_line().await {
        if let (Some(secs), true) = (download::progress_seconds(&line), total > 0.0) {
            if last.elapsed() >= Duration::from_secs(2) {
                last = Instant::now();
                let p = (secs / total).clamp(0.0, 0.99) as f32;
                let _ = sqlx::query("UPDATE downloads SET progress = $2, updated_at = now() WHERE id = $1 AND state = 'preparing'").bind(row.id).bind(p).execute(state.catalog.pool()).await;
            }
        }
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    let stderr = errs.await.unwrap_or_default();
    if cancelled.load(Ordering::SeqCst) {
        return Ok(());
    }
    if !status.success() {
        let why = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("ffmpeg failed");
        return Err(format!("ffmpeg: {why}"));
    }
    tokio::fs::rename(&part, &out)
        .await
        .map_err(|e| e.to_string())?;
    let size = tokio::fs::metadata(&out)
        .await
        .map_err(|e| e.to_string())?
        .len() as i64;
    // WebVTT sidecars next to the file (best effort: they can still be made on request)
    for e in pb
        .subtitle_entries(&spec.source, &spec.path, &media)
        .await
        .into_iter()
        .take(24)
    {
        if cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        if let Ok(text) = pb.entry_vtt(&spec.source, &spec.path, &e).await {
            let _ = tokio::fs::write(dir.join(format!("{}.{}.vtt", row.id, e.index)), text).await;
        }
    }
    // a delete while we were finishing must win
    let r = sqlx::query("UPDATE downloads SET state = 'ready', progress = 1, size_bytes = $2, path = $3, ready_at = now(), updated_at = now(), error = NULL WHERE id = $1")
        .bind(row.id)
        .bind(size)
        .bind(format!("{}.mp4", row.id))
        .execute(state.catalog.pool())
        .await
        .map_err(|e| e.to_string())?;
    if r.rows_affected() == 0 {
        remove_files(dir, row.id).await;
    }
    Ok(())
}

/// Evicts idle finished downloads until `incoming` bytes fit under the budget. Returns whether they fit.
async fn make_room(state: &ApiState, incoming: i64) -> Result<bool, sqlx::Error> {
    let rows: Vec<(i64, i64, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, coalesce(size_bytes, est_bytes, 0), coalesce(last_fetched_at, ready_at, created_at) FROM downloads WHERE state = 'ready' AND path IS NOT NULL",
    )
    .fetch_all(state.catalog.pool())
    .await?;
    let reserved: i64 = sqlx::query_scalar("SELECT coalesce(sum(coalesce(est_bytes, 0)), 0)::bigint FROM downloads WHERE state = 'preparing'").fetch_one(state.catalog.pool()).await?;
    let entries: Vec<CacheEntry> = rows
        .into_iter()
        .map(|(id, bytes, last_used)| CacheEntry {
            id,
            bytes,
            last_used,
        })
        .collect();
    let plan = plan_eviction(
        &entries,
        reserved,
        budget_bytes(state).await,
        incoming,
        Utc::now(),
    );
    if let Some(dir) = state.hooks.downloads_dir() {
        for id in &plan.evict {
            tracing::info!(
                download = id,
                "evicting an idle download to stay under the cache budget"
            );
            let _ = sqlx::query("DELETE FROM downloads WHERE id = $1")
                .bind(id)
                .execute(state.catalog.pool())
                .await;
            remove_files(&dir, *id).await;
        }
    }
    Ok(plan.fits)
}

/// Where the cache directory of finished downloads is, for a config's cache dir.
pub fn dir_in(cache_dir: &FsPath) -> PathBuf {
    cache_dir.join("downloads")
}

// ---- tests ------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn at(days_ago: i64) -> DateTime<Utc> {
        Utc::now() - chrono::Duration::days(days_ago)
    }
    fn e(id: i64, gb: i64, days_ago: i64) -> CacheEntry {
        CacheEntry {
            id,
            bytes: gb * 1_000_000_000,
            last_used: at(days_ago),
        }
    }
    const GB: i64 = 1_000_000_000;

    #[test]
    fn slots_yield_to_live_playback() {
        assert_eq!(slots(0, 2, 0, 1), Slots::Run(1));
        assert_eq!(slots(1, 2, 1, 1), Slots::Run(0), "at the download limit");
        assert_eq!(slots(1, 2, 0, 2), Slots::Run(2));
        assert_eq!(slots(2, 2, 1, 1), Slots::Hold, "viewers have every slot");
        assert_eq!(slots(3, 2, 0, 1), Slots::Hold);
        assert_eq!(
            slots(0, 2, 0, 0),
            Slots::Run(0),
            "download_transcodes = 0 never starts one"
        );
    }

    #[test]
    fn eviction_is_lru_and_only_of_idle_jobs() {
        let entries = [e(1, 20, 30), e(2, 20, 10), e(3, 20, 1)];
        // 60 GB used of 50: the least recently used idle one goes, which is enough
        let ev = plan_eviction(&entries, 0, 50 * GB, 0, Utc::now());
        assert_eq!(
            ev,
            Eviction {
                evict: vec![1],
                fits: true
            }
        );
        // a new 25 GB job needs two out; the 1-day-old one is protected
        let ev = plan_eviction(&entries, 0, 50 * GB, 25 * GB, Utc::now());
        assert_eq!(ev.evict, vec![1, 2]);
        assert!(ev.fits, "20 + 25 <= 50 with the fresh job kept");
        // 35 GB does not fit even then: both idle ones go and it still fails
        let ev = plan_eviction(&entries, 0, 50 * GB, 35 * GB, Utc::now());
        assert_eq!(ev.evict, vec![1, 2]);
        assert!(!ev.fits, "20 + 35 > 50 with the fresh job kept");
        // plenty of room: nothing goes
        assert_eq!(
            plan_eviction(&entries, 0, 100 * GB, 10 * GB, Utc::now()),
            Eviction {
                evict: vec![],
                fits: true
            }
        );
        // jobs being made count as used
        let ev = plan_eviction(&entries[..1], 40 * GB, 50 * GB, 5 * GB, Utc::now());
        assert_eq!(
            ev,
            Eviction {
                evict: vec![1],
                fits: true
            }
        );
    }

    #[test]
    fn nothing_idle_means_nothing_evicted() {
        let ev = plan_eviction(&[e(1, 30, 2), e(2, 30, 6)], 0, 50 * GB, 1, Utc::now());
        assert_eq!(
            ev,
            Eviction {
                evict: vec![],
                fits: false
            }
        );
    }

    #[test]
    fn offline_times() {
        assert!(parse_at(&At::Text("2026-03-01T10:00:00Z".into())).is_some());
        assert!(parse_at(&At::Text("2026-03-01T12:00:00+02:00".into())).is_some());
        assert_eq!(
            parse_at(&At::Ms(1_700_000_000_000)).unwrap().timestamp(),
            1_700_000_000
        );
        assert!(parse_at(&At::Text("yesterday".into())).is_none());
        let j: OfflineProgress =
            serde_json::from_str(r#"{"positionMs": 5000, "played": false, "at": 1700000000000}"#)
                .unwrap();
        assert!(matches!(j.at, At::Ms(_)));
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=0-5000", 1000), Some((0, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("bytes=5-2", 1000), None);
        assert_eq!(parse_range("bytes=0-1,5-6", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
        assert_eq!(parse_range("bytes=0-0", 0), None);
    }
}
