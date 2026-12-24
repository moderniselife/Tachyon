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
    state
        .livetv
        .clone()
        .ok_or_else(|| ApiError::not_found("live TV is not set up on this server"))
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
        .route("/networks", get(networks))
        .route("/networks/:id", get(network))
        .route(
            "/channels/:id/favourite",
            axum::routing::put(favourite_on).delete(favourite_off),
        )
        .route("/channels/:id/play", post(play))
        .route("/sessions/:id/stop", post(stop_session))
        .route("/hls/:session/:file", get(hls_file))
        .route("/guide", get(guide))
        .route("/now", get(now_next))
        .route("/programmes/:id", get(programme))
        .route("/recordings", get(recordings).post(schedule))
        .route("/recordings/:id", get(recording).delete(delete_recording))
        .route("/rules", get(rules).post(create_rule))
        .route(
            "/rules/:id",
            axum::routing::patch(update_rule).delete(delete_rule),
        )
}

pub fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/livetv/tuners", get(admin_tuners).post(admin_create_tuner))
        .route(
            "/livetv/tuners/:id",
            axum::routing::patch(admin_update_tuner).delete(admin_delete_tuner),
        )
        .route("/livetv/tuners/discover", post(admin_discover))
        .route("/livetv/tuners/directory", post(admin_directory_list))
        .route("/livetv/tuners/directory/add", post(admin_directory_add))
        .route("/livetv/tuners/playlists", post(admin_add_playlists))
        .route("/livetv/tuners/:id/recheck", post(admin_recheck))
        .route("/livetv/down-channels", get(admin_down_channels))
        .route("/livetv/tuners/:id/refresh", post(admin_refresh_one))
        .route(
            "/livetv/tuners/:id/scan",
            get(admin_scan_status).post(admin_scan_start),
        )
        .route("/livetv/tuners/:id/signal", get(admin_signal))
        .route("/livetv/refresh", post(admin_refresh_all))
        .route("/livetv/channels", get(admin_channels))
        .route(
            "/livetv/channels/:id",
            axum::routing::patch(admin_update_channel),
        )
        .route("/livetv/networks", get(admin_networks))
        .route(
            "/livetv/networks/:id",
            axum::routing::patch(admin_update_network),
        )
        .route("/livetv/sessions", get(admin_live_runs))
}

// ---- status and channels ----------------------------------------------------------------

async fn status(State(state): State<ApiState>, _a: Authed) -> Result<Json<Value>, ApiError> {
    let Some(tv) = state.livetv.clone() else {
        return Ok(Json(
            json!({ "enabled": false, "canPlay": false, "canRecord": false, "tuners": [] }),
        ));
    };
    let tuners = tv.tuner_status_light().await?;
    let list: Vec<Value> = tuners
        .iter()
        .map(|t| json!({ "id": t.tuner.id.to_string(), "name": t.tuner.name, "tunerCount": t.tuner.tuner_count, "inUse": t.in_use, "recordings": t.recordings, "enabled": t.tuner.enabled, "channels": t.tuner.channel_count }))
        .collect();
    Ok(Json(
        json!({ "enabled": !tuners.is_empty(), "canPlay": tv.can_play(), "canRecord": tv.recordings_enabled(), "tuners": list }),
    ))
}

#[derive(Deserialize)]
struct ChannelsQuery {
    #[serde(rename = "nowNext")]
    now_next: Option<bool>,
    favourites: Option<bool>,
    /// Only this network's channels (its id).
    network: Option<String>,
    /// Only channels in this category ("News").
    category: Option<String>,
    /// Words in the channel's name, or its number.
    q: Option<String>,
    /// A page: from `offset`, at most `limit` (none: all of them).
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
    /// The page with this channel in the middle (for flicking up and down from it).
    around: Option<String>,
}

impl ChannelsQuery {
    fn page(&self) -> tachyon_livetv::networks::ChannelPage {
        tachyon_livetv::networks::ChannelPage {
            category: self.category.clone(),
            q: self.q.clone(),
            favourites: self.favourites == Some(true),
            network: self.network.clone(),
            offset: self.offset,
            limit: self.limit.unwrap_or(0).min(1000),
        }
    }
}

