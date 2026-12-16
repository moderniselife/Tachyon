//! Trakt.tv: per-profile linking (OAuth device flow), scrobbling and history/watchlist sync.
//!
//! An admin sets `{enabled, clientId, clientSecret}` (the secret is write-only, like Seerr's key);
//! `baseUrl` overrides `https://api.trakt.tv` (tests point it at a mock). Profiles link with a
//! code they enter at trakt.tv/activate. Playback reports become rows in `trakt_queue`, and a
//! background task sends them with retry/backoff, so Trakt being slow or down never touches
//! playback. Tokens are stored per profile and never returned by the API.

#![allow(clippy::type_complexity)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::AdminAuthed;
use crate::{ApiError, ApiState, Authed};

const KEY: &str = "trakt";
const DEFAULT_BASE: &str = "https://api.trakt.tv";
const MARGIN_USE: i64 = 300;
const MARGIN_BACKGROUND: i64 = 12 * 3600;
const MARGIN_FORCE: i64 = i32::MAX as i64;
const MAX_ATTEMPTS: i32 = 10;
const CHUNK: usize = 400;

// ---- settings -------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    enabled: bool,
    client_id: String,
    client_secret: String,
    /// Overrides `https://api.trakt.tv` (tests, proxies).
    base_url: String,
}

impl Settings {
    fn ready(&self) -> bool {
        self.enabled && !self.client_id.is_empty() && !self.client_secret.is_empty()
    }
    fn base(&self) -> &str {
        let b = self.base_url.trim_end_matches('/');
        if b.is_empty() {
            DEFAULT_BASE
        } else {
            b
        }
    }
}

async fn settings(pool: &PgPool) -> Result<Settings, sqlx::Error> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(KEY)
        .fetch_optional(pool)
        .await?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

fn public(s: &Settings) -> Value {
    let mut v = json!({ "enabled": s.enabled, "clientId": s.client_id, "hasSecret": !s.client_secret.is_empty() });
    if !s.base_url.is_empty() {
        v["baseUrl"] = json!(s.base_url);
    }
    v
}

/// `{enabled?, clientId?, clientSecret?, baseUrl?}`; an empty secret clears it, a missing one keeps it.
fn merged(cur: &Settings, b: &Value) -> Result<Settings, ApiError> {
    let mut s = cur.clone();
    if let Some(v) = b.get("enabled") {
        s.enabled = v
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("enabled must be true or false"))?;
    }
    if let Some(v) = b.get("clientId") {
        s.client_id = v
            .as_str()
            .ok_or_else(|| ApiError::bad_request("clientId must be text"))?
            .trim()
            .to_string();
    }
    if let Some(v) = b.get("clientSecret") {
        s.client_secret = v
            .as_str()
            .ok_or_else(|| ApiError::bad_request("clientSecret must be text"))?
            .trim()
            .to_string();
    }
    if let Some(v) = b.get("baseUrl") {
        let u = v
            .as_str()
            .ok_or_else(|| ApiError::bad_request("baseUrl must be text"))?
            .trim()
            .trim_end_matches('/')
            .to_string();
        if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
            return Err(ApiError::bad_request(
                "baseUrl must start with http:// or https://",
            ));
        }
        s.base_url = u;
    }
    Ok(s)
}

// ---- the Trakt client -----------------------------------------------------------------------

struct Reply {
    status: u16,
    body: Value,
    retry_after: Option<u64>,
}

/// Why a call failed, in the terms the queue and the sync care about.
#[derive(Debug)]
enum TErr {
    /// 429: wait this many seconds.
    Rate(u64),
    /// 401/403: the token (or the app's client id) was refused.
    Auth,
    /// Any other 4xx: retrying won't help.
    Fatal(String),
    /// 5xx or the network: try again later.
    Retry(String),
}

impl TErr {
    fn msg(&self) -> String {
        match self {
            TErr::Rate(s) => format!("Trakt is rate limiting (retry in {s}s)"),
            TErr::Auth => "Trakt refused the login; link the profile again".into(),
            TErr::Fatal(m) | TErr::Retry(m) => m.clone(),
        }
    }
}

struct Tk {
    s: Settings,
    http: reqwest::Client,
}

impl Tk {
    fn new(s: Settings) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent("Tachyon")
            .build()
            .unwrap_or_default();
        Self { s, http }
    }

    /// One request. Never puts a secret or a URL in an error.
    async fn send(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Reply, TErr> {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.s.base()))
            .header("trakt-api-version", "2")
            .header("trakt-api-key", &self.s.client_id);
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        if let Some(b) = body {
            req = req
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(b.to_string());
        }
        let res = req
            .send()
            .await
            .map_err(|e| TErr::Retry(format!("Trakt is unreachable: {}", e.without_url())))?;
        let status = res.status().as_u16();
        let retry_after = res
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse().ok());
        let bytes = res
            .bytes()
            .await
            .map_err(|e| TErr::Retry(format!("Trakt is unreachable: {}", e.without_url())))?;
        Ok(Reply {
            status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            retry_after,
        })
    }

    async fn api(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Value, TErr> {
        classify(self.send(method, path, token, body).await?)
    }

    /// A GET that waits out a short rate limit (sync runs in the background).
    async fn get(&self, path: &str, token: &str) -> Result<Value, TErr> {
        let mut tries = 0;
        loop {
            match self.api(Method::GET, path, Some(token), None).await {
                Err(TErr::Rate(s)) if tries < 3 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_secs(s.clamp(1, 30))).await;
                }
                r => return r,
            }
        }
    }
}

fn classify(r: Reply) -> Result<Value, TErr> {
    match r.status {
        200..=299 => Ok(r.body),
        401 | 403 => Err(TErr::Auth),
        429 => Err(TErr::Rate(r.retry_after.unwrap_or(10).clamp(1, 3600))),
        500..=599 => Err(TErr::Retry(format!("Trakt answered {}", r.status))),
        s => Err(TErr::Fatal(format!("Trakt answered {s}"))),
    }
}

// ---- tokens ---------------------------------------------------------------------------------

