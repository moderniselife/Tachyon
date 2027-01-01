//! Subtitle search and download from OpenSubtitles.com (REST API v1). An admin saves an API key
//! (free from opensubtitles.com/consumers) and, for more than 5 downloads a day, an account.
//! Downloads are stored as WebVTT next to the playback cache and show up as subtitle tracks of
//! that file (index 2000+).

use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::AdminAuthed;
use crate::{parse_id, ApiError, ApiState, Authed};

const KEY: &str = "opensubtitles";
const DEFAULT_BASE: &str = "https://api.opensubtitles.com";
const UA: &str = concat!("Tachyon v", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    enabled: bool,
    api_key: String,
    username: String,
    password: String,
    /// For tests and mirrors.
    base_url: String,
}

impl Settings {
    fn base(&self) -> &str {
        if self.base_url.is_empty() {
            DEFAULT_BASE
        } else {
            self.base_url.trim_end_matches('/')
        }
    }
}

async fn settings(pool: &PgPool) -> Result<Settings, ApiError> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(KEY)
        .fetch_optional(pool)
        .await?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

fn public(s: &Settings) -> Value {
    json!({ "enabled": s.enabled, "hasKey": !s.api_key.is_empty(), "username": s.username, "hasPassword": !s.password.is_empty() })
}

/// What OpenSubtitles last told us about the day's download quota (20 a day on a free account).
/// Once it says "used up" nothing calls its download endpoint until the time it gave, so people
/// get an answer at once and the automatic fetches don't keep hitting a closed door.
struct Quota {
    blocked_until: Option<chrono::DateTime<chrono::Utc>>,
    remaining: Option<i64>,
}

static QUOTA: Mutex<Quota> = Mutex::new(Quota {
    blocked_until: None,
    remaining: None,
});

/// Automatic fetches leave this many downloads for people who pick a subtitle themselves.
const KEEP_FOR_PEOPLE: i64 = 5;

/// The reset time in "... will be renewed in 00 hours and 59 minutes (2027-01-01 23:59:59 UTC)".
fn parse_reset(msg: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let end = msg.find(" UTC)")?;
    let start = msg[..end].rfind('(')? + 1;
    chrono::NaiveDateTime::parse_from_str(&msg[start..end], "%Y-%m-%d %H:%M:%S")
        .ok()
        .map(|n| n.and_utc())
}

/// Until when downloads are closed after OpenSubtitles refused one with `msg`: the time it gave,
/// else the next midnight UTC for a quota message, else a short pause (a rate limit).
fn blocked_until(msg: &str, now: chrono::DateTime<chrono::Utc>) -> chrono::DateTime<chrono::Utc> {
    if let Some(t) = parse_reset(msg).filter(|t| *t > now) {
        return t;
    }
    let l = msg.to_ascii_lowercase();
    if l.contains("quota") || l.contains("allowed") {
        return (now + chrono::Duration::days(1))
            .date_naive()
            .and_hms_opt(0, 0, 0)
            .map(|n| n.and_utc())
            .unwrap_or(now + chrono::Duration::hours(1));
    }
    now + chrono::Duration::seconds(30)
}

fn quota_error(until: chrono::DateTime<chrono::Utc>) -> ApiError {
    let mut e = ApiError::unavailable(&format!(
        "Daily subtitle limit reached; subtitles you've already found still work. Try again after {} UTC.",
        until.format("%H:%M")
    ));
    e.data = Some(json!({ "resetTime": until.to_rfc3339() }));
    e
}

/// `Some(reset time)` while downloads are closed.
fn quota_closed(now: chrono::DateTime<chrono::Utc>) -> Option<chrono::DateTime<chrono::Utc>> {
    let mut q = QUOTA.lock().unwrap();
    match q.blocked_until {
        Some(t) if t > now => Some(t),
        Some(_) => {
            q.blocked_until = None;
            q.remaining = None;
            None
        }
        None => None,
    }
}

/// Whether an automatic fetch may download now: not while closed, and not into the last few
/// downloads of the day, which are kept for people picking a subtitle themselves.
fn auto_may_download(now: chrono::DateTime<chrono::Utc>) -> bool {
    quota_closed(now).is_none()
        && QUOTA
            .lock()
            .unwrap()
            .remaining
            .is_none_or(|r| r > KEEP_FOR_PEOPLE)
}