async fn channels(
    State(state): State<ApiState>,
    a: Authed,
    Query(q): Query<ChannelsQuery>,
) -> Result<Json<Value>, ApiError> {
    let tv = tv(&state)?;
    let page = q.page();
    let mut chans: Vec<_> = tv
        .channels(a.profile.0, false)
        .await?
        .into_iter()
        .filter(|c| page.keeps(c))
        .collect();
    tachyon_livetv::networks::sort_by_network(&mut chans);
    // A search puts the feeds in the server's languages first: "South Park" finds the English
    // channels before the Brazilian and Mexican ones.
    if q.q.as_deref().is_some_and(|q| !q.trim().is_empty()) {
        let wanted = crate::languages::config(state.catalog.pool())
            .await?
            .preferred;
        chans.sort_by_key(|c| c.language.as_ref().is_some_and(|l| !wanted.contains(l)));
    }
    let total = chans.len();
    let mut page = page;
    if let (Some(a), true) = (q.around.as_deref(), page.limit > 0) {
        if let Some(i) = chans.iter().position(|c| c.id.to_string() == a) {
            page.offset = i.saturating_sub(page.limit / 2);
        }
    }
    let offset = page.offset;
    let mut chans = page.slice(chans);
    for c in chans.iter_mut() {
        c.logo = advertised_logo(c.logo.take());
    }
    let mut items: Vec<Value> = chans
        .iter()
        .map(|c| serde_json::to_value(c).unwrap_or(Value::Null))
        .collect();
    crate::chanhealth::annotate(state.catalog.pool(), &mut items).await;
    if q.now_next == Some(true) {
        // only this page's channels (all of them when it isn't paged)
        let ids: Vec<i64> = if page.limit > 0 {
            chans.iter().map(|c| c.id).collect()
        } else {
            vec![]
        };
        let nn: std::collections::HashMap<i64, _> = tv
            .now_next(&ids)
            .await?
            .into_iter()
            .map(|n| (n.channel_id, n))
            .collect();
        for (item, c) in items.iter_mut().zip(&chans) {
            let n = nn.get(&c.id);
            item["now"] =
                serde_json::to_value(n.and_then(|n| n.now.as_ref())).unwrap_or(Value::Null);
            item["next"] =
                serde_json::to_value(n.and_then(|n| n.next.as_ref())).unwrap_or(Value::Null);
        }
    }
    Ok(Json(
        json!({ "items": items, "total": total, "offset": offset }),
    ))
}

async fn channel(
    State(state): State<ApiState>,
    a: Authed,
    Path(cid): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let tv = tv(&state)?;
    let cid = id(&cid, "channel")?;
    let mut c = tv.channel(a.profile.0, cid).await?;
    c.logo = advertised_logo(c.logo.take());
    let nn = tv.now_next(&[cid]).await?.into_iter().next();
    let mut v = serde_json::to_value(&c).unwrap_or(Value::Null);
    v["now"] =
        serde_json::to_value(nn.as_ref().and_then(|n| n.now.as_ref())).unwrap_or(Value::Null);
    v["next"] =
        serde_json::to_value(nn.as_ref().and_then(|n| n.next.as_ref())).unwrap_or(Value::Null);
    crate::chanhealth::annotate(state.catalog.pool(), std::slice::from_mut(&mut v)).await;
    Ok(Json(v))
}

// ---- networks ---------------------------------------------------------------------------

/// Works out, in the background, the colour of each network that has none yet from its logo.
fn colour_networks_from_logos(tv: Arc<LiveTv>, pending: Vec<(String, String)>) {
    use std::sync::{Mutex, OnceLock};
    static BUSY: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    let busy = BUSY.get_or_init(Default::default);
    for (key, url) in pending {
        if !busy
            .lock()
            .map(|mut b| b.insert(key.clone()))
            .unwrap_or(false)
        {
            continue;
        }
        let tv = tv.clone();
        tokio::spawn(async move {
            if let Some((_, bytes)) = cached_logo(url.clone()).await {
                let colour = tokio::task::spawn_blocking(move || dominant_colour(&bytes))
                    .await
                    .ok()
                    .flatten();
                if let Some(c) = colour {
                    let _ = tv.set_network_logo_colour(&key, &url, &c).await;
                }
            }
            if let Some(b) = BUSY.get() {
                if let Ok(mut b) = b.lock() {
                    b.remove(&key);
                }
            }
        });
    }
}

/// The dominant saturated colour of a logo as `#rrggbb`: the hue that carries the most saturated,
/// visible pixels, averaged and lifted so it reads on a dark background. None for greyscale or
/// transparent images and for formats that cannot be decoded.
pub fn dominant_colour(bytes: &[u8]) -> Option<String> {
    let img = image::load_from_memory(bytes)
        .ok()?
        .thumbnail(64, 64)
        .to_rgba8();
    const BINS: usize = 24;
    let mut w = [0f64; BINS];
    let mut sum = [[0f64; 3]; BINS];
    for p in img.pixels() {
        let [r, g, b, a] = p.0;
        if a < 128 {
            continue;
        }
        let (rf, gf, bf) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
        let max = rf.max(gf).max(bf);
        let min = rf.min(gf).min(bf);
        let d = max - min;
        let (s, v) = (if max > 0.0 { d / max } else { 0.0 }, max);
        if s < 0.35 || v < 0.3 {
            continue;
        }
        let h = if max == rf {
            ((gf - bf) / d).rem_euclid(6.0)
        } else if max == gf {
            (bf - rf) / d + 2.0
        } else {
            (rf - gf) / d + 4.0
        };
        let bin = ((h / 6.0 * BINS as f64) as usize).min(BINS - 1);
        let weight = s * v;
        w[bin] += weight;
        for (i, c) in [rf, gf, bf].into_iter().enumerate() {
            sum[bin][i] += c * weight;
        }
    }
    let total: f64 = w.iter().sum();
    let (best, bw) = w.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    if total < 6.0 || *bw < total * 0.2 {
        return None;
    }
    let mut c = sum[best].map(|x| x / bw);
    let top = c.iter().cloned().fold(0.0, f64::max);
    if top < 0.72 {
        c = c.map(|x| x * 0.72 / top);
    }
    Some(format!(
        "#{:02x}{:02x}{:02x}",
        (c[0] * 255.0).round() as u8,
        (c[1] * 255.0).round() as u8,
        (c[2] * 255.0).round() as u8
    ))
}

