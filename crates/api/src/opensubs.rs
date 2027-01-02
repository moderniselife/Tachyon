//! Subtitle search and download: from OpenSubtitles.com (REST API v1), and with it SubDL,
//! Gestdown and SubSource (see [`crate::subproviders`]). For OpenSubtitles an admin saves an API
//! key (free from opensubtitles.com/consumers) and, for more than 5 downloads a day, an
//! account. Downloads are stored as WebVTT next to the playback cache and show up as subtitle tracks of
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
use crate::subproviders::{self as providers, Config, Found, Provider, Wanted};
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
    /// The other providers.
    subdl: Config,
    gestdown: Config,
    subsource: Config,
}

impl Settings {
    fn base(&self) -> &str {
        if self.base_url.is_empty() {
            DEFAULT_BASE
        } else {
            self.base_url.trim_end_matches('/')
        }
    }

    fn os_ready(&self) -> bool {
        self.enabled && !self.api_key.is_empty()
    }

    /// Gestdown needs no account and costs no quota, so it comes on by itself where the admin
    /// already turned subtitle downloads on. A server that never set subtitles up keeps sending
    /// nothing to anyone until its admin chooses to.
    fn gestdown_on(&self) -> bool {
        self.gestdown.enabled.unwrap_or(self.enabled)
    }

    fn subdl_on(&self) -> bool {
        self.subdl.enabled.unwrap_or(!self.subdl.api_key.is_empty())
    }

    fn subsource_on(&self) -> bool {
        self.subsource
            .enabled
            .unwrap_or(!self.subsource.api_key.is_empty())
    }

