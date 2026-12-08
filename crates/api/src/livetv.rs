//! Live TV and DVR routes: `/api/v1/livetv/*` and, for admins, `/api/v1/admin/livetv/*`.
//! See "Live TV" in `docs/api.md`.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use tachyon_livetv::{LiveTv, LiveTvError, RuleRequest, ScheduleRequest, TunerConfig, TunerPatch};
use tachyon_playback::PlayRequest;

use crate::admin::AdminAuthed;
use crate::{ApiError, ApiState, Authed};

impl From<LiveTvError> for ApiError {
    fn from(e: LiveTvError) -> Self {
        match e {
            LiveTvError::NotFound(what) => ApiError::not_found(&format!("no such {what}")),
            LiveTvError::Invalid(m) => ApiError::bad_request(&m),
            LiveTvError::Conflict(m) => ApiError::conflict(&m),
            LiveTvError::Unavailable(m) => ApiError::unavailable(&m),
            LiveTvError::Busy(m) => ApiError::busy(&m),
            LiveTvError::Failed(m) => ApiError::bad_gateway(&m),
            LiveTvError::Db(e) => ApiError::from(e),
        }
    }
}

fn tv(state: &ApiState) -> Result<Arc<LiveTv>, ApiError> {
    state.livetv.clone().ok_or_else(|| ApiError::not_found("live TV is not set up on this server"))
}

fn id(s: &str, what: &'static str) -> Result<i64, ApiError> {
    Ok(tachyon_livetv::parse_id(s, what)?)
}

pub fn router() -> Router<ApiState> {
    Router::new()
        .route("/status", get(status))
        .route("/channels", get(channels))
        .route("/channels/:id", get(channel))
        .route("/channels/:id/logo", get(channel_logo))
        .route("/channels/:id/favourite", axum::routing::put(favourite_on).delete(favourite_off))
        .route("/channels/:id/play", post(play))
        .route("/sessions/:id/stop", post(stop_session))
        .route("/hls/:session/:file", get(hls_file))
        .route("/guide", get(guide))
        .route("/now", get(now_next))
        .route("/programmes/:id", get(programme))
        .route("/recordings", get(recordings).post(schedule))
        .route("/recordings/:id", get(recording).delete(delete_recording))
        .route("/rules", get(rules).post(create_rule))
        .route("/rules/:id", axum::routing::patch(update_rule).delete(delete_rule))
}

pub fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/livetv/tuners", get(admin_tuners).post(admin_create_tuner))
        .route("/livetv/tuners/:id", axum::routing::patch(admin_update_tuner).delete(admin_delete_tuner))
        .route("/livetv/tuners/:id/refresh", post(admin_refresh_one))
        .route("/livetv/refresh", post(admin_refresh_all))
        .route("/livetv/channels", get(admin_channels))
        .route("/livetv/channels/:id", axum::routing::patch(admin_update_channel))
        .route("/livetv/sessions", get(admin_live_runs))
}

// ---- status and channels ----------------------------------------------------------------

async fn status(State(state): State<ApiState>, _a: Authed) -> Result<Json<Value>, ApiError> {
    let Some(tv) = state.livetv.clone() else {
        return Ok(Json(json!({ "enabled": false, "canPlay": false, "canRecord": false, "tuners": [] })));
    };
    let tuners = tv.tuner_status().await?;
    let list: Vec<Value> = tuners
        .iter()
        .map(|t| json!({ "id": t.tuner.id.to_string(), "name": t.tuner.name, "tunerCount": t.tuner.tuner_count, "inUse": t.in_use, "recordings": t.recordings, "enabled": t.tuner.enabled, "channels": t.tuner.channel_count }))
        .collect();
    Ok(Json(json!({ "enabled": !tuners.is_empty(), "canPlay": tv.can_play(), "canRecord": tv.recordings_enabled(), "tuners": list })))
}

#[derive(Deserialize)]
struct ChannelsQuery {
    #[serde(rename = "nowNext")]
    now_next: Option<bool>,
    favourites: Option<bool>,
}

async fn channels(State(state): State<ApiState>, a: Authed, Query(q): Query<ChannelsQuery>) -> Result<Json<Value>, ApiError> {
    let tv = tv(&state)?;
    let mut chans = tv.channels(a.profile.0, false).await?;
    if q.favourites == Some(true) {
        chans.retain(|c| c.favourite);
    }
    let mut items: Vec<Value> = chans.iter().map(|c| serde_json::to_value(c).unwrap_or(Value::Null)).collect();
    if q.now_next == Some(true) {
        let nn: std::collections::HashMap<i64, _> = tv.now_next(&[]).await?.into_iter().map(|n| (n.channel_id, n)).collect();
        for (item, c) in items.iter_mut().zip(&chans) {
            let n = nn.get(&c.id);
            item["now"] = serde_json::to_value(n.and_then(|n| n.now.as_ref())).unwrap_or(Value::Null);
            item["next"] = serde_json::to_value(n.and_then(|n| n.next.as_ref())).unwrap_or(Value::Null);
        }
    }
    Ok(Json(json!({ "items": items })))
}