/// `GET /livetv/networks`: the networks with channel and on-now counts, logo, colour and a few
/// pictures of what is on.
#[derive(Deserialize)]
struct NetworksQuery {
    /// With each network, this many of its channels (with what is on now and next) for a shelf.
    preview: Option<usize>,
}

async fn networks(
    State(state): State<ApiState>,
    a: Authed,
    Query(q): Query<NetworksQuery>,
) -> Result<Json<Value>, ApiError> {
    let tv = tv(&state)?;
    let per = q.preview.unwrap_or(0).min(50);
    let mut rows = tv.networks_with_preview(a.profile.0, per).await?;
    for (n, chans) in rows.iter_mut() {
        n.logo = advertised_logo(n.logo.take());
        if n.logo.is_none() {
            n.logo_channel_id = None;
        }
        for c in chans.iter_mut() {
            c.channel.logo = advertised_logo(c.channel.logo.take());
        }
    }
    let pending: Vec<(String, String)> = rows
        .iter()
        .filter_map(|(n, _)| n.colour_pending.clone().map(|u| (n.id.clone(), u)))
        .collect();
    if !pending.is_empty() {
        colour_networks_from_logos(tv, pending);
    }
    let items: Vec<Value> = rows
        .into_iter()
        .map(|(n, chans)| {
            let mut v = serde_json::to_value(n).unwrap_or(Value::Null);
            if per > 0 {
                v["preview"] = serde_json::to_value(chans).unwrap_or(Value::Null);
            }
            v
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

/// `GET /livetv/networks/:id`: one network with its channels, each with what is on now and next.
async fn network(
    State(state): State<ApiState>,
    a: Authed,
    Path(nid): Path<String>,
    Query(q): Query<ChannelsQuery>,
) -> Result<Json<Value>, ApiError> {
    let tv = tv(&state)?;
    let mut page = q.page();
    page.network = None;
    let mut d = tv.network(a.profile.0, &nid, &page).await?;
    d.network.logo = advertised_logo(d.network.logo.take());
    if d.network.logo.is_none() {
        d.network.logo_channel_id = None;
    }
    for c in d.channels.iter_mut() {
        c.channel.logo = advertised_logo(c.channel.logo.take());
    }
    if let Some(u) = d.network.colour_pending.clone() {
        colour_networks_from_logos(tv, vec![(d.network.id.clone(), u)]);
    }
    Ok(Json(serde_json::to_value(d).unwrap_or(Value::Null)))
}

/// Channel logos, fetched by the server and kept for a day (a failure for ten minutes), so clients
/// outside the house, or on a page served over HTTPS, never load a tuner's LAN address directly.
async fn channel_logo(
    State(state): State<ApiState>,
    a: Authed,
    Path(cid): Path<String>,
) -> Result<Response, ApiError> {
    let tv = tv(&state)?;
    let c = tv.channel(a.profile.0, id(&cid, "channel")?).await?;
    let url = c
        .logo
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .ok_or_else(|| ApiError::not_found("this channel has no logo"))?;
    let (ct, b) = cached_logo(url)
        .await
        .ok_or_else(|| ApiError::not_found("the tuner didn't answer for this logo"))?;
    Ok((
        [
            (header::CONTENT_TYPE, ct),
            (header::CACHE_CONTROL, "private, max-age=86400".to_owned()),
        ],
        b,
    )
        .into_response())
}

type LogoEntry = (std::time::Instant, Option<(String, bytes::Bytes)>);
type LogoCache = tokio::sync::Mutex<std::collections::HashMap<String, LogoEntry>>;

fn logo_cache() -> &'static LogoCache {
    static CACHE: std::sync::OnceLock<LogoCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// The logo a channel advertises: None when there is nothing to serve (no logo, or an address the
/// server has found unreachable), so clients show their monogram without a failed request. An
/// address not tried yet is tried in the background and counts from the next listing on.
fn advertised_logo(logo: Option<String>) -> Option<String> {
    let logo = logo.filter(|l| !l.trim().is_empty())?;
    if !(logo.starts_with("http://") || logo.starts_with("https://")) {
        return Some(logo);
    }
    let known = logo_cache().try_lock().ok().and_then(|m| {
        m.get(&logo)
            .filter(|(at, v)| {
                at.elapsed()
                    < std::time::Duration::from_secs(if v.is_some() { 86_400 } else { 600 })
            })
            .map(|(_, v)| v.is_some())
    });
    match known {
        Some(ok) => ok.then_some(logo),
        None => {
            // a few at a time: a listing of thousands of channels started a fetch for each
            static FETCHING: std::sync::OnceLock<std::sync::Arc<tokio::sync::Semaphore>> =
                std::sync::OnceLock::new();
            let sem = FETCHING
                .get_or_init(|| std::sync::Arc::new(tokio::sync::Semaphore::new(6)))
                .clone();
            if let Ok(permit) = sem.try_acquire_owned() {
                let url = logo.clone();
                tokio::spawn(async move {
                    let _ = cached_logo(url).await;
                    drop(permit);
                });
            }
            Some(logo)
        }
    }
}

/// Logos are shown at most this big (pixels, longest side); larger ones are scaled down once.
const LOGO_PX: u32 = 160;

/// A logo scaled down to `LOGO_PX` as PNG (transparency kept); small ones, and what isn't a
/// picture the decoder knows (SVG), as they came.
fn shrink_logo(ct: String, b: bytes::Bytes) -> (String, bytes::Bytes) {
    let Ok(img) = image::load_from_memory(&b) else {
        return (ct, b);
    };
    if img.width().max(img.height()) <= LOGO_PX {
        return (ct, b);
    }
    let small = img.thumbnail(LOGO_PX, LOGO_PX);
    let mut out = std::io::Cursor::new(Vec::new());
    match small.write_to(&mut out, image::ImageFormat::Png) {
        Ok(()) if (out.get_ref().len() as u64) < b.len() as u64 => {
            ("image/png".into(), bytes::Bytes::from(out.into_inner()))
        }
        _ => (ct, b),
    }
}

/// Keeps the logo cache to a size: the oldest third goes when it grows past it.
fn trim_logo_cache(m: &mut std::collections::HashMap<String, LogoEntry>) {
    const MAX: usize = 6000;
    if m.len() <= MAX {
        return;
    }
    let mut ages: Vec<(std::time::Instant, String)> =
        m.iter().map(|(k, (at, _))| (*at, k.clone())).collect();
    ages.sort();
    for (_, k) in ages.into_iter().take(MAX / 3) {
        m.remove(&k);
    }
}

/// A logo fetched by the server and kept for a day (a failure for ten minutes).
async fn cached_logo(url: String) -> Option<(String, bytes::Bytes)> {
    let cache = logo_cache();
    let hit = cache.lock().await.get(&url).cloned();
    match hit {
        Some((at, v))
            if at.elapsed()
                < std::time::Duration::from_secs(if v.is_some() { 86_400 } else { 600 }) =>
        {
            v
        }
        _ => {
            let got = async {
                let res = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(6))
                    .build()
                    .ok()?
                    .get(&url)
                    .send()
                    .await
                    .ok()?;
                let ct = res
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_owned();
                if !res.status().is_success() || !ct.starts_with("image/") {
                    return None;
                }
                let b = res.bytes().await.ok()?;
                if b.len() > 4 * 1024 * 1024 {
                    return None;
                }
                tokio::task::spawn_blocking(move || shrink_logo(ct, b))
                    .await
                    .ok()
            }
            .await;
            let mut m = cache.lock().await;
            trim_logo_cache(&mut m);
            m.insert(url, (std::time::Instant::now(), got.clone()));
            got
        }
    }
}

async fn favourite_on(
    State(state): State<ApiState>,
    a: Authed,
    Path(cid): Path<String>,
) -> Result<Json<tachyon_livetv::Channel>, ApiError> {
    Ok(Json(
        tv(&state)?
            .set_favourite(a.profile.0, id(&cid, "channel")?, true)
            .await?,
    ))
}

async fn favourite_off(
    State(state): State<ApiState>,
    a: Authed,
    Path(cid): Path<String>,
) -> Result<Json<tachyon_livetv::Channel>, ApiError> {
    Ok(Json(
        tv(&state)?
            .set_favourite(a.profile.0, id(&cid, "channel")?, false)
            .await?,
    ))
}

// ---- playing ----------------------------------------------------------------------------

/// Starts (or joins) the live stream of a channel. The body is an optional `PlayRequest`; only
/// its `profile` matters.
async fn play(
    State(state): State<ApiState>,
    a: Authed,
    ci: crate::admin::ClientInfo,
    Path(cid): Path<String>,
    body: bytes::Bytes,
) -> Result<Json<Value>, ApiError> {
    let tv = tv(&state)?;
    let req: Option<PlayRequest> = if body.iter().all(u8::is_ascii_whitespace) {
        None
    } else {
        Some(
            serde_json::from_slice(&body)
                .map_err(|e| ApiError::bad_request(&format!("bad play request: {e}")))?,
        )
    };
    let channel_id = id(&cid, "channel")?;
    let started = tv
        .play(
            a.profile.0,
            channel_id,
            req.as_ref().and_then(|r| r.profile.as_ref()),
        )
        .await;
    // how reliably it starts (a full tuner says nothing about the channel)
    match &started {
        Ok(_) => {
            crate::chanhealth::record(
                state.catalog.pool(),
                channel_id,
                true,
                crate::chanhealth::Source::Play,
                None,
            )
            .await
        }
        Err(LiveTvError::Failed(m)) | Err(LiveTvError::Unavailable(m)) => {
            crate::chanhealth::record(
                state.catalog.pool(),
                channel_id,
                false,
                crate::chanhealth::Source::Play,
                Some(m),
            )
            .await;
            // a channel that just went down leaves the lists now, not when they are next rebuilt
            tv.forget_channels();
        }
        Err(_) => {}
    }
    let p = started.map_err(|e| match e {
        LiveTvError::NotFound(_) => ApiError::channel_gone(),
        LiveTvError::Failed(m) | LiveTvError::Unavailable(m) => ApiError::channel_unavailable(&m),
        other => ApiError::from(other),
    });
    if let Err(e) = &p {
        if e.code == "channel_unavailable" {
            let reason = e
                .data
                .as_ref()
                .and_then(|d| d.get("reason"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            crate::playback_errors::record_channel_failure(
                state.catalog.pool(),
                channel_id,
                &ci.client,
                e.code,
                reason,
            )
            .await;
        }
    }
    let p = p?;
    // who is watching, for the admin's Now Playing (and its Stop button)
    let (user_name, profile_name) =
        crate::stopstream::names_of(state.catalog.pool(), a.profile.0).await;
    state.register_other(
        &p.session.id,
        crate::stopstream::Other {
            user: a.user,
            profile: a.profile.0,
            user_name,
            profile_name,
            title: p.channel.name.clone(),
            video: None,
            client: ci.client.clone(),
            ip: ci.ip.clone(),
            started_at: Utc::now(),
        },
    );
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

async fn stop_session(
    State(state): State<ApiState>,
    _a: Authed,
    Path(session): Path<String>,
) -> Result<StatusCode, ApiError> {
    tv(&state)?.stop_session(&session).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Playlist, init segment and segments of a live session. The session id (96 random bits) is the
/// credential, as for `/hls/{session}/...`.
async fn hls_file(
    State(state): State<ApiState>,
    Path((session, file)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let tv = tv(&state)?;
    match tv.hls_file(&session, &file).await {
        Ok((bytes, ct)) => {
            let cache = if file.ends_with(".m3u8") {
                "no-store"
            } else {
                "private, max-age=60"
            };
            Ok((
                [(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, cache)],
                bytes,
            )
                .into_response())
        }
        Err(tachyon_playback::FetchError::NotFound) => {
            Err(ApiError::not_found("no such session or file"))
        }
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

async fn guide(
    State(state): State<ApiState>,
    _a: Authed,
    Query(q): Query<GuideQuery>,
) -> Result<Json<tachyon_livetv::Guide>, ApiError> {
    let tv = tv(&state)?;
    let start = q.start.unwrap_or_else(|| Utc::now() - Duration::hours(1));
    let end = q.end.unwrap_or(start + Duration::hours(6));
    let ids: Vec<i64> = match q.channel_ids.as_deref() {
        None | Some("") => vec![],
        Some(s) => s
            .split(',')
            .map(|p| id(p, "channel"))
            .collect::<Result<_, _>>()?,
    };
    Ok(Json(tv.guide(start, end, &ids).await?))
}

#[derive(Deserialize)]
struct NowQuery {
    #[serde(rename = "channelIds")]
    channel_ids: Option<String>,
}

async fn now_next(
    State(state): State<ApiState>,
    _a: Authed,
    Query(q): Query<NowQuery>,
) -> Result<Json<Value>, ApiError> {
    let ids: Vec<i64> = match q.channel_ids.as_deref() {
        None | Some("") => vec![],
        Some(s) => s
            .split(',')
            .map(|p| id(p, "channel"))
            .collect::<Result<_, _>>()?,
    };
    Ok(Json(json!({ "items": tv(&state)?.now_next(&ids).await? })))
}

async fn programme(
    State(state): State<ApiState>,
    _a: Authed,
    Path(pid): Path<String>,
) -> Result<Json<tachyon_livetv::Programme>, ApiError> {
    Ok(Json(tv(&state)?.programme(id(&pid, "programme")?).await?))
}

// ---- recordings and rules ---------------------------------------------------------------

#[derive(Deserialize)]
struct RecordingsQuery {
    state: Option<String>,
}

async fn recordings(
    State(state): State<ApiState>,
    _a: Authed,
    Query(q): Query<RecordingsQuery>,
) -> Result<Json<Value>, ApiError> {
    let states: Vec<String> = q
        .state
        .as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    Ok(Json(
        json!({ "items": tv(&state)?.recordings(&states).await? }),
    ))
}

async fn recording(
    State(state): State<ApiState>,
    _a: Authed,
    Path(rid): Path<String>,
) -> Result<Json<tachyon_livetv::Recording>, ApiError> {
    Ok(Json(tv(&state)?.recording(id(&rid, "recording")?).await?))
}

/// Schedules a recording from a programme (`{programmeId}`) or by hand (`{channelId, start, stop, title}`).
/// A recording that cannot get a tuner is stored with `state: "conflict"` and a `detail` saying why.
async fn schedule(
    State(state): State<ApiState>,
    _a: Authed,
    Json(r): Json<ScheduleRequest>,
) -> Result<(StatusCode, Json<tachyon_livetv::Recording>), ApiError> {
    Ok((StatusCode::CREATED, Json(tv(&state)?.schedule(r).await?)))
}

async fn delete_recording(
    State(state): State<ApiState>,
    _a: Authed,
    Path(rid): Path<String>,
) -> Result<StatusCode, ApiError> {
    tv(&state)?.delete_recording(id(&rid, "recording")?).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rules(State(state): State<ApiState>, _a: Authed) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({ "items": tv(&state)?.rules().await? })))
}

async fn create_rule(
    State(state): State<ApiState>,
    _a: Authed,
    Json(r): Json<RuleRequest>,
) -> Result<(StatusCode, Json<tachyon_livetv::Rule>), ApiError> {
    Ok((StatusCode::CREATED, Json(tv(&state)?.create_rule(r).await?)))
}

async fn update_rule(
    State(state): State<ApiState>,
    _a: Authed,
    Path(rid): Path<String>,
    Json(r): Json<RuleRequest>,
) -> Result<Json<tachyon_livetv::Rule>, ApiError> {
    Ok(Json(tv(&state)?.update_rule(id(&rid, "rule")?, r).await?))
}

async fn delete_rule(
    State(state): State<ApiState>,
    _a: Authed,
    Path(rid): Path<String>,
) -> Result<StatusCode, ApiError> {
    tv(&state)?.delete_rule(id(&rid, "rule")?).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- admin ------------------------------------------------------------------------------

async fn admin_tuners(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let tv = tv(&state)?;
    Ok(Json(
        json!({ "items": tv.tuner_status().await?, "recordingsDir": tv.recordings_enabled() }),
    ))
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
    #[serde(default, rename = "deviceTranscode")]
    device_transcode: Option<String>,
}

async fn admin_create_tuner(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(t): Json<NewTuner>,
) -> Result<(StatusCode, Json<tachyon_livetv::Tuner>), ApiError> {
    let cfg = TunerConfig {
        name: t.name.trim().to_string(),
        kind: t.kind,
        url: t.url.trim().to_string(),
        xmltv_url: t.xmltv_url.filter(|u| !u.trim().is_empty()),
        tuner_count: t.tuner_count,
        device_transcode: t
            .device_transcode
            .map(|p| p.trim().to_ascii_lowercase())
            .filter(|p| !p.is_empty()),
    };
    Ok((
        StatusCode::CREATED,
        Json(tv(&state)?.create_tuner(cfg).await?),
    ))
}

async fn admin_update_tuner(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(tid): Path<String>,
    Json(p): Json<TunerPatch>,
) -> Result<Json<tachyon_livetv::Tuner>, ApiError> {
    Ok(Json(tv(&state)?.update_tuner(id(&tid, "tuner")?, p).await?))
}

async fn admin_delete_tuner(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(tid): Path<String>,
) -> Result<StatusCode, ApiError> {
    tv(&state)?.delete_tuner(id(&tid, "tuner")?).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct RefreshQuery {
    wait: Option<bool>,
}

/// Refreshes the lineup and guide now. Without `?wait=true` it runs in the background (202) and
/// the tuner's `lastRefreshAt` / `lastError` show the outcome.
async fn admin_refresh_one(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(tid): Path<String>,
    Query(q): Query<RefreshQuery>,
) -> Result<Response, ApiError> {
    let t = tv(&state)?;
    refresh(&t, Some(id(&tid, "tuner")?), q.wait == Some(true)).await
}

async fn admin_refresh_all(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<RefreshQuery>,
) -> Result<Response, ApiError> {
    let t = tv(&state)?;
    refresh(&t, None, q.wait == Some(true)).await
}

async fn refresh(tv: &LiveTv, tuner: Option<i64>, wait: bool) -> Result<Response, ApiError> {
    if wait {
        let reports = tv.refresh(tuner).await?;
        Ok(Json(json!({ "items": reports })).into_response())
    } else {
        if let Some(t) = tuner {
            tv.store()
                .tuner(t)
                .await?
                .ok_or_else(|| ApiError::not_found("no such tuner"))?;
        }
        tv.refresh_in_background(tuner);
        Ok((StatusCode::ACCEPTED, Json(json!({ "started": true }))).into_response())
    }
}

/// `GET /admin/livetv/down-channels`: the channels marked down (their source keeps failing),
/// when each comes back for another try, and why it went down.
async fn admin_down_channels(
    State(state): State<ApiState>,
    _a: crate::admin::DiagAuthed,
) -> Result<Json<Value>, ApiError> {
    let items: Vec<Value> = crate::chanhealth::down_now(state.catalog.pool())
        .await?
        .into_iter()
        .map(|d| {
            json!({
                "id": d.id.to_string(), "name": d.name, "number": d.number, "tuner": d.tuner,
                "downUntil": d.down_until, "failures": d.failures, "timesDown": d.times_down,
                "lastError": d.last_error, "lastFailAt": d.last_fail,
            })
        })
        .collect();
    Ok(Json(
        json!({ "items": items, "downAfter": crate::chanhealth::DOWN_AFTER }),
    ))
}

async fn admin_channels(
    State(state): State<ApiState>,
    a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "items": tv(&state)?.channels(a.0.profile.0, true).await? }),
    ))
}

/// Distinguishes a field left out (leave alone) from one sent as null (clear it).
fn some_or_null<'de, T: serde::Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Deserialize)]
struct ChannelPatch {
    enabled: Option<bool>,
    /// The network's name (or id) to put the channel in; null goes back to the derived network.
    #[serde(default, deserialize_with = "some_or_null")]
    network: Option<Option<String>>,
}

async fn admin_update_channel(
    State(state): State<ApiState>,
    a: AdminAuthed,
    Path(cid): Path<String>,
    Json(p): Json<ChannelPatch>,
) -> Result<Json<tachyon_livetv::Channel>, ApiError> {
    let tv = tv(&state)?;
    let cid = id(&cid, "channel")?;
    if let Some(on) = p.enabled {
        tv.set_channel_enabled(cid, on).await?;
    }
    if let Some(n) = p.network {
        tv.channel(a.0.profile.0, cid).await?;
        tv.set_channel_network(cid, n.as_deref()).await?;
    }
    Ok(Json(tv.channel(a.0.profile.0, cid).await?))
}

async fn admin_networks(
    State(state): State<ApiState>,
    a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "items": tv(&state)?.networks(a.0.profile.0).await? }),
    ))
}

#[derive(Deserialize)]
struct NetworkPatch {
    #[serde(default, deserialize_with = "some_or_null")]
    name: Option<Option<String>>,
    #[serde(default, deserialize_with = "some_or_null")]
    colour: Option<Option<String>>,
}

/// Renames and recolours a network (null puts the derived name or the default colour back).
async fn admin_update_network(
    State(state): State<ApiState>,
    a: AdminAuthed,
    Path(nid): Path<String>,
    Json(p): Json<NetworkPatch>,
) -> Result<Json<Value>, ApiError> {
    let tv = tv(&state)?;
    tv.update_network(&nid, p.name, p.colour).await?;
    let d = tv
        .networks(a.0.profile.0)
        .await?
        .into_iter()
        .find(|n| n.id == nid);
    Ok(Json(serde_json::to_value(d).unwrap_or(Value::Null)))
}

async fn admin_live_runs(
    State(state): State<ApiState>,
    _a: crate::admin::DiagAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({ "items": tv(&state)?.live_runs() })))
}