    /// The saved settings of a provider that can be used, if it can.
    fn other(&self, p: Provider) -> Option<&Config> {
        let (on, c, needs_key) = match p {
            Provider::SubDl => (self.subdl_on(), &self.subdl, true),
            Provider::Gestdown => (self.gestdown_on(), &self.gestdown, false),
            Provider::SubSource => (self.subsource_on(), &self.subsource, true),
            Provider::OpenSubtitles => return None,
        };
        (on && !(needs_key && c.api_key.is_empty())).then_some(c)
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
    json!({
        "enabled": s.enabled, "hasKey": !s.api_key.is_empty(), "username": s.username, "hasPassword": !s.password.is_empty(),
        "subdl": { "enabled": s.subdl_on(), "hasKey": !s.subdl.api_key.is_empty() },
        "gestdown": { "enabled": s.gestdown_on() },
        "subsource": { "enabled": s.subsource_on(), "hasKey": !s.subsource.api_key.is_empty() },
    })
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
            429 if path == "/subtitles" => {
                let until = chrono::Utc::now() + chrono::Duration::seconds(60);
                providers::block(s.base(), "search", until);
                ApiError::unavailable("OpenSubtitles asked Tachyon to wait. Try again in a minute.")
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
    /// Pass to download. OpenSubtitles' file id; negative for the other providers.
    pub os_file_id: i64,
    pub language: String,
    pub release: String,
    pub downloads: i64,
    pub hearing_impaired: bool,
    pub machine_translated: bool,
    pub ai_translated: bool,
    pub trusted: bool,
    pub fps: Option<f64>,
    /// Where it came from, e.g. "SubDL".
    pub provider: &'static str,
}

impl Hit {
    /// An OpenSubtitles file known only by its number (what a download request carries).
    fn os(os_file_id: i64) -> Hit {
        Hit {
            os_file_id,
            language: String::new(),
            release: String::new(),
            downloads: 0,
            hearing_impaired: false,
            machine_translated: false,
            ai_translated: false,
            trusted: false,
            fps: None,
            provider: Provider::OpenSubtitles.name(),
        }
    }
}

impl From<&Found> for Hit {
    fn from(f: &Found) -> Hit {
        Hit {
            os_file_id: f.number(),
            language: f.language.clone(),
            release: f.release.clone(),
            downloads: f.downloads.unwrap_or(0),
            hearing_impaired: f.hearing_impaired,
            machine_translated: f.machine_translated,
            ai_translated: f.ai_translated,
            trusted: f.trusted,
            fps: f.fps,
            provider: f.provider.name(),
        }
    }
}

impl From<Hit> for Found {
    fn from(h: Hit) -> Found {
        Found {
            provider: Provider::OpenSubtitles,
            id: h.os_file_id.to_string(),
            language: h.language,
            release: h.release,
            downloads: Some(h.downloads),
            hearing_impaired: h.hearing_impaired,
            machine_translated: h.machine_translated,
            ai_translated: h.ai_translated,
            trusted: h.trusted,
            fps: h.fps,
        }
    }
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
                provider: Provider::OpenSubtitles.name(),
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

/// Whether any provider can be searched.
fn ready(s: &Settings) -> bool {
    s.os_ready()
        || [Provider::SubDl, Provider::Gestdown, Provider::SubSource]
            .into_iter()
            .any(|p| s.other(p).is_some())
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

/// How long one provider may take when there are others to list.
const PROVIDER_TIMEOUT: Duration = Duration::from_secs(10);

/// What the other providers need to know about a title, and the name of the file that would be
/// played (`file_id`, or the best copy), which release names are compared with.
async fn wanted(
    pool: &PgPool,
    id: i64,
    file_id: Option<i64>,
) -> Result<(Wanted, String), ApiError> {
    type Row = (
        String,
        String,
        Option<i32>,
        Option<i32>,
        Option<i32>,
        Option<i64>,
        Option<String>,
        Option<i64>,
    );
    let r: Option<Row> = sqlx::query_as(
        "SELECT t.kind, coalesce(sh.name, t.name), coalesce(t.year, sh.year), se.season_number, t.episode_number,
                CASE WHEN t.kind = 'episode' THEN sh.tmdb_id ELSE t.tmdb_id END,
                CASE WHEN t.kind = 'episode' THEN coalesce(sh.imdb_id, sh.metadata->>'imdbId') ELSE coalesce(t.imdb_id, t.metadata->>'imdbId') END,
                CASE WHEN t.kind = 'episode' THEN sh.tvdb_id ELSE t.tvdb_id END
         FROM titles t LEFT JOIN titles se ON se.id = t.parent_id AND t.kind = 'episode' LEFT JOIN titles sh ON sh.id = se.parent_id
         WHERE t.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((kind, name, year, season, ep, tmdb, imdb, tvdb)) = r else {
        return Err(ApiError::not_found("no such title"));
    };
    let episode = match kind.as_str() {
        "episode" => season.zip(ep),
        _ => None,
    };
    let path: Option<String> = sqlx::query_scalar(
        "SELECT q.path FROM file_quality q JOIN sources s ON s.id = q.source_id
         WHERE q.title_id = $1 AND q.state = 'available' AND ($2::bigint IS NULL OR q.file_id = $2)
         ORDER BY (s.health = 'down'), q.score DESC, q.size DESC LIMIT 1",
    )
    .bind(id)
    .bind(file_id)
    .fetch_optional(pool)
    .await?;
    let file = path
        .as_deref()
        .and_then(|p| p.rsplit(['/', '\\']).next())
        .unwrap_or("")
        .to_string();
    let imdb = imdb
        .and_then(|i| i.trim_start_matches("tt").parse::<u64>().ok())
        .map(|n| format!("tt{n:07}"));
    Ok((
        Wanted {
            episode,
            name,
            year,
            tmdb,
            imdb,
            tvdb,
        },
        file,
    ))
}

/// One provider's search under its time limit. `None` when it isn't asked.
async fn timed(
    p: Provider,
    limit: Option<Duration>,
    search: Option<impl std::future::Future<Output = Result<Vec<Found>, ApiError>>>,
) -> Option<Result<Vec<Found>, ApiError>> {
    let search = search?;
    Some(match limit {
        Some(limit) => tokio::time::timeout(limit, search)
            .await
            .unwrap_or_else(|_| {
                Err(ApiError::bad_gateway(&format!(
                    "{} took too long to answer",
                    p.name()
                )))
            }),
        None => search.await,
    })
}

/// Every provider's subtitles for a title in `lang`, as one list, best first. A provider that
/// fails is left out; its error is returned only when there is nothing to show. With
/// `skip_os`, OpenSubtitles is not asked (the automatic fetch when it has no downloads to spare).
async fn find_all(
    s: &Settings,
    pool: &PgPool,
    id: i64,
    file_id: Option<i64>,
    lang: &str,
    skip_os: bool,
) -> Result<Vec<Found>, ApiError> {
    // films and episodes only, and episodes need their numbers
    lookup(pool, id).await?;
    let (want, file) = wanted(pool, id, file_id).await?;
    let os = s.os_ready() && !skip_os;
    let subdl = s.other(Provider::SubDl);
    let gestdown = s
        .other(Provider::Gestdown)
        .filter(|_| want.episode.is_some());
    let subsource = s.other(Provider::SubSource);
    let asked = [os, subdl.is_some(), gestdown.is_some(), subsource.is_some()];
    let limit = (asked.iter().filter(|a| **a).count() > 1).then_some(PROVIDER_TIMEOUT);
    let os_search = os.then_some(async {
        if let Some(until) = providers::blocked(s.base(), "search") {
            return Err(ApiError::unavailable(&format!(
                "OpenSubtitles asked Tachyon to wait. Try again after {} UTC.",
                until.format("%H:%M")
            )));
        }
        let hits = find_hits(s, pool, id, lang, true).await?;
        Ok(hits.into_iter().map(Found::from).collect())
    });
    let answers = tokio::join!(
        timed(Provider::OpenSubtitles, limit, os_search),
        timed(
            Provider::SubDl,
            limit,
            subdl.map(|c| providers::subdl_search(c, &want, lang))
        ),
        timed(
            Provider::Gestdown,
            limit,
            gestdown.map(|c| providers::gestdown_search(c, &want, lang))
        ),
        timed(
            Provider::SubSource,
            limit,
            subsource.map(|c| providers::subsource_search(c, &want, lang))
        ),
    );
    let mut found = Vec::new();
    let mut failed = None;
    for (p, answer) in [
        (Provider::OpenSubtitles, answers.0),
        (Provider::SubDl, answers.1),
        (Provider::Gestdown, answers.2),
        (Provider::SubSource, answers.3),
    ] {
        match answer {
            Some(Ok(hits)) => {
                tracing::info!(
                    title = id,
                    provider = p.name(),
                    found = hits.len(),
                    "subtitle search"
                );
                found.extend(hits);
            }
            Some(Err(e)) => {
                tracing::warn!(title = id, provider = p.name(), error = %e.message, "subtitle search failed");
                failed.get_or_insert(e);
            }
            None => {}
        }
    }
    if found.is_empty() {
        if let Some(e) = failed {
            return Err(e);
        }
    }
    let closed = quota_closed(chrono::Utc::now()).map(|_| Provider::OpenSubtitles);
    let found = providers::merge(found, &file, closed);
    providers::remember(&found);
    Ok(found)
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
    let found = find_all(
        &s,
        state.catalog.pool(),
        tid.0,
        None,
        &langs(q.lang.as_deref())?,
        false,
    )
    .await?;
    let items: Vec<Hit> = found.iter().map(Hit::from).collect();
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
    let choice = if b.os_file_id < 0 {
        providers::remembered(b.os_file_id).ok_or_else(|| {
            ApiError::bad_request("That search result is too old. Search again and pick one.")
        })?
    } else {
        if !s.os_ready() {
            return Err(ApiError::not_found(
                "OpenSubtitles is not set up on this server",
            ));
        }
        Found::from(Hit::os(b.os_file_id))
    };
    let v = fetch_into(&state, &s, tid.0, file_id, &choice, &lang, b.label.clone()).await?;
    Ok(Json(
        json!({ "saved": true, "remaining": v.get("remaining"), "resetTime": v.get("reset_time_utc") }),
    ))
}

/// Downloads a search result and keeps it with the title's file (`file_id`, or its best copy)
/// in `lang`. Returns OpenSubtitles' answer (download quota); `remaining` is absent for the
/// other providers.
async fn fetch_into(
    state: &ApiState,
    s: &Settings,
    title: i64,
    file_id: Option<i64>,
    choice: &Found,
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
    let other = choice.provider != Provider::OpenSubtitles;
    let os_file_id = choice.number();
    // an archive can hold a whole season, so the other providers need to know the episode
    let episode = if other {
        wanted(state.catalog.pool(), title, file_id)
            .await?
            .0
            .episode
    } else {
        None
    };
    let key = choice.cache_key(episode);
    // a subtitle already downloaded (for any title, file or profile) is not downloaded again
    let (v, text, file_name) = match pb.cached_provider_subtitle(&key).await {
        Some((name, text)) => {
            let remaining = (!other).then(|| QUOTA.lock().unwrap().remaining).flatten();
            (
                json!({ "remaining": remaining, "cached": true }),
                text,
                Some(name).filter(|n| !n.is_empty()),
            )
        }
        None if other => {
            let c = s.other(choice.provider).ok_or_else(|| {
                ApiError::not_found(&format!(
                    "{} is not set up on this server",
                    choice.provider.name()
                ))
            })?;
            let text = providers::download(c, choice, episode).await?;
            let name = Some(choice.release.clone()).filter(|n| !n.is_empty());
            if let Err(e) = pb
                .cache_provider_subtitle(&key, name.as_deref().unwrap_or(""), &text)
                .await
            {
                tracing::warn!(provider = choice.provider.name(), error = %e, "could not keep the downloaded subtitle for reuse");
            }
            (json!({}), text, name)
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
                .cache_provider_subtitle(&key, name.as_deref().unwrap_or(""), &text)
                .await
            {
                tracing::warn!(os_file_id, error = %e, "could not keep the downloaded subtitle for reuse");
            }
            (v, text, name)
        }
    };
    let label = label.or(file_name).unwrap_or_else(|| {
        let what = if other { &choice.language } else { &choice.id };
        format!("{} {what}", choice.provider.name())
    });
    // "OS " is how every app, old ones included, knows a downloaded track
    let label = format!("OS {}", label.trim_end_matches(".srt"));
    pb.save_downloaded(&source, &path, lang, &label, &text)
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))?;
    Ok(v)
}

/// The language a profile wants subtitles in automatically ("always on" with a preferred
/// language), when a subtitle provider is set up on this server.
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

/// Finds the best match for a title in `lang` and keeps it with the file. `false`
/// when there was none.
pub(crate) async fn auto_fetch(
    state: &ApiState,
    title: i64,
    file_id: Option<i64>,
    lang: &str,
) -> Result<bool, ApiError> {
    // only OpenSubtitles, and it is closed for the day (or down to the downloads kept for
    // people): don't even search
    let s = configured(state).await?;
    let another = [Provider::SubDl, Provider::Gestdown, Provider::SubSource]
        .into_iter()
        .any(|p| s.other(p).is_some());
    if !another && !auto_may_download(chrono::Utc::now()) {
        return Ok(false);
    }
    // one try per title and language a day: download quotas are small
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
    // OpenSubtitles keeps its last downloads for people; the others carry on without it
    let spare = auto_may_download(chrono::Utc::now());
    let found = find_all(
        &s,
        state.catalog.pool(),
        title,
        file_id,
        &langs(Some(lang))?,
        !spare,
    )
    .await?;
    // the list is best first; plain over hearing-impaired and translated
    let mut usable: Vec<&Found> = found.iter().collect();
    usable.sort_by_key(|f| f.hearing_impaired || f.machine_translated || f.ai_translated);
    let mut failed = None;
    // if the best one can't be had (quota, a bad archive), try the next
    for best in usable.into_iter().take(3) {
        match fetch_into(
            state,
            &s,
            title,
            file_id,
            best,
            lang,
            Some(best.release.clone()).filter(|r| !r.is_empty()),
        )
        .await
        {
            Ok(_) => {
                tracing::info!(title, lang, provider = best.provider.name(), release = %best.release, "subtitles fetched automatically");
                return Ok(true);
            }
            Err(e) => {
                tracing::warn!(title, lang, provider = best.provider.name(), error = %e.message, "could not fetch that subtitle");
                failed = Some(e);
            }
        }
    }
    match failed {
        Some(e) => Err(e),
        // nothing, but OpenSubtitles was not asked: look again once it has downloads
        None if !spare && s.os_ready() => Err(ApiError::unavailable(
            "no subtitles found without OpenSubtitles",
        )),
        None => {
            tracing::info!(title, lang, "no subtitles found for the automatic fetch");
            Ok(false)
        }
    }
}

async fn admin_config(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(public(&settings(state.catalog.pool()).await?)))
}

/// `{enabled?, apiKey?, username?, password?, subdl?: {enabled?, apiKey?}, gestdown?:
/// {enabled?}, subsource?: {enabled?, apiKey?}}`; empty strings clear, missing keys keep.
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
    for (name, slot) in [
        ("subdl", &mut s.subdl),
        ("gestdown", &mut s.gestdown),
        ("subsource", &mut s.subsource),
    ] {
        let Some(p) = b.get(name) else { continue };
        if let Some(v) = p.get("enabled") {
            slot.enabled = Some(v.as_bool().ok_or_else(|| {
                ApiError::bad_request(&format!("{name}.enabled must be true or false"))
            })?);
        }
        for (k, field) in [
            ("apiKey", &mut slot.api_key),
            ("baseUrl", &mut slot.base_url),
        ] {
            if let Some(v) = p.get(k) {
                *field = v
                    .as_str()
                    .ok_or_else(|| ApiError::bad_request(&format!("{name}.{k} must be text")))?
                    .trim()
                    .to_string();
            }
        }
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
    fn providers_are_on_when_they_have_what_they_need() {
        let fresh = Settings::default();
        // a server that never set subtitles up sends nothing anywhere by itself
        assert!(fresh.other(Provider::Gestdown).is_none());
        let os_on = merged(&fresh, &json!({"apiKey": "test-key", "enabled": true})).unwrap();
        assert!(os_on.other(Provider::Gestdown).is_some());
        let fresh = merged(&fresh, &json!({"gestdown": {"enabled": true}})).unwrap();
        assert!(fresh.other(Provider::Gestdown).is_some());
        assert!(fresh.other(Provider::SubDl).is_none());
        assert!(fresh.other(Provider::SubSource).is_none());
        let s = merged(&fresh, &json!({"subdl": {"apiKey": "test-key"}})).unwrap();
        assert!(s.other(Provider::SubDl).is_some());
        let s = merged(&s, &json!({"subdl": {"enabled": false}})).unwrap();
        assert!(s.other(Provider::SubDl).is_none());
        // downloads switched off before there were other providers: nothing comes on by itself
        let off = merged(
            &Settings::default(),
            &json!({"apiKey": "test-key", "enabled": false}),
        )
        .unwrap();
        assert!(!ready(&off));
    }

    #[test]
    fn secrets_stay_out_of_the_public_view() {
        let s = Settings {
            enabled: true,
            api_key: "k".into(),
            username: "u".into(),
            password: "p".into(),
            base_url: String::new(),
            subdl: Config {
                api_key: "test-subdl-key".into(),
                ..Config::default()
            },
            gestdown: Config::default(),
            subsource: Config {
                api_key: "test-subsource-key".into(),
                ..Config::default()
            },
        };
        let p = public(&s).to_string();
        assert!(!p.contains("\"k\"") && !p.contains("\"p\""));
        assert!(!p.contains("test-subdl-key") && !p.contains("test-subsource-key"));
        assert_eq!(merged(&s, &json!({"password": ""})).unwrap().password, "");
    }
}