/// The login token, kept for 23 hours (OpenSubtitles tokens last 24).
static TOKEN: Mutex<Option<(String, String, Instant)>> = Mutex::new(None);

fn client() -> Result<reqwest::Client, ApiError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(UA)
        .build()
        .map_err(|e| ApiError::internal(&e.to_string()))
}

async fn call(
    s: &Settings,
    method: reqwest::Method,
    path: &str,
    query: &[(&str, String)],
    body: Option<Value>,
    token: Option<&str>,
) -> Result<Value, ApiError> {
    let mut req = client()?
        .request(method, format!("{}/api/v1{path}", s.base()))
        .header("Api-Key", &s.api_key)
        .header("Accept", "application/json")
        .query(query);
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    if let Some(b) = body {
        req = req
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(b.to_string());
    }
    let res = req.send().await.map_err(|e| {
        ApiError::bad_gateway(&format!(
            "OpenSubtitles is unreachable: {}",
            e.without_url()
        ))
    })?;
    let status = res.status();
    let bytes = res
        .bytes()
        .await
        .map_err(|e| ApiError::bad_gateway(&e.without_url().to_string()))?;
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    // A good status with a body that isn't JSON (a challenge or error page in front of the API)
    // would read as "no subtitles found"; say what happened instead.
    if status.is_success() && v.is_null() {
        tracing::warn!(
            path,
            bytes = bytes.len(),
            "OpenSubtitles answered with something that is not JSON"
        );
        return Err(ApiError::bad_gateway(
            "OpenSubtitles sent an answer Tachyon could not read",
        ));
    }
    if !status.is_success() {
        let msg = v
            .get("message")
            .or_else(|| v.get("errors").and_then(|e| e.get(0)))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        return Err(match status.as_u16() {
            401 | 403 => ApiError::bad_gateway(if msg.is_empty() {
                "OpenSubtitles refused the API key or login"
            } else {
                &msg
            }),
            406 | 429 if path == "/download" => {
                let until = blocked_until(&msg, chrono::Utc::now());
                let mut q = QUOTA.lock().unwrap();
                q.blocked_until = Some(until);
                q.remaining = Some(0);
                quota_error(until)
            }
            406 | 429 => ApiError::unavailable(if msg.is_empty() {
                "the OpenSubtitles download quota is used up for today"
            } else {
                &msg
            }),
            _ => ApiError::bad_gateway(&format!(
                "OpenSubtitles answered {status}{}",
                if msg.is_empty() {
                    String::new()
                } else {
                    format!(": {msg}")
                }
            )),
        });
    }
    if path == "/download" {
        QUOTA.lock().unwrap().remaining = v.get("remaining").and_then(Value::as_i64);
    }
    Ok(v)
}

async fn login(s: &Settings) -> Result<Option<String>, ApiError> {
    if s.username.is_empty() || s.password.is_empty() {
        return Ok(None);
    }
    if let Some((user, tok, at)) = TOKEN.lock().unwrap().clone() {
        if user == s.username && at.elapsed() < Duration::from_secs(23 * 3600) {
            return Ok(Some(tok));
        }
    }
    let v = call(
        s,
        reqwest::Method::POST,
        "/login",
        &[],
        Some(json!({ "username": s.username, "password": s.password })),
        None,
    )
    .await?;
    let tok = v
        .get("token")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_gateway("OpenSubtitles login gave no token"))?
        .to_string();
    *TOKEN.lock().unwrap() = Some((s.username.clone(), tok.clone(), Instant::now()));
    Ok(Some(tok))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    /// OpenSubtitles file id: pass to download.
    pub os_file_id: i64,
    pub language: String,
    pub release: String,
    pub downloads: i64,
    pub hearing_impaired: bool,
    pub machine_translated: bool,
    pub ai_translated: bool,
    pub trusted: bool,
    pub fps: Option<f64>,
}

