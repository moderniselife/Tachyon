//! YouTube through Tachyon (`/youtube/*`, `/admin/youtube*`). Each profile signs in with its own
//! YouTube cookies, or uses the account the admin set for the whole server; with neither, YouTube
//! asks the profile to sign in (unless the admin allows watching without an account). Profiles
//! with a rating limit don't get YouTube unless the admin allows it: YouTube has no ratings.
//! Cookies are never sent back. What a profile plays is kept for Continue watching and resume.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;
use tachyon_youtube::{cookies, Entry, Feed, PlayOpts, YouTube, YtError};

use crate::admin::AdminAuthed;
use crate::{ApiError, ApiState, Authed};

/// mark_watched, checked_at, error, linked_at
type LinkRow = (bool, Option<DateTime<Utc>>, Option<String>, DateTime<Utc>);
/// checked_at, error, linked_at
type ServerRow = (Option<DateTime<Utc>>, Option<String>, DateTime<Utc>);

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/youtube/status", get(status))
        .route("/youtube/link", post(link).put(put_prefs).delete(unlink))
        .route("/youtube/home", get(home))
        .route("/youtube/feed/:feed", get(feed))
        .route("/youtube/search", get(search))
        .route("/youtube/channel/:id", get(channel))
        .route("/youtube/continue", get(continue_watching))
        .route("/youtube/progress/:id", delete(forget))
        .route("/youtube/not-interested", post(not_interested))
        .route("/youtube/videos/:id", get(video))
        .route("/youtube/videos/:id/play", post(play))
        .route("/youtube/videos/:id/progress", post(progress))
        .route("/youtube/sessions/:id/stop", post(stop))
        .route("/youtube/hls/:session/:file", get(hls_file))
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/youtube", get(admin_get).put(admin_put))
        .route("/youtube/account", post(admin_link).delete(admin_unlink))
        .route("/youtube/update", post(admin_update))
}

// ---- options and whose account ------------------------------------------------------------

#[derive(Debug, Clone, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Opts {
    enabled: bool,
    /// Profiles with a rating limit get YouTube too.
    allow_restricted: bool,
    /// Profiles without an account (and no server account) can still search and play.
    allow_without_account: bool,
    /// Tallest picture played (YouTube's H.264 goes up to 1080).
    max_height: i64,
    /// Add what's played with the server's account to that account's YouTube history.
    mark_watched_server: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_restricted: false,
            allow_without_account: false,
            max_height: 1080,
            mark_watched_server: false,
        }
    }
}

async fn opts(pool: &PgPool) -> Opts {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'youtube'")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Who {
    Profile,
    Server,
    Nobody,
}

impl Who {
    fn name(self) -> Option<&'static str> {
        match self {
            Who::Profile => Some("profile"),
            Who::Server => Some("server"),
            Who::Nobody => None,
        }
    }
}

struct Access {
    yt: Arc<YouTube>,
    cookies: Option<String>,
    who: Who,
    mark_watched: bool,
    opts: Opts,
    profile: i64,
}

fn yt(state: &ApiState) -> Result<Arc<YouTube>, ApiError> {
    state
        .youtube
        .clone()
        .ok_or_else(|| ApiError::not_found("YouTube isn't set up on this server"))
}

async fn restricted(pool: &PgPool, profile: i64) -> Result<bool, ApiError> {
    let r: Option<Option<String>> =
        sqlx::query_scalar("SELECT max_rating FROM profiles WHERE id = $1")
            .bind(profile)
            .fetch_optional(pool)
            .await?;
    Ok(r.flatten().is_some_and(|m| !m.trim().is_empty()))
}

/// The profile's own cookies, else the server's.
async fn account(
    pool: &PgPool,
    profile: i64,
    mark_server: bool,
) -> Result<(Option<String>, Who, bool), ApiError> {
    let own: Option<(String, bool)> =
        sqlx::query_as("SELECT cookies, mark_watched FROM youtube_links WHERE profile_id = $1")
            .bind(profile)
            .fetch_optional(pool)
            .await?;
    if let Some((c, mark)) = own {
        return Ok((Some(c), Who::Profile, mark));
    }
    let server: Option<String> = sqlx::query_scalar("SELECT cookies FROM youtube_server_account")
        .fetch_optional(pool)
        .await?;
    Ok(match server {
        Some(c) => (Some(c), Who::Server, mark_server),
        None => (None, Who::Nobody, false),
    })
}