/// Refresh tokens are single use, so refreshes are serialised.
static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The profile's access token, refreshed first when it expires within `margin` seconds.
async fn token_for(pool: &PgPool, tk: &Tk, profile: i64, margin: i64) -> Result<String, TErr> {
    let _guard = REFRESH.lock().await;
    let row: Option<(String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT access_token, refresh_token, expires_at FROM trakt_links WHERE profile_id = $1",
    )
    .bind(profile)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let Some((access, refresh, expires)) = row else {
        return Err(TErr::Fatal("this profile is not linked to Trakt".into()));
    };
    if expires > Utc::now() + chrono::Duration::seconds(margin) {
        return Ok(access);
    }
    let body = json!({
        "refresh_token": refresh, "client_id": tk.s.client_id, "client_secret": tk.s.client_secret,
        "redirect_uri": "urn:ietf:wg:oauth:2.0:oob", "grant_type": "refresh_token",
    });
    let r = tk
        .send(Method::POST, "/oauth/token", None, Some(&body))
        .await?;
    match r.status {
        200..=299 => {
            let (Some(a), Some(rt)) = (
                r.body["access_token"].as_str(),
                r.body["refresh_token"].as_str(),
            ) else {
                return Err(TErr::Retry("Trakt sent no tokens".into()));
            };
            let secs = r.body["expires_in"].as_i64().unwrap_or(86_400);
            sqlx::query("UPDATE trakt_links SET access_token = $2, refresh_token = $3, expires_at = now() + make_interval(secs => $4), error = NULL WHERE profile_id = $1")
                .bind(profile)
                .bind(a)
                .bind(rt)
                .bind(secs as f64)
                .execute(pool)
                .await
                .map_err(db)?;
            Ok(a.to_string())
        }
        400 | 401 | 403 => {
            let _ = sqlx::query("UPDATE trakt_links SET error = $2 WHERE profile_id = $1")
                .bind(profile)
                .bind("Trakt refused the saved login; link this profile again")
                .execute(pool)
                .await;
            Err(TErr::Auth)
        }
        _ => Err(classify(r)
            .err()
            .unwrap_or(TErr::Retry("Trakt did not refresh the login".into()))),
    }
}

fn db(e: sqlx::Error) -> TErr {
    TErr::Retry(format!("database: {e}"))
}

// ---- identifying titles ---------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) enum IdKey {
    #[default]
    None,
    Tmdb(i64),
    Imdb(String),
    Tvdb(i64),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Ids {
    pub(crate) tmdb: Option<i64>,
    pub(crate) imdb: Option<String>,
    pub(crate) tvdb: Option<i64>,
}

impl Ids {
    pub(crate) fn new(tmdb: Option<i64>, imdb: Option<String>, tvdb: Option<i64>) -> Self {
        Self {
            tmdb,
            imdb: imdb.filter(|s| !s.is_empty()),
            tvdb,
        }
    }
    fn from_trakt(v: &Value) -> Self {
        let ids = &v["ids"];
        Self::new(
            ids["tmdb"].as_i64(),
            ids["imdb"].as_str().map(str::to_owned),
            ids["tvdb"].as_i64(),
        )
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.tmdb.is_none() && self.imdb.is_none() && self.tvdb.is_none()
    }
    pub(crate) fn keys(&self) -> Vec<IdKey> {
        let mut k = Vec::new();
        if let Some(t) = self.tmdb {
            k.push(IdKey::Tmdb(t));
        }
        if let Some(i) = &self.imdb {
            k.push(IdKey::Imdb(i.clone()));
        }
        if let Some(t) = self.tvdb {
            k.push(IdKey::Tvdb(t));
        }
        k
    }
    fn json(&self) -> Value {
        let mut o = serde_json::Map::new();
        if let Some(t) = self.tmdb {
            o.insert("tmdb".into(), json!(t));
        }
        if let Some(i) = &self.imdb {
            o.insert("imdb".into(), json!(i));
        }
        if let Some(t) = self.tvdb {
            o.insert("tvdb".into(), json!(t));
        }
        Value::Object(o)
    }
}

type ScrobbleRow = (
    String,
    String,
    Option<i32>,
    Option<i64>,
    Option<String>,
    Option<i64>,
    Option<i32>,
    Option<i32>,
    Option<String>,
    Option<i32>,
    Option<i64>,
    Option<String>,
    Option<i64>,
);

/// The Trakt object for a movie or episode (without progress), or none for other kinds.
async fn trakt_object(pool: &PgPool, title: i64) -> Result<Option<Value>, sqlx::Error> {
    let r: Option<ScrobbleRow> = sqlx::query_as(
        "SELECT t.kind, t.name, t.year, t.tmdb_id, COALESCE(t.imdb_id, t.metadata->>'imdbId'), t.tvdb_id, t.episode_number,
                CASE WHEN p.kind = 'season' THEN p.season_number ELSE t.season_number END,
                s.name, s.year, s.tmdb_id, COALESCE(s.imdb_id, s.metadata->>'imdbId'), s.tvdb_id
         FROM titles t
         LEFT JOIN titles p ON p.id = t.parent_id
         LEFT JOIN titles s ON s.id = CASE WHEN p.kind = 'season' THEN p.parent_id ELSE p.id END
         WHERE t.id = $1",
    )
    .bind(title)
    .fetch_optional(pool)
    .await?;
    let Some((
        kind,
        name,
        year,
        tmdb,
        imdb,
        tvdb,
        number,
        season,
        sname,
        syear,
        stmdb,
        simdb,
        stvdb,
    )) = r
    else {
        return Ok(None);
    };
    let with_ids = |name: &str, year: Option<i32>, ids: &Ids| {
        let mut o = json!({ "title": name });
        if let Some(y) = year {
            o["year"] = json!(y);
        }
        if !ids.is_empty() {
            o["ids"] = ids.json();
        }
        o
    };
    Ok(match kind.as_str() {
        "movie" => Some(json!({ "movie": with_ids(&name, year, &Ids::new(tmdb, imdb, tvdb)) })),
        "episode" => {
            let (Some(season), Some(number), Some(sname)) = (season, number, sname) else {
                return Ok(None);
            };
            Some(
                json!({ "show": with_ids(&sname, syear, &Ids::new(stmdb, simdb, stvdb)), "episode": { "season": season, "number": number } }),
            )
        }
        _ => None,
    })
}

// ---- scrobbling -----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Playing (also unpausing, and the periodic progress report while playing).
    Start,
    Pause,
    Stop,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Phase::Start => "start",
            Phase::Pause => "pause",
            Phase::Stop => "stop",
        }
    }
}