/// Search results as hits, most downloaded first; trusted and human-made first on ties.
pub fn hits_from(v: &Value) -> Vec<Hit> {
    let mut out: Vec<Hit> = v
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let a = d.get("attributes")?;
            let file = a
                .get("files")
                .and_then(Value::as_array)
                .and_then(|f| f.first())?;
            Some(Hit {
                os_file_id: file.get("file_id").and_then(Value::as_i64)?,
                language: a
                    .get("language")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                release: a
                    .get("release")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .or_else(|| file.get("file_name").and_then(Value::as_str))
                    .unwrap_or("")
                    .to_string(),
                downloads: a.get("download_count").and_then(Value::as_i64).unwrap_or(0),
                hearing_impaired: a
                    .get("hearing_impaired")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                machine_translated: a
                    .get("machine_translated")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                ai_translated: a
                    .get("ai_translated")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                trusted: a
                    .get("from_trusted")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                fps: a.get("fps").and_then(Value::as_f64).filter(|f| *f > 0.0),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        (a.machine_translated || a.ai_translated)
            .cmp(&(b.machine_translated || b.ai_translated))
            .then(b.trusted.cmp(&a.trusted))
            .then(b.downloads.cmp(&a.downloads))
    });
    out
}

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/subtitles/status", get(status))
        .route("/titles/:id/subtitles/search", get(search))
        .route("/titles/:id/subtitles/download", post(download))
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/subtitles/config", get(admin_config).put(admin_put))
        .route("/subtitles/test", post(admin_test))
}

fn ready(s: &Settings) -> bool {
    s.enabled && !s.api_key.is_empty()
}

async fn status(State(state): State<ApiState>, _a: Authed) -> Result<Json<Value>, ApiError> {
    let s = settings(state.catalog.pool()).await?;
    Ok(Json(
        json!({ "enabled": ready(&s) && state.hooks.playback().is_some() }),
    ))
}

async fn configured(state: &ApiState) -> Result<Settings, ApiError> {
    let s = settings(state.catalog.pool()).await?;
    if !ready(&s) {
        return Err(ApiError::not_found(
            "subtitle downloads are not set up on this server",
        ));
    }
    Ok(s)
}

#[derive(Deserialize)]
struct SearchQ {
    /// Comma-separated ISO 639-1 codes, e.g. `en,fr`.
    lang: Option<String>,
}