// ---- real tuners: discovery, scanning, signal ------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(default)]
struct DiscoverBody {
    /// Addresses to probe at `http://<address>/discover.json` besides the LAN broadcast.
    addresses: Vec<String>,
}

/// Looks for HDHomeRun devices on the network. Nothing is added; each result says whether a
/// tuner with its address already exists. `POST /admin/livetv/tuners/discover`
async fn admin_discover(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    body: bytes::Bytes,
) -> Result<Json<Value>, ApiError> {
    let req: DiscoverBody = if body.iter().all(u8::is_ascii_whitespace) {
        DiscoverBody::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| ApiError::bad_request(&format!("bad request: {e}")))?
    };
    Ok(Json(
        json!({ "items": tv(&state)?.discover_tuners(&req.addresses).await? }),
    ))
}

#[derive(Deserialize)]
struct ScanBody {
    /// `Antenna` or `Cable`.
    source: String,
}

/// Starts a channel scan on a real HDHomeRun. `POST /admin/livetv/tuners/{id}/scan {"source": "Antenna"}`
async fn admin_scan_start(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(tid): Path<String>,
    Json(b): Json<ScanBody>,
) -> Result<(StatusCode, Json<tachyon_livetv::hdhr::ScanStatus>), ApiError> {
    Ok((
        StatusCode::ACCEPTED,
        Json(
            tv(&state)?
                .scan_start(id(&tid, "tuner")?, &b.source)
                .await?,
        ),
    ))
}

