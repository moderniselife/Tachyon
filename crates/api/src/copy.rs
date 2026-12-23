//! Copy to local storage: pull a movie, season, show or episode from a remote source (WebDAV, a
//! debrid bridge) onto local disk, and hide the remote copy while the local one exists.
//!
//! This module holds everything the web API and the server's copy worker share: the settings
//! (destination, layout, concurrency, bandwidth cap), the Plex/Jellyfin file layout, the job
//! queue (table `copy_jobs`, migration 1140), and what happens when a file has arrived
//! ([`finish_copy`]: the local file becomes a version of the same title and the remote one is
//! shadowed by it, see `file_shadows`). The streaming itself is the worker's (`crates/server`).
//!
//! The admin API (under `/admin/copy`):
//! - `GET /copy`: settings, the destination's state and counts per status.
//! - `PUT /copy/settings`: destination, layout, concurrency, bandwidth.
//! - `GET /copy/jobs?status=&titleId=`, `POST /copy/jobs`, `POST /copy/jobs/:id/{pause,resume,cancel,retry}`,
//!   `DELETE /copy/jobs/finished`.
//! - `GET /copy/files?kind=`: the copies on local disk, each `kept` (copied by hand, never cleaned up
//!   by the server) or `cached` (picked automatically, cleaned up when its reason is gone), with the
//!   reason in plain words; `PUT /copy/files/:id/keep` `{"kept": bool}` keeps or un-keeps one.
//!   Table `local_copies`, migration 1670.
//! - `PUT /copy/settings` also takes `autoCache` (`enabled`, `limitGb`, `keepFreeGb`,
//!   `keepFreePercent`, `staleDays`); `GET /copy` returns `autoCache`, the cache's status
//!   (see [`crate::copy_cache`]).

use std::collections::{BTreeMap, HashSet};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::AdminAuthed;
use crate::admin_queries as aq;
use crate::error::ApiError;
use crate::ApiState;

/// The settings key (table `settings`).
pub const SETTING: &str = "copy_to_local";

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/copy", get(overview))
        .route("/copy/settings", axum::routing::put(put_settings))
        .route("/copy/jobs", get(list_jobs).post(create_jobs))
        .route("/copy/jobs/finished", delete(clear_finished))
        .route("/copy/jobs/:id/:action", post(job_action))
        .route("/copy/files", get(list_files))
        .route("/copy/files/:id/keep", axum::routing::put(keep_file))
}

// ---- settings -----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CopySettings {
    /// The local source files are copied into (`None`: copying is not set up).
    pub destination: Option<String>,
    /// Folder of movies below the destination root.
    pub movies_folder: String,
    /// Folder of shows below the destination root.
    pub shows_folder: String,
    /// Folder per library (key: library id) overriding the two above, e.g. `{"7": "Anime"}`.
    pub library_folders: BTreeMap<String, String>,
    /// Files copied at the same time from one source. Default 1.
    pub concurrency: u32,
    /// Per source overrides of `concurrency` (key: source name).
    pub source_concurrency: BTreeMap<String, u32>,
    /// Most MB/s read in total across all copies; `None` = unlimited.
    pub bandwidth_mbps: Option<f64>,
    /// The automatic local cache (off unless an admin turns it on).
    pub auto_cache: AutoCache,
}

/// Settings of the automatic local cache. The destination is the one above (an admin picks it;
/// nothing here names a folder).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoCache {
    /// Off by default: other servers keep working as before.
    pub enabled: bool,
    /// Most GB the cached copies may use together (kept copies do not count); `None` = no limit
    /// besides the free space below.
    pub limit_gb: Option<f64>,
    /// Always leave at least this many GB free on the disk...
    pub keep_free_gb: f64,
    /// ...or this share of the disk, whichever is bigger.
    pub keep_free_percent: f64,
    /// A show nobody touched for this many days is no longer next up, so its copies are cleaned up.
    pub stale_days: u32,
}

impl Default for AutoCache {
    fn default() -> Self {
        Self {
            enabled: false,
            limit_gb: None,
            keep_free_gb: 500.0,
            keep_free_percent: 5.0,
            stale_days: 30,
        }
    }
}

const GB: f64 = 1_000_000_000.0;

impl AutoCache {
    /// Bytes the cache may use, `None` for no limit.
    pub fn limit_bytes(&self) -> Option<u64> {
        self.limit_gb.filter(|g| *g > 0.0).map(|g| (g * GB) as u64)
    }

    /// Bytes to leave free on a disk of `total` bytes: the bigger of the two settings.
    pub fn reserve_bytes(&self, total: u64) -> u64 {
        let fixed = (self.keep_free_gb.max(0.0) * GB) as u64;
        let share = (total as f64 * self.keep_free_percent.clamp(0.0, 100.0) / 100.0) as u64;
        fixed.max(share)
    }
}

impl Default for CopySettings {
    fn default() -> Self {
        Self {
            destination: None,
            movies_folder: "Movies".into(),
            shows_folder: "TV".into(),
            library_folders: BTreeMap::new(),
            concurrency: 1,
            source_concurrency: BTreeMap::new(),
            bandwidth_mbps: None,
            auto_cache: AutoCache::default(),
        }
    }
}

impl CopySettings {
    pub fn concurrency_for(&self, source: &str) -> usize {
        self.source_concurrency
            .get(source)
            .copied()
            .unwrap_or(self.concurrency)
            .clamp(1, 16) as usize
    }

    /// Bytes per second, or 0 for unlimited.
    pub fn bytes_per_sec(&self) -> u64 {
        self.bandwidth_mbps
            .filter(|m| *m > 0.0)
            .map_or(0, |m| (m * 1_048_576.0) as u64)
    }
}