/// What OpenSubtitles needs to find a title: TMDB/IMDb ids, and for episodes the show's ids plus
/// season and episode numbers.
async fn lookup(pool: &PgPool, id: i64) -> Result<Vec<(&'static str, String)>, ApiError> {
    type Row = (
        String,
        Option<i64>,
        Option<String>,
        Option<i32>,
        Option<i64>,
        Option<String>,
        Option<i32>,
        String,
        Option<i32>,
    );
    let r: Option<Row> = sqlx::query_as(
        "SELECT t.kind, t.tmdb_id, t.metadata->>'imdbId', t.episode_number, sh.tmdb_id, sh.metadata->>'imdbId', se.season_number, coalesce(sh.name, t.name), coalesce(t.year, sh.year)
         FROM titles t LEFT JOIN titles se ON se.id = t.parent_id AND t.kind = 'episode' LEFT JOIN titles sh ON sh.id = se.parent_id
         WHERE t.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((kind, tmdb, imdb, ep, show_tmdb, show_imdb, season, name, year)) = r else {
        return Err(ApiError::not_found("no such title"));
    };
    let imdb_num = |s: Option<String>| {
        s.map(|s| {
            s.trim_start_matches("tt")
                .trim_start_matches('0')
                .to_string()
        })
        .filter(|s| !s.is_empty())
    };
    let mut q: Vec<(&'static str, String)> = Vec::new();
    match kind.as_str() {
        "movie" => {
            if let Some(t) = tmdb {
                q.push(("tmdb_id", t.to_string()));
            } else if let Some(i) = imdb_num(imdb) {
                q.push(("imdb_id", i));
            } else {
                q.push(("query", name));
                if let Some(y) = year {
                    q.push(("year", y.to_string()));
                }
            }
        }
        "episode" => {
            let (Some(s), Some(e)) = (season, ep) else {
                return Err(ApiError::bad_request(
                    "this episode has no season or episode number",
                ));
            };
            if let Some(t) = show_tmdb {
                q.push(("parent_tmdb_id", t.to_string()));
            } else if let Some(i) = imdb_num(show_imdb) {
                q.push(("parent_imdb_id", i));
            } else {
                q.push(("query", name));
            }
            q.push(("season_number", s.to_string()));
            q.push(("episode_number", e.to_string()));
        }
        _ => {
            return Err(ApiError::bad_request(
                "subtitles are searched for films and episodes",
            ))
        }
    }
    Ok(q)
}

/// The same title asked for by name (and year, or season and episode) instead of by TMDB/IMDb
/// id, for when OpenSubtitles knows the show under another id and the id search finds nothing.
async fn lookup_by_name(
    pool: &PgPool,
    id: i64,
) -> Result<Option<Vec<(&'static str, String)>>, ApiError> {
    type NameRow = (String, String, Option<i32>, Option<i32>, Option<i32>);
    let r: Option<NameRow> = sqlx::query_as(
        "SELECT t.kind, coalesce(sh.name, t.name), coalesce(t.year, sh.year), se.season_number, t.episode_number
         FROM titles t LEFT JOIN titles se ON se.id = t.parent_id AND t.kind = 'episode' LEFT JOIN titles sh ON sh.id = se.parent_id
         WHERE t.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((kind, name, year, season, ep)) = r else {
        return Ok(None);
    };
    let mut q: Vec<(&'static str, String)> = vec![("query", name)];
    match (kind.as_str(), season, ep) {
        ("movie", _, _) => {
            if let Some(y) = year {
                q.push(("year", y.to_string()));
            }
        }
        ("episode", Some(s), Some(e)) => {
            q.push(("season_number", s.to_string()));
            q.push(("episode_number", e.to_string()));
        }
        _ => return Ok(None),
    }
    Ok(Some(q))
}

/// The subtitles OpenSubtitles has for a title in `lang`: by TMDB/IMDb id, and, when that finds
/// nothing and `by_name` is set (the Find subtitles search, not the automatic fetch), by name.
async fn find_hits(
    s: &Settings,
    pool: &PgPool,
    id: i64,
    lang: &str,
    by_name: bool,
) -> Result<Vec<Hit>, ApiError> {
    let ask = |mut query: Vec<(&'static str, String)>| {
        query.push(("languages", lang.to_string()));
        // The API wants its parameters in alphabetical order (it redirects otherwise).
        query.sort_by(|x, y| x.0.cmp(y.0));
        async move {
            call(s, reqwest::Method::GET, "/subtitles", &query, None, None)
                .await
                .map(|v| hits_from(&v))
        }
    };
    let by_id = lookup(pool, id).await?;
    let used_name = by_id.iter().any(|(k, _)| *k == "query");
    let hits = ask(by_id).await?;
    if !hits.is_empty() || used_name || !by_name {
        return Ok(hits);
    }
    match lookup_by_name(pool, id).await? {
        Some(q) => {
            let hits = ask(q).await?;
            tracing::info!(
                title = id,
                found = hits.len(),
                "subtitle search by name after the id search found none"
            );
            Ok(hits)
        }
        None => Ok(hits),
    }
}

fn langs(raw: Option<&str>) -> Result<String, ApiError> {
    let l: Vec<String> = raw
        .unwrap_or("en")
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if l.is_empty()
        || l.iter().any(|c| {
            !(2..=5).contains(&c.len())
                || !c.chars().all(|ch| ch.is_ascii_alphabetic() || ch == '-')
        })
    {
        return Err(ApiError::bad_request(
            "lang must be language codes like en or pt-br",
        ));
    }
    let mut l = l;
    l.sort();
    l.dedup();
    Ok(l.join(","))
}

async fn search(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Query(q): Query<SearchQ>,
) -> Result<Json<Value>, ApiError> {
    let s = configured(&state).await?;
    let tid = parse_id(&id)?;
    state.qa(&a).await?.check_title(tid).await?;
    let items = find_hits(
        &s,
        state.catalog.pool(),
        tid.0,
        &langs(q.lang.as_deref())?,
        true,
    )
    .await?;
    // what came back, so "none found" can be told from a bad lookup
    tracing::info!(title = tid.0, found = items.len(), "subtitle search");
    Ok(Json(json!({ "items": items })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DownloadBody {
    os_file_id: i64,
    language: String,
    /// The version (Tachyon file) the subtitle is for; default the title's best copy.
    file_id: Option<String>,
    /// A short label shown in track menus; default the release name.
    label: Option<String>,
}

async fn download(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<DownloadBody>,
) -> Result<Json<Value>, ApiError> {
    let s = configured(&state).await?;
    let tid = parse_id(&id)?;
    state.qa(&a).await?.check_title(tid).await?;
    let lang = langs(Some(&b.language))?;
    if lang.contains(',') {
        return Err(ApiError::bad_request("language must be one code"));
    }
    let file_id: Option<i64> = match b.file_id.as_deref() {
        Some(f) => Some(
            f.parse()
                .map_err(|_| ApiError::bad_request("fileId must be a number"))?,
        ),
        None => None,
    };
    let v = fetch_into(
        &state,
        &s,
        tid.0,
        file_id,
        b.os_file_id,
        &lang,
        b.label.clone(),
    )
    .await?;
    Ok(Json(
        json!({ "saved": true, "remaining": v.get("remaining"), "resetTime": v.get("reset_time_utc") }),
    ))
}

/// Downloads OpenSubtitles file `os_file_id` and keeps it with the title's file (`file_id`, or
/// its best copy) in `lang`. Returns OpenSubtitles' answer (download quota).
async fn fetch_into(
    state: &ApiState,
    s: &Settings,
    title: i64,
    file_id: Option<i64>,
    os_file_id: i64,
    lang: &str,
    label: Option<String>,
) -> Result<Value, ApiError> {
    let pb = state
        .hooks
        .playback()
        .ok_or_else(|| ApiError::unavailable("playback is not set up on this server"))?;
    let target: Option<(String, String)> = sqlx::query_as(
        "SELECT s.name, q.path FROM file_quality q JOIN sources s ON s.id = q.source_id
         WHERE q.title_id = $1 AND q.state = 'available' AND ($2::bigint IS NULL OR q.file_id = $2)
         ORDER BY (s.health = 'down'), q.score DESC, q.size DESC LIMIT 1",
    )
    .bind(title)
    .bind(file_id)
    .fetch_optional(state.catalog.pool())
    .await?;
    let (source, path) =
        target.ok_or_else(|| ApiError::not_found("no such version of this title"))?;
    // a subtitle already downloaded (for any title, file or profile) costs no quota
    let (v, text, file_name) = match pb.cached_provider_subtitle(os_file_id).await {
        Some((name, text)) => {
            let remaining = QUOTA.lock().unwrap().remaining;
            (
                json!({ "remaining": remaining, "cached": true }),
                text,
                Some(name).filter(|n| !n.is_empty()),
            )
        }
        None => {
            if let Some(until) = quota_closed(chrono::Utc::now()) {
                return Err(quota_error(until));
            }
            let token = login(s).await?;
            let v = call(
                s,
                reqwest::Method::POST,
                "/download",
                &[],
                Some(json!({ "file_id": os_file_id, "sub_format": "srt" })),
                token.as_deref(),
            )
            .await?;
            let link = v
                .get("link")
                .and_then(Value::as_str)
                .ok_or_else(|| ApiError::bad_gateway("OpenSubtitles gave no download link"))?;
            let res = client()?
                .get(link)
                .send()
                .await
                .map_err(|e| ApiError::bad_gateway(&e.without_url().to_string()))?;
            if !res.status().is_success() {
                return Err(ApiError::bad_gateway(&format!(
                    "the subtitle download answered {}",
                    res.status()
                )));
            }
            let bytes = res
                .bytes()
                .await
                .map_err(|e| ApiError::bad_gateway(&e.without_url().to_string()))?;
            if bytes.len() > 4 << 20 {
                return Err(ApiError::bad_gateway("the subtitle file is too big"));
            }
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let name = v
                .get("file_name")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if let Err(e) = pb
                .cache_provider_subtitle(os_file_id, name.as_deref().unwrap_or(""), &text)
                .await
            {
                tracing::warn!(os_file_id, error = %e, "could not keep the downloaded subtitle for reuse");
            }
            (v, text, name)
        }
    };
    let label = label
        .or(file_name)
        .unwrap_or_else(|| format!("OpenSubtitles {os_file_id}"));
    let label = format!("OS {}", label.trim_end_matches(".srt"));
    pb.save_downloaded(&source, &path, lang, &label, &text)
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))?;
    Ok(v)
}

/// The language a profile wants subtitles in automatically ("always on" with a preferred
/// language), when OpenSubtitles is set up on this server.
pub(crate) async fn auto_language(
    state: &ApiState,
    profile: tachyon_catalog::ProfileId,
) -> Option<String> {
    let (on, lang): (bool, Option<String>) =
        sqlx::query_as("SELECT auto_subtitles, subtitle_language FROM profiles WHERE id = $1")
            .bind(profile.0)
            .fetch_optional(state.catalog.pool())
            .await
            .ok()
            .flatten()?;
    let lang = lang.filter(|l| !l.is_empty())?;
    if !on || configured(state).await.is_err() {
        return None;
    }
    Some(lang)
}

/// Whether a subtitle list already has `lang` (two-letter, or its three-letter form).
pub(crate) fn has_language(subs: &[crate::dto::SubtitleDto], lang: &str) -> bool {
    let three = crate::ai::three_letter(lang);
    subs.iter().any(|t| {
        t.language.as_deref().is_some_and(|l| {
            let l = l.to_ascii_lowercase();
            l == lang || l.starts_with(&format!("{lang}-")) || three.is_some_and(|t3| l == t3)
        })
    })
}

/// How long an automatic fetch for a title and language is not tried again: a day when
/// OpenSubtitles had nothing (or it worked), a short while after a failure (a timeout, the
/// quota), so one bad moment doesn't leave a show without subtitles for the whole day.
const TRIED_AFTER_ANSWER: Duration = Duration::from_secs(24 * 3600);
const TRIED_AFTER_FAILURE: Duration = Duration::from_secs(30 * 60);

type TriedList = Vec<(i64, String, Instant, Duration)>;

/// True when this title and language may be tried now; records the attempt as pending (a day)
/// so a second play meanwhile doesn't start a second search. [`tried_done`] shortens it.
fn tried_gate(t: &mut TriedList, title: i64, lang: &str, now: Instant) -> bool {
    t.retain(|(_, _, at, ttl)| now.duration_since(*at) < *ttl);
    if t.iter().any(|(id, l, _, _)| *id == title && l == lang) {
        return false;
    }
    t.push((title, lang.to_owned(), now, TRIED_AFTER_ANSWER));
    true
}

fn tried_done(t: &mut TriedList, title: i64, lang: &str, failed: bool) {
    if failed {
        t.retain(|(id, l, _, _)| !(*id == title && l == lang));
        t.push((title, lang.to_owned(), Instant::now(), TRIED_AFTER_FAILURE));
    }
}

static TRIED: Mutex<TriedList> = Mutex::new(Vec::new());

/// Finds the best OpenSubtitles match for a title in `lang` and keeps it with the file. `false`
/// when there was none.
pub(crate) async fn auto_fetch(
    state: &ApiState,
    title: i64,
    file_id: Option<i64>,
    lang: &str,
) -> Result<bool, ApiError> {
    // closed for the day (or down to the downloads kept for people): don't even search
    if !auto_may_download(chrono::Utc::now()) {
        return Ok(false);
    }
    // one try per title and language a day: OpenSubtitles' download quota is small
    if !tried_gate(
        &mut TRIED.lock().expect("tried lock"),
        title,
        lang,
        Instant::now(),
    ) {
        return Ok(false);
    }
    let r = auto_fetch_once(state, title, file_id, lang).await;
    if let Err(e) = &r {
        tracing::warn!(title, lang, error = %e.message, "automatic subtitles failed; trying again in half an hour");
    }
    tried_done(
        &mut TRIED.lock().expect("tried lock"),
        title,
        lang,
        r.is_err(),
    );
    r
}

async fn auto_fetch_once(
    state: &ApiState,
    title: i64,
    file_id: Option<i64>,
    lang: &str,
) -> Result<bool, ApiError> {
    let s = configured(state).await?;
    // by name too, like the Find subtitles search: a show OpenSubtitles files under another id
    // has no hit by id, and the person then had to download it by hand
    let mut hits = find_hits(&s, state.catalog.pool(), title, &langs(Some(lang))?, true).await?;
    // best first (people-made, trusted, most downloaded); plain over hearing-impaired
    hits.sort_by_key(|h| h.machine_translated || h.ai_translated);
    let Some(best) = hits
        .iter()
        .find(|h| !h.hearing_impaired && !h.machine_translated && !h.ai_translated)
        .or_else(|| hits.first())
    else {
        tracing::info!(title, lang, "no subtitles found for the automatic fetch");
        return Ok(false);
    };
    fetch_into(
        state,
        &s,
        title,
        file_id,
        best.os_file_id,
        lang,
        Some(best.release.clone()),
    )
    .await?;
    tracing::info!(title, lang, release = %best.release, "subtitles fetched automatically");
    Ok(true)
}

async fn admin_config(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(public(&settings(state.catalog.pool()).await?)))
}

/// `{enabled?, apiKey?, username?, password?}`; empty strings clear, missing keys keep.
fn merged(cur: &Settings, b: &Value) -> Result<Settings, ApiError> {
    let mut s = cur.clone();
    if let Some(v) = b.get("enabled") {
        s.enabled = v
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("enabled must be true or false"))?;
    }
    for (k, slot) in [
        ("apiKey", &mut s.api_key),
        ("username", &mut s.username),
        ("password", &mut s.password),
    ] {
        if let Some(v) = b.get(k) {
            *slot = v
                .as_str()
                .ok_or_else(|| ApiError::bad_request(&format!("{k} must be text")))?
                .trim()
                .to_string();
        }
    }
    if let Some(v) = b.get("baseUrl") {
        s.base_url = v.as_str().unwrap_or("").trim().to_string();
    }
    Ok(s)
}

async fn admin_put(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let s = merged(&settings(pool).await?, &b)?;
    sqlx::query("INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now()) ON CONFLICT (key) DO UPDATE SET value = $2, updated_at = now()")
        .bind(KEY)
        .bind(serde_json::to_value(&s).unwrap_or_default())
        .execute(pool)
        .await?;
    *TOKEN.lock().unwrap() = None;
    Ok(Json(public(&s)))
}

/// Checks the key (`/infos/formats`) and, when an account is set, the login and its quota.
async fn admin_test(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let s = merged(&settings(state.catalog.pool()).await?, &b)?;
    if s.api_key.is_empty() {
        return Err(ApiError::bad_request("set the API key first"));
    }
    if let Err(e) = call(&s, reqwest::Method::GET, "/infos/formats", &[], None, None).await {
        return Ok(Json(json!({ "ok": false, "error": e.message })));
    }
    if s.username.is_empty() {
        return Ok(Json(json!({ "ok": true, "account": false })));
    }
    *TOKEN.lock().unwrap() = None;
    match login(&s).await {
        Ok(Some(t)) => {
            let info = call(&s, reqwest::Method::GET, "/infos/user", &[], None, Some(&t))
                .await
                .ok();
            Ok(Json(
                json!({ "ok": true, "account": true, "remaining": info.as_ref().and_then(|i| i.pointer("/data/remaining_downloads")) }),
            ))
        }
        Ok(None) => Ok(Json(json!({ "ok": true, "account": false }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.message }))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_are_ranked_and_parsed() {
        let v = json!({"data": [
            {"attributes": {"language": "en", "release": "Mt", "download_count": 900, "machine_translated": true, "files": [{"file_id": 1}]}},
            {"attributes": {"language": "en", "release": "Good.BluRay", "download_count": 50, "from_trusted": true, "fps": 23.976, "files": [{"file_id": 2, "file_name": "x.srt"}]}},
            {"attributes": {"language": "en", "release": "", "download_count": 400, "files": [{"file_id": 3, "file_name": "Named.srt"}]}},
            {"attributes": {"language": "en", "files": []}}
        ]});
        let h = hits_from(&v);
        assert_eq!(
            h.iter().map(|h| h.os_file_id).collect::<Vec<_>>(),
            [2, 3, 1]
        );
        assert_eq!(h[1].release, "Named.srt");
        assert_eq!(h[0].fps, Some(23.976));
    }

    #[test]
    fn a_failed_automatic_fetch_is_retried_soon_but_an_answer_waits_a_day() {
        let now = Instant::now();
        let mut t = TriedList::new();
        assert!(tried_gate(&mut t, 1, "en", now));
        assert!(
            !tried_gate(&mut t, 1, "en", now),
            "pending: no second search"
        );
        assert!(
            tried_gate(&mut t, 2, "en", now),
            "another title is independent"
        );
        assert!(
            !tried_gate(&mut t, 1, "en", now + Duration::from_secs(3600)),
            "an answer holds a day"
        );
        assert!(tried_gate(&mut t, 1, "en", now + TRIED_AFTER_ANSWER));
        let mut t = TriedList::new();
        assert!(tried_gate(&mut t, 1, "en", now));
        tried_done(&mut t, 1, "en", true);
        assert!(!tried_gate(&mut t, 1, "en", Instant::now()));
        assert!(tried_gate(
            &mut t,
            1,
            "en",
            Instant::now() + TRIED_AFTER_FAILURE + Duration::from_secs(1)
        ));
    }

    #[test]
    fn the_quota_reset_time_is_read_from_the_message() {
        use chrono::TimeZone;
        let now = chrono::Utc.with_ymd_and_hms(2027, 1, 1, 23, 0, 26).unwrap();
        let msg = "You have downloaded your allowed 20 subtitles for 24h.Your quota will be renewed in 00 hours and 59 minutes (2027-01-01 23:59:59 UTC) ts=1";
        let t = chrono::Utc
            .with_ymd_and_hms(2027, 1, 1, 23, 59, 59)
            .unwrap();
        assert_eq!(parse_reset(msg), Some(t));
        assert_eq!(blocked_until(msg, now), t);
        // no time given: a quota message waits for the next midnight UTC, a rate limit 30 seconds
        let midnight = chrono::Utc.with_ymd_and_hms(2027, 1, 2, 0, 0, 0).unwrap();
        assert_eq!(blocked_until("download quota used up", now), midnight);
        assert_eq!(
            blocked_until("Too many requests", now),
            now + chrono::Duration::seconds(30)
        );
        assert!(quota_error(t).message.contains("Try again after 23:59 UTC"));
    }

    #[test]
    fn automatic_fetches_stop_when_the_quota_is_closed_or_nearly_gone() {
        let now = chrono::Utc::now();
        {
            let mut q = QUOTA.lock().unwrap();
            q.blocked_until = None;
            q.remaining = Some(KEEP_FOR_PEOPLE + 1);
        }
        assert!(auto_may_download(now));
        QUOTA.lock().unwrap().remaining = Some(KEEP_FOR_PEOPLE);
        assert!(!auto_may_download(now), "the last ones are for people");
        QUOTA.lock().unwrap().blocked_until = Some(now + chrono::Duration::hours(1));
        assert_eq!(quota_closed(now), Some(now + chrono::Duration::hours(1)));
        assert!(!auto_may_download(now));
        assert!(quota_closed(now + chrono::Duration::hours(2)).is_none());
        assert!(auto_may_download(now + chrono::Duration::hours(2)));
        *QUOTA.lock().unwrap() = Quota {
            blocked_until: None,
            remaining: None,
        };
    }

    #[test]
    fn languages_are_checked() {
        assert_eq!(langs(None).unwrap(), "en");
        assert_eq!(langs(Some("fr, EN,en")).unwrap(), "en,fr");
        assert_eq!(langs(Some("pt-br")).unwrap(), "pt-br");
        assert!(langs(Some("e")).is_err());
        assert!(langs(Some("en;drop")).is_err());
    }

    #[test]
    fn secrets_stay_out_of_the_public_view() {
        let s = Settings {
            enabled: true,
            api_key: "k".into(),
            username: "u".into(),
            password: "p".into(),
            base_url: String::new(),
        };
        let p = public(&s).to_string();
        assert!(!p.contains("\"k\"") && !p.contains("\"p\""));
        assert_eq!(merged(&s, &json!({"password": ""})).unwrap().password, "");
    }
}