/// Reports a playback event to Trakt's queue without waiting and without ever failing:
/// call it from the playback handlers. Profiles that aren't linked cost one lookup.
pub fn scrobble(
    pool: &PgPool,
    profile: i64,
    title: i64,
    phase: Phase,
    position_ms: i64,
    duration_ms: Option<i64>,
) {
    let pool = pool.clone();
    tokio::spawn(async move {
        if let Err(e) = record(&pool, profile, title, phase, position_ms, duration_ms).await {
            tracing::debug!("trakt: could not queue a scrobble: {e}");
        }
    });
}

/// Queues the scrobble for an event, unless the profile isn't linked, scrobbling is off, or the
/// event repeats the last one (progress reports arrive every few seconds; Trakt wants state changes).
pub async fn record(
    pool: &PgPool,
    profile: i64,
    title: i64,
    phase: Phase,
    position_ms: i64,
    duration_ms: Option<i64>,
) -> Result<bool, sqlx::Error> {
    let link: Option<(bool, Option<String>, Option<i64>, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT scrobble, last_action, last_title_id, last_sent_at FROM trakt_links WHERE profile_id = $1").bind(profile).fetch_optional(pool).await?;
    let Some((on, last_action, last_title, last_at)) = link else {
        return Ok(false);
    };
    let Some(duration) = duration_ms.filter(|d| *d > 0) else {
        return Ok(false);
    };
    if !on {
        return Ok(false);
    }
    let same_title = last_title == Some(title);
    let repeat = phase != Phase::Stop
        && same_title
        && last_action.as_deref() == Some(phase.name())
        && (phase == Phase::Pause
            || last_at.is_some_and(|t| Utc::now() - t < chrono::Duration::minutes(10)));
    if repeat {
        return Ok(false);
    }
    let Some(mut body) = trakt_object(pool, title).await? else {
        return Ok(false);
    };
    body["progress"] = json!(
        ((position_ms.max(0) as f64 * 10_000.0 / duration as f64).round() / 100.0)
            .clamp(0.0, 100.0)
    );
    sqlx::query("INSERT INTO trakt_queue (profile_id, action, payload) VALUES ($1, $2, $3)")
        .bind(profile)
        .bind(phase.name())
        .bind(body)
        .execute(pool)
        .await?;
    if phase == Phase::Stop {
        sqlx::query("UPDATE trakt_links SET last_action = NULL, last_title_id = NULL, last_sent_at = NULL WHERE profile_id = $1").bind(profile).execute(pool).await?;
    } else {
        sqlx::query("UPDATE trakt_links SET last_action = $2, last_title_id = $3, last_sent_at = now() WHERE profile_id = $1").bind(profile).bind(phase.name()).bind(title).execute(pool).await?;
    }
    Ok(true)
}

enum Outcome {
    Done,
    Drop(String),
    Rate(u64),
    Retry(String),
}

async fn send_scrobble(
    pool: &PgPool,
    tk: &Tk,
    profile: i64,
    action: &str,
    payload: &Value,
) -> Outcome {
    let path = format!("/scrobble/{action}");
    let mut forced = false;
    loop {
        let token = match token_for(
            pool,
            tk,
            profile,
            if forced { MARGIN_FORCE } else { MARGIN_USE },
        )
        .await
        {
            Ok(t) => t,
            Err(TErr::Auth) => return Outcome::Drop("login refused".into()),
            Err(TErr::Fatal(m)) => return Outcome::Drop(m),
            Err(TErr::Rate(s)) => return Outcome::Rate(s),
            Err(TErr::Retry(m)) => return Outcome::Retry(m),
        };
        match tk
            .send(Method::POST, &path, Some(&token), Some(payload))
            .await
        {
            Err(TErr::Retry(m)) => return Outcome::Retry(m),
            Err(e) => return Outcome::Retry(e.msg()),
            Ok(r) => match r.status {
                200..=299 | 409 => return Outcome::Done,
                401 if !forced => forced = true,
                401 | 403 => {
                    let _ = sqlx::query("UPDATE trakt_links SET error = $2 WHERE profile_id = $1")
                        .bind(profile)
                        .bind("Trakt refused the saved login; link this profile again")
                        .execute(pool)
                        .await;
                    return Outcome::Drop("login refused".into());
                }
                429 => return Outcome::Rate(r.retry_after.unwrap_or(10).clamp(1, 3600)),
                500..=599 => return Outcome::Retry(format!("Trakt answered {}", r.status)),
                s => return Outcome::Drop(format!("Trakt answered {s}")),
            },
        }
    }
}

/// Sends the scrobbles that are due, oldest first, one profile's rows in order. Rate limits and
/// outages push a row back (the rest of that profile's rows wait behind it). Returns how many
/// left the queue.
pub async fn process_queue(pool: &PgPool) -> usize {
    let _ = sqlx::query("DELETE FROM trakt_queue WHERE created_at < now() - interval '24 hours' OR (action <> 'stop' AND created_at < now() - interval '30 minutes')").execute(pool).await;
    let Ok(s) = settings(pool).await else {
        return 0;
    };
    if !s.ready() {
        return 0;
    }
    let rows: Vec<(i64, i64, String, Value, i32)> = sqlx::query_as(
        "SELECT q.id, q.profile_id, q.action, q.payload, q.attempts FROM trakt_queue q
         WHERE q.next_attempt_at <= now()
           AND NOT EXISTS (SELECT 1 FROM trakt_queue o WHERE o.profile_id = q.profile_id AND o.id < q.id AND o.next_attempt_at > now())
         ORDER BY q.id LIMIT 50",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let tk = Tk::new(s);
    let mut blocked: HashSet<i64> = HashSet::new();
    let mut done = 0;
    for (id, profile, action, payload, attempts) in rows {
        if blocked.contains(&profile) {
            continue;
        }
        let delay = match send_scrobble(pool, &tk, profile, &action, &payload).await {
            Outcome::Done => None,
            Outcome::Drop(why) => {
                tracing::debug!("trakt: dropped a {action} scrobble: {why}");
                None
            }
            Outcome::Rate(secs) => Some((secs as i64, true)),
            Outcome::Retry(why) => {
                tracing::debug!("trakt: will retry a {action} scrobble: {why}");
                Some(((5i64 << attempts.clamp(0, 10)).min(3600), false))
            }
        };
        match delay {
            None => {
                let _ = sqlx::query("DELETE FROM trakt_queue WHERE id = $1")
                    .bind(id)
                    .execute(pool)
                    .await;
                done += 1;
            }
            Some((secs, rate)) => {
                if attempts + 1 >= MAX_ATTEMPTS {
                    let _ = sqlx::query("DELETE FROM trakt_queue WHERE id = $1")
                        .bind(id)
                        .execute(pool)
                        .await;
                    done += 1;
                } else {
                    let _ = sqlx::query("UPDATE trakt_queue SET attempts = attempts + 1, next_attempt_at = now() + make_interval(secs => $2) WHERE id = $1").bind(id).bind(secs as f64).execute(pool).await;
                }
                blocked.insert(profile);
                if rate {
                    // The limit is the app's, not the profile's: stop for now.
                    break;
                }
            }
        }
    }
    done
}

// ---- sync -----------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    pub imported_movies: i64,
    pub imported_episodes: i64,
    pub exported_movies: i64,
    pub exported_episodes: i64,
    pub watchlist_added: i64,
    /// Watched on Trakt but not in this library.
    pub not_in_library: i64,
    /// Watched here, but with no id Trakt could match.
    pub skipped: i64,
}

#[derive(Debug, Default)]
struct TraktShow {
    ids: Ids,
    /// (season, episode, watched_at)
    episodes: Vec<(i32, i32, Option<DateTime<Utc>>)>,
}

fn when(v: &Value) -> Option<DateTime<Utc>> {
    v["last_watched_at"]
        .as_str()
        .or_else(|| v["listed_at"].as_str())
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc))
}