pub async fn load_settings(pool: &PgPool) -> CopySettings {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(SETTING)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

fn clean_folder(f: &str) -> Result<String, ApiError> {
    let parts: Vec<String> = f
        .split('/')
        .map(sanitize)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() || f.split('/').any(|p| p.trim() == "..") {
        return Err(ApiError::bad_request(
            "folders: use a plain folder name such as Movies (no .. and not empty)",
        ));
    }
    Ok(parts.join("/"))
}

// ---- layout (Plex / Jellyfin naming) ------------------------------------------------------

/// What the file name is made of.
#[derive(Debug, Clone, Default)]
pub struct TitleInfo {
    /// `movie` or `episode`.
    pub kind: String,
    pub name: String,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub show: Option<String>,
    pub show_year: Option<i32>,
    pub library_id: Option<i64>,
    /// `movies`, `shows`, `anime` or `mixed`.
    pub library_kind: Option<String>,
}

/// A name safe as one path segment on any file system.
pub fn sanitize(s: &str) -> String {
    let mapped: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'..='\u{1f}' => ' ',
            ':' => ' ',
            c => c,
        })
        .collect();
    let joined = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.trim_matches(|c| c == '.' || c == ' ').to_owned()
}

fn with_year(name: &str, year: Option<i32>) -> String {
    match year.filter(|y| *y > 0) {
        Some(y) => format!("{} ({y})", sanitize(name)),
        None => sanitize(name),
    }
}

fn extension(src_path: &str) -> String {
    let e = src_path
        .rsplit('/')
        .next()
        .unwrap_or("")
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !e.is_empty() && e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()) {
        e
    } else {
        "mkv".into()
    }
}

/// Where a file goes below the destination root, relative with `/` separators:
/// movies `Movies/Title (Year)/Title (Year).ext`, episodes `TV/Show (Year)/Season 01/Show (Year) - S01E02 - Name.ext`.
/// The library's own folder (`libraryFolders`, else `Anime` for anime libraries) replaces the
/// movies / shows folder.
pub fn dest_path(s: &CopySettings, t: &TitleInfo, edition: Option<&str>, src_path: &str) -> String {
    let ext = extension(src_path);
    let folder = t
        .library_id
        .and_then(|id| s.library_folders.get(&id.to_string()))
        .map(|f| clean_folder(f).unwrap_or_else(|_| f.clone()))
        .unwrap_or_else(|| match (t.library_kind.as_deref(), t.kind.as_str()) {
            (Some("anime"), _) => "Anime".to_owned(),
            (_, "episode") => s.shows_folder.clone(),
            _ => s.movies_folder.clone(),
        });
    if t.kind == "episode" {
        let show = with_year(t.show.as_deref().unwrap_or(&t.name), t.show_year);
        let (sn, en) = (t.season.unwrap_or(0).max(0), t.episode.unwrap_or(0).max(0));
        let ep_name = sanitize(&t.name);
        let tail = if ep_name.is_empty() || ep_name.to_ascii_lowercase().starts_with("episode ") {
            String::new()
        } else {
            format!(" - {ep_name}")
        };
        format!("{folder}/{show}/Season {sn:02}/{show} - S{sn:02}E{en:02}{tail}.{ext}")
    } else {
        let base = with_year(&t.name, t.year);
        let ed = edition
            .map(sanitize)
            .filter(|e| !e.is_empty())
            .map(|e| format!(" {{edition-{e}}}"))
            .unwrap_or_default();
        format!("{folder}/{base}/{base}{ed}.{ext}")
    }
}

// ---- jobs ---------------------------------------------------------------------------------

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CopyJob {
    pub id: i64,
    pub batch_id: Option<i64>,
    pub title_id: i64,
    pub src_file_id: i64,
    pub src_source: String,
    pub src_path: String,
    pub dest_source: String,
    pub dest_path: String,
    pub label: String,
    pub status: String,
    pub bytes_total: i64,
    pub bytes_done: i64,
    pub attempts: i32,
    pub error: Option<String>,
    pub note: Option<String>,
    pub dest_file_id: Option<i64>,
    pub requested_by: Option<i64>,
    /// `kept` (asked for by hand) or `cached` (picked by the automatic cache).
    pub kind: String,
    pub reason: String,
    pub score: f32,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub started_at: Option<chrono::DateTime<chrono::Utc>>,
    pub finished_at: Option<chrono::DateTime<chrono::Utc>>,
}