fn sign_in_error(msg: &str, code: &'static str) -> ApiError {
    let mut e = ApiError::forbidden(msg);
    e.code = code;
    e
}

async fn access(state: &ApiState, a: &Authed) -> Result<Access, ApiError> {
    let yt = yt(state)?;
    let pool = state.catalog.pool();
    let opts = opts(pool).await;
    if !opts.enabled {
        return Err(ApiError::not_found("YouTube is turned off on this server"));
    }
    let profile = a.profile.0;
    if !opts.allow_restricted && restricted(pool, profile).await? {
        return Err(ApiError::forbidden(
            "YouTube isn't available on profiles with a rating limit",
        ));
    }
    let (cookies, who, mark_watched) = account(pool, profile, opts.mark_watched_server).await?;
    if cookies.is_none() && !opts.allow_without_account {
        return Err(sign_in_error(
            "Sign in to YouTube to watch it here: add your YouTube cookies in Settings › YouTube.",
            "youtube_sign_in",
        ));
    }
    Ok(Access {
        yt,
        cookies,
        who,
        mark_watched,
        opts,
        profile,
    })
}

/// Keeps cookies yt-dlp refreshed, and notes a sign-in that stopped working.
async fn after(pool: &PgPool, acc: &Access, new_cookies: Option<String>, err: Option<&YtError>) {
    let expired = matches!(err, Some(YtError::CookiesExpired));
    let r = match (acc.who, new_cookies, expired) {
        (Who::Profile, Some(c), _) => sqlx::query("UPDATE youtube_links SET cookies = $2, checked_at = now(), error = NULL WHERE profile_id = $1")
            .bind(acc.profile)
            .bind(c)
            .execute(pool)
            .await,
        (Who::Server, Some(c), _) => sqlx::query("UPDATE youtube_server_account SET cookies = $1, checked_at = now(), error = NULL")
            .bind(c)
            .execute(pool)
            .await,
        (Who::Profile, None, true) => sqlx::query("UPDATE youtube_links SET error = $2, checked_at = now() WHERE profile_id = $1")
            .bind(acc.profile)
            .bind(YtError::CookiesExpired.to_string())
            .execute(pool)
            .await,
        (Who::Server, None, true) => sqlx::query("UPDATE youtube_server_account SET error = $1, checked_at = now()")
            .bind(YtError::CookiesExpired.to_string())
            .execute(pool)
            .await,
        _ => return,
    };
    if let Err(e) = r {
        tracing::warn!(error = %e, "youtube: saving the sign-in failed");
    }
}

fn api_err(e: YtError) -> ApiError {
    let m = e.to_string();
    match e {
        YtError::NotReady(_) => ApiError::unavailable(&m),
        YtError::SignIn => sign_in_error(&m, "youtube_sign_in"),
        YtError::CookiesExpired => sign_in_error(&m, "youtube_signed_out"),
        YtError::Unavailable(_) => ApiError::not_found(&m),
        YtError::BadRequest(_) => ApiError::bad_request(&m),
        YtError::Busy => ApiError::busy(&m),
        YtError::Timeout => ApiError::timeout(&m),
        YtError::Failed(_) => ApiError::bad_gateway(&m),
    }
}

/// Runs a YouTube call with the access's cookies, saving refreshed ones.
async fn with<T>(
    pool: &PgPool,
    acc: &Access,
    r: Result<tachyon_youtube::Fetched<T>, YtError>,
) -> Result<T, ApiError> {
    match r {
        Ok(f) => {
            after(pool, acc, f.cookies, None).await;
            Ok(f.value)
        }
        Err(e) => {
            after(pool, acc, None, Some(&e)).await;
            Err(api_err(e))
        }
    }
}

// ---- progress -------------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct ProgressRow {
    video_id: String,
    title: String,
    channel: Option<String>,
    channel_id: Option<String>,
    thumbnail: Option<String>,
    duration_s: Option<f64>,
    position_s: f64,
    finished: bool,
    updated_at: DateTime<Utc>,
}