fn parse_movies(v: &Value) -> Vec<(Ids, Option<DateTime<Utc>>)> {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|i| (Ids::from_trakt(&i["movie"]), when(i)))
                .filter(|(ids, _)| !ids.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn parse_shows(v: &Value) -> Vec<TraktShow> {
    let Some(a) = v.as_array() else {
        return Vec::new();
    };
    a.iter()
        .map(|i| {
            let mut s = TraktShow {
                ids: Ids::from_trakt(&i["show"]),
                episodes: Vec::new(),
            };
            for season in i["seasons"].as_array().into_iter().flatten() {
                let Some(sn) = season["number"].as_i64() else {
                    continue;
                };
                for e in season["episodes"].as_array().into_iter().flatten() {
                    if let Some(en) = e["number"].as_i64() {
                        s.episodes.push((sn as i32, en as i32, when(e)));
                    }
                }
            }
            s
        })
        .filter(|s| !s.ids.is_empty())
        .collect()
}

fn id_lists(all: &[&Ids]) -> (Vec<i64>, Vec<String>, Vec<i64>) {
    let mut tmdb = Vec::new();
    let mut imdb = Vec::new();
    let mut tvdb = Vec::new();
    for i in all {
        tmdb.extend(i.tmdb);
        imdb.extend(i.imdb.clone());
        tvdb.extend(i.tvdb);
    }
    (tmdb, imdb, tvdb)
}

/// Library titles of `kind` that any of the Trakt ids point at: id key -> title id.
pub(crate) async fn local_by_ids(
    pool: &PgPool,
    kind: &str,
    all: &[&Ids],
) -> Result<HashMap<IdKey, i64>, sqlx::Error> {
    let (tmdb, imdb, tvdb) = id_lists(all);
    let rows: Vec<(i64, Option<i64>, Option<String>, Option<i64>)> = sqlx::query_as(
        "SELECT id, tmdb_id, COALESCE(imdb_id, metadata->>'imdbId'), tvdb_id FROM titles
         WHERE kind = $1 AND (tmdb_id = ANY($2) OR imdb_id = ANY($3) OR metadata->>'imdbId' = ANY($3) OR tvdb_id = ANY($4))
         ORDER BY id DESC",
    )
    .bind(kind)
    .bind(&tmdb)
    .bind(&imdb)
    .bind(&tvdb)
    .fetch_all(pool)
    .await?;
    let mut m = HashMap::new();
    for (id, t, i, v) in rows {
        for k in Ids::new(t, i, v).keys() {
            m.insert(k, id);
        }
    }
    Ok(m)
}

pub(crate) fn find(m: &HashMap<IdKey, i64>, ids: &Ids) -> Option<i64> {
    ids.keys().iter().find_map(|k| m.get(k).copied())
}

pub(crate) async fn import_played(
    pool: &PgPool,
    profile: i64,
    items: &[(i64, Option<DateTime<Utc>>)],
) -> Result<i64, sqlx::Error> {
    let mut seen = HashSet::new();
    let items: Vec<_> = items.iter().filter(|(t, _)| seen.insert(*t)).collect();
    let mut n = 0;
    for chunk in items.chunks(2000) {
        let ids: Vec<i64> = chunk.iter().map(|(t, _)| *t).collect();
        let at: Vec<DateTime<Utc>> = chunk
            .iter()
            .map(|(_, w)| w.unwrap_or_else(Utc::now))
            .collect();
        n += sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played)
             SELECT $1, x.t, 0, true, 1, x.w FROM unnest($2::bigint[], $3::timestamptz[]) AS x(t, w)
             ON CONFLICT (profile_id, title_id) DO UPDATE SET
                 position_ms = 0, played = true, play_count = GREATEST(watch_state.play_count, 1),
                 last_played = COALESCE(watch_state.last_played, EXCLUDED.last_played), updated_at = now()
             WHERE NOT watch_state.played",
        )
        .bind(profile)
        .bind(&ids)
        .bind(&at)
        .execute(pool)
        .await?
        .rows_affected() as i64;
    }
    Ok(n)
}

/// Trakt's watched films and shows, by TMDB id, as this profile's "trakt" outside watches
/// (replacing the last sync's).
async fn keep_outside(
    pool: &PgPool,
    profile: i64,
    movies: &Value,
    shows: &Value,
) -> Result<(), sqlx::Error> {
    let mut kinds: Vec<&str> = vec![];
    let mut ids: Vec<i64> = vec![];
    let mut names: Vec<String> = vec![];
    let mut plays: Vec<i32> = vec![];
    let mut last: Vec<Option<DateTime<Utc>>> = vec![];
    let mut seen = HashSet::new();
    for (list, key, kind) in [(movies, "movie", "movie"), (shows, "show", "tv")] {
        for i in list.as_array().into_iter().flatten() {
            let it = &i[key];
            let (Some(tmdb), Some(name)) = (it["ids"]["tmdb"].as_i64(), it["title"].as_str())
            else {
                continue;
            };
            if !seen.insert((kind, tmdb)) {
                continue;
            }
            kinds.push(kind);
            ids.push(tmdb);
            names.push(name.to_string());
            plays.push(i["plays"].as_i64().unwrap_or(1).clamp(1, 100_000) as i32);
            last.push(when(i));
        }
    }
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM outside_watches WHERE profile_id = $1 AND source = 'trakt'")
        .bind(profile)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO outside_watches (profile_id, source, media_type, tmdb_id, title, plays, last_watched)
         SELECT $1, 'trakt', x.k, x.t, x.n, x.p, x.l
           FROM unnest($2::text[], $3::bigint[], $4::text[], $5::int[], $6::timestamptz[]) AS x(k, t, n, p, l)",
    )
    .bind(profile)
    .bind(&kinds)
    .bind(&ids)
    .bind(&names)
    .bind(&plays)
    .bind(&last)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