/// Progress of the scan; the lineup is refreshed once it ends.
async fn admin_scan_status(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(tid): Path<String>,
) -> Result<Json<tachyon_livetv::hdhr::ScanStatus>, ApiError> {
    Ok(Json(tv(&state)?.scan_status(id(&tid, "tuner")?).await?))
}

/// Per-tuner channel, signal strength and quality from the device's `/status.json`.
async fn admin_signal(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(tid): Path<String>,
) -> Result<Json<tachyon_livetv::devices::SignalReport>, ApiError> {
    Ok(Json(tv(&state)?.tuner_signal(id(&tid, "tuner")?).await?))
}

// ---- add from a folder ------------------------------------------------------------------------

#[derive(Deserialize)]
struct DirectoryBody {
    url: String,
    #[serde(default)]
    folders: Vec<String>,
    #[serde(default)]
    radio: bool,
    /// Name for a direct playlist link or when the URL itself is the folder.
    #[serde(default)]
    name: Option<String>,
}

/// Lists the sub-folders of a directory index (or recognises a direct M3U link).
/// `POST /admin/livetv/tuners/directory {"url": "http://i.mjh.nz/au/"}`
async fn admin_directory_list(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<DirectoryBody>,
) -> Result<Json<tachyon_livetv::ingest::Listing>, ApiError> {
    Ok(Json(tv(&state)?.list_directory(&b.url).await?))
}

