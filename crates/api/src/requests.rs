//! Requests for titles the library doesn't have. Two backends:
//!
//! - `native` (no Seerr, Radarr or Sonarr): users search TMDB with the server's own key; a request
//!   is approved (automatically, or by an admin), then a worker searches an indexer, picks a
//!   release (`releases`) and hands it to a download client (`fulfil`). It retries with other
//!   releases until the title turns up in the library.
//! - `seerr`: everything goes through Seerr (or any Overseerr/Jellyseerr compatible server).
//!
//! Secrets (Seerr key, indexer key, client password) are write-only. Limited (parental) profiles
//! can't request.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::{AdminAuthed, DiagAuthed};
use crate::missing::Ep;
use crate::{ApiError, ApiState, Authed};

const KEY: &str = "requests";
const TMDB_IMG: &str = "https://image.tmdb.org/t/p/w342";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    enabled: bool,
    /// `seerr` (the default, for servers set up before native requests) or `native`.
    mode: String,
    url: String,
    api_key: String,
    /// Native: approve every request without an admin.
    auto_approve: bool,
    /// Admin requests are approved without a click (on unless switched off: `None` = on).
    auto_approve_admins: Option<bool>,
    /// Requests and their limits count for the whole account, not each profile (off by default).
    per_account: bool,
    /// Server-wide request limits per user (a user's own limits override them).
    movie_quota: crate::reqperm::Quota,
    series_quota: crate::reqperm::Quota,
    indexer: crate::fulfil::Indexer,
    client: crate::fulfil::Client,
    quality: crate::releases::Quality,
    /// Private trackers, searched along with the indexer.
    trackers: Vec<crate::trackers::Tracker>,
}

impl Settings {
    /// Searching and sending both need the trackers; they are stored once.
    fn share_trackers(&mut self) {
        self.indexer.trackers = self.trackers.clone();
        self.client.trackers = self.trackers.clone();
        self.indexer.debrid_only =
            self.client.kind == "schrodrive" && self.client.fallback == Some(false);
        self.indexer.same_client = self.client.kind == "schrodrive"
            && self.client.url.trim_end_matches('/') == self.indexer.url.trim_end_matches('/');
    }
    fn native(&self) -> bool {
        self.mode == "native"
    }
    /// Every question to SchroDrive carries its key, when it has one (0.24).
    fn share_key(&self) {
        let ix = (self.indexer.kind == "schrodrive")
            .then_some((&self.indexer.url, &self.indexer.api_key));
        let cl =
            (self.client.kind == "schrodrive").then_some((&self.client.url, &self.client.password));
        for (url, own) in [cl, ix].into_iter().flatten() {
            // the same one twice needs its key only once
            let same = |o: Option<(&String, &String)>| {
                o.filter(|(u, k)| {
                    !k.is_empty() && u.trim_end_matches('/') == url.trim_end_matches('/')
                })
                .map(|(_, k)| k.clone())
            };
            let key = same(Some((url, own)))
                .or_else(|| same(ix))
                .or_else(|| same(cl));
            crate::torrents::set_key(url, key);
        }
    }
}

async fn settings(pool: &PgPool) -> Result<Settings, ApiError> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(KEY)
        .fetch_optional(pool)
        .await?;
    let mut s: Settings = v
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    s.share_trackers();
    s.share_key();
    Ok(s)
}

/// Where SchroDrive is, when it is the download client or the indexer.
pub(crate) async fn schrodrive_url(pool: &PgPool) -> Result<Option<String>, ApiError> {
    let s = settings(pool).await?;
    let found = [
        (&s.client.kind, &s.client.url),
        (&s.indexer.kind, &s.indexer.url),
    ]
    .into_iter()
    .find(|(k, u)| *k == "schrodrive" && !u.is_empty())
    .map(|(_, u)| u.trim_end_matches('/').to_string());
    Ok(found)
}

/// Whether requests are searched for through SchroDrive, so its own indexers count.
pub(crate) async fn searches_schrodrive(pool: &PgPool) -> Result<bool, ApiError> {
    let s = settings(pool).await?;
    Ok(s.indexer.kind == "schrodrive" && !s.indexer.url.is_empty())
}

/// The native indexer, download client and quality settings, when native fulfilment is set up
/// (used to replace wrong-language copies, see `languages`).
pub(crate) async fn native_backend(
    pool: &PgPool,
) -> Result<
    Option<(
        crate::fulfil::Indexer,
        crate::fulfil::Client,
        crate::releases::Quality,
    )>,
    ApiError,
> {
    let s = settings(pool).await?;
    Ok(
        (s.native() && s.enabled && s.indexer.ready() && s.client.ready())
            .then_some((s.indexer, s.client, s.quality)),
    )
}

/// Whether requests are fulfilled natively (no Seerr).
pub(crate) async fn native_mode(pool: &PgPool) -> Result<bool, ApiError> {
    Ok(settings(pool).await?.native())
}

/// Whether a new request of this type by a user with these permissions starts out approved.
pub(crate) async fn starts_approved(
    pool: &PgPool,
    perms: &crate::reqperm::Perms,
    media_type: &str,
) -> Result<bool, ApiError> {
    Ok(settings(pool).await?.auto_approve || perms.auto_approves(media_type))
}

fn public(s: &Settings) -> Value {
    json!({
        "enabled": s.enabled, "mode": if s.native() { "native" } else { "seerr" }, "url": s.url, "hasKey": !s.api_key.is_empty(),
        "autoApprove": s.auto_approve, "autoApproveAdmins": s.auto_approve_admins.unwrap_or(true), "perAccount": s.per_account,
        "movieQuota": s.movie_quota, "seriesQuota": s.series_quota,
        "indexer": { "kind": s.indexer.kind, "url": s.indexer.url, "hasKey": !s.indexer.api_key.is_empty() },
        "client": { "kind": s.client.kind, "url": s.client.url, "username": s.client.username, "hasPassword": !s.client.password.is_empty(), "category": s.client.category, "fallback": s.client.fallback.unwrap_or(true) },
        "quality": s.quality,
        "trackers": s.trackers.iter().map(|t| t.public()).collect::<Vec<_>>(),
    })
}

/// Where native requests go: the indexer and download client, when Tachyon's own requests are
/// on and set up (for music and books too, which don't need TMDB).
pub(crate) struct Fulfiller {
    pub indexer: crate::fulfil::Indexer,
    pub client: crate::fulfil::Client,
    /// Every request is approved without an admin.
    pub auto_approve: bool,
}

pub(crate) async fn fulfiller(pool: &PgPool) -> Result<Option<Fulfiller>, ApiError> {
    let s = settings(pool).await?;
    Ok(
        (s.native() && s.enabled && s.indexer.ready() && s.client.ready()).then_some(Fulfiller {
            indexer: s.indexer,
            client: s.client,
            auto_approve: s.auto_approve,
        }),
    )
}

/// Whether requests can be made. Native requests need TMDB (for search) as well.
fn ready(s: &Settings, tmdb: bool) -> bool {
    if s.native() {
        s.enabled && tmdb && s.indexer.ready() && s.client.ready()
    } else {
        s.enabled && !s.url.is_empty() && !s.api_key.is_empty()
    }
}

/// Calls Seerr. Never puts the key in an error message.
async fn seerr(
    s: &Settings,
    method: reqwest::Method,
    path: &str,
    query: &[(&str, String)],
    body: Option<Value>,
) -> Result<Value, ApiError> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| ApiError::internal(&e.to_string()))?;
    let url = format!("{}/api/v1{path}", s.url.trim_end_matches('/'));
    let mut req = client
        .request(method, &url)
        .header("X-Api-Key", &s.api_key)
        .query(query);
    if let Some(b) = body {
        req = req
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(b.to_string());
    }
    let res = req
        .send()
        .await
        .map_err(|e| ApiError::outside(&format!("Seerr is unreachable: {}", e.without_url())))?;
    let status = res.status();
    let bytes = res
        .bytes()
        .await
        .map_err(|e| ApiError::outside(&e.without_url().to_string()))?;
    if !status.is_success() {
        let msg = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_default();
        return Err(match status.as_u16() {
            401 | 403 => ApiError::outside("Seerr refused the API key"),
            409 => ApiError::conflict(if msg.is_empty() {
                "already requested"
            } else {
                &msg
            }),
            _ => ApiError::outside(&format!(
                "Seerr answered {status}{}",
                if msg.is_empty() {
                    String::new()
                } else {
                    format!(": {msg}")
                }
            )),
        });
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::outside("Seerr sent something that isn't JSON"))
}

/// Seerr's `mediaInfo.status`: 1 unknown, 2 pending, 3 processing, 4 partially available, 5 available.
fn media_status(v: &Value) -> &'static str {
    match v.pointer("/mediaInfo/status").and_then(Value::as_i64) {
        Some(2) => "pending",
        Some(3) => "processing",
        Some(4) => "partial",
        Some(5) => "available",
        _ => "none",
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub media_type: String,
    pub tmdb_id: i64,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster: Option<String>,
    /// Seerr's view: `none`, `pending`, `processing`, `partial` or `available`.
    pub status: String,
    /// The Tachyon title, when the library already has it.
    pub title_id: Option<String>,
}

/// Seerr search results (movies and shows only) as hits, before the library check.
pub fn hits_from(results: &Value) -> Vec<SearchHit> {
    let Some(items) = results.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|r| {
            let mt = r.get("mediaType").and_then(Value::as_str)?;
            if mt != "movie" && mt != "tv" {
                return None;
            }
            let title = r
                .get("title")
                .or_else(|| r.get("name"))
                .and_then(Value::as_str)?
                .to_string();
            let date = r
                .get("releaseDate")
                .or_else(|| r.get("firstAirDate"))
                .and_then(Value::as_str)
                .unwrap_or("");
            Some(SearchHit {
                media_type: mt.into(),
                tmdb_id: r.get("id").and_then(Value::as_i64)?,
                title,
                year: date.get(..4).and_then(|y| y.parse().ok()),
                overview: r
                    .get("overview")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                poster: r
                    .get("posterPath")
                    .and_then(Value::as_str)
                    .map(|p| format!("{TMDB_IMG}{p}")),
                status: media_status(r).into(),
                title_id: None,
            })
        })
        .collect()
}

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/requests/status", get(status))
        .route("/requests/search", get(search))
        .route("/requests/shows/:tmdb_id/seasons", get(show_seasons))
        .route("/requests", get(list).post(create))
        .route("/requests/me", get(me))
        .route("/requests/bulk", post(bulk))
        .route("/requests/for/:media_type/:tmdb_id", get(for_title))
        .route("/requests/title/:id", get(for_library_title))
        .route("/requests/:id", axum::routing::delete(cancel).put(edit))
        .route("/requests/:id/releases", get(releases_for))
        .route("/requests/:id/release", post(send_release))
        .route("/requests/:id/seeders", post(check_seeders))
        .route("/requests/:id/:action", post(decide))
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/requests/config", get(admin_config).put(admin_put_config))
        .route("/requests/test", post(admin_test))
        .route("/requests/health", get(search_health))
        .route("/requests/:id/:action", post(admin_decide))
}

/// Which kinds this caller may request (movies, series): what Discover may suggest to request.
/// Neither on a kids profile, or while requests aren't set up.
pub(crate) async fn requestable_kinds(
    state: &ApiState,
    a: &Authed,
) -> Result<(bool, bool), ApiError> {
    let s = settings(state.catalog.pool()).await?;
    if !ready(&s, state.enricher.is_some()) || state.qa(a).await?.max_age.is_some() {
        return Ok((false, false));
    }
    let p = crate::reqperm::perms_of(state.catalog.pool(), a.user).await?;
    Ok((p.request_movies, p.request_series))
}

async fn may_request(state: &ApiState, a: &Authed) -> Result<Settings, ApiError> {
    let s = settings(state.catalog.pool()).await?;
    if !ready(&s, state.enricher.is_some()) {
        return Err(ApiError::not_found(
            "requests are not set up on this server",
        ));
    }
    if state.qa(a).await?.max_age.is_some() {
        return Err(ApiError::forbidden("this profile can't request titles"));
    }
    let p = crate::reqperm::perms_of(state.catalog.pool(), a.user).await?;
    if !p.request_movies && !p.request_series {
        return Err(ApiError::forbidden(
            "you don't have permission to request titles",
        ));
    }
    Ok(s)
}