const JOB_COLS: &str = "id, batch_id, title_id, src_file_id, src_source, src_path, dest_source, dest_path, label, status, bytes_total, bytes_done, attempts, error, note, dest_file_id, requested_by, kind, reason, score, created_at, started_at, finished_at";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyJobDto {
    pub id: String,
    pub batch_id: Option<String>,
    pub title_id: String,
    pub label: String,
    pub source: String,
    pub source_path: String,
    pub destination: String,
    pub dest_path: String,
    /// `queued`, `running`, `paused`, `done`, `failed` or `cancelled`.
    pub status: String,
    pub bytes_total: i64,
    pub bytes_done: i64,
    /// 0..1
    pub progress: f64,
    pub attempts: i32,
    pub error: Option<String>,
    /// Why a queued job is waiting ("waiting for playback to finish").
    pub note: Option<String>,
    /// `kept` (asked for by hand) or `cached` (picked by the automatic cache).
    pub kind: String,
    /// Why the cache picked it ("Next up for Joe"); empty for a kept copy.
    pub reason: String,
    pub score: f32,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub started_at: Option<chrono::DateTime<chrono::Utc>>,
    pub finished_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl From<CopyJob> for CopyJobDto {
    fn from(j: CopyJob) -> Self {
        let progress = if j.status == "done" {
            1.0
        } else if j.bytes_total > 0 {
            (j.bytes_done as f64 / j.bytes_total as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            id: j.id.to_string(),
            batch_id: j.batch_id.map(|b| b.to_string()),
            title_id: j.title_id.to_string(),
            label: j.label,
            source: j.src_source,
            source_path: j.src_path,
            destination: j.dest_source,
            dest_path: j.dest_path,
            status: j.status,
            bytes_total: j.bytes_total,
            bytes_done: j.bytes_done,
            progress,
            attempts: j.attempts,
            error: j.error,
            note: j.note,
            kind: j.kind,
            reason: j.reason,
            score: j.score,
            created_at: j.created_at,
            started_at: j.started_at,
            finished_at: j.finished_at,
        }
    }
}

/// Jobs the worker may start: copies asked for by hand first (oldest first), then the cache's, best score first (next up before recommendations).
pub async fn queued_jobs(pool: &PgPool) -> sqlx::Result<Vec<CopyJob>> {
    sqlx::query_as(&format!(
        "SELECT {JOB_COLS} FROM copy_jobs WHERE status = 'queued' ORDER BY (kind = 'cached'), score DESC, id"
    ))
    .fetch_all(pool)
    .await
}

pub async fn job(pool: &PgPool, id: i64) -> sqlx::Result<Option<CopyJob>> {
    sqlx::query_as(&format!("SELECT {JOB_COLS} FROM copy_jobs WHERE id = $1"))
        .bind(id)
        .fetch_optional(pool)
        .await
}

/// Claims a queued job (false: it was paused or cancelled meanwhile).
pub async fn start_job(pool: &PgPool, id: i64) -> sqlx::Result<bool> {
    let r = sqlx::query(
        "UPDATE copy_jobs SET status = 'running', attempts = attempts + 1, started_at = coalesce(started_at, now()), updated_at = now(), note = NULL, error = NULL
         WHERE id = $1 AND status = 'queued'",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(r.rows_affected() > 0)
}

/// Records progress and returns the job's status, so the worker notices a pause or cancel.
pub async fn report_progress(
    pool: &PgPool,
    id: i64,
    done: u64,
    total: Option<u64>,
) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar(
        "UPDATE copy_jobs SET bytes_done = $2, bytes_total = coalesce($3, bytes_total), updated_at = now() WHERE id = $1 RETURNING status",
    )
    .bind(id)
    .bind(done as i64)
    .bind(total.map(|t| t as i64))
    .fetch_optional(pool)
    .await
}

/// Puts a running job back in the queue with a note why (waiting for playback, a failed attempt).
pub async fn requeue(pool: &PgPool, id: i64, note: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE copy_jobs SET status = 'queued', note = $2, updated_at = now() WHERE id = $1 AND status = 'running'").bind(id).bind(note).execute(pool).await?;
    Ok(())
}

pub async fn fail_job(pool: &PgPool, id: i64, error: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE copy_jobs SET status = 'failed', error = $2, finished_at = now(), updated_at = now() WHERE id = $1 AND status = 'running'").bind(id).bind(error).execute(pool).await?;
    Ok(())
}

/// Per-source note for queued jobs that cannot start yet.
pub async fn set_note(pool: &PgPool, ids: &[i64], note: Option<&str>) -> sqlx::Result<()> {
    sqlx::query("UPDATE copy_jobs SET note = $2 WHERE id = ANY($1) AND status = 'queued' AND note IS DISTINCT FROM $2").bind(ids).bind(note).execute(pool).await?;
    Ok(())
}

/// A file arrived at `dest_path` of the destination source (`size` bytes): record it as a version
/// of the job's title (the remote file's release info and tracks carry over) and hide the remote
/// copy behind it. Returns the new file's id. Idempotent.
pub async fn finish_copy(pool: &PgPool, job: &CopyJob, size: u64) -> Result<i64, ApiError> {
    let mut tx = pool.begin().await?;
    let dest: i64 = sqlx::query_scalar("SELECT id FROM sources WHERE name = $1")
        .bind(&job.dest_source)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found("the destination source is gone"))?;
    type Src = (
        Value,
        Option<i64>,
        Option<String>,
        Option<chrono::DateTime<chrono::Utc>>,
    );
    let src: Option<Src> = sqlx::query_as(
        "SELECT release, duration_ms, container, probed_at FROM files WHERE id = $1",
    )
    .bind(job.src_file_id)
    .fetch_optional(&mut *tx)
    .await?;
    let (release, duration, container, probed_at) = src.unwrap_or((json!({}), None, None, None));
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO files AS f (source_id, path, size, release, title_id, state, duration_ms, container, probed_at)
         VALUES ($1, $2, $3, $4, $5, 'available', $6, $7, $8)
         ON CONFLICT (source_id, path) DO UPDATE SET size = EXCLUDED.size, release = EXCLUDED.release, title_id = EXCLUDED.title_id,
             state = 'available', suppressed = false, duration_ms = EXCLUDED.duration_ms, container = EXCLUDED.container, probed_at = EXCLUDED.probed_at
         RETURNING f.id",
    )
    .bind(dest)
    .bind(&job.dest_path)
    .bind(size as i64)
    .bind(&release)
    .bind(job.title_id)
    .bind(duration)
    .bind(&container)
    .bind(probed_at)
    .fetch_one(&mut *tx)
    .await?;
    // The probe results carry over: same bytes, same tracks (so the version has a quality label at once).
    sqlx::query("DELETE FROM streams WHERE file_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO streams (file_id, idx, kind, codec, language, channels, bitrate, width, height, hdr, is_default, pix_fmt)
         SELECT $1, idx, kind, codec, language, channels, bitrate, width, height, hdr, is_default, pix_fmt FROM streams WHERE file_id = $2",
    )
    .bind(id)
    .bind(job.src_file_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO file_shadows (file_id, shadowed_by, reason, job_id) VALUES ($1, $2, $3, $4)
         ON CONFLICT (file_id) DO UPDATE SET shadowed_by = EXCLUDED.shadowed_by, job_id = EXCLUDED.job_id, created_at = now()",
    )
    .bind(job.src_file_id)
    .bind(id)
    .bind(tachyon_catalog::REASON_COPIED_LOCALLY)
    .bind(job.id)
    .execute(&mut *tx)
    .await?;
    // The copy is kept (asked for by hand) or cached (picked by the automatic cache), as its job was.
    // A file that is already a local copy keeps the stronger of the two: a kept copy stays kept.
    sqlx::query(
        "INSERT INTO local_copies (dest_file_id, title_id, src_file_id, kind, reason, score, bytes, kept_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, CASE WHEN $4 = 'kept' THEN $8 END)
         ON CONFLICT (dest_file_id) DO UPDATE SET src_file_id = EXCLUDED.src_file_id, bytes = EXCLUDED.bytes,
             wanted_at = now(),
             kind = CASE WHEN local_copies.kind = 'kept' OR EXCLUDED.kind = 'kept' THEN 'kept' ELSE 'cached' END,
             kept_by = coalesce(EXCLUDED.kept_by, local_copies.kept_by),
             reason = CASE WHEN EXCLUDED.kind = 'cached' AND local_copies.kind = 'cached' THEN EXCLUDED.reason ELSE local_copies.reason END,
             score = CASE WHEN EXCLUDED.kind = 'cached' AND local_copies.kind = 'cached' THEN EXCLUDED.score ELSE local_copies.score END",
    )
    .bind(id)
    .bind(job.title_id)
    .bind(job.src_file_id)
    .bind(&job.kind)
    .bind(&job.reason)
    .bind(job.score)
    .bind(size as i64)
    .bind(job.requested_by)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE copy_jobs SET status = 'done', bytes_done = $2, bytes_total = $2, dest_file_id = $3, error = NULL, note = NULL, finished_at = now(), updated_at = now() WHERE id = $1")
        .bind(job.id)
        .bind(size as i64)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id)
}