async fn channel(State(state): State<ApiState>, a: Authed, Path(cid): Path<String>) -> Result<Json<Value>, ApiError> {
    let tv = tv(&state)?;
    let cid = id(&cid, "channel")?;
    let c = tv.channel(a.profile.0, cid).await?;
    let nn = tv.now_next(&[cid]).await?.into_iter().next();
    let mut v = serde_json::to_value(&c).unwrap_or(Value::Null);
    v["now"] = serde_json::to_value(nn.as_ref().and_then(|n| n.now.as_ref())).unwrap_or(Value::Null);
    v["next"] = serde_json::to_value(nn.as_ref().and_then(|n| n.next.as_ref())).unwrap_or(Value::Null);
    Ok(Json(v))
}

/// Channel logos, fetched by the server and kept for a day (a failure for ten minutes), so clients
/// outside the house, or on a page served over HTTPS, never load a tuner's LAN address directly.
async fn channel_logo(State(state): State<ApiState>, a: Authed, Path(cid): Path<String>) -> Result<Response, ApiError> {
    use std::sync::OnceLock;
    type Entry = (std::time::Instant, Option<(String, bytes::Bytes)>);
    static CACHE: OnceLock<tokio::sync::Mutex<std::collections::HashMap<String, Entry>>> = OnceLock::new();
    let tv = tv(&state)?;
    let c = tv.channel(a.profile.0, id(&cid, "channel")?).await?;
    let url = c.logo.filter(|u| u.starts_with("http://") || u.starts_with("https://")).ok_or_else(|| ApiError::not_found("this channel has no logo"))?;
    let cache = CACHE.get_or_init(Default::default);
    let hit = cache.lock().await.get(&url).cloned();
    let entry = match hit {
        Some((at, v)) if at.elapsed() < std::time::Duration::from_secs(if v.is_some() { 86_400 } else { 600 }) => v,
        _ => {
            let got = async {
                let res = reqwest::Client::builder().timeout(std::time::Duration::from_secs(6)).build().ok()?.get(&url).send().await.ok()?;
                let ct = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
                if !res.status().is_success() || !ct.starts_with("image/") {
                    return None;
                }
                let b = res.bytes().await.ok()?;
                (b.len() <= 2 * 1024 * 1024).then_some((ct, b))
            }
            .await;
            let mut m = cache.lock().await;
            if m.len() > 2000 {
                m.clear();
            }
            m.insert(url, (std::time::Instant::now(), got.clone()));
            got
        }
    };
    let (ct, b) = entry.ok_or_else(|| ApiError::not_found("the tuner didn't answer for this logo"))?;
    Ok(([(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, "private, max-age=86400".to_owned())], b).into_response())
}

async fn favourite_on(State(state): State<ApiState>, a: Authed, Path(cid): Path<String>) -> Result<Json<tachyon_livetv::Channel>, ApiError> {
    Ok(Json(tv(&state)?.set_favourite(a.profile.0, id(&cid, "channel")?, true).await?))
}

async fn favourite_off(State(state): State<ApiState>, a: Authed, Path(cid): Path<String>) -> Result<Json<tachyon_livetv::Channel>, ApiError> {
    Ok(Json(tv(&state)?.set_favourite(a.profile.0, id(&cid, "channel")?, false).await?))
}

// ---- playing ----------------------------------------------------------------------------

/// Starts (or joins) the live stream of a channel. The body is an optional `PlayRequest`; only
/// its `profile` matters.
async fn play(State(state): State<ApiState>, a: Authed, Path(cid): Path<String>, body: bytes::Bytes) -> Result<Json<Value>, ApiError> {
    let tv = tv(&state)?;
    let req: Option<PlayRequest> = if body.iter().all(u8::is_ascii_whitespace) {
        None
    } else {
        Some(serde_json::from_slice(&body).map_err(|e| ApiError::bad_request(&format!("bad play request: {e}")))?)
    };
    let p = tv.play(a.profile.0, id(&cid, "channel")?, req.as_ref().and_then(|r| r.profile.as_ref())).await?;
    let url = format!("/api/v1/livetv/hls/{}/index.m3u8", p.session.id);
    Ok(Json(json!({
        "id": p.session.id,
        "live": true,
        "channel": p.channel,
        "now": p.now,
        "next": p.next,
        "url": url,
        "hlsUrl": url,
        "mime": "application/vnd.apple.mpegurl",
        "method": p.session.method,
        "reasons": p.session.reasons,
        "startMs": 0,
        "durationMs": null,
    })))
}