/// Adds an M3U tuner per chosen folder (a `... radio` one too with `radio`), or one for a direct link.
/// `POST /admin/livetv/tuners/directory/add {"url", "folders": [..], "radio": false}`
async fn admin_directory_add(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<DirectoryBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let items = tv(&state)?
        .add_from_directory(&b.url, &b.folders, b.radio, b.name.as_deref())
        .await?;
    Ok((StatusCode::CREATED, Json(json!({ "items": items }))))
}

#[derive(Deserialize)]
struct PlaylistsBody {
    /// One playlist per item, or `text`: one per line (`[name] url [guide url]`).
    #[serde(default)]
    items: Vec<tachyon_livetv::ingest::PlaylistItem>,
    #[serde(default)]
    text: Option<String>,
}

/// Adds an M3U tuner per playlist link, checking each one is a playlist first.
/// `POST /admin/livetv/tuners/playlists {"text": "Kids https://h/kids.m3u8\nhttps://h/news.m3u"}`
async fn admin_add_playlists(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<PlaylistsBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let mut items = b.items;
    if let Some(t) = &b.text {
        items.extend(
            t.lines()
                .filter_map(tachyon_livetv::ingest::parse_playlist_line),
        );
    }
    if items.is_empty() {
        return Err(ApiError::bad_request("no playlist links"));
    }
    let items = tv(&state)?.add_playlists(&items).await?;
    Ok((StatusCode::CREATED, Json(json!({ "items": items }))))
}