fn err_text(e: TErr) -> String {
    e.msg()
}

/// Trakt <-> this profile's watched state (and, when asked, the watchlist), both directions,
/// by tmdb/imdb/tvdb ids. Idempotent: what's already on both sides is left alone.
pub async fn sync_profile(pool: &PgPool, profile: i64) -> Result<SyncResult, String> {
    let s = settings(pool).await.map_err(|e| e.to_string())?;
    if !s.ready() {
        return Err("Trakt is not set up on this server".into());
    }
    let tk = Tk::new(s);
    let watchlist: bool =
        sqlx::query_scalar("SELECT sync_watchlist FROM trakt_links WHERE profile_id = $1")
            .bind(profile)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("this profile is not linked to Trakt")?;
    let token = token_for(pool, &tk, profile, MARGIN_USE)
        .await
        .map_err(err_text)?;
    let dberr = |e: sqlx::Error| format!("database: {e}");
    let mut out = SyncResult::default();

    let raw_movies = tk
        .get("/sync/watched/movies", &token)
        .await
        .map_err(err_text)?;
    let raw_shows = tk
        .get("/sync/watched/shows", &token)
        .await
        .map_err(err_text)?;
    let t_movies = parse_movies(&raw_movies);
    let t_shows = parse_shows(&raw_shows);
    // everything it has watched, the library's or not, says what it likes (`history_import`)
    keep_outside(pool, profile, &raw_movies, &raw_shows)
        .await
        .map_err(dberr)?;

    // -- import: what Trakt has watched, for titles in this library
    let movie_ids: Vec<&Ids> = t_movies.iter().map(|m| &m.0).collect();
    let local_movies = local_by_ids(pool, "movie", &movie_ids)
        .await
        .map_err(dberr)?;
    let mut play: Vec<(i64, Option<DateTime<Utc>>)> = Vec::new();
    for (ids, at) in &t_movies {
        match find(&local_movies, ids) {
            Some(t) => play.push((t, *at)),
            None => out.not_in_library += 1,
        }
    }
    out.imported_movies = import_played(pool, profile, &play).await.map_err(dberr)?;

    let show_ids: Vec<&Ids> = t_shows.iter().map(|m| &m.ids).collect();
    let local_shows = local_by_ids(pool, "show", &show_ids).await.map_err(dberr)?;
    let wanted: Vec<i64> = local_shows
        .values()
        .copied()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let eps: Vec<(i64, i32, i32, i64)> = sqlx::query_as(
        "SELECT CASE WHEN p.kind = 'season' THEN p.parent_id ELSE p.id END,
                CASE WHEN p.kind = 'season' THEN p.season_number ELSE e.season_number END, e.episode_number, e.id
         FROM titles e JOIN titles p ON p.id = e.parent_id
         WHERE e.kind = 'episode' AND (p.id = ANY($1) OR p.parent_id = ANY($1))",
    )
    .bind(&wanted)
    .fetch_all(pool)
    .await
    .map_err(dberr)?
    .into_iter()
    .filter_map(|(sh, se, en, id): (i64, Option<i32>, Option<i32>, i64)| Some((sh, se?, en?, id)))
    .collect();
    let by_num: HashMap<(i64, i32, i32), i64> = eps
        .iter()
        .map(|(sh, se, en, id)| ((*sh, *se, *en), *id))
        .collect();
    let mut play: Vec<(i64, Option<DateTime<Utc>>)> = Vec::new();
    for sh in &t_shows {
        match find(&local_shows, &sh.ids) {
            Some(local) => {
                for (se, en, at) in &sh.episodes {
                    match by_num.get(&(local, *se, *en)) {
                        Some(id) => play.push((*id, *at)),
                        None => out.not_in_library += 1,
                    }
                }
            }
            None => out.not_in_library += sh.episodes.len() as i64,
        }
    }
    out.imported_episodes = import_played(pool, profile, &play).await.map_err(dberr)?;

    // -- export: what's been watched here and Trakt doesn't have
    let have_movies: HashSet<IdKey> = t_movies.iter().flat_map(|m| m.0.keys()).collect();
    let mut have_eps: HashMap<IdKey, HashSet<(i32, i32)>> = HashMap::new();
    for sh in &t_shows {
        for k in sh.ids.keys() {
            have_eps
                .entry(k)
                .or_default()
                .extend(sh.episodes.iter().map(|(s, e, _)| (*s, *e)));
        }
    }
    let iso = |d: Option<DateTime<Utc>>| {
        d.unwrap_or_else(Utc::now)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    };

    let played_movies: Vec<(Option<i64>, Option<String>, Option<i64>, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT t.tmdb_id, COALESCE(t.imdb_id, t.metadata->>'imdbId'), t.tvdb_id, w.last_played FROM watch_state w JOIN titles t ON t.id = w.title_id
         WHERE w.profile_id = $1 AND w.played AND t.kind = 'movie'",
    )
    .bind(profile)
    .fetch_all(pool)
    .await
    .map_err(dberr)?;
    let mut movies_out = Vec::new();
    for (tmdb, imdb, tvdb, at) in played_movies {
        let ids = Ids::new(tmdb, imdb, tvdb);
        if ids.is_empty() {
            out.skipped += 1;
        } else if !ids.keys().iter().any(|k| have_movies.contains(k)) {
            movies_out.push(json!({ "ids": ids.json(), "watched_at": iso(at) }));
        }
    }
    let played_eps: Vec<(Option<i64>, Option<String>, Option<i64>, Option<i32>, Option<i32>, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT s.tmdb_id, COALESCE(s.imdb_id, s.metadata->>'imdbId'), s.tvdb_id,
                CASE WHEN p.kind = 'season' THEN p.season_number ELSE t.season_number END, t.episode_number, w.last_played
         FROM watch_state w JOIN titles t ON t.id = w.title_id JOIN titles p ON p.id = t.parent_id
         JOIN titles s ON s.id = CASE WHEN p.kind = 'season' THEN p.parent_id ELSE p.id END
         WHERE w.profile_id = $1 AND w.played AND t.kind = 'episode'",
    )
    .bind(profile)
    .fetch_all(pool)
    .await
    .map_err(dberr)?;
    // show ids json -> season -> episodes
    let mut shows_out: BTreeMap<String, (Ids, BTreeMap<i32, Vec<Value>>)> = BTreeMap::new();
    let mut episodes_out = 0usize;
    for (tmdb, imdb, tvdb, season, number, at) in played_eps {
        let ids = Ids::new(tmdb, imdb, tvdb);
        let (Some(season), Some(number)) = (season, number) else {
            continue;
        };
        if ids.is_empty() {
            out.skipped += 1;
            continue;
        }
        let known = ids.keys().iter().any(|k| {
            have_eps
                .get(k)
                .is_some_and(|set| set.contains(&(season, number)))
        });
        if known {
            continue;
        }
        episodes_out += 1;
        let entry = shows_out
            .entry(ids.json().to_string())
            .or_insert_with(|| (ids.clone(), BTreeMap::new()));
        entry
            .1
            .entry(season)
            .or_default()
            .push(json!({ "number": number, "watched_at": iso(at) }));
    }
    for chunk in movies_out.chunks(CHUNK) {
        let added = history_add(&tk, &token, json!({ "movies": chunk })).await?;
        out.exported_movies += added.0.unwrap_or(chunk.len() as i64);
    }
    let show_list: Vec<_> = shows_out.into_values().collect();
    let sent_eps = episodes_out as i64;
    let mut added_eps = 0;
    let mut had_count = false;
    for chunk in show_list.chunks(100) {
        let shows: Vec<Value> = chunk
            .iter()
            .map(|(ids, seasons)| json!({ "ids": ids.json(), "seasons": seasons.iter().map(|(n, e)| json!({ "number": n, "episodes": e })).collect::<Vec<_>>() }))
            .collect();
        let n: i64 = chunk
            .iter()
            .map(|(_, s)| s.values().map(|e| e.len() as i64).sum::<i64>())
            .sum();
        let added = history_add(&tk, &token, json!({ "shows": shows })).await?;
        had_count |= added.1.is_some();
        added_eps += added.1.unwrap_or(n);
    }
    out.exported_episodes = if show_list.is_empty() {
        0
    } else if had_count {
        added_eps
    } else {
        sent_eps
    };

    // -- the watchlist, import only
    if watchlist {
        let mut wanted: Vec<(Ids, &str)> = Vec::new();
        let m = tk
            .get("/sync/watchlist/movies", &token)
            .await
            .map_err(err_text)?;
        wanted.extend(
            m.as_array()
                .into_iter()
                .flatten()
                .map(|i| (Ids::from_trakt(&i["movie"]), "movie")),
        );
        let sh = tk
            .get("/sync/watchlist/shows", &token)
            .await
            .map_err(err_text)?;
        wanted.extend(
            sh.as_array()
                .into_iter()
                .flatten()
                .map(|i| (Ids::from_trakt(&i["show"]), "show")),
        );
        let mut titles = Vec::new();
        for kind in ["movie", "show"] {
            let ids: Vec<&Ids> = wanted
                .iter()
                .filter(|w| w.1 == kind && !w.0.is_empty())
                .map(|w| &w.0)
                .collect();
            let local = local_by_ids(pool, kind, &ids).await.map_err(dberr)?;
            titles.extend(ids.iter().filter_map(|i| find(&local, i)));
        }
        titles.sort_unstable();
        titles.dedup();
        out.watchlist_added = sqlx::query("INSERT INTO user_watchlist (profile_id, title_id) SELECT $1, t FROM unnest($2::bigint[]) AS t ON CONFLICT DO NOTHING")
            .bind(profile)
            .bind(&titles)
            .execute(pool)
            .await
            .map_err(dberr)?
            .rows_affected() as i64;
    }
    Ok(out)
}