fn progress_json(r: &ProgressRow) -> Value {
    json!({
        "id": r.video_id,
        "title": r.title,
        "channel": r.channel,
        "channelId": r.channel_id,
        "thumbnail": r.thumbnail.clone().unwrap_or_else(|| format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", r.video_id)),
        "duration": r.duration_s,
        "positionS": r.position_s,
        "finished": r.finished,
        "updatedAt": r.updated_at,
        "live": false, "upcoming": false, "short": false, "viewCount": null, "timestamp": null,
    })
}

async fn progress_for(pool: &PgPool, profile: i64, ids: &[String]) -> HashMap<String, (f64, bool)> {
    if ids.is_empty() {
        return HashMap::new();
    }
    let rows: Vec<(String, f64, bool)> = sqlx::query_as(
        "SELECT video_id, position_s, finished FROM youtube_progress WHERE profile_id = $1 AND video_id = ANY($2)",
    )
    .bind(profile)
    .bind(ids)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    rows.into_iter().map(|(id, p, f)| (id, (p, f))).collect()
}

/// Entries with how far this profile got in each.
async fn items(pool: &PgPool, profile: i64, entries: &[Entry]) -> Vec<Value> {
    let ids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
    let prog = progress_for(pool, profile, &ids).await;
    entries
        .iter()
        .map(|e| {
            let mut v = serde_json::to_value(e).unwrap_or(Value::Null);
            if let (Some((pos, fin)), Some(o)) = (prog.get(&e.id), v.as_object_mut()) {
                o.insert("positionS".into(), json!(pos));
                o.insert("finished".into(), json!(fin));
            }
            v
        })
        .collect()
}

/// [`items`]' progress fields brought up to date on items read earlier.
async fn reprogress(pool: &PgPool, profile: i64, list: &mut [Value]) {
    let ids: Vec<String> = list
        .iter()
        .filter_map(|v| v.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let prog = progress_for(pool, profile, &ids).await;
    for v in list.iter_mut() {
        let Some(id) = v.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        if let Some(o) = v.as_object_mut() {
            match prog.get(&id) {
                Some((pos, fin)) => {
                    o.insert("positionS".into(), json!(pos));
                    o.insert("finished".into(), json!(fin));
                }
                None => {
                    o.remove("positionS");
                    o.remove("finished");
                }
            }
        }
    }
}

async fn recent(pool: &PgPool, profile: i64, limit: i64) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<ProgressRow> = sqlx::query_as(
        "SELECT video_id, title, channel, channel_id, thumbnail, duration_s, position_s, finished, updated_at
           FROM youtube_progress WHERE profile_id = $1 AND NOT finished AND position_s >= 10
          ORDER BY updated_at DESC LIMIT $2",
    )
    .bind(profile)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(progress_json).collect())
}

/// Finished: within the last 30 seconds, or 95% in.
fn finished(pos: f64, dur: Option<f64>) -> bool {
    dur.is_some_and(|d| d > 0.0 && (pos >= d - 30.0 || pos >= d * 0.95))
}

// ---- handlers -------------------------------------------------------------------------------

async fn status_json(state: &ApiState, a: &Authed) -> Result<Value, ApiError> {
    let Some(yt) = state.youtube.clone() else {
        return Ok(json!({"enabled": false, "available": false}));
    };
    let pool = state.catalog.pool();
    let o = opts(pool).await;
    let restricted = !o.allow_restricted && restricted(pool, a.profile.0).await?;
    let own: Option<LinkRow> = sqlx::query_as(
        "SELECT mark_watched, checked_at, error, linked_at FROM youtube_links WHERE profile_id = $1",
    )
    .bind(a.profile.0)
    .fetch_optional(pool)
    .await?;
    let server: Option<Option<String>> =
        sqlx::query_scalar("SELECT error FROM youtube_server_account")
            .fetch_optional(pool)
            .await?;
    let who = if own.is_some() {
        Who::Profile
    } else if server.is_some() {
        Who::Server
    } else {
        Who::Nobody
    };
    let tools = yt.status().await;
    let available = o.enabled && !restricted && (who != Who::Nobody || o.allow_without_account);
    Ok(json!({
        "enabled": o.enabled,
        "available": available,
        "restricted": restricted,
        "signedIn": own.is_some(),
        "account": who.name(),
        "serverAccount": server.is_some(),
        "needsSignIn": who == Who::Nobody && !o.allow_without_account,
        // whether what's played here goes into the YouTube history of the account in use
        "markWatched": match who {
            Who::Profile => own.as_ref().map(|o| o.0).unwrap_or(false),
            Who::Server => o.mark_watched_server,
            Who::Nobody => false,
        },
        "linkedAt": own.as_ref().map(|o| o.3),
        "checkedAt": own.as_ref().and_then(|o| o.1),
        "error": match who {
            Who::Profile => own.as_ref().and_then(|o| o.2.clone()),
            Who::Server => server.flatten(),
            Who::Nobody => None,
        },
        "ytdlp": tools,
    }))
}