async fn stop_session(State(state): State<ApiState>, _a: Authed, Path(session): Path<String>) -> Result<StatusCode, ApiError> {
    tv(&state)?.stop_session(&session).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Playlist, init segment and segments of a live session. The session id (96 random bits) is the
/// credential, as for `/hls/{session}/...`.
async fn hls_file(State(state): State<ApiState>, Path((session, file)): Path<(String, String)>) -> Result<Response, ApiError> {
    let tv = tv(&state)?;
    match tv.hls_file(&session, &file).await {
        Ok((bytes, ct)) => {
            let cache = if file.ends_with(".m3u8") { "no-store" } else { "private, max-age=60" };
            Ok(([(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, cache)], bytes).into_response())
        }
        Err(tachyon_playback::FetchError::NotFound) => Err(ApiError::not_found("no such session or file")),
        Err(e) => Err(ApiError::bad_gateway(&e.to_string())),
    }
}

// ---- guide ------------------------------------------------------------------------------

#[derive(Deserialize)]
struct GuideQuery {
    start: Option<DateTime<Utc>>,
    end: Option<DateTime<Utc>>,
    #[serde(rename = "channelIds")]
    channel_ids: Option<String>,
}

async fn guide(State(state): State<ApiState>, _a: Authed, Query(q): Query<GuideQuery>) -> Result<Json<tachyon_livetv::Guide>, ApiError> {
    let tv = tv(&state)?;
    let start = q.start.unwrap_or_else(|| Utc::now() - Duration::hours(1));
    let end = q.end.unwrap_or(start + Duration::hours(6));
    let ids: Vec<i64> = match q.channel_ids.as_deref() {
        None | Some("") => vec![],
        Some(s) => s.split(',').map(|p| id(p, "channel")).collect::<Result<_, _>>()?,
    };
    Ok(Json(tv.guide(start, end, &ids).await?))
}

#[derive(Deserialize)]
struct NowQuery {
    #[serde(rename = "channelIds")]
    channel_ids: Option<String>,
}

async fn now_next(State(state): State<ApiState>, _a: Authed, Query(q): Query<NowQuery>) -> Result<Json<Value>, ApiError> {
    let ids: Vec<i64> = match q.channel_ids.as_deref() {
        None | Some("") => vec![],
        Some(s) => s.split(',').map(|p| id(p, "channel")).collect::<Result<_, _>>()?,
    };
    Ok(Json(json!({ "items": tv(&state)?.now_next(&ids).await? })))
}

async fn programme(State(state): State<ApiState>, _a: Authed, Path(pid): Path<String>) -> Result<Json<tachyon_livetv::Programme>, ApiError> {
    Ok(Json(tv(&state)?.programme(id(&pid, "programme")?).await?))
}

// ---- recordings and rules ---------------------------------------------------------------

#[derive(Deserialize)]
struct RecordingsQuery {
    state: Option<String>,
}

async fn recordings(State(state): State<ApiState>, _a: Authed, Query(q): Query<RecordingsQuery>) -> Result<Json<Value>, ApiError> {
    let states: Vec<String> = q.state.as_deref().unwrap_or("").split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
    Ok(Json(json!({ "items": tv(&state)?.recordings(&states).await? })))
}

async fn recording(State(state): State<ApiState>, _a: Authed, Path(rid): Path<String>) -> Result<Json<tachyon_livetv::Recording>, ApiError> {
    Ok(Json(tv(&state)?.recording(id(&rid, "recording")?).await?))
}

/// Schedules a recording from a programme (`{programmeId}`) or by hand (`{channelId, start, stop, title}`).
/// A recording that cannot get a tuner is stored with `state: "conflict"` and a `detail` saying why.
async fn schedule(State(state): State<ApiState>, _a: Authed, Json(r): Json<ScheduleRequest>) -> Result<(StatusCode, Json<tachyon_livetv::Recording>), ApiError> {
    Ok((StatusCode::CREATED, Json(tv(&state)?.schedule(r).await?)))
}

async fn delete_recording(State(state): State<ApiState>, _a: Authed, Path(rid): Path<String>) -> Result<StatusCode, ApiError> {
    tv(&state)?.delete_recording(id(&rid, "recording")?).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rules(State(state): State<ApiState>, _a: Authed) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({ "items": tv(&state)?.rules().await? })))
}