/// Seasons of a show by TMDB id (for a show the library may not have), shaped like `/titles/{id}/missing`.
async fn show_seasons(
    State(state): State<ApiState>,
    a: Authed,
    Path(tmdb_id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    may_request(&state, &a).await?;
    Ok(Json(crate::missing::report_by_tmdb(&state, tmdb_id).await?))
}

async fn status(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let s = settings(state.catalog.pool()).await?;
    let limited = state.qa(&a).await?.max_age.is_some();
    let on = ready(&s, state.enricher.is_some());
    let p = crate::reqperm::perms_of(state.catalog.pool(), a.user).await?;
    let can = !limited && (p.request_movies || p.request_series);
    // music (and later books) need Tachyon's own requests, not Seerr
    let music = s.native() && s.enabled && s.indexer.ready() && s.client.ready();
    Ok(Json(
        json!({ "enabled": on, "canRequest": on && can, "music": music && can, "books": music && can }),
    ))
}

/// What the caller may do with requests and issues, and what is left of their quotas
/// ("2 of 5 movie requests left this week").
async fn me(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let p = crate::reqperm::perms_of(pool, a.user).await?;
    let limited = state.qa(&a).await?.max_age.is_some();
    let scope = crate::reqperm::profile_scope(pool, &a).await?;
    let quota = crate::reqperm::quota_status(pool, a.user, scope, &p).await?;
    let text = |k: &str| {
        quota
            .get(k)
            .and_then(|q| serde_json::from_value::<crate::reqperm::QuotaState>(q.clone()).ok())
            .map(|q| crate::reqperm::quota_text(k, &q))
    };
    let pending: Option<i64> = if p.manage_requests {
        Some(sqlx::query_scalar("SELECT count(*) FROM media_requests WHERE status = 'pending' AND backend = 'native'").fetch_one(pool).await?)
    } else {
        None
    };
    Ok(Json(json!({
        "canRequestMovies": p.request_movies && !limited, "canRequestSeries": p.request_series && !limited,
        "canManage": p.manage_requests, "canReportIssues": p.report_issues, "canManageIssues": p.manage_issues,
        "autoApprovesMovies": p.auto_approves("movie"), "autoApprovesSeries": p.auto_approves("tv"),
        "quota": quota, "quotaText": { "movie": text("movie"), "tv": text("tv") }, "pending": pending,
    })))
}

/// The caller's permissions, if they manage requests (admins always do).
async fn require_manage(state: &ApiState, a: &Authed) -> Result<crate::reqperm::Perms, ApiError> {
    let p = crate::reqperm::perms_of(state.catalog.pool(), a.user).await?;
    if !p.manage_requests {
        return Err(ApiError::forbidden("you can't manage requests"));
    }
    Ok(p)
}

#[derive(Deserialize)]
struct SearchQ {
    q: String,
    page: Option<u32>,
}

async fn search(
    State(state): State<ApiState>,
    a: Authed,
    Query(q): Query<SearchQ>,
) -> Result<Json<Value>, ApiError> {
    let s = may_request(&state, &a).await?;
    let term = q.q.trim();
    if term.is_empty() {
        return Ok(Json(json!({ "items": [] })));
    }
    if s.native() {
        return native_search(&state, &a, term).await;
    }
    // An IMDb id or link: Seerr can't search by it, so TMDB names the title first and Seerr is asked
    // for that, keeping only the hits TMDB named (so the request status is Seerr's).
    let mut imdb_hits: Option<Vec<SearchHit>> = None;
    let mut term = term.to_owned();
    if let Some(imdb) = imdb_id_in(&term) {
        if let Ok(found) = tmdb_imdb_hits(&state, &imdb).await {
            match found.first() {
                Some(f) => term = f.title.clone(),
                None => return Ok(Json(json!({ "items": [] }))),
            }
            imdb_hits = Some(found);
        }
    }
    // Seerr wants the query percent-encoded beyond what URL builders do (it rejects raw `'`, `!` …).
    let encoded = percent_encoding::utf8_percent_encode(&term, percent_encoding::NON_ALPHANUMERIC)
        .to_string();
    let res = seerr(
        &s,
        reqwest::Method::GET,
        &format!(
            "/search?query={encoded}&page={}",
            q.page.unwrap_or(1).clamp(1, 20)
        ),
        &[],
        None,
    )
    .await?;
    let mut hits = hits_from(&res);
    if let Some(found) = imdb_hits {
        let seerr_hits = std::mem::take(&mut hits);
        hits = found
            .into_iter()
            .map(|f| {
                seerr_hits
                    .iter()
                    .find(|h| h.media_type == f.media_type && h.tmdb_id == f.tmdb_id)
                    .cloned()
                    .unwrap_or(f)
            })
            .collect();
    }
    mark_library(&state, &a, &mut hits).await?;
    Ok(Json(
        json!({ "items": hits, "page": res.get("page"), "totalPages": res.get("totalPages") }),
    ))
}

/// Fills `title_id` on hits the library already has (and this profile may see).
async fn mark_library(
    state: &ApiState,
    a: &Authed,
    hits: &mut [SearchHit],
) -> Result<(), ApiError> {
    let ids: Vec<i64> = hits.iter().map(|h| h.tmdb_id).collect();
    let rows: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT t.tmdb_id, t.kind, t.id FROM titles t WHERE t.tmdb_id = ANY($1) AND t.kind IN ('movie', 'show') AND t.playable AND NOT t.lang_hidden",
    )
    .bind(&ids)
    .fetch_all(state.catalog.pool())
    .await?;
    let q = state.qa(a).await?;
    let visible: std::collections::HashSet<i64> = q
        .visible_unhidden(rows.iter().map(|r| r.2).collect())
        .await?
        .into_iter()
        .collect();
    for h in hits.iter_mut() {
        let kind = if h.media_type == "movie" {
            "movie"
        } else {
            "show"
        };
        h.title_id = rows
            .iter()
            .find(|r| r.0 == h.tmdb_id && r.1 == kind && visible.contains(&r.2))
            .map(|r| r.2.to_string());
        if h.title_id.is_some() {
            h.status = "available".into();
        }
    }
    Ok(())
}

fn tmdb_of(state: &ApiState) -> Result<&tachyon_metadata::TmdbClient, ApiError> {
    state
        .enricher
        .as_deref()
        .map(|e| e.tmdb())
        .ok_or_else(|| ApiError::unavailable("TMDB isn't set up on this server"))
}

/// How a native request's status reads in search results.
fn hit_status(status: &str) -> &'static str {
    match status {
        "pending" => "pending",
        "available" => "available",
        "declined" => "none",
        _ => "processing",
    }
}

/// Recent TMDB searches (term to hits), so typing and retyping doesn't hammer TMDB.
struct SearchCache {
    ttl: std::time::Duration,
    cap: usize,
    map: std::collections::HashMap<String, (std::time::Instant, Vec<SearchHit>)>,
}

impl SearchCache {
    fn new(ttl: std::time::Duration, cap: usize) -> Self {
        Self {
            ttl,
            cap,
            map: Default::default(),
        }
    }
    fn get(&mut self, key: &str) -> Option<Vec<SearchHit>> {
        let fresh = self
            .map
            .get(key)
            .is_some_and(|(t, _)| t.elapsed() < self.ttl);
        if !fresh {
            self.map.remove(key);
            return None;
        }
        self.map.get(key).map(|(_, h)| h.clone())
    }
    fn put(&mut self, key: String, hits: Vec<SearchHit>) {
        self.map.retain(|_, (t, _)| t.elapsed() < self.ttl);
        if self.map.len() >= self.cap {
            if let Some(oldest) = self
                .map
                .iter()
                .min_by_key(|(_, (t, _))| *t)
                .map(|(k, _)| k.clone())
            {
                self.map.remove(&oldest);
            }
        }
        self.map.insert(key, (std::time::Instant::now(), hits));
    }
}

fn search_cache() -> &'static std::sync::Mutex<SearchCache> {
    static C: std::sync::OnceLock<std::sync::Mutex<SearchCache>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        std::sync::Mutex::new(SearchCache::new(std::time::Duration::from_secs(300), 128))
    })
}

/// The IMDb id (`tt` and 7 to 9 digits) in what someone typed or pasted: bare, or inside an
/// imdb.com link (`/title/tt…/`, with or without a path or query, `m.imdb.com` too).
fn imdb_id_in(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut i = 0;
    while i + 2 <= b.len() {
        let tt = b[i].eq_ignore_ascii_case(&b't') && b[i + 1].eq_ignore_ascii_case(&b't');
        if tt && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let digits = b[i + 2..].iter().take_while(|c| c.is_ascii_digit()).count();
            let end = i + 2 + digits;
            if (7..=9).contains(&digits) && (end == b.len() || !b[end].is_ascii_alphanumeric()) {
                return Some(format!("tt{}", &text[i + 2..end]));
            }
        }
        i += 1;
    }
    None
}

/// TMDB's answer for an IMDb id, in the same shape as a word search (cached like [`tmdb_hits`]).
async fn tmdb_imdb_hits(state: &ApiState, imdb: &str) -> Result<Vec<SearchHit>, ApiError> {
    let key = imdb.to_owned();
    if let Some(h) = search_cache().lock().ok().and_then(|mut c| c.get(&key)) {
        return Ok(h);
    }
    let tmdb = tmdb_of(state)?;
    let (movies, shows) =
        tokio::time::timeout(std::time::Duration::from_secs(5), tmdb.find_imdb(imdb))
            .await
            .map_err(|_| ApiError::timeout("TMDB took too long to answer"))?
            .map_err(|e| ApiError::outside(&format!("TMDB: {e}")))?;
    let mut hits = Vec::new();
    for (mt, list) in [("movie", movies), ("tv", shows)] {
        for h in list {
            hits.push(SearchHit {
                media_type: mt.into(),
                tmdb_id: h.id,
                title: match h.names().first() {
                    Some(t) => t.to_string(),
                    None => continue,
                },
                year: h.year(),
                overview: h.overview.clone().filter(|o| !o.is_empty()),
                poster: h.poster_path.as_deref().map(|p| format!("{TMDB_IMG}{p}")),
                status: "none".into(),
                title_id: None,
            });
        }
    }
    if let Ok(mut c) = search_cache().lock() {
        c.put(key, hits.clone());
    }
    Ok(hits)
}

/// TMDB's own answer for a term (cached for a few minutes, never waits on TMDB for more than 5 s).
async fn tmdb_hits(state: &ApiState, term: &str) -> Result<Vec<SearchHit>, ApiError> {
    let key = term.to_lowercase();
    if let Some(h) = search_cache().lock().ok().and_then(|mut c| c.get(&key)) {
        return Ok(h);
    }
    let tmdb = tmdb_of(state)?;
    let both = async { tokio::join!(tmdb.search_movie(term, None), tmdb.search_tv(term, None)) };
    let (movies, shows) = tokio::time::timeout(std::time::Duration::from_secs(5), both)
        .await
        .map_err(|_| ApiError::timeout("TMDB took too long to answer"))?;
    let err = |e: tachyon_metadata::tmdb::TmdbError| ApiError::outside(&format!("TMDB: {e}"));
    let mut all: Vec<(f64, SearchHit)> = Vec::new();
    for (mt, list) in [("movie", movies.map_err(err)?), ("tv", shows.map_err(err)?)] {
        for h in list {
            let Some(title) = h.names().first().map(|t| t.to_string()) else {
                continue;
            };
            all.push((
                h.popularity,
                SearchHit {
                    media_type: mt.into(),
                    tmdb_id: h.id,
                    title,
                    year: h.year(),
                    overview: h.overview.clone().filter(|o| !o.is_empty()),
                    poster: h.poster_path.as_deref().map(|p| format!("{TMDB_IMG}{p}")),
                    status: "none".into(),
                    title_id: None,
                },
            ));
        }
    }
    all.sort_by(|x, y| y.0.total_cmp(&x.0));
    let hits: Vec<SearchHit> = all.into_iter().map(|(_, h)| h).take(30).collect();
    if let Ok(mut c) = search_cache().lock() {
        c.put(key, hits.clone());
    }
    Ok(hits)
}