// ---- creating jobs ------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewJobs {
    /// Movies, episodes, seasons and shows; seasons and shows expand to their episodes.
    title_ids: Vec<String>,
    /// Copy this version (`versions[].fileId`) instead of the best remote one. One title only.
    #[serde(default)]
    file_id: Option<String>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Queued {
    pub batch_id: Option<String>,
    pub created: usize,
    pub bytes: i64,
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub title_id: String,
    pub title: String,
    pub reason: String,
}

type LeafRow = (
    i64,
    String,
    String,
    Option<i32>,
    Option<i32>,
    Option<i32>,
    Option<String>,
    Option<i32>,
    Option<i64>,
    Option<String>,
);

/// Who wants a copy, and so what kind it is.
#[derive(Debug, Clone, PartialEq)]
pub enum Origin {
    /// An admin copied it by hand (`by`: their user id): kept until an admin says otherwise.
    Kept { by: Option<i64> },
    /// The automatic cache picked it: cleaned up when `reason` stops being true.
    Cached { reason: String, score: f32 },
}

/// Queues a copy of each of `titles` (expanded to movies and episodes) to the destination, as
/// copies kept by hand (`by` is the admin).
pub async fn queue_titles(
    pool: &PgPool,
    settings: &CopySettings,
    titles: &[i64],
    pick_file: Option<i64>,
    by: Option<i64>,
) -> Result<Queued, ApiError> {
    queue_titles_as(pool, settings, titles, pick_file, &Origin::Kept { by }).await
}