/// POST /sync/history; returns Trakt's `added` counts (movies, episodes) when it sends them.
async fn history_add(
    tk: &Tk,
    token: &str,
    body: Value,
) -> Result<(Option<i64>, Option<i64>), String> {
    let mut tries = 0;
    let v = loop {
        match tk
            .api(Method::POST, "/sync/history", Some(token), Some(&body))
            .await
        {
            Err(TErr::Rate(s)) if tries < 3 => {
                tries += 1;
                tokio::time::sleep(Duration::from_secs(s.clamp(1, 30))).await;
            }
            r => break r.map_err(err_text)?,
        }
    };
    Ok((
        v.pointer("/added/movies").and_then(Value::as_i64),
        v.pointer("/added/episodes").and_then(Value::as_i64),
    ))
}

/// Runs a claimed sync (`sync_started_at` set) and records its result on the link.
async fn run_claimed(pool: &PgPool, profile: i64) {
    let r = sync_profile(pool, profile).await;
    let (value, failed) = match &r {
        Ok(s) => (serde_json::to_value(s).unwrap_or_default(), false),
        Err(e) => (json!({ "error": e }), true),
    };
    if let Err(e) = &r {
        tracing::warn!("trakt: sync of profile {profile} failed: {e}");
    }
    // A failed sync is retried in about an hour, a good one in 12.
    let _ = sqlx::query(
        "UPDATE trakt_links SET sync_started_at = NULL, last_sync = $2,
                last_sync_at = CASE WHEN $3 THEN now() - interval '11 hours' ELSE now() END
         WHERE profile_id = $1",
    )
    .bind(profile)
    .bind(value)
    .bind(failed)
    .execute(pool)
    .await;
}

async fn claim_sync(pool: &PgPool, profile: i64) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query("UPDATE trakt_links SET sync_started_at = now() WHERE profile_id = $1 AND (sync_started_at IS NULL OR sync_started_at < now() - interval '30 minutes')")
        .bind(profile)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