async fn status(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    Ok(Json(status_json(&state, &a).await?))
}

#[derive(Deserialize)]
struct LinkBody {
    cookies: String,
}

/// Cookies checked against YouTube: the ones to keep (refreshed if yt-dlp got new ones).
async fn checked(yt: &YouTube, raw: &str) -> Result<String, ApiError> {
    if raw.len() > 200_000 {
        return Err(ApiError::bad_request(
            "That's too big to be a cookies file.",
        ));
    }
    let c = cookies::normalise(raw).map_err(|m| ApiError::bad_request(&m))?;
    match yt.check_account(&c).await {
        Ok(new) => Ok(new.unwrap_or(c)),
        Err(YtError::SignIn | YtError::CookiesExpired) => Err(ApiError::bad_request(
            "YouTube didn't accept those cookies: they're signed out or expired. Export them again from a browser that's signed in to YouTube.",
        )),
        Err(e) => Err(api_err(e)),
    }
}

async fn link(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<LinkBody>,
) -> Result<Json<Value>, ApiError> {
    forget_feeds(a.profile.0);
    let yt = yt(&state)?;
    let c = checked(&yt, &b.cookies).await?;
    sqlx::query(
        "INSERT INTO youtube_links (profile_id, cookies, checked_at) VALUES ($1, $2, now())
         ON CONFLICT (profile_id) DO UPDATE SET cookies = $2, checked_at = now(), error = NULL, linked_at = now()",
    )
    .bind(a.profile.0)
    .bind(c)
    .execute(state.catalog.pool())
    .await?;
    Ok(Json(status_json(&state, &a).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrefsBody {
    mark_watched: Option<bool>,
}

async fn put_prefs(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<PrefsBody>,
) -> Result<Json<Value>, ApiError> {
    forget_feeds(a.profile.0);
    if let Some(m) = b.mark_watched {
        sqlx::query("UPDATE youtube_links SET mark_watched = $2 WHERE profile_id = $1")
            .bind(a.profile.0)
            .bind(m)
            .execute(state.catalog.pool())
            .await?;
    }
    Ok(Json(status_json(&state, &a).await?))
}

async fn unlink(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    forget_feeds(a.profile.0);
    sqlx::query("DELETE FROM youtube_links WHERE profile_id = $1")
        .bind(a.profile.0)
        .execute(state.catalog.pool())
        .await?;
    Ok(Json(status_json(&state, &a).await?))
}

#[derive(Deserialize)]
struct LimitQ {
    limit: Option<usize>,
}

fn section(r: Result<Vec<Value>, ApiError>) -> Value {
    match r {
        Ok(items) => json!({"items": items}),
        Err(e) => json!({"items": [], "error": e.message, "code": e.code}),
    }
}

/// Continue watching, Subscriptions and Recommended in one go.
/// YouTube's feeds for one profile: the subscriptions section, recommended items and who picked
/// them. Reading them runs yt-dlp (seconds), so home keeps them for a while per profile.
type Feeds = (Value, Vec<Value>, &'static str);

/// Shown as they are for this long; after that shown once more while they're read again.
const FEEDS_FRESH: std::time::Duration = std::time::Duration::from_secs(10 * 60);
const FEEDS_KEEP: std::time::Duration = std::time::Duration::from_secs(12 * 3600);

/// Whose feeds: the profile and which account reads them (its own, the server's, none), so
/// linking or unlinking an account starts afresh.
fn feeds_key(acc: &Access) -> String {
    format!("{}|{}", acc.profile, acc.who.name().unwrap_or("none"))
}

/// Forget a profile's kept feeds (after "not interested", or an account change).
fn forget_feeds(profile: i64) {
    let prefix = format!("{profile}|");
    feeds_cache()
        .lock()
        .unwrap()
        .retain(|k, _| !k.starts_with(&prefix));
}

fn feeds_cache() -> &'static std::sync::Mutex<HashMap<String, (std::time::Instant, Feeds)>> {
    static C: std::sync::OnceLock<std::sync::Mutex<HashMap<String, (std::time::Instant, Feeds)>>> =
        std::sync::OnceLock::new();
    C.get_or_init(Default::default)
}

async fn read_feeds(state: &ApiState, acc: &Access) -> Feeds {
    let pool = state.catalog.pool();
    let c = acc.cookies.as_deref();
    let subs = async {
        if c.is_none() {
            return Ok(vec![]);
        }
        let l = with(pool, acc, acc.yt.feed(Feed::Subscriptions, c, 40).await).await?;
        Ok(items(pool, acc.profile, &l.entries).await)
    };
    // YouTube's own picks when it has any (a signed-in account with history); Tachyon's otherwise
    let rec = async {
        if c.is_some() {
            if let Ok(f) = acc.yt.feed(Feed::Recommended, c, 40).await {
                after(pool, acc, f.cookies, None).await;
                if !f.value.entries.is_empty() {
                    return (items(pool, acc.profile, &f.value.entries).await, "youtube");
                }
            }
        }
        let picks =
            crate::youtube_reco::recommended(pool, &acc.yt, state.ai.as_deref(), acc.profile, c)
                .await;
        (items(pool, acc.profile, &picks).await, "tachyon")
    };
    let (subs, (rec, by)) = tokio::join!(subs, rec);
    let feeds = (section(subs), rec, by);
    // a failed subscriptions read isn't kept: the next visit tries again
    if feeds.0.get("error").is_none() {
        feeds_cache()
            .lock()
            .unwrap()
            .insert(feeds_key(acc), (std::time::Instant::now(), feeds.clone()));
    }
    feeds
}

async fn home(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let acc = access(&state, &a).await?;
    let pool = state.catalog.pool();
    let cached = feeds_cache()
        .lock()
        .unwrap()
        .get(&feeds_key(&acc))
        .filter(|(at, _)| at.elapsed() < FEEDS_KEEP)
        .cloned();
    let feeds = match cached {
        Some((at, feeds)) => {
            if at.elapsed() > FEEDS_FRESH {
                // show these now, and read new ones for next time
                let (st, a2) = (state.clone(), a.clone());
                tokio::spawn(async move {
                    if let Ok(acc) = access(&st, &a2).await {
                        read_feeds(&st, &acc).await;
                    }
                });
            }
            feeds
        }
        None => read_feeds(&state, &acc).await,
    };
    let cont = recent(pool, acc.profile, 20).await?;
    let (mut subs, mut rec, by) = feeds;
    // kept feeds still show how far this profile got in each video as of now
    if let Some(list) = subs.get_mut("items").and_then(Value::as_array_mut) {
        reprogress(pool, acc.profile, list).await;
    }
    reprogress(pool, acc.profile, &mut rec).await;
    Ok(Json(json!({
        "continue": cont,
        "subscriptions": subs,
        "recommended": {"items": rec},
        "recommendedBy": by,
        "account": acc.who.name(),
    })))
}

async fn feed(
    State(state): State<ApiState>,
    a: Authed,
    Path(name): Path<String>,
    Query(q): Query<LimitQ>,
) -> Result<Json<Value>, ApiError> {
    let f = Feed::parse(&name).ok_or_else(|| ApiError::not_found("no such YouTube feed"))?;
    let acc = access(&state, &a).await?;
    let pool = state.catalog.pool();
    let l = with(
        pool,
        &acc,
        acc.yt
            .feed(f, acc.cookies.as_deref(), q.limit.unwrap_or(60).min(200))
            .await,
    )
    .await?;
    Ok(Json(
        json!({"items": items(pool, acc.profile, &l.entries).await}),
    ))
}

#[derive(Deserialize)]
struct SearchQ {
    q: String,
    limit: Option<usize>,
}

async fn search(
    State(state): State<ApiState>,
    a: Authed,
    Query(q): Query<SearchQ>,
) -> Result<Json<Value>, ApiError> {
    let acc = access(&state, &a).await?;
    let pool = state.catalog.pool();
    let l = with(
        pool,
        &acc,
        acc.yt
            .search(&q.q, acc.cookies.as_deref(), q.limit.unwrap_or(30))
            .await,
    )
    .await?;
    Ok(Json(
        json!({"items": items(pool, acc.profile, &l.entries).await}),
    ))
}

async fn channel(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Query(q): Query<LimitQ>,
) -> Result<Json<Value>, ApiError> {
    let acc = access(&state, &a).await?;
    let pool = state.catalog.pool();
    let l = with(
        pool,
        &acc,
        acc.yt
            .channel(&id, acc.cookies.as_deref(), q.limit.unwrap_or(60).min(200))
            .await,
    )
    .await?;
    Ok(Json(json!({
        "channel": l.channel,
        "title": l.title,
        "items": items(pool, acc.profile, &l.entries).await,
    })))
}

async fn continue_watching(
    State(state): State<ApiState>,
    a: Authed,
) -> Result<Json<Value>, ApiError> {
    let _ = access(&state, &a).await?;
    Ok(Json(
        json!({"items": recent(state.catalog.pool(), a.profile.0, 60).await?}),
    ))
}

async fn forget(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    sqlx::query("DELETE FROM youtube_progress WHERE profile_id = $1 AND video_id = $2")
        .bind(a.profile.0)
        .bind(id)
        .execute(state.catalog.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotInterested {
    video_id: Option<String>,
    channel_id: Option<String>,
}

/// "Not interested" in a video, or "Don't recommend channel": Tachyon's Recommended leaves them out.
async fn not_interested(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<NotInterested>,
) -> Result<StatusCode, ApiError> {
    let (kind, target) = match (b.video_id, b.channel_id) {
        (Some(v), _) if tachyon_youtube::model::valid_video_id(&v) => ("video", v),
        (_, Some(c)) if tachyon_youtube::model::valid_channel(&c) => ("channel", c),
        _ => return Err(ApiError::bad_request("give a videoId or a channelId")),
    };
    sqlx::query("INSERT INTO youtube_feedback (profile_id, kind, target) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
        .bind(a.profile.0)
        .bind(kind)
        .bind(target)
        .execute(state.catalog.pool())
        .await?;
    crate::youtube_reco::forget(a.profile.0);
    forget_feeds(a.profile.0);
    Ok(StatusCode::NO_CONTENT)
}

async fn saved_progress(pool: &PgPool, profile: i64, id: &str) -> Option<(f64, bool)> {
    sqlx::query_as(
        "SELECT position_s, finished FROM youtube_progress WHERE profile_id = $1 AND video_id = $2",
    )
    .bind(profile)
    .bind(id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
}

async fn video(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let acc = access(&state, &a).await?;
    let pool = state.catalog.pool();
    let v = with(
        pool,
        &acc,
        acc.yt
            .video(&id, acc.cookies.as_deref(), acc.opts.max_height)
            .await,
    )
    .await?;
    let p = saved_progress(pool, acc.profile, &id).await;
    Ok(Json(json!({
        "video": *v,
        "positionS": p.map(|p| p.0),
        "finished": p.map(|p| p.1),
    })))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct PlayBody {
    max_height: Option<i64>,
    start_s: Option<f64>,
    /// From the beginning, ignoring where it was left.
    restart: bool,
}

async fn play(
    State(state): State<ApiState>,
    a: Authed,
    ci: crate::admin::ClientInfo,
    Path(id): Path<String>,
    body: bytes::Bytes,
) -> Result<Json<Value>, ApiError> {
    let b: PlayBody = if body.iter().all(u8::is_ascii_whitespace) {
        PlayBody::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| ApiError::bad_request(&format!("bad play request: {e}")))?
    };
    let acc = access(&state, &a).await?;
    let pool = state.catalog.pool();
    let start = match (b.start_s, b.restart) {
        (Some(s), _) => s.max(0.0),
        (None, true) => 0.0,
        (None, false) => match saved_progress(pool, acc.profile, &id).await {
            Some((pos, false)) if pos >= 10.0 => (pos - 3.0).max(0.0),
            _ => 0.0,
        },
    };
    let max_height = b
        .max_height
        .unwrap_or(acc.opts.max_height)
        .min(acc.opts.max_height);
    let r = acc
        .yt
        .play(
            &id,
            acc.cookies.as_deref(),
            PlayOpts {
                max_height,
                start_s: start,
                mark_watched: acc.mark_watched,
                profile: acc.profile,
            },
        )
        .await;
    let played = match r {
        Ok(p) => {
            after(pool, &acc, p.cookies.clone(), None).await;
            p
        }
        Err(e) => {
            after(pool, &acc, None, Some(&e)).await;
            return Err(api_err(e));
        }
    };
    let v = &played.video;
    // starting it again is a new stream, not the one an admin stopped
    state.stops.clear_video(acc.profile, &id);
    let (user_name, profile_name) = crate::stopstream::names_of(pool, acc.profile).await;
    state.register_other(
        &played.session,
        crate::stopstream::Other {
            user: a.user,
            profile: acc.profile,
            user_name,
            profile_name,
            title: v.title.clone(),
            video: Some(id.clone()),
            client: ci.client.clone(),
            ip: ci.ip.clone(),
            started_at: chrono::Utc::now(),
        },
    );
    if !v.live {
        sqlx::query(
            "INSERT INTO youtube_progress (profile_id, video_id, title, channel, channel_id, thumbnail, duration_s, position_s)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (profile_id, video_id) DO UPDATE SET title = $3, channel = $4, channel_id = $5, thumbnail = $6,
               duration_s = $7, finished = false, updated_at = now()",
        )
        .bind(acc.profile)
        .bind(&v.id)
        .bind(&v.title)
        .bind(&v.channel)
        .bind(&v.channel_id)
        .bind(&v.thumbnail)
        .bind(v.duration)
        .bind(played.start_s)
        .execute(pool)
        .await?;
    }
    crate::youtube_reco::forget(acc.profile);
    let url = format!("/api/v1/youtube/hls/{}/index.m3u8", played.session);
    Ok(Json(json!({
        "id": played.session,
        "url": url,
        "hlsUrl": url,
        "mime": "application/vnd.apple.mpegurl",
        "live": v.live,
        "startMs": (played.start_s * 1000.0) as i64,
        "durationMs": v.duration.map(|d| (d * 1000.0) as i64),
        "video": **v,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProgressBody {
    position_s: f64,
    duration_s: Option<f64>,
}

async fn progress(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<ProgressBody>,
) -> Result<StatusCode, ApiError> {
    if !tachyon_youtube::model::valid_video_id(&id)
        || !b.position_s.is_finite()
        || b.position_s < 0.0
    {
        return Err(ApiError::bad_request("bad progress"));
    }
    // an admin ended this stream: say so instead of quietly saving a position
    if let Some(m) = state.stops.stopped_video(a.profile.0, &id) {
        return Err(ApiError::stream_stopped(&m));
    }
    let pool = state.catalog.pool();
    let dur: Option<f64> = match b.duration_s.filter(|d| d.is_finite() && *d > 0.0) {
        Some(d) => Some(d),
        None => sqlx::query_scalar(
            "SELECT duration_s FROM youtube_progress WHERE profile_id = $1 AND video_id = $2",
        )
        .bind(a.profile.0)
        .bind(&id)
        .fetch_optional(pool)
        .await?
        .flatten(),
    };
    sqlx::query(
        "UPDATE youtube_progress SET position_s = $3, duration_s = COALESCE($4, duration_s), finished = $5, updated_at = now()
          WHERE profile_id = $1 AND video_id = $2",
    )
    .bind(a.profile.0)
    .bind(&id)
    .bind(b.position_s)
    .bind(dur)
    .bind(finished(b.position_s, dur))
    .execute(pool)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn stop(
    State(state): State<ApiState>,
    _a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    yt(&state)?.stop(&id).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Playlist, init segment and segments. The session id (96 random bits) is the credential, as
/// for `/hls/{session}/...`.
async fn hls_file(
    State(state): State<ApiState>,
    Path((session, file)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    match yt(&state)?.file(&session, &file).await {
        Ok((bytes, ct)) => {
            let cache = if file.ends_with(".m3u8") {
                "no-store"
            } else {
                "private, max-age=3600"
            };
            Ok((
                [(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, cache)],
                bytes,
            )
                .into_response())
        }
        Err(tachyon_youtube::FileError::NotFound) => {
            Err(ApiError::not_found("no such session or file"))
        }
        Err(tachyon_youtube::FileError::Failed(m)) => Err(ApiError::internal(&m)),
    }
}

// ---- admin ----------------------------------------------------------------------------------

async fn admin_json(state: &ApiState) -> Result<Value, ApiError> {
    let yt = yt(state)?;
    let pool = state.catalog.pool();
    let server: Option<ServerRow> =
        sqlx::query_as("SELECT checked_at, error, linked_at FROM youtube_server_account")
            .fetch_optional(pool)
            .await?;
    let linked: i64 = sqlx::query_scalar("SELECT count(*) FROM youtube_links")
        .fetch_one(pool)
        .await?;
    Ok(json!({
        "options": opts(pool).await,
        "serverAccount": server.map(|(checked, error, linked)| json!({"checkedAt": checked, "error": error, "linkedAt": linked})),
        "profilesSignedIn": linked,
        "ytdlp": yt.status().await,
        "sessions": yt.sessions(),
    }))
}

async fn admin_get(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(admin_json(&state).await?))
}

async fn admin_put(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    // the server's settings change who reads which feeds: start every profile afresh
    feeds_cache().lock().unwrap().clear();
    let pool = state.catalog.pool();
    let mut cur = serde_json::to_value(opts(pool).await).unwrap_or_default();
    if let (Some(o), Some(n)) = (cur.as_object_mut(), b.as_object()) {
        for (k, v) in n {
            if o.contains_key(k) {
                o.insert(k.clone(), v.clone());
            }
        }
    }
    let mut o: Opts = serde_json::from_value(cur)
        .map_err(|e| ApiError::bad_request(&format!("bad YouTube options: {e}")))?;
    o.max_height = o.max_height.clamp(144, 2160);
    sqlx::query("INSERT INTO settings (key, value, updated_at) VALUES ('youtube', $1, now()) ON CONFLICT (key) DO UPDATE SET value = $1, updated_at = now()")
        .bind(serde_json::to_value(&o).unwrap_or_default())
        .execute(pool)
        .await?;
    Ok(Json(admin_json(&state).await?))
}

async fn admin_link(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<LinkBody>,
) -> Result<Json<Value>, ApiError> {
    let yt = yt(&state)?;
    let c = checked(&yt, &b.cookies).await?;
    sqlx::query(
        "INSERT INTO youtube_server_account (id, cookies, checked_at) VALUES (true, $1, now())
         ON CONFLICT (id) DO UPDATE SET cookies = $1, checked_at = now(), error = NULL, linked_at = now()",
    )
    .bind(c)
    .execute(state.catalog.pool())
    .await?;
    Ok(Json(admin_json(&state).await?))
}

async fn admin_unlink(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    sqlx::query("DELETE FROM youtube_server_account")
        .execute(state.catalog.pool())
        .await?;
    Ok(Json(admin_json(&state).await?))
}

async fn admin_update(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    yt(&state)?.update_tools().await;
    Ok(Json(admin_json(&state).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finishing() {
        assert!(finished(590.0, Some(600.0)));
        assert!(finished(3500.0, Some(3600.0)));
        assert!(!finished(300.0, Some(600.0)));
        assert!(!finished(300.0, None));
    }

    #[test]
    fn options_default_to_signed_in_only() {
        let o: Opts = serde_json::from_value(json!({"enabled": false})).unwrap();
        assert!(!o.enabled && !o.allow_without_account && o.max_height == 1080);
    }
}