/// [`queue_titles`] for either kind. Asking by hand for something the cache already has (copied
/// or still queued) makes it a kept copy; the cache never turns a kept copy into a cached one.
pub async fn queue_titles_as(
    pool: &PgPool,
    settings: &CopySettings,
    titles: &[i64],
    pick_file: Option<i64>,
    origin: &Origin,
) -> Result<Queued, ApiError> {
    let (copy_kind, by, reason, score) = match origin {
        Origin::Kept { by } => ("kept", *by, "", 0.0f32),
        Origin::Cached { reason, score } => ("cached", None, reason.as_str(), *score),
    };
    let dest = settings.destination.clone().ok_or_else(|| {
        ApiError::bad_request("choose where copies go first (Admin > Copies > Local media)")
    })?;
    let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM sources WHERE name = $1")
        .bind(&dest)
        .fetch_optional(pool)
        .await?;
    if kind.as_deref() != Some("local") {
        return Err(ApiError::bad_request(
            "the copy destination must be a local source",
        ));
    }
    let leaves: Vec<LeafRow> = sqlx::query_as(
        "WITH RECURSIVE d AS (SELECT id FROM titles WHERE id = ANY($1) UNION SELECT t.id FROM titles t JOIN d ON t.parent_id = d.id)
         SELECT t.id, t.kind, t.name, t.year, t.episode_number, se.season_number, sh.name, sh.year,
                coalesce(t.library_id, se.library_id, sh.library_id), l.kind
         FROM titles t
         LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
         LEFT JOIN titles sh ON t.kind = 'episode' AND sh.id = se.parent_id
         LEFT JOIN libraries l ON l.id = coalesce(t.library_id, se.library_id, sh.library_id)
         WHERE t.id IN (SELECT id FROM d) AND t.kind IN ('movie', 'episode')
         ORDER BY sh.name NULLS FIRST, se.season_number, t.episode_number, t.id",
    )
    .bind(titles)
    .fetch_all(pool)
    .await?;
    if leaves.is_empty() {
        return Err(ApiError::not_found(
            "nothing to copy: no movie or episode there",
        ));
    }
    if pick_file.is_some() && leaves.len() > 1 {
        return Err(ApiError::bad_request(
            "fileId picks one version, so it needs exactly one movie or episode",
        ));
    }
    let ids: Vec<i64> = leaves.iter().map(|l| l.0).collect();
    let mut all = tachyon_catalog::versions_with_hidden(pool, &ids).await?;
    let batch: i64 = sqlx::query_scalar("SELECT coalesce(max(batch_id), 0) + 1 FROM copy_jobs")
        .fetch_one(pool)
        .await?;
    let mut out = Queued::default();
    let mut taken: HashSet<String> = HashSet::new();
    for (id, kind, name, year, episode, season, show, show_year, library_id, library_kind) in leaves
    {
        let info = TitleInfo {
            kind: kind.clone(),
            name: name.clone(),
            year,
            season,
            episode,
            show: show.clone(),
            show_year,
            library_id,
            library_kind,
        };
        let label = if kind == "episode" {
            format!(
                "{} S{:02}E{:02}",
                show.as_deref().unwrap_or(&name),
                season.unwrap_or(0),
                episode.unwrap_or(0)
            )
        } else {
            with_year(&name, year)
        };
        let skip = |reason: &str| Skipped {
            title_id: id.to_string(),
            title: label.clone(),
            reason: reason.into(),
        };
        let versions = all.remove(&id).unwrap_or_default();
        if let Some(local) = versions.iter().find(|v| v.source == dest) {
            if copy_kind == "kept" {
                sqlx::query("UPDATE local_copies SET kind = 'kept', kept_by = $2, reason = '', wanted_at = now() WHERE dest_file_id = $1 AND kind = 'cached'")
                    .bind(local.file_id)
                    .bind(by)
                    .execute(pool)
                    .await?;
            }
            out.skipped.push(skip("already on local storage"));
            continue;
        }
        let chosen = match pick_file {
            Some(f) => match versions.iter().find(|v| v.file_id == f) {
                Some(v) => v,
                None => {
                    out.skipped
                        .push(skip("that version does not belong to this title"));
                    continue;
                }
            },
            None => match tachyon_catalog::pick(&versions, |_| true) {
                Some(v) => v,
                None => {
                    out.skipped.push(skip("no available file"));
                    continue;
                }
            },
        };
        let path = dest_path(settings, &info, chosen.edition.as_deref(), &chosen.path);
        if !taken.insert(path.clone()) {
            out.skipped
                .push(skip("another copy in this batch has the same name"));
            continue;
        }
        if copy_kind == "kept" {
            // Already queued by the cache: it is wanted by hand now, so it is kept (and goes first).
            sqlx::query("UPDATE copy_jobs SET kind = 'kept', reason = '', requested_by = $3 WHERE dest_source = $1 AND dest_path = $2 AND kind = 'cached' AND status IN ('queued', 'running', 'paused')")
                .bind(&dest)
                .bind(&path)
                .bind(by)
                .execute(pool)
                .await?;
        }
        let r = sqlx::query(
            "INSERT INTO copy_jobs (batch_id, title_id, src_file_id, src_source, src_path, dest_source, dest_path, label, bytes_total, requested_by, kind, reason, score)
             SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13
             WHERE NOT EXISTS (SELECT 1 FROM copy_jobs WHERE dest_source = $6 AND dest_path = $7 AND status IN ('queued', 'running', 'paused'))
             ON CONFLICT DO NOTHING",
        )
        .bind(batch)
        .bind(id)
        .bind(chosen.file_id)
        .bind(&chosen.source)
        .bind(&chosen.path)
        .bind(&dest)
        .bind(&path)
        .bind(&label)
        .bind(chosen.size)
        .bind(by)
        .bind(copy_kind)
        .bind(reason)
        .bind(score)
        .execute(pool)
        .await?;
        if r.rows_affected() == 0 {
            out.skipped.push(skip("already queued"));
        } else {
            out.created += 1;
            out.bytes += chosen.size;
        }
    }
    if out.created > 0 {
        out.batch_id = Some(batch.to_string());
    }
    Ok(out)
}

// ---- routes -------------------------------------------------------------------------------