/// Syncs the profiles that are due (never synced, or not for 12 hours) and refreshes tokens
/// that are about to expire. Run every few minutes by [`spawn_workers`].
pub async fn background_tick(pool: &PgPool) {
    let Ok(s) = settings(pool).await else { return };
    if !s.ready() {
        return;
    }
    let tk = Tk::new(s);
    let expiring: Vec<i64> = sqlx::query_scalar("SELECT profile_id FROM trakt_links WHERE error IS NULL AND expires_at < now() + make_interval(secs => $1)").bind(MARGIN_BACKGROUND as f64).fetch_all(pool).await.unwrap_or_default();
    for p in expiring {
        let _ = token_for(pool, &tk, p, MARGIN_BACKGROUND).await;
    }
    let due: Vec<i64> = sqlx::query_scalar(
        "SELECT profile_id FROM trakt_links
         WHERE error IS NULL AND (last_sync_at IS NULL OR last_sync_at < now() - interval '12 hours') LIMIT 5",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    for p in due {
        if claim_sync(pool, p).await.unwrap_or(false) {
            run_claimed(pool, p).await;
        }
    }
}

/// Starts the scrobble sender (every 5 seconds) and the sync/refresh loop (every 5 minutes).
pub fn spawn_workers(pool: PgPool) {
    let p = pool.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            process_queue(&p).await;
        }
    });
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            background_tick(&pool).await;
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });
}

// ---- routes ---------------------------------------------------------------------------------

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/trakt/status", get(status))
        .route("/trakt/link/start", post(link_start))
        .route("/trakt/link/poll", post(link_poll))
        .route("/trakt/link", delete(unlink))
        .route("/trakt/prefs", axum::routing::put(put_prefs))
        .route("/trakt/sync", post(sync_now))
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/trakt/config", get(admin_config).put(admin_put_config))
        .route("/trakt/test", post(admin_test))
}

async fn configured(pool: &PgPool) -> Result<Tk, ApiError> {
    let s = settings(pool).await?;
    if !s.ready() {
        return Err(ApiError::not_found("Trakt is not set up on this server"));
    }
    Ok(Tk::new(s))
}

fn gateway(e: TErr) -> ApiError {
    match e {
        TErr::Rate(s) => {
            ApiError::too_many_requests("Trakt is rate limiting; try again shortly", s)
        }
        TErr::Auth => ApiError::bad_gateway("Trakt refused the client ID or secret"),
        TErr::Fatal(m) | TErr::Retry(m) => ApiError::bad_gateway(&m),
    }
}

type LinkRow = (
    Option<String>,
    bool,
    bool,
    Option<DateTime<Utc>>,
    Option<Value>,
    Option<String>,
    bool,
);

async fn status(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let configured = settings(pool).await?.ready();
    let row: Option<LinkRow> = sqlx::query_as(
        "SELECT username, scrobble, sync_watchlist, last_sync_at, last_sync, error,
                (sync_started_at IS NOT NULL AND sync_started_at > now() - interval '30 minutes') FROM trakt_links WHERE profile_id = $1",
    )
    .bind(a.profile.0)
    .fetch_optional(pool)
    .await?;
    Ok(Json(match row {
        None => json!({ "configured": configured, "linked": false }),
        Some((username, scrobble, watchlist, at, last, error, syncing)) => json!({
            "configured": configured, "linked": true, "username": username, "scrobble": scrobble, "syncWatchlist": watchlist,
            "syncing": syncing, "lastSyncAt": at, "lastSync": last, "error": error,
        }),
    }))
}

async fn link_start(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let tk = configured(pool).await?;
    let v = tk
        .api(
            Method::POST,
            "/oauth/device/code",
            None,
            Some(&json!({ "client_id": tk.s.client_id })),
        )
        .await
        .map_err(gateway)?;
    let (Some(device), Some(user)) = (v["device_code"].as_str(), v["user_code"].as_str()) else {
        return Err(ApiError::bad_gateway("Trakt sent no device code"));
    };
    let expires = v["expires_in"].as_i64().unwrap_or(600);
    let interval = v["interval"].as_i64().unwrap_or(5).clamp(1, 60);
    sqlx::query(
        "INSERT INTO trakt_device_codes (profile_id, device_code, user_code, expires_at, interval_s) VALUES ($1, $2, $3, now() + make_interval(secs => $4), $5)
         ON CONFLICT (profile_id) DO UPDATE SET device_code = $2, user_code = $3, expires_at = now() + make_interval(secs => $4), interval_s = $5",
    )
    .bind(a.profile.0)
    .bind(device)
    .bind(user)
    .bind(expires as f64)
    .bind(interval as i32)
    .execute(pool)
    .await?;
    let url = v["verification_url"]
        .as_str()
        .unwrap_or("https://trakt.tv/activate");
    Ok(Json(
        json!({ "userCode": user, "verificationUrl": url, "expiresIn": expires, "interval": interval }),
    ))
}

/// One check of the pending code: `pending`, `slow_down`, `linked`, `expired` or `denied`.
async fn link_poll(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let tk = configured(pool).await?;
    let code: Option<(String, bool)> = sqlx::query_as(
        "SELECT device_code, expires_at < now() FROM trakt_device_codes WHERE profile_id = $1",
    )
    .bind(a.profile.0)
    .fetch_optional(pool)
    .await?;
    let Some((device, expired)) = code else {
        return Err(ApiError::bad_request("start linking first"));
    };
    let clear = || async {
        sqlx::query("DELETE FROM trakt_device_codes WHERE profile_id = $1")
            .bind(a.profile.0)
            .execute(pool)
            .await
    };
    if expired {
        clear().await?;
        return Ok(Json(json!({ "status": "expired" })));
    }
    let body =
        json!({ "code": device, "client_id": tk.s.client_id, "client_secret": tk.s.client_secret });
    let r = tk
        .send(Method::POST, "/oauth/device/token", None, Some(&body))
        .await
        .map_err(gateway)?;
    let status = match r.status {
        200..=299 => {
            let (Some(access), Some(refresh)) = (
                r.body["access_token"].as_str(),
                r.body["refresh_token"].as_str(),
            ) else {
                return Err(ApiError::bad_gateway("Trakt sent no tokens"));
            };
            let secs = r.body["expires_in"].as_i64().unwrap_or(86_400);
            let username = match tk
                .api(Method::GET, "/users/settings", Some(access), None)
                .await
            {
                Ok(v) => v
                    .pointer("/user/username")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                Err(_) => None,
            };
            sqlx::query(
                "INSERT INTO trakt_links (profile_id, access_token, refresh_token, expires_at, username) VALUES ($1, $2, $3, now() + make_interval(secs => $4), $5)
                 ON CONFLICT (profile_id) DO UPDATE SET access_token = $2, refresh_token = $3, expires_at = now() + make_interval(secs => $4), username = $5, error = NULL, linked_at = now()",
            )
            .bind(a.profile.0)
            .bind(access)
            .bind(refresh)
            .bind(secs as f64)
            .bind(username)
            .execute(pool)
            .await?;
            clear().await?;
            "linked"
        }
        400 => "pending",
        429 => "slow_down",
        404 | 409 | 410 => {
            clear().await?;
            "expired"
        }
        418 => {
            clear().await?;
            "denied"
        }
        s => return Err(ApiError::bad_gateway(&format!("Trakt answered {s}"))),
    };
    Ok(Json(json!({ "status": status })))
}