/// TMDB search (movies and shows together, most popular first) for native requests.
async fn native_search(state: &ApiState, a: &Authed, term: &str) -> Result<Json<Value>, ApiError> {
    let mut hits = match imdb_id_in(term) {
        Some(imdb) => tmdb_imdb_hits(state, &imdb).await?,
        None => tmdb_hits(state, term).await?,
    };
    // Anyone's request for the same title counts: it will arrive for everyone.
    let ids: Vec<i64> = hits.iter().map(|h| h.tmdb_id).collect();
    let reqs: Vec<(String, i64, String)> = sqlx::query_as("SELECT media_type, tmdb_id, status FROM media_requests WHERE tmdb_id = ANY($1) AND backend = 'native'")
        .bind(&ids)
        .fetch_all(state.catalog.pool())
        .await?;
    for h in hits.iter_mut() {
        if let Some(r) = reqs
            .iter()
            .filter(|r| r.0 == h.media_type && r.1 == h.tmdb_id)
            .map(|r| hit_status(&r.2))
            .max_by_key(|s| {
                ["none", "pending", "processing", "available"]
                    .iter()
                    .position(|x| x == s)
            })
        {
            h.status = r.into();
        }
    }
    mark_library(state, a, &mut hits).await?;
    Ok(Json(json!({ "items": hits, "page": 1, "totalPages": 1 })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewRequest {
    media_type: String,
    tmdb_id: i64,
    /// Season numbers for shows; omitted (with no `episodes`) = every season.
    seasons: Option<Vec<i32>>,
    /// Individual episodes of a show.
    #[serde(default)]
    episodes: Option<Vec<Ep>>,
}

/// The user's earlier request for this title, if it is still open: its seasons and episodes.
async fn open_parts(
    pool: &PgPool,
    a: &Authed,
    media_type: &str,
    tmdb_id: i64,
) -> Result<Option<(Option<Vec<i32>>, Vec<Ep>)>, ApiError> {
    let row: Option<(Option<Value>, Option<Value>, String)> =
        sqlx::query_as("SELECT seasons, episodes, status FROM media_requests WHERE media_type = $1 AND tmdb_id = $2 AND user_id = $3 AND profile_id IS NOT NULL AND ($4::bigint IS NULL OR profile_id = $4)").bind(media_type).bind(tmdb_id).bind(a.user).bind(crate::reqperm::profile_scope(pool, a).await?).fetch_optional(pool).await?;
    Ok(row
        .filter(|r| !matches!(r.2.as_str(), "available" | "declined"))
        .map(|(s, e, _)| {
            (
                s.and_then(|v| serde_json::from_value(v).ok()),
                e.and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default(),
            )
        }))
}

async fn create(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<NewRequest>,
) -> Result<Json<Value>, ApiError> {
    let s = may_request(&state, &a).await?;
    if b.media_type != "movie" && b.media_type != "tv" {
        return Err(ApiError::bad_request("mediaType must be movie or tv"));
    }
    if b.seasons
        .as_ref()
        .is_some_and(|v| v.is_empty() || v.iter().any(|n| *n < 0))
    {
        return Err(ApiError::bad_request(
            "seasons must be a non-empty list of season numbers",
        ));
    }
    if b.episodes
        .as_ref()
        .is_some_and(|v| v.is_empty() || v.iter().any(|e| e.season < 0 || e.episode < 1))
    {
        return Err(ApiError::bad_request(
            "episodes must be a non-empty list of {season, episode}",
        ));
    }
    if b.media_type == "movie" && (b.seasons.is_some() || b.episodes.is_some()) {
        return Err(ApiError::bad_request("seasons and episodes are for shows"));
    }
    // Someone else already asked for all of it: no second request, just "Notify me".
    if b.seasons.is_none() && b.episodes.is_none() {
        let other: Option<(i64, String, Option<i32>, Option<String>)> = sqlx::query_as(
            "SELECT id, title, year, poster_path FROM media_requests
              WHERE media_type = $1 AND tmdb_id = $2 AND (user_id <> $3 OR profile_id IS NULL OR ($4::bigint IS NOT NULL AND profile_id <> $4)) AND status NOT IN ('declined', 'available')
                AND seasons IS NULL AND episodes IS NULL
                AND NOT EXISTS (SELECT 1 FROM media_requests m WHERE m.media_type = $1 AND m.tmdb_id = $2 AND m.user_id = $3
                                AND m.profile_id IS NOT NULL AND ($4::bigint IS NULL OR m.profile_id = $4))
              ORDER BY created_at LIMIT 1",
        )
        .bind(&b.media_type)
        .bind(b.tmdb_id)
        .bind(a.user)
        .bind(crate::reqperm::profile_scope(state.catalog.pool(), &a).await?)
        .fetch_optional(state.catalog.pool())
        .await?;
        if let Some((id, title, year, poster)) = other {
            let poster = poster.map(|p| format!("{TMDB_IMG}{p}"));
            crate::wanted::add_row(
                state.catalog.pool(),
                a.profile.0,
                &b.media_type,
                b.tmdb_id,
                &title,
                year,
                poster.as_deref(),
            )
            .await?;
            return Ok(Json(
                json!({ "id": id.to_string(), "title": title, "status": "watching" }),
            ));
        }
    }
    let perms = check_request(&state, &a, &b).await?;
    if s.native() {
        return native_create(&state, &a, &s, &perms, b).await;
    }
    // Details for the local record (title, year, poster) come from Seerr too.
    let details = seerr(
        &s,
        reqwest::Method::GET,
        &format!("/{}/{}", b.media_type, b.tmdb_id),
        &[],
        None,
    )
    .await?;
    let title = details
        .get("title")
        .or_else(|| details.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("Unknown")
        .to_string();
    let date = details
        .get("releaseDate")
        .or_else(|| details.get("firstAirDate"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let year: Option<i32> = date.get(..4).and_then(|y| y.parse().ok());
    let poster = details
        .get("posterPath")
        .and_then(Value::as_str)
        .map(str::to_owned);
    // Seerr requests whole seasons only: single episodes ask for their season.
    let mut asked: Option<Vec<i32>> = b.seasons.clone();
    if let Some(eps) = &b.episodes {
        let mut v = asked.take().unwrap_or_default();
        v.extend(eps.iter().map(|e| e.season));
        v.sort_unstable();
        v.dedup();
        asked = Some(v);
    }
    let mut body = json!({ "mediaType": b.media_type, "mediaId": b.tmdb_id });
    if b.media_type == "tv" {
        body["seasons"] = match &asked {
            Some(v) => json!(v),
            None => json!("all"),
        };
    }
    let (m_seasons, m_episodes) = if b.media_type == "tv" {
        let old = open_parts(state.catalog.pool(), &a, &b.media_type, b.tmdb_id).await?;
        crate::missing::merge_parts(
            old,
            b.seasons.clone(),
            b.episodes.clone().unwrap_or_default(),
        )
    } else {
        (None, Vec::new())
    };
    let r = seerr(&s, reqwest::Method::POST, "/request", &[], Some(body)).await?;
    let seerr_id = r.get("id").and_then(Value::as_i64);
    let row: (i64,) = sqlx::query_as(
        "INSERT INTO media_requests (user_id, profile_id, media_type, tmdb_id, title, year, poster_path, seasons, seerr_request_id, episodes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         ON CONFLICT (media_type, tmdb_id, user_id, (coalesce(profile_id, 0))) DO UPDATE SET seerr_request_id = EXCLUDED.seerr_request_id,
             seasons = EXCLUDED.seasons, episodes = EXCLUDED.episodes, status = 'pending', updated_at = now()
         RETURNING id",
    )
    .bind(a.user)
    .bind(a.profile.0)
    .bind(&b.media_type)
    .bind(b.tmdb_id)
    .bind(&title)
    .bind(year)
    .bind(&poster)
    .bind(m_seasons.as_ref().map(|v| json!(v)))
    .bind(seerr_id)
    .bind((!m_episodes.is_empty()).then(|| json!(m_episodes)))
    .fetch_one(state.catalog.pool())
    .await?;
    Ok(Json(
        json!({ "id": row.0.to_string(), "title": title, "status": "pending" }),
    ))
}

/// May this user make this request: right permission and, unless they manage requests, room left
/// in their quota for what is new in it.
async fn check_request(
    state: &ApiState,
    a: &Authed,
    b: &NewRequest,
) -> Result<crate::reqperm::Perms, ApiError> {
    let pool = state.catalog.pool();
    let p = crate::reqperm::perms_of(pool, a.user).await?;
    if !p.can_request(&b.media_type) {
        return Err(ApiError::forbidden(if b.media_type == "movie" {
            "you can't request movies"
        } else {
            "you can't request series"
        }));
    }
    if let Some(q) = p.quota_for(&b.media_type) {
        let old = open_parts(pool, a, &b.media_type, b.tmdb_id).await?;
        let eps = |v: &[Ep]| v.iter().map(|e| (e.season, e.episode)).collect::<Vec<_>>();
        let cost = if b.media_type == "movie" {
            i64::from(old.is_none())
        } else {
            let (ns, ne) = crate::missing::merge_parts(
                old.clone(),
                b.seasons.clone(),
                b.episodes.clone().unwrap_or_default(),
            );
            let before = old
                .map(|(s, e)| crate::reqperm::cost("tv", s.as_deref(), &eps(&e)))
                .unwrap_or(0);
            (crate::reqperm::cost("tv", ns.as_deref(), &eps(&ne)) - before).max(0)
        };
        let scope = crate::reqperm::profile_scope(pool, a).await?;
        let used = crate::reqperm::used(pool, a.user, scope, &b.media_type, q.days).await?;
        if cost > 0 && used + cost > q.limit {
            let st = crate::reqperm::quota_state(q, used);
            return Err(ApiError::forbidden(&format!(
                "you've reached your request limit ({})",
                crate::reqperm::quota_text(&b.media_type, &st)
            )));
        }
    }
    Ok(p)
}

async fn native_create(
    state: &ApiState,
    a: &Authed,
    s: &Settings,
    perms: &crate::reqperm::Perms,
    b: NewRequest,
) -> Result<Json<Value>, ApiError> {
    let tmdb = tmdb_of(state)?;
    let scope = crate::reqperm::profile_scope(state.catalog.pool(), a).await?;
    let d = if b.media_type == "movie" {
        tmdb.movie(b.tmdb_id).await
    } else {
        tmdb.tv(b.tmdb_id).await
    }
    .map_err(|e| match e {
        tachyon_metadata::tmdb::TmdbError::Status(404, _) => {
            ApiError::not_found("TMDB has no such title")
        }
        e => ApiError::outside(&format!("TMDB: {e}")),
    })?;
    let title = d.display_name().to_string();
    let year: Option<i32> = d
        .date()
        .and_then(|x| x.get(..4))
        .and_then(|y| y.parse().ok());
    let status = if s.auto_approve || perms.auto_approves(&b.media_type) {
        "approved"
    } else {
        "pending"
    };
    let before: Option<String> = sqlx::query_scalar(
        "SELECT status FROM media_requests WHERE media_type = $1 AND tmdb_id = $2 AND user_id = $3
          AND profile_id IS NOT NULL AND ($4::bigint IS NULL OR profile_id = $4)",
    )
    .bind(&b.media_type)
    .bind(b.tmdb_id)
    .bind(a.user)
    .bind(scope)
    .fetch_optional(state.catalog.pool())
    .await?;
    let (m_seasons, m_episodes) = if b.media_type == "tv" {
        let old = open_parts(state.catalog.pool(), a, &b.media_type, b.tmdb_id).await?;
        crate::missing::merge_parts(
            old,
            b.seasons.clone(),
            b.episodes.clone().unwrap_or_default(),
        )
    } else {
        (None, Vec::new())
    };
    // A finished show request starts over when more is asked for; a finished movie stays done.
    let row: (i64, String) = sqlx::query_as(
        "INSERT INTO media_requests (user_id, profile_id, media_type, tmdb_id, title, year, poster_path, seasons, backend, status, episodes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'native', $9, $10)
         ON CONFLICT (media_type, tmdb_id, user_id, (coalesce(profile_id, 0))) DO UPDATE SET seasons = EXCLUDED.seasons, episodes = EXCLUDED.episodes, backend = 'native',
             status = CASE WHEN media_requests.status IN ('declined', 'failed') OR (media_requests.status = 'available' AND EXCLUDED.media_type = 'tv') THEN EXCLUDED.status ELSE media_requests.status END,
             attempts = CASE WHEN media_requests.status IN ('declined', 'failed') OR (media_requests.status = 'available' AND EXCLUDED.media_type = 'tv') THEN 0 ELSE media_requests.attempts END,
             created_at = CASE WHEN media_requests.status IN ('declined', 'failed') THEN now() ELSE media_requests.created_at END,
             decline_reason = CASE WHEN media_requests.status = 'declined' THEN NULL ELSE media_requests.decline_reason END,
             fulfilled = CASE WHEN media_requests.status IN ('declined', 'failed', 'available') THEN '[]'::jsonb ELSE media_requests.fulfilled END,
             detail = CASE WHEN media_requests.status IN ('declined', 'failed', 'available') AND EXCLUDED.media_type = 'tv' THEN NULL ELSE media_requests.detail END,
             next_try_at = CASE WHEN media_requests.status IN ('declined', 'failed', 'available') THEN NULL ELSE media_requests.next_try_at END, updated_at = now()
         RETURNING id, status",
    )
    .bind(a.user)
    .bind(a.profile.0)
    .bind(&b.media_type)
    .bind(b.tmdb_id)
    .bind(&title)
    .bind(year)
    .bind(&d.poster_path)
    .bind(m_seasons.as_ref().map(|v| json!(v)))
    .bind(status)
    .bind((!m_episodes.is_empty()).then(|| json!(m_episodes)))
    .fetch_one(state.catalog.pool())
    .await?;
    if row.1 == "pending"
        && matches!(
            before.as_deref(),
            None | Some("declined" | "failed" | "available")
        )
    {
        notify_request(
            state.catalog.pool(),
            row.0,
            "request_pending",
            Some(a.user),
            None,
        )
        .await;
    }
    // Approved on the spot: the Discord channel still hears that someone asked.
    if row.1 == "approved"
        && matches!(
            before.as_deref(),
            None | Some("declined" | "failed" | "available")
        )
    {
        notify_request(
            state.catalog.pool(),
            row.0,
            "request_approved",
            Some(a.user),
            None,
        )
        .await;
    }
    Ok(Json(
        json!({ "id": row.0.to_string(), "title": title, "status": row.1, "lifecycle": crate::reqperm::lifecycle(&row.1, false) }),
    ))
}

#[derive(Deserialize)]
struct ListQ {
    /// `all` (people who manage requests) or mine (default).
    scope: Option<String>,
    /// Only requests with this status (`pending`, `approved`, `failed`, ...).
    status: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    user_name: String,
    media_type: String,
    tmdb_id: i64,
    title: String,
    year: Option<i32>,
    poster_path: Option<String>,
    seasons: Option<Value>,
    episodes: Option<Value>,
    fulfilled: Value,
    seerr_request_id: Option<i64>,
    status: String,
    created_at: chrono::DateTime<chrono::Utc>,
    title_id: Option<i64>,
    backend: String,
    detail: Option<String>,
    user_id: i64,
    profile_id: Option<i64>,
    decline_reason: Option<String>,
    tried: Value,
    decided_by_name: Option<String>,
    /// It is in the library, but hidden because of the languages it is in.
    hidden_id: Option<i64>,
    hidden_langs: Option<Vec<String>>,
}

/// "Chinese", "Chinese and Thai".
fn language_names(codes: &[String]) -> String {
    let names: Vec<String> = codes
        .iter()
        .map(|c| {
            tachyon_playback::subs::language_info(c)
                .map_or_else(|| c.to_uppercase(), |l| l.2.to_owned())
        })
        .collect();
    match names.split_last() {
        None => "another language".into(),
        Some((one, [])) => one.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// Does a request belong to the caller's profile (any of the account's, when `scope` is None)?
///
/// A request with no profile was made by the server itself (a Top 10 title it asked for), and is
/// nobody's: it only counts as "requested" for everyone.
fn mine_profile(profile: Option<i64>, scope: Option<i64>) -> bool {
    profile.is_some() && (scope.is_none() || profile == scope)
}

/// Seerr request status: 1 pending approval, 2 approved, 3 declined, 4 failed, 5 completed;
/// media status 5 means it's available.
fn request_status(v: &Value) -> Option<&'static str> {
    if v.pointer("/media/status").and_then(Value::as_i64) == Some(5) {
        return Some("available");
    }
    Some(match v.get("status").and_then(Value::as_i64)? {
        1 => "pending",
        2 => "approved",
        3 => "declined",
        4 => "failed",
        5 => "available",
        _ => return None,
    })
}

/// A request for a movie or a whole show (no particular seasons or episodes): the title being
/// in the library is enough to call it done.
fn whole(media_type: &str, seasons: &Option<Value>, episodes: &Option<Value>) -> bool {
    media_type == "movie" || (seasons.is_none() && episodes.is_none())
}

async fn list(
    State(state): State<ApiState>,
    a: Authed,
    Query(q): Query<ListQ>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let all = q.scope.as_deref() == Some("all");
    if all {
        require_manage(&state, &a).await?;
    }
    let scope = crate::reqperm::profile_scope(pool, &a).await?;
    let mut rows: Vec<Row> = sqlx::query_as(
        "SELECT r.id, u.name AS user_name, r.media_type, r.tmdb_id, r.title, r.year, r.poster_path, r.seasons, r.episodes, r.fulfilled, r.seerr_request_id, r.status, r.created_at, r.backend, r.detail, r.user_id, r.profile_id, r.decline_reason, r.tried, (SELECT d.name FROM users d WHERE d.id = r.decided_by) AS decided_by_name,
                (SELECT t.id FROM titles t WHERE t.tmdb_id = r.tmdb_id AND t.kind = CASE r.media_type WHEN 'movie' THEN 'movie' ELSE 'show' END AND t.playable AND NOT t.lang_hidden LIMIT 1) AS title_id,
                h.id AS hidden_id, h.lang_found AS hidden_langs
         FROM media_requests r JOIN users u ON u.id = r.user_id
         LEFT JOIN titles h ON r.status NOT IN ('available', 'declined', 'pending') AND h.tmdb_id = r.tmdb_id AND h.kind = CASE r.media_type WHEN 'movie' THEN 'movie' ELSE 'show' END AND h.playable AND h.lang_hidden
         WHERE ($1 OR (r.user_id = $2 AND r.profile_id IS NOT NULL AND ($4::bigint IS NULL OR r.profile_id = $4))) AND ($3::text IS NULL OR r.status = $3) ORDER BY (r.status = 'pending') DESC, r.created_at DESC LIMIT 200",
    )
    .bind(all)
    .bind(a.user)
    .bind(q.status.as_deref().filter(|s| !s.is_empty()))
    .bind(scope)
    .fetch_all(pool)
    .await?;
    // Refresh statuses that can still change (best effort; Seerr being down keeps the last ones).
    let s = settings(pool).await?;
    for r in rows.iter_mut().filter(|r| {
        r.backend == "native"
            && r.title_id.is_some()
            && r.status != "available"
            && whole(&r.media_type, &r.seasons, &r.episodes)
    }) {
        r.status = "available".into();
        mark_available(pool, r.id).await;
    }
    if ready(&s, true) && !s.native() {
        for r in rows.iter_mut().filter(|r| {
            r.backend == "seerr" && !matches!(r.status.as_str(), "available" | "declined")
        }) {
            if r.title_id.is_some() && whole(&r.media_type, &r.seasons, &r.episodes) {
                r.status = "available".into();
            } else if let Some(id) = r.seerr_request_id {
                if let Ok(v) = seerr(
                    &s,
                    reqwest::Method::GET,
                    &format!("/request/{id}"),
                    &[],
                    None,
                )
                .await
                {
                    if let Some(st) = request_status(&v) {
                        r.status = st.into();
                    }
                }
            } else {
                continue;
            }
            let _ = sqlx::query("UPDATE media_requests SET status = $2, updated_at = now() WHERE id = $1 AND status <> $2").bind(r.id).bind(&r.status).execute(pool).await;
        }
    }
    // only a title this profile can open gets a Play button (not one hidden from it)
    let ids: Vec<i64> = rows.iter().filter_map(|r| r.title_id).collect();
    let visible: std::collections::HashSet<i64> = if ids.is_empty() {
        Default::default()
    } else {
        state
            .qa(&a)
            .await?
            .visible(ids)
            .await?
            .into_iter()
            .collect()
    };
    for r in rows.iter_mut() {
        if r.title_id.is_some_and(|t| !visible.contains(&t)) {
            r.title_id = None;
        }
    }
    let torrents = if rows
        .iter()
        .any(|r| r.backend == "native" && r.status == "sent")
    {
        crate::progress::feed(pool).await
    } else {
        None
    };
    let mut progress: Vec<Option<Value>> = Vec::with_capacity(rows.len());
    for r in &rows {
        if r.backend != "native" {
            progress.push(None);
            continue;
        }
        let episodes = if r.media_type == "tv"
            && !matches!(r.status.as_str(), "pending" | "declined" | "available")
        {
            crate::progress::series_episodes(
                pool,
                r.tmdb_id,
                r.seasons.as_ref(),
                r.episodes.as_ref(),
            )
            .await
        } else {
            None
        };
        progress.push(crate::progress::describe(
            &crate::progress::Input {
                kind: &r.media_type,
                status: &r.status,
                detail: r.detail.as_deref(),
                tried: &r.tried,
                episodes,
                hidden: r
                    .hidden_id
                    .map(|_| language_names(r.hidden_langs.as_deref().unwrap_or_default())),
            },
            torrents.as_deref().map(|v| v.as_slice()),
        ));
    }
    let items: Vec<Value> = rows
        .iter()
        .zip(progress)
        .map(|(r, progress)| {
            json!({
                "progress": progress,
                "hiddenTitleId": r.hidden_id.map(|t| t.to_string()),
                "id": r.id.to_string(), "user": r.user_name, "mediaType": r.media_type, "tmdbId": r.tmdb_id, "title": r.title, "year": r.year,
                "poster": r.poster_path.as_ref().map(|p| format!("{TMDB_IMG}{p}")), "seasons": r.seasons, "episodes": r.episodes, "fulfilled": r.fulfilled, "status": r.status,
                "createdAt": r.created_at, "titleId": r.title_id.map(|t| t.to_string()), "backend": r.backend, "detail": r.detail,
                "userId": r.user_id.to_string(), "mine": r.user_id == a.user && mine_profile(r.profile_id, scope), "declineReason": r.decline_reason, "decidedBy": r.decided_by_name,
                "lifecycle": crate::reqperm::lifecycle(&r.status, r.fulfilled.as_array().is_some_and(|f| !f.is_empty())),
                "canRetry": r.backend == "native" && matches!(r.status.as_str(), "failed" | "sent" | "searching"),
                "missedParts": if r.backend == "native" && matches!(r.status.as_str(), "failed" | "sent") { r.detail.as_deref().map(missed_parts).unwrap_or_default() } else { Vec::new() },
            })
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

async fn cancel(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such request"))?;
    let pool = state.catalog.pool();
    let row: Option<(i64, Option<i64>, String, String)> = sqlx::query_as(
        "SELECT user_id, seerr_request_id, status, backend FROM media_requests WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((owner, seerr_id, status, backend)) = row else {
        return Err(ApiError::not_found("no such request"));
    };
    let perms = crate::admin_queries::permissions_of(pool, a.user)
        .await?
        .unwrap_or_default();
    if owner != a.user && !crate::admin::is_admin(&perms) {
        return Err(ApiError::not_found("no such request"));
    }
    // Only a request still waiting for approval is withdrawn in Seerr too.
    if status == "pending" && backend == "seerr" {
        if let Some(sid) = seerr_id {
            let s = settings(pool).await?;
            if ready(&s, true) && !s.native() {
                let _ = seerr(
                    &s,
                    reqwest::Method::DELETE,
                    &format!("/request/{sid}"),
                    &[],
                    None,
                )
                .await;
            }
        }
    }
    sqlx::query("DELETE FROM media_requests WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

async fn admin_config(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(public(&settings(state.catalog.pool()).await?)))
}

/// `{enabled?, url?, apiKey?}`; an empty `apiKey` clears it, a missing one keeps it.
fn merged(cur: &Settings, b: &Value) -> Result<Settings, ApiError> {
    let mut s = cur.clone();
    if let Some(v) = b.get("enabled") {
        s.enabled = v
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("enabled must be true or false"))?;
    }
    if let Some(v) = b.get("url") {
        let u = v
            .as_str()
            .ok_or_else(|| ApiError::bad_request("url must be text"))?
            .trim()
            .trim_end_matches('/')
            .to_string();
        if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
            return Err(ApiError::bad_request(
                "url must start with http:// or https://",
            ));
        }
        s.url = u;
    }
    if let Some(v) = b.get("apiKey") {
        s.api_key = v
            .as_str()
            .ok_or_else(|| ApiError::bad_request("apiKey must be text"))?
            .trim()
            .to_string();
    }
    if let Some(v) = b.get("mode") {
        s.mode = match v.as_str() {
            Some(m @ ("native" | "seerr")) => m.to_owned(),
            _ => return Err(ApiError::bad_request("mode must be native or seerr")),
        };
    }
    if let Some(v) = b.get("perAccount") {
        s.per_account = v
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("perAccount must be true or false"))?;
    }
    if let Some(v) = b.get("autoApproveAdmins") {
        s.auto_approve_admins = Some(
            v.as_bool()
                .ok_or_else(|| ApiError::bad_request("autoApproveAdmins must be true or false"))?,
        );
    }
    for (k, slot) in [
        ("movieQuota", &mut s.movie_quota),
        ("seriesQuota", &mut s.series_quota),
    ] {
        if let Some(v) = b.get(k) {
            let q: crate::reqperm::Quota = serde_json::from_value(v.clone())
                .map_err(|_| ApiError::bad_request(&format!("{k} must be {{limit, days}}")))?;
            if q.limit < 0
                || q.days < 0
                || q.limit > 1000
                || q.days > 3650
                || (q.limit > 0) != (q.days > 0)
            {
                return Err(ApiError::bad_request(&format!(
                    "{k}: set both a limit and a number of days, or neither"
                )));
            }
            *slot = q;
        }
    }
    if let Some(v) = b.get("autoApprove") {
        s.auto_approve = v
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("autoApprove must be true or false"))?;
    }
    let text = |o: &Value, k: &str| -> Result<Option<String>, ApiError> {
        o.get(k)
            .map(|v| {
                v.as_str()
                    .map(|x| x.trim().to_string())
                    .ok_or_else(|| ApiError::bad_request(&format!("{k} must be text")))
            })
            .transpose()
    };
    let url = |u: String| -> Result<String, ApiError> {
        let u = u.trim_end_matches('/').to_string();
        if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
            return Err(ApiError::bad_request(
                "urls must start with http:// or https://",
            ));
        }
        Ok(u)
    };
    if let Some(o) = b.get("indexer") {
        if let Some(k) = text(o, "kind")? {
            if !matches!(k.as_str(), "schrodrive" | "prowlarr" | "jackett" | "") {
                return Err(ApiError::bad_request(
                    "indexer kind must be schrodrive, prowlarr or jackett",
                ));
            }
            s.indexer.kind = k;
        }
        if let Some(u) = text(o, "url")? {
            s.indexer.url = url(u)?;
        }
        if let Some(k) = text(o, "apiKey")? {
            s.indexer.api_key = k;
        }
    }
    if let Some(o) = b.get("client") {
        if let Some(k) = text(o, "kind")? {
            if !matches!(k.as_str(), "schrodrive" | "qbittorrent" | "") {
                return Err(ApiError::bad_request(
                    "client kind must be schrodrive or qbittorrent",
                ));
            }
            s.client.kind = k;
        }
        if let Some(u) = text(o, "url")? {
            s.client.url = url(u)?;
        }
        if let Some(x) = text(o, "username")? {
            s.client.username = x;
        }
        if let Some(x) = text(o, "password")? {
            s.client.password = x;
        }
        if let Some(x) = text(o, "category")? {
            s.client.category = x;
        }
        if let Some(v) = o.get("fallback") {
            s.client.fallback = Some(
                v.as_bool()
                    .ok_or_else(|| ApiError::bad_request("fallback must be true or false"))?,
            );
        }
    }
    if let Some(q) = b.get("quality") {
        let q: crate::releases::Quality = serde_json::from_value(q.clone())
            .map_err(|e| ApiError::bad_request(&format!("quality: {e}")))?;
        if !matches!(q.resolution, 0 | 720 | 1080 | 2160)
            || q.max_movie_gb < 0.0
            || q.max_episode_gb < 0.0
        {
            return Err(ApiError::bad_request(
                "quality: resolution is 0, 720, 1080 or 2160 and sizes are not negative",
            ));
        }
        s.quality = q;
    }
    if let Some(v) = b.get("trackers") {
        s.trackers =
            crate::trackers::merged(&s.trackers, v).map_err(|e| ApiError::bad_request(&e))?;
    }
    s.share_trackers();
    Ok(s)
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

/// `GET /admin/requests/health`: whether searching for requests works, and what is wrong if not.
async fn search_health(_a: DiagAuthed) -> Json<Value> {
    Json(crate::searchhealth::health().json())
}

/// Checks `{url?, apiKey?}` (falling back to the saved ones) against Seerr's `/auth/me`.
async fn admin_test(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let s = merged(&settings(state.catalog.pool()).await?, &b)?;
    s.share_key(); // the one just typed in
    match b.get("target").and_then(Value::as_str) {
        Some("indexer") => {
            return Ok(Json(match crate::fulfil::test_indexer(&s.indexer).await {
                Ok(n) => json!({ "ok": true, "results": n }),
                Err(e) => json!({ "ok": false, "error": e }),
            }))
        }
        // `tracker` is its place in the list that was sent
        Some("tracker") => {
            let i = b.get("tracker").and_then(Value::as_u64).unwrap_or(0) as usize;
            let t = s
                .trackers
                .get(i)
                .ok_or_else(|| ApiError::bad_request("no such tracker"))?;
            let cat = if t.kind == "gazelle" { "3000" } else { "2000" };
            let words = if t.kind == "gazelle" { "love" } else { "2024" };
            return Ok(Json(
                match crate::trackers::search(t, words, &[cat]).await {
                    Ok(rs) => json!({ "ok": true, "results": rs.len() }),
                    Err(e) => json!({ "ok": false, "error": e }),
                },
            ));
        }
        Some("client") => {
            return Ok(Json(match crate::fulfil::test_client(&s.client).await {
                Ok(v) => json!({ "ok": true, "version": v }),
                Err(e) => json!({ "ok": false, "error": e }),
            }))
        }
        _ => {}
    }
    if s.url.is_empty() || s.api_key.is_empty() {
        return Err(ApiError::bad_request("set the Seerr URL and API key first"));
    }
    match seerr(&s, reqwest::Method::GET, "/status", &[], None).await {
        Ok(v) => {
            // `/status` is public; `/settings/main` proves the key works.
            match seerr(&s, reqwest::Method::GET, "/settings/main", &[], None).await {
                Ok(_) => Ok(Json(json!({ "ok": true, "version": v.get("version") }))),
                Err(e) => Ok(Json(json!({ "ok": false, "error": e.message }))),
            }
        }
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.message }))),
    }
}

/// `POST /admin/requests/{id}/approve|decline|retry` (kept for older clients; same as
/// `POST /requests/{id}/{action}`).
async fn admin_decide(
    State(state): State<ApiState>,
    a: AdminAuthed,
    Path((id, action)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Result<Json<Value>, ApiError> {
    decide(State(state), a.0, Path((id, action)), body).await
}

/// `POST /requests/{id}/approve|decline|retry`, for people who manage requests. A decline takes an
/// optional `{ "reason": "..." }` that the requester is told.
async fn decide(
    State(state): State<ApiState>,
    a: Authed,
    Path((id, action)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Result<Json<Value>, ApiError> {
    require_manage(&state, &a).await?;
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such request"))?;
    if action == "first" {
        let said = go_first(state.catalog.pool(), id).await?;
        return Ok(Json(json!({ "id": id.to_string(), "message": said })));
    }
    let action = crate::reqperm::Action::parse(&action)
        .ok_or_else(|| ApiError::not_found("unknown action"))?;
    let reason = body
        .as_ref()
        .and_then(|b| b.get("reason"))
        .and_then(Value::as_str)
        .map(|r| r.trim().chars().take(500).collect::<String>())
        .filter(|r| !r.is_empty());
    let next = apply(state.catalog.pool(), a.user, id, action, reason.as_deref()).await?;
    Ok(Json(
        json!({ "id": id.to_string(), "status": next, "lifecycle": crate::reqperm::lifecycle(next, false) }),
    ))
}

/// `POST /requests/{id}/first`: past whatever it waits behind. One that is being looked for goes to
/// the front of the search line; one that waits in TorBox's queue is started. Says what happened.
async fn go_first(pool: &PgPool, id: i64) -> Result<String, ApiError> {
    let row: Option<(String, String, Option<String>, Value)> =
        sqlx::query_as("SELECT backend, status, detail, tried FROM media_requests WHERE id = $1")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    let Some((backend, status, detail, tried)) = row else {
        return Err(ApiError::not_found("no such request"));
    };
    if backend != "native" {
        return Err(ApiError::bad_request("Seerr requests are handled in Seerr"));
    }
    match status.as_str() {
        "approved" if detail.as_deref() == Some(AIRING) => Err(ApiError::conflict(
            "It hasn't aired yet, so there is nothing to download",
        )),
        // The search line goes by `updated_at`
        "approved" | "searching" | "failed" => {
            sqlx::query("UPDATE media_requests SET status = 'approved', detail = NULL, attempts = 0, next_try_at = NULL, updated_at = 'epoch' WHERE id = $1 AND status = $2")
                .bind(id)
                .bind(&status)
                .execute(pool)
                .await?;
            Ok("It's next: Tachyon looks for it within a minute".into())
        }
        "sent" => start_queued(pool, &tried, detail.as_deref()).await,
        _ => Err(ApiError::conflict("It isn't waiting for anything")),
    }
}

/// Starts what a request has waiting in TorBox's queue. TorBox has about ten slots, so a long
/// series doesn't get them all at once.
async fn start_queued(
    pool: &PgPool,
    tried: &Value,
    detail: Option<&str>,
) -> Result<String, ApiError> {
    let feed = crate::progress::feed(pool).await.unwrap_or_default();
    let queued = crate::progress::queued(tried, detail, &feed);
    let base = schrodrive_url(pool).await?.unwrap_or_default();
    if queued.is_empty() {
        return Err(ApiError::conflict("It isn't waiting in a queue. If it doesn't move, nobody seeds it: pick another release"));
    }
    let (all, mut started, mut why) = (queued.len(), 0, None);
    for (provider, qid) in queued.into_iter().take(5) {
        let body = json!({ "provider": provider, "id": qid });
        let asked = crate::torrents::schrodrive(
            &base,
            reqwest::Method::POST,
            "/api/progress/start",
            Some(body),
            90,
            "0.20",
        );
        match asked.await {
            Ok(_) => started += 1,
            Err(e) => {
                why = Some(e);
                break;
            }
        }
    }
    crate::progress::forget();
    match why {
        Some(e) if started == 0 => Err(e),
        _ if started == all => Ok("Started".into()),
        _ => Ok(format!(
            "Started {started} of {all}; the others wait their turn"
        )),
    }
}

/// Moves a native request along (see `reqperm::transition`) and tells the requester.
pub(crate) async fn apply(
    pool: &PgPool,
    actor: i64,
    id: i64,
    action: crate::reqperm::Action,
    reason: Option<&str>,
) -> Result<&'static str, ApiError> {
    use crate::reqperm::Action;
    let cur: Option<(String, String)> =
        sqlx::query_as("SELECT backend, status FROM media_requests WHERE id = $1")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    let Some((backend, status)) = cur else {
        return Err(ApiError::not_found("no such request"));
    };
    if backend != "native" {
        return Err(ApiError::bad_request(
            "Seerr requests are approved in Seerr",
        ));
    }
    let next = crate::reqperm::transition(action, &status).map_err(ApiError::conflict)?;
    let n = sqlx::query(
        "UPDATE media_requests SET status = $2, attempts = 0, next_try_at = NULL, detail = NULL, decided_by = $4, decided_at = now(),
             decline_reason = CASE WHEN $2 = 'declined' THEN $5 ELSE NULL END, updated_at = now()
         WHERE id = $1 AND status = $3",
    )
    .bind(id)
    .bind(next)
    .bind(&status)
    .bind(actor)
    .bind(reason)
    .execute(pool)
    .await?;
    if n.rows_affected() == 0 {
        return Err(ApiError::conflict(
            "the request changed; reload and try again",
        ));
    }
    match action {
        Action::Approve => notify_request(pool, id, "request_approved", Some(actor), None).await,
        Action::Decline => notify_request(pool, id, "request_declined", Some(actor), reason).await,
        Action::Retry => {}
    }
    Ok(next)
}

/// A part of a show that a request is looking for: `S01E02`, `S01` (a season), or
/// `S02E15 (2025-12-16)` (a talk show episode, released by air date).
#[derive(Debug, PartialEq)]
struct Part {
    season: i32,
    episode: Option<i32>,
    date: Option<chrono::NaiveDate>,
}

fn parse_part(s: &str) -> Option<Part> {
    let s = s.trim();
    let (head, date) = match s.split_once(" (") {
        Some((h, rest)) => (
            h,
            Some(chrono::NaiveDate::parse_from_str(rest.strip_suffix(')')?, "%Y-%m-%d").ok()?),
        ),
        None => (s, None),
    };
    let rest = head.strip_prefix(['S', 's'])?;
    let (season, episode) = match rest.split_once(['E', 'e']) {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    Some(Part {
        season: season.parse().ok()?,
        episode: match episode {
            Some(e) => Some(e.parse().ok()?),
            None => None,
        },
        date,
    })
}

/// The parts a request's last answer found no release for ("... no fitting release for S01E02, S01E04").
pub(crate) fn missed_parts(detail: &str) -> Vec<String> {
    let Some((_, list)) = detail.rsplit_once("no fitting release for ") else {
        return Vec::new();
    };
    list.split(", ")
        .map(str::trim)
        .filter(|p| parse_part(p).is_some())
        .map(String::from)
        .collect()
}

/// What to look for when someone picks a release by hand for `part` (ignored for films).
async fn want_for(
    tmdb: &tachyon_metadata::TmdbClient,
    media_type: &str,
    tmdb_id: i64,
    part: Option<&str>,
) -> Result<(crate::releases::Want, Option<String>), ApiError> {
    use crate::releases::Want;
    let movie = media_type == "movie";
    let d = if movie {
        tmdb.movie(tmdb_id).await
    } else {
        tmdb.tv(tmdb_id).await
    }
    .map_err(|e| ApiError::outside(&format!("TMDB: {e}")))?;
    let imdb = d.imdb();
    let title = d.display_name().to_string();
    let alt: Vec<String> = d
        .original_title
        .iter()
        .chain(d.original_name.iter())
        .filter(|o| **o != title && o.is_ascii())
        .cloned()
        .collect();
    if movie {
        let year = d
            .date()
            .and_then(|x| x.get(..4))
            .and_then(|y| y.parse().ok());
        return Ok((Want::Movie { title, alt, year }, imdb));
    }
    let p = part
        .and_then(parse_part)
        .ok_or_else(|| ApiError::bad_request("Say which episode, like S01E02"))?;
    let want = match (p.episode, p.date) {
        (Some(_), Some(date)) => Want::Dated { title, alt, date },
        (Some(episode), None) => Want::Episode {
            title,
            alt,
            season: p.season,
            episode,
        },
        (None, _) => Want::Season {
            title,
            alt,
            season: p.season,
        },
    };
    Ok((want, imdb))
}

/// A hand search for a request: what the indexer returned and what Tachyon was looking for.
type Listed =
    std::collections::HashMap<(i64, String), (std::time::Instant, Vec<crate::releases::Release>)>;
static LISTED: std::sync::LazyLock<std::sync::Mutex<Listed>> =
    std::sync::LazyLock::new(Default::default);
const LISTED_FOR: std::time::Duration = std::time::Duration::from_secs(600);

/// What a search for a request found, if someone looked at it in the last ten minutes.
fn listed(key: &(i64, String)) -> Option<Vec<crate::releases::Release>> {
    let l = LISTED.lock().unwrap();
    l.get(key)
        .filter(|(at, _)| at.elapsed() < LISTED_FOR)
        .map(|(_, rs)| rs.clone())
}

fn remember(key: (i64, String), rs: &[crate::releases::Release]) {
    let mut l = LISTED.lock().unwrap();
    l.retain(|_, (at, _)| at.elapsed() < LISTED_FOR);
    if l.len() < 50 {
        l.insert(key, (std::time::Instant::now(), rs.to_vec()));
    }
}

struct Found {
    releases: Vec<crate::releases::Release>,
    want: Option<crate::releases::Want>,
    query: String,
    tried: Vec<String>,
    settings: Settings,
    status: String,
    detail: Option<String>,
}

async fn find_releases(
    state: &ApiState,
    id: i64,
    part: Option<&str>,
    text: Option<&str>,
    // What was listed a moment ago will do: a search takes many seconds
    again: bool,
) -> Result<Found, ApiError> {
    let pool = state.catalog.pool();
    let row: Option<(String, i64, Value, String, String, Option<String>)> = sqlx::query_as(
        "SELECT media_type, tmdb_id, tried, backend, status, detail FROM media_requests WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((media_type, tmdb_id, tried, backend, status, detail)) = row else {
        return Err(ApiError::not_found("no such request"));
    };
    if backend != "native" {
        return Err(ApiError::bad_request("Seerr requests are handled in Seerr"));
    }
    let mut settings = settings(pool).await?;
    // Everything is listed for someone who picks by hand; where it goes is chosen with it
    settings.indexer.debrid_only = false;
    if !settings.indexer.ready() || !settings.client.ready() {
        return Err(ApiError::unavailable(
            "Set up the indexer and download client under Requests first",
        ));
    }
    let tmdb = tmdb_of(state)?;
    let movie = media_type == "movie";
    let part = part.map(str::trim).filter(|p| !p.is_empty());
    let text = text.map(str::trim).filter(|t| !t.is_empty());
    let (want, imdb) = if movie || part.is_some() {
        let (want, imdb) = want_for(tmdb, &media_type, tmdb_id, part).await?;
        (Some(want), imdb)
    } else if text.is_some() {
        (None, None)
    } else {
        return Err(ApiError::bad_request("Say which episode, like S01E02"));
    };
    let query = match (&want, text) {
        (_, Some(t)) => t.chars().take(200).collect::<String>(),
        (Some(w), None) => crate::releases::query(w),
        (None, None) => String::new(),
    };
    let key = (id, query.clone());
    let listed = again.then(|| listed(&key)).flatten();
    let releases = match (listed, &want, text) {
        (Some(rs), _, _) => rs,
        (None, Some(w), None) => crate::fulfil::search_for(&settings.indexer, w, imdb.as_deref())
            .await
            .map_err(|e| ApiError::outside(&e))?,
        _ => crate::fulfil::search(&settings.indexer, &query, movie)
            .await
            .map_err(|e| ApiError::outside(&e))?,
    };
    remember(key, &releases);
    Ok(Found {
        releases,
        want,
        query,
        tried: serde_json::from_value(tried).unwrap_or_default(),
        settings,
        status,
        detail,
    })
}

#[derive(Deserialize)]
struct ReleasesQ {
    /// `S01E02`, `S01`, ... (a show; not needed for films).
    part: Option<String>,
    /// Search for this text instead of the usual one.
    q: Option<String>,
}

/// `GET /requests/{id}/releases?part=S01E02&q=`: everything the indexer has for a request that
/// found nothing fitting, best first, with why each one that doesn't fit was ruled out. For
/// people who manage requests, to pick one by hand.
async fn releases_for(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Query(q): Query<ReleasesQ>,
) -> Result<Json<Value>, ApiError> {
    require_manage(&state, &a).await?;
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such request"))?;
    let f = find_releases(&state, id, q.part.as_deref(), q.q.as_deref(), false).await?;
    let mut rows: Vec<(bool, i64, Value)> = f
        .releases
        .iter()
        .map(|r| {
            let tried = f.tried.iter().any(|t| t == &r.title);
            let why = if tried {
                Some("already sent")
            } else {
                f.want
                    .as_ref()
                    .and_then(|w| crate::releases::reject(r, w, &f.settings.quality))
            };
            let sc = crate::releases::score(r, &f.settings.quality);
            (
                why.is_none(),
                sc,
                json!({ "title": r.title, "size": r.size, "seeders": r.seeders, "indexer": r.indexer, "fits": why.is_none(), "why": why, "private": r.last || r.tracker.is_some() }),
            )
        })
        .collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    Ok(Json(json!({
        "query": f.query,
        // Where a pick goes, when SchroDrive does the downloading
        "fallback": (f.settings.client.kind == "schrodrive").then(|| f.settings.client.fallback.unwrap_or(true)),
        "releases": rows.into_iter().take(50).map(|r| r.2).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct SeedersBody {
    part: Option<String>,
    q: Option<String>,
    /// The releases to check, as `releases_for` listed them.
    releases: Vec<Named>,
}

#[derive(Deserialize)]
struct Named {
    title: String,
    indexer: Option<String>,
}

/// `POST /requests/{id}/seeders` with `{ part?, q?, releases: [{ title, indexer }] }`: how many
/// people really seed releases that were just listed, in the same order; `null` for not known.
/// `checked` is false when SchroDrive doesn't offer it.
async fn check_seeders(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<SeedersBody>,
) -> Result<Json<Value>, ApiError> {
    require_manage(&state, &a).await?;
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such request"))?;
    let f = find_releases(&state, id, b.part.as_deref(), b.q.as_deref(), true).await?;
    let mut at = Vec::new();
    let mut rs = Vec::new();
    for (i, n) in b.releases.iter().take(40).enumerate() {
        if let Some(r) = f
            .releases
            .iter()
            .find(|r| r.title == n.title && r.indexer == n.indexer)
        {
            at.push(i);
            rs.push(r);
        }
    }
    let mut out: Vec<Option<u32>> = vec![None; b.releases.len().min(40)];
    let counts = crate::fulfil::real_seeders(&f.settings.indexer, &rs).await;
    let checked = counts.is_ok();
    for (i, n) in at.into_iter().zip(counts.unwrap_or_default()) {
        out[i] = n;
    }
    Ok(Json(json!({ "checked": checked, "seeders": out })))
}

#[derive(Deserialize)]
struct PickBody {
    part: Option<String>,
    q: Option<String>,
    /// The release's name, as `releases_for` listed it.
    title: String,
    indexer: Option<String>,
    /// `true`: debrid first, then our own disk. `false`: debrid only. Left out: the server's setting.
    fallback: Option<bool>,
}

/// `POST /requests/{id}/release` with `{ part?, q?, title, indexer?, fallback? }`: sends the release picked
/// by hand to the download client, whether or not it fits the quality settings, and waits for
/// it to arrive like any other. The same search is run again and the release found by name, so
/// the indexer's links (which can hold its key) never go to the browser.
async fn send_release(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<PickBody>,
) -> Result<Json<Value>, ApiError> {
    require_manage(&state, &a).await?;
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such request"))?;
    let f = find_releases(&state, id, b.part.as_deref(), b.q.as_deref(), true).await?;
    if !matches!(
        f.status.as_str(),
        "approved" | "searching" | "sent" | "failed"
    ) {
        return Err(ApiError::conflict(
            "This request isn't waiting for a release",
        ));
    }
    let r = f
        .releases
        .iter()
        .find(|r| r.title == b.title && (b.indexer.is_none() || r.indexer == b.indexer))
        .or_else(|| f.releases.iter().find(|r| r.title == b.title))
        .ok_or_else(|| ApiError::conflict("That release isn't listed any more; search again"))?;
    let mut client = f.settings.client.clone();
    client.fallback = b.fallback.or(client.fallback);
    crate::fulfil::send(&client, r)
        .await
        .map_err(|e| ApiError::outside(&e))?;
    let pool = state.catalog.pool();
    let picked = b.part.as_deref().map(str::trim).unwrap_or_default();
    let left: Vec<String> = f
        .detail
        .as_deref()
        .map(missed_parts)
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p != picked && p.split(" (").next() != Some(picked))
        .collect();
    let detail = if left.is_empty() {
        format!("Sent {}", r.title)
    } else {
        format!(
            "Sent {}; no fitting release for {}",
            r.title,
            left.join(", ")
        )
    };
    let mut tried = f.tried.clone();
    tried.push(r.title.clone());
    sqlx::query("UPDATE media_requests SET status = 'sent', detail = $2, tried = $3, attempts = 0, next_try_at = now() + make_interval(hours => $4), updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(detail.chars().take(500).collect::<String>())
        .bind(json!(tried))
        .bind(ARRIVAL_HOURS as i32)
        .execute(pool)
        .await?;
    if f.status != "sent" {
        notify_request(pool, id, "request_downloading", None, None).await;
    }
    Ok(Json(
        json!({ "id": id.to_string(), "status": "sent", "detail": detail }),
    ))
}

/// `POST /requests/bulk` with `{ ids: [...], action: "approve"|"decline"|"retry", reason? }`.
async fn bulk(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_manage(&state, &a).await?;
    let action = b
        .get("action")
        .and_then(Value::as_str)
        .and_then(crate::reqperm::Action::parse)
        .ok_or_else(|| ApiError::bad_request("action must be approve, decline or retry"))?;
    let ids: Vec<i64> = b
        .get("ids")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| {
                    v.as_str()
                        .and_then(|s| s.parse().ok())
                        .or_else(|| v.as_i64())
                })
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() || ids.len() > 200 {
        return Err(ApiError::bad_request("ids must be 1 to 200 request ids"));
    }
    let reason = b
        .get("reason")
        .and_then(Value::as_str)
        .map(|r| r.trim().chars().take(500).collect::<String>())
        .filter(|r| !r.is_empty());
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for id in ids {
        match apply(state.catalog.pool(), a.user, id, action, reason.as_deref()).await {
            Ok(st) => done.push(json!({ "id": id.to_string(), "status": st })),
            Err(e) => failed.push(json!({ "id": id.to_string(), "error": e.message })),
        }
    }
    Ok(Json(json!({ "done": done, "failed": failed })))
}

#[derive(Deserialize)]
struct EditRequest {
    seasons: Option<Vec<i32>>,
    episodes: Option<Vec<Ep>>,
}

/// `PUT /requests/{id}` changes the seasons or episodes of a show request that hasn't finished: a
/// manager can edit any, the requester their own while it waits for approval.
async fn edit(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<EditRequest>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such request"))?;
    let row: Option<(i64, String, String, String)> = sqlx::query_as(
        "SELECT user_id, status, media_type, backend FROM media_requests WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((owner, status, media_type, backend)) = row else {
        return Err(ApiError::not_found("no such request"));
    };
    let manager = crate::reqperm::perms_of(pool, a.user)
        .await?
        .manage_requests;
    if !manager && (owner != a.user || status != "pending") {
        return Err(if owner == a.user {
            ApiError::forbidden("only requests waiting for approval can be changed")
        } else {
            ApiError::not_found("no such request")
        });
    }
    if media_type != "tv" || backend != "native" {
        return Err(ApiError::bad_request(
            "only seasons of a show request can be changed",
        ));
    }
    if matches!(status.as_str(), "available" | "declined") {
        return Err(ApiError::conflict("this request is finished"));
    }
    let eps = b.episodes.unwrap_or_default();
    if b.seasons.as_ref().is_some_and(|v| v.iter().any(|n| *n < 0))
        || eps.iter().any(|e| e.season < 0 || e.episode < 1)
    {
        return Err(ApiError::bad_request("seasons and episodes are not valid"));
    }
    let (seasons, eps) =
        crate::missing::merge_parts(None, b.seasons.filter(|v| !v.is_empty()), eps);
    sqlx::query("UPDATE media_requests SET seasons = $2, episodes = $3, fulfilled = '[]'::jsonb, tried = '[]'::jsonb, attempts = 0, next_try_at = NULL, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(seasons.as_ref().map(|v| json!(v)))
        .bind((!eps.is_empty()).then(|| json!(eps)))
        .execute(pool)
        .await?;
    Ok(Json(
        json!({ "id": id.to_string(), "seasons": seasons, "episodes": eps }),
    ))
}

/// `GET /requests/for/{movie|tv}/{tmdbId}`: the open requests for a title (for the state chips on
/// the title page and "not in your library" cards). Only people who manage requests, and the
/// requester themselves, see who asked.
async fn for_title(
    State(state): State<ApiState>,
    a: Authed,
    Path((media_type, tmdb_id)): Path<(String, i64)>,
) -> Result<Json<Value>, ApiError> {
    title_requests(state.catalog.pool(), &a, &media_type, tmdb_id).await
}

/// `GET /requests/title/{id}`: the same for a title in the library (empty when it has no TMDB id).
async fn for_library_title(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = crate::parse_id(&id)?;
    state.qa(&a).await?.check_title(id).await?;
    let row: Option<(String, Option<i64>)> =
        sqlx::query_as("SELECT kind, tmdb_id FROM titles WHERE id = $1")
            .bind(id.0)
            .fetch_optional(state.catalog.pool())
            .await?;
    match row {
        Some((kind, Some(tmdb))) if kind == "movie" || kind == "show" => {
            title_requests(
                state.catalog.pool(),
                &a,
                if kind == "movie" { "movie" } else { "tv" },
                tmdb,
            )
            .await
        }
        _ => Ok(Json(json!({ "items": [], "canManage": false }))),
    }
}

async fn title_requests(
    pool: &PgPool,
    a: &Authed,
    media_type: &str,
    tmdb_id: i64,
) -> Result<Json<Value>, ApiError> {
    let manager = crate::reqperm::perms_of(pool, a.user)
        .await?
        .manage_requests;
    type R = (
        i64,
        i64,
        String,
        String,
        Option<Value>,
        Option<Value>,
        Value,
        Option<String>,
        chrono::DateTime<chrono::Utc>,
        String,
        Option<i64>,
    );
    let scope = crate::reqperm::profile_scope(pool, a).await?;
    let rows: Vec<R> = sqlx::query_as(
        "SELECT r.id, r.user_id, u.name, r.status, r.seasons, r.episodes, r.fulfilled, r.decline_reason, r.created_at, r.backend, r.profile_id
         FROM media_requests r JOIN users u ON u.id = r.user_id WHERE r.media_type = $1 AND r.tmdb_id = $2 AND r.status <> 'declined' ORDER BY r.created_at",
    )
    .bind(media_type)
    .bind(tmdb_id)
    .fetch_all(pool)
    .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let mine = r.1 == a.user && mine_profile(r.10, scope);
            json!({
                "id": r.0.to_string(), "status": r.3, "lifecycle": crate::reqperm::lifecycle(&r.3, r.6.as_array().is_some_and(|f| !f.is_empty())), "mine": mine,
                "requestedBy": (manager || mine).then_some(r.2), "seasons": r.4, "episodes": r.5, "createdAt": r.8,
                "canDecide": manager && r.9 == "native" && matches!(r.3.as_str(), "pending"),
            })
        })
        .collect();
    Ok(Json(json!({ "items": items, "canManage": manager })))
}

// ---- notifications ----------------------------------------------------------------------

/// Marks a native request available (once) and tells the requester.
async fn mark_available(pool: &PgPool, id: i64) {
    let n = sqlx::query("UPDATE media_requests SET status = 'available', detail = NULL, next_try_at = NULL, updated_at = now() WHERE id = $1 AND status <> 'available'").bind(id).execute(pool).await;
    if n.is_ok_and(|n| n.rows_affected() > 0) {
        notify_request(pool, id, "request_available", None, None).await;
    }
}

/// Builds and sends the notification for what happened to a request (best effort).
pub(crate) async fn notify_request(
    pool: &PgPool,
    id: i64,
    kind: &str,
    actor: Option<i64>,
    reason: Option<&str>,
) {
    if let Err(e) = try_notify_request(pool, id, kind, actor, reason).await {
        tracing::warn!("request notification: {}", e.message);
    }
}

async fn try_notify_request(
    pool: &PgPool,
    id: i64,
    kind: &str,
    actor: Option<i64>,
    reason: Option<&str>,
) -> Result<(), ApiError> {
    type R = (
        i64,
        String,
        String,
        i64,
        String,
        Option<i32>,
        Option<String>,
        Option<Value>,
        Option<Value>,
        Option<i64>,
    );
    let row: Option<R> = sqlx::query_as(
        "SELECT r.user_id, u.name, r.media_type, r.tmdb_id, r.title, r.year, r.poster_path, r.seasons, r.episodes,
                (SELECT t.id FROM titles t WHERE t.tmdb_id = r.tmdb_id AND t.kind = CASE r.media_type WHEN 'movie' THEN 'movie' ELSE 'show' END AND t.playable AND NOT t.lang_hidden LIMIT 1)
         FROM media_requests r JOIN users u ON u.id = r.user_id WHERE r.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((owner, who, media_type, tmdb_id, title, year, poster, seasons, episodes, title_id)) =
        row
    else {
        return Ok(());
    };
    let seasons: Option<Vec<i32>> = seasons.and_then(|v| serde_json::from_value(v).ok());
    let eps: Vec<Ep> = episodes
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let what = describe(&media_type, seasons.as_deref(), &eps);
    let shown = match year {
        Some(y) => format!("{title} ({y})"),
        None => title.clone(),
    };
    let (subject, message, recipients, link) = match kind {
        "request_searching" => (
            format!("Searching: {shown}"),
            format!("Looking for {what}."),
            Vec::new(),
            "/requests".to_string(),
        ),
        "request_downloading" => (
            format!("Downloading: {shown}"),
            format!("{} was sent to the download client.", capital(&what)),
            Vec::new(),
            "/requests".to_string(),
        ),
        "request_pending" => (
            format!("New request: {shown}"),
            format!("{who} asked for {what}."),
            crate::notify::managers(pool, true).await?,
            "/requests".to_string(),
        ),
        "request_approved" => (
            format!("Approved: {shown}"),
            format!("Your request for {what} was approved."),
            vec![owner],
            "/requests".to_string(),
        ),
        "request_declined" => (
            format!("Declined: {shown}"),
            match reason {
                Some(r) => format!("Your request for {what} was declined: {r}"),
                None => format!("Your request for {what} was declined."),
            },
            vec![owner],
            "/requests".to_string(),
        ),
        "request_available" => (
            format!("Available: {shown}"),
            format!("{what} is ready to watch."),
            vec![owner],
            title_id
                .map(|t| format!("/title/{t}"))
                .unwrap_or_else(|| "/requests".into()),
        ),
        "request_failed" => {
            let mut r = crate::notify::managers(pool, true).await?;
            r.push(owner);
            (
                format!("Couldn't get {shown}"),
                match reason {
                    Some(r) => r.to_owned(),
                    None => format!("Nothing could be downloaded for {what} yet."),
                },
                r,
                "/requests".to_string(),
            )
        }
        _ => return Ok(()),
    };
    let mut ev = crate::notify::Event {
        kind: kind.into(),
        subject,
        message,
        link: Some(link),
        image: poster.map(|p| format!("{TMDB_IMG}{p}")),
        recipients,
        actor,
        vars: Default::default(),
        raw_body: None,
    };
    let channel_message = channel_sentence(kind, &who, &what, reason);
    for (k, v) in [
        ("media_type", media_type),
        ("media_tmdbid", tmdb_id.to_string()),
        ("media_title", title),
        ("request_id", id.to_string()),
        ("requestedBy_username", who),
        ("decline_reason", reason.unwrap_or("").to_string()),
        ("channel_message", channel_message),
    ] {
        ev.vars.insert(k.into(), v);
    }
    crate::notify::emit(pool, ev).await;
    Ok(())
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The sentence for an admin's Discord channel, which names who asked (the notification itself is
/// written to the requester: "Your request ...").
pub(crate) fn channel_sentence(kind: &str, who: &str, what: &str, reason: Option<&str>) -> String {
    match kind {
        "request_pending" => format!("{who} asked for {what}."),
        "request_approved" => format!("The request from {who} for {what} was approved."),
        "request_declined" => match reason {
            Some(r) => format!("The request from {who} for {what} was declined: {r}"),
            None => format!("The request from {who} for {what} was declined."),
        },
        "request_searching" => format!("Looking for {what}, asked for by {who}."),
        "request_downloading" => {
            format!(
                "{} (asked for by {who}) was sent to the download client.",
                capital(what)
            )
        }
        "request_available" => format!("{} (asked for by {who}) is ready to watch.", capital(what)),
        "request_failed" if reason.is_some() => {
            format!(
                "{} (asked for by {who}): {}",
                capital(what),
                reason.unwrap_or_default()
            )
        }
        "request_failed" => {
            format!("Nothing could be downloaded for {what} (asked for by {who}) yet.")
        }
        _ => String::new(),
    }
}

/// "the movie Dune", "season 1 and 2 of Foo" in a notification sentence.
fn describe(media_type: &str, seasons: Option<&[i32]>, eps: &[Ep]) -> String {
    if media_type == "movie" {
        return "the movie".into();
    }
    let mut parts: Vec<String> = Vec::new();
    if let Some(s) = seasons {
        parts.push(format!(
            "season {}",
            s.iter().map(i32::to_string).collect::<Vec<_>>().join(", ")
        ));
    }
    if !eps.is_empty() {
        parts.push(
            eps.iter()
                .map(|e| format!("S{:02}E{:02}", e.season, e.episode))
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    if parts.is_empty() {
        "the series".into()
    } else {
        format!("the series ({})", parts.join(" and "))
    }
}

// ---- the native worker -------------------------------------------------------------------

/// How long a sent release gets to show up before another is tried.
const ARRIVAL_HOURS: i64 = 12;
/// Releases tried for a film that is here but hidden for its language.
const HIDDEN_TRIES: usize = 3;
/// The `detail` of a request whose show isn't out yet.
const AIRING: &str = "Waiting for it to air";
/// Gives up (until an admin retries) after this many tries.
const MAX_ATTEMPTS: i32 = 10;

/// Runs native requests every minute: marks arrivals, searches and sends approved ones, and
/// retries failures with backoff.
pub fn spawn_worker(pool: PgPool, enricher: Option<std::sync::Arc<tachyon_metadata::Enricher>>) {
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        loop {
            if let Err(e) = tick(&pool, enricher.as_deref()).await {
                tracing::warn!("requests worker: {}", e.message);
            }
            if let Err(e) = crate::music_requests::tick(&pool).await {
                tracing::warn!("music requests worker: {}", e.message);
            }
            if let Err(e) = crate::book_requests::tick(&pool).await {
                tracing::warn!("book requests worker: {}", e.message);
            }
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        }
    });
}

#[derive(sqlx::FromRow)]
struct Job {
    id: i64,
    media_type: String,
    tmdb_id: i64,
    seasons: Option<Value>,
    episodes: Option<Value>,
    fulfilled: Value,
    status: String,
    attempts: i32,
    tried: Value,
    detail: Option<String>,
    /// Audio language the release must have (set on English-version requests).
    want_audio: Option<String>,
}

pub async fn tick(
    pool: &PgPool,
    enricher: Option<&tachyon_metadata::Enricher>,
) -> Result<(), ApiError> {
    crate::searchhealth::announce(pool).await;
    // What profiles put on their lists before it was here: on their watchlists now.
    if let Err(e) = crate::wanted::arrivals(pool).await {
        tracing::warn!("list arrivals: {}", e.message);
    }
    // Requests the library already satisfies are finished (and their owners told).
    let done: Vec<i64> = sqlx::query_scalar(
        "UPDATE media_requests r SET status = 'available', detail = NULL, next_try_at = NULL, updated_at = now()
         WHERE r.backend = 'native' AND r.status NOT IN ('available', 'declined')
           AND (r.media_type = 'movie' OR (r.seasons IS NULL AND r.episodes IS NULL))
           AND (EXISTS (SELECT 1 FROM titles t WHERE t.tmdb_id = r.tmdb_id AND t.kind = CASE r.media_type WHEN 'movie' THEN 'movie' ELSE 'show' END AND t.playable AND NOT t.lang_hidden)
                -- the same title in the library twice: only one entry can have the TMDB id
                OR EXISTS (SELECT 1 FROM titles m JOIN titles t ON t.imdb_id = m.imdb_id AND t.kind = m.kind AND t.tmdb_id IS NULL
                           WHERE m.tmdb_id = r.tmdb_id AND m.kind = CASE r.media_type WHEN 'movie' THEN 'movie' ELSE 'show' END AND t.playable AND NOT t.lang_hidden))
         RETURNING r.id",
    )
    .fetch_all(pool)
    .await?;
    for id in done {
        notify_request(pool, id, "request_available", None, None).await;
    }
    follow_up(pool).await?;
    mark_part_arrivals(pool, enricher.map(|e| e.tmdb())).await?;
    let s = settings(pool).await?;
    if !s.native() || !ready(&s, enricher.is_some()) {
        return Ok(());
    }
    let Some(tmdb) = enricher.map(|e| e.tmdb()) else {
        return Ok(());
    };
    let jobs: Vec<Job> = sqlx::query_as(
        "SELECT id, media_type, tmdb_id, seasons, episodes, fulfilled, status, attempts, tried, detail, want_audio FROM media_requests
         WHERE backend = 'native' AND ((status IN ('approved', 'searching') AND (next_try_at IS NULL OR next_try_at <= now())) OR (status IN ('failed', 'sent') AND next_try_at <= now()))
         ORDER BY updated_at LIMIT 3",
    )
    .fetch_all(pool)
    .await?;
    for job in jobs {
        // Another user's request for the same title may already have sent something.
        let twin: Option<(String, Option<String>)> = sqlx::query_as(
            "SELECT status, detail FROM media_requests WHERE backend = 'native' AND media_type = $1 AND tmdb_id = $2 AND id <> $3 AND status = 'sent' AND seasons IS NOT DISTINCT FROM $4 AND episodes IS NOT DISTINCT FROM $5 LIMIT 1",
        )
        .bind(&job.media_type)
        .bind(job.tmdb_id)
        .bind(job.id)
        .bind(&job.seasons)
        .bind(&job.episodes)
        .fetch_optional(pool)
        .await?;
        if job.status == "approved" {
            if let Some((_, detail)) = twin {
                sqlx::query("UPDATE media_requests SET status = 'sent', detail = $2, next_try_at = now() + make_interval(hours => $3), updated_at = now() WHERE id = $1")
                    .bind(job.id)
                    .bind(detail)
                    .bind(ARRIVAL_HOURS as i32)
                    .execute(pool)
                    .await?;
                notify_request(pool, job.id, "request_downloading", None, None).await;
                continue;
            }
        }
        sqlx::query(
            "UPDATE media_requests SET status = 'searching', updated_at = now() WHERE id = $1",
        )
        .bind(job.id)
        .execute(pool)
        .await?;
        // Once per approval: retries and "waiting for it to air" come back with a detail or a status.
        if announce_search(&job.status, job.detail.as_deref()) {
            notify_request(pool, job.id, "request_searching", None, None).await;
        }
        let mut tried: Vec<String> = serde_json::from_value(job.tried.clone()).unwrap_or_default();
        let present = if job.media_type == "tv" {
            crate::missing::present_episodes(pool, job.tmdb_id).await?
        } else {
            Default::default()
        };
        // A request for a particular audio language always rules out other languages' releases.
        let lang = match job.want_audio.as_deref() {
            Some(audio) => Some(crate::langhide::english_pref(audio)),
            None => crate::langhide::release_pref(pool).await,
        };
        let hidden = if job.media_type == "movie" {
            hidden_copy(pool, job.tmdb_id).await?
        } else {
            None
        };
        // It is here in another language and three releases didn't change that: tell whoever asked,
        // and look for an English one again next week instead of downloading more of the same.
        if let Some(langs) = hidden.as_ref().filter(|_| tried.len() >= HIDDEN_TRIES) {
            let why = format!(
                "It's in the library, but only in {}, and the server's language setting hides that. An English copy is looked for every week.",
                language_names(langs)
            );
            if job.detail.as_deref() != Some(why.as_str()) {
                sqlx::query("UPDATE media_requests SET status = 'failed', detail = $2, next_try_at = now() + interval '7 days', updated_at = now() WHERE id = $1")
                    .bind(job.id)
                    .bind(&why)
                    .execute(pool)
                    .await?;
                notify_request(pool, job.id, "request_failed", None, Some(&why)).await;
                continue;
            }
        }
        let outcome = fulfil_one(
            &s,
            tmdb,
            &job,
            &tried,
            &present,
            lang.as_ref(),
            hidden.as_deref(),
        )
        .await;
        match outcome {
            Ok(sent) if !sent.is_empty() => {
                let detail = format!("Sent {}", sent.join(", "));
                tried.extend(sent);
                sqlx::query("UPDATE media_requests SET status = 'sent', detail = $2, tried = $3, next_try_at = now() + make_interval(hours => $4), updated_at = now() WHERE id = $1")
                    .bind(job.id)
                    .bind(detail)
                    .bind(json!(tried))
                    .bind(ARRIVAL_HOURS as i32)
                    .execute(pool)
                    .await?;
                if job.status != "sent" {
                    notify_request(pool, job.id, "request_downloading", None, None).await;
                }
            }
            // Asked for a season that isn't out yet: wait for it (looked at twice a day), not a failure.
            Err(e) if e == NOT_AIRED => {
                sqlx::query("UPDATE media_requests SET status = 'approved', detail = $2, next_try_at = now() + interval '12 hours', updated_at = now() WHERE id = $1")
                    .bind(job.id)
                    .bind(AIRING)
                    .execute(pool)
                    .await?;
            }
            other => {
                let why = match other {
                    Ok(_) => "nothing to send".to_string(),
                    Err(e) => e,
                };
                // "Nothing fits" means something else when the indexers find nothing for anyone
                let blame = crate::searchhealth::health().blame();
                let why = match blame {
                    Some(b)
                        if why.starts_with("no fitting release")
                            || why.contains("found nothing") =>
                    {
                        format!("{b}; {why}")
                    }
                    _ => why,
                };
                let why = if job.status == "sent" && hidden.is_none() {
                    format!(
                        "{} never arrived; {why}",
                        job.detail
                            .as_deref()
                            .and_then(|d| d.split("; no fitting release for").next())
                            .unwrap_or("the last release")
                    )
                } else {
                    why
                };
                let attempts = job.attempts + 1;
                // 1h, 2h, 4h … capped at a day; stop after MAX_ATTEMPTS until an admin retries.
                let wait_h = 2i32.pow((attempts - 1).clamp(0, 5) as u32).min(24);
                let next: Option<i32> = (attempts < MAX_ATTEMPTS).then_some(wait_h);
                sqlx::query(
                    "UPDATE media_requests SET status = 'failed', detail = $2, attempts = $3,
                         next_try_at = CASE WHEN $4::int IS NULL THEN NULL ELSE now() + make_interval(hours => $4::int) END, updated_at = now() WHERE id = $1",
                )
                .bind(job.id)
                .bind(why.chars().take(500).collect::<String>())
                .bind(attempts)
                .bind(next)
                .execute(pool)
                .await?;
                if job.status != "failed" {
                    notify_request(pool, job.id, "request_failed", None, None).await;
                }
            }
        }
    }
    Ok(())
}

/// Looks at what SchroDrive made of the releases that were sent, instead of waiting out
/// `ARRIVAL_HOURS`: ones nobody seeds are replaced soon, and a film that arrived under another
/// TMDB entry than the one asked for (TMDB has some twice) counts as here.
async fn follow_up(pool: &PgPool) -> Result<(), ApiError> {
    use crate::progress::{fate, is_from, patience_mins, Fate};
    type R = (i64, String, i64, Value, Option<String>, f64);
    let rows: Vec<R> = sqlx::query_as(
        "SELECT id, media_type, tmdb_id, tried, detail, (extract(epoch FROM now() - updated_at) / 60)::float8 FROM media_requests
         WHERE backend = 'native' AND status = 'sent' AND next_try_at > now() AND updated_at < now() - interval '5 minutes'",
    )
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let Some(feed) = crate::progress::feed(pool).await else {
        return Ok(());
    };
    for (id, media_type, tmdb_id, tried, detail, mins) in rows {
        let fate = fate(&tried, detail.as_deref(), &feed);
        if fate == Fate::Coming {
            continue;
        }
        let movie = media_type == "movie";
        if movie {
            let paths: Vec<String> = sqlx::query_scalar(
                "SELECT f.path FROM media_requests r
                 JOIN titles t ON t.kind = 'movie' AND lower(t.name) = lower(r.title) AND t.playable AND NOT t.lang_hidden
                   AND (r.year IS NULL OR t.year IS NULL OR abs(t.year - r.year) <= 1)
                 JOIN files f ON f.title_id = t.id AND f.state = 'available' WHERE r.id = $1",
            )
            .bind(id)
            .fetch_all(pool)
            .await?;
            if is_from(&tried, &paths) {
                mark_available(pool, id).await;
                continue;
            }
        }
        let again = match fate {
            Fate::Dead => mins >= patience_mins(&tried, detail.as_deref()),
            // It came, but hidden for its language: that won't change by waiting
            _ => movie && mins >= 30.0 && hidden_copy(pool, tmdb_id).await?.is_some(),
        };
        if again {
            sqlx::query(
                "UPDATE media_requests SET next_try_at = now() WHERE id = $1 AND status = 'sent'",
            )
            .bind(id)
            .execute(pool)
            .await?;
        }
    }
    Ok(())
}

/// The languages of a film that is in the library but hidden because of them.
async fn hidden_copy(pool: &PgPool, tmdb_id: i64) -> Result<Option<Vec<String>>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT lang_found FROM titles WHERE kind = 'movie' AND tmdb_id = $1 AND playable AND lang_hidden",
    )
    .bind(tmdb_id)
    .fetch_optional(pool)
    .await?)
}

/// Whether starting on a request is news: the first look after an approval, not a retry and not
/// the look after "waiting for it to air".
fn announce_search(status: &str, detail: Option<&str>) -> bool {
    status == "approved" && detail.is_none()
}

/// `fulfil_one`'s answer when what was asked for hasn't aired yet.
const NOT_AIRED: &str = "no aired seasons to look for yet";

/// How many of a daily show's latest missing episodes one try looks for.
const DAILY_RECENT: usize = 10;

/// A talk or news show: released by air date rather than episode number, with hundreds of
/// episodes a season. TMDB files them under the genres "Talk" and "News"; a season of 100 or more
/// episodes is the same kind of show without the genre.
fn is_daily(d: &tachyon_metadata::tmdb::Details) -> bool {
    d.genres
        .iter()
        .any(|g| g.name == "Talk" || g.name == "News")
        || d.seasons
            .iter()
            .any(|x| x.season_number > 0 && x.episode_count >= 100)
}

/// Searches and sends for one request; returns the release names sent.
async fn fulfil_one(
    s: &Settings,
    tmdb: &tachyon_metadata::TmdbClient,
    job: &Job,
    tried: &[String],
    present: &std::collections::HashSet<(i32, i32)>,
    lang: Option<&crate::releases::LangPref>,
    hidden: Option<&[String]>,
) -> Result<Vec<String>, String> {
    use crate::releases::{pick_healthy, pick_with, says_language, top, Want};
    // With language hiding on, releases in the wrong language are ruled out and ones that say
    // they have a wanted language come first (so a foreign-only title is fetched in English).
    let movie = job.media_type == "movie";
    let d = if movie {
        tmdb.movie(job.tmdb_id).await
    } else {
        tmdb.tv(job.tmdb_id).await
    }
    .map_err(|e| format!("TMDB: {e}"))?;
    let imdb = d.imdb();
    let title = d.display_name().to_string();
    let alt: Vec<String> = d
        .original_title
        .iter()
        .chain(d.original_name.iter())
        .filter(|o| **o != title && o.is_ascii())
        .cloned()
        .collect();
    let mut sent = Vec::new();
    if movie {
        let want = Want::Movie {
            title,
            alt,
            year: d
                .date()
                .and_then(|x| x.get(..4))
                .and_then(|y| y.parse().ok()),
        };
        let mut rs = crate::fulfil::search_for(&s.indexer, &want, imdb.as_deref()).await?;
        // Here already in a language that is hidden: another copy only helps if it says it has the
        // right one, or the same film is downloaded over and over.
        let only = hidden.zip(lang).map(|(found, l)| {
            rs.retain(|r| says_language(r, &want, l));
            crate::missing::only_in(found)
        });
        crate::fulfil::verify(&s.indexer, &mut rs, |rs, n| {
            top(rs, &want, &s.quality, tried, lang, n)
        })
        .await;
        let (best, why) = pick_with(&rs, &want, &s.quality, tried, lang);
        let r = best.ok_or_else(|| match only {
            Some(only) => {
                format!("{only} so far, which your language settings hide. No copy in your language found yet")
            }
            None => why.unwrap_or_default(),
        })?;
        crate::fulfil::send(&s.client, r).await?;
        sent.push(r.title.clone());
        return Ok(sent);
    }
    let today = chrono::Utc::now().date_naive().to_string();
    let asked: Option<Vec<i32>> = job
        .seasons
        .as_ref()
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    let eps: Vec<Ep> = job
        .episodes
        .as_ref()
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let done: Vec<String> = serde_json::from_value(job.fulfilled.clone()).unwrap_or_default();
    // Whole seasons asked for (all aired ones when nothing in particular was), minus finished ones.
    let seasons: Vec<(i32, i32)> = d
        .seasons
        .iter()
        .filter(|x| {
            x.season_number > 0 && x.air_date.as_deref().is_some_and(|a| a <= today.as_str())
        })
        .filter(|x| match &asked {
            Some(a) => a.contains(&x.season_number),
            None => eps.is_empty(),
        })
        .filter(|x| !done.contains(&format!("S{}", x.season_number)))
        .map(|x| (x.season_number, x.episode_count))
        .collect();
    let lone: Vec<Ep> = eps
        .iter()
        .copied()
        .filter(|e| {
            !present.contains(&(e.season, e.episode))
                && !asked.as_ref().is_some_and(|a| a.contains(&e.season))
        })
        .collect();
    if seasons.is_empty() && lone.is_empty() {
        return Err(NOT_AIRED.into());
    }
    let mut misses = Vec::new();
    if is_daily(&d) {
        // Talk and news shows are released by air date ("Show 2025 12 16"), never as packs or
        // S01E01, and run to hundreds of episodes a season: fetch the latest aired episodes that
        // are missing, newest first, by date. Each later try picks up the next ones.
        let today_d = chrono::Utc::now().date_naive();
        let mut nums: Vec<i32> = seasons.iter().map(|(n, _)| *n).collect();
        nums.sort_unstable();
        let mut look: Vec<i32> = nums.iter().rev().take(2).copied().collect();
        look.extend(lone.iter().map(|e| e.season));
        look.sort_unstable();
        look.dedup();
        let mut wanted: Vec<(i32, i32, chrono::NaiveDate)> = Vec::new();
        for n in look {
            let sd = tmdb
                .season(job.tmdb_id, n)
                .await
                .map_err(|e| format!("TMDB: {e}"))?;
            let whole = seasons.iter().any(|(x, _)| *x == n);
            for e in sd.episodes {
                let Some(date) = e
                    .air_date
                    .as_deref()
                    .and_then(|a| chrono::NaiveDate::parse_from_str(a, "%Y-%m-%d").ok())
                else {
                    continue;
                };
                let asked_for = whole
                    || lone
                        .iter()
                        .any(|l| l.season == n && l.episode == e.episode_number);
                if date <= today_d && asked_for && !present.contains(&(n, e.episode_number)) {
                    wanted.push((n, e.episode_number, date));
                }
            }
        }
        wanted.sort_by_key(|w| std::cmp::Reverse(w.2));
        for (season, episode, date) in wanted.into_iter().take(DAILY_RECENT) {
            let want = Want::Dated {
                title: title.clone(),
                alt: alt.clone(),
                date,
            };
            let mut rs = crate::fulfil::search_for(&s.indexer, &want, imdb.as_deref()).await?;
            crate::fulfil::verify(&s.indexer, &mut rs, |rs, n| {
                top(rs, &want, &s.quality, tried, lang, n)
            })
            .await;
            if let (Some(r), _) = pick_with(&rs, &want, &s.quality, tried, lang) {
                crate::fulfil::send(&s.client, r).await?;
                sent.push(r.title.clone());
                continue;
            }
            // Not every talk show is released by date: Last Week Tonight and Saturday Night
            // Live come as S12E30, so look for the numbered episode too.
            let want = Want::Episode {
                title: title.clone(),
                alt: alt.clone(),
                season,
                episode,
            };
            let mut rs = crate::fulfil::search_for(&s.indexer, &want, imdb.as_deref()).await?;
            crate::fulfil::verify(&s.indexer, &mut rs, |rs, n| {
                top(rs, &want, &s.quality, tried, lang, n)
            })
            .await;
            match pick_with(&rs, &want, &s.quality, tried, lang) {
                (Some(r), _) => {
                    crate::fulfil::send(&s.client, r).await?;
                    sent.push(r.title.clone());
                }
                _ => misses.push(format!("S{season:02}E{episode:02} ({date})")),
            }
        }
        if sent.is_empty() {
            return Err(if misses.is_empty() {
                NOT_AIRED.into()
            } else {
                format!("no fitting release for {}", misses.join(", "))
            });
        }
        return Ok(sent);
    }
    let mut searches = 0;
    for (season, episodes) in seasons {
        let want = Want::Season {
            title: title.clone(),
            alt: alt.clone(),
            season,
        };
        searches += 1;
        let mut rs = crate::fulfil::search_for(&s.indexer, &want, imdb.as_deref()).await?;
        crate::fulfil::verify(&s.indexer, &mut rs, |rs, n| {
            top(rs, &want, &s.quality, tried, lang, n)
        })
        .await;
        if let Some(r) = pick_healthy(&rs, &want, &s.quality, tried, lang) {
            crate::fulfil::send(&s.client, r).await?;
            sent.push(r.title.clone());
            continue;
        }
        // No pack worth relying on (none yet while a season airs, or nobody seeds the ones there
        // are): put the season together from its episodes, skipping the ones that are here.
        let aired: Vec<i32> = match tmdb.season(job.tmdb_id, season).await {
            Ok(sd) => sd
                .episodes
                .iter()
                .filter(|e| e.air_date.as_deref().is_some_and(|a| a <= today.as_str()))
                .map(|e| e.episode_number)
                .collect(),
            Err(_) => vec![],
        };
        let need: Vec<i32> = if aired.is_empty() {
            (1..=episodes).collect()
        } else {
            aired
        }
        .into_iter()
        .filter(|ep| !present.contains(&(season, *ep)))
        .take(30)
        .collect();
        let mut found: Vec<Option<crate::releases::Release>> = Vec::new();
        for ep in &need {
            let want = Want::Episode {
                title: title.clone(),
                alt: alt.clone(),
                season,
                episode: *ep,
            };
            // The search for the season usually brought its episodes up as well
            if let Some(r) = pick_healthy(&rs, &want, &s.quality, tried, lang) {
                found.push(Some(r.clone()));
                continue;
            }
            if searches >= 40 {
                break;
            }
            searches += 1;
            let mut rs = crate::fulfil::search_for(&s.indexer, &want, imdb.as_deref()).await?;
            crate::fulfil::verify(&s.indexer, &mut rs, |rs, n| {
                top(rs, &want, &s.quality, tried, lang, n)
            })
            .await;
            found.push(pick_with(&rs, &want, &s.quality, tried, lang).0.cloned());
        }
        let have: Vec<_> = found.into_iter().flatten().collect();
        // A weak pack still beats a season with holes in it
        if have.len() < need.len() {
            if let (Some(r), _) = pick_with(&rs, &want, &s.quality, tried, lang) {
                crate::fulfil::send(&s.client, r).await?;
                sent.push(r.title.clone());
                continue;
            }
        }
        if have.is_empty() {
            misses.push(format!("S{season:02}"));
        }
        for r in &have {
            if let Err(e) = crate::fulfil::send(&s.client, r).await {
                if sent.is_empty() {
                    return Err(e);
                }
                // What was sent has to be remembered; the rest is looked for again next time
                tracing::warn!("request {}: {}: {e}", job.id, r.title);
                return Ok(sent);
            }
            sent.push(r.title.clone());
        }
    }
    for e in lone {
        if searches >= 40 {
            break;
        }
        searches += 1;
        let want = Want::Episode {
            title: title.clone(),
            alt: alt.clone(),
            season: e.season,
            episode: e.episode,
        };
        let mut rs = crate::fulfil::search_for(&s.indexer, &want, imdb.as_deref()).await?;
        crate::fulfil::verify(&s.indexer, &mut rs, |rs, n| {
            top(rs, &want, &s.quality, tried, lang, n)
        })
        .await;
        match pick_with(&rs, &want, &s.quality, tried, lang) {
            (Some(r), _) => {
                crate::fulfil::send(&s.client, r).await?;
                sent.push(r.title.clone());
            }
            _ => misses.push(format!("S{:02}E{:02}", e.season, e.episode)),
        }
    }
    if sent.is_empty() {
        return Err(format!("no fitting release for {}", misses.join(", ")));
    }
    Ok(sent)
}

/// Marks the parts (seasons, episodes) of native show requests whose files have arrived, and
/// finishes the request when every part is in. Whole-show and movie requests are finished by
/// the title turning up (see `tick`).
async fn mark_part_arrivals(
    pool: &PgPool,
    tmdb: Option<&tachyon_metadata::TmdbClient>,
) -> Result<(), ApiError> {
    type R = (i64, i64, Option<Value>, Option<Value>, Value);
    let rows: Vec<R> = sqlx::query_as(
        "SELECT id, tmdb_id, seasons, episodes, fulfilled FROM media_requests
         WHERE backend = 'native' AND media_type = 'tv' AND status NOT IN ('available', 'declined') AND (seasons IS NOT NULL OR episodes IS NOT NULL)",
    )
    .fetch_all(pool)
    .await?;
    let today = chrono::Utc::now().date_naive().to_string();
    for (id, tmdb_id, seasons, episodes, fulfilled) in rows {
        let seasons: Option<Vec<i32>> = seasons.and_then(|v| serde_json::from_value(v).ok());
        let episodes: Vec<Ep> = episodes
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let parts = crate::missing::request_parts(seasons.as_deref(), &episodes);
        let present = crate::missing::present_episodes(pool, tmdb_id).await?;
        let aired = if present.is_empty() {
            Default::default()
        } else {
            crate::missing::show_data(pool, tmdb, tmdb_id)
                .await
                .ok()
                .flatten()
                .map(|d| d.aired_map(&today))
                .unwrap_or_default()
        };
        let done: Vec<String> = crate::missing::done_parts(&parts, &present, &aired)
            .into_iter()
            .map(|p| p.key())
            .collect();
        if json!(done) == fulfilled {
            continue;
        }
        let all = done.len() == parts.len();
        sqlx::query(
            "UPDATE media_requests SET fulfilled = $2,
                 status = CASE WHEN $3 THEN 'available' ELSE status END,
                 detail = CASE WHEN $3 THEN NULL ELSE detail END,
                 next_try_at = CASE WHEN $3 THEN NULL ELSE next_try_at END, updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(json!(done))
        .bind(all)
        .execute(pool)
        .await?;
        if all {
            notify_request(pool, id, "request_available", None, None).await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn discord_sentences_name_who_asked() {
        let t = |k, r| channel_sentence(k, "ann", "the movie", r);
        assert_eq!(t("request_pending", None), "ann asked for the movie.");
        assert_eq!(
            t("request_declined", Some("too big")),
            "The request from ann for the movie was declined: too big"
        );
        assert_eq!(
            t("request_downloading", None),
            "The movie (asked for by ann) was sent to the download client."
        );
        assert!(t("request_failed", None).contains("ann"));
        assert_eq!(t("nope", None), "");
    }

    #[test]
    fn a_search_is_announced_once_per_approval() {
        assert!(announce_search("approved", None));
        assert!(!announce_search("approved", Some("Waiting for it to air")));
        assert!(!announce_search("searching", None));
        assert!(!announce_search("failed", None));
        assert!(!announce_search("sent", Some("Sent x")));
    }

    #[test]
    fn talk_and_news_shows_are_fetched_by_air_date() {
        let show = |genres: &[&str], counts: &[i32]| {
            serde_json::from_value::<tachyon_metadata::tmdb::Details>(serde_json::json!({
                "id": 1,
                "genres": genres.iter().map(|g| serde_json::json!({"name": g})).collect::<Vec<_>>(),
                "seasons": counts.iter().enumerate().map(|(i, c)| serde_json::json!({"season_number": i, "episode_count": c})).collect::<Vec<_>>(),
            }))
            .unwrap()
        };
        assert!(super::is_daily(&show(&["Talk", "Comedy"], &[0, 150, 160])));
        assert!(super::is_daily(&show(&["News"], &[0, 40])));
        // no genre, but a season of 100+ episodes
        assert!(super::is_daily(&show(&["Comedy"], &[0, 24, 180])));
        // an ordinary show, and specials alone don't count
        assert!(!super::is_daily(&show(
            &["Comedy", "Animation"],
            &[300, 22, 22]
        )));
    }

    #[test]
    fn a_request_is_mine_when_it_is_my_profiles_or_the_account_is_shared() {
        assert!(super::mine_profile(Some(1), Some(1)));
        assert!(!super::mine_profile(Some(2), Some(1)));
        assert!(
            !super::mine_profile(None, Some(1)),
            "the server's own requests are nobody's"
        );
        assert!(super::mine_profile(Some(2), None), "whole account");
        assert!(!super::mine_profile(None, None));
    }

    use super::*;

    #[test]
    fn finds_imdb_ids_in_text_and_links() {
        for t in [
            "tt36881756",
            "  TT36881756 ",
            "https://www.imdb.com/title/tt36881756/",
            "https://m.imdb.com/title/tt36881756",
            "imdb.com/title/tt36881756/?ref_=fn_al_tt_1",
            "https://www.imdb.com/title/tt36881756/reviews/?x=1#top",
            "ted tt36881756 please",
            "tt0133093,",
        ] {
            let got = imdb_id_in(t).unwrap_or_else(|| panic!("no id in {t}"));
            assert!(t.to_lowercase().contains(&got), "{t} gave {got}");
        }
        assert_eq!(imdb_id_in("TT0133093").as_deref(), Some("tt0133093"));
        assert_eq!(imdb_id_in("tt123456789").as_deref(), Some("tt123456789"));
        for t in [
            "",
            "ted",
            "tt123456",
            "tt1234567890",
            "att1234567",
            "tt1234567x",
            "tt",
            "the matrix 1999",
            "https://example.com/ttt1234567",
        ] {
            assert_eq!(imdb_id_in(t), None, "{t}");
        }
    }

    #[test]
    fn search_cache_expires_and_evicts_oldest() {
        let hit = |id| SearchHit {
            media_type: "movie".into(),
            tmdb_id: id,
            title: "x".into(),
            year: None,
            overview: None,
            poster: None,
            status: "none".into(),
            title_id: None,
        };
        let mut c = SearchCache::new(std::time::Duration::from_secs(60), 2);
        c.put("a".into(), vec![hit(1)]);
        c.put("b".into(), vec![hit(2)]);
        assert_eq!(c.get("a").map(|h| h[0].tmdb_id), Some(1));
        c.put("c".into(), vec![hit(3)]);
        assert!(c.get("a").is_none(), "the oldest entry made room");
        assert!(c.get("b").is_some() && c.get("c").is_some());
        let mut short = SearchCache::new(std::time::Duration::ZERO, 2);
        short.put("a".into(), vec![hit(1)]);
        assert!(short.get("a").is_none(), "expired");
    }

    #[test]
    fn hits_keep_movies_and_shows() {
        let v = json!({"results": [
            {"id": 603, "mediaType": "movie", "title": "The Matrix", "releaseDate": "1999-03-30", "posterPath": "/p.jpg", "overview": "Neo.", "mediaInfo": {"status": 5}},
            {"id": 1399, "mediaType": "tv", "name": "Game of Thrones", "firstAirDate": "2011-04-17"},
            {"id": 9, "mediaType": "person", "name": "Someone"}
        ]});
        let h = hits_from(&v);
        assert_eq!(h.len(), 2);
        assert_eq!(
            (h[0].title.as_str(), h[0].year, h[0].status.as_str()),
            ("The Matrix", Some(1999), "available")
        );
        assert_eq!(
            h[0].poster.as_deref(),
            Some("https://image.tmdb.org/t/p/w342/p.jpg")
        );
        assert_eq!(
            (
                h[1].media_type.as_str(),
                h[1].title.as_str(),
                h[1].status.as_str()
            ),
            ("tv", "Game of Thrones", "none")
        );
    }

    #[test]
    fn a_failed_requests_missed_parts_are_read_back() {
        assert_eq!(
            missed_parts("Sent A, B never arrived; no fitting release for S01E02, S01E04, S01E14"),
            ["S01E02", "S01E04", "S01E14"]
        );
        assert_eq!(
            missed_parts("no fitting release for S02E15 (2025-12-16), S03"),
            ["S02E15 (2025-12-16)", "S03"]
        );
        assert!(missed_parts("the indexer found nothing").is_empty());
        assert!(missed_parts("no fitting release for ").is_empty());
        assert_eq!(
            parse_part("s01e02"),
            Some(Part {
                season: 1,
                episode: Some(2),
                date: None
            })
        );
        assert_eq!(parse_part("S1").map(|p| p.episode), Some(None));
        assert!(parse_part("Season 1").is_none());
    }

    #[test]
    fn statuses() {
        assert_eq!(request_status(&json!({"status": 1})), Some("pending"));
        assert_eq!(
            request_status(&json!({"status": 2, "media": {"status": 5}})),
            Some("available")
        );
        assert_eq!(request_status(&json!({})), None);
    }

    #[test]
    fn config_merge_validates_and_keeps_key() {
        let cur = Settings {
            enabled: true,
            url: "http://a".into(),
            api_key: "k".into(),
            ..Default::default()
        };
        let s = merged(&cur, &json!({"url": "http://seerr:5055/"})).unwrap();
        assert_eq!(
            (s.url.as_str(), s.api_key.as_str()),
            ("http://seerr:5055", "k")
        );
        assert!(merged(&cur, &json!({"url": "ftp://x"})).is_err());
        assert_eq!(merged(&cur, &json!({"apiKey": ""})).unwrap().api_key, "");
        assert_eq!(public(&cur)["hasKey"], true);
        assert!(public(&cur).get("apiKey").is_none());
        assert_eq!(
            public(&cur)["mode"],
            "seerr",
            "servers set up before native requests stay on Seerr"
        );
    }

    #[test]
    fn native_config_merges_and_hides_secrets() {
        let cur = Settings::default();
        let s = merged(
            &cur,
            &json!({"mode": "native", "autoApprove": true, "indexer": {"kind": "prowlarr", "url": "http://p:9696/", "apiKey": "ik"},
                    "client": {"kind": "qbittorrent", "url": "http://q:8080", "username": "u", "password": "pw", "category": "tachyon"},
                    "quality": {"resolution": 2160, "maxMovieGb": 50, "maxEpisodeGb": 8, "exclude": ["dubbed"]}}),
        )
        .unwrap();
        assert!(s.native() && s.auto_approve);
        assert_eq!(
            (
                s.indexer.url.as_str(),
                s.client.password.as_str(),
                s.quality.resolution
            ),
            ("http://p:9696", "pw", 2160)
        );
        assert!(ready(
            &Settings {
                enabled: true,
                ..s.clone()
            },
            true
        ));
        assert!(
            !ready(
                &Settings {
                    enabled: true,
                    ..s.clone()
                },
                false
            ),
            "native search needs TMDB"
        );
        let p = public(&s);
        assert_eq!(
            (
                p["indexer"]["hasKey"].clone(),
                p["client"]["hasPassword"].clone()
            ),
            (json!(true), json!(true))
        );
        assert!(
            p.to_string().find("ik").is_none() && !p.to_string().contains("\"pw\""),
            "secrets never leave: {p}"
        );
        let kept = merged(&s, &json!({"client": {"url": "http://q2:8080"}})).unwrap();
        assert_eq!(
            kept.client.password, "pw",
            "a missing password keeps the saved one"
        );
        assert!(merged(&s, &json!({"mode": "radarr"})).is_err());
        assert!(merged(&s, &json!({"indexer": {"kind": "nzbget"}})).is_err());
        assert!(merged(&s, &json!({"quality": {"resolution": 900}})).is_err());
        assert!(merged(&s, &json!({"client": {"url": "q:8080"}})).is_err());
    }
}