async fn overview(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let settings = load_settings(pool).await;
    let counts: Vec<(String, i64, i64, i64)> = sqlx::query_as("SELECT status, count(*), coalesce(sum(bytes_total), 0)::bigint, coalesce(sum(bytes_done), 0)::bigint FROM copy_jobs GROUP BY status").fetch_all(pool).await?;
    let locals: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT name, config->>'root' FROM sources WHERE kind = 'local' ORDER BY name",
    )
    .fetch_all(pool)
    .await?;
    let live = settings
        .destination
        .as_deref()
        .is_some_and(|d| st.hooks.source(d).is_some());
    let libraries: Vec<(i64, String, String)> =
        sqlx::query_as("SELECT id, name, kind FROM libraries ORDER BY name")
            .fetch_all(pool)
            .await?;
    let held: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT lc.kind, count(*), coalesce(sum(lc.bytes), 0)::bigint FROM local_copies lc
         WHERE EXISTS (SELECT 1 FROM files f WHERE f.id = lc.dest_file_id AND f.state = 'available') GROUP BY lc.kind",
    )
    .fetch_all(pool)
    .await?;
    let auto_cache = crate::copy_cache::state_json(pool).await;
    let cleaned = crate::copy_cache::recent_cleanups(pool, 50).await?;
    Ok(Json(json!({
        "settings": settings,
        "autoCache": auto_cache,
        "cleanedUp": cleaned,
        "localCopies": held.into_iter().map(|(k, n, b)| (k, json!({ "files": n, "bytes": b }))).collect::<serde_json::Map<_, _>>(),
        "destinationRunning": live,
        "localSources": locals.into_iter().map(|(n, r)| json!({ "name": n, "root": r })).collect::<Vec<_>>(),
        "libraries": libraries.into_iter().map(|(id, name, kind)| json!({ "id": id.to_string(), "name": name, "kind": kind })).collect::<Vec<_>>(),
        "counts": counts.into_iter().map(|(s, n, t, d)| (s, json!({ "jobs": n, "bytes": t, "bytesDone": d }))).collect::<serde_json::Map<_, _>>(),
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsIn {
    /// An existing local source.
    destination: Option<String>,
    /// Or a new local folder to add as a source (takes effect after a restart).
    new_root: Option<String>,
    new_name: Option<String>,
    movies_folder: Option<String>,
    shows_folder: Option<String>,
    library_folders: Option<BTreeMap<String, String>>,
    concurrency: Option<u32>,
    source_concurrency: Option<BTreeMap<String, u32>>,
    /// MB/s; `0` or null removes the cap.
    #[serde(default, deserialize_with = "some_null")]
    bandwidth_mbps: Option<Option<f64>>,
    auto_cache: Option<AutoCacheIn>,
}

/// What may change of the automatic cache's settings (absent = unchanged).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AutoCacheIn {
    enabled: Option<bool>,
    /// GB; `0` or null removes the limit.
    #[serde(default, deserialize_with = "some_null")]
    limit_gb: Option<Option<f64>>,
    keep_free_gb: Option<f64>,
    keep_free_percent: Option<f64>,
    stale_days: Option<u32>,
}

fn some_null<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<f64>>, D::Error> {
    Ok(Some(Option::<f64>::deserialize(d)?))
}

async fn put_settings(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<SettingsIn>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let mut s = load_settings(pool).await;
    let mut restart = false;
    if let Some(root) = b.new_root.as_deref().filter(|r| !r.trim().is_empty()) {
        let name = b
            .new_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or("local-media");
        crate::ops::add_local_root(&st, name, root).await?;
        s.destination = Some(name.to_owned());
        restart = true;
    } else if let Some(d) = b.destination.as_deref() {
        if d.is_empty() {
            s.destination = None;
        } else {
            let kind: Option<String> =
                sqlx::query_scalar("SELECT kind FROM sources WHERE name = $1")
                    .bind(d)
                    .fetch_optional(pool)
                    .await?;
            match kind.as_deref() {
                None => return Err(ApiError::not_found("no such source")),
                Some("local") => s.destination = Some(d.to_owned()),
                Some(_) => {
                    return Err(ApiError::bad_request(
                        "the destination must be a local source (a folder on this machine)",
                    ))
                }
            }
        }
    }
    if let Some(f) = &b.movies_folder {
        s.movies_folder = clean_folder(f)?;
    }
    if let Some(f) = &b.shows_folder {
        s.shows_folder = clean_folder(f)?;
    }
    if let Some(m) = b.library_folders {
        s.library_folders = m
            .into_iter()
            .filter(|(_, f)| !f.trim().is_empty())
            .map(|(k, f)| clean_folder(&f).map(|f| (k, f)))
            .collect::<Result<_, _>>()?;
    }
    if let Some(c) = b.concurrency {
        if !(1..=16).contains(&c) {
            return Err(ApiError::bad_request(
                "concurrency: between 1 and 16 files at a time from one source",
            ));
        }
        s.concurrency = c;
    }
    if let Some(m) = b.source_concurrency {
        if m.values().any(|c| !(1..=16).contains(c)) {
            return Err(ApiError::bad_request("sourceConcurrency: between 1 and 16"));
        }
        s.source_concurrency = m;
    }
    if let Some(m) = b.bandwidth_mbps {
        if m.is_some_and(|v| !v.is_finite() || v < 0.0) {
            return Err(ApiError::bad_request(
                "bandwidthMbps: a number of MB/s, or empty for no limit",
            ));
        }
        s.bandwidth_mbps = m.filter(|v| *v > 0.0);
    }
    if let Some(a) = b.auto_cache {
        let c = &mut s.auto_cache;
        if let Some(v) = a.limit_gb {
            if v.is_some_and(|v| !v.is_finite() || v < 0.0) {
                return Err(ApiError::bad_request(
                    "limitGb: a number of GB, or empty for no limit",
                ));
            }
            c.limit_gb = v.filter(|v| *v > 0.0);
        }
        if let Some(v) = a.keep_free_gb {
            if !v.is_finite() || v < 0.0 {
                return Err(ApiError::bad_request(
                    "keepFreeGb: a number of GB, 0 or more",
                ));
            }
            c.keep_free_gb = v;
        }
        if let Some(v) = a.keep_free_percent {
            if !v.is_finite() || !(0.0..=50.0).contains(&v) {
                return Err(ApiError::bad_request(
                    "keepFreePercent: between 0 and 50 percent of the disk",
                ));
            }
            c.keep_free_percent = v;
        }
        if let Some(v) = a.stale_days {
            if !(1..=3650).contains(&v) {
                return Err(ApiError::bad_request("staleDays: between 1 and 3650 days"));
            }
            c.stale_days = v;
        }
        if let Some(on) = a.enabled {
            if on && s.destination.is_none() {
                return Err(ApiError::bad_request(
                    "choose where copies go first (Admin > Copies > Local media), then turn the automatic cache on",
                ));
            }
            c.enabled = on;
        }
    }
    aq::set_setting(
        pool,
        SETTING,
        &serde_json::to_value(&s).map_err(|e| ApiError::internal(&e.to_string()))?,
    )
    .await?;
    Ok(Json(json!({ "settings": s, "restartRequired": restart })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JobsQuery {
    status: Option<String>,
    title_id: Option<String>,
    limit: Option<i64>,
}

async fn list_jobs(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<JobsQuery>,
) -> Result<Json<Value>, ApiError> {
    let title: Option<i64> = q.title_id.as_deref().and_then(|t| t.parse().ok());
    let statuses: Vec<String> = q
        .status
        .as_deref()
        .map(|s| s.split(',').map(str::to_owned).collect())
        .unwrap_or_default();
    let rows: Vec<CopyJob> = sqlx::query_as(&format!(
        "SELECT {JOB_COLS} FROM copy_jobs WHERE ($1::bigint IS NULL OR title_id = $1) AND (cardinality($2::text[]) = 0 OR status = ANY($2))
         ORDER BY CASE status WHEN 'running' THEN 0 WHEN 'queued' THEN 1 WHEN 'paused' THEN 2 ELSE 3 END, id DESC LIMIT $3"
    ))
    .bind(title)
    .bind(&statuses)
    .bind(q.limit.unwrap_or(300).clamp(1, 1000))
    .fetch_all(st.catalog.pool())
    .await?;
    Ok(Json(
        json!({ "jobs": rows.into_iter().map(CopyJobDto::from).collect::<Vec<_>>() }),
    ))
}

async fn create_jobs(
    State(st): State<ApiState>,
    a: AdminAuthed,
    Json(b): Json<NewJobs>,
) -> Result<(StatusCode, Json<Queued>), ApiError> {
    let pool = st.catalog.pool();
    let titles: Vec<i64> = b
        .title_ids
        .iter()
        .map(|t| {
            t.parse()
                .map_err(|_| ApiError::bad_request("titleIds: ids as text"))
        })
        .collect::<Result<_, _>>()?;
    if titles.is_empty() || titles.len() > 500 {
        return Err(ApiError::bad_request("titleIds: between 1 and 500 titles"));
    }
    let file: Option<i64> = b
        .file_id
        .as_deref()
        .map(|f| {
            f.parse()
                .map_err(|_| ApiError::bad_request("fileId: an id as text"))
        })
        .transpose()?;
    let settings = load_settings(pool).await;
    let q = queue_titles(pool, &settings, &titles, file, Some(a.0.user)).await?;
    Ok((StatusCode::CREATED, Json(q)))
}

async fn job_action(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path((id, action)): Path<(i64, String)>,
) -> Result<Json<CopyJobDto>, ApiError> {
    let pool = st.catalog.pool();
    // (allowed from, to)
    let (from, to): (&[&str], &str) = match action.as_str() {
        "pause" => (&["queued", "running"], "paused"),
        "resume" => (&["paused"], "queued"),
        "cancel" => (&["queued", "running", "paused"], "cancelled"),
        "retry" => (&["failed", "cancelled"], "queued"),
        _ => {
            return Err(ApiError::not_found(
                "no such action (pause, resume, cancel, retry)",
            ))
        }
    };
    let from: Vec<String> = from.iter().map(|s| (*s).to_owned()).collect();
    let r: Option<CopyJob> = sqlx::query_as(&format!(
        "UPDATE copy_jobs SET status = $3, updated_at = now(), note = NULL,
             error = CASE WHEN $3 IN ('queued', 'paused') THEN NULL ELSE error END,
             attempts = CASE WHEN $4 THEN 0 ELSE attempts END,
             finished_at = CASE WHEN $3 = 'cancelled' THEN now() WHEN $3 = 'queued' THEN NULL ELSE finished_at END
         WHERE id = $1 AND status = ANY($2) RETURNING {JOB_COLS}"
    ))
    .bind(id)
    .bind(&from)
    .bind(to)
    .bind(action == "retry")
    .fetch_optional(pool)
    .await?;
    match r {
        Some(j) => Ok(Json(j.into())),
        None => match job(pool, id).await? {
            None => Err(ApiError::not_found("no such copy")),
            Some(j) => Err(ApiError::conflict(&format!(
                "cannot {action} a copy that is {}",
                j.status
            ))),
        },
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct LocalCopyRow {
    pub(crate) dest_file_id: i64,
    pub(crate) title_id: i64,
    pub(crate) label: String,
    pub(crate) kind: String,
    pub(crate) reason: String,
    pub(crate) score: f32,
    pub(crate) bytes: i64,
    source: Option<String>,
    kept_by: Option<String>,
    created_at: chrono::DateTime<chrono::Utc>,
    pub(crate) wanted_at: chrono::DateTime<chrono::Utc>,
    pub(crate) last_played: Option<chrono::DateTime<chrono::Utc>>,
    /// The local file's source, its path in it and the source's folder on disk.
    pub(crate) dest_source: String,
    pub(crate) dest_path: String,
    pub(crate) root: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LocalCopyDto {
    file_id: String,
    title_id: String,
    label: String,
    /// `kept` or `cached`.
    kind: String,
    /// Plain words: "Kept by Joe", "Next up for Joe", "On 3 watchlists".
    reason: String,
    score: f32,
    bytes: i64,
    /// The remote source this copy came from, when it is still known.
    source: Option<String>,
    created_at: chrono::DateTime<chrono::Utc>,
    wanted_at: chrono::DateTime<chrono::Utc>,
    last_played: Option<chrono::DateTime<chrono::Utc>>,
}

impl From<LocalCopyRow> for LocalCopyDto {
    fn from(r: LocalCopyRow) -> Self {
        let reason = if r.kind == "kept" {
            format!("Kept by {}", r.kept_by.as_deref().unwrap_or("an admin"))
        } else if r.reason.is_empty() {
            "Picked by the automatic cache".into()
        } else {
            r.reason
        };
        Self {
            file_id: r.dest_file_id.to_string(),
            title_id: r.title_id.to_string(),
            label: r.label,
            kind: r.kind,
            reason,
            score: r.score,
            bytes: r.bytes,
            source: r.source,
            created_at: r.created_at,
            wanted_at: r.wanted_at,
            last_played: r.last_played,
        }
    }
}

/// Every copy that is on local disk, with what it is and why.
pub(crate) const LOCAL_COPIES: &str = "SELECT lc.dest_file_id, lc.title_id,
        CASE t.kind WHEN 'episode' THEN format('%s S%sE%s', coalesce(sh.name, t.name), lpad(coalesce(se.season_number, 0)::text, 2, '0'), lpad(coalesce(t.episode_number, 0)::text, 2, '0'))
                    ELSE t.name || CASE WHEN t.year IS NOT NULL THEN format(' (%s)', t.year) ELSE '' END END AS label,
        lc.kind, lc.reason, lc.score, lc.bytes, rs.name AS source, u.name AS kept_by, lc.created_at, lc.wanted_at,
        (SELECT max(w.last_played) FROM watch_state w WHERE w.title_id = lc.title_id) AS last_played,
        ls.name AS dest_source, lf.path AS dest_path, ls.config->>'root' AS root
     FROM local_copies lc
     JOIN titles t ON t.id = lc.title_id
     JOIN files lf ON lf.id = lc.dest_file_id AND lf.state = 'available'
     JOIN sources ls ON ls.id = lf.source_id
     LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
     LEFT JOIN titles sh ON t.kind = 'episode' AND sh.id = se.parent_id
     LEFT JOIN files rf ON rf.id = lc.src_file_id
     LEFT JOIN sources rs ON rs.id = rf.source_id
     LEFT JOIN users u ON u.id = lc.kept_by";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FilesQuery {
    /// `kept` or `cached`; both when absent.
    kind: Option<String>,
    limit: Option<i64>,
}

async fn list_files(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<FilesQuery>,
) -> Result<Json<Value>, ApiError> {
    if q.kind
        .as_deref()
        .is_some_and(|k| k != "kept" && k != "cached")
    {
        return Err(ApiError::bad_request("kind: kept or cached"));
    }
    let rows: Vec<LocalCopyRow> = sqlx::query_as(&format!(
        "{LOCAL_COPIES} WHERE ($1::text IS NULL OR lc.kind = $1)
         ORDER BY lc.kind, lc.score DESC, lc.created_at DESC, lc.dest_file_id LIMIT $2"
    ))
    .bind(q.kind)
    .bind(q.limit.unwrap_or(500).clamp(1, 5000))
    .fetch_all(st.catalog.pool())
    .await?;
    Ok(Json(
        json!({ "files": rows.into_iter().map(LocalCopyDto::from).collect::<Vec<_>>() }),
    ))
}

#[derive(Debug, Deserialize)]
struct KeepIn {
    kept: bool,
}

/// Keeps a copy (nothing cleans it up) or lets go of it (it becomes a cached copy that goes
/// first when the cache needs room, until the cache finds a reason to want it).
async fn keep_file(
    State(st): State<ApiState>,
    a: AdminAuthed,
    Path(id): Path<i64>,
    Json(b): Json<KeepIn>,
) -> Result<Json<LocalCopyDto>, ApiError> {
    let pool = st.catalog.pool();
    let r = if b.kept {
        sqlx::query("UPDATE local_copies SET kind = 'kept', kept_by = $2, reason = '', wanted_at = now() WHERE dest_file_id = $1")
            .bind(id)
            .bind(a.0.user)
            .execute(pool)
            .await?
    } else {
        sqlx::query("UPDATE local_copies SET kind = 'cached', reason = 'No longer kept', score = 0, wanted_at = now() WHERE dest_file_id = $1")
            .bind(id)
            .execute(pool)
            .await?
    };
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("no such copy"));
    }
    let row: LocalCopyRow = sqlx::query_as(&format!("{LOCAL_COPIES} WHERE lc.dest_file_id = $1"))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| ApiError::not_found("that copy's file is gone"))?;
    Ok(Json(row.into()))
}

async fn clear_finished(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let r = sqlx::query("DELETE FROM copy_jobs WHERE status IN ('done', 'cancelled', 'failed')")
        .execute(st.catalog.pool())
        .await?;
    Ok(Json(json!({ "removed": r.rows_affected() })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movie() -> TitleInfo {
        TitleInfo {
            kind: "movie".into(),
            name: "Alien: Resurrection".into(),
            year: Some(1997),
            ..Default::default()
        }
    }

    fn episode() -> TitleInfo {
        TitleInfo {
            kind: "episode".into(),
            name: "Pilot".into(),
            season: Some(1),
            episode: Some(2),
            show: Some("Lost".into()),
            show_year: Some(2004),
            ..Default::default()
        }
    }

    #[test]
    fn plex_naming() {
        let s = CopySettings::default();
        assert_eq!(
            dest_path(&s, &movie(), None, "/a/b/x.MKV"),
            "Movies/Alien Resurrection (1997)/Alien Resurrection (1997).mkv"
        );
        assert_eq!(dest_path(&s, &movie(), Some("Director's Cut"), "x.mp4"), "Movies/Alien Resurrection (1997)/Alien Resurrection (1997) {edition-Director's Cut}.mp4");
        assert_eq!(
            dest_path(&s, &episode(), None, "x.mkv"),
            "TV/Lost (2004)/Season 01/Lost (2004) - S01E02 - Pilot.mkv"
        );
        let mut unnamed = episode();
        unnamed.name = "Episode 2".into();
        unnamed.show_year = None;
        assert_eq!(
            dest_path(&s, &unnamed, None, "x"),
            "TV/Lost/Season 01/Lost - S01E02.mkv"
        );
    }

    #[test]
    fn library_folders_win_and_anime_defaults() {
        let mut s = CopySettings::default();
        let mut m = movie();
        m.library_id = Some(7);
        s.library_folders.insert("7".into(), "Films/4K".into());
        assert!(dest_path(&s, &m, None, "x.mkv").starts_with("Films/4K/Alien Resurrection (1997)/"));
        let mut e = episode();
        e.library_kind = Some("anime".into());
        assert!(dest_path(&s, &e, None, "x.mkv").starts_with("Anime/Lost (2004)/Season 01/"));
        s.movies_folder = "Cinema".into();
        assert!(dest_path(&s, &movie(), None, "x.mkv").starts_with("Cinema/"));
    }

    #[test]
    fn names_are_safe_path_segments() {
        assert_eq!(sanitize("a/b\\c:d*e?f\"g<h>i|j"), "a b c d e f g h i j");
        assert_eq!(sanitize("..hidden.. "), "hidden");
        assert!(clean_folder("../etc").is_err());
        assert!(clean_folder("  ").is_err());
        assert_eq!(clean_folder("Shows/Kids").unwrap(), "Shows/Kids");
        let t = TitleInfo {
            kind: "movie".into(),
            name: "../../etc/passwd".into(),
            year: None,
            ..Default::default()
        };
        let p = dest_path(&CopySettings::default(), &t, None, "x.mkv");
        assert!(!p.contains(".."), "{p}");
    }

    #[test]
    fn concurrency_and_bandwidth() {
        let mut s = CopySettings::default();
        assert_eq!(s.concurrency_for("dav"), 1);
        s.source_concurrency.insert("dav".into(), 3);
        assert_eq!(s.concurrency_for("dav"), 3);
        assert_eq!(s.concurrency_for("other"), 1);
        assert_eq!(s.bytes_per_sec(), 0);
        s.bandwidth_mbps = Some(2.0);
        assert_eq!(s.bytes_per_sec(), 2 * 1_048_576);
    }
}