async fn unlink(State(state): State<ApiState>, a: Authed) -> Result<StatusCode, ApiError> {
    let pool = state.catalog.pool();
    let token: Option<String> =
        sqlx::query_scalar("SELECT access_token FROM trakt_links WHERE profile_id = $1")
            .bind(a.profile.0)
            .fetch_optional(pool)
            .await?;
    // Revoking is best effort: the link goes away here either way.
    if let (Some(token), Ok(s)) = (token, settings(pool).await) {
        if s.ready() {
            let tk = Tk::new(s);
            let body = json!({ "token": token, "client_id": tk.s.client_id, "client_secret": tk.s.client_secret });
            let _ = tk
                .send(Method::POST, "/oauth/revoke", Some(&token), Some(&body))
                .await;
        }
    }
    sqlx::query("DELETE FROM trakt_queue WHERE profile_id = $1")
        .bind(a.profile.0)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM trakt_device_codes WHERE profile_id = $1")
        .bind(a.profile.0)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM trakt_links WHERE profile_id = $1")
        .bind(a.profile.0)
        .execute(pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Prefs {
    scrobble: Option<bool>,
    sync_watchlist: Option<bool>,
}

async fn put_prefs(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<Prefs>,
) -> Result<Json<Value>, ApiError> {
    let r = sqlx::query("UPDATE trakt_links SET scrobble = COALESCE($2, scrobble), sync_watchlist = COALESCE($3, sync_watchlist) WHERE profile_id = $1")
        .bind(a.profile.0)
        .bind(b.scrobble)
        .bind(b.sync_watchlist)
        .execute(state.catalog.pool())
        .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("this profile is not linked to Trakt"));
    }
    status(State(state), a).await
}

/// Starts a sync in the background (202); poll `GET /trakt/status` for `syncing` and `lastSync`.
async fn sync_now(
    State(state): State<ApiState>,
    a: Authed,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let pool = state.catalog.pool().clone();
    configured(&pool).await?;
    let linked: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM trakt_links WHERE profile_id = $1)")
            .bind(a.profile.0)
            .fetch_one(&pool)
            .await?;
    if !linked {
        return Err(ApiError::not_found("this profile is not linked to Trakt"));
    }
    if !claim_sync(&pool, a.profile.0).await? {
        return Err(ApiError::conflict("a sync is already running"));
    }
    let profile = a.profile.0;
    tokio::spawn(async move { run_claimed(&pool, profile).await });
    Ok((StatusCode::ACCEPTED, Json(json!({ "started": true }))))
}

async fn admin_config(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(public(&settings(state.catalog.pool()).await?)))
}

async fn admin_put_config(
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
    Ok(Json(public(&s)))
}

/// Checks `{clientId?, baseUrl?}` (falling back to the saved ones): Trakt hands out a device
/// code only to a valid client id. (The secret can't be checked without a user.)
async fn admin_test(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let s = merged(&settings(state.catalog.pool()).await?, &b)?;
    if s.client_id.is_empty() || s.client_secret.is_empty() {
        return Err(ApiError::bad_request(
            "set the Trakt client ID and secret first",
        ));
    }
    let tk = Tk::new(s);
    Ok(Json(
        match tk
            .api(
                Method::POST,
                "/oauth/device/code",
                None,
                Some(&json!({ "client_id": tk.s.client_id })),
            )
            .await
        {
            Ok(v) if v["device_code"].is_string() => json!({ "ok": true }),
            Ok(_) => json!({ "ok": false, "error": "Trakt answered without a device code" }),
            Err(TErr::Auth) | Err(TErr::Fatal(_)) => {
                json!({ "ok": false, "error": "Trakt refused the client ID" })
            }
            Err(e) => json!({ "ok": false, "error": e.msg() }),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_merge_validates_and_keeps_secret() {
        let cur = Settings {
            enabled: true,
            client_id: "id".into(),
            client_secret: "sec".into(),
            base_url: String::new(),
        };
        let s = merged(&cur, &json!({"clientId": " abc "})).unwrap();
        assert_eq!(
            (s.client_id.as_str(), s.client_secret.as_str()),
            ("abc", "sec")
        );
        assert!(merged(&cur, &json!({"baseUrl": "ftp://x"})).is_err());
        assert_eq!(
            merged(&cur, &json!({"clientSecret": ""}))
                .unwrap()
                .client_secret,
            ""
        );
        assert_eq!(public(&cur)["hasSecret"], true);
        assert!(public(&cur).get("clientSecret").is_none());
        assert_eq!(cur.base(), "https://api.trakt.tv");
    }

    #[test]
    fn parses_trakt_history() {
        let m = parse_movies(
            &json!([{ "plays": 1, "last_watched_at": "2024-05-01T10:00:00.000Z", "movie": { "title": "X", "ids": { "tmdb": 603, "imdb": "tt0133093" } } }, { "movie": { "ids": {} } }]),
        );
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].0.tmdb, Some(603));
        assert!(m[0].1.is_some());
        let s = parse_shows(
            &json!([{ "show": { "ids": { "tvdb": 81189 } }, "seasons": [{ "number": 1, "episodes": [{ "number": 1, "plays": 2, "last_watched_at": "2024-05-01T10:00:00.000Z" }, { "number": 2 }] }] }]),
        );
        assert_eq!(s[0].episodes.len(), 2);
        assert_eq!(s[0].ids.tvdb, Some(81189));
    }

    #[test]
    fn classifies_statuses() {
        let r = |status, retry_after| Reply {
            status,
            body: Value::Null,
            retry_after,
        };
        assert!(matches!(classify(r(429, Some(7))), Err(TErr::Rate(7))));
        assert!(matches!(classify(r(401, None)), Err(TErr::Auth)));
        assert!(matches!(classify(r(503, None)), Err(TErr::Retry(_))));
        assert!(matches!(classify(r(404, None)), Err(TErr::Fatal(_))));
        assert!(classify(r(201, None)).is_ok());
    }
}