/// Looks the tuner's folder up again for new playlist or guide files.
async fn admin_recheck(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(tid): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "changed": tv(&state)?.recheck_directory(id(&tid, "tuner")?).await? }),
    ))
}

#[cfg(test)]
mod logo_tests {
    use super::*;

    fn png(w: u32, h: u32) -> bytes::Bytes {
        let img = image::RgbaImage::from_fn(w, h, |x, y| {
            image::Rgba([(x % 255) as u8, (y % 255) as u8, 90, 255])
        });
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        bytes::Bytes::from(out.into_inner())
    }

    #[test]
    fn big_logos_are_scaled_down_small_ones_kept() {
        let (ct, b) = shrink_logo("image/jpeg".into(), png(1200, 600));
        assert_eq!(ct, "image/png");
        let img = image::load_from_memory(&b).unwrap();
        assert_eq!((img.width(), img.height()), (160, 80));
        let small = png(100, 50);
        assert_eq!(shrink_logo("image/png".into(), small.clone()).1, small);
        let svg = bytes::Bytes::from_static(b"<svg xmlns='http://www.w3.org/2000/svg'/>");
        assert_eq!(
            shrink_logo("image/svg+xml".into(), svg.clone()),
            ("image/svg+xml".into(), svg)
        );
    }

    #[test]
    fn the_cache_drops_its_oldest_third() {
        let mut m = std::collections::HashMap::new();
        let t0 = std::time::Instant::now();
        for i in 0..6001u64 {
            m.insert(
                format!("u{i}"),
                (t0 + std::time::Duration::from_millis(i), None),
            );
        }
        trim_logo_cache(&mut m);
        assert_eq!(m.len(), 4001);
        assert!(!m.contains_key("u0") && m.contains_key("u6000"));
    }
}