async fn create_rule(State(state): State<ApiState>, _a: Authed, Json(r): Json<RuleRequest>) -> Result<(StatusCode, Json<tachyon_livetv::Rule>), ApiError> {
    Ok((StatusCode::CREATED, Json(tv(&state)?.create_rule(r).await?)))
}

async fn update_rule(State(state): State<ApiState>, _a: Authed, Path(rid): Path<String>, Json(r): Json<RuleRequest>) -> Result<Json<tachyon_livetv::Rule>, ApiError> {
    Ok(Json(tv(&state)?.update_rule(id(&rid, "rule")?, r).await?))
}

async fn delete_rule(State(state): State<ApiState>, _a: Authed, Path(rid): Path<String>) -> Result<StatusCode, ApiError> {
    tv(&state)?.delete_rule(id(&rid, "rule")?).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- admin ------------------------------------------------------------------------------

async fn admin_tuners(State(state): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let tv = tv(&state)?;
    Ok(Json(json!({ "items": tv.tuner_status().await?, "recordingsDir": tv.recordings_enabled() })))
}

#[derive(Deserialize)]
struct NewTuner {
    name: String,
    kind: tachyon_livetv::TunerKind,
    url: String,
    #[serde(default, rename = "xmltvUrl")]
    xmltv_url: Option<String>,
    #[serde(default, rename = "tunerCount")]
    tuner_count: Option<i32>,
}

async fn admin_create_tuner(State(state): State<ApiState>, _a: AdminAuthed, Json(t): Json<NewTuner>) -> Result<(StatusCode, Json<tachyon_livetv::Tuner>), ApiError> {
    let cfg = TunerConfig { name: t.name.trim().to_string(), kind: t.kind, url: t.url.trim().to_string(), xmltv_url: t.xmltv_url.filter(|u| !u.trim().is_empty()), tuner_count: t.tuner_count };
    Ok((StatusCode::CREATED, Json(tv(&state)?.create_tuner(cfg).await?)))
}

async fn admin_update_tuner(State(state): State<ApiState>, _a: AdminAuthed, Path(tid): Path<String>, Json(p): Json<TunerPatch>) -> Result<Json<tachyon_livetv::Tuner>, ApiError> {
    Ok(Json(tv(&state)?.update_tuner(id(&tid, "tuner")?, p).await?))
}

async fn admin_delete_tuner(State(state): State<ApiState>, _a: AdminAuthed, Path(tid): Path<String>) -> Result<StatusCode, ApiError> {
    tv(&state)?.delete_tuner(id(&tid, "tuner")?).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct RefreshQuery {
    wait: Option<bool>,
}

/// Refreshes the lineup and guide now. Without `?wait=true` it runs in the background (202) and
/// the tuner's `lastRefreshAt` / `lastError` show the outcome.
async fn admin_refresh_one(State(state): State<ApiState>, _a: AdminAuthed, Path(tid): Path<String>, Query(q): Query<RefreshQuery>) -> Result<Response, ApiError> {
    let t = tv(&state)?;
    refresh(&t, Some(id(&tid, "tuner")?), q.wait == Some(true)).await
}

async fn admin_refresh_all(State(state): State<ApiState>, _a: AdminAuthed, Query(q): Query<RefreshQuery>) -> Result<Response, ApiError> {
    let t = tv(&state)?;
    refresh(&t, None, q.wait == Some(true)).await
}

async fn refresh(tv: &LiveTv, tuner: Option<i64>, wait: bool) -> Result<Response, ApiError> {
    if wait {
        let reports = tv.refresh(tuner).await?;
        Ok(Json(json!({ "items": reports })).into_response())
    } else {
        if let Some(t) = tuner {
            tv.store().tuner(t).await?.ok_or_else(|| ApiError::not_found("no such tuner"))?;
        }
        tv.refresh_in_background(tuner);
        Ok((StatusCode::ACCEPTED, Json(json!({ "started": true }))).into_response())
    }
}

async fn admin_channels(State(state): State<ApiState>, a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({ "items": tv(&state)?.channels(a.0.profile.0, true).await? })))
}

#[derive(Deserialize)]
struct ChannelPatch {
    enabled: bool,
}

async fn admin_update_channel(State(state): State<ApiState>, a: AdminAuthed, Path(cid): Path<String>, Json(p): Json<ChannelPatch>) -> Result<Json<tachyon_livetv::Channel>, ApiError> {
    let tv = tv(&state)?;
    let cid = id(&cid, "channel")?;
    tv.set_channel_enabled(cid, p.enabled).await?;
    Ok(Json(tv.channel(a.0.profile.0, cid).await?))
}

async fn admin_live_runs(State(state): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({ "items": tv(&state)?.live_runs() })))
}