#[cfg(test)]
mod network_colour_tests {
    use super::dominant_colour;
    use image::{ImageBuffer, Rgba};

    fn png(f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let img = ImageBuffer::from_fn(40, 40, |x, y| Rgba(f(x, y)));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn picks_the_saturated_colour_over_white_and_transparent() {
        // a red logo mark on a transparent background with a white word: red wins
        let p = png(|x, y| {
            if y < 20 && x < 30 {
                [216, 0, 24, 255]
            } else if y > 30 {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        let c = dominant_colour(&p).unwrap();
        let (r, g, b) = (
            u8::from_str_radix(&c[1..3], 16).unwrap(),
            u8::from_str_radix(&c[3..5], 16).unwrap(),
            u8::from_str_radix(&c[5..7], 16).unwrap(),
        );
        assert!(r > 200 && g < 40 && b < 60, "{c}");
    }

    #[test]
    fn a_dark_colour_is_lifted_and_greyscale_has_none() {
        let dark = png(|_, _| [10, 20, 90, 255]);
        let c = dominant_colour(&dark);
        assert!(
            c.is_none() || u8::from_str_radix(&c.as_ref().unwrap()[5..7], 16).unwrap() > 150,
            "{c:?}"
        );
        assert_eq!(dominant_colour(&png(|_, _| [200, 200, 200, 255])), None);
        assert_eq!(dominant_colour(b"not an image"), None);
    }
}
